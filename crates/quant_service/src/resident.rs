//! The resident core: the daemon worker and the menu-bar item, owned by the
//! UI thread for the life of the app.
//!
//! It runs without any view. The macOS host starts it at launch through
//! [`quant_desktop_start`], so the menu bar works while no Wasm guest exists
//! yet; the window's and the panel's guests are created the first time each
//! one shows, and reach the core through the [`AppService`] in `service.rs`.
//! The Linux and Windows runners start it through [`crate::window::start`].
//!
//! [`AppService`]: leptoskit_bridge_ffi::app::AppService

use std::cell::Cell;
use std::cell::RefCell;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
#[cfg(any(target_os = "macos", windows))]
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;

#[cfg(any(target_os = "macos", windows))]
use leptoskit_plugin_menu::DesktopMenu;
use quant_model::Surface;
use tokio::sync::mpsc::UnboundedSender;

use crate::daemon;
use crate::daemon::Config;
use crate::daemon::Job;
use crate::daemon::Request as Work;
use crate::daemon::Shared;
use crate::desktop::Action;
use crate::desktop::Desktop;
use crate::desktop::Request;
#[cfg(any(target_os = "linux", windows))]
use crate::pinned::Pinned;
#[cfg(target_os = "macos")]
use crate::widget::Publish;
#[cfg(target_os = "macos")]
use crate::widget::Widget;

/// What the window's service needs from the core.
#[derive(Clone)]
pub struct Handle {
	/// State shared with the worker.
	pub shared: Arc<Shared>,
	jobs: UnboundedSender<Work>,
}

impl Handle {
	/// Queue work for the daemon.
	pub fn send(&self, job: Job, ticket: Option<u64>) {
		let _ = self.jobs.send(Work { job, ticket });
	}

	/// A core with nobody behind it: the test plays the worker.
	#[cfg(all(test, any(target_os = "linux", windows)))]
	pub fn for_tests() -> (Self, tokio::sync::mpsc::UnboundedReceiver<Work>) {
		let (jobs, work) = tokio::sync::mpsc::unbounded_channel();
		let shared = Arc::new(Shared::default());
		(Self { shared, jobs }, work)
	}
}

struct Core {
	handle: Handle,
	worker: Option<JoinHandle<()>>,
	desktop: Desktop,
	/// The widget on the desktop, when the host shows one.
	#[cfg(target_os = "macos")]
	widget: Option<Widget>,
	#[cfg(any(target_os = "linux", windows))]
	pinned: Pinned,
	seen: u64,
	was_fast: bool,
	panel_open: bool,
}

thread_local! {
	static CORE: RefCell<Option<Core>> = const { RefCell::new(None) };
	/// Which view the next guest draws. The host says so just before it
	/// starts one, because a guest cannot be told anything as it launches.
	static NEXT: Cell<Surface> = const { Cell::new(Surface::Window) };
	/// How the host shows the widget, if this build carries one.
	#[cfg(target_os = "macos")]
	static PUBLISH: Cell<Option<Publish>> = const { Cell::new(None) };
}

/// Start the core on the UI thread, or return the running one.
pub fn start(config: Config) -> std::io::Result<Handle> {
	if let Some(handle) = handle() {
		return Ok(handle);
	}
	let shared = Arc::new(Shared::default());
	crate::autostart::renew();
	let appearance = crate::appearance::load(&crate::appearance::path(&config.identity));
	#[cfg(any(target_os = "linux", windows))]
	let pinned = Pinned::load(&config.identity);
	shared.update(|s| {
		s.opens_at_login = crate::autostart::is_registered();
		s.appearance = appearance;
		#[cfg(any(target_os = "linux", windows))]
		{
			s.panel_pinned = pinned.is_on();
		}
	});
	shared.listen(Arc::new(crate::desktop::poll_soon));
	let mut desktop = Desktop::install(Arc::clone(&shared));
	// Before the window can open, so its first frame is the right one.
	desktop.dress(appearance);
	let (jobs, worker) = daemon::spawn(config, Arc::clone(&shared))?;
	let handle = Handle { shared, jobs };
	CORE.with_borrow_mut(|core| {
		*core = Some(Core {
			handle: handle.clone(),
			worker: Some(worker),
			desktop,
			#[cfg(target_os = "macos")]
			widget: PUBLISH.get().map(Widget::new),
			#[cfg(any(target_os = "linux", windows))]
			pinned,
			seen: 0,
			was_fast: false,
			panel_open: false,
		});
	});
	Ok(handle)
}

/// The running core's handle.
pub fn handle() -> Option<Handle> {
	CORE.with_borrow(|core| core.as_ref().map(|core| core.handle.clone()))
}

/// The menu, for a right click on the item. A Linux desktop draws it itself.
#[cfg(any(target_os = "macos", windows))]
pub fn menu() -> Option<Rc<DesktopMenu>> {
	CORE.with_borrow(|core| core.as_ref().and_then(|core| core.desktop.menu()))
}

/// Whether the app has an item in the menu bar or the tray, so that it can
/// be found again with every window closed. Only Linux and Windows ask.
#[cfg(not(target_os = "macos"))]
pub fn has_item() -> bool {
	CORE.with(|cell| {
		// Asked while the core is at work, it has one: only the item calls in
		// then.
		cell.try_borrow().map_or(true, |core| {
			core.as_ref().is_some_and(|core| core.desktop.has_item())
		})
	})
}

/// Say which view the next guest to start draws. Linux and Windows hand each
/// guest its view with its plugin instead.
#[cfg(target_os = "macos")]
pub fn next_surface(surface: Surface) {
	NEXT.set(surface);
}

/// The view a starting guest draws. The one after it draws the window unless
/// the host says otherwise again.
pub fn take_surface() -> Surface {
	NEXT.replace(Surface::Window)
}

/// The host dropped the panel down or put it away. Its guest clears what it
/// held for the person, such as a half-typed passphrase, when it goes away.
pub fn set_panel_open(open: bool) {
	let changed = CORE.with_borrow_mut(|core| {
		let Some(core) = core.as_mut().filter(|core| core.panel_open != open) else {
			return false;
		};
		core.panel_open = open;
		if open {
			core.handle.send(Job::Refresh { moments: true }, None);
		} else {
			core.desktop.panel_closed();
		}
		core.handle.shared.update(|s| s.panel_open = open);
		true
	});
	if changed {
		crate::desktop::poll_soon();
	}
}

/// Whether the panel stays on the screen.
#[cfg(any(target_os = "linux", windows))]
pub fn is_panel_pinned() -> bool {
	CORE.with_borrow(|core| core.as_ref().is_some_and(|core| core.pinned.is_on()))
}

/// The host pinned the panel or let it go. It is kept for the next start.
#[cfg(any(target_os = "linux", windows))]
pub fn set_panel_pinned(on: bool) {
	CORE.with_borrow_mut(|core| {
		if let Some(core) = core.as_mut().filter(|core| core.pinned.is_on() != on) {
			core.pinned.set(on);
			core.handle.shared.update(|s| s.panel_pinned = on);
		}
	});
}

/// Where the person last moved the panel to: its top left corner.
#[cfg(windows)]
pub fn panel_place() -> Option<(i32, i32)> {
	CORE.with_borrow(|core| core.as_ref().and_then(|core| core.pinned.place()))
}

/// The person moved the panel here.
#[cfg(windows)]
pub fn set_panel_place(place: (i32, i32)) {
	CORE.with_borrow_mut(|core| {
		if let Some(core) = core.as_mut() {
			core.pinned.moved(place);
		}
	});
}

/// Do what a button in the widget asks for.
#[cfg(target_os = "macos")]
fn press(button: &str, age_seconds: u32) {
	CORE.with_borrow_mut(|core| {
		if let Some(core) = core.as_mut()
			&& let Some(action) = core
				.widget
				.as_mut()
				.and_then(|widget| widget.press(button, age_seconds))
		{
			core.act(action);
		}
	});
	crate::desktop::poll_soon();
}

/// Bring the menu bar up to date and act on what was chosen. Runs on the
/// UI thread whenever the worker, the item, or its menu wakes it.
///
/// Returns what the host has to do now that the core has finished: showing a
/// view for the first time starts its guest there and then, and the guest's
/// service asks this core for its handle.
#[must_use]
pub fn poll() -> Vec<Request> {
	// A wake queued before `stop` may still arrive, and a core already
	// polling picks up whatever woke it.
	let _ = CORE.try_with(|cell| {
		if let Ok(mut core) = cell.try_borrow_mut()
			&& let Some(core) = core.as_mut()
		{
			core.poll();
		}
	});
	crate::desktop::take_requests()
}

/// Stop the worker, which ends the owner session, and remove the status
/// item. Blocks for at most a couple of seconds, while the session locks.
pub fn stop() {
	let core = CORE.with_borrow_mut(Option::take);
	if let Some(mut core) = core {
		core.desktop.close();
		#[cfg(target_os = "macos")]
		if let Some(widget) = &mut core.widget {
			widget.close();
		}
		let Core { handle, worker, .. } = core;
		drop(handle);
		if let Some(worker) = worker {
			let _ = worker.join();
		}
	}
}

impl Core {
	fn poll(&mut self) {
		let mut refreshed = false;
		for action in self.desktop.drain() {
			refreshed |= self.act(action);
		}
		let shared = &self.handle.shared;
		if let Some(snapshot) = shared.snapshot_since(self.seen) {
			self.seen = snapshot.version;
			self.desktop.show(&snapshot);
			#[cfg(target_os = "macos")]
			if let Some(widget) = &mut self.widget {
				widget.show(&snapshot);
			}
		}
		if shared.take_open_window() {
			// Work from the menu needs the passphrase. The panel asks for it
			// too, so the window opens only when neither is there.
			if !self.panel_open {
				crate::desktop::ask(Request::Open);
			}
		}
		let fast = self.panel_open || self.desktop.is_open();
		shared.fast.store(fast, Ordering::Release);
		if fast && !self.was_fast && !refreshed {
			self.handle.send(Job::Refresh { moments: false }, None);
		}
		self.was_fast = fast;
	}

	/// Do what the person chose. Returns whether that looks again.
	fn act(&mut self, action: Action) -> bool {
		let job = match action {
			// The panel looks again itself, when the host says it is down.
			Action::Panel(anchor) => {
				crate::desktop::ask(Request::Panel(anchor));
				return false;
			}
			Action::Settle => {
				crate::desktop::ask(Request::Settle);
				return false;
			}
			Action::Menu => {
				crate::desktop::ask(Request::Menu);
				self.handle.send(Job::Refresh { moments: false }, None);
				return true;
			}
			Action::Open => {
				crate::desktop::ask(Request::Open);
				self.handle.send(Job::Refresh { moments: true }, None);
				return true;
			}
			Action::Save(minutes) => Job::Save(minutes),
			Action::Pause(minutes) => Job::Pause(minutes),
			Action::Resume => Job::Resume,
			Action::Settings(pane) => {
				crate::desktop::open_url(pane.url());
				return false;
			}
			Action::Quit => {
				crate::desktop::ask(Request::Quit);
				return false;
			}
		};
		self.handle.send(job, None);
		false
	}
}

/// Start the menu-bar core. The macOS host calls this once, on the main
/// thread, after `NSApplication` has finished launching; `cache` is a
/// directory for clips while they play. Returns 0, or -1 if it could not
/// start.
///
/// # Safety
///
/// `cache` must be null or a NUL-terminated UTF-8 path valid for the call.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "the Swift host calls this C entry point")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quant_desktop_start(cache: *const std::ffi::c_char) -> i32 {
	let cache = if cache.is_null() {
		std::env::temp_dir()
	} else {
		// SAFETY: the caller passes a NUL-terminated path valid for the call.
		let cache = unsafe { std::ffi::CStr::from_ptr(cache) };
		PathBuf::from(cache.to_string_lossy().into_owned())
	};
	match start(Config::from_env(cache)) {
		Ok(_) => 0,
		Err(error) => {
			eprintln!("quant: could not start: {error}");
			-1
		}
	}
}

/// Stop the menu-bar core before the app quits.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "the Swift host calls this C entry point")]
#[unsafe(no_mangle)]
pub extern "C" fn quant_desktop_stop() {
	stop();
}

/// Say that the next guest to start draws the panel.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "the Swift host calls this C entry point")]
#[unsafe(no_mangle)]
pub extern "C" fn quant_desktop_next_is_panel() {
	next_surface(Surface::Panel);
}

/// Say whether the panel is down.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "the Swift host calls this C entry point")]
#[unsafe(no_mangle)]
pub extern "C" fn quant_desktop_panel(open: bool) {
	set_panel_open(open);
}

/// Say how to show the widget. The host calls this before
/// [`quant_desktop_start`] when the app carries one.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "the Swift host calls this C entry point")]
#[unsafe(no_mangle)]
pub extern "C" fn quant_desktop_widget(publish: Publish) {
	PUBLISH.set(Some(publish));
}

/// Someone pressed `button` in the widget, `age_seconds` ago.
///
/// # Safety
///
/// `button` must be a NUL-terminated string valid for the call.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "the Swift host calls this C entry point")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quant_desktop_widget_press(
	button: *const std::ffi::c_char,
	age_seconds: u32,
) {
	// SAFETY: the caller passes a NUL-terminated string valid for the call.
	let button = unsafe { std::ffi::CStr::from_ptr(button) };
	press(&button.to_string_lossy(), age_seconds);
}
