//! `whelmo capture`: settings and permissions for capture on this machine.

use anyhow::Context;
use anyhow::Result;
use clap::Subcommand;
use clap::ValueEnum;
use quant_api::PauseRequest;
use quant_core::Listening;
use serde_json::Value;
use serde_json::json;

use crate::Ctx;
use crate::print;

/// `whelmo capture` actions. Changing or reading vault settings needs the
/// passphrase.
#[derive(Subcommand)]
pub enum CaptureAction {
	/// Show the capture settings.
	Show,
	/// Change what is captured. Running sources restart with the new
	/// settings.
	Set {
		/// Screenshots with on-device text recognition.
		#[arg(long, value_enum)]
		screen: Option<Toggle>,
		/// Focused app and window spans, lock and sleep transitions.
		#[arg(long, value_enum)]
		apps: Option<Toggle>,
		/// Key, click, and scroll counts (never content).
		#[arg(long, value_enum)]
		input: Option<Toggle>,
		/// The older speech source, separate from `whelmo capture listen`,
		/// which replaces it.
		#[arg(long, value_enum)]
		audio: Option<Toggle>,
		/// Keep screenshots, not just their text.
		#[arg(long, value_enum)]
		images: Option<Toggle>,
		/// Keep audio clips, not just transcripts.
		#[arg(long, value_enum)]
		clips: Option<Toggle>,
		/// Text recognition effort.
		#[arg(long, value_enum)]
		ocr: Option<Ocr>,
		/// Seconds between screenshots.
		#[arg(long)]
		interval: Option<u64>,
		/// Never capture this app (a bundle id such as
		/// `com.1password.1password`).
		#[arg(long = "exclude-app")]
		exclude: Vec<String>,
		/// Stop excluding this app.
		#[arg(long = "include-app")]
		include: Vec<String>,
		/// A ggml Whisper model for transcripts: on a Mac, in a build with
		/// the `whisper` feature; on Linux, run by whisper.cpp's
		/// `whisper-cli`.
		#[arg(long)]
		whisper_model: Option<std::path::PathBuf>,
	},
	/// Choose how much of what this computer hears is kept, or show the
	/// choice.
	Listen {
		/// How much to keep. Leave it out to see the current choice.
		#[arg(value_enum)]
		mode: Option<Mode>,
		/// With `everything`: delete sound after this many days. 0 keeps it
		/// until you delete it. Applies to what is heard from now on.
		#[arg(long)]
		keep_days: Option<u32>,
	},
	/// Stop capturing until resumed, or for a while.
	Pause {
		/// Resume by itself after this many minutes.
		#[arg(long)]
		minutes: Option<u32>,
	},
	/// Resume capturing.
	Resume,
	/// Ask macOS for on-device Speech Recognition permission.
	///
	/// Apple Speech is used for saved clips, uploaded ambient audio, and the
	/// `words` and `everything` listening modes.
	/// Run this in a terminal in your Mac login session using the same
	/// installed whelmo executable as the daemon. macOS prompts if it has no
	/// decision yet. It then transcribes a sentence made by the Mac's own
	/// voice, to show that it works. This action needs no vault or daemon
	/// connection and records no audio.
	AuthorizeSpeech,
}

/// How much of what it hears whelmo keeps.
#[derive(Clone, Copy, ValueEnum)]
pub enum Mode {
	/// Never listen. Calls are noticed, but not recorded.
	Off,
	/// Listen only during calls, and save each one.
	Calls,
	/// Always listen, and keep nothing unless a moment is saved.
	Rewind,
	/// Always listen and write down what is said; the sound is deleted
	/// about two hours later.
	Words,
	/// Always listen, keep the sound, and write down what is said.
	Everything,
}

impl From<Mode> for Listening {
	fn from(mode: Mode) -> Self {
		match mode {
			Mode::Off => Self::Off,
			Mode::Calls => Self::Calls,
			Mode::Rewind => Self::Rewind,
			Mode::Words => Self::Words,
			Mode::Everything => Self::Everything,
		}
	}
}

/// On or off.
#[derive(Clone, Copy, ValueEnum)]
pub enum Toggle {
	/// Enable.
	On,
	/// Disable.
	Off,
}

impl Toggle {
	fn value(self) -> Value {
		Value::Bool(matches!(self, Self::On))
	}
}

/// Text recognition effort.
#[derive(Clone, Copy, ValueEnum)]
pub enum Ocr {
	/// Quicker and lighter.
	Fast,
	/// About four times the CPU; better on small or low-contrast text.
	Accurate,
}

/// Run a `whelmo capture` action.
pub async fn run(cx: &Ctx, action: CaptureAction) -> Result<()> {
	match action {
		CaptureAction::Show => {
			let owner = cx.owner().await?;
			let config = owner.capture_config().await?;
			println!("{}", serde_json::to_string_pretty(&config)?);
		}
		CaptureAction::Set {
			screen,
			apps,
			input,
			audio,
			images,
			clips,
			ocr,
			interval,
			exclude,
			include,
			whisper_model,
		} => {
			let owner = cx.owner().await?;
			let mut config = owner.capture_config().await?;
			let mut put = |section: &str, key: &str, value: Value| -> Result<()> {
				config[section]
					.as_object_mut()
					.context("unexpected settings shape")?
					.insert(key.to_owned(), value);
				Ok(())
			};
			for (section, toggle) in [
				("screen", screen),
				("apps", apps),
				("input", input),
				("audio", audio),
			] {
				if let Some(toggle) = toggle {
					put(section, "enabled", toggle.value())?;
				}
			}
			if let Some(images) = images {
				put("screen", "store_images", images.value())?;
			}
			if let Some(clips) = clips {
				put("audio", "store_audio", clips.value())?;
			}
			if let Some(ocr) = ocr {
				let level = match ocr {
					Ocr::Fast => "fast",
					Ocr::Accurate => "accurate",
				};
				put("screen", "ocr_level", json!(level))?;
			}
			if let Some(interval) = interval {
				put("screen", "interval_secs", json!(interval.max(1)))?;
			}
			if let Some(model) = whisper_model {
				put("audio", "whisper_model", json!(model))?;
			}
			if !exclude.is_empty() || !include.is_empty() {
				let ids = config["screen"]["excluded_bundle_ids"]
					.as_array_mut()
					.context("unexpected settings shape")?;
				ids.retain(|id| !include.iter().any(|i| id == i.as_str()));
				for id in exclude {
					if !ids.iter().any(|existing| existing == id.as_str()) {
						ids.push(json!(id));
					}
				}
			}
			let config = owner.set_capture_config(&config).await?;
			println!("{}", serde_json::to_string_pretty(&config)?);
		}
		CaptureAction::Listen { mode, keep_days } => listen(cx, mode, keep_days).await?,
		CaptureAction::Pause { minutes } => {
			let owner = cx.owner().await?;
			let status = owner
				.pause_capture(&PauseRequest {
					paused: true,
					minutes,
				})
				.await?;
			cx.show(&status, print::status);
		}
		CaptureAction::Resume => {
			let owner = cx.owner().await?;
			let status = owner
				.pause_capture(&PauseRequest {
					paused: false,
					minutes: None,
				})
				.await?;
			cx.show(&status, print::status);
		}
		CaptureAction::AuthorizeSpeech => authorize_speech()?,
	}
	Ok(())
}

/// Change or show the listening mode, then say what it means, and what still
/// stops it from writing things down.
async fn listen(cx: &Ctx, mode: Option<Mode>, keep_days: Option<u32>) -> Result<()> {
	let owner = cx.owner().await?;
	let mut config = owner.capture_config().await?;
	if mode.is_some() || keep_days.is_some() {
		if let Some(mode) = mode {
			Listening::from(mode).write(&mut config);
		}
		if let Some(days) = keep_days {
			config["rewind"]["keep_days"] = json!((days > 0).then_some(days));
		}
		config = owner.set_capture_config(&config).await?;
	}
	println!("{}", describe(&config));
	let status = owner.status().await?;
	if let Some(words) = status
		.capture
		.iter()
		.find(|source| source.source == "words" && !source.running)
	{
		println!(
			"Nothing is being written down yet: {}.",
			words.detail.as_deref().unwrap_or("no reason given")
		);
	}
	Ok(())
}

/// The listening mode in stored settings, in a sentence.
fn describe(config: &Value) -> String {
	match Listening::read(config) {
		Listening::Off => "Off: whelmo doesn't listen.".to_owned(),
		Listening::Calls => "Calls: whelmo listens only during calls, and saves them.".to_owned(),
		Listening::Rewind => {
			format!(
				"Rewind: whelmo always listens and keeps nothing unless you save it. Sound \
				 deletes itself after {} hours.",
				config["rewind"]["hours"].as_u64().unwrap_or(24)
			)
		}
		Listening::Words => {
			format!(
				"Words: whelmo always listens and writes down what is said. Sound is deleted \
				 after about {} hours.",
				config["rewind"]["words_sound_hours"].as_u64().unwrap_or(2)
			)
		}
		Listening::Everything => {
			let until = config["rewind"]["keep_days"].as_u64().map_or_else(
				|| "until you delete it".to_owned(),
				|days| format!("for {days} days"),
			);
			format!(
				"Everything: whelmo always listens, writes down what is said, and keeps the sound \
				 {until}."
			)
		}
	}
}

#[cfg(target_os = "macos")]
fn authorize_speech() -> Result<()> {
	use std::io::IsTerminal;

	anyhow::ensure!(
		std::io::stdin().is_terminal(),
		"Run `whelmo capture authorize-speech` in a terminal in your Mac login session"
	);
	quant_capture_macos::authorize_speech().map_err(anyhow::Error::msg)?;
	println!("macOS reports Speech Recognition is authorized for this invocation.");
	println!("Trying it on a sentence made by this Mac's own voice…");
	let heard = quant_capture_macos::rehearse_speech()
		.map_err(anyhow::Error::msg)
		.context("macOS allows it, but no transcript came back")?;
	println!("It works. whelmo wrote down: \"{heard}\"");
	Ok(())
}

#[cfg(not(target_os = "macos"))]
fn authorize_speech() -> Result<()> {
	anyhow::bail!("Speech Recognition authorization is only available on macOS")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_listening_mode_is_described_by_its_own_name() {
		for mode in Mode::value_variants() {
			let mut config = json!({});
			Listening::from(*mode).write(&mut config);
			let name = mode.to_possible_value().unwrap().get_name().to_owned();
			let said = describe(&config).to_lowercase();
			assert!(said.starts_with(&format!("{name}: ")), "{said}");
		}
		let mut config = json!({ "rewind": { "keep_days": 30 } });
		Listening::Everything.write(&mut config);
		assert!(describe(&config).ends_with("for 30 days."));
	}
}
