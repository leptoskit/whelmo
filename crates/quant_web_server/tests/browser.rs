//! Run Playwright against the built guest, shipping gateway and a disposable
//! daemon. Chromium is the default. Set `QUANT_WEB_BROWSER=webkit` to opt in.

#![cfg(unix)]

use std::env;
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use quant_api::CaptureStatus;
use quant_crypto::KdfParams;
use quant_daemon::State;
use quant_store::Vault;
use quant_store::VaultPaths;
use tokio::io::AsyncBufReadExt;
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::process::Command;
use tokio::time::sleep;
use tokio::time::timeout;

const PASS: &str = "synthetic browser passphrase";
const RECORDS: u64 = 37;
const WAIT: Duration = Duration::from_secs(15);

#[tokio::test]
#[ignore = "requires the built web and landing targets and a Playwright browser"]
async fn owner_console_in_browser() {
	let landing =
		env::var("QUANT_LANDING_URL").expect("set QUANT_LANDING_URL to the local landing server");
	run_browser("tests/web/browser.cjs", &landing).await;
}

#[tokio::test]
#[ignore = "requires the built web target and Playwright Chromium"]
async fn journal_in_browser() {
	if env::var("QUANT_WEB_BROWSER").is_ok_and(|engine| engine != "chromium") {
		// The fake media switches below are Chromium-specific.
		return;
	}
	// Isolate the fake recognizer to this process. Chromium still records
	// real containers and the normal ffmpeg path must produce a valid WAV.
	#[cfg(target_os = "linux")]
	if env::var_os("QUANT_JOURNAL_FIXTURE").is_none() {
		use std::os::unix::fs::PermissionsExt;
		let dir = tempfile::tempdir().unwrap();
		let whisper = dir.path().join("whisper");
		std::fs::write(
			&whisper,
			r#"#!/bin/sh
set -eu
test "$(head -c 4 "$4")" = RIFF
test "$(stat -c %a "$(dirname "$4")")" = 700
while [ "$1" != "-of" ]; do shift; done
echo 'Synthetic local words' > "$2.txt"
"#,
		)
		.unwrap();
		std::fs::set_permissions(&whisper, std::fs::Permissions::from_mode(0o700)).unwrap();
		let status = Command::new(env::current_exe().unwrap())
			.args(["--exact", "journal_in_browser", "--ignored", "--nocapture"])
			.env("QUANT_WHISPER", &whisper)
			.env("QUANT_JOURNAL_FIXTURE", "1")
			.status()
			.await
			.unwrap();
		assert!(status.success());
		return;
	}
	run_browser("tests/web/journal.cjs", "").await;
}

async fn run_browser(script: &str, landing: &str) {
	let root = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../..")
		.canonicalize()
		.unwrap();
	let assets =
		env::var_os("QUANT_WEB_ASSETS").map_or_else(|| root.join("dist/web"), PathBuf::from);
	let fixture = tempfile::tempdir().unwrap();
	let paths = VaultPaths::new(fixture.path().join("vault"));
	let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
	let vault_id = vault.manifest.vault_id.clone();
	let state = Arc::new(State::new(vault).unwrap());
	if env::var_os("QUANT_JOURNAL_FIXTURE").is_some() {
		let mut config = quant_daemon::capture::config(&state).unwrap();
		let model = fixture.path().join("synthetic.bin");
		std::fs::write(&model, "synthetic").unwrap();
		config.audio.whisper_model = Some(model);
		quant_daemon::capture::set_config(&state, &config).unwrap();
	}
	state.capture.lock().unwrap().insert(
		"screen".into(),
		CaptureStatus {
			source: "screen".into(),
			running: true,
			detail: None,
			captured: RECORDS,
			last: None,
		},
	);

	let socket = paths.socket();
	paths.secure_socket_dir().unwrap();
	let daemon_socket = socket.clone();
	tokio::spawn(async move {
		quant_daemon::serve_socket(state, &daemon_socket, std::future::pending())
			.await
			.unwrap();
	});
	timeout(WAIT, async {
		while UnixStream::connect(&socket).await.is_err() {
			sleep(Duration::from_millis(10)).await;
		}
	})
	.await
	.expect("disposable daemon starts");

	let mut gateway = Command::new(env!("CARGO_BIN_EXE_quant-web"))
		.arg("--vault")
		.arg(&paths.root)
		.arg("--assets")
		.arg(&assets)
		.args(["--port", "0"])
		.stdout(Stdio::piped())
		.kill_on_drop(true)
		.spawn()
		.unwrap();
	let mut lines = BufReader::new(gateway.stdout.take().unwrap()).lines();
	let line = timeout(WAIT, lines.next_line())
		.await
		.unwrap()
		.unwrap()
		.expect("gateway starts with the product web build");
	let origin = line.strip_prefix("whelmo owner web listening on ").unwrap();

	let result = Command::new("node")
		.arg(script)
		.current_dir(root)
		.env("QUANT_WEB_URL", origin)
		.env("QUANT_LANDING_URL", landing)
		.env("QUANT_TEST_PASSPHRASE", PASS)
		.env("QUANT_TEST_VAULT_ID", vault_id)
		.env("QUANT_TEST_CAPTURED", RECORDS.to_string())
		.kill_on_drop(true)
		.status()
		.await
		.unwrap();
	assert!(result.success(), "owner console browser checks failed");
}
