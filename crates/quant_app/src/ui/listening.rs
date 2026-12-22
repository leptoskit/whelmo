//! The Capture tab's first card: one choice for how much of what it hears
//! whelmo keeps, from nothing to everything, and what goes with that choice.

use leptoskit::native::Role;
use leptoskit::prelude::Element;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;
use quant_model::CaptureChange;
use quant_model::CaptureSettings;
use quant_model::Listening;
use quant_model::SourceRow;

use super::State;
use super::capture::change;
use super::capture::option;
use super::capture::rule;
use super::capture::tick;
use super::kit;
use super::kit::CARD;
use super::kit::LABEL;
use super::kit::MUTED;
use super::kit::ROW_TITLE;
use super::kit::SEGMENTS;
use crate::palette::tint;

/// How long [`Listening::Everything`] can keep sound.
const KEEP: [(Option<u32>, &str); 4] = [
	(Some(30), "30 days"),
	(Some(90), "90 days"),
	(Some(365), "A year"),
	(None, "Until I delete it"),
];

/// Why what is said is not being written down, while a mode asks for it.
pub(super) fn problem(sources: &[SourceRow]) -> Option<String> {
	sources
		.iter()
		.find(|source| source.name == "words" && !source.running)
		.and_then(|source| source.detail.clone())
}

/// The card.
pub(super) fn card(state: &State, settings: &CaptureSettings, problem: Option<&str>) -> Element {
	let mode = settings.listening;
	let mut card = View().class(CARD).child(
		View()
			.class("gap-1")
			.role(Role::RadioGroup)
			.accessibility_label("How much whelmo keeps of what it hears")
			.children(Listening::ALL.map(|choice| row(state, choice, mode, settings))),
	);
	if mode.writes()
		&& let Some(problem) = problem
	{
		card = card.child(
			kit::note(
				"Nothing is being written down yet",
				&super::sentence(problem),
			)
			.test_id("capture-words-problem"),
		);
	}
	if mode == Listening::Everything {
		card = card.child(rule()).child(keep(state, settings));
	}
	if mode != Listening::Off {
		card = card.child(rule()).child(inputs(state, settings));
	}
	if settings.listener {
		let state = state.clone();
		card = card.child(rule()).child(kit::setting(
			"Listener",
			"The older way to write down speech still runs beside this. Turn it off, or pick a \
			 choice above, which replaces it.",
			true,
			"capture-listener",
			move |_| change(&state, CaptureChange::StopListener),
		));
	}
	card.children((mode != Listening::Off || settings.listener).then(|| {
		kit::note(
			"Other people are recorded too",
			"whelmo hears everyone near your computer. Let people know they're being recorded, \
			 and check the rules where you are: some places need everyone's consent.",
		)
	}))
}

/// What a choice means, in a sentence or two.
fn meaning(mode: Listening, hours: u32) -> String {
	match mode {
		Listening::Off => {
			"whelmo doesn't listen. Calls still show in your history, without sound.".to_owned()
		}
		Listening::Calls => {
			"Listens while a calling app uses your microphone, then saves the call and its \
			 transcript."
				.to_owned()
		}
		Listening::Rewind => {
			format!(
				"Always listening, but keeps nothing unless you ask. The last {hours} hours wait \
				 here so you can save what just happened, and older sound deletes itself."
			)
		}
		Listening::Words => {
			"Always listening. Writes down what is said, then deletes the sound a couple of hours \
			 later."
				.to_owned()
		}
		Listening::Everything => {
			"Always listening. Keeps the sound and writes down what is said, so you can read it or \
			 play it back."
				.to_owned()
		}
	}
}

/// One choice: its mark, its name and what it means, pressable as a row.
fn row(state: &State, choice: Listening, mode: Listening, settings: &CaptureSettings) -> Element {
	let on = choice == mode;
	let state = state.clone();
	let mark = View()
		.class(if on {
			tint!(
				"w-[18px] h-[18px] mt-px items-center justify-center rounded-[9px] border \
				 border-outline-hover bg-accent"
			)
		} else {
			tint!(
				"w-[18px] h-[18px] mt-px items-center justify-center rounded-[9px] border \
				 border-outline bg-well"
			)
		})
		.children(on.then(|| View().class("w-[8px] h-[8px] rounded-[4px] bg-white")));
	Pressable(choice.label())
		.role(Role::Radio)
		.aria_checked(on)
		.class(if on {
			tint!("flex-row items-start gap-3 px-3 py-2.5 rounded-lg bg-raised")
		} else {
			tint!(
				"flex-row items-start gap-3 px-3 py-2.5 rounded-lg hover:bg-control-hover \
				 active:bg-control-press"
			)
		})
		.test_id(format!("capture-listen-{}", name(choice)))
		.on_press(move || {
			if !on {
				change(&state, CaptureChange::Listen { mode: choice });
			}
		})
		.child(mark)
		.child(
			View()
				.class("flex-1 min-w-0 gap-0.5")
				.child(Text(choice.label()).class(ROW_TITLE))
				.child(
					Text(meaning(choice, settings.rewind_hours))
						.class(format!("max-w-[560px] {MUTED}")),
				),
		)
}

/// A mode's name in test ids.
fn name(mode: Listening) -> &'static str {
	match mode {
		Listening::Off => "off",
		Listening::Calls => "calls",
		Listening::Rewind => "rewind",
		Listening::Words => "words",
		Listening::Everything => "everything",
	}
}

/// How long to keep the sound, and what that costs.
fn keep(state: &State, settings: &CaptureSettings) -> Element {
	View()
		.class("gap-2")
		.child(Text("Keep the sound for").class(LABEL))
		.child(
			View()
				.class(SEGMENTS)
				.children(KEEP.into_iter().map(|(days, label)| {
					option(
						state,
						label,
						settings.keep_days == days,
						days.map_or_else(
							|| "capture-keep-always".to_owned(),
							|days| format!("capture-keep-{days}"),
						),
						CaptureChange::KeepSound { days },
					)
				})),
		)
		.child(
			Text(
				"About 11 MB an hour from each input. Silence isn't kept, and whelmo stops \
				 keeping sound when the disk has under 5 GB free. What was written down stays \
				 until you delete it. A change here applies from now on.",
			)
			.class(format!("max-w-[560px] {MUTED}")),
		)
}

/// Which inputs it listens to.
fn inputs(state: &State, settings: &CaptureSettings) -> Element {
	View()
		.child(Text("Listens to").class(LABEL))
		.child(tick(
			state,
			"Your microphone",
			settings.rewind_mic,
			"capture-rewind-mic".to_owned(),
			CaptureChange::RewindMic {
				on: !settings.rewind_mic,
			},
		))
		.child(tick(
			state,
			"What this computer plays",
			settings.rewind_system,
			"capture-rewind-system".to_owned(),
			CaptureChange::RewindSystem {
				on: !settings.rewind_system,
			},
		))
}
