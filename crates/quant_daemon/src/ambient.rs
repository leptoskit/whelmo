//! One low-priority recognition job at a time: segments phones upload, and
//! this computer's own sound in the listening modes that write it down. Work
//! lives in the encrypted database, so restarting the daemon never loses any.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use quant_store::StoreError;

use crate::State;
use crate::listening;

/// Start continuous transcription of `audio.ambient` segments and of the
/// `audio.buffer` chunks [`crate::listening`] queues.
/// Recognition is local, sequential, and separate from API request handling.
pub fn spawn(state: Arc<State>) -> tokio::task::JoinHandle<()> {
	tokio::spawn(async move {
		loop {
			let working = Arc::clone(&state);
			let result = tokio::task::spawn_blocking(move || {
				quant_capture_macos::lower_priority();
				tick(&working)
			})
			.await;
			match result {
				Ok(Ok(true)) => continue,
				Ok(Ok(false)) => {}
				Ok(Err(error)) => tracing::warn!(%error, "ambient transcription queue failed"),
				Err(error) => tracing::warn!(%error, "ambient transcription worker failed"),
			}
			// Uploads and retries are looked for; this machine's own sound
			// says when it is there.
			let _ = tokio::time::timeout(Duration::from_secs(10), state.heard.notified()).await;
		}
	})
}

fn tick(state: &State) -> Result<bool, StoreError> {
	let now = Timestamp::now();
	let config = crate::capture::config(state)?;
	let settings = quant_capture_macos::Transcribe {
		whisper_model: config.audio.whisper_model.clone(),
		language: config.audio.language.clone(),
	};
	let ready = quant_capture_macos::transcriber_ready(&settings);
	let missing = ready.as_ref().err().map(String::as_str);
	let Some(record) = state.vault.store.pending_ambient_audio(now)? else {
		listening::report(state, &config, missing, now)?;
		return Ok(false);
	};
	let Some(media) = record.media.clone() else {
		return Ok(false);
	};
	let bytes = match state.vault.get_media(&media.hash) {
		Ok(bytes) => bytes,
		Err(error) => {
			state.vault.store.retry_ambient_audio(
				record.id,
				&error.to_string(),
				now,
				matches!(error, StoreError::NotFound),
			)?;
			return Ok(true);
		}
	};
	if missing.is_some() && record.stream.as_str() == "audio.buffer" {
		// Nothing can be written down until the owner sorts this out, and
		// that is no reason to put any one recording off for longer.
		listening::report(state, &config, missing, now)?;
		return Ok(false);
	}
	match quant_capture_macos::transcribe(&bytes, &settings) {
		Ok(text) => {
			let store = &state.vault.store;
			if listening::echoes(state, &record, &text)? {
				store.skip_ambient_audio(record.id, "same as computer audio", Timestamp::now())?;
			} else {
				store.finish_ambient_audio(record.id, &text, Timestamp::now())?;
			}
			listening::written(state, &config, &record, &media)?;
			listening::report(state, &config, None, now)?;
		}
		Err(reason) => {
			// The reason stays in the encrypted queue; logs do not need details
			// returned by a recognizer handling private audio.
			state
				.vault
				.store
				.retry_ambient_audio(record.id, &reason, Timestamp::now(), false)?;
			listening::report(state, &config, Some(&reason), now)?;
		}
	}
	Ok(true)
}
