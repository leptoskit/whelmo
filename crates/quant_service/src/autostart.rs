//! Open Quant at login, through `leptoskit_plugin_autostart`.
//!
//! The plugin validates and writes a per-user login entry for this app's own
//! executable. The window only toggles it; it never chooses the command, and
//! nothing runs at launch unless the owner turns it on.

use leptoskit_plugin_autostart::Autostart;

/// The app's identity for the login entry: its bundle identifier.
///
/// The capture daemon deliberately uses a different `LaunchAgent` label
/// (`dev.leptoskit.quant.daemon` in `quant_cli`) so toggling this switch never
/// overwrites or removes the daemon's entry.
const IDENTITY: &str = "dev.leptoskit.quant";

/// Start in the menu bar or the tray, without the window.
pub const BACKGROUND: &str = "--background";

/// A login registration for this app, when it can be built.
///
/// `Autostart::new` validates the identity and that the current executable is
/// a real file; it registers nothing yet.
fn manager(arguments: Vec<String>) -> Option<Autostart> {
	let executable = std::env::current_exe().ok()?;
	Autostart::new(IDENTITY.to_owned(), &executable, arguments).ok()
}

/// The registration this version writes.
fn current() -> Option<Autostart> {
	manager(vec![BACKGROUND.to_owned()])
}

/// Rewrite the entry of a version that opened without [`BACKGROUND`], which
/// would now open the window at every login. The entry is only a file or a
/// registry value, so this never stops an app that it started.
pub fn renew() {
	let (Some(current), Some(earlier)) = (current(), manager(Vec::new())) else {
		return;
	};
	if !matches!(earlier.is_registered(), Ok(true)) {
		return;
	}
	if let Err(error) = earlier.disable().and_then(|()| current.enable()) {
		eprintln!("quant: open at login: {error}");
		// Opening with the window is better than not opening at all.
		let _ = earlier.enable();
	}
}

/// Whether Quant opens at login, when the system can say. `None` on
/// platforms without login registration, or when the entry can't be read.
pub fn is_registered() -> Option<bool> {
	current()?.is_registered().ok()
}

/// Register opening at login, or stop. Returns the state afterwards.
pub fn set_registered(enabled: bool) -> Option<bool> {
	let manager = current()?;
	let result = if enabled {
		manager.enable()
	} else {
		manager.disable()
	};
	if let Err(error) = result {
		eprintln!("quant: open at login: {error}");
	}
	is_registered()
}
