//! Writes sample widgets as leptoskit hands them to the system, to draw them
//! without a vault: `cargo run -p quant_widgets --example pictures -- <folder>`
//! makes one `<kind>-<state>.widget` file for each.

use std::path::Path;

use leptoskit_plugin_home_widgets::layout::Widget;
use quant_model::Link;
use quant_model::Listening;
use quant_model::Notice;
use quant_model::Settings;
use quant_model::Snapshot;
use quant_model::SourceRow;
use quant_model::phone;
use quant_widgets::desktop;
use quant_widgets::phone as collector;

fn main() -> Result<(), Box<dyn std::error::Error>> {
	let folder = std::env::args().nth(1).ok_or("name a folder")?;
	let folder = Path::new(&folder);
	std::fs::create_dir_all(folder)?;
	for (state, widget) in now().into_iter().chain(phones()) {
		let path = folder.join(format!("{state}.widget"));
		std::fs::write(&path, widget.encode()?)?;
		println!("{}", path.display());
	}
	Ok(())
}

fn now() -> Vec<(&'static str, Widget)> {
	let source = |name: &str, running, settings| {
		SourceRow {
			name: name.into(),
			running,
			detail: None,
			settings,
		}
	};
	let recording = Snapshot {
		headline: "Recording · 4 sources".into(),
		link: Link::Ready,
		sources: vec![
			source("rewind", true, None),
			source("calls", true, None),
			source("screen", false, Some(Settings::ScreenRecording)),
			source("apps", true, None),
			source("input", true, None),
		],
		..Snapshot::default()
	};
	let paused = Snapshot {
		headline: "Paused until 15:30".into(),
		paused: true,
		..recording.clone()
	};
	let off = Snapshot {
		listening: Some(Listening::Off),
		..recording.clone()
	};
	let pending = Snapshot {
		link: Link::Pending {
			code: "K7QD-M2XA".into(),
		},
		..Snapshot::default()
	};
	// Long past, so what is drawn now is what an old widget turns into.
	let old = Snapshot {
		fresh_until: Some(1),
		..recording.clone()
	};
	let told = |text: &str, error| {
		Notice {
			text: text.into(),
			error,
		}
	};
	let saved = told("Saved the last 15 minutes. It's in Clips.", false);
	let empty = told("Nothing was recorded in the last 5 minutes.", true);
	vec![
		("now-recording", desktop::picture(&recording, None)),
		("now-saved", desktop::picture(&recording, Some(&saved))),
		("now-empty", desktop::picture(&recording, Some(&empty))),
		("now-paused", desktop::picture(&paused, None)),
		("now-listening-off", desktop::picture(&off, None)),
		("now-closed", desktop::closed()),
		("now-unapproved", desktop::picture(&pending, None)),
		("now-old", desktop::picture(&old, None)),
	]
}

fn phones() -> Vec<(&'static str, Widget)> {
	let collecting = phone::Snapshot {
		headline: "Collecting · 3 readings waiting".into(),
		link: phone::Link::Ready,
		storage: phone::Storage::Open,
		collecting: true,
		waiting: 3,
		delivered: Some("Today 14:02".into()),
		..phone::Snapshot::default()
	};
	let unreachable = phone::Snapshot {
		headline: "Collecting · vault out of reach · 3 readings waiting".into(),
		link: phone::Link::Unreachable {
			reason: "connection refused".into(),
		},
		..collecting.clone()
	};
	let unpaired = phone::Snapshot {
		headline: "Not connected to your vault".into(),
		link: phone::Link::Unpaired,
		collecting: false,
		..collecting.clone()
	};
	let off = phone::Snapshot {
		headline: "Not collecting · 3 readings waiting".into(),
		collecting: false,
		..collecting.clone()
	};
	vec![
		("collector-collecting", collector::picture(&collecting)),
		("collector-out-of-reach", collector::picture(&unreachable)),
		("collector-unpaired", collector::picture(&unpaired)),
		("collector-off", collector::picture(&off)),
	]
}
