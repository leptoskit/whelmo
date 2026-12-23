//! The Win32 calls around the app's views: the wake-up, the one running copy,
//! the tray's menu, and the panel's frame and place.

use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;
use std::time::Duration;

use leptoskit::windows::WindowsWindow;
use quant_service::window;
use quant_service::window::Anchor;
use quant_service::window::Request;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Foundation::LRESULT;
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::WAIT_FAILED;
use windows::Win32::Foundation::WPARAM;
use windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE;
use windows::Win32::Graphics::Dwm::DWMWCP_ROUND;
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::Graphics::Gdi::GetMonitorInfoW;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST;
use windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONULL;
use windows::Win32::Graphics::Gdi::MONITORINFO;
use windows::Win32::Graphics::Gdi::MonitorFromPoint;
use windows::Win32::Graphics::Gdi::MonitorFromRect;
use windows::Win32::Graphics::Gdi::MonitorFromWindow;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::HiDpi::GetDpiForMonitor;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI;
use windows::Win32::UI::Shell::DefSubclassProc;
use windows::Win32::UI::Shell::SetWindowSubclass;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;
use windows::core::w;

/// The hidden window other copies of the app find this one by.
const CLASS: PCWSTR = w!("dev.leptoskit.quant");
/// A design preview's, so that the app never finds one instead of itself.
const PREVIEW_CLASS: PCWSTR = w!("dev.leptoskit.quant.preview");
/// Another copy was opened: show the window.
const OPEN: u32 = WM_APP + 1;
/// The subclass this module adds to the app's views.
const SUBCLASS: usize = 1;
/// Between the panel and the edge of the free screen, at 96 DPI.
const MARGIN: i32 = 12;

/// The UI thread, for wake-ups from any other.
static THREAD: AtomicU32 = AtomicU32::new(0);

/// End the UI thread's wait. Runs on worker and runtime threads when a guest
/// has a reply or the core has something to do, and only posts a message. One
/// that comes while a menu or a window drag holds the thread is dropped, and
/// nothing is lost: the app looks at everything when that ends.
pub fn wake() {
	let thread = THREAD.load(Ordering::Acquire);
	if thread != 0 {
		// SAFETY: posting to a thread of this process from any other is
		// allowed; one that has gone just fails the call.
		let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
	}
}

/// Ask a copy that already runs to show its window. Returns whether there is
/// one.
pub fn wake_other_copy() -> bool {
	// SAFETY: the class name is a constant, and posting to a window of another
	// process is allowed. The other copy may only come to the front if this
	// one, which the person just opened, lets it.
	unsafe {
		let Ok(other) = FindWindowW(CLASS, None) else {
			return false;
		};
		let mut process = 0;
		GetWindowThreadProcessId(other, Some(&raw mut process));
		let _ = AllowSetForegroundWindow(process);
		PostMessageW(Some(other), OPEN, WPARAM(0), LPARAM(0)).is_ok()
	}
}

/// The app's hidden window. It answers other copies and owns the tray's menu,
/// so both work while no view exists.
pub struct Shell {
	hwnd: HWND,
}

impl Shell {
	/// Create it on the UI thread.
	pub fn new(preview: bool) -> windows::core::Result<Self> {
		let name = if preview { PREVIEW_CLASS } else { CLASS };
		// SAFETY: the class and its procedure live as long as the process, and
		// the window belongs to this thread.
		unsafe {
			THREAD.store(GetCurrentThreadId(), Ordering::Release);
			let instance = GetModuleHandleW(None)?;
			let class = WNDCLASSW {
				lpfnWndProc: Some(shell_proc),
				hInstance: instance.into(),
				lpszClassName: name,
				..Default::default()
			};
			if RegisterClassW(&raw const class) == 0 {
				return Err(windows::core::Error::from_thread());
			}
			let hwnd = CreateWindowExW(
				WS_EX_TOOLWINDOW,
				name,
				w!("whelmo"),
				WS_POPUP,
				0,
				0,
				0,
				0,
				None,
				None,
				Some(instance.into()),
				None,
			)?;
			Ok(Self { hwnd })
		}
	}

	/// How to end this thread's wait, from any thread.
	#[allow(clippy::unused_self, reason = "waking needs the thread `new` noted")]
	pub fn waker(&self) -> impl Fn() + Send + Sync + 'static {
		wake
	}

	/// Show the tray's menu at the pointer. Returns once it has closed.
	pub fn show_menu(&self) {
		// SAFETY: the window is live and belongs to this thread.
		unsafe { window::show_menu(self.hwnd.0 as isize) };
	}
}

impl Drop for Shell {
	fn drop(&mut self) {
		// SAFETY: this thread owns the live window.
		let _ = unsafe { DestroyWindow(self.hwnd) };
	}
}

unsafe extern "system" fn shell_proc(
	hwnd: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
) -> LRESULT {
	if message == OPEN {
		window::ask(Request::Open);
		return LRESULT(0);
	}
	// SAFETY: everything else gets the default treatment.
	unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Hand out the thread's messages while the app has no view.
pub fn pump() {
	// SAFETY: the message is filled in before it is dispatched.
	unsafe {
		let mut message = MSG::default();
		while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
			if message.message != WM_QUIT {
				let _ = TranslateMessage(&raw const message);
				DispatchMessageW(&raw const message);
			}
		}
	}
}

/// Sleep until a message comes or the time is up.
pub fn wait(timeout: Option<Duration>) -> windows::core::Result<()> {
	let millis = timeout.map_or(INFINITE, |timeout| {
		// Round up, so a deadline less than a millisecond away sleeps instead
		// of spinning.
		u32::try_from(timeout.as_nanos().div_ceil(1_000_000)).unwrap_or(INFINITE - 1)
	});
	// SAFETY: no handles are passed; the queue is this thread's own.
	let woken =
		unsafe { MsgWaitForMultipleObjectsEx(None, millis, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
	if woken == WAIT_FAILED {
		return Err(windows::core::Error::from_thread());
	}
	Ok(())
}

/// The SDK may be built with another release of the `windows` crate, whose
/// handle is a type of its own.
fn handle(window: &WindowsWindow) -> HWND {
	HWND(window.handle().0.cast())
}

/// Closing this window hides it while there is a tray icon to bring it back.
pub fn keep_in_tray(window: &WindowsWindow) -> windows::core::Result<()> {
	// SAFETY: the window is live and belongs to this thread; the procedure
	// holds no state.
	unsafe { SetWindowSubclass(handle(window), Some(window_proc), SUBCLASS, 0) }.ok()
}

unsafe extern "system" fn window_proc(
	hwnd: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
	_: usize,
	_: usize,
) -> LRESULT {
	if message == WM_CLOSE {
		window::set_window_open(false);
		if window::has_item() {
			// Its guest stays, so it comes back as it was left.
			// SAFETY: this is the live window the message is for.
			let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
			return LRESULT(0);
		}
	}
	// SAFETY: passes the message on unchanged.
	unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// Turn a window into the panel: no frame, above the others, out of the
/// taskbar, and gone with the next click elsewhere.
pub fn make_panel(window: &WindowsWindow) -> windows::core::Result<()> {
	let hwnd = handle(window);
	// SAFETY: the window is live, hidden, and belongs to this thread.
	unsafe {
		SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN).0 as isize);
		SetWindowLongPtrW(
			hwnd,
			GWL_EXSTYLE,
			(WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0 as isize,
		);
		// Windows 11 rounds its own panels. Windows 10 does not, and refuses.
		let corner = DWMWCP_ROUND;
		let _ = DwmSetWindowAttribute(
			hwnd,
			DWMWA_WINDOW_CORNER_PREFERENCE,
			(&raw const corner).cast(),
			size_of_val(&corner) as u32,
		);
		SetWindowSubclass(hwnd, Some(panel_proc), SUBCLASS, 0).ok()
	}
}

unsafe extern "system" fn panel_proc(
	hwnd: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
	_: usize,
	_: usize,
) -> LRESULT {
	let low = (wparam.0 & 0xFFFF) as u32;
	match message {
		// Escape, which the message loop turns into a dialog's Cancel.
		WM_COMMAND if low == IDCANCEL.0 as u32 && lparam.0 == 0 => {
			window::ask(Request::ClosePanel);
			return LRESULT(0);
		}
		// Its title bar's close button, or Alt and F4, which mean it even when
		// it is pinned.
		WM_CLOSE => {
			window::ask(Request::Pin(false));
			window::ask(Request::ClosePanel);
			return LRESULT(0);
		}
		// They moved it by its title bar, which only a pinned one has.
		WM_EXITSIZEMOVE => {
			let mut at = RECT::default();
			// SAFETY: this is the live window the message is for.
			if unsafe { GetWindowRect(hwnd, &raw mut at) }.is_ok() {
				window::set_panel_place((at.left, at.top));
			}
		}
		WM_ACTIVATE if low == WA_INACTIVE => window::ask(Request::ClosePanel),
		_ => {}
	}
	// SAFETY: passes the message on unchanged.
	unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// Put the panel beside the tray icon, on the icon's screen and at that
/// screen's scale.
pub fn hang(
	view: &WindowsWindow,
	item: Option<Anchor>,
	(width, height): (i32, i32),
) -> windows::core::Result<()> {
	// SAFETY: every pointer is to a local that outlives its call.
	unsafe {
		let mut at = POINT::default();
		if let Some(item) = item {
			at = POINT {
				x: item.x + item.width / 2,
				y: item.y + item.height / 2,
			};
		} else {
			let _ = GetCursorPos(&raw mut at);
		}
		let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
		let room = room(monitor)?;
		let (mut dpi, mut down) = (96, 96);
		let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi, &raw mut down);
		let scale = |points: i32| points * dpi as i32 / 96;
		let margin = scale(MARGIN);
		let size = (scale(width), scale(height).min(room.height - 2 * margin));
		let (x, y) = window::place(item, room, size, margin);
		// Twice: moving to a screen of another scale has Windows resize the
		// window by its own rule in between.
		for _ in 0..2 {
			SetWindowPos(
				handle(view),
				Some(HWND_TOPMOST),
				x,
				y,
				size.0,
				size.1,
				SWP_NOACTIVATE | SWP_FRAMECHANGED,
			)?;
		}
	}
	Ok(())
}

/// The part of a screen the taskbar leaves free.
fn room(monitor: HMONITOR) -> windows::core::Result<Anchor> {
	let mut info = MONITORINFO {
		cbSize: size_of::<MONITORINFO>() as u32,
		..Default::default()
	};
	// SAFETY: the pointer is to a local that outlives the call.
	unsafe { GetMonitorInfoW(monitor, &raw mut info) }.ok()?;
	let RECT {
		left,
		top,
		right,
		bottom,
	} = info.rcWork;
	Ok(Anchor {
		x: left,
		y: top,
		width: right - left,
		height: bottom - top,
	})
}

/// Give the panel a title bar to move and close it by, or take that away. What
/// it shows keeps its size, and its place unless the title bar would leave the
/// screen.
pub fn pin(window: &WindowsWindow, pinned: bool) -> windows::core::Result<()> {
	let hwnd = handle(window);
	let bar = (WS_CAPTION | WS_SYSMENU).0;
	// SAFETY: the window is live and belongs to this thread; every pointer is
	// to a local that outlives its call.
	unsafe {
		let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
		let next = if pinned { style | bar } else { style & !bar };
		if style == next {
			return Ok(());
		}
		let mut inside = RECT::default();
		GetClientRect(hwnd, &raw mut inside)?;
		let mut at = POINT::default();
		ClientToScreen(hwnd, &raw mut at).ok()?;
		let mut frame = RECT {
			left: at.x,
			top: at.y,
			right: at.x + inside.right,
			bottom: at.y + inside.bottom,
		};
		let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
		AdjustWindowRectExForDpi(
			&raw mut frame,
			WINDOW_STYLE(next),
			false,
			WINDOW_EX_STYLE(extended),
			GetDpiForWindow(hwnd),
		)?;
		let room = room(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))?;
		SetWindowLongPtrW(hwnd, GWL_STYLE, next as isize);
		SetWindowPos(
			hwnd,
			Some(HWND_TOPMOST),
			frame.left,
			frame.top.max(room.y),
			frame.right - frame.left,
			frame.bottom - frame.top,
			SWP_NOACTIVATE | SWP_FRAMECHANGED,
		)
	}
}

/// Put a pinned panel back where the person left it, if that is still on a
/// screen.
pub fn put_back(window: &WindowsWindow, (x, y): (i32, i32)) -> windows::core::Result<()> {
	let hwnd = handle(window);
	// SAFETY: the window is live and belongs to this thread; every pointer is
	// to a local that outlives its call.
	unsafe {
		// The title bar's end is what it is moved by, so that has to be on a
		// screen, not just a corner of the panel.
		let grip = RECT {
			left: x,
			top: y,
			right: x + GetSystemMetrics(SM_CXSIZE),
			bottom: y + GetSystemMetrics(SM_CYCAPTION),
		};
		if MonitorFromRect(&raw const grip, MONITOR_DEFAULTTONULL).is_invalid() {
			return Ok(());
		}
		SetWindowPos(
			hwnd,
			Some(HWND_TOPMOST),
			x,
			y,
			0,
			0,
			SWP_NOACTIVATE | SWP_NOSIZE,
		)
	}
}

/// Give a shown window the keyboard, and undo minimizing.
pub fn bring_forward(window: &WindowsWindow) {
	let hwnd = handle(window);
	// SAFETY: the window is live and belongs to this thread.
	unsafe {
		if IsIconic(hwnd).as_bool() {
			let _ = ShowWindow(hwnd, SW_RESTORE);
		}
		let _ = SetForegroundWindow(hwnd);
	}
}

/// Whether a view is on screen.
pub fn is_visible(window: &WindowsWindow) -> bool {
	// SAFETY: only reads the state of this thread's window.
	unsafe { IsWindowVisible(handle(window)) }.as_bool()
}

/// Take a view off the screen. Its guest stays, so it comes back as it was.
pub fn hide(window: &WindowsWindow) {
	// SAFETY: the window is live and belongs to this thread.
	let _ = unsafe { ShowWindow(handle(window), SW_HIDE) };
}
