//! Offline sample history. This view never receives the live command sender.
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::ScrollView;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;
use quant_model::HistoryKind;
use quant_model::HistoryRow;

use super::Tab;
use super::kit;
use crate::palette::tint;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Filter {
	All,
	Calls,
}

pub(super) fn screen(view: RwSignal<Option<Filter>>, filter: Filter) -> Element {
	let rows = history_rows()
		.into_iter()
		.filter(|row| filter == Filter::All || row.kind == HistoryKind::Call);
	View()
		.class(tint!("flex-1 min-h-0 bg-window gap-4 px-7 pt-6"))
		.child(kit::page(
			Tab::Status,
			"Sample vault",
			"Fictional history · Read-only. Exploring this sample never starts recording.",
			Some(
				Button("Exit sample")
					.class(kit::SECONDARY)
					.test_id("exit-sample")
					.on_press(move || view.set(None)),
			),
		))
		.child(
			View()
				.class(kit::SEGMENTS)
				.child(kit::option(
					"All activity",
					filter == Filter::All,
					"sample-all",
					move || view.set(Some(Filter::All)),
				))
				.child(kit::option(
					"Calls",
					filter == Filter::Calls,
					"sample-calls",
					move || view.set(Some(Filter::Calls)),
				)),
		)
		.child(
			ScrollView().class("flex-1 min-h-0").child(
				View()
					.class("w-full max-w-[820px] self-center gap-3 pb-8")
					.children(rows.map(card)),
			),
		)
}

fn card(row: HistoryRow) -> Element {
	View()
		.class(kit::CARD)
		.child(
			View()
				.class("flex-row flex-wrap items-center justify-between gap-2")
				.child(Text(row.title).class(kit::ROW_TITLE))
				.child(Text(row.time).class(kit::META)),
		)
		.children(row.text.as_deref().map(kit::excerpt))
}

/// Illustrative history: a morning of speech, a call, screens and a walk.
pub(crate) fn history_rows() -> Vec<HistoryRow> {
	let row = |id: &str,
	           kind: HistoryKind,
	           title: &str,
	           time: &str,
	           duration: Option<&str>,
	           text: Option<&str>,
	           source: Option<&str>,
	           hour: u8| {
		HistoryRow {
			ids: vec![id.into()],
			kind,
			title: title.into(),
			time: time.into(),
			duration: duration.map(Into::into),
			text: text.map(Into::into),
			full: None,
			source: source.map(Into::into),
			hour,
			play: None,
			badge: None,
		}
	};
	let mut screens = row(
		"h4",
		HistoryKind::Screen,
		"Notes · 6 screenshots",
		"10:02 – 10:20",
		None,
		Some("Weekly plan: finish the onboarding copy, then the budget review."),
		None,
		10,
	);
	screens.ids = (0..6).map(|n| format!("h4-{n}")).collect();
	let mut call = row(
		"h2",
		HistoryKind::Call,
		"Call on Chrome",
		"Today 11:05",
		Some("24 min"),
		Some("The goal for Friday is to get the new onboarding flow into the hands of 20 teams."),
		None,
		11,
	);
	call.play = Some("m0".into());
	let mut zoom = row(
		"zoom",
		HistoryKind::Call,
		"Call on Zoom",
		"Today 09:30",
		Some("16 min"),
		Some("We reviewed the mobile layout and the new search shortcuts."),
		None,
		9,
	);
	zoom.play = Some("m2".into());
	zoom.badge = Some("Recorded".into());
	let mut missed = row(
		"missed",
		HistoryKind::Call,
		"Call on Teams",
		"Today 08:55",
		Some("8 min"),
		Some("Rewind had no audio for this call."),
		None,
		8,
	);
	missed.badge = Some("Not recorded".into());
	call.badge = Some("Recorded".into());
	let mut speech = row(
		"h1",
		HistoryKind::Speech,
		"Speech",
		"11:41 – 11:48",
		Some("7 min"),
		Some(
			"Let's keep the first version small and see how it feels after a week. If people come \
			 back to it on their own, we add the shared lists. If they don't, we ask them why \
			 before we build anything…",
		),
		Some("Microphone"),
		11,
	);
	speech.full = Some(
		"Let's keep the first version small and see how it feels after a week. If people come \
		 back to it on their own, we add the shared lists. If they don't, we ask them why before \
		 we build anything else. I'd rather have ten people who use it every day than a hundred \
		 who tried it once."
			.into(),
	);
	speech.play = Some("m1".into());
	vec![
		speech,
		call,
		row(
			"h3",
			HistoryKind::Moment,
			"A good idea, before it slips away",
			"10:42",
			Some("5 min"),
			Some("What if the best memory is the one you don't have to think about keeping?"),
			None,
			10,
		),
		screens,
		zoom,
		missed,
		row(
			"h5",
			HistoryKind::Place,
			"Location",
			"08:40",
			None,
			Some("Walked 2.1 km along the canal"),
			Some("Phone"),
			8,
		),
	]
}
