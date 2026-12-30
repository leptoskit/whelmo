//! Only the local owner route reads these rows. No record, FTS, media,
//! embedding or transcription queue entry is created as a side effect.

use jiff::Timestamp;
use quant_core::journal::Draft;
use quant_core::journal::Recording;
use quant_core::journal::Summary;
use quant_core::journal::Version;
use rusqlite::OptionalExtension;
use rusqlite::params;
use uuid::Uuid;

use crate::Result;
use crate::Store;
use crate::StoreError;
use crate::from_micros;
use crate::micros;

fn invalid() -> StoreError {
	StoreError::Invalid("invalid journal entry".into())
}

fn validate(draft: &Draft) -> Result<()> {
	if draft.note.len() > 64 * 1024
		|| draft.transcript.len() > 64 * 1024
		|| (draft.note.trim().is_empty()
			&& draft.transcript.trim().is_empty()
			&& draft.ink.is_none()
			&& draft.recording.is_none())
	{
		return Err(invalid());
	}
	if let Some(ink) = &draft.ink {
		if ink.len() > 1024 * 1024 {
			return Err(invalid());
		}
		let doc: serde_json::Value = serde_json::from_str(ink).map_err(|_| invalid())?;
		if doc["type"] != "doc" || !doc["content"].is_array() {
			return Err(invalid());
		}
	}
	if let Some(Recording { mime, data }) = &draft.recording {
		let recognized = match mime.as_str() {
			"audio/webm" | "video/webm" => data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
			"audio/mp4" | "video/mp4" => data.get(4..8) == Some(b"ftyp"),
			_ => false,
		};
		if !recognized || data.len() < 16 || data.len() > 8 * 1024 * 1024 {
			return Err(invalid());
		}
	}
	Ok(())
}

impl Store {
	/// Create, or atomically replace exactly the version the owner edited.
	pub fn save_journal(&self, key: Option<Version>, draft: &Draft) -> Result<Version> {
		validate(draft)?;
		let mime = draft.recording.as_ref().map(|r| &r.mime);
		let clip = draft.recording.as_ref().map(|r| &r.data);
		let conn = self.conn();
		if let Some(Version { id, revision }) = key {
			let next = revision.checked_add(1).ok_or_else(invalid)?;
			let count = conn.execute(
				"UPDATE journal SET revision = ?1, note = ?2, transcript = ?3, ink = ?4, mime = \
				 ?5, clip = ?6
				 WHERE id = ?7 AND revision = ?8",
				params![
					next,
					draft.note,
					draft.transcript,
					draft.ink,
					mime,
					clip,
					id.to_string(),
					revision
				],
			)?;
			if count != 1 {
				return Err(StoreError::NotFound);
			}
			return Ok(Version { id, revision: next });
		}
		let id = Uuid::now_v7();
		conn.execute(
			"INSERT INTO journal (id, revision, created_us, note, transcript, ink, mime, clip)
			 VALUES (?1, 1, ?2, ?3, ?4, ?5, ?6, ?7)",
			params![
				id.to_string(),
				micros(Timestamp::now()),
				draft.note,
				draft.transcript,
				draft.ink,
				mime,
				clip
			],
		)?;
		Ok(Version { id, revision: 1 })
	}

	/// Page newest first by time-ordered id. Search terms are literal, never
	/// SQL or FTS syntax.
	pub fn journal_page(&self, query: &str, before: Option<Version>) -> Result<Vec<Summary>> {
		if query.len() > 512 {
			return Err(invalid());
		}
		let conn = self.read_conn();
		let mut statement = conn.prepare(
			"SELECT id, revision, created_us, substr(coalesce(nullif(trim(note), ''), \
			 transcript), 1, 100),
			        mime, ink IS NOT NULL
			 FROM journal WHERE id < ?1 AND
			 (?2 = '' OR instr(lower(note), lower(?2)) > 0 OR instr(lower(transcript), lower(?2)) > 0)
			 ORDER BY id DESC LIMIT 25",
		)?;
		let cursor = before.map_or_else(|| Uuid::max().to_string(), |k| k.id.to_string());
		let mut rows = statement.query(params![cursor, query.trim()])?;
		let mut page = Vec::new();
		while let Some(row) = rows.next()? {
			let id = Uuid::parse_str(row.get_ref(0)?.as_str()?)
				.map_err(|_| StoreError::Corrupt("journal id"))?;
			page.push(Summary {
				key: Version {
					id,
					revision: row.get(1)?,
				},
				created: from_micros(row.get(2)?)?,
				preview: row.get(3)?,
				mime: row.get(4)?,
				handwritten: row.get(5)?,
			});
		}
		Ok(page)
	}

	/// Read an entry only if it has not changed since it was listed.
	pub fn journal_entry(&self, key: Version) -> Result<Draft> {
		self.read_conn()
			.query_row(
				"SELECT note, transcript, ink, mime, clip FROM journal WHERE id = ?1 AND revision \
				 = ?2",
				params![key.id.to_string(), key.revision],
				|row| {
					Ok(Draft {
						note: row.get(0)?,
						transcript: row.get(1)?,
						ink: row.get(2)?,
						recording: match row.get(3)? {
							Some(mime) => {
								Some(Recording {
									mime,
									data: row.get(4)?,
								})
							}
							None => None,
						},
					})
				},
			)
			.optional()?
			.ok_or(StoreError::NotFound)
	}

	/// Delete text, drawing and recording together. No automatic journal
	/// expiry.
	pub fn delete_journal(&self, key: Version) -> Result<()> {
		if self.conn().execute(
			"DELETE FROM journal WHERE id = ?1 AND revision = ?2",
			params![key.id.to_string(), key.revision],
		)? != 1
		{
			return Err(StoreError::NotFound);
		}
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use quant_core::TimeRange;
	use quant_crypto::VaultKey;

	use super::*;
	use crate::RecordQuery;
	use crate::Selector;
	use crate::test_support::store;

	fn fixture() -> Draft {
		Draft {
			note: "Fictional marsh marigolds".into(),
			transcript: "Synthetic winds from the west".into(),
			ink: Some(r#"{"type":"doc","content":[{"type":"ink","attrs":{"height":600,"strokes":[{"points":[1,2,3,4]}]}}]}"#.into()),
			recording: Some(Recording {
				mime: "audio/webm".into(),
				data: b"\x1a\x45\xdf\xa3synthetic audio bytes".to_vec(),
			}),
		}
	}

	#[test]
	fn journal_is_encrypted_and_outside_every_shared_index() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("fixture.db");
		let secret = VaultKey::generate();
		let store = Store::open(&path, &secret).unwrap();
		let draft = fixture();
		let key = store.save_journal(None, &draft).unwrap();
		let range = TimeRange::new(Timestamp::MIN, Timestamp::MAX).unwrap();
		assert!(store.overview(&Selector::all(), range).unwrap().is_empty());
		let query = RecordQuery::new(Selector::all(), range).search("marigolds");
		assert!(store.search(&query).unwrap().is_empty());
		for table in ["records", "media", "transcriptions", "records_fts"] {
			let n: i64 = store
				.conn()
				.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
				.unwrap();
			assert_eq!(n, 0, "{table}");
		}
		for file in std::fs::read_dir(dir.path()).unwrap() {
			let bytes = std::fs::read(file.unwrap().path()).unwrap();
			for marker in [
				"marigolds",
				"Synthetic winds",
				"synthetic audio bytes",
				"strokes",
			] {
				assert!(!bytes.windows(marker.len()).any(|w| w == marker.as_bytes()));
			}
		}
		drop(store);
		assert!(Store::open(&path, &VaultKey::generate()).is_err());
		let reopened = Store::open(&path, &secret).unwrap();
		let loaded = reopened.journal_entry(key).unwrap();
		assert_eq!(loaded.note, draft.note);
		assert_eq!(loaded.transcript, draft.transcript);
		assert_eq!(loaded.ink, draft.ink);
		assert_eq!(
			loaded.recording.unwrap().data,
			draft.recording.unwrap().data
		);
	}

	#[test]
	fn journal_search_paging_and_conditional_removal() {
		let store = store();
		let mut draft = fixture();
		let key = store.save_journal(None, &draft).unwrap();
		assert_eq!(store.journal_page("WINDS", None).unwrap().len(), 1);
		assert!(store.journal_page("%", None).unwrap().is_empty());
		draft.note = "Edited %".into();
		draft.recording = None;
		let edited = store.save_journal(Some(key), &draft).unwrap();
		assert!(store.journal_entry(edited).unwrap().recording.is_none());
		assert!(store.journal_page("marigolds", None).unwrap().is_empty());
		assert_eq!(store.journal_page("%", None).unwrap().len(), 1);
		assert!(store.delete_journal(key).is_err());
		assert!(store.save_journal(Some(key), &fixture()).is_err());
		for _ in 0..25 {
			store.save_journal(None, &fixture()).unwrap();
		}
		let page = store.journal_page("", None).unwrap();
		assert_eq!(page.len(), 25);
		let last = store.journal_page("", Some(page[24].key)).unwrap();
		assert_eq!(last.len(), 1);
		assert!(last[0].key == edited);
		store.delete_journal(edited).unwrap();
		assert!(store.save_journal(Some(edited), &fixture()).is_err());
		assert!(store.journal_entry(edited).is_err());
		assert!(store.journal_page("%", None).unwrap().is_empty());
	}

	#[test]
	fn journal_rejects_empty_invalid_and_oversized_input() {
		let store = store();
		assert!(store.save_journal(None, &Draft::default()).is_err());
		let mut draft = fixture();
		draft.note = "x".repeat(65_537);
		assert!(store.save_journal(None, &draft).is_err());
		draft.note.clear();
		draft.ink = Some("invalid".into());
		assert!(store.save_journal(None, &draft).is_err());
		draft.ink = None;
		draft.recording.as_mut().unwrap().mime = "text/html".into();
		assert!(store.save_journal(None, &draft).is_err());
		draft.recording.as_mut().unwrap().mime = "video/mp4".into();
		assert!(store.save_journal(None, &draft).is_err());
		draft.recording.as_mut().unwrap().mime = "audio/webm".into();
		draft
			.recording
			.as_mut()
			.unwrap()
			.data
			.resize(8 * 1024 * 1024 + 1, 0);
		assert!(store.save_journal(None, &draft).is_err());
		assert!(store.journal_page("", None).unwrap().is_empty());
	}
}
