//! Whether the quick panel stays on the screen, on Windows and Linux.
//!
//! Neither has widgets an app can draw natively, so the panel can be one: it
//! stays where it is put until it is unpinned or closed, and comes back there
//! the next time whelmo starts. The choice belongs to this computer, so it
//! lives beside the app's identity rather than in the vault.

use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;

/// The kept choice, and the file it is kept in.
pub(crate) struct Pinned {
	path: PathBuf,
	kept: Kept,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
	pinned: bool,
	/// The panel's top left corner, in physical pixels. Only Windows says: a
	/// Linux desktop keeps where its windows are to itself.
	place: Option<(i32, i32)>,
}

impl Pinned {
	/// Reads the choice kept beside the app's `identity`. A broken file is no
	/// choice.
	pub(crate) fn load(identity: &Path) -> Self {
		let path = identity.with_file_name("desktop.panel.json");
		let kept = std::fs::read(&path)
			.ok()
			.and_then(|bytes| serde_json::from_slice(&bytes).ok())
			.unwrap_or_default();
		Self { path, kept }
	}

	/// Whether the panel stays on the screen.
	pub(crate) const fn is_on(&self) -> bool {
		self.kept.pinned
	}

	/// Where the person last left it.
	#[cfg(any(windows, test))]
	pub(crate) const fn place(&self) -> Option<(i32, i32)> {
		self.kept.place
	}

	/// Pin the panel, or let it go.
	pub(crate) fn set(&mut self, pinned: bool) {
		self.keep(Kept {
			pinned,
			..self.kept
		});
	}

	/// The person moved the panel here.
	#[cfg(any(windows, test))]
	pub(crate) fn moved(&mut self, place: (i32, i32)) {
		self.keep(Kept {
			place: Some(place),
			..self.kept
		});
	}

	/// What cannot be written still holds until whelmo quits.
	fn keep(&mut self, kept: Kept) {
		if self.kept == kept {
			return;
		}
		self.kept = kept;
		if let Err(error) = self.store() {
			eprintln!("quant: could not keep where the panel is: {error}");
		}
	}

	fn store(&self) -> std::io::Result<()> {
		if let Some(directory) = self.path.parent() {
			std::fs::create_dir_all(directory)?;
		}
		std::fs::write(&self.path, serde_json::to_vec(&self.kept)?)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_pinned_panel_comes_back_where_it_was_left() {
		let directory = tempfile::tempdir().unwrap();
		let identity = directory.path().join("clients").join("desktop.json");
		let mut pinned = Pinned::load(&identity);
		assert!(!pinned.is_on());
		assert_eq!(pinned.place(), None);

		pinned.set(true);
		pinned.moved((-300, 40));
		let mut again = Pinned::load(&identity);
		assert!(again.is_on());
		assert_eq!(again.place(), Some((-300, 40)));

		// Letting it go keeps the place for the next time.
		again.set(false);
		let last = Pinned::load(&identity);
		assert!(!last.is_on());
		assert_eq!(last.place(), Some((-300, 40)));
	}

	#[test]
	fn a_broken_file_is_no_choice() {
		let directory = tempfile::tempdir().unwrap();
		std::fs::write(directory.path().join("desktop.panel.json"), "stuck").unwrap();
		assert!(!Pinned::load(&directory.path().join("desktop.json")).is_on());
	}
}
