//! The phone's shared classes, the mark and the icons.
//!
//! Colours are named in [`crate::palette`], each with a light and a dark
//! value. The phone and the desktop window share the mark, the icons and the
//! hue each icon wears; the window's own classes are in [`crate::ui`].

use std::sync::OnceLock;

use leptoskit::native::Paint;
use leptoskit::native::PathData;
use leptoskit::native::Role;
use leptoskit::native::Stroke;
use leptoskit::native::VectorPath;
use leptoskit::native::ViewBox;
#[cfg(companion_ui)]
use leptoskit::native::reactive::Show;
use leptoskit::prelude::Element;
#[cfg(companion_ui)]
use leptoskit::prelude::Pressable;
#[cfg(companion_ui)]
use leptoskit::prelude::Text;
use leptoskit::prelude::Vector;
use leptoskit::prelude::View;
#[cfg(any(companion_ui, not(feature = "phone")))]
use quant_model::Appearance;

use crate::palette::Hue;
use crate::palette::tint;

#[path = "../../../assets/brand/geometry.rs"]
mod geometry;

/// The full-screen container.
pub const SCREEN: &str = tint!("flex-1 min-h-screen bg-window");
/// The launch screen's background, in both appearances: the system draws the
/// same colour before the app does.
pub const NIGHT: &str = "bg-[#0E0C24]";
/// The phone's one column: it fills a phone and stops at a readable width on
/// a tablet or an unfolded screen. The header and the content share it, so
/// their edges line up.
pub const COLUMN: &str = "w-full max-w-[640px] self-center px-safe-offset-5";
/// The scrollable content's own padding. The header above it already clears
/// the top safe area, so only the bottom one is left to clear here.
pub const CONTENT: &str = "pt-5 pb-safe-offset-8";
/// The space between two cards.
///
/// A region that shows nothing still counts as a child, so a `gap` puts empty
/// space where it would have been. Anything that comes and goes carries its
/// own margin instead: `mb-4` for a card, `mt-*` for a line inside one.
pub const STACK: &str = "gap-4";
/// A bordered card on the screen.
pub const CARD: &str = tint!("gap-4 p-5 rounded-3xl border border-edge bg-card");
/// The raised card that holds the current headline.
pub const HERO: &str = tint!("gap-4 p-5 rounded-3xl border border-edge-strong bg-control");
// Every text names its line height. One left to the font is measured a little
// shorter than iPhone draws it, which cuts off the tails of its letters.

/// A stage or card title.
pub const TITLE: &str = tint!("text-2xl font-bold leading-snug text-ink");
/// A card's heading.
pub const HEADING: &str = tint!("text-lg leading-6 font-semibold text-ink");
/// The name of a row.
pub const LABEL: &str = tint!("text-base leading-[22px] font-semibold text-ink");
/// The small kicker above a title.
pub const EYEBROW: &str = tint!("text-xs leading-4 font-semibold text-accent-ink");
/// A paragraph of explanation.
pub const BODY: &str = tint!("text-base leading-relaxed text-body");
/// Secondary explanation, one step quieter than [`BODY`].
pub const MUTED: &str = tint!("text-sm leading-relaxed text-muted");
/// The smallest label: a hint or a count.
pub const CAPTION: &str = tint!("text-xs leading-normal text-meta");
/// Why something failed.
pub const PROBLEM: &str = tint!("text-sm leading-relaxed text-bad");
/// A large count, such as what is waiting to be delivered.
pub const STAT: &str = tint!("text-4xl leading-[44px] font-bold text-coral");
/// The one main action on a screen.
pub const PRIMARY: &str = tint!(
	"px-5 py-4 rounded-2xl bg-accent text-white text-base font-semibold active:bg-accent-press"
);
/// A second action beside a main one.
pub const SECONDARY: &str =
	tint!("px-5 py-4 rounded-2xl bg-quiet text-body text-base font-medium active:bg-control-press");
/// A third action: a text-weight button that leaves the layout alone.
pub const QUIET: &str =
	tint!("px-4 py-3 rounded-xl text-muted text-sm font-medium active:bg-control-hover");
/// A text-weight step back at the top of a page, flush with the column.
pub const QUIET_START: &str =
	tint!("self-start min-h-[44px] px-0 py-3 text-link text-sm font-medium active:text-ink");
/// The same weight as the last thing in a card: a full touch target whose
/// text still sits on the card's own padding.
pub const QUIET_END: &str = tint!(
	"self-start min-h-[44px] -mt-2 -mb-3 px-0 py-3 text-link text-sm font-medium active:text-ink"
);
/// Compact secondary action for inline toolbars, segment headers, and cards.
pub const COMPACT: &str =
	tint!("px-3.5 py-2 rounded-xl bg-quiet text-body text-sm font-medium active:bg-control-press");
/// Compact primary action for inline toggles and active chips.
pub const COMPACT_ACTIVE: &str = tint!(
	"px-3.5 py-2 rounded-xl bg-accent text-white text-sm font-semibold active:bg-accent-press"
);
/// A row beneath the first in a card.
pub const ROW: &str = tint!("gap-2 pt-4 border-t border-edge");
/// The tile behind a row's icon.
pub const TILE: &str = "w-10 h-10 rounded-xl items-center justify-center";
/// The tile behind a granted row's icon.
pub const TILE_OK: &str = tint!("w-10 h-10 rounded-xl items-center justify-center bg-good-soft");
/// The tile behind a row that needs attention.
pub const TILE_WARN: &str = tint!("w-10 h-10 rounded-xl items-center justify-center bg-warn-soft");
/// The tile behind a row that has stopped.
pub const TILE_BAD: &str = tint!("w-10 h-10 rounded-xl items-center justify-center bg-bad-soft");
/// A row's icon.
pub const ICON: &str = tint!("w-5 h-5 text-accent-ink");
/// A granted row's icon.
pub const ICON_OK: &str = tint!("w-5 h-5 text-good");
/// An icon that needs attention.
pub const ICON_WARN: &str = tint!("w-5 h-5 text-warn");
/// An icon that has stopped.
pub const ICON_BAD: &str = tint!("w-5 h-5 text-bad");

/// One part of the mark, in the colour of `ink`.
fn mark_part(path: VectorPath, ink: &'static str) -> Element {
	Vector(geometry::mark_box())
		.class("absolute inset-0")
		.class(ink)
		.path(path.fill(Paint::CurrentColor))
}

/// The launch wave. The launch screen is night in both appearances, as the
/// system draws it before the app runs, so its parts keep one colour. They
/// share the same frame as the static mark and the system splash.
#[cfg(any(not(target_arch = "wasm32"), feature = "phone"))]
pub fn mark_wave() -> Element {
	mark_part(geometry::wave(), "text-[#9D90FF]")
}

/// The sun moves independently of the wave on launch.
#[cfg(any(not(target_arch = "wasm32"), feature = "phone"))]
pub fn mark_sun() -> Element {
	mark_part(geometry::sun(), "text-[#FF7A59]")
}

/// What a [`pill`] says about the thing beside it.
#[cfg(companion_ui)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pill {
	/// Active or answered.
	Ok,
	/// Waiting, or sample data.
	Warn,
	/// Closed or neutral.
	Muted,
}

/// A small status pill. The padding is on the box around the text: iPhone
/// labels and fields draw their text against their own edge.
#[cfg(companion_ui)]
pub fn pill(kind: Pill, text: impl Into<String>) -> Element {
	let (frame, ink) = match kind {
		Pill::Ok => (tint!("bg-good-soft"), tint!("text-good")),
		Pill::Warn => (tint!("bg-warn-soft"), tint!("text-warn")),
		Pill::Muted => (tint!("bg-quiet"), tint!("text-muted")),
	};
	View().class("px-2.5 py-1 rounded-full").class(frame).child(
		Text(text.into())
			.class("text-xs leading-4 font-semibold")
			.class(ink),
	)
}

/// A command to run on the computer, in a box of its own.
#[cfg(companion_ui)]
pub fn code(text: impl Into<String>, test: &str) -> Element {
	View()
		.class(tint!("p-4 rounded-2xl border border-edge bg-well"))
		.child(
			Text(text.into())
				.class(tint!("text-sm leading-relaxed text-body"))
				.test_id(test),
		)
}

/// The box around a text field, with a `hint` while it is `empty`. The hint is
/// drawn here, behind the input: a phone colours its own placeholder for the
/// system's appearance, which may not be the one chosen in whelmo.
#[cfg(companion_ui)]
pub fn field(
	input: Element,
	hint: &'static str,
	empty: impl Fn() -> bool + Send + Sync + 'static,
) -> Element {
	View()
		.class(tint!(
			"relative px-4 rounded-2xl border border-outline bg-field"
		))
		.child(
			View()
				.class("absolute inset-0 px-4 justify-center")
				.aria_hidden(true)
				.child(Show(empty, move || {
					Text(hint).class(tint!("text-base leading-6 text-meta"))
				})),
		)
		.child(input.class(tint!(
			"min-h-[54px] bg-transparent border-0 text-base text-ink"
		)))
}

/// The collecting switch and its like, drawn the same on every phone. A
/// system switch is a different size on each platform, wider than its row
/// leaves on iOS 26, and hard to see on this background when it is off.
#[cfg(companion_ui)]
pub fn switch(
	label: &str,
	on: bool,
	test: &str,
	act: impl Fn(bool) + Send + Sync + 'static,
) -> Element {
	let control = Pressable(label.to_owned());
	// leptoskit 0.5.1 gives an iPhone no trait for a switch, so VoiceOver said
	// only its name. It knows a button, and reads "On" or "Off" as its value.
	let control = if cfg!(feature = "ios") {
		control
			.role(Role::Button)
			.aria_value_text(if on { "On" } else { "Off" })
	} else {
		control.role(Role::Switch).aria_checked(on)
	};
	control
		.class("min-h-[44px] justify-center")
		.test_id(test)
		.on_press(move || act(!on))
		.child(
			View()
				.class("flex-row items-center w-[52px] h-8 px-[3px] rounded-[16px] border")
				.class(if on {
					tint!("justify-end border-outline-hover bg-accent")
				} else {
					tint!("justify-start border-outline bg-quiet")
				})
				.child(View().class("w-6 h-6 rounded-[12px]").class(if on {
					"bg-white"
				} else {
					tint!("bg-knob")
				})),
		)
}

/// The complete whelmo mark in a square frame.
pub fn logo(size: &'static str) -> Element {
	View()
		.class("relative")
		.class(size)
		.role(Role::Img)
		.accessibility_label("whelmo")
		.child(mark_part(geometry::wave(), tint!("text-brand")).aria_hidden(true))
		.child(mark_part(geometry::sun(), tint!("text-live")).aria_hidden(true))
}

/// The six outlined letters, centred within the caller's frame.
pub fn wordmark(size: &'static str) -> Element {
	geometry::wordmark().class(size).class("text-[#F4F1FF]")
}

#[cfg(any(companion_ui, not(feature = "phone")))]
/// Draw the app light, dark, or as the computer or phone is set.
pub(crate) fn wear(choice: Appearance) {
	use leptoskit::appearance;

	let choice = match choice {
		Appearance::System => appearance::Appearance::System,
		Appearance::Light => appearance::Appearance::Light,
		Appearance::Dark => appearance::Appearance::Dark,
	};
	if appearance::get_untracked() != choice {
		appearance::set(choice);
	}
}

/// The five outlined letters that follow the mark, where the mark is the W.
pub fn wordmark_after_mark(size: &'static str) -> Element {
	geometry::wordmark_after_mark()
		.class(size)
		.class(tint!("text-ink"))
}

/// A line icon, drawn in a 24 x 24 box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Icon {
	/// A heartbeat trace.
	Pulse,
	/// A padlock.
	Lock,
	/// An open padlock.
	Unlock,
	/// A button that opens a menu.
	Down,
	/// A key.
	Key,
	/// A shield with a tick.
	Shield,
	/// A map pin.
	Pin,
	/// A grid of apps.
	Apps,
	/// A battery.
	Battery,
	/// A heart.
	Heart,
	/// A watch.
	Watch,
	/// The Bluetooth rune.
	Bluetooth,
	/// A motion trace.
	Motion,
	/// Two arrows chasing each other.
	Sync,
	/// A bell.
	Bell,
	/// A tick.
	Check,
	/// A left chevron.
	Back,
	/// A message bubble for Ask.
	Chat,
	/// A link / invitation icon.
	Link,
	/// A microphone.
	Mic,
	/// A telephone handset: a call.
	Call,
	/// A play triangle.
	Play,
	/// Scissors: a saved clip.
	Clip,
	/// A display: the screen.
	Screen,
	/// A keyboard: typing and clicks.
	Keys,
	/// A clock face: the rolling buffer.
	Clock,
	/// A magnifying glass.
	Search,
	/// A cross: close or dismiss.
	Close,
	/// A right chevron.
	Forward,
	/// A note with lines: something written down.
	Note,
	/// A phone.
	Phone,
	/// A bin: delete.
	Trash,
	/// A pencil: rename.
	Pencil,
	/// A triangle with a mark: take care.
	Warn,
	/// Three dots: more actions.
	More,
	/// A gear: settings.
	Gear,
}

/// Number of [`Icon`] variants, used to size the path cache.
const ICON_COUNT: usize = 36;

/// Parsed icon paths, populated lazily on first draw of each variant.
static ICON_PATHS: [OnceLock<VectorPath>; ICON_COUNT] = [const { OnceLock::new() }; ICON_COUNT];

impl Icon {
	/// The icon's paths, in a 24 x 24 box.
	fn path(self) -> &'static str {
		match self {
			Icon::Pulse => "M3 12h4l3-8 4 16 3-8h4",
			Icon::Lock => {
				"M6 11h12a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1zM8 11V8a4 \
				 4 0 0 1 8 0v3"
			}
			Icon::Unlock => {
				"M6 11h12a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1zM8 11V7a4 \
				 4 0 0 1 7.6-1.8"
			}
			Icon::Down => "M6 9l6 6l6-6",
			Icon::Key => "M12 15a4 4 0 1 1-8 0a4 4 0 0 1 8 0zM10.8 12.2L20 3M16 7l3 3M14 9l2 2",
			Icon::Shield => "M12 3l7 3v5c0 4.5-3 8.5-7 10c-4-1.5-7-5.5-7-10V6zM9 12l2 2l4-4",
			Icon::Pin => {
				"M12 21s-7-6.2-7-11a7 7 0 0 1 14 0c0 4.8-7 11-7 11zM12 12.5a2.5 2.5 0 1 0 0-5a2.5 \
				 2.5 0 0 0 0 5z"
			}
			Icon::Apps => {
				"M5 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM15 4h4a1 1 \
				 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM5 14h4a1 1 0 0 1 1 \
				 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1zM15 14h4a1 1 0 0 1 1 1v4a1 1 0 \
				 0 1-1 1h-4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z"
			}
			Icon::Battery => {
				"M4 7h13a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1zM21 \
				 10.5v3M6.5 10v4M9.5 10v4"
			}
			Icon::Heart => "M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z",
			Icon::Watch => {
				"M9 7h6a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM9.5 \
				 7l.5-4h4l.5 4M9.5 17l.5 4h4l.5-4"
			}
			Icon::Bluetooth => "M7 7l10 10-5 4V3l5 4L7 17",
			Icon::Motion => "M4 17l5-5 4 3 7-8M15 7h5v5",
			Icon::Sync => "M20 8a8 8 0 0 0-14.5-2M4 4v4h4M4 16a8 8 0 0 0 14.5 2M20 20v-4h-4",
			Icon::Bell => "M6 16v-5a6 6 0 0 1 12 0v5l2 2H4zM10 20.5a2 2 0 0 0 4 0",
			Icon::Check => "M5 12.5l4.5 4.5L19 7.5",
			Icon::Back => "M15 5l-7 7 7 7",
			Icon::Chat => {
				"M5 6h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H9l-4 3v-3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z"
			}
			Icon::Link => {
				"M10 13a5 5 0 0 0 7.07 0l2.12-2.12a5 5 0 0 0-7.07-7.07L10.7 5.22M14 11a5 5 0 0 \
				 0-7.07 0l-2.12 2.12a5 5 0 0 0 7.07 7.07l1.41-1.41"
			}
			Icon::Mic => {
				"M12 3a3 3 0 0 1 3 3v6a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM5 11a7 7 0 0 0 14 0M12 \
				 18v3M9 21h6"
			}
			Icon::Call => {
				"M5 4h3l2 5-2.5 1.5a11 11 0 0 0 6 6L15 14l5 2v3a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 \
				 0 0 1 2-2z"
			}
			Icon::Play => "M8 5.5v13l10.5-6.5z",
			Icon::Clip => {
				"M6 9a3 3 0 1 0 0-6a3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6a3 3 0 0 0 0 6zM8.1 7.9L20 \
				 18M8.1 16.1L20 6"
			}
			Icon::Screen => {
				"M4 5h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM9 21h6M12 \
				 17v4"
			}
			Icon::Keys => {
				"M4 7h16a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1zM7 \
				 10.5h1M11 10.5h1M15 10.5h2M8 14h8"
			}
			Icon::Clock => "M12 21a9 9 0 1 0 0-18a9 9 0 0 0 0 18zM12 7v5l3 2",
			Icon::Search => "M11 18a7 7 0 1 0 0-14a7 7 0 0 0 0 14zM20 20l-4-4",
			Icon::Close => "M6 6l12 12M18 6L6 18",
			Icon::Forward => "M9 5l7 7-7 7",
			Icon::Phone => {
				"M8 2.5h8a2 2 0 0 1 2 2v15a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2v-15a2 2 0 0 1 2-2zM11 \
				 18.5h2"
			}
			Icon::Trash => {
				"M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3"
			}
			Icon::Pencil => "M4 20h4L19 9l-4-4L4 16v4zM13.5 6.5l4 4",
			Icon::Warn => "M12 3l9.5 17h-19L12 3zM12 10v4.5M12 17.5v.5",
			Icon::More => {
				"M6 12a1 1 0 1 1-2 0a1 1 0 0 1 2 0zM13 12a1 1 0 1 1-2 0a1 1 0 0 1 2 0zM20 12a1 1 0 \
				 1 1-2 0a1 1 0 0 1 2 0z"
			}
			Icon::Gear => {
				"M10.3 5.5L10.5 3.1L13.5 3.1L13.7 5.5L15.4 6.2L17.2 4.7L19.3 6.8L17.8 8.6L18.5 \
				 10.3L20.9 10.5L20.9 13.5L18.5 13.7L17.8 15.4L19.3 17.2L17.2 19.3L15.4 17.8L13.7 \
				 18.5L13.5 20.9L10.5 20.9L10.3 18.5L8.6 17.8L6.8 19.3L4.7 17.2L6.2 15.4L5.5 \
				 13.7L3.1 13.5L3.1 10.5L5.5 10.3L6.2 8.6L4.7 6.8L6.8 4.7L8.6 6.2zM12 15a3 3 0 1 0 \
				 0-6a3 3 0 0 0 0 6z"
			}
			Icon::Note => {
				"M6 3h9l4 4v13a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM8.5 12h7M8.5 \
				 16h7M8.5 8h3"
			}
		}
	}

	/// The colour the icon wears: the same thing has the same colour on every
	/// page, on the desktop and on the phone.
	pub const fn hue(self) -> Hue {
		match self {
			Icon::Mic | Icon::Pulse => Hue::Coral,
			Icon::Call | Icon::Shield | Icon::Check | Icon::Battery => Hue::Green,
			Icon::Clip | Icon::Heart => Hue::Pink,
			Icon::Clock | Icon::Screen | Icon::Search | Icon::Bluetooth => Hue::Blue,
			Icon::Pin | Icon::Bell | Icon::Warn => Hue::Amber,
			Icon::Phone | Icon::Watch | Icon::Sync | Icon::Keys | Icon::Link => Hue::Cyan,
			Icon::Note | Icon::Chat | Icon::Motion => Hue::Lime,
			Icon::Apps
			| Icon::Key
			| Icon::Lock
			| Icon::Unlock
			| Icon::Down
			| Icon::Back
			| Icon::Forward
			| Icon::Play
			| Icon::Close
			| Icon::Trash
			| Icon::Pencil
			| Icon::More
			| Icon::Gear => Hue::Violet,
		}
	}

	/// The icon's parsed, stroked vector path, cached on first use.
	fn vector_path(self) -> VectorPath {
		ICON_PATHS[usize::from(self as u8)]
			.get_or_init(|| {
				VectorPath::new(PathData::parse(self.path()).expect("a valid icon path")).stroke(
					Stroke::new(Paint::CurrentColor, 1.75)
						.expect("a positive width")
						.round(),
				)
			})
			.clone()
	}
}

/// One decorative line icon. The text beside it names the row, so the icon
/// is hidden from assistive technology; its color is the `text-[...]` in
/// `class`, such as [`ICON`].
pub fn icon(icon: Icon, class: &'static str) -> Element {
	Vector(ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("a positive size"))
		.class(class)
		.path(icon.vector_path())
		.aria_hidden(true)
}

/// A row's icon in a tile of the icon's own colour.
pub fn tile(icon: Icon) -> Element {
	hued_tile(icon, icon.hue())
}

/// An icon in a tile of `hue`.
pub fn hued_tile(icon: Icon, hue: Hue) -> Element {
	View()
		.class(TILE)
		.class(hue.soft())
		.child(self::icon(icon, "w-5 h-5").class(hue.ink()))
}

/// A granted row's icon in its green tile.
pub fn tile_ok(icon: Icon) -> Element {
	View().class(TILE_OK).child(self::icon(icon, ICON_OK))
}

/// A row's icon in the tile that asks for attention.
pub fn tile_warn(icon: Icon) -> Element {
	View().class(TILE_WARN).child(self::icon(icon, ICON_WARN))
}

/// A stopped row's icon in its red tile.
pub fn tile_bad(icon: Icon) -> Element {
	View().class(TILE_BAD).child(self::icon(icon, ICON_BAD))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_drawing_parses() {
		let all = [
			Icon::Pulse,
			Icon::Lock,
			Icon::Unlock,
			Icon::Down,
			Icon::Key,
			Icon::Shield,
			Icon::Pin,
			Icon::Apps,
			Icon::Battery,
			Icon::Heart,
			Icon::Watch,
			Icon::Bluetooth,
			Icon::Motion,
			Icon::Sync,
			Icon::Bell,
			Icon::Check,
			Icon::Back,
			Icon::Chat,
			Icon::Link,
			Icon::Mic,
			Icon::Call,
			Icon::Play,
			Icon::Clip,
			Icon::Screen,
			Icon::Keys,
			Icon::Clock,
			Icon::Search,
			Icon::Close,
			Icon::Forward,
			Icon::Note,
			Icon::Phone,
			Icon::Trash,
			Icon::Pencil,
			Icon::Warn,
			Icon::More,
			Icon::Gear,
		];
		assert_eq!(all.len(), ICON_COUNT);
		for icon in all {
			assert!(PathData::parse(icon.path()).is_ok(), "{icon:?}");
			let _ = icon.vector_path();
		}

		let mark = logo("w-8 h-8");
		assert_eq!(mark.props.accessibility_label.as_deref(), Some("whelmo"));
		let drawing = |part: &Element| part.props.drawing.clone().expect("a part of the mark");
		let launch = [mark_wave(), mark_sun()];
		assert_eq!(mark.children.len(), launch.len());
		for (part, launch) in mark.children.iter().zip(&launch) {
			let (part, launch) = (drawing(part), drawing(launch));
			assert_eq!(part.view_box(), launch.view_box());
			assert_eq!(part.paths(), launch.paths(), "one shape in both places");
		}
		let name = wordmark("w-[68px] h-[24px]");
		assert_eq!(name.props.accessibility_label.as_deref(), Some("whelmo"));
		assert_eq!(
			name.props.drawing.as_ref().expect("wordmark").paths().len(),
			6
		);
		let after = wordmark_after_mark("w-[83px] h-[21px]");
		assert_eq!(after.props.accessibility_label.as_deref(), Some("whelmo"));
		assert_eq!(
			after
				.props
				.drawing
				.as_ref()
				.expect("lettering after the mark")
				.paths()
				.len(),
			5
		);
	}
}
