//! The phone's widget: whether it is collecting, what is waiting, and when
//! the vault last took a delivery.
//!
//! It has no buttons, because whelmo is usually suspended while someone
//! looks at it; a tap opens the app. It says nothing about the readings
//! themselves, which a home screen would show to anyone.

use leptoskit_plugin_home_widgets::layout::Column;
use leptoskit_plugin_home_widgets::layout::Layouts;
use leptoskit_plugin_home_widgets::layout::Row;
use leptoskit_plugin_home_widgets::layout::Size;
use leptoskit_plugin_home_widgets::layout::Spacer;
use leptoskit_plugin_home_widgets::layout::Stack;
use leptoskit_plugin_home_widgets::layout::Text;
use leptoskit_plugin_home_widgets::layout::TextStyle;
use leptoskit_plugin_home_widgets::layout::Widget;
use quant_model::phone::Link;
use quant_model::phone::Snapshot;
use quant_model::phone::Storage;

use super::paint;
use super::parts::OLD;
use super::parts::Tone;
use super::parts::heading;
use super::parts::quiet;
use super::parts::widget;

/// The widget's name in `leptoskit.toml`.
pub const KIND: &str = "collector";

/// The widget for a snapshot.
pub fn picture(snapshot: &Snapshot) -> Widget {
	let old = snapshot
		.fresh_until
		.map(|at| (at, plain(Tone::Quiet, OLD.0, OLD.1)));
	widget(KIND, layouts(snapshot), old)
}

/// A picture that only says something: from the top of the small widget, and
/// in the middle of the larger one, which it would leave mostly empty.
fn plain(tone: Tone, title: &str, detail: &str) -> Layouts {
	let words = || {
		Column()
			.gap(4)
			.child(heading(tone, title))
			.child(quiet(detail).lines(4))
	};
	Layouts::new().size(Size::Small, words()).size(
		Size::Medium,
		Column().child(Spacer()).child(words()).child(Spacer()),
	)
}

fn layouts(snapshot: &Snapshot) -> Layouts {
	if let Some((tone, title, detail)) = stopped(snapshot) {
		return plain(tone, title, detail);
	}
	let problem = problem(snapshot);
	let tone = if snapshot.collecting && problem.is_none() {
		Tone::Good
	} else {
		Tone::Warn
	};
	let title = if snapshot.collecting {
		"Collecting"
	} else {
		"Turned off"
	};
	let shown = rows(snapshot);
	// A problem takes the place of when the last delivery was.
	let shown = if problem.is_some() {
		&shown[..1]
	} else {
		&shown[..]
	};
	let small = Column()
		.gap(4)
		.child(heading(tone, title))
		.children(problem.map(|(short, _)| quiet(short).paint(paint::WARN).lines(2)))
		.child(Spacer())
		.children(shown.iter().map(|(name, value)| {
			Column()
				.child(quiet(*name))
				.child(Text(value).style(TextStyle::Label).paint(paint::INK))
		}));
	let medium = Column()
		.gap(6)
		.child(heading(tone, title))
		.children(problem.map(|(_, long)| quiet(long).lines(2)))
		.child(Spacer())
		.children(shown.iter().map(|(name, value)| line(name, value)));
	Layouts::new()
		.size(Size::Small, small)
		.size(Size::Medium, medium)
}

/// What keeps the phone from collecting at all, and what to do about it. The
/// app's own line is too long for a widget, and may hold a pairing code.
fn stopped(snapshot: &Snapshot) -> Option<(Tone, &'static str, &'static str)> {
	if matches!(snapshot.storage, Storage::Failed { .. }) {
		return Some((
			Tone::Warn,
			"Can't save",
			"This phone's storage can't be opened.",
		));
	}
	let (title, detail) = match &snapshot.link {
		Link::Unpaired => ("Not set up", "Open whelmo to connect this phone."),
		Link::Connecting => ("Connecting", "whelmo is reaching for your vault."),
		Link::Pending { .. } => ("Waiting", "Open whelmo to see how to approve this phone."),
		Link::Revoked => ("Removed", "Your vault no longer accepts this phone."),
		Link::Ready | Link::Unreachable { .. } => return None,
	};
	Some((Tone::Quiet, title, detail))
}

fn rows(snapshot: &Snapshot) -> [(&'static str, String); 2] {
	let waiting = match snapshot.waiting {
		0 => "Nothing".to_owned(),
		1 => "1 reading".to_owned(),
		n => format!("{n} readings"),
	};
	// The widget may outlast the day that "Today" means.
	let sent = snapshot
		.delivered
		.as_deref()
		.map_or("Not yet", |at| at.strip_prefix("Today ").unwrap_or(at));
	[("Waiting", waiting), ("Last sent", sent.to_owned())]
}

/// Why readings are not getting through, for the small widget and for the
/// medium one. The app has the details.
fn problem(snapshot: &Snapshot) -> Option<(&'static str, &'static str)> {
	if matches!(snapshot.link, Link::Unreachable { .. }) {
		Some((
			"Vault out of reach",
			"Your vault is out of reach. Readings wait here.",
		))
	} else if snapshot.upload_problem.is_some() {
		Some((
			"Delivery stopped",
			"The last delivery stopped. Open whelmo to see why.",
		))
	} else {
		None
	}
}

fn line(name: &str, value: &str) -> Stack {
	Row()
		.gap(6)
		.child(quiet(name).fill())
		.child(Text(value).style(TextStyle::Label).paint(paint::INK))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn collecting() -> Snapshot {
		Snapshot {
			headline: "Collecting · 3 readings waiting".into(),
			link: Link::Ready,
			storage: Storage::Open,
			collecting: true,
			waiting: 3,
			delivered: Some("Today 14:02".into()),
			fresh_until: Some(1_800_000_000),
			..Snapshot::default()
		}
	}

	fn drawn(size: Size, snapshot: &Snapshot) -> String {
		let widget = picture(snapshot);
		widget.encode().unwrap();
		widget.now().get(size).unwrap().to_string()
	}

	#[test]
	fn it_says_what_waits_and_what_was_sent() {
		assert_eq!(
			drawn(Size::Medium, &collecting()),
			[
				"column",
				"  row",
				"    symbol Dot",
				"    text \"Collecting\"",
				"  spacer",
				"  row",
				"    text \"Waiting\"",
				"    text \"3 readings\"",
				"  row",
				"    text \"Last sent\"",
				"    text \"14:02\"",
				"",
			]
			.join("\n")
		);
	}

	#[test]
	fn it_says_why_nothing_gets_through() {
		let unreachable = Snapshot {
			headline: "Collecting · vault out of reach · 3 readings waiting".into(),
			link: Link::Unreachable {
				reason: "connection refused (10.0.0.4:7423)".into(),
			},
			..collecting()
		};
		let medium = drawn(Size::Medium, &unreachable);
		assert!(medium.contains("Your vault is out of reach"));
		assert!(!medium.contains("10.0.0.4"));
		let small = drawn(Size::Small, &unreachable);
		assert!(small.contains("text \"Vault out of reach\""));
		for size in [small, medium] {
			assert!(size.contains("text \"3 readings\""));
			assert!(!size.contains("Last sent"));
		}
	}

	#[test]
	fn it_keeps_the_pairing_code_and_readings_to_the_app() {
		let pending = Snapshot {
			headline: "Waiting for approval · K7QD-M2XA".into(),
			link: Link::Pending {
				code: "K7QD-M2XA".into(),
			},
			latest_heart_rate_bpm: Some(61),
			..collecting()
		};
		for size in [Size::Small, Size::Medium] {
			let pending = drawn(size, &pending);
			assert!(pending.contains("text \"Waiting\""));
			assert!(!pending.contains("K7QD"));
		}
		let ready = Snapshot {
			link: Link::Ready,
			latest_heart_rate_bpm: Some(61),
			steps_today: Some(4_321),
			..collecting()
		};
		assert!(!drawn(Size::Medium, &ready).contains("61"));
		assert!(!drawn(Size::Medium, &ready).contains("4321"));
	}
}
