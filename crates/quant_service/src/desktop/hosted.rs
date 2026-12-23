//! What the core asks of the Linux and Windows runners, which own the
//! windows and the event loop.

use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use quant_model::Appearance;

/// Whether the runner's window is on screen.
static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);

/// Gets the runner's event loop to call [`crate::window::poll`].
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Have `wake` called whenever there is something to poll for. It runs on
/// any thread, so it only enqueues. The first caller's stays.
pub fn on_wake(wake: impl Fn() + Send + Sync + 'static) {
	let _ = WAKE.set(Box::new(wake));
}

/// Have the runner poll the core soon. Before the runner has said how, there
/// is nothing to wake: it polls once as it starts.
pub fn poll_soon() {
	if let Some(wake) = WAKE.get() {
		wake();
	}
}

/// The runner dresses its own windows, from the snapshot.
pub(super) fn dress(_: Appearance) -> bool {
	true
}

/// The runner says when its window is up.
pub fn set_window_open(open: bool) {
	if WINDOW_OPEN.swap(open, Ordering::AcqRel) != open {
		poll_soon();
	}
}

/// Whether the runner's window is up.
pub(super) fn window_visible() -> bool {
	WINDOW_OPEN.load(Ordering::Acquire)
}

/// Open a link with the desktop's handler: `xdg-open`, or on Windows
/// Explorer, which hands it to the default browser.
pub fn open_url(url: &str) {
	let url = url.to_owned();
	let opener = if cfg!(windows) {
		"explorer"
	} else {
		"xdg-open"
	};
	std::thread::spawn(move || {
		let _ = std::process::Command::new(opener)
			.arg(url)
			.stdin(std::process::Stdio::null())
			.stdout(std::process::Stdio::null())
			.stderr(std::process::Stdio::null())
			.status();
	});
}

/// Show the menu at the pointer, on the UI thread. Returns once it has closed;
/// the choice arrives through the core.
///
/// # Safety
///
/// `hwnd` must be a live window that belongs to this thread.
#[cfg(windows)]
#[allow(unsafe_code, reason = "Win32 takes a window handle")]
pub unsafe fn show_menu(hwnd: isize) {
	use leptoskit_plugin_menu::muda::ContextMenu;

	if let Some(menu) = crate::resident::menu() {
		// SAFETY: the caller vouches for the window, and the menu is held
		// until it has closed.
		unsafe { menu.native_menu().show_context_menu_for_hwnd(hwnd, None) };
	}
}
