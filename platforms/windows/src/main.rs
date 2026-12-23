//! whelmo on Windows: Win32 startup and event delivery for the same
//! `quant_app` guest the Mac and Linux show. The guest's capability
//! (`quant-desktop`) comes from `quant_service::window`, installed here
//! because Leptoskit's Windows registrant installs no plugins.
//!
//! The app stays in the tray with its window closed. The window and the quick
//! panel each have a guest, created the first time that view shows.
//!
//! Release builds are Windows-subsystem programs, so opening the window
//! opens no console beside it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
mod runtime;
#[cfg(target_os = "windows")]
mod shell;

#[cfg(target_os = "windows")]
mod generated {
	include!(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/../../.leptoskit/windows/registrant.rs"
	));
}

#[cfg(target_os = "windows")]
mod application {
	use std::cell::Cell;
	use std::cell::RefCell;
	use std::path::Path;
	use std::path::PathBuf;
	use std::rc::Rc;
	use std::time::Duration;
	use std::time::Instant;

	use leptoskit::native::Appearance;
	use leptoskit::native::RiveEnvironment;
	use leptoskit::wasm::WasmHost;
	use leptoskit::windows::WindowsBackend;
	use leptoskit::windows::WindowsWindow;
	use leptoskit::yoga::NodeId;
	use leptoskit_bridge_ffi::app::PluginHost;
	use quant_service::appearance::Opening;
	use quant_service::window;
	use quant_service::window::Anchor;
	use quant_service::window::Request;
	use quant_service::window::Surface;

	use super::runtime;
	use super::shell;

	type Host = Rc<RefCell<WasmHost<WindowsBackend>>>;
	type Mounted = Rc<Cell<Option<NodeId>>>;
	type Failure = Rc<RefCell<Option<Box<dyn std::error::Error>>>>;
	const WINDOW_SIZE: (i32, i32) = (900, 860);
	const PANEL_SIZE: (i32, i32) = (360, 616);
	/// How often a development session checks for a rebuilt guest.
	const DEVELOPMENT_POLL: Duration = Duration::from_millis(100);
	/// The app's folders under `%LOCALAPPDATA%`.
	const APPLICATION: &str = "dev.leptoskit.quant";

	pub(super) fn run() -> runtime::AppResult<()> {
		// The app keeps running in the tray, so opening it again has to bring
		// back this one, not start a second beside it. A preview is its own
		// app each time, and leaves the real one alone.
		if !is_preview() && shell::wake_other_copy() {
			return Ok(());
		}
		let shell = shell::Shell::new(is_preview())?;
		window::on_wake(shell.waker());
		let cache = cache_dir()?;
		if !is_preview() {
			window::start(&cache)?;
		}
		let mut app = App {
			wasm: runtime::guest("windows")?,
			cache,
			shell,
			failure: Rc::new(RefCell::new(None)),
			window: None,
			panel: None,
			development: None,
		};
		if window::is_panel_pinned() {
			app.show_panel(None)?;
		}
		let background = std::env::args().any(|argument| argument == window::BACKGROUND);
		if !(background && window::has_item()) {
			app.open_window()?;
		}
		let result = app.run();
		// Views first: their guests still call the core as they close.
		app.panel = None;
		app.window = None;
		// Ends the owner session.
		window::stop();
		result
	}

	/// Whether this is the design preview, whose guest holds made-up data. It
	/// has no tray icon, which would show the real app's state.
	fn is_preview() -> bool {
		option_env!("LEPTOSKIT_APP_TARGET").is_some_and(|target| target.ends_with("-preview"))
	}

	/// Where clips wait while they play:
	/// `%LOCALAPPDATA%\dev.leptoskit.quant\cache`.
	fn cache_dir() -> runtime::AppResult<PathBuf> {
		let local = std::env::var_os("LOCALAPPDATA")
			.map(PathBuf::from)
			.filter(|path| path.is_absolute())
			.ok_or("LOCALAPPDATA does not name a folder")?;
		let cache = local.join(APPLICATION).join("cache");
		std::fs::create_dir_all(&cache)?;
		Ok(cache)
	}

	/// The app: what its views share, and the views themselves.
	struct App {
		wasm: Vec<u8>,
		cache: PathBuf,
		shell: shell::Shell,
		failure: Failure,
		window: Option<Guest>,
		panel: Option<Guest>,
		/// Each guest `leptoskit dev` rebuilds, when it launched this app.
		development: Option<std::sync::mpsc::Receiver<Vec<u8>>>,
	}

	impl App {
		/// Sleep on native messages when idle, and see to the views and the
		/// core after each. Replies and the core's own wakes arrive as posted
		/// messages, so they end the wait too.
		fn run(&mut self) -> runtime::AppResult<()> {
			loop {
				self.pump();

				if let Some(error) = self.failure.take() {
					return Err(error);
				}

				// Without a tray icon, closing the window destroys it: there
				// is no other way back to the app.
				if self
					.window
					.as_ref()
					.is_some_and(|view| !view.window.is_open())
				{
					return Ok(());
				}

				let mut wait = None;

				for guest in [&self.window, &self.panel].into_iter().flatten() {
					wait = sooner(wait, guest.turn()?);
				}

				for request in window::poll() {
					match request {
						Request::Open => {
							self.dismiss_panel();
							self.open_window()?;
						}
						Request::Panel(item) => self.toggle_panel(item)?,
						Request::ClosePanel => self.dismiss_panel(),
						Request::Pin(on) => self.pin_panel(on)?,
						Request::Menu => {
							self.dismiss_panel();
							self.shell.show_menu();
						}
						Request::Settle => {}
						Request::Quit => return Ok(()),
					}
				}

				if let (Some(guests), Some(view)) = (&self.development, &self.window) {
					if let Some(wasm) = guests.try_iter().last()
						&& let Err(error) = view.reload(&self.cache, &wasm)
					{
						eprintln!("leptoskit dev: {error}");
					}
					wait = sooner(wait, Some(DEVELOPMENT_POLL));
				}

				shell::wait(wait)?;
			}
		}

		/// Hand out the thread's messages. One view hands them out for both,
		/// and Tab and Escape belong to the one in front.
		fn pump(&self) {
			let open = || {
				[&self.panel, &self.window]
					.into_iter()
					.flatten()
					.filter(|guest| guest.window.is_open())
			};
			match open()
				.find(|guest| guest.window.is_active())
				.or_else(|| open().next())
			{
				Some(guest) => guest.window.pump_messages(),
				None => shell::pump(),
			}
		}

		fn open_window(&mut self) -> runtime::AppResult<()> {
			if self.window.is_none() {
				let guest = self.start(Surface::Window, "whelmo", WINDOW_SIZE)?;
				shell::keep_in_tray(&guest.window)?;
				self.development = leptoskit::codepush::dev::follow_environment(&self.wasm);
				self.window = Some(guest);
			}
			if let Some(guest) = &self.window {
				guest.window.show();
				shell::bring_forward(&guest.window);
				window::set_window_open(true);
			}
			Ok(())
		}

		fn toggle_panel(&mut self, item: Option<Anchor>) -> runtime::AppResult<()> {
			if self
				.panel
				.as_ref()
				.is_some_and(|guest| shell::is_visible(&guest.window))
			{
				self.close_panel();
				return Ok(());
			}
			self.show_panel(item)?;
			if let Some(guest) = &self.panel {
				shell::bring_forward(&guest.window);
			}
			Ok(())
		}

		/// Show the panel beside the tray icon or, pinned, where it was left.
		fn show_panel(&mut self, item: Option<Anchor>) -> runtime::AppResult<()> {
			window::set_panel_open(true);
			if self.panel.is_none() {
				let guest = self.start(Surface::Panel, "whelmo quick panel", PANEL_SIZE)?;
				shell::make_panel(&guest.window)?;
				self.panel = Some(guest);
			}
			if let Some(guest) = &self.panel {
				// It may still have the title bar it was pinned with.
				shell::pin(&guest.window, false)?;
				shell::hang(&guest.window, item, PANEL_SIZE)?;
				if window::is_panel_pinned() {
					shell::pin(&guest.window, true)?;
					if let Some(place) = window::panel_place() {
						shell::put_back(&guest.window, place)?;
					}
				}
				guest.window.show();
			}
			Ok(())
		}

		/// Keep the panel on the screen, or let it go again.
		fn pin_panel(&self, on: bool) -> runtime::AppResult<()> {
			window::set_panel_pinned(on);
			if let Some(guest) = &self.panel {
				shell::pin(&guest.window, on)?;
			}
			Ok(())
		}

		/// The person turned to something else, so put the panel away unless
		/// it is pinned.
		fn dismiss_panel(&self) {
			if !window::is_panel_pinned() {
				self.close_panel();
			}
		}

		/// Put the panel away, which also lets go of a pinned one: it hangs
		/// from the tray icon the next time.
		fn close_panel(&self) {
			if let Some(guest) = &self.panel
				&& shell::is_visible(&guest.window)
			{
				shell::hide(&guest.window);
				window::set_panel_pinned(false);
				window::set_panel_open(false);
			}
		}

		fn start(
			&self,
			surface: Surface,
			title: &str,
			size: (i32, i32),
		) -> runtime::AppResult<Guest> {
			Guest::start(&self.wasm, &self.cache, &self.failure, surface, title, size)
		}
	}

	/// The shorter of two waits, where `None` is for ever.
	fn sooner(first: Option<Duration>, second: Option<Duration>) -> Option<Duration> {
		match (first, second) {
			(Some(first), Some(second)) => Some(first.min(second)),
			(first, second) => first.or(second),
		}
	}

	/// One view: a window and the guest that draws it.
	struct Guest {
		host: Host,
		plugins: RefCell<PluginHost>,
		window: Rc<WindowsWindow>,
		mounted: Mounted,
		surface: Surface,
		opening: Opening,
		/// Whether the guest shows the kept choice of light or dark itself.
		/// Until then its first frames borrow the system's place for it.
		opened: Cell<bool>,
		frames: Cell<Frames>,
	}

	/// Active scenes use a capped 60 Hz deadline; no timer survives
	/// minimization, focus loss, or reduced motion.
	#[derive(Clone, Copy)]
	struct Frames {
		deadline: Instant,
		previous: Option<Instant>,
		pending: bool,
	}

	impl Frames {
		fn idle() -> Self {
			Self {
				deadline: Instant::now(),
				previous: None,
				pending: false,
			}
		}
	}

	impl Guest {
		fn start(
			wasm: &[u8],
			cache: &Path,
			failure: &Failure,
			surface: Surface,
			title: &str,
			(width, height): (i32, i32),
		) -> runtime::AppResult<Self> {
			let window = Rc::new(WindowsWindow::new(title, width, height)?);
			let mut backend = WindowsBackend::new()?;
			backend.set_dpi(window.dpi());
			let mut app = WasmHost::new(backend, wasm)?;

			if let Err(error) = app.enable_timers() {
				eprintln!("leptoskit: timers unavailable: {error}");
			}

			super::generated::configure(&mut app);
			let mut plugins = PluginHost::new(shell::wake);
			if !is_preview() {
				plugins.install_async(&mut app, window::plugin(cache, surface)?)?;
			}
			let opening = Opening::new(WindowsWindow::is_dark_mode());
			app.set_dark_mode(opening.dark());
			let (width, height) = window.client_size()?;
			app.start(width, height)?;

			let root = app
				.surface()
				.root()
				.ok_or("the application committed no root")?;
			window.mount(app.surface().backend(), root)?;

			let mounted = Rc::new(Cell::new(Some(root)));
			let host = Rc::new(RefCell::new(app));
			install_events(&host, &window, &mounted, failure);
			install_viewport(&host, &window, &mounted, failure);
			Ok(Self {
				host,
				plugins: RefCell::new(plugins),
				window,
				mounted,
				surface,
				opened: Cell::new(opening.follows_system()),
				opening,
				frames: Cell::new(Frames::idle()),
			})
		}

		/// Let the guest read its timers and replies and draw what changed.
		/// Returns how long until it next needs that, or `None` for not until
		/// a message comes.
		fn turn(&self) -> runtime::AppResult<Option<Duration>> {
			self.host
				.borrow_mut()
				.pump_timers()
				.map(|_| ())
				.and_then(|()| self.plugins.borrow_mut().pump(&mut self.host.borrow_mut()))?;

			if !self.opened.get() && self.host.borrow().surface().appearance() != Appearance::System
			{
				self.host.borrow_mut().set_dark_mode(self.opening.system());
				self.opened.set(true);
			}

			remount(&self.window, &self.host.borrow(), &self.mounted)?;

			let interval = Duration::from_nanos(1_000_000_000 / 60);
			let mut frames = self.frames.get();
			let now = Instant::now();

			if !frames.pending || now >= frames.deadline {
				let elapsed = frames
					.previous
					.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
				frames.pending = self.host.borrow_mut().tick_rive(
					elapsed,
					RiveEnvironment {
						scale: self.window.dpi() as f32 / 96.0,
						active: self.window.is_active(),
						reduced_motion: !self.window.animations_enabled()?,
					},
				)?;
				frames.previous = frames.pending.then_some(now);
				frames.deadline = now + interval;
				self.frames.set(frames);
			}

			let frame = frames
				.pending
				.then(|| frames.deadline.saturating_duration_since(Instant::now()));
			Ok(sooner(frame, self.host.borrow().next_timer_deadline()))
		}

		/// A guest that fails to load leaves the running one, and its plugins,
		/// as they were.
		fn reload(&self, cache: &Path, wasm: &[u8]) -> runtime::AppResult<()> {
			{
				let host = &mut *self.host.borrow_mut();
				let plugins = &mut *self.plugins.borrow_mut();
				host.replace_guest(wasm)?;
				// Calls the old guest made answer no one now, and its
				// capability is shut down with them; the new guest gets a fresh
				// one.
				plugins.reset();
				super::generated::configure(host);
				if !is_preview() {
					plugins.install_async(host, window::plugin(cache, self.surface)?)?;
				}
				let (width, height) = self.window.client_size()?;
				host.start(width, height)?;
				host.pump_timers()?;
			}
			remount(&self.window, &self.host.borrow(), &self.mounted)?;
			self.frames.set(Frames::idle());
			eprintln!("leptoskit dev: reloaded");
			Ok(())
		}
	}

	fn install_events(
		host: &Host,
		window: &Rc<WindowsWindow>,
		mounted: &Mounted,
		failure: &Failure,
	) {
		let (weak, weak_window) = (Rc::downgrade(host), Rc::downgrade(window));
		let event_mounted = Rc::clone(mounted);
		let event_failure = Rc::clone(failure);
		let listener = Rc::new(move |node, event| {
			let (Some(host), Some(window)) = (weak.upgrade(), weak_window.upgrade()) else {
				return;
			};

			if !window.is_open() {
				return;
			}

			let dispatch = host.borrow_mut().dispatch(node, &event);
			let result = dispatch
				.map(|_| ())
				.map_err(|error| -> Box<dyn std::error::Error> { error.into() })
				.and_then(|()| remount(&window, &host.borrow(), &event_mounted));

			if let Err(error) = result {
				event_failure.replace(Some(error));
			}
		});
		host.borrow_mut()
			.update_backend(|backend| backend.set_event_listener(listener));
	}

	fn install_viewport(
		host: &Host,
		window: &Rc<WindowsWindow>,
		mounted: &Mounted,
		failure: &Failure,
	) {
		let mounted = Rc::clone(mounted);
		let (weak, weak_window) = (Rc::downgrade(host), Rc::downgrade(window));
		let resize_failure = Rc::clone(failure);
		let previous_dpi = Cell::new(window.dpi());
		window.set_resize_listener(Rc::new(move |width, height, dpi| {
			let (Some(host), Some(window)) = (weak.upgrade(), weak_window.upgrade()) else {
				return;
			};

			if !window.is_open() {
				return;
			}

			update_viewport(&host, &previous_dpi, (width, height, dpi));

			if let Err(error) = remount(&window, &host.borrow(), &mounted) {
				resize_failure.replace(Some(error));
			}
		}));
	}

	fn update_viewport(host: &Host, previous_dpi: &Cell<u32>, size: (f32, f32, u32)) {
		let (width, height, dpi) = size;
		let mut host = host.borrow_mut();

		if previous_dpi.replace(dpi) != dpi {
			host.update_backend(|backend| backend.set_dpi(dpi));
		}

		host.set_viewport(width, height);
	}

	/// A guest may replace its root while responding to an event or viewport.
	fn remount(
		window: &WindowsWindow,
		host: &WasmHost<WindowsBackend>,
		mounted: &Cell<Option<NodeId>>,
	) -> runtime::AppResult<()> {
		if !window.is_open() {
			return Ok(());
		}

		let root = host
			.surface()
			.root()
			.ok_or("the application committed no root")?;

		if mounted.get() != Some(root) {
			window.mount(host.surface().backend(), root)?;
			mounted.set(Some(root));
		}

		Ok(())
	}
}

#[cfg(target_os = "windows")]
fn main() -> runtime::AppResult<()> {
	application::run()
}

#[cfg(not(target_os = "windows"))]
fn main() {
	eprintln!("build the Windows runner on Windows with `scripts/build-windows.ps1 windows`");
	std::process::exit(1);
}
