//! Private operations on the owner's local socket.

use quant_core::journal::Draft;
use quant_core::journal::Summary;
use quant_core::journal::Version;
use serde::Deserialize;
use serde::Serialize;

/// 8 MiB of media after base64 expansion, plus the editor fields.
pub const MAX_BODY: usize = 15 * 1024 * 1024;

/// Keep even search terms and identifiers out of URLs.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
	/// Explicitly stop background capture before displaying any notes.
	Open,
	/// Check the session and keep the pause protected against resume.
	Pulse,
	/// Search reflections and transcripts.
	List {
		/// Literal substring.
		query: String,
		/// Last entry of the previous page.
		before: Option<Version>,
	},
	/// Load the selected entry.
	Read {
		/// The version listed.
		key: Version,
	},
	/// Persist only on explicit confirmation.
	Save {
		/// Absent on create.
		key: Option<Version>,
		/// Whole replacement, including any recording.
		draft: Draft,
	},
	/// Return proposed words, without updating the entry.
	Transcribe {
		/// The saved recording to recognize locally.
		key: Version,
	},
	/// Remove the entry and all of its data.
	Delete {
		/// The version the owner confirmed.
		key: Version,
	},
}

/// Only Read returns a full entry.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
	/// Pause confirmed or entry deleted.
	Done,
	/// New key after a save.
	Saved(Version),
	/// A page of matching notes.
	Page(Vec<Summary>),
	/// One note for playback and editing.
	Entry(Draft),
	/// Proposed local transcript for review.
	Transcript(String),
	/// Recognition is unsupported, unconfigured or failed.
	Unavailable,
}
