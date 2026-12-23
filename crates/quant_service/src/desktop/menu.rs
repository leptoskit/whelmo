//! The quick actions as a menu, and what each entry does.
//!
//! These ids are the one list of quick actions: the tray menu and the panel
//! offer the same ones.

use leptoskit_plugin_menu::Command;
use leptoskit_plugin_menu::Item;
use leptoskit_plugin_menu::Separator;
use quant_model::Link;
use quant_model::Settings;
use quant_model::Snapshot;

use super::Action;
use crate::words;

/// The menu for a snapshot.
pub(crate) fn items(snapshot: &Snapshot) -> Vec<Item> {
	let ready = snapshot.link == Link::Ready;
	let headline = if snapshot.headline.is_empty() {
		"Connecting to whelmo…"
	} else {
		&snapshot.headline
	};
	let mut items: Vec<Item> = vec![Command("status").label(headline).enabled(false).into()];
	if let Some(notice) = snapshot.notice.as_ref().filter(|n| n.text != headline) {
		items.push(Command("notice").label(&notice.text).enabled(false).into());
	}
	let mut panes: Vec<Settings> = Vec::new();
	for pane in snapshot.sources.iter().filter_map(|s| s.settings) {
		if !panes.contains(&pane) {
			panes.push(pane);
		}
	}
	for pane in panes {
		items.push(
			Command(settings_id(pane))
				.label(format!("⚠︎ {}", words::permission_warning(pane)))
				.into(),
		);
	}
	items.push(Separator());
	for minutes in quant_model::QUICK_SAVES {
		items.push(
			Command(format!("save.{minutes}"))
				.label(words::save_label(minutes))
				.enabled(ready)
				.into(),
		);
	}
	items.push(Separator());
	if snapshot.paused {
		items.push(Command("resume").label("Resume").enabled(ready).into());
	} else {
		for (id, label) in [
			("pause.30", "Pause for 30 minutes"),
			("pause.60", "Pause for 1 hour"),
			("pause.forever", "Pause until resumed"),
		] {
			items.push(Command(id).label(label).enabled(ready).into());
		}
	}
	items.push(Separator());
	if cfg!(target_os = "linux") {
		// Some Linux desktops open the menu on every click, so the panel is
		// also an entry in it.
		items.push(Command("panel").label("Show the quick panel").into());
	}
	items.push(Command("open").label("Open whelmo…").into());
	items.push(
		Command("quit")
			.label("Quit whelmo")
			.accelerator("CmdOrCtrl+Q")
			.into(),
	);
	items
}

fn settings_id(pane: Settings) -> &'static str {
	match pane {
		Settings::ScreenRecording => "settings.screen",
		Settings::Microphone => "settings.microphone",
	}
}

pub(crate) fn action(id: &str) -> Option<Action> {
	Some(match id {
		"panel" => Action::Panel(None),
		"open" => Action::Open,
		"quit" => Action::Quit,
		"resume" => Action::Resume,
		"pause.30" => Action::Pause(Some(30)),
		"pause.60" => Action::Pause(Some(60)),
		"pause.forever" => Action::Pause(None),
		"settings.screen" => Action::Settings(Settings::ScreenRecording),
		"settings.microphone" => Action::Settings(Settings::Microphone),
		_ => Action::Save(id.strip_prefix("save.")?.parse().ok()?),
	})
}

#[cfg(test)]
mod tests {
	use leptoskit_plugin_menu::Definition;
	use quant_model::Notice;
	use quant_model::SourceRow;

	use super::*;

	fn labels(items: &[Item]) -> Vec<(String, bool)> {
		items
			.iter()
			.filter_map(|item| {
				match item {
					Item::Command { label, enabled, .. } => Some((label.clone(), *enabled)),
					_ => None,
				}
			})
			.collect()
	}

	#[test]
	fn a_recording_menu_offers_saving_and_pausing() {
		let snapshot = Snapshot {
			headline: "Recording · 4 sources".into(),
			link: Link::Ready,
			..Snapshot::default()
		};
		let items = items(&snapshot);
		let labels = labels(&items);
		assert_eq!(labels[0], ("Recording · 4 sources".into(), false));
		assert!(labels.contains(&("Save the last 15 minutes".into(), true)));
		assert!(labels.contains(&("Pause for 1 hour".into(), true)));
		assert!(!labels.iter().any(|(l, _)| l == "Resume"));
		assert_eq!(labels.last().unwrap().0, "Quit whelmo");
		Definition::new(items).unwrap();
	}

	#[test]
	fn a_paused_menu_offers_resume_and_warns_about_permissions() {
		let snapshot = Snapshot {
			headline: "Paused until 15:30".into(),
			link: Link::Ready,
			paused: true,
			notice: Some(Notice {
				text: "Nothing recorded in that window".into(),
				error: true,
			}),
			sources: vec![
				SourceRow {
					name: "screen".into(),
					running: false,
					detail: None,
					settings: Some(Settings::ScreenRecording),
				},
				SourceRow {
					name: "apps".into(),
					running: true,
					detail: None,
					settings: Some(Settings::ScreenRecording),
				},
			],
			..Snapshot::default()
		};
		let labels = labels(&items(&snapshot));
		assert_eq!(labels[1].0, "Nothing recorded in that window");
		assert_eq!(
			labels
				.iter()
				.filter(|(l, _)| l.contains("Screen Recording is off"))
				.count(),
			1
		);
		assert!(labels.contains(&("Resume".into(), true)));
		assert!(!labels.iter().any(|(l, _)| l.starts_with("Pause for")));
	}

	#[test]
	fn nothing_needs_the_daemon_until_it_approves_us() {
		let snapshot = Snapshot {
			headline: "Waiting for approval · K7QD-M2XA".into(),
			link: Link::Pending {
				code: "K7QD-M2XA".into(),
			},
			..Snapshot::default()
		};
		for (label, enabled) in labels(&items(&snapshot)) {
			if label.starts_with("Save") || label.starts_with("Pause") {
				assert!(!enabled, "{label} is enabled");
			}
		}
	}

	#[test]
	fn menu_ids_map_to_actions() {
		assert_eq!(action("save.30"), Some(Action::Save(30)));
		assert_eq!(action("pause.forever"), Some(Action::Pause(None)));
		assert_eq!(
			action("settings.microphone"),
			Some(Action::Settings(Settings::Microphone))
		);
		assert_eq!(action("status"), None);
		assert_eq!(action("save.x"), None);
	}
}
