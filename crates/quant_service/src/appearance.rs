//! Whether the window is light, dark, or as the computer is set.
//!
//! The choice belongs to this app on this computer, so it lives beside the
//! app's identity rather than in the vault, and is read before the window
//! opens. The computer's own setting is never changed.

use std::path::Path;
use std::path::PathBuf;

use quant_client::Identity;
use quant_model::Appearance;

/// Where the choice is kept: beside the app's `identity`.
pub(crate) fn path(identity: &Path) -> PathBuf {
	identity.with_file_name("desktop.appearance.json")
}

/// The kept choice, or the computer's own setting when there is none.
pub(crate) fn load(path: &Path) -> Appearance {
	std::fs::read(path)
		.ok()
		.and_then(|bytes| serde_json::from_slice(&bytes).ok())
		.unwrap_or_default()
}

/// Keep `choice` for the next time the window opens.
pub(crate) fn store(path: &Path, choice: Appearance) -> std::io::Result<()> {
	if let Some(directory) = path.parent() {
		std::fs::create_dir_all(directory)?;
	}
	std::fs::write(path, serde_json::to_vec(&choice)?)
}

/// The first frames of a window whose runner draws it: they show the kept
/// choice, before the guest has heard it from the service. After that the
/// guest knows, and the runner only passes on the computer's setting.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
	kept: Appearance,
	system: bool,
}

impl Opening {
	/// Reads the kept choice. `system` is whether the computer is set to dark.
	#[must_use]
	pub fn new(system: bool) -> Self {
		let identity = Identity::path(&Identity::default_dir(), "desktop");
		Self {
			kept: load(&path(&identity)),
			system,
		}
	}

	/// Whether the first frame is dark.
	#[must_use]
	pub const fn dark(self) -> bool {
		match self.kept {
			Appearance::System => self.system,
			Appearance::Light => false,
			Appearance::Dark => true,
		}
	}

	/// Whether the computer is set to dark.
	#[must_use]
	pub const fn system(self) -> bool {
		self.system
	}

	/// Whether the first frame already shows the computer's own setting, so
	/// there is nothing to put back.
	#[must_use]
	pub const fn follows_system(self) -> bool {
		matches!(self.kept, Appearance::System)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_choice_is_kept_and_a_broken_file_follows_the_computer() {
		let directory = tempfile::tempdir().unwrap();
		let path = path(&directory.path().join("clients").join("desktop.json"));
		assert_eq!(load(&path), Appearance::System);
		for choice in [Appearance::Dark, Appearance::Light, Appearance::System] {
			store(&path, choice).unwrap();
			assert_eq!(load(&path), choice);
		}
		std::fs::write(&path, "purple").unwrap();
		assert_eq!(load(&path), Appearance::System);
	}

	#[test]
	fn a_window_opens_in_the_kept_choice_whatever_the_computer_is_set_to() {
		for system in [false, true] {
			let opening = |kept| Opening { kept, system };
			assert_eq!(opening(Appearance::System).dark(), system);
			assert!(opening(Appearance::Dark).dark());
			assert!(!opening(Appearance::Light).dark());
		}
	}
}
