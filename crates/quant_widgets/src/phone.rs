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

use super::Status;
use super::Tone;
use super::paint;
use super::plain;
use super::quiet;
use super::widget;

/// The widget's name in `leptoskit.toml`.
pub const KIND: &str = "collector";

/// The widget for a snapshot.
pub fn picture(snapshot: &Snapshot) -> Widget {
	widget(KIND, layouts(snapshot), snapshot.fresh_until)
}

fn layouts(snapshot: &Snapshot) -> Layouts {
	let tone = tone(snapshot);
	let status = Status {
		tone,
		line: &snapshot.headline,
	};
	if tone == Tone::Quiet {
		// The rest of the line may be a pairing code.
		return plain(&status, "Open whelmo to connect this phone.");
	}
	let small = Column()
		.gap(4)
		.child(status.row())
		.child(Spacer())
		.children(rows(snapshot).map(|(name, value)| {
			Column()
				.child(quiet(name))
				.child(Text(value).style(TextStyle::Label).paint(paint::INK))
		}));
	let medium = Column()
		.gap(6)
		.child(status.row())
		.children(problem(snapshot).map(|problem| quiet(problem).lines(2)))
		.child(Spacer())
		.children(rows(snapshot).map(|(name, value)| line(name, value)));
	Layouts::new()
		.size(Size::Small, small)
		.size(Size::Medium, medium)
}

/// [`Tone::Quiet`] while the phone has no vault to deliver to.
fn tone(snapshot: &Snapshot) -> Tone {
	match (&snapshot.link, &snapshot.storage) {
		(_, Storage::Failed { .. }) => Tone::Warn,
		(Link::Unpaired | Link::Connecting | Link::Pending { .. } | Link::Revoked, _) => {
			Tone::Quiet
		}
		(Link::Ready, _) if snapshot.collecting && snapshot.upload_problem.is_none() => Tone::Good,
		_ => Tone::Warn,
	}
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

/// Why readings are not getting through, in few words. The app has the
/// details.
fn problem(snapshot: &Snapshot) -> Option<&'static str> {
	if matches!(snapshot.link, Link::Unreachable { .. }) {
		Some("Your vault is out of reach. Readings wait on this phone.")
	} else if snapshot.upload_problem.is_some() {
		Some("The last delivery stopped. Open whelmo to see why.")
	} else {
		None
	}
}

fn line(name: &str, value: String) -> Stack {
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
		assert_eq!(tone(&unreachable), Tone::Warn);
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
			assert!(pending.contains("Waiting for approval"));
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
