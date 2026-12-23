//! Reads one export file, whichever kind it is, without holding its JSON in
//! memory: `Records.json` can pass a gigabyte. The kind is told by the keys at
//! the top of the file, not its name, because Google translates file and
//! folder names.

use std::collections::HashMap;
use std::io::BufRead;

use serde::Deserialize;
use serde::Deserializer;
use serde::de::DeserializeSeed;
use serde::de::IgnoredAny;
use serde::de::MapAccess;
use serde::de::SeqAccess;
use serde::de::Visitor;

use crate::TimelineError;
use crate::value::Coord;
use crate::value::Num;
use crate::value::Point;
use crate::value::Text;
use crate::value::When;

/// A position at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fix {
	pub(crate) at: i64,
	pub(crate) point: Point,
	/// Radius in metres, or NaN when the export does not say.
	pub(crate) accuracy: f32,
	/// Metres above sea level, or NaN when the export does not say.
	pub(crate) altitude: f32,
	/// Which phone, as an index into [`Names::tags`].
	pub(crate) device: u32,
}

/// A stay at one place.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Visit {
	pub(crate) start: i64,
	pub(crate) end: i64,
	pub(crate) point: Point,
	pub(crate) place_id: Option<String>,
	pub(crate) meaning: Option<Meaning>,
	pub(crate) name: Option<String>,
	pub(crate) address: Option<String>,
	/// How sure Google was that this is the place, from 0 to 1.
	pub(crate) confidence: Option<f64>,
	/// 0 for a place, 1 for a place inside it, and so on.
	pub(crate) level: u32,
	pub(crate) utc_offset_minutes: Option<i32>,
}

/// A journey between places.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Trip {
	pub(crate) start: i64,
	pub(crate) end: i64,
	pub(crate) from: Option<Point>,
	pub(crate) to: Option<Point>,
	/// Google's name for how, such as `IN_PASSENGER_VEHICLE`.
	pub(crate) how: Option<String>,
	pub(crate) distance: Option<f64>,
	/// The transit line, such as `H8`.
	pub(crate) line: Option<String>,
	pub(crate) confidence: Option<f64>,
	pub(crate) utc_offset_minutes: Option<i32>,
}

/// The two places Google labels for everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meaning {
	Home,
	Work,
}

impl Meaning {
	/// `HOME`, `INFERRED_HOME`, `Inferred Home` or `TYPE_HOME`.
	fn from_google(name: &str) -> Option<Self> {
		let name = name.to_ascii_uppercase();
		if name.ends_with("HOME") {
			Some(Self::Home)
		} else if name.ends_with("WORK") {
			Some(Self::Work)
		} else {
			None
		}
	}

	pub(crate) fn label(self) -> &'static str {
		match self {
			Self::Home => "Home",
			Self::Work => "Work",
		}
	}
}

/// What one file held.
#[derive(Debug, Default)]
pub(crate) struct Parsed {
	/// Whether any section of a location history export was present.
	pub(crate) recognised: bool,
	/// Whether it came from Takeout, whose visits carry names and addresses.
	pub(crate) takeout: bool,
	/// Positions a phone reported.
	pub(crate) raw: Vec<Fix>,
	/// Positions Google kept along a path, thinned out and rounded in time.
	pub(crate) path: Vec<Fix>,
	pub(crate) visits: Vec<Visit>,
	pub(crate) trips: Vec<Trip>,
	/// Entries with an impossible or missing time or position.
	pub(crate) unusable: usize,
}

/// What the files say about places and phones, wherever it is written.
#[derive(Debug)]
pub(crate) struct Names {
	/// Google's number for each phone, by index. The first stands for exports
	/// that do not say which phone it was.
	pub(crate) tags: Vec<Option<i64>>,
	/// Phone names from `Settings.json`, by Google's number.
	pub(crate) phones: HashMap<i64, String>,
	/// Home and work, by place id.
	pub(crate) meanings: HashMap<String, Meaning>,
	/// Name and address by place id. Exports from a phone leave them out, so
	/// an older Takeout read alongside names those visits too.
	pub(crate) places: HashMap<String, (Option<String>, Option<String>)>,
}

impl Default for Names {
	fn default() -> Self {
		Self {
			tags: vec![None],
			phones: HashMap::new(),
			meanings: HashMap::new(),
			places: HashMap::new(),
		}
	}
}

impl Names {
	fn device(&mut self, tag: Num) -> u32 {
		#[expect(clippy::cast_possible_truncation, reason = "device tags are integers")]
		let Some(tag) = tag.0.map(|tag| tag as i64) else {
			return 0;
		};
		// A person has a handful of phones, so a scan beats hashing each row.
		let index = self
			.tags
			.iter()
			.position(|known| *known == Some(tag))
			.unwrap_or_else(|| {
				self.tags.push(Some(tag));
				self.tags.len() - 1
			});
		u32::try_from(index).unwrap_or(0)
	}
}

#[expect(
	clippy::cast_possible_truncation,
	reason = "metres need no more than an f32"
)]
fn metres(value: Num) -> f32 {
	value.0.map_or(f32::NAN, |value| value as f32)
}

/// A radius, which cannot be negative.
fn radius(value: Num) -> f32 {
	metres(Num(value.0.filter(|value| *value >= 0.0)))
}

fn offset(minutes: Num) -> Option<i32> {
	// Time zones run from UTC-12 to UTC+14.
	#[expect(clippy::cast_possible_truncation, reason = "bounded just before")]
	minutes
		.0
		.filter(|minutes| (-720.0..=840.0).contains(minutes))
		.map(|minutes| minutes as i32)
}

// ---- Exports from a phone: `Timeline.json` and `location-history.json` ----

/// One entry of `semanticSegments`, or of the list an iPhone writes.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Segment {
	start_time: When,
	end_time: When,
	start_time_timezone_utc_offset_minutes: Num,
	visit: Option<PhoneVisit>,
	activity: Option<PhoneActivity>,
	timeline_path: Option<Vec<PathPoint>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PhoneVisit {
	hierarchy_level: Num,
	probability: Num,
	top_candidate: Option<Candidate>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PhoneActivity {
	start: Coord,
	end: Coord,
	distance_meters: Num,
	probability: Num,
	top_candidate: Option<Candidate>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Candidate {
	#[serde(alias = "placeID")]
	place_id: Text,
	semantic_type: Text,
	place_location: Coord,
	#[serde(rename = "type")]
	kind: Text,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PathPoint {
	point: Coord,
	/// Android.
	time: When,
	/// iPhone.
	duration_minutes_offset_from_start_time: Num,
}

/// One entry of `rawSignals`, or of a Takeout timeline edit.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawSignal {
	position: Option<Position>,
	signal: Option<Signal>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Signal {
	position: Option<Position>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Position {
	#[serde(rename = "LatLng", alias = "latLng", alias = "point")]
	point: Coord,
	accuracy_meters: Num,
	accuracy_mm: Num,
	altitude_meters: Num,
	timestamp: When,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TimelineEdit {
	raw_signal: Option<RawSignal>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Profile {
	frequent_places: Vec<FrequentPlace>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct FrequentPlace {
	place_id: Text,
	label: Text,
}

// ---- Takeout: `Records.json`, `2021_MAY.json` and `Settings.json` ----

/// One entry of `locations`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Location {
	#[serde(rename = "latitudeE7")]
	lat_e7: Num,
	#[serde(rename = "longitudeE7")]
	lon_e7: Num,
	accuracy: Num,
	altitude: Num,
	device_tag: Num,
	timestamp: When,
	timestamp_ms: When,
}

/// One entry of `timelineObjects`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TimelineObject {
	activity_segment: Option<ActivitySegment>,
	place_visit: Option<PlaceVisit>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Lasted {
	start_timestamp: When,
	start_timestamp_ms: When,
	end_timestamp: When,
	end_timestamp_ms: When,
}

impl Lasted {
	fn span(&self) -> Option<(i64, i64)> {
		span(
			self.start_timestamp.or(self.start_timestamp_ms),
			self.end_timestamp.or(self.end_timestamp_ms),
		)
	}
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ActivitySegment {
	start_location: Coord,
	end_location: Coord,
	duration: Option<Lasted>,
	distance: Num,
	activity_type: Text,
	activities: Vec<Likely>,
	simplified_raw_path: Option<RawPath>,
	transit_path: Option<TransitPath>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Likely {
	activity_type: Text,
	probability: Num,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TransitPath {
	name: Text,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawPath {
	points: Vec<RawPoint>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawPoint {
	#[serde(rename = "latE7")]
	lat_e7: Num,
	#[serde(rename = "lngE7")]
	lon_e7: Num,
	#[serde(alias = "accuracyMetres")]
	accuracy_meters: Num,
	timestamp: When,
	timestamp_ms: When,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PlaceVisit {
	location: Option<Spot>,
	#[serde(rename = "centerLatE7")]
	center_lat_e7: Num,
	#[serde(rename = "centerLngE7")]
	center_lon_e7: Num,
	duration: Option<Lasted>,
	visit_confidence: Num,
	child_visits: Vec<PlaceVisit>,
	simplified_raw_path: Option<RawPath>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Spot {
	#[serde(rename = "latitudeE7")]
	lat_e7: Num,
	#[serde(rename = "longitudeE7")]
	lon_e7: Num,
	place_id: Text,
	name: Text,
	address: Text,
	semantic_type: Text,
}

/// One entry of `deviceSettings`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DeviceSettings {
	device_tag: Num,
	device_pretty_name: Text,
}

/// A stay or a journey runs forwards. A missing end makes it a moment.
fn span(start: Option<i64>, end: Option<i64>) -> Option<(i64, i64)> {
	let start = start?;
	let end = end.unwrap_or(start);
	(end >= start).then_some((start, end))
}

/// Collects what each section of a file holds.
struct Collector<'a> {
	out: &'a mut Parsed,
	names: &'a mut Names,
}

impl Collector<'_> {
	fn segment(&mut self, segment: Segment) {
		let when = span(segment.start_time.0, segment.end_time.0);
		let utc_offset_minutes = offset(segment.start_time_timezone_utc_offset_minutes);
		if let Some(points) = segment.timeline_path {
			self.phone_path(segment.start_time, &points);
		}
		if let Some(visit) = segment.visit {
			let place = visit.top_candidate.unwrap_or_default();
			let Some(((start, end), point)) = when.zip(place.place_location.0) else {
				self.out.unusable += 1;
				return;
			};
			#[expect(
				clippy::cast_possible_truncation,
				clippy::cast_sign_loss,
				reason = "a float cast saturates, and levels are small"
			)]
			self.out.visits.push(Visit {
				start,
				end,
				point,
				place_id: place.place_id.0,
				meaning: place
					.semantic_type
					.0
					.as_deref()
					.and_then(Meaning::from_google),
				name: None,
				address: None,
				confidence: visit.probability.0.map(|p| p.clamp(0.0, 1.0)),
				level: visit.hierarchy_level.0.unwrap_or(0.0) as u32,
				utc_offset_minutes,
			});
		} else if let Some(activity) = segment.activity {
			let Some((start, end)) = when else {
				self.out.unusable += 1;
				return;
			};
			self.out.trips.push(Trip {
				start,
				end,
				from: activity.start.0,
				to: activity.end.0,
				how: activity.top_candidate.and_then(|best| best.kind.0),
				distance: activity.distance_meters.0,
				line: None,
				confidence: activity.probability.0.map(|p| p.clamp(0.0, 1.0)),
				utc_offset_minutes,
			});
		}
	}

	fn phone_path(&mut self, start: When, points: &[PathPoint]) {
		for point in points {
			let at = point.time.0.or_else(|| {
				#[expect(
					clippy::cast_possible_truncation,
					reason = "a float cast saturates, and the result is range-checked"
				)]
				let minutes = point.duration_minutes_offset_from_start_time.0? as i64;
				start.0?.checked_add(minutes.checked_mul(60_000)?)
			});
			self.path_point(at, point.point.0, Num(None));
		}
	}

	fn path_point(&mut self, at: Option<i64>, point: Option<Point>, accuracy: Num) {
		let Some((at, point)) = at.zip(point) else {
			self.out.unusable += 1;
			return;
		};
		self.out.path.push(Fix {
			at,
			point,
			accuracy: radius(accuracy),
			altitude: f32::NAN,
			device: 0,
		});
	}

	fn raw_signal(&mut self, signal: RawSignal) {
		// Wi-Fi scans and activity guesses are signals too, and say nothing
		// about where the phone was.
		let Some(position) = signal
			.position
			.or_else(|| signal.signal.and_then(|signal| signal.position))
		else {
			return;
		};
		let Some((at, point)) = position.timestamp.0.zip(position.point.0) else {
			self.out.unusable += 1;
			return;
		};
		let accuracy = position
			.accuracy_meters
			.0
			.or(position.accuracy_mm.0.map(|mm| mm / 1000.0));
		self.out.raw.push(Fix {
			at,
			point,
			accuracy: radius(Num(accuracy)),
			altitude: metres(position.altitude_meters),
			device: 0,
		});
	}

	fn location(&mut self, row: &Location) {
		let at = row.timestamp.or(row.timestamp_ms);
		let Some((at, point)) = at.zip(Point::from_fields(row.lat_e7, row.lon_e7)) else {
			self.out.unusable += 1;
			return;
		};
		self.out.recognised = true;
		let device = self.names.device(row.device_tag);
		self.out.raw.push(Fix {
			at,
			point,
			accuracy: radius(row.accuracy),
			altitude: metres(row.altitude),
			device,
		});
	}

	fn timeline_object(&mut self, object: TimelineObject) {
		if let Some(visit) = object.place_visit {
			self.place_visit(visit, 0);
		}
		if let Some(activity) = object.activity_segment {
			self.activity_segment(activity);
		}
	}

	fn raw_path(&mut self, path: Option<RawPath>) {
		for point in path.unwrap_or_default().points {
			self.path_point(
				point.timestamp.or(point.timestamp_ms),
				Point::from_fields(point.lat_e7, point.lon_e7),
				point.accuracy_meters,
			);
		}
	}

	fn place_visit(&mut self, visit: PlaceVisit, level: u32) {
		self.raw_path(visit.simplified_raw_path);
		let place = visit.location.unwrap_or_default();
		let when = visit.duration.and_then(|duration| duration.span());
		let point = Point::from_fields(place.lat_e7, place.lon_e7)
			.or_else(|| Point::from_fields(visit.center_lat_e7, visit.center_lon_e7));
		if let Some(((start, end), point)) = when.zip(point) {
			let (name, address) = (place.name.0, place.address.0);
			if let Some(id) = &place.place_id.0
				&& (name.is_some() || address.is_some())
			{
				self.names
					.places
					.insert(id.clone(), (name.clone(), address.clone()));
			}
			self.out.visits.push(Visit {
				start,
				end,
				point,
				place_id: place.place_id.0,
				meaning: place
					.semantic_type
					.0
					.as_deref()
					.and_then(Meaning::from_google),
				name,
				address,
				confidence: visit
					.visit_confidence
					.0
					.map(|percent| (percent / 100.0).clamp(0.0, 1.0)),
				level,
				utc_offset_minutes: None,
			});
		} else {
			self.out.unusable += 1;
		}
		for child in visit.child_visits {
			self.place_visit(child, level + 1);
		}
	}

	fn activity_segment(&mut self, activity: ActivitySegment) {
		self.raw_path(activity.simplified_raw_path);
		let Some((start, end)) = activity.duration.and_then(|duration| duration.span()) else {
			self.out.unusable += 1;
			return;
		};
		let how = activity.activity_type.0;
		let confidence = activity
			.activities
			.iter()
			.find(|likely| likely.activity_type.0 == how)
			.and_then(|likely| likely.probability.0)
			.map(|percent| (percent / 100.0).clamp(0.0, 1.0));
		self.out.trips.push(Trip {
			start,
			end,
			from: activity.start_location.0,
			to: activity.end_location.0,
			how,
			distance: activity.distance.0,
			line: activity.transit_path.and_then(|path| path.name.0),
			confidence,
			utc_offset_minutes: None,
		});
	}

	/// Home and work, named once for the account rather than on each visit.
	fn profile(&mut self, profile: Profile) {
		for place in profile.frequent_places {
			if let Some(id) = place.place_id.0
				&& let Some(meaning) = place.label.0.as_deref().and_then(Meaning::from_google)
			{
				self.names.meanings.insert(id, meaning);
			}
		}
	}

	fn phone(&mut self, settings: DeviceSettings) {
		#[expect(clippy::cast_possible_truncation, reason = "device tags are integers")]
		if let Some(tag) = settings.device_tag.0
			&& let Some(name) = settings.device_pretty_name.0
		{
			self.names.phones.insert(tag as i64, name);
		}
	}
}

/// Hands each entry of a list to a function as it is read.
struct Each<'a, T, F: FnMut(T)> {
	take: &'a mut F,
	entry: std::marker::PhantomData<T>,
}

fn each<T, F: FnMut(T)>(take: &mut F) -> Each<'_, T, F> {
	Each {
		take,
		entry: std::marker::PhantomData,
	}
}

impl<'de, T: Deserialize<'de>, F: FnMut(T)> DeserializeSeed<'de> for Each<'_, T, F> {
	type Value = ();

	fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
		deserializer.deserialize_any(self)
	}
}

impl<'de, T: Deserialize<'de>, F: FnMut(T)> Visitor<'de> for Each<'_, T, F> {
	type Value = ();

	fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str("a list")
	}

	fn visit_unit<E>(self) -> Result<(), E> {
		Ok(())
	}

	fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
		while let Some(entry) = seq.next_element::<Option<T>>()? {
			if let Some(entry) = entry {
				(self.take)(entry);
			}
		}
		Ok(())
	}
}

impl<'de> DeserializeSeed<'de> for &mut Collector<'_> {
	type Value = ();

	fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
		deserializer.deserialize_any(self)
	}
}

impl<'de> Visitor<'de> for &mut Collector<'_> {
	type Value = ();

	fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str("a location history export")
	}

	/// An iPhone writes the segments as the whole file.
	fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
		while let Some(segment) = seq.next_element::<Option<Segment>>()? {
			let Some(segment) = segment else { continue };
			self.out.recognised |= segment.start_time.0.is_some();
			self.segment(segment);
		}
		Ok(())
	}

	fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
		while let Some(key) = map.next_key::<String>()? {
			// Other apps have a `locations` list too, so that section counts
			// only once it holds a position in Google's form.
			self.out.recognised |= matches!(
				key.as_str(),
				"semanticSegments"
					| "rawSignals"
					| "userLocationProfile"
					| "timelineObjects"
					| "timelineEdits"
					| "deviceSettings"
			);
			match key.as_str() {
				"semanticSegments" => {
					map.next_value_seed(each(&mut |segment| self.segment(segment)))?;
				}
				"rawSignals" => {
					map.next_value_seed(each(&mut |signal| self.raw_signal(signal)))?;
				}
				"userLocationProfile" => {
					self.profile(map.next_value::<Option<Profile>>()?.unwrap_or_default());
				}
				"locations" => {
					self.out.takeout = true;
					map.next_value_seed(each(&mut |row: Location| self.location(&row)))?;
				}
				"timelineObjects" => {
					self.out.takeout = true;
					map.next_value_seed(each(&mut |object| self.timeline_object(object)))?;
				}
				"timelineEdits" => {
					self.out.takeout = true;
					map.next_value_seed(each(&mut |edit: TimelineEdit| {
						if let Some(signal) = edit.raw_signal {
							self.raw_signal(signal);
						}
					}))?;
				}
				"deviceSettings" => {
					self.out.takeout = true;
					map.next_value_seed(each(&mut |settings| self.phone(settings)))?;
				}
				_ => {
					map.next_value::<IgnoredAny>()?;
				}
			}
		}
		Ok(())
	}
}

/// Read one file. A JSON file that is not a location history export comes
/// back with nothing recognised.
pub(crate) fn read(mut input: impl BufRead, names: &mut Names) -> Result<Parsed, TimelineError> {
	// Files that passed through some Windows editors start with a byte order
	// mark, which is not JSON.
	if input.fill_buf()?.starts_with(b"\xEF\xBB\xBF") {
		input.consume(3);
	}
	let mut out = Parsed::default();
	let mut json = serde_json::Deserializer::from_reader(input);
	let mut collector = Collector {
		out: &mut out,
		names,
	};
	match (&mut collector)
		.deserialize(&mut json)
		.and_then(|()| json.end())
	{
		Ok(()) => {}
		// JSON of another shape, such as a list of names, is another app's.
		Err(error) if error.is_data() && !out.recognised => return Ok(Parsed::default()),
		Err(error) => return Err(error.into()),
	}
	if !out.recognised {
		return Ok(Parsed::default());
	}
	Ok(out)
}
