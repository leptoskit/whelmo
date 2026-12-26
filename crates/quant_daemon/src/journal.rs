//! Unix-only owner endpoint. Never route a recording through the shared
//! transcript queue, or write a suggested transcript behind the editor's back.

use std::sync::Arc;

use axum::Json;
use axum::extract::State as AxumState;
use axum::extract::rejection::JsonRejection;
use jiff::Timestamp;
use quant_api::journal::Reply;
use quant_api::journal::Request;

use crate::State;
use crate::authn::Owner;
use crate::capture;
use crate::error::ApiResult;
use crate::error::Error;
use crate::owner::owner_audit;

fn authorized(state: &State, owner: &Owner) -> ApiResult<()> {
	state
		.owner()
		.check(&owner.token, Timestamp::now())
		.ok_or_else(|| Error::Unauthenticated("owner session expired".into()))?;
	Ok(())
}

pub(crate) async fn handle(
	AxumState(state): AxumState<Arc<State>>,
	owner: Owner,
	body: Result<Json<Request>, JsonRejection>,
) -> ApiResult<Json<Reply>> {
	let Json(request) = body.map_err(|_| Error::Invalid("invalid journal request".into()))?;
	tokio::task::spawn_blocking(move || {
		authorized(&state, &owner)?;
		let opening = matches!(request, Request::Open);
		capture::protect_journal(&state, opening)?;
		if opening {
			owner_audit(&state, "capture.pause", "", serde_json::Value::Null)?;
		}
		let store = &state.vault.store;
		let reply = match request {
			Request::Open | Request::Pulse => Reply::Done,
			Request::List { query, before } => Reply::Page(store.journal_page(&query, before)?),
			Request::Read { key } => Reply::Entry(store.journal_entry(key)?),
			Request::Save { key, draft } => Reply::Saved(store.save_journal(key, &draft)?),
			Request::Delete { key } => {
				store.delete_journal(key)?;
				Reply::Done
			}
			Request::Transcribe { key } => {
				let recording = store
					.journal_entry(key)?
					.recording
					.ok_or_else(|| Error::Invalid("no recording".into()))?;
				let config = capture::config(&state)?.audio;
				let settings = quant_capture_macos::Transcribe {
					whisper_model: config.whisper_model,
					language: config.language,
				};
				let supported = recording.mime == "audio/mp4"
					|| (cfg!(target_os = "linux") && recording.mime == "audio/webm");
				if supported && quant_capture_macos::transcriber_ready(&settings).is_ok() {
					match quant_capture_macos::transcribe(&recording.data, &settings) {
						Ok(text) if text.len() <= 64 * 1024 => Reply::Transcript(text),
						_ => Reply::Unavailable,
					}
				} else {
					Reply::Unavailable
				}
			}
		};
		authorized(&state, &owner)?;
		Ok(Json(reply))
	})
	.await
	.map_err(|_| Error::Internal("journal operation failed".into()))?
}
