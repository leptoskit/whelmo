//! The widgets draw in the app's colours. They can't use its class names, so
//! `quant_widgets` repeats the values it needs, and this holds the two
//! together.

use quant_app::palette::COLOURS;
use quant_widgets::paint;

fn value(name: &str) -> (u32, u32) {
	// A paint keeps its opacity in the top byte.
	let hex =
		|colour: &str| 0xFF00_0000 | u32::from_str_radix(&colour[1..], 16).expect("a hex colour");
	COLOURS
		.into_iter()
		.find(|(known, ..)| *known == name)
		.map_or_else(
			|| panic!("no colour {name}"),
			|(_, light, dark)| (hex(light), hex(dark)),
		)
}

#[test]
fn widgets_use_the_apps_colours() {
	for (name, paint) in paint::NAMED {
		assert_eq!((paint.light(), paint.dark()), value(name), "{name}");
	}
}
