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

/// The app's status line, such as "Recording · 6 sources". Every size starts
/// with its first part.
struct Status<'a> {
	tone: Tone,
	line: &'a str,
}

impl<'a> Status<'a> {
	fn title(&self) -> &'a str {
		self.line.split(" · ").next().unwrap_or_default()
	}

	/// What follows the title.
	#[cfg(feature = "desktop")]
	fn detail(&self) -> Option<&'a str> {
		self.line.split_once(" · ").map(|(_, detail)| detail)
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
				Text(fit(self.title()))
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

/// A picture that only says something, the same at every size.
fn plain(status: &Status<'_>, detail: &str) -> Layouts {
	Layouts::new().size(
		Size::Small,
		Column()
			.gap(4)
			.child(status.row())
			.child(quiet(detail).lines(4)),
	)
}

/// The widget `kind`, showing `now` until `until`, when it says it is old.
fn widget(kind: &str, now: Layouts, until: Option<u64>) -> Widget {
	let kind = Kind::new(kind).expect("a kind of letters");
	let widget = Widget::new(kind, now).background(paint::CARD);
	let Some(until) = until else { return widget };
	let old = Status {
		tone: Tone::Quiet,
		line: "Not up to date",
	};
	widget.change(until, plain(&old, "Open whelmo to see what it is doing."))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	#[cfg(feature = "desktop")]
	fn a_status_line_splits_at_its_first_dot() {
		let status = |line| {
			Status {
				tone: Tone::Quiet,
				line,
			}
		};
		assert_eq!(status("Recording · 5 of 6 · 2").title(), "Recording");
		assert_eq!(
			status("Recording · 5 of 6 · 2").detail(),
			Some("5 of 6 · 2")
		);
		assert_eq!(status("Paused").title(), "Paused");
		assert_eq!(status("Paused").detail(), None);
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
