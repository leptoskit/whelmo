//! The menu-bar or tray item, and what the service asks of the app's host.
//!
//! The item is a [`leptoskit_plugin_tray`] icon: a template image in the
//! Mac's menu bar, the app's own icon in the Windows and Linux trays. A click
//! drops the panel down from it. A right-click shows the same quick actions
//! as a plain [`leptoskit_plugin_menu`] menu.
//!
//! Showing a view belongs to the host. On macOS that is the Swift app
//! delegate, reached through the responder chain; on Linux and Windows it is
//! the app's Rust runner, which collects [`Request`]s from
//! [`crate::window::poll`].

use std::sync::Mutex;
use std::sync::PoisonError;

use quant_model::Settings;

#[cfg(not(target_os = "macos"))]
mod hosted;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod menu;
mod tray;

#[cfg(not(target_os = "macos"))]
pub use hosted::*;
#[cfg(target_os = "macos")]
pub use macos::*;
pub use tray::Desktop;

/// What the person chose in the menu bar, the tray or its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
	/// They clicked the item: drop the panel down from it, or put it away.
	Panel(Option<Anchor>),
	/// They let go of the item, which stays lit while the panel is down.
	Settle,
	/// They right-clicked the item: show the menu.
	Menu,
	/// Open whelmo…
	Open,
	/// Save the last minutes.
	Save(u32),
	/// Pause for minutes, or until resumed.
	Pause(Option<u32>),
	/// Resume.
	Resume,
	/// Open a privacy pane.
	Settings(Settings),
	/// Quit.
	Quit,
}

/// Where the tray icon is, in physical pixels from the top left of the main
/// screen. Linux does not say, and the Mac's host looks for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
	/// The left edge.
	pub x: i32,
	/// The top edge.
	pub y: i32,
	/// The width.
	pub width: i32,
	/// The height.
	pub height: i32,
}

/// Something only the host can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
	/// Show the window.
	Open,
	/// Drop the panel down, or put it away if it is down.
	Panel(Option<Anchor>),
	/// Put the panel away, unless it is pinned.
	ClosePanel,
	/// Keep the panel on the screen, or let it go again. The Mac's host has a
	/// widget for this, and never gets one.
	Pin(bool),
	/// Light the item while the panel is down, and not otherwise.
	Settle,
	/// Show the menu at the item.
	Menu,
	/// Quit the app.
	Quit,
}

/// Requests nobody has carried out yet.
static REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());

/// Queue a request, from any thread. It waits for the next poll even on the
/// UI thread: showing a view starts a guest or takes the focus from one, and
/// the caller may be in the middle of a guest's or the core's own turn.
pub fn ask(request: Request) {
	REQUESTS
		.lock()
		.unwrap_or_else(PoisonError::into_inner)
		.push(request);
	poll_soon();
}

/// The queued requests.
pub fn take_requests() -> Vec<Request> {
	std::mem::take(&mut *REQUESTS.lock().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_quick_actions_the_menu_offers_all_do_something() {
		for minutes in quant_model::QUICK_SAVES {
			assert_eq!(
				menu::action(&format!("save.{minutes}")),
				Some(Action::Save(minutes))
			);
		}
		assert_eq!(menu::action("save.soon"), None);
		assert_eq!(menu::action("status"), None);
	}
}
