//! The bookkeeping behind the rolling buffer: when to cut a chunk, what to
//! say about the audio inside it, and how the daemon asks the source to
//! close the chunk it is still filling.
//!
//! Everything here is plain arithmetic over timestamps and samples so it can
//! be tested with a fake clock; the macOS side in `macos::rewind` feeds it
//! real audio.

use std::sync::OnceLock;
use std::sync::mpsc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use jiff::SignedDuration;
use jiff::Timestamp;

use crate::vad::Vad;
use crate::wav::duration_ms;

/// How long a full chunk waits for whoever is speaking to pause. Cutting in
/// a pause keeps words whole for a transcript of the chunk; somebody who
/// never pauses is cut anyway.
const PATIENCE: SignedDuration = SignedDuration::from_secs(15);

/// Which input a chunk came from. Each becomes the `source` attribute of an
/// `audio.buffer` record.
#[cfg_attr(not(capture), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Track {
	/// The default microphone.
	Mic,
	/// What the machine is playing, from `SCStream`.
	System,
}

impl Track {
	/// The `source` attribute value.
	pub fn as_str(self) -> &'static str {
		match self {
			Track::Mic => "mic",
			Track::System => "system",
		}
	}
}

/// The loudest a run of 16-bit samples gets, in dB relative to full scale.
/// Silence reads as the floor rather than minus infinity.
pub fn peak_dbfs(samples: &[i16]) -> f32 {
	let peak = samples
		.iter()
		.fold(0u16, |acc, &s| acc.max(s.unsigned_abs()));
	if peak == 0 {
		return -120.0;
	}
	20.0 * (f32::from(peak) / f32::from(i16::MAX)).log10()
}

/// One track's open chunk: when it started and what the audio in it was like.
///
/// The chunk's end is derived from the sample count, not the wall clock, so
/// the record always matches the audio actually encoded.
#[derive(Debug)]
pub struct Chunking {
	/// Seconds of audio per chunk.
	chunk_secs: u64,
	/// When the current chunk opened.
	started: Timestamp,
	/// Samples written to the current chunk, at the track's sample rate.
	samples: u64,
	/// Sample rate the track encodes at.
	sample_rate: u32,
	/// Milliseconds of speech the detector found in this chunk.
	speech_ms: u64,
	/// Where in the chunk speech was first and last heard.
	speech_span: Option<(u64, u64)>,
	/// The loudest the chunk got, in dBFS.
	peak_dbfs: f32,
}

/// What the source needs to know about a chunk it just closed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finished {
	/// When the chunk began.
	pub started: Timestamp,
	/// When it ended: exactly `started` plus the encoded audio.
	pub ended: Timestamp,
	/// Milliseconds of speech in the chunk.
	pub speech_ms: u64,
	/// Where in the chunk speech was first and last heard, in milliseconds
	/// from its start.
	pub speech_span: Option<(u64, u64)>,
	/// The loudest the chunk got, in dBFS.
	pub peak_dbfs: f32,
}

impl Finished {
	/// Put what was heard on the chunk's record. The daemon decides from
	/// this whether the chunk is worth writing down or keeping, and when in
	/// it somebody spoke.
	#[cfg_attr(not(capture), allow(dead_code))]
	pub(crate) fn describe(&self, record: quant_core::Record) -> quant_core::Record {
		#[allow(clippy::cast_possible_truncation)]
		let peak = (self.peak_dbfs * 10.0).round() / 10.0;
		let record = record
			.with("speech_ms", self.speech_ms)
			.with("peak_dbfs", peak);
		match self.speech_span {
			Some((from, to)) => record.with("speech_from_ms", from).with("speech_to_ms", to),
			None => record,
		}
	}
}

impl Chunking {
	/// A chunker that cuts every `chunk_secs` of audio, opening its first
	/// chunk at `started`.
	pub fn new(started: Timestamp, chunk_secs: u64, sample_rate: u32) -> Self {
		Self {
			chunk_secs: chunk_secs.max(1),
			started,
			samples: 0,
			sample_rate: sample_rate.max(1),
			speech_ms: 0,
			speech_span: None,
			peak_dbfs: -120.0,
		}
	}

	/// Feed a run of samples through the track's voice detector and note
	/// what was in it.
	pub fn hear(&mut self, samples: &[i16], vad: &mut Vad) {
		self.samples += samples.len() as u64;
		self.peak_dbfs = self.peak_dbfs.max(peak_dbfs(samples));
		for segment in vad.push(samples) {
			self.spoke(duration_ms(segment.len(), self.sample_rate));
		}
	}

	/// Note `ms` of speech ending now. Speech that began in the chunk before
	/// counts here only from where this one starts.
	fn spoke(&mut self, ms: u64) {
		let now = self.buffered_ms();
		let ms = ms.min(now);
		if ms == 0 {
			return;
		}
		self.speech_ms = (self.speech_ms + ms).min(now);
		let from = self.speech_span.map_or(now - ms, |(from, _)| from);
		self.speech_span = Some((from, now));
	}

	/// Whether the current chunk holds anything.
	pub fn has_audio(&self) -> bool {
		self.samples > 0
	}

	/// Whether the current chunk should close at `now`. A chunk closes on the
	/// clock, not on the sample count, so gaps while nothing arrived do not
	/// stretch a chunk open indefinitely. A full one waits a little for
	/// whoever is `speaking` to pause.
	pub fn due(&self, now: Timestamp, speaking: bool) -> bool {
		let full = SignedDuration::from_secs(i64::try_from(self.chunk_secs).unwrap_or(i64::MAX));
		let limit = if speaking {
			full.saturating_add(PATIENCE)
		} else {
			full
		};
		now.duration_since(self.started) >= limit
	}

	/// How much audio the chunk holds, in milliseconds.
	pub fn buffered_ms(&self) -> u64 {
		duration_ms(
			usize::try_from(self.samples).unwrap_or(usize::MAX),
			self.sample_rate,
		)
	}

	/// Close the current chunk, opening the next at `now`, and describe what
	/// closed. `speaking_ms` is how long whoever is speaking has been, so a
	/// chunk cut in the middle of a sentence still says it holds speech.
	pub fn rotate(&mut self, now: Timestamp, speaking_ms: u64) -> Finished {
		self.spoke(speaking_ms);
		let ended = self
			.started
			.checked_add(SignedDuration::from_millis(
				i64::try_from(self.buffered_ms()).unwrap_or(i64::MAX),
			))
			.unwrap_or(now);
		let finished = Finished {
			started: self.started,
			ended,
			speech_ms: self.speech_ms,
			speech_span: self.speech_span.take(),
			peak_dbfs: self.peak_dbfs,
		};
		self.started = now;
		self.samples = 0;
		self.speech_ms = 0;
		self.peak_dbfs = -120.0;
		finished
	}
}

/// What the daemon can ask a running `rewind` source to do.
#[derive(Debug)]
pub enum Command {
	/// Close the chunk each track is still filling, so a saved range can
	/// include "just now", then report back on `ack`.
	CloseAll {
		/// Signalled once the closed chunks are stored.
		ack: mpsc::SyncSender<()>,
	},
}

static CONTROL: OnceLock<std::sync::Mutex<Option<Sender<Command>>>> = OnceLock::new();

fn control() -> &'static std::sync::Mutex<Option<Sender<Command>>> {
	CONTROL.get_or_init(|| std::sync::Mutex::new(None))
}

/// Claim the control slot while the source runs. Only one source runs at a
/// time; a second registration is refused so the slot never points at a
/// stopped thread.
#[cfg_attr(not(capture), allow(dead_code))]
pub(crate) fn take_control(sender: Sender<Command>) -> bool {
	let mut slot = control()
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	if slot.is_some() {
		return false;
	}
	*slot = Some(sender);
	true
}

/// Release the control slot.
#[cfg_attr(not(capture), allow(dead_code))]
pub(crate) fn release_control() {
	let mut slot = control()
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner);
	*slot = None;
}
/// Ask the running `rewind` source to close the chunks it is still filling,
/// waiting up to `timeout` for them to be stored. Returns whether a source
/// was running and answered in time. With no source running (paused, or
/// `--no-capture`), the answer is `false` and the caller makes do with the
/// chunks already stored.
pub fn close_current_chunks(timeout: Duration) -> bool {
	let request = {
		let slot = control()
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		match &*slot {
			Some(sender) => sender.clone(),
			None => return false,
		}
	};
	let (ack, done) = mpsc::sync_channel(1);
	if request.send(Command::CloseAll { ack }).is_err() {
		return false;
	}
	done.recv_timeout(timeout).is_ok()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn at(seconds: i64) -> Timestamp {
		Timestamp::UNIX_EPOCH
			+ SignedDuration::from_hours(500_000)
			+ SignedDuration::from_secs(seconds)
	}

	#[test]
	fn silence_pegs_the_floor_and_full_scale_is_zero_db() {
		assert!(peak_dbfs(&[0; 480]) < -100.0);
		assert!(peak_dbfs(&[i16::MAX; 480]).abs() < 0.01);
		// -6 dBFS is half of full scale.
		assert!((peak_dbfs(&[i16::MAX / 2; 480]) + 6.02).abs() < 0.01);
	}

	/// Seconds of silence, or of a tone the detector takes for speech.
	fn sound(seconds: usize, loud: bool) -> Vec<i16> {
		(0..16_000 * seconds)
			.map(|i| {
				match (loud, i % 40 < 20) {
					(false, _) => 0,
					(true, true) => 8000,
					(true, false) => -8000,
				}
			})
			.collect()
	}

	fn vad() -> Vad {
		Vad::new(crate::vad::VadSettings::from_config(
			&crate::AudioConfig::default(),
		))
	}

	/// Feed a second at a time, as a device would in smaller runs.
	fn hear(chunking: &mut Chunking, vad: &mut Vad, samples: &[i16]) {
		for run in samples.chunks(1600) {
			chunking.hear(run, vad);
		}
	}

	#[test]
	fn chunks_rotate_on_the_clock() {
		let chunking = Chunking::new(at(0), 60, 16_000);
		assert!(!chunking.due(at(59), false));
		assert!(chunking.due(at(60), false));
	}

	#[test]
	fn a_full_chunk_waits_for_a_pause_but_not_forever() {
		let chunking = Chunking::new(at(0), 60, 16_000);
		assert!(!chunking.due(at(60), true));
		assert!(!chunking.due(at(74), true));
		assert!(chunking.due(at(75), true));
	}

	#[test]
	fn a_chunk_ends_at_its_encoded_audio_not_the_wall_clock() {
		let (mut chunking, mut vad) = (Chunking::new(at(0), 60, 16_000), vad());
		// 45 s of audio, then the clock runs on and the chunk closes late.
		hear(&mut chunking, &mut vad, &sound(20, false));
		hear(&mut chunking, &mut vad, &sound(5, true));
		hear(&mut chunking, &mut vad, &sound(20, false));
		assert!(chunking.due(at(61), false));
		let finished = chunking.rotate(at(61), vad.speaking_ms());
		assert_eq!(finished.started, at(0));
		assert_eq!(finished.ended, at(45));
		assert!(
			(5_000..7_000).contains(&finished.speech_ms),
			"{}",
			finished.speech_ms
		);
		let (from, to) = finished.speech_span.unwrap();
		assert!((19_000..=20_000).contains(&from), "{from}");
		assert!((25_000..27_000).contains(&to), "{to}");
		assert!((finished.peak_dbfs + 12.2).abs() < 0.1);
		// The next chunk starts now, not at the crooked end.
		assert!(!chunking.due(at(61), false));
		assert!(chunking.due(at(121), false));
	}

	#[test]
	fn an_empty_chunk_closes_immediately_at_its_start() {
		let mut chunking = Chunking::new(at(0), 60, 16_000);
		let finished = chunking.rotate(at(60), 0);
		assert_eq!(finished.ended, at(0));
		assert_eq!(finished.speech_ms, 0);
		assert_eq!(finished.speech_span, None);
	}

	#[test]
	fn speech_cut_by_a_chunk_counts_on_both_sides() {
		let (mut chunking, mut vad) = (Chunking::new(at(0), 60, 16_000), vad());
		hear(&mut chunking, &mut vad, &sound(8, false));
		hear(&mut chunking, &mut vad, &sound(2, true));
		assert!(vad.speaking_ms() >= 2_000);
		let first = chunking.rotate(at(10), vad.speaking_ms());
		assert!(first.speech_ms >= 2_000, "{}", first.speech_ms);
		assert_eq!(first.speech_span.unwrap().1, 10_000);

		// The rest of the sentence belongs to the chunk it was heard in, and
		// never to more of it than there is.
		hear(&mut chunking, &mut vad, &sound(1, true));
		hear(&mut chunking, &mut vad, &sound(3, false));
		assert_eq!(vad.speaking_ms(), 0);
		let second = chunking.rotate(at(14), vad.speaking_ms());
		assert_eq!(second.speech_span.unwrap().0, 0);
		assert!(
			(1_000..3_000).contains(&second.speech_ms),
			"{}",
			second.speech_ms
		);

		hear(&mut chunking, &mut vad, &sound(5, false));
		let quiet = chunking.rotate(at(19), vad.speaking_ms());
		assert_eq!((quiet.speech_ms, quiet.speech_span), (0, None));
	}
}
