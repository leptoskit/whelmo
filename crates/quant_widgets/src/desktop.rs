//! The Mac's widget: what whelmo is doing, saving the last minutes, and
//! pausing.
//!
//! Its buttons carry the ids of the quick actions in `quant_service`'s menu,
//! so a press means what the menu entry means.

use leptoskit_plugin_home_widgets::layout::Button;
use leptoskit_plugin_home_widgets::layout::ButtonNode;
use leptoskit_plugin_home_widgets::layout::Column;
use leptoskit_plugin_home_widgets::layout::Icon;
use leptoskit_plugin_home_widgets::layout::Layouts;
use leptoskit_plugin_home_widgets::layout::Row;
use leptoskit_plugin_home_widgets::layout::Size;
use leptoskit_plugin_home_widgets::layout::Spacer;
use leptoskit_plugin_home_widgets::layout::Stack;
use leptoskit_plugin_home_widgets::layout::Symbol;
use leptoskit_plugin_home_widgets::layout::Text;
use leptoskit_plugin_home_widgets::layout::TextNode;
use leptoskit_plugin_home_widgets::layout::TextStyle;
use leptoskit_plugin_home_widgets::layout::Widget;
use quant_model::Link;
use quant_model::Listening;
use quant_model::Notice;
use quant_model::QUICK_SAVES;
use quant_model::Snapshot;
use quant_model::SourceRow;

use super::paint;
use super::parts::OLD;
use super::parts::Tone;
use super::parts::fit;
use super::parts::heading;
use super::parts::quiet;
use super::parts::widget;

/// The widget's name in `leptoskit.toml`.
pub const KIND: &str = "now";

/// The spans the medium widget has room for, in minutes.
const FEW_SAVES: [u32; 4] = [5, 15, 60, 100];
/// The longest pauses it has room for: the action, how it reads, and how it
/// is spoken.
const PAUSES: [(&str, &str, &str); 3] = [
	("pause.30", "30 min", "Pause for 30 minutes"),
	("pause.60", "1 hour", "Pause for 1 hour"),
	("pause.forever", "Until resumed", "Pause until resumed"),
];
/// The lines the large widget has room for under its buttons.
const SOURCE_LINES: usize = 5;

/// What whelmo is doing.
struct Status {
	tone: Tone,
	title: String,
	/// More about it.
	detail: Option<String>,
}

impl Status {
	/// The app's status line, such as "Recording · 6 sources", split at its
	/// first dot. "Paused until 15:30" is too long for one line of the small
	/// widget, so the time becomes the detail.
	fn new(tone: Tone, line: &str) -> Self {
		let (title, detail) = if let Some(time) = line.strip_prefix("Paused until ") {
			("Paused", Some(format!("Until {time}")))
		} else if let Some((title, detail)) = line.split_once(" · ") {
			(title, Some(detail.to_owned()))
		} else {
			(line, None)
		};
		Self {
			tone,
			title: title.to_owned(),
			detail,
		}
	}

	fn heading(&self) -> Stack {
		heading(self.tone, &self.title)
	}
}

/// The widget for a snapshot. `notice` is what came of a button pressed in
/// it; the snapshot's own may be about something done in the window.
pub fn picture(snapshot: &Snapshot, notice: Option<&Notice>) -> Widget {
	let old = snapshot.fresh_until.map(|at| (at, stopped(OLD.0, OLD.1)));
	widget(KIND, layouts(snapshot, notice), old)
}

/// What the widget shows once whelmo has quit. The daemon may well be
/// recording still, so it doesn't say otherwise.
pub fn closed() -> Widget {
	let now = stopped("whelmo is closed", "Open it to see what is recording.");
	widget(KIND, now, None)
}

/// A picture that only says how things are, with nothing to do but open
/// whelmo.
fn stopped(title: &str, detail: &str) -> Layouts {
	let words = || {
		Column()
			.gap(4)
			.child(heading(Tone::Quiet, title))
			.child(quiet(detail).lines(3))
	};
	// The large widget has more room than this fills, so it goes in the middle.
	let large = Column()
		.gap(12)
		.child(Spacer())
		.child(words())
		.child(open())
		.child(Spacer());
	Layouts::new()
		.size(Size::Small, words().child(Spacer()).child(open()))
		.size(Size::Large, large)
}

fn layouts(snapshot: &Snapshot, notice: Option<&Notice>) -> Layouts {
	if snapshot.link != Link::Ready {
		return unready(snapshot);
	}
	let status = Status::new(tone(snapshot), &snapshot.headline);
	Layouts::new()
		.size(Size::Small, small(snapshot, &status, notice))
		.size(Size::Medium, medium(snapshot, &status, notice))
		.size(Size::Large, large(snapshot, &status, notice))
}

fn tone(snapshot: &Snapshot) -> Tone {
	if !snapshot.paused && snapshot.sources.iter().any(|source| source.running) {
		Tone::Live
	} else {
		Tone::Warn
	}
}

/// Nothing can be saved or paused until whelmo reaches the vault and is let
/// in, which the window explains.
fn unready(snapshot: &Snapshot) -> Layouts {
	// The app's own line may hold a pairing code, which has no place on a
	// desktop.
	let (title, detail) = match &snapshot.link {
		Link::Starting | Link::Ready => ("Connecting…", "whelmo is starting."),
		Link::Unreachable { .. } => ("Not running", "whelmo can't reach its recorder."),
		Link::Pending { .. } => ("Not approved yet", "whelmo is waiting to be let in."),
		Link::Revoked => ("Access revoked", "whelmo has to be let in again."),
	};
	stopped(title, detail)
}

fn small(snapshot: &Snapshot, status: &Status, notice: Option<&Notice>) -> Stack {
	let content = Column()
		.gap(4)
		.child(status.heading())
		.children(line(snapshot, status, notice))
		.child(Spacer());
	if snapshot.paused {
		content.child(main("resume", Icon::Play, "Resume"))
	} else if listens(snapshot) {
		content.child(main("save.5", Icon::Save, "Save 5 min").spoken("Save the last 5 minutes"))
	} else {
		content.child(open())
	}
}

fn medium(snapshot: &Snapshot, status: &Status, notice: Option<&Notice>) -> Stack {
	let content = Column().gap(6).child(top(status));
	let content = saves(content, snapshot, notice, &[&FEW_SAVES]).child(Spacer());
	if snapshot.paused {
		return content.child(main("resume", Icon::Play, "Resume"));
	}
	let pauses = PAUSES.iter().take(2).map(|(id, label, spoken)| {
		other(id, format!("Pause {label}"))
			.icon(Icon::Pause)
			.spoken(*spoken)
	});
	content.child(Row().gap(6).children(pauses))
}

fn large(snapshot: &Snapshot, status: &Status, notice: Option<&Notice>) -> Stack {
	let (first, second) = QUICK_SAVES.split_at(QUICK_SAVES.len() / 2);
	let content = Column().gap(8).child(top(status));
	let content = saves(content, snapshot, notice, &[first, second]);
	let content = if snapshot.paused {
		content.child(main("resume", Icon::Play, "Resume"))
	} else {
		let pauses = PAUSES
			.iter()
			.map(|(id, label, spoken)| other(id, *label).spoken(*spoken));
		content
			.child(quiet("Pause for"))
			.child(Row().gap(6).children(pauses))
	};
	let sources = &snapshot.sources;
	let shown = if sources.len() > SOURCE_LINES {
		SOURCE_LINES - 1
	} else {
		sources.len()
	};
	let more = sources.len() - shown;
	content
		.child(Spacer())
		.children(sources.iter().take(shown).map(source))
		.children((more > 0).then(|| quiet(format!("and {more} more"))))
}

/// The status, with its detail at the far end.
fn top(status: &Status) -> Stack {
	status
		.heading()
		.children(status.detail.as_deref().map(|detail| quiet(fit(detail))))
}

/// Under the status in the small widget: what came of the last press, why
/// there is nothing to save, or the status's own detail.
fn line(snapshot: &Snapshot, status: &Status, notice: Option<&Notice>) -> Option<TextNode> {
	if let Some(notice) = notice {
		return Some(told(notice).lines(3));
	}
	if !snapshot.paused && !listens(snapshot) {
		return Some(quiet("Listening is off").lines(2));
	}
	status
		.detail
		.as_deref()
		.map(|detail| quiet(fit(detail)).lines(2))
}

/// Whether there is sound to save. Assumed until the daemon says.
fn listens(snapshot: &Snapshot) -> bool {
	snapshot.listening != Some(Listening::Off)
}

/// Adds the save buttons, in rows, under what came of the last press or what
/// they do.
fn saves(content: Stack, snapshot: &Snapshot, notice: Option<&Notice>, rows: &[&[u32]]) -> Stack {
	if !listens(snapshot) {
		let why = "Listening is off, so there is nothing to save.";
		let line = notice.map_or_else(|| quiet(why).lines(2), told);
		return content
			.child(line)
			.child(other("open", "Open whelmo").opens_app());
	}
	let line = notice.map_or_else(|| quiet("Save the last"), told);
	rows.iter().fold(content.child(line), |content, row| {
		content.child(Row().gap(6).children(row.iter().copied().map(save)))
	})
}

fn told(notice: &Notice) -> TextNode {
	quiet(fit(&notice.text)).paint(if notice.error {
		paint::BAD
	} else {
		paint::GOOD
	})
}

/// One source, and whether it is running.
fn source(source: &SourceRow) -> Stack {
	let (ink, state) = if source.running {
		(paint::GOOD, "On")
	} else if source.settings.is_some() {
		(paint::WARN, "Needs permission")
	} else {
		(paint::META, "Off")
	};
	Row()
		.gap(6)
		.child(Symbol(Icon::Dot).style(TextStyle::Caption).paint(ink))
		.child(
			Text(named(&source.name))
				.style(TextStyle::Caption)
				.paint(paint::INK)
				.fill(),
		)
		.child(quiet(state))
}

/// The one button that matters most, across the widget's width.
fn main(id: &str, icon: Icon, label: &str) -> ButtonNode {
	Button(id, label)
		.icon(icon)
		.paint(paint::ON_ACCENT, paint::ACCENT)
		.fill()
}

/// Opens whelmo, which works when it isn't running too.
fn open() -> ButtonNode {
	main("open", Icon::Forward, "Open whelmo").opens_app()
}

fn other(id: &str, label: impl Into<String>) -> ButtonNode {
	Button(id, label)
		.paint(paint::INK, paint::CONTROL)
		.edge(paint::OUTLINE)
		.fill()
}

fn save(minutes: u32) -> ButtonNode {
	let (label, spoken) = match minutes {
		60 => ("1 hour".to_owned(), "hour".to_owned()),
		m if m > 60 && m.is_multiple_of(60) => {
			let hours = format!("{} hours", m / 60);
			(hours.clone(), hours)
		}
		_ => (format!("{minutes} min"), format!("{minutes} minutes")),
	};
	other(&format!("save.{minutes}"), label).spoken(format!("Save the last {spoken}"))
}

/// A source's name, as the window puts it.
fn named(name: &str) -> &'static str {
	match name {
		"rewind" => "Rewind",
		"calls" => "Calls",
		"audio" => "Listener",
		"screen" => "Screen",
		"apps" => "Apps",
		"input" => "Typing",
		_ => "Other",
	}
}

#[cfg(test)]
mod tests {
	use quant_model::Settings;

	use super::*;

	const UNTIL: u64 = 1_800_000_000;

	fn recording() -> Snapshot {
		let source = |name: &str, running, settings| {
			SourceRow {
				name: name.into(),
				running,
				detail: None,
				settings,
			}
		};
		Snapshot {
			headline: "Recording · 4 sources".into(),
			link: Link::Ready,
			sources: vec![
				source("rewind", true, None),
				source("calls", true, None),
				source("screen", false, Some(Settings::ScreenRecording)),
				source("apps", true, None),
				source("input", true, None),
				source("audio", false, None),
			],
			fresh_until: Some(UNTIL),
			..Snapshot::default()
		}
	}

	fn at(size: Size, widget: &Widget) -> String {
		widget.encode().unwrap();
		widget.now().get(size).unwrap().to_string()
	}

	fn drawn(size: Size, snapshot: &Snapshot) -> String {
		at(size, &picture(snapshot, None))
	}

	fn lines(expected: &[&str]) -> String {
		expected.join("\n") + "\n"
	}

	#[test]
	fn a_status_line_splits_at_its_first_dot() {
		let split = |line| {
			let status = Status::new(Tone::Live, line);
			(status.title, status.detail)
		};
		let split_to = |title: &str, detail: Option<&str>| (title.into(), detail.map(Into::into));
		assert_eq!(
			split("Recording · 5 of 6 · 2"),
			split_to("Recording", Some("5 of 6 · 2"))
		);
		assert_eq!(
			split("Paused until 15:30"),
			split_to("Paused", Some("Until 15:30"))
		);
		assert_eq!(split("Paused"), split_to("Paused", None));
	}

	#[test]
	fn a_small_widget_saves_the_last_five_minutes() {
		assert_eq!(
			drawn(Size::Small, &recording()),
			lines(&[
				"column",
				"  row",
				"    symbol Dot",
				"    text \"Recording\"",
				"  text \"4 sources\"",
				"  spacer",
				"  button save.5 \"Save 5 min\"",
			])
		);
	}

	#[test]
	fn a_medium_widget_saves_and_pauses() {
		assert_eq!(
			drawn(Size::Medium, &recording()),
			lines(&[
				"column",
				"  row",
				"    symbol Dot",
				"    text \"Recording\"",
				"    text \"4 sources\"",
				"  text \"Save the last\"",
				"  row",
				"    button save.5 \"5 min\"",
				"    button save.15 \"15 min\"",
				"    button save.60 \"1 hour\"",
				"    button save.100 \"100 min\"",
				"  spacer",
				"  row",
				"    button pause.30 \"Pause 30 min\"",
				"    button pause.60 \"Pause 1 hour\"",
			])
		);
	}

	#[test]
	fn a_large_widget_offers_every_span_and_lists_the_sources() {
		let large = drawn(Size::Large, &recording());
		for minutes in QUICK_SAVES {
			assert!(
				large.contains(&format!("button save.{minutes} ")),
				"{large}"
			);
		}
		assert!(large.contains("button save.180 \"3 hours\""));
		assert!(large.contains("button pause.forever \"Until resumed\""));
		assert!(large.contains("text \"Screen\"\n    text \"Needs permission\""));
		assert!(large.ends_with("text \"and 2 more\"\n"), "{large}");

		let mut five = recording();
		five.sources.pop();
		assert!(!drawn(Size::Large, &five).contains("more"));
	}

	#[test]
	fn a_paused_widget_resumes_and_can_still_save() {
		let paused = Snapshot {
			headline: "Paused until 15:30".into(),
			paused: true,
			..recording()
		};
		for size in [Size::Small, Size::Medium, Size::Large] {
			let drawn = drawn(size, &paused);
			assert!(drawn.contains("text \"Paused\""));
			assert!(drawn.contains("text \"Until 15:30\""));
			assert!(drawn.contains("button resume \"Resume\""));
			assert!(!drawn.contains("button pause."));
			assert_eq!(drawn.contains("button save."), size != Size::Small);
		}
	}

	#[test]
	fn nothing_is_saved_while_listening_is_off() {
		let off = Snapshot {
			listening: Some(Listening::Off),
			..recording()
		};
		for size in [Size::Small, Size::Medium, Size::Large] {
			let drawn = drawn(size, &off);
			assert!(drawn.contains("Listening is off"));
			assert!(!drawn.contains("button save."));
			assert!(drawn.contains("button open \"Open whelmo\""));
			assert_eq!(drawn.contains("button pause."), size != Size::Small);
		}
	}

	#[test]
	fn what_came_of_a_press_shows_in_every_size() {
		let notice = Notice {
			text: format!("Could not save:\n{}", "the disk is full ".repeat(30)),
			error: true,
		};
		let widget = picture(&recording(), Some(&notice));
		for size in [Size::Small, Size::Medium, Size::Large] {
			let drawn = at(size, &widget);
			assert!(drawn.contains("text \"Could not save: the disk is full"));
			assert!(drawn.contains('…'));
		}
	}

	#[test]
	fn only_the_window_opens_before_whelmo_is_let_in() {
		let pending = Snapshot {
			headline: "Waiting for approval · K7QD-M2XA".into(),
			link: Link::Pending {
				code: "K7QD-M2XA".into(),
			},
			..Snapshot::default()
		};
		for snapshot in [pending, Snapshot::default()] {
			for size in [Size::Small, Size::Large] {
				let drawn = drawn(size, &snapshot);
				assert!(drawn.contains("button open \"Open whelmo\""));
				assert_eq!(drawn.matches("button").count(), 1);
				assert!(!drawn.contains("K7QD"));
			}
		}
	}

	#[test]
	fn an_old_picture_says_so_and_only_opens_whelmo() {
		let widget = picture(&recording(), None);
		let [(at, old)] = widget.changes() else {
			panic!("one change");
		};
		assert_eq!(*at, UNTIL);
		let old = old.get(Size::Large).unwrap().to_string();
		assert!(old.contains("text \"Outdated\""));
		assert_eq!(old.matches("button").count(), 1);
		assert!(old.contains("button open \"Open whelmo\""));
		assert!(closed().changes().is_empty());
	}
}
