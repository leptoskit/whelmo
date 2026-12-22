//! What the core asks of `AppKit` and of the Swift app delegate.
#![allow(unsafe_code, reason = "AppKit's action dispatch takes a selector")]

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use leptoskit_plugin_menu::muda::ContextMenu;
use objc2::MainThreadMarker;
use objc2::runtime::AnyObject;
use objc2::runtime::Sel;
use objc2::sel;
use objc2_app_kit::NSAppearance;
use objc2_app_kit::NSAppearanceNameAqua;
use objc2_app_kit::NSAppearanceNameDarkAqua;
use objc2_app_kit::NSApplication;
use quant_model::Appearance;

use super::Request;

/// Show the app's windows light, dark, or as the Mac is set. This reaches
/// the title bar and system controls as well as the guest, which follows its
/// window. The Mac's own setting stays as it is. Returns whether it could.
#[allow(
	unused_unsafe,
	reason = "some objc2 releases mark these constants safe"
)]
pub(super) fn dress(choice: Appearance) -> bool {
	let Some(main) = MainThreadMarker::new() else {
		return false;
	};
	// SAFETY: both are constant strings AppKit sets up as it loads.
	let name = match choice {
		Appearance::System => None,
		Appearance::Light => Some(unsafe { NSAppearanceNameAqua }),
		Appearance::Dark => Some(unsafe { NSAppearanceNameDarkAqua }),
	};
	let appearance = name.and_then(NSAppearance::appearanceNamed);
	NSApplication::sharedApplication(main).setAppearance(appearance.as_deref());
	true
}

/// Whether the app's own window is on screen. The status item, its menu and
/// the panel are windows too, but none of them can become the main one.
pub(super) fn window_visible() -> bool {
	let Some(main) = MainThreadMarker::new() else {
		return false;
	};
	NSApplication::sharedApplication(main)
		.windows()
		.iter()
		.any(|window| window.isVisible() && window.canBecomeMainWindow())
}

/// Poll the resident core on the main thread soon. Wakes coalesce until
/// that poll runs; this only enqueues, so it is safe from any thread.
pub fn poll_soon() {
	static QUEUED: AtomicBool = AtomicBool::new(false);
	if !QUEUED.swap(true, Ordering::AcqRel) {
		dispatch2::DispatchQueue::main().exec_async(|| {
			QUEUED.store(false, Ordering::Release);
			for request in crate::resident::poll() {
				perform(request);
			}
		});
	}
}

/// Pass a request to the app delegate. The delegate finds the item itself:
/// it is the one that knows the app's windows.
fn perform(request: Request) {
	match request {
		Request::Open => send(sel!(openQuant:), None),
		Request::Panel(_) => send(sel!(togglePanel:), None),
		Request::ClosePanel => send(sel!(closePanel:), None),
		Request::Settle => send(sel!(settlePanel:), None),
		Request::Pin(_) => {}
		Request::Menu => {
			let Some(menu) = crate::resident::menu() else {
				return;
			};
			let menu: *const AnyObject = menu.native_menu().ns_menu().cast_const().cast();
			// SAFETY: muda returns the live `NSMenu` it owns, and `menu` is
			// held until the call returns. The delegate retains it for as
			// long as it shows.
			send(sel!(showQuantMenu:), unsafe { menu.as_ref() });
		}
		Request::Quit => {
			if let Some(main) = MainThreadMarker::new() {
				NSApplication::sharedApplication(main).terminate(None);
			}
		}
	}
}

fn send(action: Sel, sender: Option<&AnyObject>) {
	let Some(main) = MainThreadMarker::new() else {
		return;
	};
	// SAFETY: every action the core sends takes one object argument, as an
	// action does; a nil target walks the responder chain to the delegate.
	unsafe {
		NSApplication::sharedApplication(main).sendAction_to_from(action, None, sender);
	}
}

/// Open a URL, such as a System Settings pane, without blocking.
pub fn open_url(url: &str) {
	let url = url.to_owned();
	std::thread::spawn(move || {
		let _ = std::process::Command::new("/usr/bin/open")
			.arg(url)
			.status();
	});
}
