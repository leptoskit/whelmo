//! The History tab: everything Quant captured, a day at a time, and the
//! controls to delete any of it.
//!
//! Deleting is two taps everywhere: the first turns the row (or the span)
//! into a question, the second deletes. Nothing goes on one stray click, and
//! nothing asks through a modal dialog.
//!
//! Each part of the tab is its own region, keyed on what it shows, so a
//! reply rebuilds the list without taking the search field's focus.

use leptoskit::native::EventOutcome;
use leptoskit::native::Role;
use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Dimension;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::NativeEvent;
use leptoskit::prelude::NativeEventSlot;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::TextInput;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use quant_model::Command;
use quant_model::HistoryFilter;
use quant_model::HistoryKind;
use quant_model::HistoryQuery;
use quant_model::HistoryRow;
use quant_model::HistoryView;
use quant_model::Reply;
use quant_model::ReplyData;
use quant_model::Span;

use super::State;
use super::Tab;
use super::kit;
use super::kit::CARD;
use super::kit::DANGER;
use super::kit::LIST;
use super::kit::LIST_FIRST;
use super::kit::LIST_ROW;
use super::kit::META;
use super::kit::MUTED;
use super::kit::PROBLEM;
use super::kit::QUIET_DANGER;
use super::kit::ROW_TITLE;
use super::kit::RowAction;
use super::kit::SECONDARY;
use super::kit::SEGMENTS_FULL;
use super::locked;
use crate::palette::Hue;
use crate::palette::tint;
use crate::theme;
use crate::theme::Icon;

/// How far back the day arrows go: a lifetime, since imported history can
/// start long before whelmo did.
const OLDEST_DAY: u32 = 120 * 366;
/// The tallest bar in the hour strip, in points.
const BAR: f32 = 40.0;

/// What the History tab holds between replies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HistoryPanel {
	/// What is shown, or being fetched.
	pub query: HistoryQuery,
	/// The last answer.
	pub view: Option<HistoryView>,
	/// Whether an answer is on its way.
	pub loading: bool,
	/// A delete waiting for its second tap.
	pub confirm: Option<Pending>,
	/// The rows shown with all their words, by first id.
	pub opened: Vec<String>,
	/// Why the last fetch failed.
	pub problem: Option<String>,
}

/// A delete the owner has asked for once.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pending {
	/// One row, by its first id.
	Row(String),
	/// A stretch of time.
	Span(Span),
}

/// Fetch the history for `query`, keeping what is shown until it arrives.
pub fn load(state: &State, query: HistoryQuery) {
	if query.date.is_none() {
		// The typed date no longer says what is shown.
		state.date.set(String::new());
	}
	let view = state.history.get_untracked().view;
	state.history.set(HistoryPanel {
		query: query.clone(),
		view,
		loading: true,
		confirm: None,
		opened: Vec::new(),
		problem: None,
	});
	state.send(Command::History(query));
}

/// Take a history reply, unless the owner has since asked for another.
pub fn finish(panel: RwSignal<HistoryPanel>, reply: Reply) {
	let mut next = panel.get_untracked();
	match reply.data {
		Some(ReplyData::History(mut view)) if reply.ok => {
			if !answers(&view.query, &next.query) {
				return;
			}
			// From here the found day stands in for the date that was typed.
			view.query.date = None;
			next.query = view.query.clone();
			next.view = Some(view);
			next.problem = None;
		}
		_ => {
			// A date that could not be read leaves what was shown before, so
			// the arrows and the hours still work.
			if next.query.date.take().is_some()
				&& let Some(view) = &next.view
			{
				next.query.hour = view.query.hour;
			}
			next.problem = Some(
				reply
					.error
					.unwrap_or_else(|| "whelmo didn't return your history. Try again.".to_owned()),
			);
		}
	}
	next.loading = false;
	panel.set(next);
}

/// Whether a reply is for what was asked last. A typed date is asked for
/// without knowing its day, which the reply brings.
fn answers(reply: &HistoryQuery, asked: &HistoryQuery) -> bool {
	if asked.date.is_none() {
		return reply == asked;
	}
	*reply
		== HistoryQuery {
			day: reply.day,
			..asked.clone()
		}
}

/// The tab.
pub fn tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || vec![snapshot.with(|s| s.owner.is_some())],
		|unlocked| *unlocked,
		move |unlocked| {
			if !unlocked {
				// Locking hides the history and drops it from memory.
				if state.history.get_untracked() != HistoryPanel::default() {
					state.history.set(HistoryPanel::default());
					state.date.set(String::new());
				}
				return locked(
					&state,
					Tab::History,
					"History",
					"Your history is private, even from this window. Unlock to see what whelmo \
					 captured and delete any of it.",
				);
			}
			let panel = state.history.get_untracked();
			if panel.view.is_none() && !panel.loading {
				load(&state, panel.query);
			}
			unlocked_view(&state)
		},
	)
}

fn unlocked_view(state: &State) -> Element {
	let panel = state.history;
	let (top, spans, list) = (state.clone(), state.clone(), state.clone());
	View()
		.class("gap-5 max-md:gap-3")
		.child(kit::page(
			Tab::History,
			"History",
			"Search, play or delete anything whelmo captured.",
			Some(delete_recent(state)),
		))
		.child(finders(state))
		.child(
			// Together, so the day adds no gap below it while nothing hangs
			// from it.
			View()
				.child(kit::hero(Hue::Blue).class("max-md:p-4").child(For(
					move || vec![panel.with(Top::of)],
					Clone::clone,
					move |part| controls(&top, &part),
				)))
				.child(For(
					move || vec![panel.with(|p| (p.query.clone(), p.confirm.clone()))],
					Clone::clone,
					move |(query, confirm)| spans_view(&spans, &query, confirm.as_ref()),
				)),
		)
		.child(For(
			move || vec![panel.get()],
			Clone::clone,
			move |panel| rows(&list, &panel),
		))
}

/// The two ways to a moment: its words or its date. They stack in a narrow
/// window.
fn finders(state: &State) -> Element {
	View()
		.class("flex-row gap-3 max-md:flex-col")
		.child(search(state))
		.child(go_to(state))
}

/// The search field. It is built once per unlock, outside the regions a
/// reply rebuilds, so typing keeps its focus.
fn search(state: &State) -> Element {
	let state = state.clone();
	let panel = state.history;
	let typed = state.history.with(|panel| panel.query.search.clone());
	let input = TextInput()
		.value(typed)
		.accessibility_label("Search your history")
		.test_id("history-search")
		.on_change(move |text: &str| {
			let query = state.history.get_untracked().query;
			if text == query.search {
				return;
			}
			load(
				&state,
				HistoryQuery {
					search: text.to_owned(),
					hour: None,
					..query
				},
			);
		});
	View()
		.class(tint!(
			"flex-1 max-md:flex-none flex-row items-center h-[46px] gap-2 pl-3.5 pr-3 rounded-xl \
			 border border-outline bg-field"
		))
		.child(theme::icon(
			Icon::Search,
			tint!("w-[18px] h-[18px] text-meta"),
		))
		.child(kit::hinted(
			input,
			44,
			"Search what you said or saw",
			move || panel.with(|panel| panel.query.search.is_empty()),
		))
}

/// Jump to any day. Imported history can be years back, too far to step.
fn go_to(state: &State) -> Element {
	let date = state.date;
	let (enter, go) = (state.clone(), state.clone());
	let input = TextInput()
		// Bound, as a redraw must keep what was typed.
		.value(date.get())
		.accessibility_label("Go to a date, such as 20 May 2019")
		.test_id("history-date")
		.on_change(move |text: &str| date.set(text.to_owned()))
		.on(NativeEventSlot::Submit, move |event| {
			if let NativeEvent::Submit { value } = event {
				open_date(&enter, value);
			}
			EventOutcome::Handled
		});
	View()
		.class(tint!(
			"w-[240px] max-md:w-full flex-row items-center h-[46px] gap-2 pl-3.5 pr-1.5 \
			 rounded-xl border border-outline bg-field"
		))
		.child(theme::icon(
			Icon::Clock,
			tint!("w-[18px] h-[18px] text-meta"),
		))
		.child(kit::hinted(input, 44, "Go to 20 May 2019", move || {
			date.with(String::is_empty)
		}))
		.child(kit::icon_action(
			Icon::Forward,
			"Go to this date".to_owned(),
			"history-date-go".to_owned(),
			move || open_date(&go, &date.get_untracked()),
		))
}

/// Ask for the day a typed date names.
fn open_date(state: &State, typed: &str) {
	let typed = typed.trim();
	if typed.is_empty() {
		return;
	}
	load(
		state,
		HistoryQuery {
			date: Some(typed.to_owned()),
			hour: None,
			..state.history.get_untracked().query
		},
	);
}

/// What the controls show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Top {
	query: HistoryQuery,
	label: String,
	total: Option<u64>,
	loading: bool,
	hours: Vec<u32>,
}

impl Top {
	fn of(panel: &HistoryPanel) -> Self {
		let query = panel.query.clone();
		// What was shown for another day must not label this one.
		let current = panel
			.view
			.as_ref()
			.filter(|view| view.query.day == query.day);
		Self {
			label: current.map_or_else(|| day_name(query.day), |view| view.day_label.clone()),
			total: current.map(|view| view.total),
			loading: panel.loading,
			hours: current.map(|view| view.hours.clone()).unwrap_or_default(),
			query,
		}
	}
}

fn day_name(day: u32) -> String {
	match day {
		0 => "Today".to_owned(),
		1 => "Yesterday".to_owned(),
		n => format!("{n} days ago"),
	}
}

/// A round arrow button for stepping a day.
fn day_step(icon: Icon, label: &str, enabled: bool, test: &str) -> Element {
	Pressable(label.to_owned())
		.class(if enabled {
			tint!(
				"w-8 h-8 items-center justify-center rounded-lg border border-outline bg-control \
				 hover:bg-control-hover active:bg-control-hover"
			)
		} else {
			tint!(
				"w-8 h-8 items-center justify-center rounded-lg border border-edge-strong \
				 opacity-40"
			)
		})
		.enabled(enabled)
		.test_id(test.to_owned())
		.child(theme::icon(icon, tint!("w-4 h-4 text-ink")))
}

/// The day, the hour strip and the filters.
fn controls(state: &State, top: &Top) -> Element {
	let query = &top.query;
	let (older, newer) = (state.clone(), state.clone());
	let (older_query, newer_query) = (query.clone(), query.clone());
	let day = View()
		.class("flex-row items-center justify-between gap-2")
		.child(
			View()
				.class("flex-row items-center gap-3")
				.child(
					day_step(
						Icon::Back,
						"The day before",
						query.day < OLDEST_DAY,
						"history-older",
					)
					.on_press(move || {
						load(
							&older,
							HistoryQuery {
								day: older_query.day + 1,
								date: None,
								hour: None,
								..older_query.clone()
							},
						);
					}),
				)
				.child(
					Text(&top.label)
						.class(tint!(
							"min-w-[72px] text-center text-[15px] font-semibold text-ink"
						))
						.test_id("history-day"),
				)
				.child(
					day_step(
						Icon::Forward,
						"The day after",
						query.day > 0,
						"history-newer",
					)
					.on_press(move || {
						load(
							&newer,
							HistoryQuery {
								day: newer_query.day.saturating_sub(1),
								date: None,
								hour: None,
								..newer_query.clone()
							},
						);
					}),
				),
		)
		.child(
			Text(match (top.loading, top.total) {
				(true, _) | (false, None) => "Looking…".to_owned(),
				(false, Some(total)) => items(total),
			})
			.class(META)
			.test_id("history-total"),
		);
	// The shared segmented frame wraps, so every filter stays inside the
	// card at the window's narrowest width.
	let filters = View()
		.role(Role::RadioGroup)
		.aria_label("Filter what History shows")
		.class(SEGMENTS_FULL)
		.children(HistoryFilter::ALL.into_iter().map(|filter| {
			let state = state.clone();
			let query = query.clone();
			kit::option_fill(
				filter.label(),
				filter == query.filter,
				format!("history-filter-{}", filter.label()),
				move || {
					load(
						&state,
						HistoryQuery {
							filter,
							..query.clone()
						},
					);
				},
			)
		}))
		// The eighth place, so the second row of a narrow window keeps the
		// first row's columns.
		.child(View().class("md:hidden grow basis-[22%]"));
	View()
		.class("gap-4 max-md:gap-3")
		.child(day)
		.children(
			(top.hours.iter().any(|count| *count > 0) || query.hour.is_some())
				.then(|| hours(state, query, &top.hours)),
		)
		.child(filters)
}

/// One bar per hour of the day: pressing one narrows the list to that hour,
/// and pressing the chosen one shows the whole day again. The chosen hour
/// keeps its outline and tint even when it holds nothing, so the shown hour
/// never rests on a bar's height or its colour alone.
fn hours(state: &State, query: &HistoryQuery, counts: &[u32]) -> Element {
	let busiest = counts.iter().copied().max().unwrap_or(1).max(1);
	let bars = (0..24u8).map(|hour| hour_bar(state, query, counts, hour, busiest));
	// Each label starts where its hour does.
	let labels = View()
		.class("flex-row")
		.children(["00:00", "06:00", "12:00"].map(|label| {
			View()
				.class("flex-1 basis-0")
				.child(Text(label).class(META))
		}))
		.child(
			View()
				.class("flex-1 basis-0 flex-row justify-between")
				.children(["18:00", "24:00"].map(|label| Text(label).class(META))),
		);
	View()
		.class("gap-1.5")
		.child(
			View()
				.class("gap-0")
				.child(
					View()
						.class("flex-row items-end gap-[3px]")
						.role(Role::Group)
						.aria_label("Captures by hour")
						.children(bars),
				)
				.child(View().class(tint!("h-px bg-outline"))),
		)
		.child(labels)
}

/// An hour's bar: its height is the count, and its fill, the shade behind it
/// and its pressed state say whether it is the hour being shown.
fn hour_bar(
	state: &State,
	query: &HistoryQuery,
	counts: &[u32],
	hour: u8,
	busiest: u32,
) -> Element {
	let count = counts.get(usize::from(hour)).copied().unwrap_or(0);
	let selected = query.hour == Some(hour);
	let state = state.clone();
	let query = query.clone();
	let label = format!("{hour:02}:00, {}", items(u64::from(count)));
	Pressable(label)
		.aria_pressed(selected)
		.class(if selected {
			tint!("flex-1 items-center justify-end overflow-hidden bg-control-press")
		} else {
			tint!("flex-1 items-center justify-end overflow-hidden hover:bg-quiet")
		})
		.with_style(|style| style.height = Dimension::Points(BAR))
		.test_id(format!("history-hour-{hour}"))
		.on_press(move || {
			load(
				&state,
				HistoryQuery {
					hour: (!selected).then_some(hour),
					..query.clone()
				},
			);
		})
		.child(
			View()
				// Rounded at the top only: the foot hangs below the line, where
				// the hour's edge cuts it square.
				.class(if count == 0 {
					"w-full"
				} else if selected {
					tint!("w-full -mb-[3px] rounded-[3px] bg-ink")
				} else {
					tint!("w-full -mb-[3px] rounded-[3px] bg-blue-fill")
				})
				.with_style(move |style| {
					let foot = if count == 0 { 0.0 } else { 3.0 };
					style.height = Dimension::Points(bar_height(count, busiest) + foot);
				}),
		)
}

/// A bar's height: a square-root scale keeps a quiet hour visible next to a
/// busy one, and an empty hour leaves only the baseline.
fn bar_height(count: u32, busiest: u32) -> f32 {
	if count == 0 {
		return 0.0;
	}
	let share = f64::from(count) / f64::from(busiest.max(1));
	#[expect(clippy::cast_possible_truncation, reason = "a share of 40 points")]
	let height = (f64::from(BAR) * share.sqrt()) as f32;
	height.max(4.0)
}

/// What sits between the day and its list: a question about the delete just
/// asked for, or the chosen hour with its own way back and delete.
fn spans_view(state: &State, query: &HistoryQuery, confirm: Option<&Pending>) -> Element {
	let below = View().class("pt-5 max-md:pt-3");
	if let Some(Pending::Span(span @ Span::Recent { .. })) = confirm {
		return below.child(confirm_span(state, *span, "history-recent"));
	}
	query.hour.map_or_else(View, |hour| {
		below.child(hour_banner(state, query, confirm, hour))
	})
}

/// Quick deletes for the moments people most often regret, in the page's
/// corner. Each asks before it deletes.
fn delete_recent(state: &State) -> Element {
	const ID: &str = "recent";
	let open = state.menu;
	let state = state.clone();
	For(
		move || vec![open.with(|open| open.as_deref() == Some(ID))],
		|shown| *shown,
		move |_| {
			let button = Pressable("Delete recent")
				.class("flex-row items-center gap-1.5")
				.class(QUIET_DANGER)
				.test_id("forget-recent")
				.child(
					Text("Delete recent")
						.class(tint!("text-[13px] leading-5 font-medium text-bad")),
				)
				.child(theme::icon(Icon::Down, tint!("w-3.5 h-3.5 text-bad")));
			let choices = [
				(15, "The last 15 minutes…"),
				(60, "The last hour…"),
				(24 * 60, "The last 24 hours…"),
			];
			kit::menu(
				open,
				ID,
				button,
				choices.map(|(minutes, label)| {
					let state = state.clone();
					RowAction::danger(Icon::Trash, label, move || {
						ask(&state, Pending::Span(Span::Recent { minutes }));
					})
				}),
			)
		},
	)
}

/// The selected hour: show the day again, or delete the whole hour.
fn hour_banner(
	state: &State,
	query: &HistoryQuery,
	confirm: Option<&Pending>,
	hour: u8,
) -> Element {
	let span = Span::Day {
		day: query.day,
		hour: Some(hour),
	};
	if confirm == Some(&Pending::Span(span)) {
		return confirm_span(state, span, "history-hour");
	}
	let (all_day, delete) = (state.clone(), state.clone());
	let query = query.clone();
	View()
		.class(tint!(
			"flex-row flex-wrap items-center justify-between gap-2 px-5 py-3 rounded-2xl border \
			 border-edge-strong bg-control"
		))
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(theme::icon(Icon::Clock, tint!("w-4 h-4 text-link")))
				.child(Text(hour_range(hour)).class(ROW_TITLE)),
		)
		.child(
			View()
				.class("flex-row gap-2")
				.child(
					Button("Whole day")
						.class(SECONDARY)
						.test_id("history-whole-day")
						.on_press(move || {
							load(
								&all_day,
								HistoryQuery {
									hour: None,
									..query.clone()
								},
							);
						}),
				)
				.child(
					Button("Delete this hour")
						.class(QUIET_DANGER)
						.test_id("history-delete-hour")
						.on_press(move || ask(&delete, Pending::Span(span))),
				),
		)
}

fn hour_range(hour: u8) -> String {
	format!("{hour:02}:00 – {:02}:00", (u16::from(hour) + 1) % 24)
}

fn confirm_span(state: &State, span: Span, id: &str) -> Element {
	let question = match span {
		Span::Recent { minutes } if minutes >= 24 * 60 => {
			"Delete everything from the last 24 hours, on every device?".to_owned()
		}
		Span::Recent { minutes: 60 } => {
			"Delete everything from the last hour, on every device?".to_owned()
		}
		Span::Recent { minutes } => {
			format!("Delete everything from the last {minutes} minutes, on every device?")
		}
		Span::Day {
			hour: Some(hour), ..
		} => {
			format!(
				"Delete everything from {}, on every device?",
				hour_range(hour)
			)
		}
		Span::Day { hour: None, .. } => "Delete this whole day, on every device?".to_owned(),
	};
	let (yes, no) = (state.clone(), state.clone());
	View()
		.class(tint!(
			"gap-3 p-5 rounded-2xl border border-bad-edge bg-bad-soft"
		))
		.test_id(format!("{id}-question"))
		.child(Text(question).class(ROW_TITLE).role(Role::Alert))
		.child(
			Text(
				"Recordings, transcripts, screenshots and readings from then go for good, along \
				 with summaries made from them. This can't be undone.",
			)
			.class(MUTED),
		)
		.child(
			View()
				.class("flex-row flex-wrap justify-end gap-2")
				.child(
					Button("Keep")
						.class(SECONDARY)
						.test_id(format!("{id}-keep"))
						.on_press(move || cancel(&no)),
				)
				.child(
					Button("Delete for good")
						.class(DANGER)
						.test_id(format!("{id}-confirm"))
						.on_press(move || forget(&yes, Command::ForgetSpan(span))),
				),
		)
}

fn rows(state: &State, panel: &HistoryPanel) -> Element {
	if let Some(problem) = &panel.problem {
		return View()
			.class(CARD)
			.child(Text(problem).class(PROBLEM).test_id("history-problem"));
	}
	let Some(view) = &panel.view else {
		return Text("Looking through your history…").class(MUTED);
	};
	if view.rows.is_empty() {
		return kit::empty(Icon::Clock, "Nothing here", &empty(&view.query))
			.test_id("history-empty");
	}
	let mut list = View().class("gap-5 max-md:gap-3");
	let mut group: Option<(u8, Element)> = None;
	for row in &view.rows {
		let asked = matches!(&panel.confirm, Some(Pending::Row(id)) if row.ids.first() == Some(id));
		let first = group.as_ref().is_none_or(|(hour, _)| *hour != row.hour);
		if first {
			if let Some((hour, card)) = group.take() {
				list = list.child(hour_group(hour, card));
			}
			group = Some((row.hour, View().class(LIST)));
		}
		if let Some((hour, card)) = group.take() {
			group = Some((hour, card.child(row_card(state, row, asked, first))));
		}
	}
	if let Some((hour, card)) = group {
		list = list.child(hour_group(hour, card));
	}
	if view.truncated {
		list = list.child(
			Text("Showing the newest items. Pick an hour above to see the rest of it.")
				.class(MUTED),
		);
	}
	list
}

/// An hour's heading and its card of rows.
fn hour_group(hour: u8, card: Element) -> Element {
	kit::group(&format!("{hour:02}:00"), None).child(card)
}

fn empty(query: &HistoryQuery) -> String {
	let when = match (query.day, query.hour) {
		(_, Some(hour)) => format!("between {}", hour_range(hour).replace(" – ", " and ")),
		(0, None) => "today".to_owned(),
		(1, None) => "yesterday".to_owned(),
		(_, None) => "that day".to_owned(),
	};
	if !query.search.trim().is_empty() {
		format!("Nothing {when} matches “{}”.", query.search.trim())
	} else if query.filter == HistoryFilter::All {
		format!("Nothing was captured {when}.")
	} else {
		format!("No {} {when}.", query.filter.label().to_lowercase())
	}
}

fn row_card(state: &State, row: &HistoryRow, asked: bool, first: bool) -> Element {
	let id_first = row.ids.first().cloned().unwrap_or_default();
	let mut meta = row.time.clone();
	if let Some(duration) = &row.duration {
		meta.push_str(" · ");
		meta.push_str(duration);
	}
	if let Some(source) = &row.source {
		meta.push_str(" · ");
		meta.push_str(source);
	}
	if let Some(badge) = &row.badge {
		meta.push_str(" · ");
		meta.push_str(&badge_words(badge));
	}
	// The same anatomy as a clip: title and when beside the actions, then
	// what was said across the whole row. Where a call's three actions leave
	// too little room for its title, they move under it.
	let head = View()
		.class("flex-1 min-w-[150px] gap-0.5 pt-1")
		.child(Text(&row.title).class(ROW_TITLE))
		.child(Text(meta).class(META));
	let actions = (!asked).then(|| {
		let mut actions = View().class("flex-row flex-wrap items-center gap-2 ml-auto");
		let mut more = Vec::new();
		if row.kind == HistoryKind::Call {
			let notes = {
				let (state, id) = (state.clone(), id_first.clone());
				move || super::calls::open(&state, id.clone())
			};
			more.push(RowAction::new(Icon::Note, "Open notes", notes.clone()));
			actions = actions.child(
				Button("Notes")
					.class(kit::ROW_ACTION)
					.test_id(format!("history-notes-{id_first}"))
					.on_press(notes),
			);
		}
		if let Some(clip) = row.play.clone() {
			let state = state.clone();
			let play = move || state.send(Command::Play { id: clip.clone() });
			more.push(RowAction::new(Icon::Play, "Play", play.clone()));
			actions = actions.child(
				Pressable(format!("Play {}", row.title))
					.class(tint!(
						"flex-row items-center gap-1.5 min-h-[32px] px-3 rounded-lg border \
						 border-outline bg-control hover:bg-control-hover active:bg-control-hover"
					))
					.test_id(format!("history-play-{id_first}"))
					.on_press(play)
					.child(theme::icon(Icon::Play, tint!("w-3.5 h-3.5 text-ink")))
					.child(Text("Play").class(tint!("text-[13px] font-medium text-ink"))),
			);
		}
		let (delete, id) = (state.clone(), id_first.clone());
		more.push(RowAction::danger(Icon::Trash, "Delete…", move || {
			ask(&delete, Pending::Row(id.clone()));
		}));
		actions.child(kit::row_menu(state.menu, &id_first, &row.title, more))
	});
	let mut body = View()
		.class("flex-1 gap-1")
		.child(
			View()
				.class("flex-row flex-wrap items-start gap-3")
				.child(head)
				.children(actions),
		)
		.children(words(state, row, &id_first));
	if asked {
		let (yes, no) = (state.clone(), state.clone());
		let ids = row.ids.clone();
		let what = if row.kind == HistoryKind::Speech {
			"Delete this and its sound for good?".to_owned()
		} else if row.ids.len() > 1 {
			format!("Delete all {} for good?", row.ids.len())
		} else {
			"Delete this for good?".to_owned()
		};
		body = body.child(
			View()
				.class("gap-2 pt-2")
				.child(
					Text(what)
						.class(tint!("text-[13px] font-semibold text-bad"))
						.role(Role::Alert),
				)
				.child(
					View()
						.class("flex-row flex-wrap justify-end gap-2")
						.child(
							Button("Keep")
								.class(SECONDARY)
								.test_id(format!("forget-keep-{id_first}"))
								.on_press(move || cancel(&no)),
						)
						.child(
							Button("Delete")
								.class(DANGER)
								.test_id(format!("forget-confirm-{id_first}"))
								.on_press(move || {
									forget(&yes, Command::Forget { ids: ids.clone() });
								}),
						),
				),
		);
	}
	let frame = match (asked, first) {
		(true, true) => tint!("flex-row items-start gap-3 px-5 py-4 bg-bad-soft"),
		(true, false) => {
			tint!("flex-row items-start gap-3 px-5 py-4 border-t border-edge bg-bad-soft")
		}
		(false, true) => LIST_FIRST,
		(false, false) => LIST_ROW,
	};
	let row = View()
		.class(frame)
		.test_id(format!("history-row-{id_first}"))
		.child(mark(row.kind))
		.child(body);
	if asked {
		return row;
	}
	let menu = state.menu;
	row.on_context_menu(move |_, _| {
		menu.set(Some(id_first.clone()));
		EventOutcome::Handled
	})
}

/// A row's words: the start of them, or all of them once asked for.
fn words(state: &State, row: &HistoryRow, id: &str) -> Option<Element> {
	let text = row.text.as_ref()?;
	let shown = View().class("pt-1 gap-1");
	let Some(full) = &row.full else {
		return Some(shown.child(kit::excerpt(text)));
	};
	let panel = state.history;
	let open = panel
		.get_untracked()
		.opened
		.iter()
		.any(|opened| opened == id);
	let more = {
		let id = id.to_owned();
		move || {
			let mut next = panel.get_untracked();
			if open {
				next.opened.retain(|opened| *opened != id);
			} else {
				next.opened.push(id.clone());
			}
			panel.set(next);
		}
	};
	let what = if open { "Show less" } else { "Show all" };
	Some(
		shown
			.child(kit::excerpt(if open { full } else { text }))
			.child(
				Button(what)
					.class(format!("self-start {}", kit::QUIET))
					.accessibility_label(format!("{what} of what was said at {}", row.time))
					.test_id(format!("history-more-{id}"))
					.on_press(more),
			),
	)
}

/// What a row's note means, as a few words after its time: a recorded call
/// keeps its audio.
fn badge_words(badge: &str) -> String {
	match badge {
		"Recorded" => "audio kept".to_owned(),
		"Not recorded" => "no audio kept".to_owned(),
		other => other.to_lowercase(),
	}
}

/// The icon tile beside a row: what kind of thing it is.
fn mark(kind: HistoryKind) -> Element {
	let icon = match kind {
		HistoryKind::Speech => Icon::Mic,
		HistoryKind::Moment => Icon::Clip,
		HistoryKind::Call => Icon::Call,
		HistoryKind::Screen => Icon::Screen,
		HistoryKind::App => Icon::Apps,
		HistoryKind::Place => Icon::Pin,
		HistoryKind::Note => Icon::Note,
		HistoryKind::Reading => Icon::Pulse,
	};
	theme::tile(icon)
}

fn ask(state: &State, pending: Pending) {
	let mut panel = state.history.get_untracked();
	panel.confirm = Some(pending);
	state.history.set(panel);
}

fn cancel(state: &State) {
	let mut panel = state.history.get_untracked();
	panel.confirm = None;
	state.history.set(panel);
}

fn forget(state: &State, command: Command) {
	let mut panel = state.history.get_untracked();
	panel.confirm = None;
	panel.loading = true;
	state.history.set(panel);
	// The guest fetches the history again once the delete is done (see
	// `crate::entry`), so what remains shows straight away.
	state.send(command);
}

/// "No items", "1 item", "1,204 items".
pub fn items(count: u64) -> String {
	match count {
		0 => "No items".to_owned(),
		1 => "1 item".to_owned(),
		n => format!("{} items", thousands(n)),
	}
}

fn thousands(n: u64) -> String {
	let digits = n.to_string();
	let mut out = String::with_capacity(digits.len() + digits.len() / 3);
	for (index, digit) in digits.chars().enumerate() {
		if index > 0 && (digits.len() - index) % 3 == 0 {
			out.push(',');
		}
		out.push(digit);
	}
	out
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::Mutex;

	use leptoskit::native::NativeKind;
	use leptoskit::native::Tristate;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	/// The window's state and the commands it sends.
	fn state() -> (State, Arc<Mutex<Vec<Command>>>) {
		let sent = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&sent);
		let state = State::new(Arc::new(move |command| log.lock().unwrap().push(command)));
		(state, sent)
	}

	/// A day where only the afternoon holds anything.
	fn afternoon() -> [u32; 24] {
		let mut counts = [0; 24];
		counts[13] = 4;
		counts[14] = 2;
		counts
	}

	fn captured(query: HistoryQuery, hours: Vec<u32>) -> HistoryPanel {
		HistoryPanel {
			view: Some(HistoryView {
				query: query.clone(),
				day_label: "Today".into(),
				rows: Vec::new(),
				hours,
				truncated: false,
				total: 6,
			}),
			query,
			..HistoryPanel::default()
		}
	}

	/// The controls as they lay out at `width`, driven by `state`.
	fn controls_tester(state: &State, part: &Top, width: f32) -> WidgetTester {
		let (shown, part) = (state.clone(), part.clone());
		WidgetTester::new(move || controls(&shown, &part), width, 900.0).unwrap()
	}

	#[test]
	fn hour_bars_are_labelled_toggles_that_say_which_hour_is_shown() {
		let (state, sent) = state();
		let (shown, log) = (state.clone(), Arc::clone(&sent));
		let query = HistoryQuery::default();
		let counts = afternoon();
		let mut tester =
			WidgetTester::new(move || hours(&shown, &query, &counts), 520.0, 240.0).unwrap();
		// The strip is one named group of toggle buttons, not a tab list.
		tester.get_by_role(Role::Group, "Captures by hour").unwrap();
		let busy = tester.get_by_test_id("history-hour-13").unwrap();
		assert_eq!(busy.kind, NativeKind::Pressable);
		assert_eq!(
			busy.props.accessibility_label.as_deref(),
			Some("13:00, 4 items")
		);
		assert_eq!(
			busy.props.aria().role,
			None,
			"the bar is a plain button, not a tab"
		);
		assert_eq!(
			busy.props.aria().effective_role(busy.kind),
			Some(Role::Button)
		);
		assert_eq!(busy.props.aria().pressed, Some(Tristate::False));
		let quiet = tester.get_by_test_id("history-hour-2").unwrap();
		assert_eq!(quiet.kind, NativeKind::Pressable);
		assert_eq!(
			quiet.props.accessibility_label.as_deref(),
			Some("02:00, No items")
		);

		tester.tap(&Finder::test_id("history-hour-13")).unwrap();
		assert_eq!(
			log.lock().unwrap().as_slice(),
			[Command::History(HistoryQuery {
				hour: Some(13),
				..HistoryQuery::default()
			})]
		);
	}

	#[test]
	fn pressing_the_shown_hour_shows_the_whole_day_again() {
		let (state, sent) = state();
		let (shown, log) = (state.clone(), Arc::clone(&sent));
		let query = HistoryQuery {
			hour: Some(13),
			..HistoryQuery::default()
		};
		let counts = afternoon();
		let mut tester =
			WidgetTester::new(move || hours(&shown, &query, &counts), 520.0, 240.0).unwrap();
		let chosen = tester.get_by_test_id("history-hour-13").unwrap();
		assert_eq!(chosen.props.aria().pressed, Some(Tristate::True));
		let other = tester.get_by_test_id("history-hour-14").unwrap();
		assert_eq!(other.props.aria().pressed, Some(Tristate::False));

		tester.tap(&Finder::test_id("history-hour-13")).unwrap();
		assert_eq!(
			log.lock().unwrap().as_slice(),
			[Command::History(HistoryQuery {
				hour: None,
				..HistoryQuery::default()
			})],
			"pressing the shown hour clears the filter"
		);
	}

	#[test]
	fn the_shown_hour_stays_on_screen_when_it_holds_nothing() {
		let (narrowed, _) = state();
		let query = HistoryQuery {
			hour: Some(3),
			..HistoryQuery::default()
		};
		narrowed.history.set(captured(query.clone(), vec![0; 24]));
		let top = Top::of(&narrowed.history.get_untracked());
		assert!(top.hours.iter().all(|count| *count == 0));
		let tester = controls_tester(&narrowed, &top, 312.0);
		let chosen = tester.get_by_test_id("history-hour-3").unwrap();
		assert_eq!(chosen.props.aria().pressed, Some(Tristate::True));
		assert!(
			chosen.frame.height > 0.0,
			"the chosen hour keeps an outlined column even with an empty bar"
		);

		// A quiet day nobody has narrowed keeps the strip out of the way.
		let (quiet, _) = state();
		quiet
			.history
			.set(captured(HistoryQuery::default(), vec![0; 24]));
		let top = Top::of(&quiet.history.get_untracked());
		let tester = controls_tester(&quiet, &top, 312.0);
		assert!(
			tester.query_by_test_id("history-hour-3").unwrap().is_none(),
			"an untouched empty day has no chart"
		);
	}

	#[test]
	fn the_chart_and_filters_fit_a_narrow_window() {
		let (state, _) = state();
		let query = HistoryQuery::default();
		let top = Top {
			query: query.clone(),
			label: "Today".into(),
			total: Some(6),
			loading: false,
			hours: afternoon().to_vec(),
		};
		// 312 points is the card at a 420 point window; 512 at 620.
		for width in [312.0_f32, 512.0] {
			let tester = controls_tester(&state, &top, width);
			let last = tester.get_by_test_id("history-hour-23").unwrap();
			assert!(
				last.frame.x + last.frame.width <= width + 0.5,
				"every hour bar stays inside the card"
			);
			assert!(
				last.frame.width > 2.0,
				"every hour keeps a bar worth pressing"
			);
			for filter in HistoryFilter::ALL {
				let label = filter.label();
				let widget = tester
					.get_by_test_id(&format!("history-filter-{label}"))
					.unwrap();
				assert!(
					widget.frame.x + widget.frame.width <= width + 0.5,
					"{label} wraps instead of leaving the card"
				);
			}
		}
	}

	#[test]
	fn the_search_and_date_fields_fit_any_window() {
		for (width, stacked) in [(312.0_f32, true), (532.0, true), (1000.0, false)] {
			let (state, _) = state();
			let tester = WidgetTester::new(move || finders(&state), width, 860.0).unwrap();
			let search = tester.get_by_test_id("history-search").unwrap().frame;
			let date = tester.get_by_test_id("history-date").unwrap().frame;
			let go = tester.get_by_test_id("history-date-go").unwrap().frame;
			assert!(
				search.height <= 48.0,
				"the search field stays one line tall"
			);
			assert!(search.width > 200.0, "there is room to type at {width}");
			assert!(date.width > 100.0, "a date fits at {width}");
			assert!(
				go.x + go.width <= width,
				"the button stays inside at {width}"
			);
			let below = date.y - search.y;
			assert_eq!(below > 1.0, stacked, "at {width}");
			assert!(below < 80.0, "the fields stay together at {width}");
		}
	}

	#[test]
	fn a_chosen_hour_shows_its_banner_under_the_day() {
		let (state, sent) = state();
		let (shown, day) = (state.clone(), HistoryQuery::default());
		let tester =
			WidgetTester::new(move || spans_view(&shown, &day, None), 312.0, 320.0).unwrap();
		assert!(
			tester
				.query_by_test_id("history-whole-day")
				.unwrap()
				.is_none(),
			"a whole day has no hour banner"
		);

		let (shown, chosen) = (
			state.clone(),
			HistoryQuery {
				hour: Some(13),
				..HistoryQuery::default()
			},
		);
		let mut narrow =
			WidgetTester::new(move || spans_view(&shown, &chosen, None), 312.0, 320.0).unwrap();
		narrow.get_by_test_id("history-whole-day").unwrap();
		narrow.get_by_test_id("history-delete-hour").unwrap();
		narrow.tap(&Finder::test_id("history-whole-day")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::History(HistoryQuery {
				hour: None,
				..HistoryQuery::default()
			})],
			"Whole day goes back to the day without losing the hour's place"
		);

		// A delete asked for while the hour is shown still asks, and the
		// recent span still asks on the whole day.
		let pending = Pending::Span(Span::Day {
			day: 0,
			hour: Some(13),
		});
		let (shown, chosen) = (state.clone(), pending.clone());
		let asking = WidgetTester::new(
			move || {
				spans_view(
					&shown,
					&HistoryQuery {
						hour: Some(13),
						..HistoryQuery::default()
					},
					Some(&chosen),
				)
			},
			312.0,
			320.0,
		)
		.unwrap();
		asking.get_by_test_id("history-hour-confirm").unwrap();
		let recent = Pending::Span(Span::Recent { minutes: 15 });
		let asking = WidgetTester::new(
			move || spans_view(&state, &HistoryQuery::default(), Some(&recent)),
			312.0,
			320.0,
		)
		.unwrap();
		asking.get_by_test_id("history-recent-confirm").unwrap();
	}

	#[test]
	fn a_span_confirmation_keeps_before_it_deletes() {
		let (state, sent) = state();
		let keeper = state.clone();
		let mut tester = WidgetTester::new(
			move || confirm_span(&keeper, Span::Recent { minutes: 15 }, "history-recent"),
			520.0,
			320.0,
		)
		.unwrap();
		let question = tester.get_by_test_id("history-recent-question").unwrap();
		assert_eq!(
			question.props.aria().role,
			None,
			"the box does not claim a dialog around its buttons"
		);
		tester
			.get_by_role(
				Role::Alert,
				"Delete everything from the last 15 minutes, on every device?",
			)
			.unwrap();
		let keep = tester.get_by_test_id("history-recent-keep").unwrap();
		let delete = tester.get_by_test_id("history-recent-confirm").unwrap();
		assert!(
			keep.frame.x < delete.frame.x,
			"Keep sits to the left of Delete"
		);
		tester.tap(&Finder::test_id("history-recent-keep")).unwrap();
		assert!(sent.lock().unwrap().is_empty(), "Keep deletes nothing");
	}

	#[test]
	fn a_row_confirmation_keeps_before_it_deletes() {
		let (state, _) = state();
		let row = HistoryRow {
			ids: vec!["rec-1".into()],
			kind: HistoryKind::Call,
			title: "Call on Zoom".into(),
			time: "14:05".into(),
			duration: None,
			text: None,
			full: None,
			source: None,
			hour: 14,
			play: None,
			badge: None,
		};
		let tester =
			WidgetTester::new(move || row_card(&state, &row, true, true), 700.0, 320.0).unwrap();
		let keep = tester.get_by_test_id("forget-keep-rec-1").unwrap();
		let delete = tester.get_by_test_id("forget-confirm-rec-1").unwrap();
		assert!(
			keep.frame.x < delete.frame.x,
			"Keep sits to the left of Delete"
		);
	}

	#[test]
	fn long_speech_opens_and_closes_in_place() {
		let (state, sent) = state();
		let row = HistoryRow {
			ids: vec!["rec-1".into(), "rec-2".into()],
			kind: HistoryKind::Speech,
			title: "Speech".into(),
			time: "14:02 – 14:11".into(),
			duration: Some("9 min".into()),
			text: Some("We could move it…".into()),
			full: Some("We could move it to Friday.".into()),
			source: Some("Microphone".into()),
			hour: 14,
			play: Some("sound:a/b".into()),
			badge: None,
		};
		let mut panel = state.history.get_untracked();
		panel.view = Some(quant_model::HistoryView {
			rows: vec![row],
			..quant_model::HistoryView::default()
		});
		state.history.set(panel);
		let mut tester = WidgetTester::new(
			move || {
				let state = state.clone();
				For(move || vec![state.history.get()], Clone::clone, {
					let state = state.clone();
					move |panel| rows(&state, &panel)
				})
			},
			700.0,
			480.0,
		)
		.unwrap();
		tester.get_by_text("We could move it…").unwrap();
		tester.tap(&Finder::test_id("history-more-rec-1")).unwrap();
		tester.get_by_text("We could move it to Friday.").unwrap();
		tester.tap(&Finder::test_id("history-more-rec-1")).unwrap();
		tester.get_by_text("We could move it…").unwrap();
		tester.tap(&Finder::test_id("history-play-rec-1")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Play {
				id: "sound:a/b".into()
			}]
		);
	}

	#[test]
	fn counts_read_naturally() {
		assert_eq!(items(0), "No items");
		assert_eq!(items(1), "1 item");
		assert_eq!(items(1204), "1,204 items");
		assert_eq!(items(1_000_000), "1,000,000 items");
	}

	#[test]
	fn bars_keep_quiet_hours_visible() {
		assert!(bar_height(0, 100).abs() < f32::EPSILON);
		assert!(bar_height(1, 400) >= 4.0);
		assert!((bar_height(100, 100) - BAR).abs() < 0.01);
		assert!(bar_height(25, 100) > BAR / 4.0);
	}

	#[test]
	fn empty_states_say_what_was_looked_for() {
		let mut query = HistoryQuery::default();
		assert_eq!(empty(&query), "Nothing was captured today.");
		query.filter = HistoryFilter::Calls;
		query.day = 1;
		assert_eq!(empty(&query), "No calls yesterday.");
		query.search = " budget ".into();
		query.hour = Some(9);
		assert_eq!(
			empty(&query),
			"Nothing between 09:00 and 10:00 matches “budget”."
		);
	}
}
