//! Transcribe one `.m4a` the way the daemon does: on a background thread, in
//! a process with no main run loop. Prints how long it took and what was
//! said.
//!
//! ```sh
//! say -o /tmp/clip.m4a "We agreed to ship on Friday."
//! cargo run -p quant_capture_macos --example transcribe_file -- /tmp/clip.m4a
//! ```
//!
//! Pass a Whisper model as a second argument to use it instead of Apple
//! Speech.

fn main() -> Result<(), String> {
	let mut args = std::env::args_os().skip(1);
	let clip = args.next().ok_or("name an .m4a file")?;
	let settings = quant_capture_macos::Transcribe {
		whisper_model: args.next().map(Into::into),
		language: None,
	};
	let bytes = std::fs::read(&clip).map_err(|error| error.to_string())?;
	quant_capture_macos::transcriber_ready(&settings)?;
	let started = std::time::Instant::now();
	let said =
		std::thread::spawn(move || quant_capture_macos::transcribe(&bytes, &settings)).join();
	let said = said.map_err(|_| "the recognizer panicked")??;
	println!("{:.1} s: {said:?}", started.elapsed().as_secs_f32());
	Ok(())
}
