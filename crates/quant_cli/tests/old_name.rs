//! `quant` runs `whelmo`, so setups made before the rename keep working.

use std::path::Path;
use std::process::Command;
use std::process::Output;
use std::sync::Mutex;

/// Held while a program is copied or run. A program started during the copy
/// would inherit the file open for writing, and Linux refuses to run a file
/// that is.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn run(program: &Path, args: &[&str]) -> Output {
	let _turn = ONE_AT_A_TIME.lock().unwrap();
	Command::new(program).args(args).output().unwrap()
}

#[test]
fn the_old_name_answers_as_whelmo() {
	let old = run(Path::new(env!("CARGO_BIN_EXE_quant")), &["--version"]);
	let new = run(Path::new(env!("CARGO_BIN_EXE_whelmo")), &["--version"]);
	assert!(old.status.success(), "{old:?}");
	assert_eq!(old.stdout, new.stdout);
	assert_eq!(
		String::from_utf8(old.stdout).unwrap().trim(),
		concat!("whelmo ", env!("CARGO_PKG_VERSION"))
	);
}

#[test]
fn the_old_name_passes_arguments_and_the_exit_code_through() {
	let args = ["no-such-command", "with space"];
	let old = run(Path::new(env!("CARGO_BIN_EXE_quant")), &args);
	let new = run(Path::new(env!("CARGO_BIN_EXE_whelmo")), &args);
	assert_eq!(new.status.code(), Some(2));
	assert_eq!(old.status.code(), new.status.code());
	assert_eq!(old.stderr, new.stderr);
}

/// A link to the old name elsewhere still finds `whelmo` where it is
/// installed.
#[cfg(unix)]
#[test]
fn a_link_to_the_old_name_works() {
	let dir = tempfile::tempdir().unwrap();
	let link = dir.path().join("quant");
	std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_quant"), &link).unwrap();
	let output = run(&link, &["--version"]);
	assert!(output.status.success(), "{output:?}");
	assert!(output.stdout.starts_with(b"whelmo "));
}

/// Without `whelmo` beside it, the old name says what is wrong.
#[test]
fn the_old_name_alone_says_what_is_missing() {
	let dir = tempfile::tempdir().unwrap();
	let alone = dir
		.path()
		.join(format!("quant{}", std::env::consts::EXE_SUFFIX));
	{
		let _turn = ONE_AT_A_TIME.lock().unwrap();
		std::fs::copy(env!("CARGO_BIN_EXE_quant"), &alone).unwrap();
	}
	let output = run(&alone, &["--version"]);
	assert!(!output.status.success());
	let stderr = String::from_utf8(output.stderr).unwrap();
	assert!(stderr.contains("quant is now called whelmo"), "{stderr}");
}
