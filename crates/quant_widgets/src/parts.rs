//! What every widget is built from.

use leptoskit_plugin_home_widgets::Kind;
use leptoskit_plugin_home_widgets::layout::Align;
use leptoskit_plugin_home_widgets::layout::Icon;
use leptoskit_plugin_home_widgets::layout::Layouts;
use leptoskit_plugin_home_widgets::layout::MAX_TEXT_BYTES;
use leptoskit_plugin_home_widgets::layout::Row;
use leptoskit_plugin_home_widgets::layout::Stack;
use leptoskit_plugin_home_widgets::layout::Symbol;
use leptoskit_plugin_home_widgets::layout::Text;
use leptoskit_plugin_home_widgets::layout::TextNode;
use leptoskit_plugin_home_widgets::layout::TextStyle;
use leptoskit_plugin_home_widgets::layout::Widget;

use super::paint;

/// How the status dot reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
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

/// The first line of every size: the dot and a title. The title has only that
/// line, about 16 letters in the smallest widget on a Mac and 10 on a phone.
pub(crate) fn heading(tone: Tone, title: &str) -> Stack {
	let ink = match tone {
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
			Text(fit(title))
				.style(TextStyle::Headline)
				.paint(paint::INK)
				.fill(),
		)
}

/// Secondary words.
pub(crate) fn quiet(words: impl Into<String>) -> TextNode {
	Text(words).style(TextStyle::Caption).paint(paint::MUTED)
}

/// Words from elsewhere, such as an error, cut to what one text may hold. A
/// widget with a longer one, or with a line break in it, is refused whole.
pub(crate) fn fit(words: &str) -> String {
	const ELLIPSIS: char = '…';
	let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
	if words.len() <= MAX_TEXT_BYTES {
		return words;
	}
	let end = words.floor_char_boundary(MAX_TEXT_BYTES - ELLIPSIS.len_utf8());
	format!("{}{ELLIPSIS}", words[..end].trim_end())
}

/// The title and the words of a picture that is too old to trust.
pub(crate) const OLD: (&str, &str) = ("Outdated", "Open whelmo to see what it is doing now.");

/// The widget `kind`, showing `now`, and from a time on something else.
pub(crate) fn widget(kind: &str, now: Layouts, later: Option<(u64, Layouts)>) -> Widget {
	let kind = Kind::new(kind).expect("a kind of letters");
	let widget = Widget::new(kind, now).background(paint::CARD);
	match later {
		Some((at, layouts)) => widget.change(at, layouts),
		None => widget,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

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
