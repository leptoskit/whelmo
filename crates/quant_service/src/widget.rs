//! The widget on a Mac's desktop: what the host is given to show, and what a
//! button in it does.
//!
//! The system draws the widget from the last picture the app published, in a
//! process of its own. A press comes back through the host and is then the
//! same as choosing that entry in the menu.

use quant_model::Snapshot;
use quant_widgets::desktop;

use crate::desktop::Action;
use crate::desktop::menu;

/// Takes an encoded widget and shows it. The bytes are only good for the
/// call.
pub type Publish = extern "C" fn(*const u8, usize);

/// A press older than this was made while the app wasn't running. By now
/// "the last 5 minutes" are others than the person meant.
const STALE_SECONDS: u32 = 60;

/// Whether to show the notice, which may belong to something done in the
/// window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Answer {
	/// Nothing was pressed.
	#[default]
	None,
	/// A button was pressed and nothing has come of it yet.
	Awaited,
	/// What came of it is on show.
	Shown,
}

/// The widget, as the core keeps it up to date.
pub struct Widget {
	publish: Publish,
	shown: Vec<u8>,
	answer: Answer,
}

impl Widget {
	pub fn new(publish: Publish) -> Self {
		Self {
			publish,
			shown: Vec::new(),
			answer: Answer::None,
		}
	}

	/// Show a snapshot. The system allows a widget only so many redraws, so
	/// one that looks the same is not published again.
	pub fn show(&mut self, snapshot: &Snapshot) {
		let notice = snapshot.notice.as_ref();
		self.answer = match (self.answer, notice) {
			(Answer::Awaited, Some(_)) => Answer::Shown,
			(Answer::Shown, None) => Answer::None,
			(answer, _) => answer,
		};
		let notice = notice.filter(|_| self.answer == Answer::Shown);
		self.publish(&desktop::picture(snapshot, notice));
	}

	/// Say that the app is closed, before it is.
	pub fn close(&mut self) {
		self.publish(&desktop::closed());
	}

	/// What a press asks for, if it still makes sense.
	pub fn press(&mut self, button: &str, age_seconds: u32) -> Option<Action> {
		if age_seconds > STALE_SECONDS {
			return None;
		}
		let action = menu::action(button)?;
		match action {
			Action::Save(_) | Action::Pause(_) | Action::Resume => self.answer = Answer::Awaited,
			Action::Open => {}
			_ => return None,
		}
		Some(action)
	}

	fn publish(&mut self, widget: &leptoskit_plugin_home_widgets::layout::Widget) {
		match widget.encode() {
			Ok(bytes) if self.shown != bytes => {
				(self.publish)(bytes.as_ptr(), bytes.len());
				self.shown = bytes.to_vec();
			}
			Ok(_) => {}
			Err(error) => eprintln!("quant: the widget was not drawn: {error}"),
		}
	}
}

#[cfg(test)]
mod tests {
	use std::cell::RefCell;

	use leptoskit_plugin_home_widgets::layout;
	use quant_model::Link;
	use quant_model::Notice;

	use super::*;

	thread_local! {
		static PUBLISHED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
	}

	extern "C" fn keep(bytes: *const u8, length: usize) {
		#[allow(unsafe_code, reason = "it reads what the host would")]
		// SAFETY: `publish` passes a slice's own pointer and length.
		let bytes = unsafe { std::slice::from_raw_parts(bytes, length) };
		let widget = layout::Widget::decode(bytes).unwrap();
		let small = widget.now().get(layout::Size::Small).unwrap();
		PUBLISHED.with_borrow_mut(|published| published.push(small.to_string()));
	}

	fn published() -> Vec<String> {
		PUBLISHED.take()
	}

	fn recording(notice: Option<&str>) -> Snapshot {
		Snapshot {
			headline: "Recording · 4 sources".into(),
			link: Link::Ready,
			notice: notice.map(|text| {
				Notice {
					text: text.into(),
					error: false,
				}
			}),
			..Snapshot::default()
		}
	}

	#[test]
	fn the_same_picture_is_published_once() {
		let mut widget = Widget::new(keep);
		widget.show(&recording(None));
		widget.show(&Snapshot {
			panel_open: true,
			..recording(None)
		});
		assert_eq!(published().len(), 1);
		widget.close();
		assert!(published().concat().contains("whelmo is closed"));
	}

	#[test]
	fn only_what_came_of_a_press_is_shown() {
		let mut widget = Widget::new(keep);
		widget.show(&recording(Some("Phone linked")));
		assert!(!published().concat().contains("Phone linked"));

		assert_eq!(widget.press("save.5", 0), Some(Action::Save(5)));
		widget.show(&recording(None));
		assert!(published().is_empty(), "nothing has come of it yet");
		widget.show(&recording(Some("Saved the last 5 minutes")));
		assert!(published().concat().contains("Saved the last 5 minutes"));
		widget.show(&recording(None));
		assert!(published().concat().contains("4 sources"));
		widget.show(&recording(Some("Phone linked")));
		assert!(published().is_empty());
	}

	#[test]
	fn a_press_does_only_what_the_widget_offers() {
		let mut widget = Widget::new(keep);
		assert_eq!(widget.press("pause.60", 3), Some(Action::Pause(Some(60))));
		assert_eq!(widget.press("resume", 3), Some(Action::Resume));
		assert_eq!(widget.press("open", 3), Some(Action::Open));
		for button in ["quit", "panel", "settings.screen", "save.x", ""] {
			assert_eq!(widget.press(button, 0), None, "{button}");
		}
		assert_eq!(widget.press("save.5", 61), None, "made before the app ran");
	}
}
