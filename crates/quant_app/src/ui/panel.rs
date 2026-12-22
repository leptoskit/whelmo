//! The quick panel: what drops down from the menu bar or the tray.
//!
//! It is a second, smaller view of the same service, for the few things worth
//! doing without opening the window: keep what was just said, pause, choose how
//! much is kept from now on, and get back to the latest clips. The host draws
//! its frame and decides where it hangs; this fills it, at about 360 by 616
//! points.

use leptoskit::native::Role;
use leptoskit::native::reactive::For;
use leptoskit::native::reactive::Show;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::ScrollView;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::Update;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use leptoskit::prelude::WithUntracked;
use leptoskit::prelude::component;
use quant_model::CaptureChange;
use quant_model::Command;
use quant_model::Link;
use quant_model::Listening;
use quant_model::Moment;
use quant_model::Notice;
use quant_model::Settings;
use quant_model::Snapshot;

use super::State;
use super::activity;
use super::detail;
use super::kit;
use super::kit::EYEBROW;
use super::kit::META;
use super::kit::MUTED;
use super::kit::SECONDARY;
use super::kit::SEGMENTS_FULL;
use super::link_card;
use super::listening;
use super::unlock_form;
use crate::palette::Hue;
use crate::palette::tint;
use crate::theme;
use crate::theme::Icon;

/// The spans on offer, as [`quant_model::QUICK_SAVES`] lists them: the figure,
/// its unit, its colour and its edge. Warmer is closer to now.
const SAVES: [(u32, &str, &str, Hue, &str); 6] = [
	(5, "5", "min", Hue::Coral, tint!("border-coral-line")),
	(15, "15", "min", Hue::Amber, tint!("border-amber-line")),
	(30, "30", "min", Hue::Pink, tint!("border-pink-line")),
	(60, "1", "hour", Hue::Violet, tint!("border-violet-line")),
	(100, "100", "min", Hue::Blue, tint!("border-blue-line")),
	(180, "3", "hours", Hue::Cyan, tint!("border-cyan-line")),
];

/// The clips listed. The rest are in the window.
const LATEST: usize = 2;

/// The frame's colour. macOS puts the panel on its own translucent material,
/// so there the guest leaves it clear.
const FRAME: &str = if cfg!(feature = "macos") {
	"flex-1 bg-transparent"
} else {
	tint!("flex-1 bg-window")
};

/// Whether the panel can stay on the screen. A Mac has a widget for that.
const PINS: bool = !cfg!(feature = "macos");

const SAVE_KEY: &str = tint!(
	"flex-1 min-w-0 h-[58px] items-center justify-center rounded-xl border \
	 hover:border-outline-hover active:border-ink"
);
/// A length of pause, small enough for one line.
const CHIP: &str = tint!(
	"min-h-[28px] px-2.5 py-1 rounded-lg border border-outline bg-control text-ink text-xs \
	 font-medium hover:bg-control-hover hover:border-outline-hover active:bg-control-press"
);

/// What the panel keeps for itself.
#[derive(Clone, Copy)]
pub struct Quick {
	/// The span being saved, until the service answers.
	pub saving: RwSignal<Option<u32>>,
	/// What the person asked for while the vault was locked. It is sent once
	/// they unlock, and forgotten if they cancel or put the panel away.
	wanted: RwSignal<Option<Wanted>>,
	/// Whether Touch ID is asking. Its sheet takes the focus, which may put
	/// the panel away while the person is still answering.
	pub(super) touching: RwSignal<bool>,
}

/// A command that waits for the vault, and what to call it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Wanted {
	/// Off the record, for so many minutes or until resumed.
	Pause(Option<u32>),
	Resume,
	/// Keep this much of what is heard from now on.
	Listen(Listening),
}

impl Wanted {
	fn title(self) -> &'static str {
		match self {
			Self::Pause(_) => "Unlock to pause recording",
			Self::Resume => "Unlock to resume recording",
			Self::Listen(_) => "Unlock to change what whelmo keeps",
		}
	}

	fn send(self, state: &State) {
		match self {
			Self::Pause(minutes) => state.send(Command::Pause { minutes }),
			Self::Resume => state.send(Command::Resume),
			Self::Listen(mode) => super::capture::change(state, CaptureChange::Listen { mode }),
		}
	}
}

impl Quick {
	/// Nothing under way.
	#[must_use]
	pub fn new() -> Self {
		Self {
			saving: RwSignal::new(None),
			wanted: RwSignal::new(None),
			touching: RwSignal::new(false),
		}
	}
}

impl Default for Quick {
	fn default() -> Self {
		Self::new()
	}
}

/// The service answered a save.
pub fn finish_save(quick: Quick, minutes: u32) {
	if quick.saving.get_untracked() == Some(minutes) {
		quick.saving.set(None);
	}
}

/// Keep up with a snapshot that is about to show: send what waited for the
/// vault once it opens, and forget what was typed when the panel goes away.
pub(super) fn follow(state: &State, next: &Snapshot) {
	let quick = state.quick;
	let closed = !next.panel_open && state.snapshot.with_untracked(|s| s.panel_open);
	if closed && !quick.touching.get_untracked() {
		forget(state);
		quick.saving.set(None);
		state.problem.set(None);
		settle(state);
	}
	if next.owner.is_some()
		&& let Some(wanted) = quick.wanted.get_untracked()
	{
		forget(state);
		wanted.send(state);
	}
}

/// Touch ID has answered, one way or the other.
#[cfg_attr(
	not(all(target_arch = "wasm32", feature = "macos")),
	allow(dead_code, reason = "only the Mac's guest asks for Touch ID")
)]
pub(super) fn touched(state: &State) {
	state.quick.touching.set(false);
	if !state.snapshot.with_untracked(|s| s.panel_open) {
		forget(state);
	}
}

/// Forget why the last change of mode failed: something newer was asked for,
/// or the panel went away.
fn settle(state: &State) {
	if state
		.capture
		.with_untracked(|panel| panel.problem.is_some())
	{
		state.capture.update(|panel| panel.problem = None);
	}
}

/// Drop what waited for the vault, and any passphrase typed for it.
fn forget(state: &State) {
	if state.quick.wanted.with_untracked(Option::is_some) {
		state.quick.wanted.set(None);
	}
	if !state.passphrase.with_untracked(String::is_empty) {
		state.passphrase.set(String::new());
	}
}

/// The panel.
#[component]
pub fn Panel(state: State) -> Element {
	View()
		.class(FRAME)
		.child(header(&state))
		.child(
			ScrollView()
				.class("flex-1 min-h-0")
				.child(View().class("px-4 pb-4").child(body(&state))),
		)
		.child(footer(&state))
}

/// What whelmo is doing, and the switch that stops it.
fn header(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	View()
		.class("flex-row items-center gap-3 px-4 pt-4 pb-3")
		.child(theme::logo("w-8 h-8"))
		.child(View().class("flex-1 min-w-0").child(For(
			move || vec![snapshot.with(|s| (activity(s), detail(activity(s).0, &s.headline)))],
			Clone::clone,
			|((word, live), line)| {
				View()
					.class("gap-0.5")
					.child(
						View()
							.class("flex-row items-center gap-1.5")
							.child(View().class(if live {
								tint!("w-2 h-2 rounded-[4px] bg-live animate-pulse")
							} else if word == "Paused" {
								tint!("w-2 h-2 rounded-[4px] bg-warn")
							} else {
								tint!("w-2 h-2 rounded-[4px] border border-outline")
							}))
							.child(
								Text(word)
									.class(tint!("text-[15px] leading-5 font-semibold text-ink"))
									.test_id("panel-state"),
							),
					)
					.children((!line.is_empty()).then(|| Text(line).class(META)))
			},
		)))
		.child(For(
			move || {
				vec![snapshot.with(|s| {
					let (_, live) = activity(s);
					(s.link == Link::Ready && (live || s.paused)).then_some(!s.paused)
				})]
			},
			|on| *on,
			move |on| {
				let Some(on) = on else {
					return View();
				};
				let state = state.clone();
				kit::toggle("Recording", on, "panel-recording", move |on| {
					ask(
						&state,
						if on {
							Wanted::Resume
						} else {
							Wanted::Pause(None)
						},
					);
				})
			},
		))
}

/// Do what only the owner may, by way of the passphrase if the vault is
/// locked.
fn ask(state: &State, wanted: Wanted) {
	settle(state);
	if state.snapshot.with_untracked(|s| s.owner.is_some()) {
		wanted.send(state);
	} else {
		state.quick.wanted.set(Some(wanted));
		state.ask_to_unlock();
	}
}

fn body(state: &State) -> Element {
	let snapshot = state.snapshot;
	let ready = move || snapshot.with(|s| s.link == Link::Ready);
	let (connected, unlock) = (state.clone(), state.clone());
	let wanted = state.quick.wanted;
	View()
		.child(For(
			move || {
				vec![
					snapshot.with(|s| {
						(s.link != Link::Ready).then(|| (s.link.clone(), s.daemon.clone()))
					}),
				]
			},
			Clone::clone,
			|link| link.map_or_else(View, |(link, daemon)| link_card(&link, daemon.as_deref())),
		))
		.child(For(
			move || wanted.get().into_iter().collect::<Vec<_>>(),
			|wanted| *wanted,
			move |wanted| unlock_card(&unlock, wanted),
		))
		.child(Show(ready, move || {
			View()
				.child(saves(&connected))
				.child(pauses(&connected))
				.child(listens(&connected))
				.child(permissions(&connected))
				.child(latest(&connected))
		}))
}

/// The passphrase, asked for where the person already is.
fn unlock_card(state: &State, wanted: Wanted) -> Element {
	let cancel = state.clone();
	View()
		.class(tint!(
			"gap-3 p-3.5 mb-4 rounded-xl border border-edge-strong bg-raised"
		))
		.test_id("panel-unlock")
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(theme::icon(Icon::Lock, tint!("w-4 h-4 text-link")))
				.child(
					Text(wanted.title())
						.class(tint!("flex-1 text-[13px] leading-5 font-semibold text-ink")),
				)
				.child(
					Button("Cancel")
						.class(CHIP)
						.test_id("panel-unlock-cancel")
						.on_press(move || {
							forget(&cancel);
							cancel.problem.set(None);
						}),
				),
		)
		.child(unlock_form(state))
}

/// The point of the panel: one press keeps the last few minutes, or hours.
pub(super) fn saves(state: &State) -> Element {
	View()
		.class("gap-2")
		.test_id("panel-saves")
		.child(Text("Save the last").class(EYEBROW))
		.children(SAVES.chunks(3).map(|row| {
			View()
				.class("flex-row gap-2")
				.children(row.iter().map(|save| save_key(state, *save)))
		}))
		.child(outcome(state))
}

fn save_key(
	state: &State,
	(minutes, figure, unit, hue, edge): (u32, &'static str, &'static str, Hue, &'static str),
) -> Element {
	let state = state.clone();
	let spoken = match unit {
		"min" => "minutes",
		unit => unit,
	};
	Pressable(if minutes == 60 {
		"Save the last hour".to_owned()
	} else {
		format!("Save the last {figure} {spoken}")
	})
	.class(SAVE_KEY)
	.class(edge)
	.class(hue.soft())
	.test_id(format!("panel-save-{minutes}"))
	.on_press(move || {
		settle(&state);
		state.quick.saving.set(Some(minutes));
		state.send(Command::Save { minutes });
	})
	.child(Text(figure).class(tint!("text-[19px] leading-6 font-bold text-ink")))
	.child(Text(unit).class(tint!("text-xs leading-4 font-medium text-body")))
}

/// How the save is going, or what became of the last thing asked for. One
/// line that is always there, so nothing below it moves.
fn outcome(state: &State) -> Element {
	let (snapshot, problem, saving) = (state.snapshot, state.problem, state.quick.saving);
	let capture = state.capture;
	For(
		move || {
			let failed = problem
				.get()
				.or_else(|| capture.with(|panel| panel.problem.clone()));
			let saving = saving.get();
			vec![snapshot.with(|s| says(s, failed, saving))]
		},
		Clone::clone,
		|(notice, icon)| {
			let ink = if notice.error {
				tint!("flex-1 text-xs leading-4 font-medium text-bad")
			} else if icon.is_some() {
				tint!("flex-1 text-xs leading-4 font-medium text-body")
			} else {
				tint!("flex-1 text-xs leading-4 text-meta")
			};
			View()
				.class("flex-row items-center gap-1.5 min-h-[20px]")
				.children(icon.map(|kind| {
					theme::icon(kind, "w-3.5 h-3.5").class(if notice.error {
						tint!("text-bad")
					} else {
						tint!("text-good")
					})
				}))
				.child(
					Text(notice.text)
						.class(ink)
						.test_id("panel-notice")
						.role(if notice.error {
							Role::Alert
						} else {
							Role::Status
						}),
				)
		},
	)
}

/// The line under the save keys, and whether it is a result.
fn says(
	snapshot: &Snapshot,
	failed: Option<String>,
	saving: Option<u32>,
) -> (Notice, Option<Icon>) {
	let plain = |text: &str| {
		(
			Notice {
				text: text.to_owned(),
				error: false,
			},
			None,
		)
	};
	if let Some(text) = failed {
		return (Notice { text, error: true }, Some(Icon::Warn));
	}
	if saving.is_some() {
		return plain("Saving…");
	}
	if let Some(notice) = snapshot
		.notice
		.clone()
		.filter(|notice| !notice.text.is_empty() && notice.text != snapshot.headline)
	{
		let icon = if notice.error {
			Icon::Warn
		} else {
			Icon::Check
		};
		return (notice, Some(icon));
	}
	if snapshot.paused {
		return plain("Paused. Audio from before the pause can still be saved.");
	}
	plain(match snapshot.listening {
		Some(Listening::Off) => "Not listening, so there is nothing new to save.",
		Some(Listening::Calls) => "Only calls are heard, so only calls can be saved.",
		_ => "Clips are transcribed on this computer.",
	})
}

/// Off the record for a while. The switch at the top is for good.
fn pauses(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	Show(
		move || snapshot.with(|s| activity(s).1),
		move || {
			View()
				.class(tint!(
					"flex-row items-center gap-2 mt-3 pt-3 border-t border-edge"
				))
				.child(Text("Pause for").class(tint!("flex-1 text-[13px] leading-5 text-body")))
				.children([(15, "15 min"), (30, "30 min"), (60, "1 hour")].map(
					|(minutes, label)| {
						let state = state.clone();
						Button(label)
							.class(CHIP)
							.accessibility_label(format!("Pause for {label}"))
							.test_id(format!("panel-pause-{minutes}"))
							.on_press(move || {
								ask(&state, Wanted::Pause(Some(minutes)));
							})
					},
				))
		},
	)
}

/// How much of what is heard is kept. The window has the rest: listening only
/// during calls, or not at all.
fn listens(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || {
			snapshot.with(|s| {
				s.listening
					.map(|mode| {
						let line = listening::problem(&s.sources);
						let failed = line.is_some();
						(mode, failed, line.unwrap_or_else(|| keeps(mode, s.paused)))
					})
					.into_iter()
					.collect::<Vec<_>>()
			})
		},
		Clone::clone,
		move |(mode, failed, line)| {
			let ink = if failed {
				tint!("text-xs leading-4 text-warn")
			} else {
				tint!("text-xs leading-4 text-meta")
			};
			View()
				.class(tint!("gap-2 mt-3 pt-3 border-t border-edge"))
				.child(
					View()
						.class(SEGMENTS_FULL)
						.role(Role::RadioGroup)
						.aria_label("Always listening")
						.children(
							[
								(Listening::Rewind, "rewind"),
								(Listening::Words, "words"),
								(Listening::Everything, "everything"),
							]
							.map(|(choice, test)| {
								let state = state.clone();
								kit::option_fill(
									choice.label(),
									choice == mode,
									format!("panel-listen-{test}"),
									move || {
										if choice != mode {
											ask(&state, Wanted::Listen(choice));
										}
									},
								)
							}),
						),
				)
				.child(Text(line).class(ink).test_id("panel-listening"))
		},
	)
}

/// What a mode means, in a line.
fn keeps(mode: Listening, paused: bool) -> String {
	let kept = match mode {
		Listening::Off => return "Not listening. Choose one to start.".to_owned(),
		Listening::Calls => return "Listening only during calls.".to_owned(),
		Listening::Rewind => "Keeps only what you save.",
		Listening::Words => "Keeps the words, not the sound.",
		Listening::Everything => "Keeps the words and the sound.",
	};
	if paused {
		kept.to_owned()
	} else {
		format!("Always listening. {kept}")
	}
}

/// What the system still has to allow, once for each of its panes.
fn permissions(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || {
			snapshot.with(|s| {
				let mut panes: Vec<Settings> = Vec::new();
				for pane in s.sources.iter().filter_map(|source| source.settings) {
					if !panes.contains(&pane) {
						panes.push(pane);
					}
				}
				panes
			})
		},
		|pane| *pane,
		move |pane| {
			let state = state.clone();
			let (what, id) = match pane {
				Settings::ScreenRecording => ("Screen recording is off", "screen"),
				Settings::Microphone => ("The microphone is off", "microphone"),
			};
			View()
				.class(tint!(
					"flex-row items-center gap-2 mt-3 pl-3 pr-2 py-2 rounded-xl border \
					 border-warn-edge bg-warn-soft"
				))
				.child(theme::icon(Icon::Warn, tint!("w-4 h-4 text-warn")))
				.child(
					Text(what).class(tint!("flex-1 text-[13px] leading-5 font-medium text-warn")),
				)
				.child(
					Button("Open Settings")
						.class(CHIP)
						.test_id(format!("panel-settings-{id}"))
						.on_press(move || {
							state.send(Command::OpenSettings { pane });
							state.send(Command::ClosePanel);
						}),
				)
		},
	)
}

/// The latest clips, each a press away from playing.
fn latest(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || vec![snapshot.with(|s| s.moments.iter().take(LATEST).cloned().collect::<Vec<_>>())],
		Clone::clone,
		move |moments| {
			let view = View()
				.class(tint!("gap-1 mt-3 pt-3 border-t border-edge"))
				.child(Text("Latest clips").class(EYEBROW));
			if moments.is_empty() {
				return view.child(
					Text("Nothing saved yet. Pick a length above to keep what was just said.")
						.class(MUTED),
				);
			}
			view.children(moments.iter().map(|moment| clip(&state, moment)))
		},
	)
}

fn clip(state: &State, moment: &Moment) -> Element {
	let state = state.clone();
	let id = moment.id.clone();
	let call = moment.title.starts_with("Call on ");
	Pressable(format!("Play {}", moment.title))
		.class(tint!(
			"flex-row items-center gap-2.5 -mx-2 px-2 py-1.5 rounded-lg hover:bg-control-hover \
			 active:bg-control-press"
		))
		.enabled(moment.playable)
		.opacity(if moment.playable { 1.0 } else { 0.6 })
		.test_id(format!("panel-play-{id}"))
		.on_press(move || state.send(Command::Play { id: id.clone() }))
		.child(
			View()
				.class("w-8 h-8 shrink-0 items-center justify-center rounded-lg")
				.class(if call {
					Hue::Green.soft()
				} else {
					Hue::Pink.soft()
				})
				.child(
					theme::icon(if call { Icon::Call } else { Icon::Clip }, "w-4 h-4").class(
						if call {
							Hue::Green.ink()
						} else {
							Hue::Pink.ink()
						},
					),
				),
		)
		.child(
			View()
				.class("flex-1 min-w-0")
				.child(Text(moment.title.as_str()).class(tint!(
					"text-[13px] leading-[18px] font-medium text-ink truncate"
				)))
				.child(Text(format!("{} · {}", moment.when, moment.duration)).class(META)),
		)
		.child(theme::icon(Icon::Play, tint!("w-4 h-4 text-body")))
}

/// The way to everything else, and out.
fn footer(state: &State) -> Element {
	let (open, pin, quit) = (state.clone(), state.clone(), state.clone());
	let snapshot = state.snapshot;
	View()
		.class(tint!(
			"flex-row items-center gap-2 px-4 py-3 border-t border-edge"
		))
		.child(
			Button("Open whelmo")
				.class(SECONDARY)
				.class("flex-1")
				.test_id("panel-open")
				.on_press(move || {
					open.send(Command::OpenWindow);
					open.send(Command::ClosePanel);
				}),
		)
		.children(PINS.then(|| {
			For(
				move || vec![snapshot.with(|s| s.panel_pinned)],
				|on| *on,
				move |on| {
					let pin = pin.clone();
					let (label, spoken) = if on {
						("Unpin", "Unpin this panel")
					} else {
						("Pin", "Pin this panel to the screen")
					};
					Button(label)
						.class(SECONDARY)
						.accessibility_label(spoken)
						.test_id("panel-pin")
						.on_press(move || pin.send(Command::PinPanel { on: !on }))
				},
			)
		}))
		.child(
			Button("Quit")
				.class(SECONDARY)
				.test_id("panel-quit")
				.on_press(move || quit.send(Command::Quit)),
		)
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::Mutex;

	use leptoskit::native::Appearance;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use quant_model::OwnerView;
	use quant_model::SourceRow;
	use quant_model::Surface;

	use super::*;
	use crate::ui::Root;

	const WIDTH: f32 = 360.0;
	const HEIGHT: f32 = 616.0;

	fn harness(snapshot: Snapshot) -> (WidgetTester, State, Arc<Mutex<Vec<Command>>>) {
		let sent = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&sent);
		let state = State::new(Arc::new(move |c| log.lock().unwrap().push(c)));
		state.snapshot.set(snapshot);
		let view = state.clone();
		let tester = WidgetTester::new(move || Root(view.clone()), WIDTH, HEIGHT).unwrap();
		(tester, state, sent)
	}

	fn source(name: &str, running: bool, settings: Option<Settings>) -> SourceRow {
		SourceRow {
			name: name.into(),
			running,
			detail: None,
			settings,
		}
	}

	fn moment(id: &str) -> Moment {
		Moment {
			id: id.into(),
			title: format!("Moment {id}"),
			when: "Today 11:30".into(),
			duration: "15 min".into(),
			snippet: None,
			playable: true,
		}
	}

	/// A locked vault that is recording, with the panel down.
	fn locked() -> Snapshot {
		Snapshot {
			version: 1,
			surface: Surface::Panel,
			panel_open: true,
			headline: "Recording · 2 sources".into(),
			link: Link::Ready,
			sources: vec![source("rewind", true, None), source("apps", true, None)],
			listening: Some(Listening::Rewind),
			moments: ["m1", "m2", "m3", "m4"].map(moment).to_vec(),
			..Snapshot::default()
		}
	}

	fn owner() -> OwnerView {
		OwnerView {
			until: "15:42".into(),
			pending: Vec::new(),
			grants: Vec::new(),
			audit: Vec::new(),
			chain_ok: None,
			devices: Vec::new(),
			passphrase_session: true,
			questions: Vec::new(),
		}
	}

	fn tap(tester: &mut WidgetTester, test: &str) {
		tester.tap(&Finder::test_id(test)).unwrap();
		tester.pump();
	}

	#[test]
	fn a_guest_draws_nothing_until_it_knows_which_view_it_is() {
		let (mut tester, state, _) = harness(Snapshot::default());
		assert!(tester.query_by_test_id("panel-open").unwrap().is_none());
		assert!(tester.query_by_test_id("tab-Now").unwrap().is_none());
		state.apply_snapshot(locked());
		tester.pump();
		assert!(tester.query_by_test_id("panel-open").unwrap().is_some());
		assert!(tester.query_by_test_id("tab-Now").unwrap().is_none());
	}

	#[test]
	fn every_span_is_one_press_and_needs_no_passphrase() {
		assert_eq!(SAVES.map(|(minutes, ..)| minutes), quant_model::QUICK_SAVES);
		let (mut tester, state, sent) = harness(locked());
		for minutes in quant_model::QUICK_SAVES {
			tap(&mut tester, &format!("panel-save-{minutes}"));
			assert_eq!(
				sent.lock().unwrap().pop(),
				Some(Command::Save { minutes }),
				"{minutes}"
			);
			assert!(tester.get_by_text("Saving…").is_ok());
			finish_save(state.quick, minutes);
			tester.pump();
			assert!(tester.get_by_text("Saving…").is_err());
		}
	}

	#[test]
	fn what_became_of_a_save_shows_under_the_keys() {
		let (mut tester, state, _) = harness(locked());
		state.snapshot.update(|s| {
			s.notice = Some(Notice {
				text: "Saved the last 5 minutes. It's under Clips.".into(),
				error: false,
			});
		});
		tester.pump();
		assert!(
			tester
				.get_by_text("Saved the last 5 minutes. It's under Clips.")
				.is_ok()
		);
		state.problem.set(Some("The disk is full".into()));
		tester.pump();
		assert!(tester.get_by_text("The disk is full").is_ok());
	}

	#[test]
	fn a_locked_pause_waits_for_the_passphrase_and_is_sent_once() {
		let (mut tester, state, sent) = harness(locked());
		tap(&mut tester, "panel-pause-30");
		assert!(sent.lock().unwrap().is_empty(), "nothing is sent locked");
		assert!(tester.query_by_test_id("panel-unlock").unwrap().is_some());

		let open = Snapshot {
			version: 2,
			owner: Some(owner()),
			..locked()
		};
		state.apply_snapshot(open.clone());
		tester.pump();
		state.apply_snapshot(Snapshot { version: 3, ..open });
		tester.pump();
		assert_eq!(
			*sent.lock().unwrap(),
			[Command::Pause { minutes: Some(30) }],
			"sent once"
		);
		assert!(tester.query_by_test_id("panel-unlock").unwrap().is_none());
	}

	#[test]
	fn putting_the_panel_away_forgets_what_waited_for_the_passphrase() {
		for by_hand in [true, false] {
			let (mut tester, state, sent) = harness(locked());
			tap(&mut tester, "panel-recording");
			state.passphrase.set("half a pass".into());
			tester.pump();
			if by_hand {
				tap(&mut tester, "panel-unlock-cancel");
			} else {
				state.apply_snapshot(Snapshot {
					version: 2,
					panel_open: false,
					..locked()
				});
				tester.pump();
			}
			assert_eq!(state.passphrase.get_untracked(), "");
			state.apply_snapshot(Snapshot {
				version: 3,
				owner: Some(owner()),
				..locked()
			});
			tester.pump();
			assert!(sent.lock().unwrap().is_empty(), "by hand: {by_hand}");
		}
	}

	#[test]
	fn touch_id_may_put_the_panel_away_without_losing_the_request() {
		let (mut tester, state, sent) = harness(locked());
		tap(&mut tester, "panel-pause-15");
		state.quick.touching.set(true);
		state.apply_snapshot(Snapshot {
			version: 2,
			panel_open: false,
			..locked()
		});
		state.apply_snapshot(Snapshot {
			version: 3,
			panel_open: false,
			owner: Some(owner()),
			..locked()
		});
		touched(&state);
		assert_eq!(
			*sent.lock().unwrap(),
			[Command::Pause { minutes: Some(15) }]
		);
	}

	#[test]
	fn the_switch_pauses_until_resumed_and_resumes() {
		let (mut tester, state, sent) = harness(Snapshot {
			owner: Some(owner()),
			..locked()
		});
		tap(&mut tester, "panel-recording");
		assert_eq!(
			sent.lock().unwrap().pop(),
			Some(Command::Pause { minutes: None })
		);
		state.snapshot.update(|s| {
			s.paused = true;
			s.headline = "Paused until 15:30".into();
		});
		tester.pump();
		assert!(tester.query_by_test_id("panel-pause-15").unwrap().is_none());
		assert!(
			tester.query_by_test_id("panel-save-5").unwrap().is_some(),
			"earlier audio can still be saved"
		);
		tap(&mut tester, "panel-recording");
		assert_eq!(sent.lock().unwrap().pop(), Some(Command::Resume));
	}

	#[test]
	fn a_listening_mode_waits_for_the_passphrase_and_says_what_it_keeps() {
		let (mut tester, state, sent) = harness(Snapshot {
			listening: Some(Listening::Rewind),
			..locked()
		});
		assert!(tester.get_by_text(&keeps(Listening::Rewind, false)).is_ok());
		tap(&mut tester, "panel-listen-rewind");
		assert!(tester.query_by_test_id("panel-unlock").unwrap().is_none());
		tap(&mut tester, "panel-listen-words");
		assert!(sent.lock().unwrap().is_empty(), "nothing is sent locked");
		let open = Snapshot {
			version: 2,
			owner: Some(owner()),
			listening: Some(Listening::Rewind),
			..locked()
		};
		state.apply_snapshot(open.clone());
		tester.pump();
		assert_eq!(
			*sent.lock().unwrap(),
			[Command::ChangeCapture(CaptureChange::Listen {
				mode: Listening::Words
			})]
		);
		state.capture.update(|c| c.problem = Some("No room".into()));
		tester.pump();
		assert!(tester.get_by_text("No room").is_ok());
		tap(&mut tester, "panel-save-5");
		assert!(
			tester.get_by_text("No room").is_err(),
			"a save is newer news"
		);
		state.apply_snapshot(Snapshot {
			version: 3,
			listening: Some(Listening::Words),
			..open
		});
		tester.pump();
		assert!(tester.get_by_text(&keeps(Listening::Words, false)).is_ok());
	}

	#[test]
	fn a_missing_permission_shows_once_and_leads_to_settings() {
		let screen = Some(Settings::ScreenRecording);
		let (mut tester, _, sent) = harness(Snapshot {
			sources: vec![
				source("screen", false, screen),
				source("apps", true, screen),
			],
			..locked()
		});
		assert_eq!(tester.query_all_by_text("Screen recording is off").len(), 1);
		tap(&mut tester, "panel-settings-screen");
		assert_eq!(
			*sent.lock().unwrap(),
			[
				Command::OpenSettings {
					pane: Settings::ScreenRecording
				},
				Command::ClosePanel
			]
		);
	}

	#[test]
	fn the_latest_clips_play_and_the_window_is_a_press_away() {
		let (mut tester, _, sent) = harness(locked());
		assert!(tester.query_by_test_id("panel-play-m2").unwrap().is_some());
		assert!(tester.query_by_test_id("panel-play-m3").unwrap().is_none());
		tap(&mut tester, "panel-play-m1");
		tap(&mut tester, "panel-open");
		tap(&mut tester, "panel-quit");
		assert_eq!(
			*sent.lock().unwrap(),
			[
				Command::Play { id: "m1".into() },
				Command::OpenWindow,
				Command::ClosePanel,
				Command::Quit
			]
		);
	}

	#[test]
	fn a_pinned_panel_offers_to_be_let_go() {
		let (mut tester, state, sent) = harness(locked());
		tap(&mut tester, "panel-pin");
		assert_eq!(
			sent.lock().unwrap().last(),
			Some(&Command::PinPanel { on: true })
		);
		tester.get_by_text("Pin").unwrap();

		state.snapshot.update(|s| s.panel_pinned = true);
		tester.pump();
		tester.get_by_text("Unpin").unwrap();
		tap(&mut tester, "panel-pin");
		assert_eq!(
			sent.lock().unwrap().last(),
			Some(&Command::PinPanel { on: false })
		);
	}

	#[test]
	fn a_missing_daemon_says_so_and_still_opens_the_window() {
		let (tester, ..) = harness(Snapshot {
			link: Link::Unreachable {
				reason: "no socket".into(),
			},
			..locked()
		});
		assert!(tester.get_by_text("whelmo isn't running").is_ok());
		assert!(tester.query_by_test_id("panel-save-5").unwrap().is_none());
		assert!(
			tester
				.query_by_test_id("panel-recording")
				.unwrap()
				.is_none()
		);
		assert!(tester.query_by_test_id("panel-open").unwrap().is_some());
	}

	#[test]
	fn every_word_can_be_read_in_light_and_in_dark() {
		for choice in [Appearance::Light, Appearance::Dark] {
			for paused in [false, true] {
				let state = State::new(Arc::new(|_| {}));
				state.snapshot.set(Snapshot {
					paused,
					sources: vec![
						source("rewind", true, None),
						source("screen", false, Some(Settings::ScreenRecording)),
					],
					..locked()
				});
				state
					.quick
					.wanted
					.set(Some(Wanted::Listen(Listening::Words)));
				let view = state.clone();
				let tester = WidgetTester::new(
					move || {
						let mut frame = View()
							.class(tint!("flex-1 bg-window"))
							.child(Root(view.clone()));
						frame.props.appearance = Some(choice);
						frame
					},
					WIDTH,
					900.0,
				)
				.unwrap();
				let faint = crate::palette::faint_words(&tester);
				assert!(faint.is_empty(), "{choice}, paused {paused}: {faint:?}");
			}
		}
	}
}
