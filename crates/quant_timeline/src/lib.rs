//! Reads the location history Google Maps kept, so a vault can hold where its
//! owner has been from before whelmo was there.
//!
//! Google moved Timeline off its servers and onto phones in 2024 and 2025, so
//! the same history comes in several shapes, all read here:
//!
//! | File                                      | From                                   | Holds                              |
//! | ----------------------------------------- | -------------------------------------- | ---------------------------------- |
//! | `Timeline.json`                           | Android: Settings, Location, Timeline  | visits, trips, paths, recent fixes |
//! | `location-history.json`                   | Google Maps on iPhone                  | visits, trips, paths               |
//! | `Records.json`                            | Takeout, before the move               | every fix each phone reported      |
//! | `Semantic Location History/2021_MAY.json` | Takeout, before the move               | visits with names, trips           |
//! | `Timeline Edits.json`, `Settings.json`    | Takeout                                | recent fixes, phone names          |
//!
//! Google documents none of them; the shapes follow
//! <https://locationhistoryformat.com> and what other open importers accept.
//!
//! Visits become `location.visit` records, trips `location.trip`, and
//! positions `location.fix` rows, the stream whelmo's own phone collector
//! writes. Nothing here talks to Google or to the network.

mod coverage;
mod read;
mod value;

use std::collections::BTreeMap;
use std::io::BufRead;

pub use coverage::Coverage;
use jiff::Timestamp;
use quant_core::DeviceId;
use quant_core::Record;
use quant_core::RecordId;
use quant_core::SeriesBatch;
use quant_core::StreamId;
use read::Fix;
use read::Names;
use read::Parsed;
use read::Trip;
use read::Visit;

/// The `source` on every record, and the seed of every id.
pub const SOURCE: &str = "google-maps";
/// The device imported history belongs to when an export does not say which
/// phone recorded it.
pub const DEVICE_NAME: &str = "Google Maps";

/// Rows per `location.fix` batch, as in the phone collector.
const MAX_ROWS: usize = 2_048;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Why a file could not be read. Says where, never what the file holds.
#[derive(Debug, thiserror::Error)]
pub enum TimelineError {
	/// The file could not be read.
	#[error("{0}")]
	Io(#[from] std::io::Error),
	/// The file stops in the middle.
	#[error("the file ends early, at line {line}; export or copy it again")]
	Truncated {
		/// The last line.
		line: usize,
	},
	/// The file is damaged, or in a shape Google had not used before.
	#[error("the file cannot be read at line {line}, column {column}")]
	Unreadable {
		/// The line.
		line: usize,
		/// The column.
		column: usize,
	},
}

impl From<serde_json::Error> for TimelineError {
	fn from(error: serde_json::Error) -> Self {
		let (line, column) = (error.line(), error.column());
		match error.classify() {
			serde_json::error::Category::Io => Self::Io(error.into()),
			serde_json::error::Category::Eof => Self::Truncated { line },
			_ => Self::Unreadable { line, column },
		}
	}
}

/// Export files being read, before they are put together.
#[derive(Debug, Default)]
pub struct Timeline {
	files: Vec<Parsed>,
	names: Names,
}

/// The part of the history to take.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window {
	/// From this time (inclusive).
	pub since: Option<Timestamp>,
	/// Up to this time (inclusive).
	pub until: Option<Timestamp>,
}

impl Window {
	fn holds(&self, at: i64) -> bool {
		self.since.is_none_or(|since| at >= since.as_millisecond())
			&& self.until.is_none_or(|until| at <= until.as_millisecond())
	}
}

impl Timeline {
	/// Read one export file. Returns whether it held any location history;
	/// other JSON is left alone, so a whole folder can be offered.
	pub fn read(&mut self, input: impl BufRead) -> Result<bool, TimelineError> {
		let parsed = read::read(input, &mut self.names)?;
		let recognised = parsed.recognised;
		if recognised {
			self.files.push(parsed);
		}
		Ok(recognised)
	}

	/// Put the files together, leaving out what `covered` says an earlier
	/// import brought in and what another of these files already tells.
	pub fn finish(self, covered: &Coverage, window: Window) -> History {
		let Self { mut files, names } = self;
		// Takeout's visits carry names and addresses, so where two files tell
		// of the same day, Takeout's telling is kept; then the file that
		// reaches furthest.
		files.sort_by_cached_key(|file| {
			let latest = file.visits.iter().map(|visit| visit.end).max();
			(!file.takeout, std::cmp::Reverse(latest))
		});

		let mut history = History {
			coverage: covered.clone(),
			names,
			..History::default()
		};
		for file in &files {
			history.unusable += file.unusable;
		}
		let mut seen = Coverage::default();
		for file in &mut files {
			history.take_stays(file, covered, &mut seen, window);
			history.take_raw(std::mem::take(&mut file.raw), covered, &mut seen, window);
		}
		// Paths retell the raw positions more coarsely, so they only fill the
		// time no file has raw positions for.
		for file in &mut files {
			history.take_path(std::mem::take(&mut file.path), covered, &mut seen, window);
		}
		history
			.records
			.sort_by_key(|record| (record.start, record.id));
		history
			.fixes
			.sort_unstable_by_key(|fix| (fix.device, day(fix.at), shape(fix), fix.at));
		history
			.fixes
			.dedup_by_key(|fix| (fix.device, fix.at, fix.point.lat_e7, fix.point.lon_e7));
		history
	}
}

/// How much of one stream the files held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
	/// New to the vault, as far as earlier imports know.
	pub new: usize,
	/// Brought in by an earlier import.
	pub known: usize,
	/// Told by more than one of the files.
	pub repeated: usize,
}

/// A location history, ready to store.
#[derive(Debug, Default)]
pub struct History {
	/// `location.visit` and `location.trip` records, oldest first.
	pub records: Vec<Record>,
	/// Visits found.
	pub visits: Tally,
	/// Trips found.
	pub trips: Tally,
	/// Positions found.
	pub positions: Tally,
	/// Entries without a usable time or position.
	pub unusable: usize,
	/// What will have been covered once all of this is stored.
	pub coverage: Coverage,
	fixes: Vec<Fix>,
	names: Names,
}

/// A run of positions from one phone.
#[derive(Clone, Debug, PartialEq)]
pub struct Positions {
	/// The phone's name.
	pub device_name: String,
	/// The positions.
	pub batch: SeriesBatch,
}

/// Which time a stream's entry falls in: earlier imports', another file's, or
/// its own.
fn sort_out(tally: &mut Tally, known: bool, repeated: bool) -> bool {
	if known {
		tally.known += 1;
	} else if repeated {
		tally.repeated += 1;
	} else {
		tally.new += 1;
	}
	!known && !repeated
}

impl History {
	/// Whether there is nothing to store.
	pub fn is_empty(&self) -> bool {
		self.records.is_empty() && self.fixes.is_empty()
	}

	/// How many entries of each stream there are, by stream name.
	pub fn tallies(&self) -> BTreeMap<&'static str, Tally> {
		[
			("location.fix", self.positions),
			("location.trip", self.trips),
			("location.visit", self.visits),
		]
		.into_iter()
		.filter(|(_, tally)| *tally != Tally::default())
		.collect()
	}

	/// The device visits and trips belong to. Google merges a person's phones
	/// into one timeline.
	pub fn device() -> DeviceId {
		DeviceId::derived(SOURCE, DEVICE_NAME)
	}

	/// When the new entries begin and end.
	pub fn span(&self) -> Option<(Timestamp, Timestamp)> {
		let records = self
			.records
			.iter()
			.map(|record| (record.start, record.end_or_start()));
		let fixes = self
			.fixes
			.iter()
			.map(|fix| (timestamp(fix.at), timestamp(fix.at)));
		records
			.chain(fixes)
			.reduce(|(from, to), (start, end)| (from.min(start), to.max(end)))
	}

	/// The new positions as `location.fix` batches. A batch never crosses a
	/// UTC day, so an import that was interrupted and starts over produces the
	/// same batches, and the vault keeps each once.
	pub fn positions(&self) -> impl Iterator<Item = Positions> + '_ {
		self.fixes
			.chunk_by(|a, b| (a.device, day(a.at), shape(a)) == (b.device, day(b.at), shape(b)))
			.flat_map(|run| run.chunks(MAX_ROWS))
			.map(|run| self.batch(run))
	}

	fn take_stays(
		&mut self,
		file: &mut Parsed,
		covered: &Coverage,
		seen: &mut Coverage,
		window: Window,
	) {
		let mut taken = Vec::new();
		for mut visit in std::mem::take(&mut file.visits) {
			if !window.holds(visit.start) {
				continue;
			}
			let known = covered.stays.mostly_covers(visit.start, visit.end);
			let repeated = seen.stays.mostly_covers(visit.start, visit.end);
			if sort_out(&mut self.visits, known, repeated) {
				taken.push((visit.start, visit.end));
				self.name(&mut visit);
				self.records.push(visit_record(&visit));
			}
		}
		for trip in std::mem::take(&mut file.trips) {
			if !window.holds(trip.start) {
				continue;
			}
			let known = covered.stays.mostly_covers(trip.start, trip.end);
			let repeated = seen.stays.mostly_covers(trip.start, trip.end);
			if sort_out(&mut self.trips, known, repeated) {
				taken.push((trip.start, trip.end));
				self.records.push(trip_record(&trip));
			}
		}
		// Only once the whole file is through: a shop inside a shopping centre
		// overlaps it, and both are kept.
		seen.add_stays(taken.iter().copied());
		self.coverage.add_stays(taken.into_iter());
	}

	fn take_raw(
		&mut self,
		fixes: Vec<Fix>,
		covered: &Coverage,
		seen: &mut Coverage,
		window: Window,
	) {
		let from = self.fixes.len();
		for fix in fixes {
			if window.holds(fix.at)
				&& sort_out(
					&mut self.positions,
					covered.raw.contains(fix.at),
					seen.raw.contains(fix.at),
				) {
				self.fixes.push(fix);
			}
		}
		seen.add_raw(self.fixes[from..].iter().map(|fix| fix.at));
		self.coverage
			.add_raw(self.fixes[from..].iter().map(|fix| fix.at));
	}

	fn take_path(
		&mut self,
		fixes: Vec<Fix>,
		covered: &Coverage,
		seen: &mut Coverage,
		window: Window,
	) {
		let from = self.fixes.len();
		for fix in fixes {
			if window.holds(fix.at)
				&& sort_out(
					&mut self.positions,
					covered.path.contains(fix.at) || covered.raw.contains(fix.at),
					seen.path.contains(fix.at) || seen.raw.contains(fix.at),
				) {
				self.fixes.push(fix);
			}
		}
		seen.add_path(self.fixes[from..].iter().map(|fix| fix.at));
		self.coverage
			.add_path(self.fixes[from..].iter().map(|fix| fix.at));
	}

	/// Fill in what other files know about a visit's place.
	fn name(&self, visit: &mut Visit) {
		let Some(id) = &visit.place_id else { return };
		if visit.meaning.is_none() {
			visit.meaning = self.names.meanings.get(id).copied();
		}
		if visit.name.is_none()
			&& visit.address.is_none()
			&& let Some((name, address)) = self.names.places.get(id)
		{
			visit.name.clone_from(name);
			visit.address.clone_from(address);
		}
	}

	fn batch(&self, run: &[Fix]) -> Positions {
		let (accuracy, altitude) = shape(&run[0]);
		let mut channels = vec!["lat".to_owned(), "lon".to_owned()];
		if accuracy {
			channels.push("accuracy".into());
		}
		if altitude {
			channels.push("altitude".into());
		}
		let mut values = Vec::with_capacity(run.len() * channels.len());
		for fix in run {
			values.extend([fix.point.lat(), fix.point.lon()]);
			if accuracy {
				values.push(f64::from(fix.accuracy));
			}
			if altitude {
				values.push(f64::from(fix.altitude));
			}
		}
		let tag = self
			.names
			.tags
			.get(run[0].device as usize)
			.copied()
			.flatten();
		let (device, device_name) = match tag {
			// The id follows Google's number, so it stays the same when a later
			// import knows the phone's name.
			Some(tag) => {
				(
					DeviceId::derived(SOURCE, &format!("tag:{tag}")),
					self.names.phones.get(&tag).map_or_else(
						|| format!("{DEVICE_NAME} (phone {tag})"),
						|name| format!("{DEVICE_NAME} ({})", clean(name)),
					),
				)
			}
			None => (Self::device(), DEVICE_NAME.to_owned()),
		};
		Positions {
			device_name,
			batch: SeriesBatch {
				stream: stream("location.fix"),
				device,
				start: timestamp(run[0].at),
				channels,
				offsets_ms: run
					.iter()
					.map(|fix| u32::try_from(fix.at - run[0].at).unwrap_or(0))
					.collect(),
				values,
			},
		}
	}
}

/// The UTC day a moment falls in.
fn day(at: i64) -> i64 {
	at.div_euclid(DAY_MS)
}

/// Which optional columns a position has. Batches name their columns, so a run
/// without one leaves it out rather than sending a placeholder.
fn shape(fix: &Fix) -> (bool, bool) {
	(!fix.accuracy.is_nan(), !fix.altitude.is_nan())
}

fn stream(name: &str) -> StreamId {
	name.parse().expect("built-in stream")
}

fn timestamp(ms: i64) -> Timestamp {
	Timestamp::from_millisecond(ms).expect("times are checked as they are read")
}

/// Names and addresses are cleaned the way every other captured text is.
fn clean(text: &str) -> String {
	quant_access::redact::sanitize(text).into_owned()
}

/// What to call a place Google gave no name. Different places read
/// differently, and the coordinates stay out of a field that summaries show.
fn unnamed(visit: &Visit) -> String {
	let mut hasher = blake3::Hasher::new_derive_key("quant unnamed place v1");
	if let Some(id) = &visit.place_id {
		hasher.update(id.as_bytes());
	} else {
		// To about ten metres, so visits to one dropped pin agree.
		for degrees in [visit.point.lat(), visit.point.lon()] {
			hasher.update(format!("{degrees:.4},").as_bytes());
		}
	}
	format!("Unnamed place {}", &hasher.finalize().to_hex()[..6])
}

fn visit_record(visit: &Visit) -> Record {
	let name = visit.name.as_deref().map(clean);
	let address = visit.address.as_deref().map(|address| {
		clean(
			&address
				.split('\n')
				.map(str::trim)
				.collect::<Vec<_>>()
				.join(", "),
		)
	});
	let place = visit
		.meaning
		.map(|meaning| meaning.label().to_owned())
		.or_else(|| name.clone())
		.or_else(|| {
			// "12 High St, Leeds, LS1 1AA" is known by its first line.
			address
				.as_deref()
				.and_then(|address| address.split(',').next())
				.map(|line| line.trim().to_owned())
				.filter(|line| !line.is_empty())
		})
		.unwrap_or_else(|| unnamed(visit));

	let start = timestamp(visit.start);
	let whereabouts = visit
		.place_id
		.clone()
		.unwrap_or_else(|| format!("{},{}", visit.point.lat_e7, visit.point.lon_e7));
	let mut record = Record::new(stream("location.visit"), History::device())
		.starting(start)
		.with("source", SOURCE)
		.with("place", place)
		.with("lat", visit.point.lat())
		.with("lon", visit.point.lon());
	record.id = RecordId::derived(
		SOURCE,
		&format!("visit:{}:{whereabouts}", visit.level),
		start,
		"location.visit",
	);
	if visit.end > visit.start {
		record.end = Some(timestamp(visit.end));
	}
	// Searchable, so "Barcelona" finds the trip there.
	let mut words: Vec<&str> = [name.as_deref(), address.as_deref()]
		.into_iter()
		.flatten()
		.collect();
	words.dedup();
	if !words.is_empty() {
		record.text = Some(words.join(", "));
	}
	if let Some(address) = &address {
		record = record.with("address", address.as_str());
	}
	if let Some(id) = &visit.place_id {
		record = record.with("place_id", clean(id));
	}
	if let Some(confidence) = visit.confidence {
		record = record.with("confidence", hundredths(confidence));
	}
	if visit.level > 0 {
		record = record.with("level", visit.level);
	}
	if let Some(minutes) = visit.utc_offset_minutes {
		record = record.with("utc_offset_minutes", minutes);
	}
	record
}

fn trip_record(trip: &Trip) -> Record {
	let start = timestamp(trip.start);
	let mut record = Record::new(stream("location.trip"), History::device())
		.starting(start)
		.with("source", SOURCE)
		.with("mode", mode(trip.how.as_deref()));
	record.id = RecordId::derived(
		SOURCE,
		&format!("trip:{}", trip.end),
		start,
		"location.trip",
	);
	if trip.end > trip.start {
		record.end = Some(timestamp(trip.end));
	}
	if let Some(metres) = trip.distance.filter(|metres| *metres >= 0.0) {
		record = record.with("distance_m", metres.round());
	}
	if let Some(line) = trip.line.as_deref().map(clean) {
		record = record.with_text(line.as_str()).with("line", line);
	}
	for (name, point) in [("from", trip.from), ("to", trip.to)] {
		if let Some(point) = point {
			record = record
				.with(&format!("{name}_lat"), point.lat())
				.with(&format!("{name}_lon"), point.lon());
		}
	}
	if let Some(confidence) = trip.confidence {
		record = record.with("confidence", hundredths(confidence));
	}
	if let Some(minutes) = trip.utc_offset_minutes {
		record = record.with("utc_offset_minutes", minutes);
	}
	record
}

fn hundredths(value: f64) -> f64 {
	(value * 100.0).round() / 100.0
}

/// One plain word or two for how someone travelled, from Google's names:
/// `IN_PASSENGER_VEHICLE` on Android and in Takeout, `in passenger vehicle` on
/// iPhone.
fn mode(how: Option<&str>) -> String {
	let how = how
		.unwrap_or_default()
		.trim()
		.to_ascii_lowercase()
		.replace(['_', '-'], " ");
	match how.as_str() {
		"" | "unknown" | "unknown activity type" => "unknown".into(),
		"walking" | "on foot" => "walking".into(),
		"cycling" | "on bicycle" => "cycling".into(),
		"in passenger vehicle" | "in vehicle" | "in road vehicle" | "in car" | "driving" => {
			"car".into()
		}
		"motorcycling" => "motorcycle".into(),
		"in train" | "in rail vehicle" => "train".into(),
		"flying" => "plane".into(),
		other => clean(other.strip_prefix("in ").unwrap_or(other)),
	}
}
