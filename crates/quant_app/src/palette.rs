//! whelmo's colours, each with a light and a dark value.
//!
//! Classes name a colour by what it is for, as in `bg-card` or `text-muted`,
//! inside [`tint!`]. The macro writes both values out while the app compiles:
//! `bg-card` becomes `bg-[#FFFFFF] dark:bg-[#1D1452]`, so every platform
//! and the in-app appearance choice are handled by leptoskit's own `dark:`
//! classes, and nothing is looked up while the app runs.
//!
//! Text is at least 4.5:1 on every surface it sits on and the edge of a
//! control at least 3:1, in both appearances. The tests below check
//! the pairs, and `every_word_can_be_read_in_light_and_in_dark` in
//! [`crate::ui`] checks what the window draws.

/// `(name, light, dark)`.
pub const COLOURS: [(&str, &str, &str); 87] = [
	// The window and the phone screen, behind everything.
	("window", "#F7F4FF", "#120B33"),
	// The desktop sidebar.
	("sidebar", "#ECE5FF", "#0C0726"),
	// A card.
	("card", "#FFFFFF", "#1D1452"),
	// The one raised card on a page, and menus.
	("raised", "#EDE6FF", "#291C70"),
	// What a segmented choice or a code block is cut into.
	("well", "#F7F4FF", "#0C0726"),
	// What you type into.
	("field", "#FFFFFF", "#0C0726"),
	// A quiet box: an empty state, the cards in the sidebar.
	("sunken", "#FBF9FF", "#170F42"),
	// A list row under the pointer.
	("row-hover", "#F7F3FF", "#241A61"),
	// An outlined button.
	("control", "#FFFFFF", "#2A1F73"),
	("control-hover", "#EEE8FF", "#352889"),
	("control-press", "#E1D7FF", "#40319E"),
	// A filled control with no outline, and a neutral pill.
	("quiet", "#EDE6FF", "#2B2077"),
	// The line around a card and between rows.
	("edge", "#DFD6FA", "#392B8A"),
	// The line around a raised card.
	("edge-strong", "#C6B8F5", "#5140B0"),
	// The edge of anything you can press: at least 3:1.
	("outline", "#8572D6", "#8A7AE6"),
	("outline-hover", "#5B43D6", "#B3A6FF"),
	// Titles and the words on a button.
	("ink", "#1C1244", "#F7F4FF"),
	// A paragraph.
	("body", "#372C66", "#E7E1FF"),
	// Secondary words.
	("muted", "#5A4F8C", "#C2B9F0"),
	// A time, a count, an id.
	("meta", "#625694", "#B8AEEC"),
	// A link-weight action.
	("link", "#4F38CC", "#C4B8FF"),
	// The accent as text or a line icon.
	("accent-ink", "#5B43D6", "#B1A3FF"),
	// The one main action. White on it is at least 4.5:1.
	("accent", "#5F45E0", "#6D50F5"),
	("accent-hover", "#5239CC", "#7558F0"),
	("accent-press", "#452DB5", "#573DD1"),
	// The edge of that button: the fill itself in light, at least 3:1 in dark.
	("accent-edge", "#5F45E0", "#9D8CFF"),
	// Done, allowed, verified.
	("good", "#0B6E4D", "#5BE8B6"),
	("good-soft", "#D3F5E6", "#0F4437"),
	("good-edge", "#8AD9BC", "#1F7A60"),
	// Waiting, or worth a look.
	("warn", "#865000", "#FFCB70"),
	("warn-soft", "#FFEFCB", "#4A3510"),
	("warn-edge", "#E6BC63", "#7F6124"),
	// Denied, failed, broken.
	("bad", "#B01F42", "#FF9DB0"),
	("bad-soft", "#FFE1E8", "#4B1732"),
	("bad-press", "#FBC9D4", "#64203F"),
	("bad-edge", "#EFA2B4", "#8C3355"),
	("bad-outline", "#CC4C6E", "#CE6A88"),
	// The button that deletes for good. White on it is at least 4.5:1.
	("danger", "#C42F52", "#C42F52"),
	("danger-hover", "#AD2446", "#D2385C"),
	("danger-press", "#941A38", "#A82545"),
	// Its edge: the fill itself in light, at least 3:1 in dark.
	("danger-edge", "#C42F52", "#F2718F"),
	// The recording dot, and the sun in the mark.
	("live", "#E04A20", "#FF7A59"),
	// The wave in the mark.
	("brand", "#6A55F0", "#9D90FF"),
	// A switch's knob while it is off.
	("knob", "#7A6BB8", "#C2B9F0"),
	// The hues, one for each page and each kind of thing whelmo keeps. Each has
	// an ink, a tile, a line and a wash for a whole card.
	("coral", "#B8380F", "#FFA184"),
	("coral-soft", "#FFE1D6", "#5C2438"),
	("coral-edge", "#F5AE95", "#94424F"),
	("coral-wash", "#FFF3EE", "#331541"),
	("green", "#0B6E4D", "#5BE8B6"),
	("green-soft", "#D0F5E5", "#0D4F4C"),
	("green-edge", "#8AD9BC", "#1D7F70"),
	("green-wash", "#EFFCF6", "#0C3440"),
	("pink", "#AB1F83", "#FF9BDB"),
	("pink-soft", "#FCDDF1", "#5E1F62"),
	("pink-edge", "#EDA3D6", "#9A3D93"),
	("pink-wash", "#FFF1FA", "#33114F"),
	("blue", "#1A58BD", "#8DC2FF"),
	("blue-soft", "#D9E8FF", "#1B3F8A"),
	("blue-edge", "#A3C4F7", "#3365C2"),
	("blue-wash", "#F0F6FF", "#151F63"),
	("amber", "#865000", "#FFCB70"),
	("amber-soft", "#FFEBC2", "#573D16"),
	("amber-edge", "#EBC26B", "#927031"),
	("amber-wash", "#FFF9EB", "#2D1D3F"),
	("cyan", "#0A6480", "#6FDDF7"),
	("cyan-soft", "#CFF2FB", "#0F4A6E"),
	("cyan-edge", "#8BD3E8", "#1F7AA3"),
	("cyan-wash", "#EDFAFE", "#0B3155"),
	("violet", "#5B38D1", "#BEAEFF"),
	("violet-soft", "#DACEFF", "#402C96"),
	("violet-edge", "#C3B1FA", "#6650CC"),
	("violet-wash", "#F0E9FF", "#24175F"),
	("slate", "#46557F", "#BCC8EA"),
	("slate-soft", "#DCE3F4", "#34406F"),
	("slate-edge", "#B1BEDD", "#5567A3"),
	("slate-wash", "#F4F6FC", "#1B2255"),
	("lime", "#4C6600", "#C4EC74"),
	("lime-soft", "#E8F6C2", "#34501F"),
	("lime-edge", "#BDD977", "#648735"),
	("lime-wash", "#F8FDEB", "#1B2546"),
	// The bars of the day chart: at least 3:1.
	("blue-fill", "#3D7DE8", "#8DC2FF"),
	// The edges of the coloured clip buttons: at least 3:1.
	("coral-line", "#D65A38", "#D5705F"),
	("amber-line", "#B07A12", "#A8803A"),
	("pink-line", "#C84FA5", "#BE5CB4"),
	("violet-line", "#8572D6", "#8A7AE6"),
	("blue-line", "#4A80DC", "#5C8FE0"),
	("cyan-line", "#2A8BA8", "#3F97B5"),
];

/// Room for the longest class string once its colours are written out.
const ROOM: usize = 2048;

/// Class names being written while the app compiles.
#[doc(hidden)]
pub struct Painted {
	bytes: [u8; ROOM],
	/// How much of `bytes` is written.
	pub len: usize,
}

impl Painted {
	const fn push(&mut self, text: &[u8], from: usize, to: usize) {
		let mut at = from;
		while at < to {
			self.bytes[self.len] = text[at];
			self.len += 1;
			at += 1;
		}
	}

	/// `variants` and the property, such as `hover:bg-`, then the colour.
	const fn colour(&mut self, classes: &[u8], from: usize, to: usize, value: &str) {
		self.push(classes, from, to);
		self.push(b"[", 0, 1);
		self.push(value.as_bytes(), 0, value.len());
		self.push(b"]", 0, 1);
	}

	/// The written part, once its length is known.
	#[must_use]
	pub const fn trim<const LEN: usize>(&self) -> [u8; LEN] {
		let mut out = [0; LEN];
		let mut at = 0;
		while at < LEN {
			out[at] = self.bytes[at];
			at += 1;
		}
		out
	}
}

/// Whether `text[from..to]` is `name`.
const fn is(text: &[u8], from: usize, to: usize, name: &[u8]) -> bool {
	if to < from || to - from != name.len() {
		return false;
	}
	let mut at = 0;
	while at < name.len() {
		if text[from + at] != name[at] {
			return false;
		}
		at += 1;
	}
	true
}

/// The colour a class such as `hover:bg-card` names: where its name starts,
/// and its row in [`COLOURS`].
const fn colour_of(text: &[u8], from: usize, to: usize) -> Option<(usize, usize)> {
	let mut start = from;
	let mut at = from;
	while at < to {
		if text[at] == b':' {
			start = at + 1;
		}
		at += 1;
	}
	let mut name = start;
	while name < to && text[name] != b'-' {
		name += 1;
	}
	if !(is(text, start, name, b"bg")
		|| is(text, start, name, b"text")
		|| is(text, start, name, b"border"))
	{
		return None;
	}
	name += 1;
	let mut row = 0;
	while row < COLOURS.len() {
		if is(text, name, to, COLOURS[row].0.as_bytes()) {
			return Some((name, row));
		}
		row += 1;
	}
	None
}

/// Writes out both values of every colour `classes` names. Use [`tint!`].
#[doc(hidden)]
#[must_use]
pub const fn paint(classes: &str) -> Painted {
	let text = classes.as_bytes();
	let mut out = Painted {
		bytes: [0; ROOM],
		len: 0,
	};
	let mut at = 0;
	while at < text.len() {
		if text[at] == b' ' {
			at += 1;
			continue;
		}
		let from = at;
		while at < text.len() && text[at] != b' ' {
			at += 1;
		}
		if out.len > 0 {
			out.push(b" ", 0, 1);
		}
		match colour_of(text, from, at) {
			Some((name, row)) => {
				out.colour(text, from, name, COLOURS[row].1);
				out.push(b" dark:", 0, 6);
				out.colour(text, from, name, COLOURS[row].2);
			}
			None => out.push(text, from, at),
		}
	}
	out
}

/// Classes whose colours are named in [`COLOURS`](crate::palette::COLOURS),
/// written out for both appearances while the app compiles.
macro_rules! tint {
	($classes:expr) => {{
		const PAINTED: $crate::palette::Painted = $crate::palette::paint($classes);
		const BYTES: [u8; PAINTED.len] = PAINTED.trim();
		const TINTED: &str = match std::str::from_utf8(&BYTES) {
			Ok(tinted) => tinted,
			Err(_) => panic!("a colour split a character"),
		};
		TINTED
	}};
}
pub(crate) use tint;

/// The colour of a page or of a kind of thing, the same wherever it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hue {
	/// Now, and speech from Rewind.
	Coral,
	/// Calls.
	Green,
	/// Clips.
	Pink,
	/// History and screens.
	Blue,
	/// Capture and places.
	Amber,
	/// Devices.
	Cyan,
	/// Agents and apps.
	Violet,
	/// Audit.
	Slate,
	/// Questions and notes.
	Lime,
}

impl Hue {
	/// A line icon or a word.
	#[must_use]
	pub const fn ink(self) -> &'static str {
		match self {
			Hue::Coral => tint!("text-coral"),
			Hue::Green => tint!("text-green"),
			Hue::Pink => tint!("text-pink"),
			Hue::Blue => tint!("text-blue"),
			Hue::Amber => tint!("text-amber"),
			Hue::Cyan => tint!("text-cyan"),
			Hue::Violet => tint!("text-violet"),
			Hue::Slate => tint!("text-slate"),
			Hue::Lime => tint!("text-lime"),
		}
	}

	/// A bar beside the page being shown.
	#[must_use]
	pub const fn bar(self) -> &'static str {
		match self {
			Hue::Coral => tint!("bg-coral"),
			Hue::Green => tint!("bg-green"),
			Hue::Pink => tint!("bg-pink"),
			Hue::Blue => tint!("bg-blue"),
			Hue::Amber => tint!("bg-amber"),
			Hue::Cyan => tint!("bg-cyan"),
			Hue::Violet => tint!("bg-violet"),
			Hue::Slate => tint!("bg-slate"),
			Hue::Lime => tint!("bg-lime"),
		}
	}

	/// The tile behind an icon.
	#[must_use]
	pub const fn soft(self) -> &'static str {
		match self {
			Hue::Coral => tint!("bg-coral-soft"),
			Hue::Green => tint!("bg-green-soft"),
			Hue::Pink => tint!("bg-pink-soft"),
			Hue::Blue => tint!("bg-blue-soft"),
			Hue::Amber => tint!("bg-amber-soft"),
			Hue::Cyan => tint!("bg-cyan-soft"),
			Hue::Violet => tint!("bg-violet-soft"),
			Hue::Slate => tint!("bg-slate-soft"),
			Hue::Lime => tint!("bg-lime-soft"),
		}
	}

	/// The line around a card in this colour.
	#[must_use]
	pub const fn edge(self) -> &'static str {
		match self {
			Hue::Coral => tint!("border-coral-edge"),
			Hue::Green => tint!("border-green-edge"),
			Hue::Pink => tint!("border-pink-edge"),
			Hue::Blue => tint!("border-blue-edge"),
			Hue::Amber => tint!("border-amber-edge"),
			Hue::Cyan => tint!("border-cyan-edge"),
			Hue::Violet => tint!("border-violet-edge"),
			Hue::Slate => tint!("border-slate-edge"),
			Hue::Lime => tint!("border-lime-edge"),
		}
	}

	/// A whole card in this colour, quiet enough to read on.
	#[must_use]
	pub const fn wash(self) -> &'static str {
		match self {
			Hue::Coral => tint!("bg-coral-wash"),
			Hue::Green => tint!("bg-green-wash"),
			Hue::Pink => tint!("bg-pink-wash"),
			Hue::Blue => tint!("bg-blue-wash"),
			Hue::Amber => tint!("bg-amber-wash"),
			Hue::Cyan => tint!("bg-cyan-wash"),
			Hue::Violet => tint!("bg-violet-wash"),
			Hue::Slate => tint!("bg-slate-wash"),
			Hue::Lime => tint!("bg-lime-wash"),
		}
	}
}

/// How far apart two `0xRRGGBB` colours read, from 1 to 21, as WCAG 2 counts
/// it.
#[cfg(test)]
pub(crate) fn contrast(one: u32, other: u32) -> f64 {
	let light = |color: u32| -> f64 {
		[(16, 0.2126), (8, 0.7152), (0, 0.0722)]
			.into_iter()
			.map(|(shift, weight)| {
				let part = f64::from((color >> shift) & 0xFF) / 255.0;
				let part = if part <= 0.039_28 {
					part / 12.92
				} else {
					((part + 0.055) / 1.055).powf(2.4)
				};
				part * weight
			})
			.sum()
	};
	let (one, other) = (light(one), light(other));
	(one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[cfg(test)]
/// Every background a screen draws, as `0xRRGGBB`.
pub(crate) fn backgrounds(tester: &leptoskit_testing::WidgetTester) -> Vec<u32> {
	let surface = tester.surface();
	let mut pending: Vec<_> = surface.root().into_iter().collect();
	let mut found = Vec::new();
	while let Some(id) = pending.pop() {
		found.extend(surface.props(id).background.map(|color| color.0 >> 8));
		pending.extend(surface.children(id));
	}
	found
}

#[cfg(test)]
/// Words that are too faint on what is behind them, as drawn.
pub(crate) fn faint_words(tester: &leptoskit_testing::WidgetTester) -> Vec<String> {
	use leptoskit::native::Color;
	use leptoskit::native::NativeKind;

	let surface = tester.surface();
	let mut pending: Vec<_> = surface
		.root()
		.into_iter()
		.map(|root| (root, Color::rgba(0xFF, 0xFF, 0xFF, 0xFF), false))
		.collect();
	let mut found = Vec::new();
	while let Some((id, behind, faded)) = pending.pop() {
		let props = surface.props(id);
		let behind = props
			.background
			.filter(|color| color.0 & 0xFF == 0xFF)
			.unwrap_or(behind);
		// A control that can't be used is faded on purpose.
		let faded = faded || props.enabled == Some(false);
		let words = matches!(surface.kind(id), NativeKind::Text | NativeKind::Button);
		if let (true, false, Some(color), Some(text)) =
			(words, faded, props.color, props.text.as_deref())
		{
			let ratio = contrast(color.0 >> 8, behind.0 >> 8);
			if ratio < 4.5 {
				found.push(format!("{text:?} is {ratio:.1}:1"));
			}
		}
		pending.extend(surface.children(id).iter().map(|id| (*id, behind, faded)));
	}
	found
}

#[cfg(test)]
mod tests {
	use super::*;

	const HUES: [&str; 9] = [
		"coral", "green", "pink", "blue", "amber", "cyan", "violet", "slate", "lime",
	];

	fn colour(name: &str, dark: bool) -> u32 {
		let (_, light, night) = COLOURS
			.into_iter()
			.find(|(known, ..)| *known == name)
			.unwrap_or_else(|| panic!("no colour {name}"));
		u32::from_str_radix(&(if dark { night } else { light })[1..], 16).expect("a hex colour")
	}

	fn check(ink: &str, surface: &str, least: f64) {
		for dark in [false, true] {
			let ratio = contrast(colour(ink, dark), colour(surface, dark));
			assert!(
				ratio >= least,
				"{ink} on {surface} is {ratio:.2}:1, dark {dark}"
			);
		}
	}

	#[test]
	fn text_and_edges_stand_out_on_every_surface() {
		let washes = HUES.map(|hue| format!("{hue}-wash"));
		let surfaces = [
			"window",
			"sidebar",
			"card",
			"raised",
			"well",
			"sunken",
			"row-hover",
		];
		for surface in surfaces
			.into_iter()
			.chain(washes.iter().map(String::as_str))
		{
			for ink in [
				"ink",
				"body",
				"muted",
				"meta",
				"link",
				"accent-ink",
				"good",
				"warn",
				"bad",
			] {
				check(ink, surface, 4.5);
			}
			for edge in ["outline", "outline-hover", "bad-outline"] {
				check(edge, surface, 3.0);
			}
		}
		for hue in HUES {
			let soft = format!("{hue}-soft");
			for ink in [hue, "ink", "muted"] {
				check(ink, &soft, 4.5);
			}
			for surface in [
				"window",
				"sidebar",
				"card",
				"raised",
				&format!("{hue}-wash"),
			] {
				check(hue, surface, 4.5);
			}
		}
		for ink in ["ink", "muted"] {
			check(ink, "field", 4.5);
		}
		check("blue-fill", "blue-wash", 3.0);
		check("ink", "blue-wash", 3.0);
		for surface in ["card", "raised", "window", "violet-wash", "cyan-wash"] {
			check("accent-edge", surface, 3.0);
		}
		for surface in ["card", "raised", "bad-soft"] {
			check("danger-edge", surface, 3.0);
		}
		for line in [
			"coral-line",
			"amber-line",
			"pink-line",
			"violet-line",
			"blue-line",
			"cyan-line",
		] {
			check(line, "pink-wash", 3.0);
			check(line, "violet-wash", 3.0);
		}
		for tone in ["good", "warn", "bad"] {
			check(tone, &format!("{tone}-soft"), 4.5);
		}
		for fill in ["accent", "danger"]
			.map(|fill| {
				[
					fill.to_owned(),
					format!("{fill}-hover"),
					format!("{fill}-press"),
				]
			})
			.concat()
		{
			for dark in [false, true] {
				assert!(
					contrast(0xFF_FFFF, colour(&fill, dark)) >= 4.5,
					"white on {fill}"
				);
			}
		}
	}

	#[test]
	fn a_named_colour_becomes_a_light_and_a_dark_class() {
		let card = tint!("p-5 max-md:hover:bg-card border-t text-white bg-window/50");
		assert_eq!(
			card,
			"p-5 max-md:hover:bg-[#FFFFFF] dark:max-md:hover:bg-[#1D1452] border-t text-white \
			 bg-window/50",
			"other classes stay as they are"
		);
	}
}
