//! Durable transcription work, committed alongside the audio it is for: phone
//! segments as they arrive, and rolling-buffer chunks the owner wants written
//! down.

use jiff::SignedDuration;
use jiff::Timestamp;
use quant_core::Record;
use quant_core::RecordId;
use rusqlite::OptionalExtension;
use rusqlite::params;

use crate::Result;
use crate::Store;
use crate::from_micros;
use crate::micros;
use crate::records::COLUMNS;
use crate::records::record_from_row;

/// The `source` of a transcript of what this computer's microphone heard.
pub const MICROPHONE: &str = "microphone";

/// The `source` of a transcript of what this computer played: the other side
/// of a call, a video, a podcast.
pub const COMPUTER_AUDIO: &str = "computer audio";

/// When somebody was speaking in a segment. A minute with one sentence in it
/// gets the sentence's times, so minutes of speech add up to speech. Without
/// the recorder's word for it, the whole segment.
fn spoken_span(segment: &Record) -> (Timestamp, Option<Timestamp>) {
	let offset = |key: &str| {
		segment
			.data
			.get(key)
			.and_then(serde_json::Value::as_i64)
			.map(SignedDuration::from_millis)
	};
	match (offset("speech_from_ms"), offset("speech_to_ms")) {
		(Some(from), Some(to)) if from < to => {
			let within = |at: Timestamp| segment.end.map_or(at, |end| at.min(end));
			(
				within(segment.start + from),
				Some(within(segment.start + to)),
			)
		}
		_ => (segment.start, segment.end),
	}
}

impl Store {
	/// The next eligible audio segment, including late offline imports.
	/// Failures wait with backoff rather than blocking newer segments.
	pub fn pending_ambient_audio(&self, now: Timestamp) -> Result<Option<Record>> {
		let conn = self.read_conn();
		conn.prepare_cached(&format!(
			"SELECT {COLUMNS} FROM transcriptions t JOIN records r ON r.rowid = t.record
			 WHERE t.next_us <= ?1 ORDER BY t.next_us, t.record LIMIT 1"
		))?
		.query_row([micros(now)], record_from_row)
		.optional()?
		.transpose()
	}

	/// Finish a segment atomically: store a searchable transcript without raw
	/// media, mark the source, and remove its job. If the owner purged the
	/// segment during recognition, nothing is recreated. Repeats are harmless.
	pub fn finish_ambient_audio(&self, id: RecordId, text: &str, now: Timestamp) -> Result<()> {
		let text = text.trim();
		let status = if text.is_empty() {
			"no speech found"
		} else {
			"done"
		};
		self.settle_transcription(id, text, status, now)
	}

	/// Finish a segment without a transcript, saying why there is none.
	pub fn skip_ambient_audio(&self, id: RecordId, why: &str, now: Timestamp) -> Result<()> {
		self.settle_transcription(id, "", why, now)
	}

	fn settle_transcription(
		&self,
		id: RecordId,
		text: &str,
		status: &str,
		now: Timestamp,
	) -> Result<()> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let source = tx
			.prepare_cached(&format!(
				"SELECT {COLUMNS} FROM records r JOIN transcriptions t ON t.record = r.rowid
				 WHERE r.id = ?1"
			))?
			.query_row([id.0.as_bytes().as_slice()], record_from_row)
			.optional()?
			.transpose()?;
		let Some(source) = source else {
			return Ok(());
		};
		if !text.is_empty() {
			let (start, end) = spoken_span(&source);
			let mut data = serde_json::json!({
				"chunk_id": id.to_string(),
				"source_stream": source.stream.as_str(),
				"source": match source.data.get("source").and_then(|v| v.as_str()) {
					Some("mic") => MICROPHONE,
					Some("system") => COMPUTER_AUDIO,
					Some(other) => other,
					None => "phone",
				},
			});
			// The sound outlives the words, so whoever reads them can offer
			// to play it.
			if source.data.get("keep").and_then(|v| v.as_str()) == Some("everything") {
				data["sound"] = "kept".into();
			}
			tx.prepare_cached(
				"INSERT INTO records
				 (id, stream, family, device, start_us, end_us, observed_us, text, data)
				 VALUES (?1, 'audio.transcript', 'audio', ?2, ?3, ?4, ?5, ?6, ?7)",
			)?
			.execute(params![
				RecordId::new().0.as_bytes().as_slice(),
				source.device.0.as_bytes().as_slice(),
				micros(start),
				end.map(micros),
				micros(now),
				text,
				data.to_string(),
			])?;
		}
		tx.prepare_cached(
			"UPDATE records SET data = json_set(coalesce(data, '{}'), '$.transcript_status', ?1)
			 WHERE id = ?2",
		)?
		.execute(params![status, id.0.as_bytes().as_slice()])?;
		tx.prepare_cached(
			"DELETE FROM transcriptions WHERE record = (SELECT rowid FROM records WHERE id = ?1)",
		)?
		.execute([id.0.as_bytes().as_slice()])?;
		tx.commit()?;
		Ok(())
	}

	/// How many segments wait to be written down, and when the oldest began.
	pub fn transcription_backlog(&self) -> Result<Option<(usize, Timestamp)>> {
		let conn = self.read_conn();
		let (waiting, oldest): (i64, Option<i64>) = conn
			.prepare_cached(
				"SELECT count(*), min(r.start_us)
				 FROM transcriptions t JOIN records r ON r.rowid = t.record",
			)?
			.query_row([], |row| Ok((row.get(0)?, row.get(1)?)))?;
		oldest
			.map(|oldest| Ok((usize::try_from(waiting).unwrap_or(0), from_micros(oldest)?)))
			.transpose()
	}

	/// Persist a failure and retry it with exponential backoff, capped at an
	/// hour. A restart preserves the delay. Missing/expired media is terminal.
	pub fn retry_ambient_audio(
		&self,
		id: RecordId,
		reason: &str,
		now: Timestamp,
		expired: bool,
	) -> Result<()> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let attempts: Option<u32> = tx
			.prepare_cached(
				"SELECT attempts FROM transcriptions t JOIN records r ON r.rowid = t.record WHERE \
				 r.id = ?1",
			)?
			.query_row([id.0.as_bytes().as_slice()], |row| row.get(0))
			.optional()?;
		let Some(attempts) = attempts else {
			return Ok(());
		};
		let seconds = (60_i64 * 2_i64.pow(attempts.min(6))).min(3600);
		let reason: String = reason.chars().take(500).collect();
		tx.prepare_cached(
			"UPDATE records SET data = json_set(coalesce(data, '{}'), '$.transcript_status', ?1)
			 WHERE id = ?2",
		)?
		.execute(params![
			if expired { "media expired" } else { "retry" },
			id.0.as_bytes().as_slice()
		])?;
		if expired {
			tx.prepare_cached(
				"DELETE FROM transcriptions WHERE record = (SELECT rowid FROM records WHERE id = \
				 ?1)",
			)?
			.execute([id.0.as_bytes().as_slice()])?;
		} else {
			tx.prepare_cached(
				"UPDATE transcriptions SET attempts = attempts + 1, next_us = ?1, last_error = ?2
				 WHERE record = (SELECT rowid FROM records WHERE id = ?3)",
			)?
			.execute(params![
				micros(now + SignedDuration::from_secs(seconds)),
				reason,
				id.0.as_bytes().as_slice()
			])?;
		}
		tx.commit()?;
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use quant_core::DeviceId;
	use quant_core::MediaRef;
	use quant_core::TimeRange;
	use quant_crypto::VaultKey;

	use super::*;
	use crate::RecordQuery;
	use crate::Selector;

	fn chunk(at: Timestamp) -> Record {
		Record::new("audio.ambient".parse().unwrap(), DeviceId::new())
			.starting(at)
			.ending(at + SignedDuration::from_secs(300))
			.with_media(MediaRef::of(b"AAC", "audio/mp4"))
	}

	fn transcripts(store: &Store) -> Vec<Record> {
		store
			.records(&RecordQuery::new(
				Selector::stream("audio.transcript".parse().unwrap()),
				TimeRange::new(Timestamp::MIN, Timestamp::MAX).unwrap(),
			))
			.unwrap()
	}

	#[test]
	fn restart_late_import_and_duplicate_delivery_do_not_lose_work() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("vault.db");
		let key = VaultKey::generate();
		// Always exercise the precision lost when timestamps are persisted,
		// including on systems whose clock supplies only microseconds.
		let now: Timestamp = "2026-11-12T12:00:00.123456789Z".parse().unwrap();
		let first = chunk(now);
		let store = Store::open(&path, &key).unwrap();
		store.insert_records(std::slice::from_ref(&first)).unwrap();
		drop(store);
		let store = Store::open(&path, &key).unwrap();
		assert_eq!(
			store.pending_ambient_audio(now).unwrap().unwrap().id,
			first.id
		);
		store
			.finish_ambient_audio(first.id, "remember the conversation", now)
			.unwrap();
		store
			.finish_ambient_audio(first.id, "duplicate", now)
			.unwrap();
		store.insert_records(std::slice::from_ref(&first)).unwrap();
		assert!(store.pending_ambient_audio(now).unwrap().is_none());
		let found = transcripts(&store);
		assert_eq!(found.len(), 1);
		assert_eq!(found[0].text.as_deref(), Some("remember the conversation"));
		assert_eq!(found[0].device, first.device);
		assert_eq!(found[0].start, from_micros(micros(first.start)).unwrap());
		assert_eq!(
			found[0].end,
			first.end.map(|end| from_micros(micros(end)).unwrap())
		);
		assert_eq!(found[0].data["chunk_id"], first.id.to_string());
		assert!(found[0].media.is_none());
		let hits = store
			.records(
				&RecordQuery::new(
					Selector::all(),
					TimeRange::new(Timestamp::MIN, Timestamp::MAX).unwrap(),
				)
				.search("conversation"),
			)
			.unwrap();
		assert_eq!(hits.len(), 1);
		let late = chunk(now - SignedDuration::from_hours(48));
		store.insert_records(std::slice::from_ref(&late)).unwrap();
		assert_eq!(
			store.pending_ambient_audio(now).unwrap().unwrap().id,
			late.id
		);
	}

	/// A minute of the rolling buffer with somebody speaking from 12 s to
	/// 20 s in, as the daemon stores it when it wants the words.
	fn buffered(at: Timestamp, source: &str, keep: &str) -> Record {
		Record::new("audio.buffer".parse().unwrap(), DeviceId::new())
			.starting(at)
			.ending(at + SignedDuration::from_secs(60))
			.with("source", source)
			.with("speech_from_ms", 12_000)
			.with("speech_to_ms", 20_000)
			.with("keep", keep)
			.with("transcript_status", "pending")
			.with_media(MediaRef::of(source.as_bytes(), "audio/mp4"))
	}

	#[test]
	fn buffered_sound_is_written_down_only_when_asked() {
		let store = Store::open_in_memory(&VaultKey::generate()).unwrap();
		let at: Timestamp = "2026-12-22T12:00:00Z".parse().unwrap();
		let later = at + SignedDuration::from_mins(5);
		let mut unasked = buffered(at, "mic", "words");
		unasked.data.remove("transcript_status");
		store.insert_records(&[unasked]).unwrap();
		assert!(store.pending_ambient_audio(later).unwrap().is_none());
		assert_eq!(store.transcription_backlog().unwrap(), None);

		let mic = buffered(at, "mic", "words");
		let system = buffered(at, "system", "everything");
		store
			.insert_records(&[mic.clone(), system.clone()])
			.unwrap();
		assert_eq!(store.transcription_backlog().unwrap(), Some((2, at)));
		// What the computer played goes first, so an echo of it in the
		// microphone can be recognised.
		assert_eq!(
			store.pending_ambient_audio(later).unwrap().unwrap().id,
			system.id
		);
		store
			.finish_ambient_audio(system.id, "the launch slips a week", later)
			.unwrap();
		assert_eq!(
			store.pending_ambient_audio(later).unwrap().unwrap().id,
			mic.id
		);
		store
			.skip_ambient_audio(mic.id, "same as computer audio", later)
			.unwrap();
		assert!(store.pending_ambient_audio(later).unwrap().is_none());

		let found = transcripts(&store);
		assert_eq!(found.len(), 1);
		assert_eq!(found[0].start, at + SignedDuration::from_secs(12));
		assert_eq!(found[0].end, Some(at + SignedDuration::from_secs(20)));
		assert_eq!(found[0].data["source"], COMPUTER_AUDIO);
		assert_eq!(found[0].data["source_stream"], "audio.buffer");
		assert_eq!(found[0].data["sound"], "kept");
		assert_eq!(
			store.record(mic.id).unwrap().unwrap().data["transcript_status"],
			"same as computer audio"
		);
	}

	#[test]
	fn failures_back_off_without_blocking_other_audio() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("vault.db");
		let key = VaultKey::generate();
		let now = Timestamp::now();
		let a = chunk(now);
		let b = chunk(now);
		let store = Store::open(&path, &key).unwrap();
		store.insert_records(&[a.clone(), b.clone()]).unwrap();
		store
			.retry_ambient_audio(a.id, "model unavailable", now, false)
			.unwrap();
		assert_eq!(store.pending_ambient_audio(now).unwrap().unwrap().id, b.id);
		store.finish_ambient_audio(b.id, "", now).unwrap();
		drop(store);
		let store = Store::open(&path, &key).unwrap();
		assert!(store.pending_ambient_audio(now).unwrap().is_none());
		assert_eq!(
			store
				.pending_ambient_audio(now + SignedDuration::from_secs(61))
				.unwrap()
				.unwrap()
				.id,
			a.id
		);
		store
			.retry_ambient_audio(a.id, "media is gone", now, true)
			.unwrap();
		assert!(
			store
				.pending_ambient_audio(now + SignedDuration::from_hours(2))
				.unwrap()
				.is_none()
		);
		assert!(transcripts(&store).is_empty());
		assert_eq!(
			store.record(a.id).unwrap().unwrap().data["transcript_status"],
			"media expired"
		);
	}

	#[test]
	fn purging_during_recognition_cannot_resurrect_data() {
		let store = Store::open_in_memory(&VaultKey::generate()).unwrap();
		let now = Timestamp::now();
		let record = chunk(now);
		store.insert_records(std::slice::from_ref(&record)).unwrap();
		let rows = store
			.oldest_records(10)
			.unwrap()
			.into_iter()
			.map(|(row, _)| row)
			.collect::<Vec<_>>();
		store.delete_record_rows(&rows).unwrap();
		store
			.finish_ambient_audio(record.id, "must not reappear", now)
			.unwrap();
		assert!(transcripts(&store).is_empty());
		assert!(store.pending_ambient_audio(now).unwrap().is_none());
	}

	#[test]
	fn a_failed_write_keeps_the_job_and_source_intact() {
		let store = Store::open_in_memory(&VaultKey::generate()).unwrap();
		let now = Timestamp::now();
		let record = chunk(now);
		store.insert_records(std::slice::from_ref(&record)).unwrap();
		store
			.conn()
			.execute_batch(
				"CREATE TRIGGER fail_transcript BEFORE INSERT ON records
			WHEN new.stream = 'audio.transcript' BEGIN SELECT RAISE(ABORT, 'disk failure'); END;",
			)
			.unwrap();
		assert!(
			store
				.finish_ambient_audio(record.id, "cannot commit", now)
				.is_err()
		);
		assert_eq!(
			store.pending_ambient_audio(now).unwrap().unwrap().id,
			record.id
		);
		assert!(transcripts(&store).is_empty());
		assert!(
			store
				.record(record.id)
				.unwrap()
				.unwrap()
				.data
				.get("transcript_status")
				.is_none()
		);
		store
			.conn()
			.execute_batch("DROP TRIGGER fail_transcript")
			.unwrap();
		store
			.finish_ambient_audio(record.id, "can commit", now)
			.unwrap();
		assert_eq!(transcripts(&store).len(), 1);
	}
}
