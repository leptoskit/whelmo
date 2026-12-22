//! The colours, each for a light and a dark surface.
//!
//! They are the ones `quant_app`'s palette gives the same names, and a test
//! there holds the two together. The app writes its colours into class names
//! while it compiles, which a widget has none of.

use leptoskit_plugin_home_widgets::layout::Paint;

/// The surface.
pub const CARD: Paint = Paint::new(0xFF_FFFF, 0x1D_1452);
/// Titles, and the words on a button.
pub const INK: Paint = Paint::new(0x1C_1244, 0xF7_F4FF);
/// Secondary words.
pub const MUTED: Paint = Paint::new(0x5A_4F8C, 0xC2_B9F0);
/// A quiet dot.
pub const META: Paint = Paint::new(0x62_5694, 0xB8_AEEC);
/// The recording dot.
pub const LIVE: Paint = Paint::new(0xE0_4A20, 0xFF_7A59);
/// Done, or going well.
pub const GOOD: Paint = Paint::new(0x0B_6E4D, 0x5B_E8B6);
/// Waiting, or worth a look.
pub const WARN: Paint = Paint::new(0x86_5000, 0xFF_CB70);
/// Failed.
pub const BAD: Paint = Paint::new(0xB0_1F42, 0xFF_9DB0);
/// The main button.
pub const ACCENT: Paint = Paint::new(0x5F_45E0, 0x6D_50F5);
/// The words on it.
pub const ON_ACCENT: Paint = Paint::solid(0xFF_FFFF);
/// Any other button.
pub const CONTROL: Paint = Paint::new(0xFF_FFFF, 0x2A_1F73);
/// The line around it, which is what tells it from the surface.
pub const OUTLINE: Paint = Paint::new(0x85_72D6, 0x8A_7AE6);

/// Each colour and what the palette calls it, for the test that compares
/// them.
pub const NAMED: [(&str, Paint); 11] = [
	("card", CARD),
	("ink", INK),
	("muted", MUTED),
	("meta", META),
	("live", LIVE),
	("good", GOOD),
	("warn", WARN),
	("bad", BAD),
	("accent", ACCENT),
	("control", CONTROL),
	("outline", OUTLINE),
];
