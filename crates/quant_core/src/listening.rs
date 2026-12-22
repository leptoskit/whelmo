//! How much of what a computer hears it keeps.

use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

/// What a computer does with the sound around it and the sound it plays.
///
/// This is one choice for the owner, stored as a few fields of the capture
/// settings' `rewind` section. [`Listening::read`] and [`Listening::write`]
/// translate between the two, so the window and the command line can never
/// disagree about what a mode means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Listening {
	/// Never listens. Calls are noticed, but not recorded.
	Off,
	/// Listens only while a calling app uses the microphone.
	Calls,
	/// Always listens, and keeps nothing unless a moment is saved: the
	/// rolling buffer deletes itself after its hours are up.
	#[default]
	Rewind,
	/// Always listens and writes down what is said. The sound is deleted
	/// soon after.
	Words,
	/// Always listens, writes down what is said, and keeps the sound too.
	Everything,
}

impl Listening {
	/// Every mode, from least kept to most.
	pub const ALL: [Self; 5] = [
		Self::Off,
		Self::Calls,
		Self::Rewind,
		Self::Words,
		Self::Everything,
	];

	/// The mode stored capture settings amount to. Missing fields read as
	/// their defaults, as the daemon reads them.
	pub fn read(config: &Value) -> Self {
		let rewind = &config["rewind"];
		if !rewind["enabled"].as_bool().unwrap_or(true) {
			return Self::Off;
		}
		if rewind["calls_only"].as_bool().unwrap_or(false) {
			return Self::Calls;
		}
		match rewind["keep"].as_str() {
			Some("words") => Self::Words,
			Some("everything") => Self::Everything,
			_ => Self::Rewind,
		}
	}

	/// Set this mode in stored capture settings, leaving every other field
	/// alone.
	///
	/// A mode is the whole answer to "is it listening?", so the separate
	/// speech source (`audio.enabled`) is switched off with it, a mode that
	/// records calls turns on noticing them, and a mode that listens is
	/// given the microphone when no input was selected.
	pub fn write(self, config: &mut Value) {
		if !config.is_object() {
			*config = json!({});
		}
		let mut set = |section: &str, key: &str, value: Value| {
			let object = &mut config[section];
			if !object.is_object() {
				*object = json!({});
			}
			object[key] = value;
		};
		set("audio", "enabled", json!(false));
		set("rewind", "enabled", json!(self != Self::Off));
		if self == Self::Off {
			return;
		}
		set("rewind", "calls_only", json!(self == Self::Calls));
		set(
			"rewind",
			"keep",
			json!(match self {
				Self::Words => "words",
				Self::Everything => "everything",
				Self::Off | Self::Calls | Self::Rewind => "moments",
			}),
		);
		if self == Self::Calls {
			set("calls", "enabled", json!(true));
			set("calls", "record", json!(true));
		}
		let hears = |key: &str| config["rewind"][key].as_bool().unwrap_or(true);
		if !hears("mic") && !hears("system_audio") {
			config["rewind"]["mic"] = json!(true);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_mode_reads_back_as_itself() {
		for mode in Listening::ALL {
			for mut config in [
				Value::Null,
				json!({}),
				json!({ "rewind": { "enabled": false, "calls_only": true, "keep": "everything" } }),
			] {
				mode.write(&mut config);
				assert_eq!(Listening::read(&config), mode);
			}
		}
		assert_eq!(Listening::read(&json!({})), Listening::default());
	}

	#[test]
	fn a_mode_leaves_other_settings_alone() {
		let mut config = json!({
			"audio": { "enabled": true, "whisper_model": "/m.bin" },
			"rewind": { "hours": 12, "mic": false, "system_audio": true },
			"calls": { "enabled": false, "record": false },
			"screen": { "interval_secs": 30 },
		});
		Listening::Words.write(&mut config);
		assert_eq!(config["audio"]["whisper_model"], "/m.bin");
		assert_eq!(config["audio"]["enabled"], false);
		assert_eq!(config["rewind"]["hours"], 12);
		assert_eq!(config["rewind"]["mic"], false);
		assert_eq!(config["calls"]["enabled"], false);
		assert_eq!(config["screen"]["interval_secs"], 30);
	}

	#[test]
	fn recording_calls_needs_them_noticed() {
		let mut config = json!({ "calls": { "enabled": false, "record": false } });
		Listening::Calls.write(&mut config);
		assert_eq!(config["calls"], json!({ "enabled": true, "record": true }));
	}

	#[test]
	fn a_listening_mode_always_has_something_to_hear() {
		let mut config = json!({ "rewind": { "mic": false, "system_audio": false } });
		Listening::Off.write(&mut config);
		assert_eq!(config["rewind"]["mic"], false);
		Listening::Rewind.write(&mut config);
		assert_eq!(config["rewind"]["mic"], true);
	}
}
