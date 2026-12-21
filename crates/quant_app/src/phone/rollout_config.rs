//! Shared by the build script and the host tests. Only an unambiguous
//! opt-out allows a phone guest to compile without the rollout API.

use std::ffi::OsStr;

fn off(value: &toml::Value) -> bool {
	value.as_table().is_some_and(|table| {
		table.len() == 1 && table.get("enabled").and_then(toml::Value::as_bool) == Some(false)
	})
}

// A misplaced override (for example under target.native) is ambiguous.
// Only the direct target.codepush table is understood.
fn no_override(value: &toml::Value) -> bool {
	match value {
		toml::Value::Table(table) => {
			!table.contains_key("codepush") && table.values().all(no_override)
		}
		toml::Value::Array(items) => items.iter().all(no_override),
		_ => true,
	}
}

fn target_off(name: &str, target: &toml::Value) -> bool {
	target.as_table().is_some_and(|table| {
		table.iter().all(|(key, value)| {
			if key == "codepush" {
				matches!(name, "ios" | "android") && off(value)
			} else {
				no_override(value)
			}
		})
	})
}

pub(crate) fn explicitly_disabled(
	source: &str,
	selected: Option<&OsStr>,
	ios: bool,
	android: bool,
) -> bool {
	let platform = match (ios, android) {
		(true, false) => "ios",
		(false, true) => "android",
		_ => return false,
	};
	let Ok(manifest) = source.parse::<toml::Table>() else {
		return false;
	};
	if !manifest.get("codepush").is_some_and(off) {
		return false;
	}
	// The SDK resolves --app-target before invoking Cargo. Only the exact
	// public target for this guest can inherit the shared opt-out.
	if let Some(name) = selected {
		return name.to_str() == Some(platform)
			&& manifest
				.get("targets")
				.and_then(|targets| targets.get(platform))
				.is_some_and(|target| {
					target.get("platform").and_then(toml::Value::as_str) == Some(platform)
						&& target_off(platform, target)
				});
	}
	// Raw Cargo has no selected target. Require every target to be off.
	let Some(targets) = manifest.get("targets") else {
		return true;
	};
	targets.as_table().is_some_and(|targets| {
		targets.iter().all(|(name, target)| {
			!matches!(
				name.as_str(),
				"ios-internal" | "android-internal" | "codepush"
			) && target_off(name, target)
		})
	})
}

#[cfg(test)]
mod tests {
	use super::OsStr;
	use super::explicitly_disabled;

	fn raw(source: &str) -> bool {
		explicitly_disabled(source, None, true, false)
	}

	const PUBLIC: &str = r#"
		[codepush]
		enabled = false
		[targets.ios]
		platform = "ios"
		[targets.android]
		platform = "android"
		[targets.android.codepush]
		enabled = false
	"#;

	#[test]
	fn only_matching_public_guests_opt_out_in_a_mixed_fleet() {
		let mixed = format!(
			r#"{PUBLIC}
			[targets.ios-internal]
			platform = "ios"
			codepush.enabled = true
			codepush.native_track.distribution = "internal"
			[targets.android-internal]
			platform = "android"
			codepush.enabled = true
			codepush.native_track.distribution = "internal"
		"#
		);
		assert!(!raw(&mixed));
		for (name, internal, ios) in [
			("ios", "ios-internal", true),
			("android", "android-internal", false),
		] {
			let public = Some(OsStr::new(name));
			assert!(explicitly_disabled(&mixed, public, ios, !ios));
			assert!(!explicitly_disabled(&mixed, public, !ios, ios));
			assert!(!explicitly_disabled(&mixed, public, true, true));
			assert!(!explicitly_disabled(
				&mixed,
				Some(OsStr::new(internal)),
				ios,
				!ios
			));
		}
	}

	#[test]
	fn an_invalid_selector_never_falls_back_to_raw_cargo() {
		assert!(raw(PUBLIC));
		for name in ["", "ios ", "IOS", "ios-internal", "unknown", "android"] {
			assert!(
				!explicitly_disabled(PUBLIC, Some(OsStr::new(name)), true, false),
				"{name}"
			);
		}
		#[cfg(unix)]
		{
			use std::os::unix::ffi::OsStrExt;

			assert!(!explicitly_disabled(
				PUBLIC,
				Some(OsStr::from_bytes(b"ios\xff")),
				true,
				false
			));
		}
	}

	#[test]
	fn public_selection_requires_a_declared_platform_and_an_unambiguous_opt_out() {
		let selected = Some(OsStr::new("ios"));
		for config in [
			"",
			"targets = []",
			"targets.ios = 'ios'",
			"targets.ios = {}",
			"targets.ios.platform = 'android'",
			"targets.ios.platform = ['ios']",
			"targets.ios.platform = 'ios'\ntargets.ios.codepush.enabled = true",
			"targets.ios.platform = 'ios'\ntargets.ios.codepush.enabled = 'false'",
			"targets.ios.platform = 'ios'\ntargets.ios.codepush = { enabled = false, extra = true \
			 }",
			"targets.ios.platform = 'ios'\ntargets.ios.native.codepush.enabled = true",
		] {
			let source = format!("codepush.enabled = false\n{config}");
			assert!(
				!explicitly_disabled(&source, selected, true, false),
				"{config}"
			);
		}
		for shared in ["", "codepush.enabled = true", "codepush.enabled = 'false'"] {
			let source = format!(
				"{shared}\ntargets.ios.platform = 'ios'\ntargets.ios.codepush.enabled = false"
			);
			assert!(
				!explicitly_disabled(&source, selected, true, false),
				"{shared}"
			);
		}
	}

	#[test]
	fn only_an_explicit_boolean_opt_out_allows_the_store_guest() {
		assert!(raw("[codepush]\nenabled = false"));
		assert!(raw("codepush = { enabled = false }\n[targets.ios]"));
		for source in [
			"",
			"# [codepush]\nenabled = false",
			"[codepush]",
			"[codepush]\nenabled = true",
			"[codepush]\nenabled = 'false'",
			"[codepush]\nenabled = false\nenabled = true",
			"[codepush]\nenabled = false\nunknown = true",
			"[targets.ios.codepush]\nenabled = false",
		] {
			assert!(!raw(source), "{source}");
		}
	}

	#[test]
	fn all_targets_must_be_unambiguously_off() {
		let off = "[codepush]\nenabled = false\n";
		assert!(raw(&format!(
			"{off}[targets.android.codepush]\nenabled = false"
		)));
		for config in [
			"targets = false",
			"targets.ios = []",
			"targets.codepush.enabled = true",
			"targets.ios.codepush = false",
			"targets.android.codepush.enabled = 'false'",
			"targets.other.codepush = {}",
			"targets.ios.codepush = { enabled = false, unknown = true }",
			"targets.other.codepush.enabled = false",
			"targets.android.native.codepush.enabled = true",
			"targets.ios.build = [{ codepush = { enabled = true } }]",
			"targets.ios.codepush.enabled = false\ntargets.android.codepush.enabled = true",
			"targets.'future'.codepush.enabled = true",
			"targets.ios-internal.platform = 'ios'",
			"targets.android-internal.codepush.enabled = true",
		] {
			assert!(!raw(&format!("{config}\n{off}")), "{config}");
		}
	}
}
