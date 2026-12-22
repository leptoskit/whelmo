//! The window's design tokens and the small controls every tab shares.
//!
//! The colours come from [`crate::palette`], in a light and a dark
//! appearance. Text is at least 4.5:1 and the edge of anything you can press
//! at least 3:1 in both, so the window reads the same on GTK, `AppKit` and
//! Win32 without leaning on each toolkit's own switch or checkbox.

use leptoskit::aria::Menu;
use leptoskit::native::Placement;
use leptoskit::native::Role;
use leptoskit::prelude::Element;
use leptoskit::prelude::Heading;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Show;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;
use leptoskit::prelude::With;

use super::Tab;
use crate::palette::Hue;
use crate::palette::tint;
use crate::theme;
use crate::theme::Icon;

// Text, loudest to quietest.

/// A page's title.
pub(super) const PAGE_TITLE: &str =
	tint!("text-[22px] leading-[28px] font-bold tracking-tight text-ink");
/// A card's title.
pub(super) const CARD_TITLE: &str = tint!("text-[15px] leading-6 font-semibold text-ink");
/// A row's name.
pub(super) const ROW_TITLE: &str = tint!("text-sm leading-5 font-semibold text-ink");
/// A paragraph.
pub(super) const BODY: &str = tint!("text-sm leading-[22px] text-body");
/// Secondary explanation.
pub(super) const MUTED: &str = tint!("text-[13px] leading-5 text-muted");
/// A time, a count, an id: the smallest text, still 6:1 on a card.
pub(super) const META: &str = tint!("text-xs leading-4 text-meta");
/// The small heading over a group of settings or rows. It keeps out of the
/// link colour, so it never looks pressable.
pub(super) const EYEBROW: &str = tint!("text-[13px] leading-5 font-semibold text-muted");
/// A label inside a card, over a group of controls.
pub(super) const LABEL: &str = tint!("text-sm leading-5 font-semibold text-ink");
/// Why something failed.
pub(super) const PROBLEM: &str = tint!("text-sm leading-[22px] text-bad");

// Surfaces.

/// A card on the window.
pub(super) const CARD: &str = tint!("gap-4 p-5 rounded-2xl border border-edge bg-card");
/// The one raised card on a page, in the page's colour.
pub(super) fn hero(hue: Hue) -> Element {
	View()
		.class("gap-4 p-5 rounded-2xl border")
		.class(hue.edge())
		.class(hue.wash())
}
/// A card that holds a list: rows draw their own padding and dividers.
pub(super) const LIST: &str = tint!("rounded-2xl overflow-hidden border border-edge bg-card");
/// One row of a [`LIST`], below the first.
pub(super) const LIST_ROW: &str =
	tint!("flex-row items-start gap-3 px-5 py-4 border-t border-edge hover:bg-row-hover");
/// The first row of a [`LIST`].
pub(super) const LIST_FIRST: &str =
	tint!("flex-row items-start gap-3 px-5 py-4 hover:bg-row-hover");
/// A field's frame. The field inside stays transparent so every toolkit
/// draws the same rounded box, at the same 36 pt height as the main buttons.
pub(super) const FIELD: &str =
	tint!("flex-row items-center h-9 px-3 rounded-lg border border-outline bg-field");
/// A field's frame that fills the rest of its row.
pub(super) const FIELD_GROW: &str = tint!(
	"flex-1 min-w-0 flex-row items-center h-9 px-3 rounded-lg border border-outline bg-field"
);
/// A text field inside [`FIELD`].
pub(super) const INPUT: &str =
	tint!("flex-1 min-h-8 h-full bg-transparent border-0 text-sm text-ink");

/// A text field with a `hint` while it is `empty`, inside a frame `height`
/// points tall. The hint is drawn here, behind the input: a Mac colours its
/// own at 1.6:1 in light mode. Give the input its accessibility label.
pub(super) fn hinted(
	input: Element,
	height: u8,
	hint: &'static str,
	empty: impl Fn() -> bool + Send + Sync + 'static,
) -> Element {
	View()
		.class("relative flex-1 min-w-0 self-stretch")
		.class(words_below_the_top(height))
		.child(
			View()
				.class("absolute inset-0 justify-center")
				.aria_hidden(true)
				.child(Show(empty, move || {
					Text(hint).class(tint!("text-sm leading-5 text-meta truncate"))
				})),
		)
		.child(input.class(tint!(
			"flex-1 min-h-0 bg-transparent border-0 text-sm text-ink"
		)))
}

/// Where a field starts in its frame. leptoskit 0.5.1 puts a Mac field's
/// words at the top of its box, so there the box starts lower and its words
/// come out level with the hint. The next leptoskit centres them, and this
/// goes with it.
const fn words_below_the_top(height: u8) -> &'static str {
	if !cfg!(feature = "macos") {
		return "pt-0";
	}
	match height {
		44 => "pt-3",
		42 => "pt-[10px]",
		_ => "pt-[7px]",
	}
}

/// The frame around a one-of-many choice: its [`option`]s sit inside it as
/// segments, the way a native segmented control draws.
pub(super) const SEGMENTS_FULL: &str =
	tint!("flex-row flex-wrap gap-1 p-1 rounded-xl border border-outline bg-well");
/// The frame of a one-of-many choice that sizes to its options.
pub(super) const SEGMENTS: &str = tint!(
	"flex-row flex-wrap self-start max-w-full gap-1 p-1 rounded-xl border border-outline bg-well"
);

// Buttons: 36 pt for card actions (aligned with fields), 32 pt for row actions.
// White on the accent is 6.1:1.

/// The one main action in a card.
pub(super) const PRIMARY: &str = tint!(
	"min-h-[36px] px-4 py-1.5 rounded-lg border border-accent-edge bg-accent text-white \
	 text-[13px] font-semibold hover:bg-accent-hover active:bg-accent-press"
);
/// An ordinary action, with a calm edge that stays above 3:1.
pub(super) const SECONDARY: &str = tint!(
	"min-h-[36px] px-4 py-1.5 rounded-lg border border-outline bg-control text-ink text-[13px] \
	 font-medium hover:bg-control-hover hover:border-outline-hover active:bg-control-press \
	 active:border-outline-hover"
);
/// The main action while it can't be taken yet: the same button with no
/// accent and a fainter edge, still readable. macOS fades a disabled button's
/// title by half again, so there it starts from the full ink.
pub(super) const PRIMARY_OFF: &str = if cfg!(feature = "macos") {
	tint!(
		"min-h-[36px] px-4 py-1.5 rounded-lg border border-edge-strong bg-quiet text-ink \
		 text-[13px] font-semibold"
	)
} else {
	tint!(
		"min-h-[36px] px-4 py-1.5 rounded-lg border border-edge-strong bg-quiet text-muted \
		 text-[13px] font-semibold"
	)
};

/// A text-weight action that stays out of the way.
pub(super) const QUIET: &str = tint!(
	"min-h-[36px] px-3 py-1.5 rounded-lg bg-transparent text-link text-[13px] font-medium \
	 hover:bg-control-hover active:bg-control-press"
);
/// A row's own action, such as Play or Rename: small, outlined, the same on
/// every page.
pub(super) const ROW_ACTION: &str = tint!(
	"min-h-[32px] px-3 py-1.5 rounded-lg border border-outline bg-control text-ink text-[13px] \
	 font-medium hover:bg-control-hover hover:border-outline-hover active:bg-control-press \
	 active:border-outline-hover"
);
/// The first step of deleting or taking something back: red text on an
/// outline, so it never reads as an ordinary action. The step that confirms
/// it is filled red.
pub(super) const QUIET_DANGER: &str = tint!(
	"min-h-[32px] px-3 py-1.5 rounded-lg border border-bad-outline bg-transparent text-bad \
	 text-[13px] font-medium hover:bg-bad-soft hover:border-bad active:bg-bad-press \
	 active:border-bad"
);
/// The action that deletes or stops something for good. White is 5.4:1.
pub(super) const DANGER: &str = tint!(
	"min-h-[36px] px-4 py-1.5 rounded-lg border border-danger-edge bg-danger text-white \
	 text-[13px] font-semibold hover:bg-danger-hover active:bg-danger-press"
);

/// How a [`badge`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
	/// Done, allowed, verified.
	Good,
	/// Waiting, or worth a look.
	Warn,
	/// Denied, failed, broken.
	Bad,
	/// Neither.
	Plain,
}

/// A small status pill.
///
/// Round shapes in this window name half their own height as the radius and
/// never use `rounded-full`: macOS draws nothing at all for a radius larger
/// than half the box (leptoskit 0.5.1).
pub(super) fn badge(tone: Tone, text: impl Into<String>) -> Element {
	let (frame, ink) = match tone {
		Tone::Good => (tint!("bg-good-soft border-good-edge"), tint!("text-good")),
		Tone::Warn => (tint!("bg-warn-soft border-warn-edge"), tint!("text-warn")),
		Tone::Bad => (tint!("bg-bad-soft border-bad-edge"), tint!("text-bad")),
		// No edge, so it never looks like a button.
		Tone::Plain => (tint!("bg-quiet border-quiet"), tint!("text-body")),
	};
	View()
		.class(format!(
			"self-start px-2 py-0.5 rounded-[11px] border {frame}"
		))
		.child(Text(text.into()).class(format!("text-xs leading-4 font-semibold {ink}")))
}

/// The title block every tab opens with: its icon in the page's own colour,
/// what this page is, in a sentence, and its main action on the right.
pub(super) fn page(
	tab: Tab,
	title: &str,
	subtitle: impl Into<String>,
	action: Option<Element>,
) -> Element {
	let hue = tab.hue();
	View()
		.class("flex-row items-start gap-3.5 pb-1")
		.child(
			View()
				.class("w-12 h-12 shrink-0 items-center justify-center rounded-2xl border")
				.class(hue.soft())
				.class(hue.edge())
				.child(theme::icon(tab.icon(), "w-6 h-6").class(hue.ink())),
		)
		.child(
			View()
				.class("flex-1 gap-1")
				.child(
					Heading(1, title.to_owned())
						.class(PAGE_TITLE)
						.test_id("page-title"),
				)
				.child(Text(subtitle.into()).class(MUTED)),
		)
		.children(action)
}

/// A designed empty state: an icon, what will show here, and how to get it.
pub(super) fn empty(icon: Icon, title: &str, text: &str) -> Element {
	View()
		.class(tint!(
			"items-center gap-3 px-8 py-10 rounded-2xl border border-edge bg-sunken"
		))
		.child(theme::tile(icon))
		.child(Text(title.to_owned()).class(CARD_TITLE))
		.child(Text(text.to_owned()).class(tint!(
			"max-w-[420px] text-[13px] leading-relaxed text-center text-muted"
		)))
}

/// An on/off switch drawn the same on every platform. The knob's side says
/// on or off, not only its colour.
pub(super) fn toggle(
	label: &str,
	on: bool,
	test: impl Into<String>,
	act: impl Fn(bool) + Send + Sync + 'static,
) -> Element {
	Pressable(label.to_owned())
		.role(Role::Switch)
		.aria_checked(on)
		.class(if on {
			tint!(
				"flex-row items-center justify-end w-12 h-7 px-[3px] rounded-[14px] border \
				 border-outline-hover bg-accent hover:bg-accent-hover active:bg-accent-press"
			)
		} else {
			tint!(
				"flex-row items-center justify-start w-12 h-7 px-[3px] rounded-[14px] border \
				 border-outline bg-control hover:bg-control-hover hover:border-outline-hover \
				 active:bg-control-press"
			)
		})
		.test_id(test.into())
		.on_press(move || act(!on))
		.child(View().class(if on {
			"w-[20px] h-[20px] rounded-[10px] bg-white"
		} else {
			tint!("w-[20px] h-[20px] rounded-[10px] bg-knob")
		}))
}

/// A checkbox and its label, pressable as one row.
pub(super) fn check(
	label: &str,
	on: bool,
	test: impl Into<String>,
	act: impl Fn(bool) + Send + Sync + 'static,
) -> Element {
	let mut boxed = View().class(if on {
		tint!(
			"w-[18px] h-[18px] items-center justify-center rounded-[5px] border \
			 border-outline-hover bg-accent"
		)
	} else {
		tint!(
			"w-[18px] h-[18px] items-center justify-center rounded-[5px] border border-outline \
			 bg-well"
		)
	});
	if on {
		boxed = boxed.child(theme::icon(Icon::Check, "w-3.5 h-3.5 text-white"));
	}
	Pressable(label.to_owned())
		.role(Role::Checkbox)
		.aria_checked(on)
		.class(tint!(
			"flex-row items-center gap-3 py-2 rounded-md hover:bg-control-hover \
			 active:bg-control-press"
		))
		.test_id(test.into())
		.on_press(move || act(!on))
		.child(boxed)
		.child(Text(label.to_owned()).class(format!("flex-1 min-w-0 {BODY}")))
}

/// One segment of a [`SEGMENTS`] choice: the chosen one is filled and set
/// in bold, the way a native segmented control marks it.
pub(super) fn option(
	label: &str,
	chosen: bool,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	segment(label, chosen, false, test, act)
}

/// A segment that shares the control's width with the others, for a
/// [`SEGMENTS_FULL`] choice.
pub(super) fn option_fill(
	label: &str,
	chosen: bool,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	segment(label, chosen, true, test, act)
}

const fn segment_fill(chosen: bool) -> &'static str {
	if chosen {
		tint!("bg-accent hover:bg-accent-hover active:bg-accent-press")
	} else {
		tint!("bg-transparent hover:bg-control-hover active:bg-control-press")
	}
}

fn segment(
	label: &str,
	chosen: bool,
	fill: bool,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	// A full-width choice packs several segments on a line. Below md, where
	// seven filters need two rows, each asks for a quarter of the width, so
	// the rows hold four and three rather than six and one. The floor, 8 pt a
	// letter and the edges, keeps the smallest window from breaking a word.
	let grow = if fill {
		format!(
			"grow justify-center max-md:basis-[22%] max-md:min-w-[{}px]",
			16 + 8 * label.chars().count()
		)
	} else {
		String::new()
	};
	let pad = if fill { "px-2 md:px-3" } else { "px-3" };
	Pressable(label.to_owned())
		.role(Role::Radio)
		.aria_checked(chosen)
		.class(format!(
			"{grow} flex-row items-center min-h-[28px] {pad} rounded-lg"
		))
		.class(segment_fill(chosen))
		.test_id(test.into())
		.on_press(act)
		.child(Text(label.to_owned()).class(if chosen {
			"text-[13px] font-semibold text-white"
		} else {
			tint!("text-[13px] font-medium text-body")
		}))
}

/// A row's secondary action as an icon in a 32 pt square: Rename, Remove,
/// More. `label` names the thing it acts on, for assistive technology.
pub(super) fn icon_action(
	icon: Icon,
	label: String,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	Pressable(label)
		.class(tint!(
			"w-8 h-8 items-center justify-center rounded-lg border border-outline bg-control \
			 hover:bg-control-hover hover:border-outline-hover active:bg-control-press \
			 active:border-outline-hover"
		))
		.test_id(test.into())
		.on_press(act)
		.child(theme::icon(icon, tint!("w-4 h-4 text-ink")))
}

/// One action in a [`row_menu`].
pub(super) struct RowAction {
	icon: Icon,
	label: &'static str,
	danger: bool,
	act: Box<dyn Fn() + Send + Sync>,
}

impl RowAction {
	/// An ordinary action.
	pub(super) fn new(
		icon: Icon,
		label: &'static str,
		act: impl Fn() + Send + Sync + 'static,
	) -> Self {
		Self {
			icon,
			label,
			danger: false,
			act: Box::new(act),
		}
	}

	/// An action that deletes, drawn red.
	pub(super) fn danger(
		icon: Icon,
		label: &'static str,
		act: impl Fn() + Send + Sync + 'static,
	) -> Self {
		Self {
			danger: true,
			..Self::new(icon, label, act)
		}
	}
}

/// Everything a row can do, behind its three dots. `open` holds the `id` of
/// the one row whose menu shows, so a right-click on the row can open it too.
/// `about` names the row for assistive technology.
pub(super) fn row_menu(
	open: RwSignal<Option<String>>,
	id: &str,
	about: &str,
	actions: impl IntoIterator<Item = RowAction>,
) -> Element {
	let button = icon_action(
		Icon::More,
		format!("More for {about}"),
		format!("more-{id}"),
		|| {},
	);
	menu(open, id, button, actions)
}

/// A menu that hangs from `button`, which must not act on its own press.
pub(super) fn menu(
	open: RwSignal<Option<String>>,
	id: &str,
	button: Element,
	actions: impl IntoIterator<Item = RowAction>,
) -> Element {
	let own = id.to_owned();
	let shown = open.with(|open| open.as_deref() == Some(id));
	let button = if shown {
		button.class(tint!("bg-control-press border-outline-hover"))
	} else {
		button
	};
	let menu = Menu::new(format!("menu-{id}"), shown)
		.placement(Placement::BelowEnd)
		.button(button)
		.on_toggle(move |show| open.set(show.then(|| own.clone())));
	let mut menu = Element::from(actions.into_iter().fold(menu, |menu, action| {
		let (icon, text) = if action.danger {
			(tint!("w-4 h-4 text-bad"), tint!("text-bad"))
		} else {
			(tint!("w-4 h-4 text-body"), tint!("text-ink"))
		};
		menu.item(action.label, action.act).content(
			View()
				.class(tint!(
					"flex-row items-center gap-2.5 min-w-[148px] min-h-[32px] px-2.5 rounded-md \
					 hover:bg-control-press"
				))
				.child(theme::icon(action.icon, icon))
				.child(
					Text(action.label).class(format!("text-[13px] leading-5 font-medium {text}")),
				),
		)
	}));
	// The SDK's menu brings no panel. The list is the menu's last child, after
	// its button, so it is drawn here.
	if let Some(list) = menu.children.pop() {
		menu.children.push(list.class(tint!(
			"gap-0.5 p-1.5 rounded-xl border border-edge-strong bg-raised"
		)));
	}
	menu
}

/// One switch on its own row: what it is, what it means, and the switch.
pub(super) fn setting(
	title: &str,
	detail: &str,
	on: bool,
	test: impl Into<String>,
	act: impl Fn(bool) + Send + Sync + 'static,
) -> Element {
	View()
		.class("flex-row items-start gap-4")
		.child(
			View()
				.class("flex-1 gap-1")
				.child(Text(title.to_owned()).class(ROW_TITLE))
				.child(Text(detail.to_owned()).class(format!("max-w-[540px] {MUTED}"))),
		)
		.child(toggle(title, on, test, act))
}

/// A heading over a group of cards, outside them: an optional icon, the
/// words, and an optional action on the right.
pub(super) fn section(icon: Option<Icon>, title: &str, action: Option<Element>) -> Element {
	View()
		.class("flex-row items-center gap-2 min-h-[28px]")
		.children(icon.map(|icon| theme::icon(icon, tint!("w-4 h-4 text-link"))))
		.child(Heading(2, title.to_owned()).class(format!("flex-1 {EYEBROW}")))
		.children(action)
}

/// A headed group on a page: add its cards as children. Every page uses this,
/// so a heading sits the same distance above what it names everywhere.
pub(super) fn group(title: &str, action: Option<Element>) -> Element {
	View().class("gap-2").child(section(None, title, action))
}

/// Words quoted from a recording or an answer: one rule, the body colour.
pub(super) fn excerpt(text: &str) -> Element {
	View()
		.class(tint!("pl-3 border-l-2 border-edge-strong"))
		.child(Text(text.to_owned()).class(tint!("text-[13px] leading-5 text-body")))
}

/// A caution beside a setting: an amber rule and plain text.
pub(super) fn note(head: &str, text: &str) -> Element {
	View()
		.class(tint!("gap-1 py-1 pl-4 border-l-2 border-warn"))
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(theme::icon(Icon::Warn, tint!("w-4 h-4 text-warn")))
				.child(
					Text(head.to_owned())
						.class(tint!("text-[13px] leading-5 font-semibold text-warn")),
				),
		)
		.children(
			(!text.is_empty())
				.then(|| Text(text.to_owned()).class(format!("max-w-[540px] {MUTED}"))),
		)
}

/// Whether a source, a grant or a device is on: a dot and a word.
pub(super) fn status(on: bool, word: &str) -> Element {
	View()
		.class("flex-row items-center gap-1.5")
		.child(View().class(if on {
			tint!("w-2 h-2 rounded-[4px] bg-good")
		} else {
			tint!("w-2 h-2 rounded-[4px] border border-outline")
		}))
		.child(Text(word.to_owned()).class(if on {
			tint!("text-xs font-medium text-good")
		} else {
			tint!("text-xs font-medium text-muted")
		}))
}
