//! What whelmo's widgets show: on a Mac's desktop from [`desktop`], and on a
//! phone's home screen from [`phone`].
//!
//! The system draws a widget from its last picture, usually with whelmo not
//! running, and limits how often it draws a new one. So a picture says
//! nothing that goes wrong by itself, such as "3 minutes ago", and each one
//! carries the hour from which it owns up to being old.

use leptoskit_plugin_home_widgets::Kind;
use leptoskit_plugin_home_widgets::layout::Align;
use leptoskit_plugin_home_widgets::layout::Column;
use leptoskit_plugin_home_widgets::layout::Icon;
use leptoskit_plugin_home_widgets::layout::Layouts;
use leptoskit_plugin_home_widgets::layout::MAX_TEXT_BYTES;
use leptoskit_plugin_home_widgets::layout::Row;
use leptoskit_plugin_home_widgets::layout::Size;
use leptoskit_plugin_home_widgets::layout::Spacer;
use leptoskit_plugin_home_widgets::layout::Stack;
use leptoskit_plugin_home_widgets::layout::Symbol;
use leptoskit_plugin_home_widgets::layout::Text;
use leptoskit_plugin_home_widgets::layout::TextNode;
use leptoskit_plugin_home_widgets::layout::TextStyle;
use leptoskit_plugin_home_widgets::layout::Widget;

#[cfg(feature = "desktop")]
pub mod desktop;
pub mod paint;
#[cfg(feature = "phone")]
pub mod phone;

/// How the status dot reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
	/// The Mac is recording.
	#[cfg(feature = "desktop")]
	Live,
	/// The phone is collecting.
	#[cfg(feature = "phone")]
	Good,
	/// Paused, or something needs a look.
	Warn,
	/// Not known, or not set up yet.
	Quiet,
}

/// How things are. Every size starts with the title, which has to fit on one
/// line of the smallest: about 16 letters.
struct Status {
	tone: Tone,
	title: String,
	/// More about it, for a widget with room.
	#[cfg_attr(
		not(any(test, feature = "desktop")),
		expect(dead_code, reason = "the phone's widget has rows for the rest")
	)]
	detail: Option<String>,
}

impl Status {
	fn new(tone: Tone, title: impl Into<String>) -> Self {
		Self {
			tone,
			title: title.into(),
			detail: None,
		}
	}

	/// The app's status line, such as "Recording · 6 sources", split at its
	/// first dot.
	fn of(tone: Tone, line: &str) -> Self {
		let (title, detail) = line
			.split_once(" · ")
			.map_or((line, None), |(title, detail)| (title, Some(detail)));
		Self {
			detail: detail.map(ToOwned::to_owned),
			..Self::new(tone, title)
		}
	}

	/// The dot and the title.
	fn row(&self) -> Stack {
		let ink = match self.tone {
			#[cfg(feature = "desktop")]
			Tone::Live => paint::LIVE,
			#[cfg(feature = "phone")]
			Tone::Good => paint::GOOD,
			Tone::Warn => paint::WARN,
			Tone::Quiet => paint::META,
		};
		Row()
			.gap(6)
			.align(Align::Center)
			.child(Symbol(Icon::Dot).style(TextStyle::Caption).paint(ink))
			.child(
				Text(fit(&self.title))
					.style(TextStyle::Headline)
					.paint(paint::INK)
					.lines(2)
					.fill(),
			)
	}
}

/// Secondary words.
fn quiet(words: impl Into<String>) -> TextNode {
	Text(words).style(TextStyle::Caption).paint(paint::MUTED)
}

/// Words from elsewhere, such as an error, cut to what one text may hold. A
/// widget with a longer one, or with a line break in it, is refused whole.
fn fit(words: &str) -> String {
	const ELLIPSIS: char = '…';
	let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
	if words.len() <= MAX_TEXT_BYTES {
		return words;
	}
	let end = words.floor_char_boundary(MAX_TEXT_BYTES - ELLIPSIS.len_utf8());
	format!("{}{ELLIPSIS}", words[..end].trim_end())
}

/// A picture that only says something: from the top of the small widget, and
/// in the middle of the larger ones, which it would leave mostly empty.
fn plain(status: &Status, detail: &str) -> Layouts {
	let words = || {
		Column()
			.gap(4)
			.child(status.row())
			.child(quiet(detail).lines(4))
	};
	Layouts::new().size(Size::Small, words()).size(
		Size::Medium,
		Column().child(Spacer()).child(words()).child(Spacer()),
	)
}

/// The widget `kind`, showing `now` until `until`, when it says it is old.
fn widget(kind: &str, now: Layouts, until: Option<u64>) -> Widget {
	let kind = Kind::new(kind).expect("a kind of letters");
	let widget = Widget::new(kind, now).background(paint::CARD);
	let Some(until) = until else { return widget };
	let old = Status::new(Tone::Quiet, "Not updated");
	let detail = "Open whelmo to see what it is doing now.";
	widget.change(until, plain(&old, detail))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_status_line_splits_at_its_first_dot() {
		let recording = Status::of(Tone::Quiet, "Recording · 5 of 6 · 2");
		assert_eq!(recording.title, "Recording");
		assert_eq!(recording.detail.as_deref(), Some("5 of 6 · 2"));
		let paused = Status::of(Tone::Quiet, "Paused");
		assert_eq!(paused.title, "Paused");
		assert_eq!(paused.detail, None);
	}

	#[test]
	fn long_words_are_cut_between_letters() {
		assert_eq!(fit("one\n two\t"), "one two");
		for letter in ["a", "é", "語", "🎧"] {
			let fitted = fit(&letter.repeat(300));
			assert!(fitted.len() <= MAX_TEXT_BYTES, "{letter}");
			assert!(fitted.ends_with('…'));
		}
	}
}
