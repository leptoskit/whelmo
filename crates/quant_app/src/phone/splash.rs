//! The first frame matches the system launch image, which is night whether the
//! app is light or dark. The sun then rises a little above the wave and
//! settles as the wordmark appears.

use leptoskit::native::Transform;
use leptoskit::native::animation::Keyframe;
use leptoskit::native::animation::Keyframes;
use leptoskit::native::animation::Presence;
use leptoskit::native::animation::Spring;
use leptoskit::prelude::Element;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;

use crate::theme;

/// The night behind the mark, over the screen until
/// [`crate::phone::State::splash`] clears. It goes at once: the strips behind
/// the system's bars can't fade, so a night that did would show as a dark box
/// between them when whelmo is light.
pub fn night() -> Element {
	View()
		.class("absolute inset-0")
		.class(theme::NIGHT)
		.test_id("splash")
}

/// The mark and the wordmark over the [`night`]. They fade as it goes.
pub fn mark() -> Element {
	View()
		.class("absolute inset-0 items-center justify-center")
		.exiting(Presence::fade().duration(200.0))
		.child(
			View()
				.class("relative w-[100px] h-[100px]")
				.aria_hidden(true)
				.child(theme::mark_wave())
				.child(theme::mark_sun().keyframes(sunrise())),
		)
		.child(
			View()
				.class("absolute bottom-0 left-0 right-0 items-center gap-3 pb-safe-offset-12")
				.child(
					theme::wordmark("w-[150px] h-[53px]").entering(
						Presence::fade()
							.slide_by(0.0, 14.0)
							.spring(Spring::GENTLE)
							.delay(450.0),
					),
				)
				.child(
					Text("Your life, measured. Yours alone.")
						.class("text-sm leading-5 text-[#C2B9F0]")
						.entering(
							Presence::fade()
								.slide_by(0.0, 14.0)
								.spring(Spring::GENTLE)
								.delay(600.0),
						),
				),
		)
}

/// Lift the sun by half its radius, keeping it inside the launch frame.
fn sunrise() -> Keyframes {
	Keyframes::new(
		900.0,
		[
			Keyframe::at(0.0).transform(Transform::IDENTITY),
			Keyframe::at(0.45).transform(Transform::translate(0.0, -6.0)),
			Keyframe::at(1.0).transform(Transform::IDENTITY),
		],
	)
	.delay(150.0)
}
