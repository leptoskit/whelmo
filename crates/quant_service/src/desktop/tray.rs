//! The item itself, the same code on all three desktops.
//!
//! The panel answers a left click, so the menu is not attached to the icon on
//! macOS and Windows: an attached menu would open on every click. The host
//! shows it on a right click instead. A Linux desktop draws the menu itself
//! and decides when, so there it is attached.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use leptoskit_plugin_menu::Definition;
use leptoskit_plugin_menu::DesktopMenu;
use leptoskit_plugin_menu::EventChannel;
use leptoskit_plugin_menu::EventSender;
use leptoskit_plugin_menu::Item;
use leptoskit_plugin_menu::muda;
use leptoskit_plugin_tray::Button;
use leptoskit_plugin_tray::Event;
use leptoskit_plugin_tray::EventKind;
use leptoskit_plugin_tray::Options;
use leptoskit_plugin_tray::Rect;
use leptoskit_plugin_tray::RgbaIcon;
use leptoskit_plugin_tray::TrayHost;
use leptoskit_plugin_tray::TrayId;
use quant_model::Appearance;
use quant_model::Snapshot;

use super::Action;
use super::Anchor;
use super::menu::action;
use super::menu::items;
use crate::daemon::Shared;

mod icon {
	include!(concat!(env!("OUT_DIR"), "/tray_icon.rs"));
}
static ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tray_icon.rgba"));

/// How long after the menu opens to keep looking every 10 seconds. No
/// desktop says when a menu closes.
const MENU_OPEN_FOR: Duration = Duration::from_secs(60);

/// Pressing the item takes the focus from an open panel, which puts it away.
/// That same press must not bring it straight back.
const SAME_CLICK: Duration = Duration::from_millis(300);

/// The process-wide muda callback forwards into whichever menu owner is
/// current.
static MENU_ROUTE: Mutex<Option<(EventSender, Arc<Shared>)>> = Mutex::new(None);
static MENU_HANDLER: std::sync::Once = std::sync::Once::new();

/// The menu-bar or tray item.
pub struct Desktop {
	tray: Option<Tray>,
	looked_until: Option<Instant>,
	appearance: Option<Appearance>,
	clicks: Clicks,
}

struct Tray {
	host: TrayHost,
	id: TrayId,
	menu: Rc<DesktopMenu>,
	items: Vec<Item>,
	events: EventChannel,
	tooltip: String,
}

/// Turns the icon's raw events into clicks.
#[derive(Debug, Default)]
struct Clicks {
	/// When the panel last went away.
	closed: Option<Instant>,
	/// A press that has not been let go: whether to answer it.
	pressed: Option<bool>,
}

impl Clicks {
	/// What one event asks for, if anything.
	fn read(&mut self, event: &Event, now: Instant) -> Option<Action> {
		let anchor = event.bounds.and_then(anchor);
		match event.kind {
			// The Mac's menu bar answers the press; so does the panel.
			EventKind::Pressed(Button::Left) if cfg!(target_os = "macos") => {
				self.fresh(now).then_some(Action::Panel(anchor))
			}
			EventKind::Released(Button::Left) if cfg!(target_os = "macos") => Some(Action::Settle),
			EventKind::Pressed(Button::Right) if cfg!(target_os = "macos") => Some(Action::Menu),
			// The Windows tray answers when the button comes back up. A
			// double-click lets go twice but only presses once.
			EventKind::Pressed(Button::Left) => {
				self.pressed = Some(self.fresh(now));
				None
			}
			EventKind::Released(Button::Left) => {
				self.pressed
					.take()
					.unwrap_or(false)
					.then_some(Action::Panel(anchor))
			}
			EventKind::Released(Button::Right) if cfg!(windows) => Some(Action::Menu),
			EventKind::Activated(Button::Left | Button::Middle) => {
				self.fresh(now).then_some(Action::Panel(None))
			}
			_ => None,
		}
	}

	/// Whether this press is not the one that just put the panel away.
	fn fresh(&self, now: Instant) -> bool {
		self.closed
			.is_none_or(|closed| now.saturating_duration_since(closed) > SAME_CLICK)
	}
}

/// The icon's place on the screen in whole pixels.
#[allow(
	clippy::cast_possible_truncation,
	reason = "a cast from a float saturates, and no screen is that wide"
)]
fn anchor(bounds: Rect) -> Option<Anchor> {
	Some(Anchor {
		x: bounds.position.x.round() as i32,
		y: bounds.position.y.round() as i32,
		width: i32::try_from(bounds.width).ok()?,
		height: i32::try_from(bounds.height).ok()?,
	})
}

impl Desktop {
	/// Put the item in the menu bar or the tray. Without one (a Linux desktop
	/// that has no tray, say) the window still works.
	pub fn install(shared: Arc<Shared>) -> Self {
		let tray = match Tray::install(shared) {
			Ok(tray) => Some(tray),
			Err(error) => {
				eprintln!("quant: no menu-bar item: {error}");
				None
			}
		};
		Self {
			tray,
			looked_until: None,
			appearance: None,
			clicks: Clicks::default(),
		}
	}

	/// Whether there is an item to click.
	#[cfg(not(target_os = "macos"))]
	pub fn has_item(&self) -> bool {
		self.tray.is_some()
	}

	/// The menu, for the host to show on a right click.
	#[cfg(any(target_os = "macos", windows))]
	pub fn menu(&self) -> Option<Rc<DesktopMenu>> {
		self.tray.as_ref().map(|tray| Rc::clone(&tray.menu))
	}

	/// The menu choices and icon clicks since the last call.
	pub fn drain(&mut self) -> Vec<Action> {
		let Some(tray) = &mut self.tray else {
			return Vec::new();
		};
		let now = Instant::now();
		let mut actions = Vec::new();
		for event in tray.host.drain().events {
			let Some(action) = self.clicks.read(&event, now) else {
				continue;
			};
			if action == Action::Menu {
				self.looked_until = Some(now + MENU_OPEN_FOR);
			}
			actions.push(action);
		}
		while let Some(event) = tray.events.try_recv() {
			let Some(chosen) = tray.menu.handle_event(&event) else {
				continue;
			};
			if let Some(action) = action(&chosen.id) {
				actions.push(action);
			}
		}
		actions
	}

	/// The panel went away, by whatever means.
	pub fn panel_closed(&mut self) {
		self.clicks.closed = Some(Instant::now());
	}

	/// Show the app's windows light, dark, or as the computer is set.
	pub fn dress(&mut self, choice: Appearance) {
		if self.appearance != Some(choice) && super::dress(choice) {
			self.appearance = Some(choice);
		}
	}

	/// Bring the menu in step with a snapshot.
	pub fn show(&mut self, snapshot: &Snapshot) {
		self.dress(snapshot.appearance);
		if let Some(tray) = &mut self.tray
			&& let Err(error) = tray.show(snapshot)
		{
			eprintln!("quant: menu update failed: {error}");
		}
	}

	/// Whether the menu was opened recently or the window is on screen.
	pub fn is_open(&mut self) -> bool {
		if self
			.looked_until
			.is_some_and(|until| until <= Instant::now())
		{
			self.looked_until = None;
		}
		self.looked_until.is_some() || super::window_visible()
	}

	/// Remove the item.
	pub fn close(&mut self) {
		*MENU_ROUTE.lock().unwrap_or_else(PoisonError::into_inner) = None;
		self.tray = None;
	}
}

impl Tray {
	fn install(shared: Arc<Shared>) -> Result<Self, String> {
		let tray_wake = Arc::clone(&shared);
		let mut host = TrayHost::install(move || tray_wake.wake()).map_err(|e| e.to_string())?;
		let events = EventChannel::new(32).map_err(|e| e.to_string())?;
		*MENU_ROUTE.lock().unwrap_or_else(PoisonError::into_inner) =
			Some((events.sender(), shared));
		MENU_HANDLER.call_once(|| {
			muda::MenuEvent::set_event_handler(Some(|event: muda::MenuEvent| {
				let route = MENU_ROUTE
					.lock()
					.unwrap_or_else(PoisonError::into_inner)
					.clone();
				if let Some((sender, shared)) = route {
					sender.forward(event);
					shared.wake();
				}
			}));
		});
		let items = items(&Snapshot::default());
		let menu = Rc::new(menu(&items)?);
		let icon =
			RgbaIcon::new(ICON.to_vec(), icon::WIDTH, icon::HEIGHT).map_err(|e| e.to_string())?;
		let tooltip = "whelmo".to_owned();
		let options = Options {
			tooltip: Some(tooltip.clone()),
			// Linux names the item by it, to screen readers too. In the Mac's
			// menu bar it would be drawn beside the icon, and Windows has none.
			title: cfg!(target_os = "linux").then(|| "whelmo".to_owned()),
			template: cfg!(target_os = "macos"),
		};
		let attached = cfg!(target_os = "linux").then(|| Rc::clone(&menu));
		let id = host
			.create(icon, &options, attached)
			.map_err(|e| e.to_string())?;
		Ok(Self {
			host,
			id,
			menu,
			items,
			events,
			tooltip,
		})
	}

	fn show(&mut self, snapshot: &Snapshot) -> Result<(), String> {
		let items = items(snapshot);
		let mut changed = false;
		if ids(&items) == ids(&self.items) {
			// Same entries: relabel in place, so an open menu updates.
			for (now, before) in items.iter().zip(&self.items) {
				if let (
					Item::Command {
						id, label, enabled, ..
					},
					Item::Command {
						label: was,
						enabled: was_enabled,
						..
					},
				) = (now, before)
				{
					if label != was {
						self.menu.set_label(id, label).map_err(|e| e.to_string())?;
						changed = true;
					}
					if enabled != was_enabled {
						self.menu
							.set_enabled(id, *enabled)
							.map_err(|e| e.to_string())?;
						changed = true;
					}
				}
			}
			if changed && cfg!(target_os = "linux") {
				// The desktop draws the menu from a copy.
				self.host.refresh_menu(self.id).map_err(|e| e.to_string())?;
			}
		} else {
			let menu = Rc::new(menu(&items)?);
			if cfg!(target_os = "linux") {
				self.host
					.set_menu(self.id, Some(Rc::clone(&menu)))
					.map_err(|e| e.to_string())?;
			}
			self.menu = menu;
		}
		self.items = items;
		let tooltip = tooltip(&snapshot.headline);
		if tooltip != self.tooltip {
			self.host
				.set_tooltip(self.id, Some(&tooltip))
				.map_err(|e| e.to_string())?;
			self.tooltip = tooltip;
		}
		Ok(())
	}
}

fn menu(items: &[Item]) -> Result<DesktopMenu, String> {
	let definition = Definition::new(items.to_vec()).map_err(|e| e.to_string())?;
	DesktopMenu::new(definition).map_err(|e| e.to_string())
}

fn ids(items: &[Item]) -> Vec<Option<&str>> {
	items
		.iter()
		.map(|item| {
			match item {
				Item::Command { id, .. } => Some(id.as_str()),
				_ => None,
			}
		})
		.collect()
}

fn tooltip(headline: &str) -> String {
	let mut tooltip = format!("whelmo · {headline}");
	while tooltip.encode_utf16().count() > 127 {
		tooltip.pop();
	}
	tooltip
}
