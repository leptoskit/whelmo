//! Running this machine's capture sources inside the daemon.
//!
//! The settings live in the vault under `capture.config`, so only an owner
//! session can change what is recorded or what is excluded. Pausing is an
//! owner action too: an agent that could stop capture could hide what it
//! does.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::time::Duration;
use std::time::Instant;

use jiff::Timestamp;
use quant_api::Paused;
use quant_capture_macos::CaptureConfig;
use quant_capture_macos::CaptureHandle;
#[cfg(target_os = "macos")]
pub use quant_capture_macos::run_ocr_worker_if_requested;
use quant_core::DeviceId;
use quant_core::StreamId;
use quant_store::StoreError;

use crate::State;

const CONFIG: &str = "capture.config";
const DEVICE: &str = "capture.device";
const JOURNAL_PAUSE: &str = "capture.journal_pause";
const JOURNAL_GUARD: Duration = Duration::from_secs(20);

/// Whether capture runs, and the handle of the running sources.
#[derive(Debug, Default)]
pub struct Control {
	inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
	/// Capture was started for this daemon (not `--no-capture`).
	enabled: bool,
	handle: Option<CaptureHandle>,
	/// Paused by the owner.
	paused: Option<Paused>,
	/// A visible journal renews this short guard. Losing the page releases
	/// the guard but never starts recording by itself.
	journal_until: Option<Instant>,
}

impl Control {
	/// A daemon restart must not switch the microphone or screen back on
	/// over an open editor. Ordinary pauses keep their existing semantics.
	pub(crate) fn load(store: &quant_store::Store) -> Result<Self, StoreError> {
		let control = Self::default();
		if store.meta(JOURNAL_PAUSE)?.is_some() {
			let mut inner = control.lock();
			inner.paused = Some(Paused::UntilResumed);
			inner.journal_until = Some(Instant::now() + JOURNAL_GUARD);
		}
		Ok(control)
	}

	fn lock(&self) -> MutexGuard<'_, Inner> {
		self.inner
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
	}

	/// Whether the owner paused capture.
	pub fn paused(&self) -> Option<Paused> {
		self.lock().paused
	}
}

/// The stored settings, or the defaults.
pub fn config(state: &State) -> Result<CaptureConfig, StoreError> {
	Ok(state
		.vault
		.store
		.meta(CONFIG)?
		.and_then(|json| serde_json::from_str(&json).ok())
		.unwrap_or_default())
}

/// Store new settings, restarting the sources if they are running.
pub fn set_config(state: &Arc<State>, config: &CaptureConfig) -> Result<(), StoreError> {
	let json = serde_json::to_string(config).expect("capture settings serialize");
	state.vault.store.set_meta(CONFIG, &json)?;
	state.set_media_retention(
		&StreamId::new("audio.buffer").expect("built-in stream"),
		Some(config.rewind.hours),
	);
	crate::listening::report(state, config, None, Timestamp::now())?;
	let mut inner = state.capture_control.lock();
	if inner.handle.is_some() {
		restart(state, &mut inner)?;
	}
	Ok(())
}

/// This machine's device id, made once and kept in the vault.
pub fn device(state: &State) -> Result<DeviceId, StoreError> {
	let store = &state.vault.store;
	if let Some(id) = store.meta(DEVICE)?.and_then(|v| v.parse().ok()) {
		return Ok(id);
	}
	let id = DeviceId::new();
	store.set_meta(DEVICE, &id.to_string())?;
	Ok(id)
}

/// Start capturing on this machine.
pub fn start(state: &Arc<State>) -> Result<(), StoreError> {
	let mut inner = state.capture_control.lock();
	inner.enabled = true;
	if inner.paused.is_none() {
		restart(state, &mut inner)?;
	}
	Ok(())
}

/// Stop the sources and wait for them to flush. Called at shutdown; the
/// sources hold the state, so they must be stopped before it can drop.
pub fn stop(state: &State) {
	let mut inner = state.capture_control.lock();
	inner.enabled = false;
	if let Some(handle) = inner.handle.take() {
		handle.stop();
	}
}

/// Pause capture, for `until` or until resumed.
pub fn pause(state: &State, until: Option<Timestamp>) {
	// Serialize with resume so the old sources and their worker have
	// exited before a second capture session can start.
	pause_locked(state, &mut state.capture_control.lock(), until);
}

fn pause_locked(state: &State, inner: &mut Inner, until: Option<Timestamp>) {
	inner.paused = Some(until.map_or(Paused::UntilResumed, Paused::Until));
	if let Some(handle) = inner.handle.take() {
		handle.stop();
	}
	for &source in quant_capture_macos::SOURCES {
		quant_core::Sink::status(state, source, false, Some("paused".to_owned()));
	}
}

/// Keep another owner surface from resuming over private text or playback.
#[cfg(unix)]
pub(crate) fn protect_journal(state: &State, opening: bool) -> Result<(), StoreError> {
	let mut inner = state.capture_control.lock();
	if opening {
		state.vault.store.set_meta(JOURNAL_PAUSE, "1")?;
		pause_locked(state, &mut inner, None);
	} else if inner.journal_until.is_none()
		|| inner.handle.is_some()
		|| !matches!(inner.paused, Some(Paused::UntilResumed))
	{
		return Err(StoreError::Invalid(
			"pause capture before opening the journal".into(),
		));
	}
	inner.journal_until = Some(Instant::now() + JOURNAL_GUARD);
	Ok(())
}

/// Resume after a pause.
pub fn resume(state: &Arc<State>) -> Result<(), StoreError> {
	let mut inner = state.capture_control.lock();
	if inner
		.journal_until
		.is_some_and(|until| until > Instant::now())
	{
		return Err(StoreError::Invalid(
			"close the journal and wait 20 seconds before resuming".into(),
		));
	}
	if inner.journal_until.is_some() {
		state.vault.store.remove_meta(JOURNAL_PAUSE)?;
		inner.journal_until = None;
	}
	inner.paused = None;
	if inner.enabled && inner.handle.is_none() {
		restart(state, &mut inner)?;
	}
	Ok(())
}

/// End a timed pause once it is over.
pub fn tick(state: &Arc<State>, now: Timestamp) -> Result<(), StoreError> {
	let over = matches!(state.capture_control.paused(), Some(Paused::Until(until)) if until <= now);
	if over { resume(state) } else { Ok(()) }
}

fn restart(state: &Arc<State>, inner: &mut Inner) -> Result<(), StoreError> {
	if let Some(handle) = inner.handle.take() {
		handle.stop();
	}
	let config = config(state)?;
	let device = device(state)?;
	state
		.vault
		.store
		.touch_device(device, &host_name(), std::env::consts::OS)?;
	let sink: Arc<dyn quant_core::Sink> = Arc::new(crate::calls::CaptureSink(Arc::clone(state)));
	inner.handle = Some(quant_capture_macos::spawn(config, sink, device));
	Ok(())
}

fn host_name() -> String {
	std::process::Command::new("hostname")
		.output()
		.ok()
		.and_then(|out| String::from_utf8(out.stdout).ok())
		.map(|name| name.trim().to_owned())
		.filter(|name| !name.is_empty())
		.unwrap_or_else(|| "this machine".to_owned())
}

#[cfg(all(test, unix))]
mod tests {
	use quant_crypto::KdfParams;
	use quant_store::Vault;
	use quant_store::VaultPaths;

	use super::*;

	#[test]
	fn journal_pause_survives_restart_until_explicit_resume() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path().join("vault"));
		let vault =
			Vault::create(paths, "synthetic test password", KdfParams::INSECURE_FAST).unwrap();
		let state = State::new(vault).unwrap();
		protect_journal(&state, true).unwrap();
		let restarted = Arc::new(State::new(state.vault).unwrap());
		assert_eq!(
			restarted.capture_control.paused(),
			Some(Paused::UntilResumed)
		);
		assert!(resume(&restarted).is_err());
		restarted.capture_control.lock().journal_until = Some(Instant::now());
		tick(&restarted, Timestamp::now()).unwrap();
		assert_eq!(
			restarted.capture_control.paused(),
			Some(Paused::UntilResumed)
		);
		resume(&restarted).unwrap();
		assert!(
			Control::load(&restarted.vault.store)
				.unwrap()
				.paused()
				.is_none()
		);
		assert!(protect_journal(&restarted, false).is_err());
	}
}
