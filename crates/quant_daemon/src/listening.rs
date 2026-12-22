//! What becomes of each stretch of sound once the rolling buffer stored it.
//!
//! Capture itself is the same in every always-on mode: the microphone and
//! what the computer plays, in chunks of about a minute that delete
//! themselves. The owner's [`Listening`] mode decides what happens next.
//! Rewind does nothing. Words queues a chunk with speech in it to be written
//! down, and has its sound deleted soon after. Everything queues it too, and
//! keeps the sound. Silence is never kept for longer than the buffer's hours.

use jiff::SignedDuration;
use jiff::Timestamp;
use quant_capture_macos::CaptureConfig;
use quant_capture_macos::Keep;
use quant_core::Listening;
use quant_core::MediaRef;
use quant_core::Record;
use quant_core::Sink;
use quant_store::RecordQuery;
use quant_store::Selector;
use quant_store::StoreError;
use serde_json::Value;
use serde_json::json;

use crate::State;

/// The name the transcript writer reports its state under.
pub const WORDS: &str = "words";

/// Sound quieter than this at its loudest, with nobody speaking, is an empty
/// room: not worth keeping.
const QUIET_DBFS: f64 = -45.0;

/// Free disk space below which sound is no longer kept past the buffer's
/// hours, so listening can never fill the disk.
const SPARE_DISK: u64 = 5 * 1024 * 1024 * 1024;

/// Queued sound older than this is worth telling the owner about.
const BEHIND: SignedDuration = SignedDuration::from_mins(10);

/// Whether the daemon writes down what this configuration hears.
fn writes(config: &CaptureConfig) -> bool {
	matches!(config.listening(), Listening::Words | Listening::Everything)
}

/// What to do with a chunk's sound after the chunk is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sound {
	/// Leave it to the buffer's hours.
	Buffer,
	/// Delete it at this time, sooner than the buffer would.
	Until(Timestamp),
	/// Keep it, until this time or until the owner deletes it.
	Keep(Option<Timestamp>),
}

/// Decide on a chunk about to be stored: queue it for writing down when
/// somebody spoke, and say what becomes of its sound.
pub(crate) fn sort(config: &CaptureConfig, chunk: &mut Record) -> Sound {
	if !writes(config) {
		return Sound::Buffer;
	}
	let number = |key: &str| chunk.data.get(key).and_then(Value::as_f64);
	let spoken = number("speech_ms").is_some_and(|ms| ms > 0.0);
	let quiet = !spoken && number("peak_dbfs").is_some_and(|peak| peak < QUIET_DBFS);
	if spoken {
		// The store queues the chunk in the same transaction that inserts it.
		chunk
			.data
			.insert("transcript_status".into(), json!("pending"));
	}
	let rewind = &config.rewind;
	let end = chunk.end.unwrap_or(chunk.start);
	match rewind.keep {
		Keep::Moments => Sound::Buffer,
		Keep::Words => {
			chunk.data.insert("keep".into(), json!("words"));
			if spoken {
				// Shortened once the words are safe.
				Sound::Buffer
			} else {
				Sound::Until(words_deadline(config, end))
			}
		}
		Keep::Everything if quiet => Sound::Buffer,
		Keep::Everything => {
			chunk.data.insert("keep".into(), json!("everything"));
			Sound::Keep(
				rewind
					.keep_days
					.map(|days| end + SignedDuration::from_hours(24 * i64::from(days))),
			)
		}
	}
}

/// When the sound of a chunk that ended at `end` goes, once it has been
/// written down.
fn words_deadline(config: &CaptureConfig, end: Timestamp) -> Timestamp {
	end + SignedDuration::from_hours(i64::from(config.rewind.words_sound_hours))
}

/// Store a chunk from the rolling buffer the way the owner's mode asks.
pub(crate) fn store(state: &State, mut chunk: Record) -> Result<(), quant_core::SinkError> {
	let config = crate::capture::config(state).map_err(quant_core::SinkError::from_display)?;
	let media = chunk.media.clone();
	let mut sound = sort(&config, &mut chunk);
	if matches!(sound, Sound::Keep(_)) && disk_is_nearly_full(state) {
		chunk.data.insert("keep".into(), json!("disk full"));
		sound = Sound::Buffer;
	}
	state.record(chunk)?;
	if let Some(media) = media {
		match sound {
			Sound::Buffer => Ok(()),
			Sound::Until(until) => state.vault.store.shorten_buffer_media(&media.hash, until),
			Sound::Keep(until) => state.vault.store.set_media_expiry(&media.hash, until),
		}
		.map_err(quant_core::SinkError::from_display)?;
	}
	state.heard.notify_one();
	Ok(())
}

fn disk_is_nearly_full(state: &State) -> bool {
	quant_capture_macos::free_space(&state.vault.paths.root).is_some_and(|free| free < SPARE_DISK)
}

/// After a chunk was written down, delete its sound soon if only its words
/// were asked for.
pub(crate) fn written(
	state: &State,
	config: &CaptureConfig,
	chunk: &Record,
	media: &MediaRef,
) -> Result<(), StoreError> {
	if chunk.data.get("keep") != Some(&json!("words")) {
		return Ok(());
	}
	let end = chunk.end.unwrap_or(chunk.start);
	state
		.vault
		.store
		.shorten_buffer_media(&media.hash, words_deadline(config, end))
}

/// Tell the owner how writing things down is going, or stop mentioning it in
/// the modes that don't.
pub(crate) fn report(
	state: &State,
	config: &CaptureConfig,
	problem: Option<&str>,
	now: Timestamp,
) -> Result<(), StoreError> {
	if !writes(config) {
		state.clear_status(WORDS);
		return Ok(());
	}
	if let Some(problem) = problem {
		state.status(WORDS, false, Some(problem.to_owned()));
		return Ok(());
	}
	let detail = if disk_is_nearly_full(state) && config.rewind.keep == Keep::Everything {
		Some("the disk is nearly full, so new sound is not being kept".to_owned())
	} else {
		state
			.vault
			.store
			.transcription_backlog()?
			.filter(|(_, oldest)| now.duration_since(*oldest) > BEHIND)
			.map(|(waiting, _)| format!("catching up: {waiting} recordings to write down"))
	};
	state.status(WORDS, true, detail);
	Ok(())
}

/// Whether the microphone only heard the computer's own speakers: most of
/// what it picked up was also written down from what the computer played over
/// the same time.
pub(crate) fn echoes(state: &State, chunk: &Record, heard: &str) -> Result<bool, StoreError> {
	if chunk.data.get("source") != Some(&json!("mic")) {
		return Ok(false);
	}
	// The two tracks are cut at slightly different moments.
	let slack = SignedDuration::from_secs(15);
	let end = chunk.end.unwrap_or(chunk.start);
	let Ok(range) = quant_core::TimeRange::new(chunk.start - slack, end + slack) else {
		return Ok(false);
	};
	let stream = "audio.transcript".parse().expect("built-in stream");
	let played: Vec<String> = state
		.vault
		.store
		.records(&RecordQuery::new(Selector::stream(stream), range))?
		.into_iter()
		.filter(|record| {
			record.device == chunk.device
				&& record.data.get("source") == Some(&json!(quant_store::COMPUTER_AUDIO))
		})
		.filter_map(|record| record.text)
		.collect();
	Ok(same_words(heard, &played.join(" ")))
}

/// Whether nearly every word of `heard` is also in `played`. A few words
/// prove nothing: people say "yes" during films.
fn same_words(heard: &str, played: &str) -> bool {
	fn words(text: &str) -> Vec<String> {
		text.split(|c: char| !c.is_alphanumeric() && c != '\'')
			.filter(|word| !word.is_empty())
			.map(str::to_lowercase)
			.collect()
	}
	let heard = words(heard);
	if heard.len() < 4 {
		return false;
	}
	let mut left = std::collections::HashMap::<String, usize>::new();
	for word in words(played) {
		*left.entry(word).or_default() += 1;
	}
	let shared = heard
		.iter()
		.filter(|word| {
			left.get_mut(*word)
				.filter(|count| **count > 0)
				.map(|count| *count -= 1)
				.is_some()
		})
		.count();
	shared * 4 >= heard.len() * 3
}

#[cfg(test)]
mod tests {
	use quant_core::DeviceId;

	use super::*;

	fn config(mode: Listening) -> CaptureConfig {
		let mut json = serde_json::to_value(CaptureConfig::default()).unwrap();
		mode.write(&mut json);
		serde_json::from_value(json).unwrap()
	}

	fn chunk(speech_ms: u64, peak_dbfs: f64) -> Record {
		let at: Timestamp = "2026-12-22T12:00:00Z".parse().unwrap();
		Record::new("audio.buffer".parse().unwrap(), DeviceId::new())
			.starting(at)
			.ending(at + SignedDuration::from_secs(60))
			.with("source", "mic")
			.with("speech_ms", speech_ms)
			.with("peak_dbfs", peak_dbfs)
	}

	#[test]
	fn rewind_and_calls_leave_the_buffer_alone() {
		for mode in [Listening::Off, Listening::Calls, Listening::Rewind] {
			let mut record = chunk(9_000, -10.0);
			let before = record.clone();
			assert_eq!(sort(&config(mode), &mut record), Sound::Buffer);
			assert_eq!(record, before, "{mode:?}");
		}
	}

	#[test]
	fn words_are_written_down_and_the_sound_goes_soon() {
		let config = config(Listening::Words);
		let mut spoken = chunk(9_000, -10.0);
		assert_eq!(sort(&config, &mut spoken), Sound::Buffer);
		assert_eq!(spoken.data["transcript_status"], "pending");
		assert_eq!(spoken.data["keep"], "words");

		let mut music = chunk(0, -10.0);
		assert_eq!(
			sort(&config, &mut music),
			Sound::Until("2026-12-22T14:01:00Z".parse().unwrap())
		);
		assert!(!music.data.contains_key("transcript_status"));
	}

	#[test]
	fn everything_keeps_all_but_silence() {
		let mut config = config(Listening::Everything);
		let mut spoken = chunk(9_000, -10.0);
		assert_eq!(sort(&config, &mut spoken), Sound::Keep(None));
		assert_eq!(spoken.data["transcript_status"], "pending");

		let mut music = chunk(0, -10.0);
		assert_eq!(sort(&config, &mut music), Sound::Keep(None));
		assert!(!music.data.contains_key("transcript_status"));
		assert_eq!(sort(&config, &mut chunk(0, -70.0)), Sound::Buffer);

		config.rewind.keep_days = Some(30);
		assert_eq!(
			sort(&config, &mut spoken),
			Sound::Keep(Some("2027-01-21T12:01:00Z".parse().unwrap()))
		);
	}

	#[test]
	fn speakers_heard_by_the_microphone_are_an_echo() {
		let film = "We're going to need a bigger boat, said the chief to the captain.";
		assert!(same_words(
			"we're gonna need a bigger boat said the chief",
			film
		));
		// Talking over the film is not.
		assert!(!same_words(
			"a bigger boat, did you remember to call your sister about Friday",
			film
		));
		assert!(!same_words("yes the boat", film));
		assert!(!same_words("nothing is playing at all", ""));
	}
}
