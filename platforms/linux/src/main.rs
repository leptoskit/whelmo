//! whelmo on Linux: GTK startup and event delivery for the same `quant_app`
//! guest the Mac shows. The guest's capability (`quant-desktop`) comes from
//! `quant_service::window`, installed here because the generated registrant
//! only knows plugins that `native.plugins` names.
//!
//! The app stays in the tray with its window closed. The window and the quick
//! panel each have a guest, created the first time that view shows. A desktop
//! without a tray has no way back to a closed window, so there closing it
//! quits, as it always did.

#[cfg(target_os = "linux")]
mod runtime;

#[cfg(target_os = "linux")]
mod generated {
	include!(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/../../.leptoskit/linux/registrant.rs"
	));
}

#[cfg(target_os = "linux")]
mod application {
	use std::cell::Cell;
	use std::cell::RefCell;
	use std::path::Path;
	use std::path::PathBuf;
	use std::rc::Rc;
	use std::rc::Weak;
	use std::sync::atomic::AtomicBool;
	use std::sync::atomic::Ordering;
	use std::time::Duration;

	use leptoskit::gtk::GtkBackend;
	use leptoskit::gtk::gtk;
	use leptoskit::gtk::gtk::gio;
	use leptoskit::gtk::gtk::prelude::*;
	use leptoskit::native::Appearance;
	use leptoskit::native::RiveEnvironment;
	use leptoskit::wasm::WasmHost;
	use leptoskit_bridge_ffi::app::PluginHost;
	use quant_service::appearance::Opening;
	use quant_service::window;
	use quant_service::window::Request;
	use quant_service::window::Surface;

	use super::runtime;

	type Host = Rc<RefCell<WasmHost<GtkBackend>>>;
	type Plugins = Rc<RefCell<PluginHost>>;
	/// The identity the app answers to on the session bus, and its folders'
	/// name.
	const APPLICATION: &str = "dev.leptoskit.quant";
	const WINDOW_SIZE: (i32, i32) = (900, 860);
	const PANEL_SIZE: (i32, i32) = (360, 616);
	/// Shows the quick panel instead of the window, for a keyboard shortcut in
	/// the desktop's settings. Some desktops have no tray to click.
	const PANEL: &str = "--panel";
	const PANEL_ACTION: &str = "panel";
	/// How often a development session checks for a rebuilt guest.
	const DEVELOPMENT_POLL: Duration = Duration::from_millis(100);
	/// How often a new window checks that its guest has heard the kept choice
	/// of light or dark.
	const APPEARANCE_POLL: Duration = Duration::from_millis(100);
	/// The portal's names for the desktop's light or dark setting.
	const APPEARANCE: &str = "org.freedesktop.appearance";
	const COLOR_SCHEME: &str = "color-scheme";

	pub(super) fn run() -> runtime::AppResult<()> {
		gtk::init()?;
		let asked = |name: &str| std::env::args().any(|argument| argument == name);
		// The app keeps running in the tray, so opening it again has to bring
		// back this one, not start a second beside it. A preview is its own
		// app each time, and leaves the real one alone.
		let instance = (!is_preview())
			.then(|| gio::Application::new(Some(APPLICATION), gio::ApplicationFlags::empty()));
		if let Some(instance) = &instance {
			// Before registering, which is when others learn of it.
			let panel = gio::SimpleAction::new(PANEL_ACTION, None);
			panel.connect_activate(|_, _| {
				if let Some(app) = App::running() {
					app.toggle_panel();
				}
			});
			instance.add_action(&panel);
			instance.connect_activate(|_| {
				if let Some(app) = App::running() {
					app.open_window();
				}
			});
			if let Err(error) = instance.register(gio::Cancellable::NONE) {
				eprintln!("quant: only one copy can run, and that could not be checked: {error}");
			}
			if instance.is_registered() && instance.is_remote() {
				if asked(PANEL) {
					instance.activate_action(PANEL_ACTION, None);
				} else {
					instance.activate();
				}
				// The request goes out before this copy ends.
				if let Some(bus) = instance.dbus_connection() {
					bus.flush_sync(gio::Cancellable::NONE)?;
				}
				return Ok(());
			}
		}

		let context = leptoskit_bridge_ffi::app::desktop_context(APPLICATION)?;
		window::on_wake(wake);
		if !is_preview() {
			window::start(&context.cache_dir)?;
		}
		let app = Rc::new(App {
			wasm: runtime::guest("linux")?,
			cache: context.cache_dir,
			portal: settings_portal(),
			running: gtk::glib::MainLoop::new(None, false),
			failure: RefCell::new(None),
			window: RefCell::new(None),
			panel: RefCell::new(None),
		});
		APP.with(|slot| slot.replace(Rc::downgrade(&app)));

		if asked(PANEL) || window::is_panel_pinned() {
			app.toggle_panel();
		}
		if !asked(PANEL) && !(asked(window::BACKGROUND) && window::has_item()) {
			app.open_window();
		}
		app.poll();
		if app.failure.borrow().is_none() {
			app.running.run();
		}

		app.window.take();
		app.panel.take();
		// Ends the owner session.
		window::stop();
		match app.failure.take() {
			Some(error) => Err(error),
			None => Ok(()),
		}
	}

	thread_local! {
		static APP: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
	}

	/// Whether this is the design preview, whose guest holds made-up data. It
	/// has no tray item, which would show the real app's state.
	fn is_preview() -> bool {
		option_env!("LEPTOSKIT_APP_TARGET").is_some_and(|target| target.ends_with("-preview"))
	}

	/// Runs on worker and runtime threads when a guest has a reply waiting or
	/// the core has something to do, and has the GTK thread see to it. The idle
	/// source runs from the main loop, never inside a borrow of a host. Wakes
	/// coalesce until it runs.
	fn wake() {
		static QUEUED: AtomicBool = AtomicBool::new(false);
		if QUEUED.swap(true, Ordering::AcqRel) {
			return;
		}
		gtk::glib::idle_add_once(|| {
			QUEUED.store(false, Ordering::Release);
			if let Some(app) = App::running() {
				app.poll();
			}
		});
	}

	/// The app: what its views share, and the views themselves.
	struct App {
		wasm: Vec<u8>,
		cache: PathBuf,
		portal: Option<gio::DBusProxy>,
		running: gtk::glib::MainLoop,
		failure: RefCell<Option<Box<dyn std::error::Error>>>,
		window: RefCell<Option<Rc<Guest>>>,
		panel: RefCell<Option<Rc<Guest>>>,
	}

	impl App {
		/// The app this thread runs, once it is up.
		fn running() -> Option<Rc<Self>> {
			APP.with(|app| app.borrow().upgrade())
		}

		/// Let the guests read their replies, and do what the core asks.
		fn poll(self: &Rc<Self>) {
			for view in [&self.window, &self.panel] {
				let guest = view.borrow().clone();
				if let Some(guest) = guest {
					guest.wake.arm();
				}
			}
			for request in window::poll() {
				match request {
					Request::Open => {
						self.dismiss_panel();
						self.open_window();
					}
					// The desktop draws the item and its menu, and never says
					// where the item is.
					Request::Panel(_) => self.toggle_panel(),
					Request::Settle | Request::Menu => {}
					Request::ClosePanel => self.dismiss_panel(),
					Request::Pin(on) => self.pin_panel(on),
					Request::Quit => self.running.quit(),
				}
			}
		}

		/// A view that stops with an error takes the app with it, as a crash
		/// would, and `run` reports why.
		fn fail(&self, error: Box<dyn std::error::Error>) {
			self.failure.replace(Some(error));
			self.running.quit();
		}

		fn open_window(self: &Rc<Self>) {
			let open = self.window.borrow().clone();
			if let Some(guest) = open {
				guest.window.present();
				return;
			}
			let guest = match Guest::start(self, Surface::Window, "whelmo", WINDOW_SIZE) {
				Ok(guest) => guest,
				Err(error) => return self.fail(error),
			};
			guest
				.window
				.connect_visible_notify(|view| window::set_window_open(view.is_visible()));
			let app = Rc::downgrade(self);
			guest.window.connect_close_request(move |view| {
				if window::has_item() {
					// Its guest stays, so it comes back as it was left.
					view.set_visible(false);
					return gtk::glib::Propagation::Stop;
				}
				if let Some(app) = app.upgrade() {
					app.running.quit();
				}
				gtk::glib::Propagation::Proceed
			});
			window::set_window_open(true);
			guest.follow_development(self);
			self.window.replace(Some(guest));
		}

		fn toggle_panel(self: &Rc<Self>) {
			let open = self.panel.borrow().clone();
			match open {
				Some(guest) if guest.window.is_visible() => self.close_panel(),
				Some(guest) => {
					window::set_panel_open(true);
					guest.window.present();
				}
				None => self.make_panel(),
			}
		}

		/// The quick panel is a plain small window without a frame. GTK leaves
		/// its place to the desktop, and Wayland gives an app no say in it.
		fn make_panel(self: &Rc<Self>) {
			window::set_panel_open(true);
			let guest = match Guest::start(self, Surface::Panel, "whelmo quick panel", PANEL_SIZE) {
				Ok(guest) => guest,
				Err(error) => return self.fail(error),
			};
			let view = &guest.window;
			view.set_decorated(window::is_panel_pinned());
			view.set_resizable(false);
			// A click anywhere else takes the focus, and puts it away.
			let app = Rc::downgrade(self);
			let had_focus = Cell::new(false);
			view.connect_is_active_notify(move |view| {
				if view.is_active() {
					had_focus.set(true);
				} else if had_focus.replace(false)
					&& let Some(app) = app.upgrade()
				{
					app.dismiss_panel();
				}
			});
			let app = Rc::downgrade(self);
			view.connect_close_request(move |_| {
				if let Some(app) = app.upgrade() {
					app.close_panel();
				}
				gtk::glib::Propagation::Stop
			});
			let app = Rc::downgrade(self);
			let keys = gtk::EventControllerKey::new();
			keys.connect_key_pressed(move |_, key, _, _| {
				match app.upgrade() {
					Some(app) if key == gtk::gdk::Key::Escape => {
						app.dismiss_panel();
						gtk::glib::Propagation::Stop
					}
					_ => gtk::glib::Propagation::Proceed,
				}
			});
			view.add_controller(keys);
			self.panel.replace(Some(guest));
		}

		/// Keep the panel on the screen, or let it go again. Pinned, it gets
		/// the desktop's own title bar: that moves and closes it, and its menu
		/// is where a desktop offers to keep a window above the others, which
		/// GTK leaves to it.
		fn pin_panel(&self, on: bool) {
			window::set_panel_pinned(on);
			if let Some(guest) = &*self.panel.borrow() {
				guest.window.set_decorated(on);
			}
		}

		/// The person turned to something else, so put the panel away unless
		/// it is pinned.
		fn dismiss_panel(&self) {
			if !window::is_panel_pinned() {
				self.close_panel();
			}
		}

		/// Put the panel away, which also lets go of a pinned one.
		fn close_panel(&self) {
			let open = self.panel.borrow().clone();
			if let Some(guest) = open.filter(|guest| guest.window.is_visible()) {
				guest.window.set_visible(false);
				self.pin_panel(false);
				window::set_panel_open(false);
				// Nothing else would ever end a preview with no window.
				if is_preview() && self.window.borrow().is_none() {
					self.running.quit();
				}
			}
		}
	}

	/// One view: a GTK window and the guest that draws it.
	struct Guest {
		host: Host,
		plugins: Plugins,
		window: gtk::Window,
		surface: Surface,
		frames: Rc<RiveFrames>,
		wake: Rc<GuestWake>,
		motion: RefCell<Option<(gtk::Settings, gtk::glib::SignalHandlerId)>>,
	}

	impl Guest {
		fn start(
			app: &Rc<App>,
			surface: Surface,
			title: &str,
			(width, height): (i32, i32),
		) -> runtime::AppResult<Rc<Self>> {
			let mut host = WasmHost::new(GtkBackend::new(), &app.wasm)?;

			if let Err(error) = host.enable_timers() {
				eprintln!("leptoskit: timers unavailable: {error}");
			}

			super::generated::configure(&mut host);
			let mut plugins = PluginHost::new(wake);
			super::generated::plugins(&mut plugins, &mut host)?;
			if !is_preview() {
				plugins.install_async(&mut host, window::plugin(&app.cache, surface)?)?;
			}
			let opening = Opening::new(system_is_dark(app.portal.as_ref()));
			host.set_dark_mode(opening.dark());
			host.start(width as f32, height as f32)?;

			let host = Rc::new(RefCell::new(host));
			let plugins = Rc::new(RefCell::new(plugins));
			let window = host
				.borrow()
				.surface()
				.backend()
				.create_window(title, width, height);
			let frames = Rc::new(RiveFrames {
				host: Rc::downgrade(&host),
				window: window.downgrade(),
				app: Rc::downgrade(app),
				callback: RefCell::new(None),
				previous: Cell::new(None),
				deadline: Cell::new(0),
			});
			let wake = Rc::new(GuestWake {
				host: Rc::downgrade(&host),
				plugins: Rc::downgrade(&plugins),
				app: Rc::downgrade(app),
				source: RefCell::new(None),
			});
			install_events(app, &host, &frames, &wake);
			install_viewport(&host, &window, &frames, &wake);
			install_appearance(&host, app.portal.as_ref(), opening);
			let motion = install_rive_environment(&window, &frames);
			wake.arm();
			frames.request();
			Ok(Rc::new(Self {
				host,
				plugins,
				window,
				surface,
				frames,
				wake,
				motion: RefCell::new(Some(motion)),
			}))
		}

		/// Swaps in each guest `leptoskit dev` rebuilds, when it launched this
		/// debug build. The window and its unchanged widgets stay as they are.
		fn follow_development(self: &Rc<Self>, app: &Rc<App>) {
			let Some(guests) = leptoskit::codepush::dev::follow_environment(&app.wasm) else {
				return;
			};
			let weak = Rc::downgrade(self);
			let cache = app.cache.clone();
			gtk::glib::timeout_add_local(DEVELOPMENT_POLL, move || {
				let Some(guest) = weak.upgrade() else {
					return gtk::glib::ControlFlow::Break;
				};

				if let Some(wasm) = guests.try_iter().last() {
					if let Err(error) = guest.reload(&cache, &wasm) {
						eprintln!("leptoskit dev: {error}");
					} else {
						guest.frames.stop();
						guest.frames.request();
						guest.wake.arm();
					}
				}

				gtk::glib::ControlFlow::Continue
			});
		}

		/// A guest that fails to load leaves the running one, and its plugins,
		/// as they were.
		fn reload(&self, cache: &Path, wasm: &[u8]) -> runtime::AppResult<()> {
			let host = &mut *self.host.borrow_mut();
			let plugins = &mut *self.plugins.borrow_mut();
			host.replace_guest(wasm)?;
			// Calls the old guest made answer no one now, and its capability is
			// shut down with them; the new guest gets a fresh one.
			plugins.reset();
			super::generated::configure(host);
			super::generated::plugins(plugins, host)?;
			if !is_preview() {
				plugins.install_async(host, window::plugin(cache, self.surface)?)?;
			}
			let viewport = host.surface().viewport();
			host.start(viewport.width, viewport.height)?;
			host.pump_timers()?;
			eprintln!("leptoskit dev: reloaded");
			Ok(())
		}
	}

	impl Drop for Guest {
		fn drop(&mut self) {
			self.frames.stop();
			self.wake.stop();
			if let Some((settings, listener)) = self.motion.take() {
				settings.disconnect(listener);
			}
		}
	}

	fn install_events(app: &Rc<App>, host: &Host, frames: &Rc<RiveFrames>, wake: &Rc<GuestWake>) {
		let weak = Rc::downgrade(host);
		let app = Rc::downgrade(app);
		let frames = Rc::clone(frames);
		let wake = Rc::clone(wake);
		host.borrow()
			.surface()
			.backend()
			.set_event_listener(move |node, event| {
				let (Some(app), Some(host)) = (app.upgrade(), weak.upgrade()) else {
					return;
				};

				if app.failure.borrow().is_some() {
					return;
				}

				let result = host.borrow_mut().dispatch(node, &event);

				if let Err(error) = result {
					app.fail(error.into());
				} else {
					frames.request();
					wake.arm();
				}
			});
	}

	fn install_viewport(
		host: &Host,
		window: &gtk::Window,
		frames: &Rc<RiveFrames>,
		wake: &Rc<GuestWake>,
	) {
		let weak = Rc::downgrade(host);
		let resized = Rc::clone(frames);
		let resize_wake = Rc::clone(wake);
		host.borrow()
			.surface()
			.backend()
			.set_resize_listener(move |width, height| {
				if let Some(host) = weak.upgrade() {
					host.borrow_mut().set_viewport(width, height);
					resized.request();
					resize_wake.arm();
				}
			});
		let weak = Rc::downgrade(host);
		let frames = Rc::clone(frames);
		let scale_wake = Rc::clone(wake);
		window.connect_scale_factor_notify(move |_| {
			if let Some(host) = weak.upgrade() {
				host.borrow_mut().refresh_text_measurer();
				frames.request();
				scale_wake.arm();
			}
		});
	}

	/// Lets the guest read due timers and plugin replies, then keeps one GTK
	/// timeout at the guest timer's next deadline. It is rearmed only while a
	/// timer waits, so an idle app has no timer source at all.
	struct GuestWake {
		host: Weak<RefCell<WasmHost<GtkBackend>>>,
		plugins: Weak<RefCell<PluginHost>>,
		app: Weak<App>,
		source: RefCell<Option<gtk::glib::SourceId>>,
	}

	impl GuestWake {
		fn stop(&self) {
			if let Some(source) = self.source.take() {
				source.remove();
			}
		}

		fn arm(self: &Rc<Self>) {
			self.stop();

			let Some(host) = self.host.upgrade() else {
				return;
			};
			let mut result = host.borrow_mut().pump_timers().map(|_| ());

			if let (Ok(()), Some(plugins)) = (&result, self.plugins.upgrade()) {
				result = plugins.borrow_mut().pump(&mut host.borrow_mut());
			}

			if let Err(error) = result {
				if let Some(app) = self.app.upgrade() {
					app.fail(error.into());
				}

				return;
			}

			let Some(deadline) = host.borrow().next_timer_deadline() else {
				return;
			};
			let delay = deadline.max(Duration::from_millis(1));
			let weak = Rc::downgrade(self);
			let source = gtk::glib::timeout_add_local_once(delay, move || {
				let Some(owner) = weak.upgrade() else {
					return;
				};
				owner.source.borrow_mut().take();
				owner.arm();
			});
			self.source.replace(Some(source));
		}
	}

	/// The GTK frame clock drives visible scenes, with no polling source while
	/// idle.
	struct RiveFrames {
		host: Weak<RefCell<WasmHost<GtkBackend>>>,
		window: gtk::glib::WeakRef<gtk::Window>,
		app: Weak<App>,
		callback: RefCell<Option<gtk::TickCallbackId>>,
		previous: Cell<Option<i64>>,
		deadline: Cell<i64>,
	}

	impl RiveFrames {
		fn stop(&self) {
			if let Some(callback) = self.callback.take() {
				callback.remove();
			}

			self.previous.set(None);
			self.deadline.set(0);
		}

		fn request(self: &Rc<Self>) {
			let Some(window) = self.window.upgrade() else {
				self.stop();

				return;
			};

			let failed = self
				.app
				.upgrade()
				.is_none_or(|app| app.failure.borrow().is_some());

			if !window.is_mapped() || !window.is_active() || failed {
				self.stop();

				return;
			}

			if self.callback.borrow().is_some() {
				return;
			}

			let Some(host) = self.host.upgrade() else {
				return;
			};

			if !host.borrow().has_rive_players() {
				return;
			}

			let weak = Rc::downgrade(self);
			let callback = window.add_tick_callback(move |window, clock| {
				let Some(owner) = weak.upgrade() else {
					return gtk::glib::ControlFlow::Break;
				};
				let Some(host) = owner.host.upgrade() else {
					return gtk::glib::ControlFlow::Break;
				};
				let now = clock.frame_time();
				// High-refresh displays still rasterize at most 60
				// frames/second.
				if now + 500 < owner.deadline.get() {
					return gtk::glib::ControlFlow::Continue;
				}
				owner.deadline.set(if owner.deadline.get() == 0 {
					now + 16_667
				} else {
					(owner.deadline.get() + 16_667).max(now + 1_000)
				});

				let elapsed = owner
					.previous
					.replace(Some(now))
					.map_or(Duration::ZERO, |last| {
						Duration::from_micros(now.saturating_sub(last).max(0) as u64)
					});
				let result = host.borrow_mut().tick_rive(
					elapsed,
					RiveEnvironment {
						scale: window.scale_factor() as f32,
						active: window.is_mapped() && window.is_active(),
						reduced_motion: !window.settings().is_gtk_enable_animations(),
					},
				);
				match result {
					Ok(true) => gtk::glib::ControlFlow::Continue,
					result => {
						owner.callback.take();
						owner.previous.set(None);
						owner.deadline.set(0);
						if let (Err(error), Some(app)) = (result, owner.app.upgrade()) {
							app.fail(error.into());
						}

						gtk::glib::ControlFlow::Break
					}
				}
			});
			self.callback.replace(Some(callback));
		}
	}

	/// The settings portal GNOME, KDE and other desktops share. `None` where
	/// there is no session bus.
	fn settings_portal() -> Option<gio::DBusProxy> {
		gio::DBusProxy::for_bus_sync(
			gio::BusType::Session,
			gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
			None,
			"org.freedesktop.portal.Desktop",
			"/org/freedesktop/portal/desktop",
			"org.freedesktop.portal.Settings",
			gio::Cancellable::NONE,
		)
		.ok()
	}

	/// The portal's colour scheme: dark, light, or no preference.
	fn scheme(value: &gtk::glib::Variant) -> Option<bool> {
		let mut value = value.clone();
		while let Some(inner) = value.as_variant() {
			value = inner;
		}
		match value.get::<u32>() {
			Some(1) => Some(true),
			Some(2) => Some(false),
			_ => None,
		}
	}

	/// Whether the desktop is set to dark, or its theme is a dark one.
	fn system_is_dark(portal: Option<&gio::DBusProxy>) -> bool {
		const WAIT_MS: i32 = 500;
		let asked = portal.and_then(|portal| {
			let reply = portal
				.call_sync(
					"Read",
					Some(&(APPEARANCE, COLOR_SCHEME).to_variant()),
					gio::DBusCallFlags::NONE,
					WAIT_MS,
					gio::Cancellable::NONE,
				)
				.ok()?;
			scheme(&reply.try_child_value(0)?)
		});
		asked.unwrap_or_else(|| {
			gtk::Settings::default().is_some_and(|settings| {
				settings.is_gtk_application_prefer_dark_theme()
					|| settings
						.gtk_theme_name()
						.is_some_and(|name| name.to_ascii_lowercase().ends_with("-dark"))
			})
		})
	}

	/// Follows the desktop's setting as it changes. The person's own choice in
	/// the window wins over it, and the surface keeps the two apart.
	fn install_appearance(host: &Host, portal: Option<&gio::DBusProxy>, opening: Opening) {
		if let Some(portal) = portal {
			let weak = Rc::downgrade(host);
			portal.connect_local("g-signal", false, move |values| {
				let signal = values.get(2)?.get::<String>().ok()?;
				let change = values.get(3)?.get::<gtk::glib::Variant>().ok()?;
				let named = |at, name| {
					change
						.try_child_value(at)
						.is_some_and(|value| value.str() == Some(name))
				};
				if signal == "SettingChanged"
					&& named(0, APPEARANCE)
					&& named(1, COLOR_SCHEME)
					&& let Some(host) = weak.upgrade()
				{
					let dark = change.try_child_value(2).and_then(|value| scheme(&value));
					host.borrow_mut().set_dark_mode(dark.unwrap_or(false));
				}
				None
			});
		}

		if opening.follows_system() {
			return;
		}
		// The first frames borrowed the system's place for the kept choice.
		// Give it back once the guest shows that choice itself.
		let weak = Rc::downgrade(host);
		gtk::glib::timeout_add_local(APPEARANCE_POLL, move || {
			let Some(host) = weak.upgrade() else {
				return gtk::glib::ControlFlow::Break;
			};
			if host.borrow().surface().appearance() == Appearance::System {
				return gtk::glib::ControlFlow::Continue;
			}
			host.borrow_mut().set_dark_mode(opening.system());
			gtk::glib::ControlFlow::Break
		});
	}

	fn install_rive_environment(
		window: &gtk::Window,
		frames: &Rc<RiveFrames>,
	) -> (gtk::Settings, gtk::glib::SignalHandlerId) {
		let owner = Rc::clone(frames);
		window.connect_is_active_notify(move |_| owner.request());
		let owner = Rc::clone(frames);
		window.connect_map(move |_| owner.request());
		let owner = Rc::clone(frames);
		window.connect_unmap(move |_| owner.stop());
		let owner = Rc::downgrade(frames);
		let settings = window.settings();

		let listener = settings.connect_gtk_enable_animations_notify(move |_| {
			if let Some(owner) = owner.upgrade() {
				owner.request();
			}
		});
		(settings, listener)
	}
}

#[cfg(target_os = "linux")]
fn main() -> runtime::AppResult<()> {
	application::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
	eprintln!("build the Linux runner on Linux with `leptoskit build --platform linux`");
	std::process::exit(1);
}
