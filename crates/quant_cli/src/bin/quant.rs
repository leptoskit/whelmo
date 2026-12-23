//! `quant`: the name `whelmo` had before the rename.
//!
//! Login services, agent registrations and scripts made under the old name
//! still start this. It runs the `whelmo` installed beside it with the same
//! arguments, input and output, and ends the way that ends.

use std::env;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

fn main() -> ExitCode {
	let whelmo = match beside() {
		Ok(path) => path,
		Err(error) => {
			eprintln!("quant is now called whelmo, and could not find it: {error}");
			return ExitCode::FAILURE;
		}
	};
	let mut command = Command::new(&whelmo);
	command.args(env::args_os().skip(1));
	match run(&mut command) {
		Ok(code) => code,
		Err(error) => {
			eprintln!(
				"quant is now called whelmo, and could not run {}: {error}",
				whelmo.display()
			);
			ExitCode::FAILURE
		}
	}
}

/// The `whelmo` in the directory that really holds this program, even when a
/// link elsewhere started it.
fn beside() -> io::Result<PathBuf> {
	let me = env::current_exe()?.canonicalize()?;
	Ok(me.with_file_name(format!("whelmo{}", env::consts::EXE_SUFFIX)))
}

/// Become `whelmo`: the same process, so a service manager's signals and its
/// idea of which process is the daemon stay right.
#[cfg(unix)]
fn run(command: &mut Command) -> io::Result<ExitCode> {
	use std::os::unix::process::CommandExt;

	Err(command.exec())
}

/// Windows cannot replace a process, so wait and pass the exit code on.
#[cfg(not(unix))]
fn run(command: &mut Command) -> io::Result<ExitCode> {
	let status = command.status()?;
	let code = status.code().and_then(|code| u8::try_from(code).ok());
	Ok(code.map_or(ExitCode::FAILURE, ExitCode::from))
}
