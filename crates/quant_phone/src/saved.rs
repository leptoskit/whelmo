//! What the phone remembers between launches, in its private data
//! directory. Nothing here is secret: the spool key lives in the phone's
//! keystore and the signing key in its own owner-only file.

use std::path::Path;

use jiff::SignedDuration;
use jiff::Timestamp;
use leptoskit_plugin_health::DataType;
use quant_core::DeviceId;
use quant_core::paths::write_private;
use quant_model::phone::CompanionCapability;
use serde::Deserialize;
use serde::Serialize;

use crate::history::History;

/// The phone's settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
	/// This phone's device id on everything it records.
	pub device: DeviceId,
	/// The pairing link the owner accepted, which names the vault's address
	/// and pins its certificate.
	#[serde(default)]
	pub link: Option<String>,
	/// Whether the owner wants this phone to collect.
	#[serde(default = "yes")]
	pub collecting: bool,
	/// Where the next app usage read starts, in Unix milliseconds.
	#[serde(default)]
	pub usage_until_ms: Option<i64>,
	/// Latest opaque incremental changes token from `HealthKit` / Health
	/// Connect.
	#[serde(default)]
	pub health_token: Option<String>,
	/// The health data types being followed, as the health plugin's mask.
	#[serde(default)]
	pub health_types: u32,
	/// When the health store was last followed, in Unix milliseconds.
	#[serde(default)]
	pub health_until_ms: Option<i64>,
	/// How far back health data from before that has been read.
	#[serde(default)]
	pub health_history: History,
	/// Last cumulative step count seen from a boot-scoped pedometer counter
	/// (Android / `HarmonyOS`), used to compute incremental deltas.
	#[serde(default)]
	pub pedometer_last_boot_steps: Option<u64>,
	/// Capabilities last requested for a pending companion pairing, so a
	/// restart while waiting for approval preserves the approval command.
	/// Holds only capability flags, never vault stats, questions, or replies.
	#[serde(default)]
	pub companion_requested: Vec<CompanionCapability>,
}

fn yes() -> bool {
	true
}

impl Default for Saved {
	fn default() -> Self {
		Self {
			device: DeviceId::new(),
			link: None,
			collecting: true,
			usage_until_ms: None,
			health_token: None,
			health_types: 0,
			health_until_ms: None,
			health_history: History::default(),
			pedometer_last_boot_steps: None,
			companion_requested: Vec::new(),
		}
	}
}

impl Saved {
	/// Whether steps already come from the health store, which counts the
	/// ones this phone's pedometer does. False once the store has not been
	/// read for a day, as when the owner takes access away.
	pub fn health_store_counts_steps(&self, now: Timestamp) -> bool {
		self.health_history.supplies(DataType::Steps.code())
			&& self
				.health_until_ms
				.and_then(|ms| Timestamp::from_millisecond(ms).ok())
				.is_some_and(|seen| now.duration_since(seen) < SignedDuration::from_hours(24))
	}

	/// Read the settings, or start new ones when there are none yet.
	pub fn load(path: &Path) -> std::io::Result<Self> {
		match std::fs::read(path) {
			Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
				let saved = Self::default();
				// The device id must not change between launches.
				saved.save(path)?;
				Ok(saved)
			}
			Err(error) => Err(error),
		}
	}

	/// Write the settings, replacing the file in one step.
	pub fn save(&self, path: &Path) -> std::io::Result<()> {
		if let Some(parent) = path.parent() {
			std::fs::create_dir_all(parent)?;
		}

		write_private(path, &serde_json::to_vec_pretty(self)?)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_device_id_survives_a_restart() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("nested/phone.json");
		let first = Saved::load(&path).unwrap();
		assert!(first.collecting);
		assert_eq!(first.link, None);
		let mut changed = first.clone();
		changed.link = Some("quant://link?addr=10.0.0.2:7717&fp=ab".into());
		changed.collecting = false;
		changed.usage_until_ms = Some(42);
		changed.save(&path).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = std::fs::metadata(&path).unwrap().permissions().mode();
			assert_eq!(mode & 0o777, 0o600);
		}
		let again = Saved::load(&path).unwrap();
		assert_eq!(again, changed);
		assert_eq!(again.device, first.device);
	}

	#[test]
	fn the_health_store_counts_steps_only_while_it_is_read() {
		let now = Timestamp::from_second(1_766_400_000).unwrap();
		let steps = 1 << DataType::Steps.code();
		let mut saved = Saved {
			health_until_ms: Some(now.as_millisecond()),
			..Saved::default()
		};
		saved.health_history.start(steps, now.as_millisecond());
		assert!(!saved.health_store_counts_steps(now));
		saved.health_history.found(steps);
		assert!(saved.health_store_counts_steps(now));
		assert!(!saved.health_store_counts_steps(now + SignedDuration::from_hours(25)));
	}

	#[test]
	fn older_files_keep_collecting_on() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("phone.json");
		let device = DeviceId::new();
		let json = serde_json::json!({ "device": device });
		std::fs::write(&path, json.to_string()).unwrap();
		let saved = Saved::load(&path).unwrap();
		assert_eq!(saved.device, device);
		assert!(saved.collecting);
	}

	#[test]
	fn a_damaged_file_is_an_error_not_a_new_device() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("phone.json");
		std::fs::write(&path, b"{").unwrap();
		assert!(Saved::load(&path).is_err());
	}
}
