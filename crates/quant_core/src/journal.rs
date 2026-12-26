//! Private owner notes. Kept outside streams, grants and shared media.
//! Deliberately no Debug on types carrying content.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

/// Compare-and-swap key. A stale editor cannot resurrect a deleted note.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Version {
	/// Stable entry id.
	pub id: Uuid,
	/// Increments on every save.
	pub revision: u32,
}

/// One explicitly captured clip.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recording {
	/// Container and kind, without codec parameters.
	pub mime: String,
	/// Binary inside the vault, standard base64 on the JSON wire.
	#[serde(with = "encoded")]
	pub data: Vec<u8>,
}

mod encoded {
	use super::Deserialize;
	use super::Engine;
	use super::STANDARD;

	pub fn serialize<S: serde::Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
		serializer.serialize_str(&STANDARD.encode(bytes))
	}

	pub fn deserialize<'de, D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> Result<Vec<u8>, D::Error> {
		STANDARD
			.decode(String::deserialize(deserializer)?)
			.map_err(serde::de::Error::custom)
	}
}

/// The editor saves everything in one transaction.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
	/// Typed reflection or caption.
	pub note: String,
	/// Editable, owner-reviewed words.
	pub transcript: String,
	/// Canvist document including vector ink.
	pub ink: Option<String>,
	/// Voice or video, if present.
	pub recording: Option<Recording>,
}

/// A compact result, without media, ink or the full text.
#[derive(Serialize, Deserialize)]
pub struct Summary {
	/// Version to open.
	pub key: Version,
	/// Original creation time, unchanged by edits.
	pub created: Timestamp,
	/// First words of the note or transcript.
	pub preview: String,
	/// Media type, when recorded.
	pub mime: Option<String>,
	/// Whether the entry has a Canvist sheet.
	pub handwritten: bool,
}
