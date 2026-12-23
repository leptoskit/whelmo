//! Values as the exports write them. Google has changed the types of these
//! fields between versions (numbers became strings on iPhone, coordinates
//! became text), so each of these reads every form seen so far, and anything
//! else as missing rather than failing the whole file.

use std::fmt;

use jiff::Timestamp;
use serde::Deserialize;
use serde::Deserializer;
use serde::de::Error;
use serde::de::IgnoredAny;
use serde::de::MapAccess;
use serde::de::SeqAccess;
use serde::de::Visitor;

/// Degrees times ten million, which is how Google rounds coordinates.
const E7: f64 = 1e7;

/// A position on Earth, in degrees times ten million.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Point {
	pub(crate) lat_e7: i32,
	pub(crate) lon_e7: i32,
}

impl Point {
	/// A point from integers. Some old exports overflowed 32 bits, so a value
	/// past the end of the range is wrapped back before it is checked.
	fn from_e7(lat: f64, lon: f64) -> Option<Self> {
		let unwrap = |value: f64, most: f64| {
			if value > most {
				value - 4_294_967_296.0
			} else {
				value
			}
		};
		let lat = unwrap(lat, 90.0 * E7).round();
		let lon = unwrap(lon, 180.0 * E7).round();
		let known = lat != 0.0 || lon != 0.0;
		if !(known && lat.abs() <= 90.0 * E7 && lon.abs() <= 180.0 * E7) {
			return None;
		}
		#[expect(
			clippy::cast_possible_truncation,
			reason = "both were just checked to fit"
		)]
		Some(Self {
			lat_e7: lat as i32,
			lon_e7: lon as i32,
		})
	}

	/// A point from the two integer fields an export keeps side by side.
	pub(crate) fn from_fields(lat_e7: Num, lon_e7: Num) -> Option<Self> {
		Self::from_e7(lat_e7.0?, lon_e7.0?)
	}

	fn from_degrees(lat: f64, lon: f64) -> Option<Self> {
		// Text and float coordinates never overflowed, so an impossible one
		// is wrong rather than wrapped.
		(lat.abs() <= 90.0 && lon.abs() <= 180.0)
			.then(|| Self::from_e7(lat * E7, lon * E7))
			.flatten()
	}

	/// `48.8583701°, 2.2944813°` (Android) or `geo:48.858370,2.294481`
	/// (iPhone).
	fn from_text(text: &str) -> Option<Self> {
		let text = text.trim();
		let text = text.strip_prefix("geo:").unwrap_or(text);
		let mut parts = text
			.split([',', ';'])
			.map(|part| part.trim().trim_end_matches('°').trim_end().parse::<f64>());
		let lat = parts.next()?.ok()?;
		let lon = parts.next()?.ok()?;
		Self::from_degrees(lat, lon)
	}

	pub(crate) fn lat(self) -> f64 {
		f64::from(self.lat_e7) / E7
	}

	pub(crate) fn lon(self) -> f64 {
		f64::from(self.lon_e7) / E7
	}
}

/// Read and drop a list this value has no use for.
fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
	while seq.next_element::<IgnoredAny>()?.is_some() {}
	Ok(())
}

/// Read and drop an object this value has no use for.
fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
	while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
	Ok(())
}

/// The visitor methods for values that read as missing.
macro_rules! missing {
	($($method:ident: $type:ty),* $(,)?) => {
		$(
			fn $method<E: Error>(self, _: $type) -> Result<Self::Value, E> {
				Ok(Self::Value::default())
			}
		)*

		fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
			Ok(Self::Value::default())
		}

		fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
			drain_seq(seq)?;
			Ok(Self::Value::default())
		}
	};
}

/// A number, or a number in a string.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Num(pub(crate) Option<f64>);

impl<'de> Deserialize<'de> for Num {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		struct Read;
		impl<'de> Visitor<'de> for Read {
			type Value = Num;

			missing!(visit_bool: bool);

			fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
				f.write_str("a number")
			}

			fn visit_i64<E: Error>(self, value: i64) -> Result<Num, E> {
				Ok(Num(Some(value as f64)))
			}

			fn visit_u64<E: Error>(self, value: u64) -> Result<Num, E> {
				Ok(Num(Some(value as f64)))
			}

			fn visit_f64<E: Error>(self, value: f64) -> Result<Num, E> {
				Ok(Num(Some(value).filter(|v| v.is_finite())))
			}

			fn visit_str<E: Error>(self, value: &str) -> Result<Num, E> {
				Ok(Num(value
					.trim()
					.parse()
					.ok()
					.filter(|v: &f64| v.is_finite())))
			}

			fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Num, A::Error> {
				drain_map(map)?;
				Ok(Num(None))
			}
		}
		deserializer.deserialize_any(Read)
	}
}

/// Text that says something.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Text(pub(crate) Option<String>);

impl<'de> Deserialize<'de> for Text {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		struct Read;
		impl<'de> Visitor<'de> for Read {
			type Value = Text;

			missing!(visit_bool: bool, visit_i64: i64, visit_u64: u64, visit_f64: f64);

			fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
				f.write_str("text")
			}

			fn visit_str<E: Error>(self, value: &str) -> Result<Text, E> {
				let value = value.trim();
				Ok(Text((!value.is_empty()).then(|| value.to_owned())))
			}

			fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Text, A::Error> {
				drain_map(map)?;
				Ok(Text(None))
			}
		}
		deserializer.deserialize_any(Read)
	}
}

/// A moment in Unix milliseconds, from RFC 3339 text or the millisecond
/// counts older exports used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct When(pub(crate) Option<i64>);

impl When {
	fn millis(value: i64) -> Self {
		// The epoch itself is how a missing time was written.
		Self((value > 0 && Timestamp::from_millisecond(value).is_ok()).then_some(value))
	}

	pub(crate) fn or(self, other: Self) -> Option<i64> {
		self.0.or(other.0)
	}
}

impl<'de> Deserialize<'de> for When {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		struct Read;
		impl<'de> Visitor<'de> for Read {
			type Value = When;

			missing!(visit_bool: bool, visit_f64: f64);

			fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
				f.write_str("a time")
			}

			fn visit_i64<E: Error>(self, value: i64) -> Result<When, E> {
				Ok(When::millis(value))
			}

			fn visit_u64<E: Error>(self, value: u64) -> Result<When, E> {
				Ok(i64::try_from(value).map_or(When(None), When::millis))
			}

			fn visit_str<E: Error>(self, value: &str) -> Result<When, E> {
				let value = value.trim();
				Ok(match value.parse::<i64>() {
					Ok(millis) => When::millis(millis),
					Err(_) => {
						value
							.parse::<Timestamp>()
							.map_or(When(None), |at| When::millis(at.as_millisecond()))
					}
				})
			}

			fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<When, A::Error> {
				drain_map(map)?;
				Ok(When(None))
			}
		}
		deserializer.deserialize_any(Read)
	}
}

/// Where something was: text, or an object holding text, integers or degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Coord(pub(crate) Option<Point>);

impl<'de> Deserialize<'de> for Coord {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		struct Read;
		impl<'de> Visitor<'de> for Read {
			type Value = Coord;

			missing!(visit_bool: bool, visit_i64: i64, visit_u64: u64, visit_f64: f64);

			fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
				f.write_str("a coordinate")
			}

			fn visit_str<E: Error>(self, value: &str) -> Result<Coord, E> {
				Ok(Coord(Point::from_text(value)))
			}

			fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Coord, A::Error> {
				let (mut e7, mut degrees) = ((None, None), (None, None));
				let mut whole = None;
				while let Some(key) = map.next_key::<std::borrow::Cow<'_, str>>()? {
					match key.as_ref() {
						"latLng" | "LatLng" | "point" => whole = map.next_value::<Coord>()?.0,
						"latitudeE7" | "latE7" => e7.0 = map.next_value::<Num>()?.0,
						"longitudeE7" | "lngE7" => e7.1 = map.next_value::<Num>()?.0,
						"latitude" | "lat" => degrees.0 = map.next_value::<Num>()?.0,
						"longitude" | "lng" => degrees.1 = map.next_value::<Num>()?.0,
						_ => {
							map.next_value::<IgnoredAny>()?;
						}
					}
				}
				Ok(Coord(whole.or_else(|| {
					match (e7, degrees) {
						((Some(lat), Some(lon)), _) => Point::from_e7(lat, lon),
						(_, (Some(lat), Some(lon))) => Point::from_degrees(lat, lon),
						_ => None,
					}
				})))
			}
		}
		deserializer.deserialize_any(Read)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn coord(json: &str) -> Option<(i32, i32)> {
		serde_json::from_str::<Coord>(json)
			.unwrap()
			.0
			.map(|point| (point.lat_e7, point.lon_e7))
	}

	#[test]
	fn coordinates_read_in_every_form() {
		let expected = Some((488_583_701, 22_944_813));
		for json in [
			r#""48.8583701°, 2.2944813°""#,
			r#""geo:48.8583701,2.2944813""#,
			r#"{ "latLng": "48.8583701°, 2.2944813°" }"#,
			r#"{ "latitudeE7": 488583701, "longitudeE7": 22944813, "name": "Eiffel Tower" }"#,
			r#"{ "point": { "latE7": 488583701, "lngE7": 22944813 } }"#,
			r#"{ "latitude": 48.8583701, "longitude": 2.2944813 }"#,
		] {
			assert_eq!(coord(json), expected, "{json}");
		}
		assert_eq!(
			coord(r#""geo:-33.856784,-70.5""#),
			Some((-338_567_840, -705_000_000))
		);
	}

	#[test]
	fn coordinates_that_overflowed_are_wrapped_back() {
		// -33.8567844 and -70.6482700, as 2^32 plus the value.
		assert_eq!(
			coord(r#"{ "latitudeE7": 3956399452, "longitudeE7": 3588484596 }"#),
			Some((-338_567_844, -706_482_700))
		);
	}

	#[test]
	fn impossible_and_missing_coordinates_read_as_none() {
		for json in [
			"null",
			"true",
			"12",
			"[1, 2]",
			r#""""#,
			r#""somewhere""#,
			r#""geo:91.0,2.0""#,
			r#""geo:NaN,2.0""#,
			r#""0.0°, 0.0°""#,
			r#"{ "latitudeE7": 5 }"#,
			r#"{ "latitudeE7": 0, "longitudeE7": 0 }"#,
			"{}",
		] {
			assert_eq!(coord(json), None, "{json}");
		}
	}

	#[test]
	fn numbers_and_times_read_from_text() {
		let num = |json: &str| serde_json::from_str::<Num>(json).unwrap().0;
		assert_eq!(num("12"), Some(12.0));
		assert_eq!(num("-0.5"), Some(-0.5));
		assert_eq!(num(r#""3281.625""#), Some(3281.625));
		for json in ["null", "false", "[]", "{}", r#""far""#, r#""NaN""#] {
			assert_eq!(num(json), None, "{json}");
		}

		let when = |json: &str| serde_json::from_str::<When>(json).unwrap().0;
		let at = Some(1_716_206_400_123);
		assert_eq!(when(r#""2024-05-20T12:00:00.123Z""#), at);
		assert_eq!(when(r#""2024-05-20T14:00:00.123+02:00""#), at);
		assert_eq!(when(r#""1716206400123""#), at);
		assert_eq!(when("1716206400123"), at);
		for json in ["null", r#""0""#, r#""1970-01-01T00:00:00Z""#, r#""soon""#] {
			assert_eq!(when(json), None, "{json}");
		}
	}
}
