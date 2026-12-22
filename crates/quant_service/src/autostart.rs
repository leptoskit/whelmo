//! Open Quant at login, through `leptoskit_plugin_autostart`.
//!
//! The plugin validates and writes a per-user login entry for this app's own
//! executable. The window only toggles it; it never chooses the command, and
//! nothing runs at launch unless the owner turns it on.

use leptoskit_plugin_autostart::Autostart;
use leptoskit_plugin_autostart::Error;

/// The app's identity for the login entry: its bundle identifier.
///
/// The capture daemon deliberately uses a different `LaunchAgent` label
/// (`dev.leptoskit.quant.daemon` in `quant_cli`) so toggling this switch never
/// overwrites or removes the daemon's entry.
const IDENTITY: &str = "dev.leptoskit.quant";

/// Start in the tray, without the window. The Mac's app always does.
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
	manager(if cfg!(target_os = "macos") {
		Vec::new()
	} else {
		vec![BACKGROUND.to_owned()]
	})
}

/// The one written before there was a tray icon, which opens the window at
/// login. It counts as registered until the switch is next used.
fn earlier() -> Option<Autostart> {
	(!cfg!(target_os = "macos"))
		.then(|| manager(Vec::new()))
		.flatten()
}

/// Whether Quant opens at login, when the system can say. `None` on
/// platforms without login registration, or when the entry can't be read.
pub fn is_registered() -> Option<bool> {
	match current()?.is_registered() {
		Err(Error::Conflict) => earlier()?.is_registered().ok(),
		registered => registered.ok(),
	}
}

/// Register opening at login, or stop. Returns the state afterwards.
pub fn set_registered(enabled: bool) -> Option<bool> {
	let manager = current()?;
	if let Some(earlier) = earlier()
		&& matches!(earlier.is_registered(), Ok(true))
		&& let Err(error) = earlier.disable()
	{
		eprintln!("quant: open at login: {error}");
	}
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
