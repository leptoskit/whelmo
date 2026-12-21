//! Platform cfgs for the guest build.

#[path = "src/phone/rollout_config.rs"]
mod rollout_config;

fn main() -> Result<(), leptoskit_build::Error> {
	// `companion_ui`: the phone screen with its Vault and Ask companions.
	// Native builds (tests) always have it; Wasm guests only with the
	// `companion` feature, which watches leave off.
	println!("cargo::rustc-check-cfg=cfg(companion_ui)");
	let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32");
	if !wasm || std::env::var_os("CARGO_FEATURE_COMPANION").is_some() {
		println!("cargo::rustc-cfg=companion_ui");
	}
	println!("cargo::rustc-check-cfg=cfg(phone_rollout)");
	println!("cargo::rerun-if-changed=../../leptoskit.toml");
	println!("cargo::rerun-if-env-changed=LEPTOSKIT_APP_TARGET");
	let ios = std::env::var_os("CARGO_FEATURE_IOS").is_some();
	let android = std::env::var_os("CARGO_FEATURE_ANDROID").is_some();
	if wasm
		&& (ios || android)
		&& std::env::var_os("CARGO_FEATURE_WATCH").is_none()
		&& !rollout_config::explicitly_disabled(
			include_str!("../../leptoskit.toml"),
			std::env::var_os("LEPTOSKIT_APP_TARGET").as_deref(),
			ios,
			android,
		) {
		println!("cargo::rustc-cfg=phone_rollout");
	}
	leptoskit_build::platforms()
}
