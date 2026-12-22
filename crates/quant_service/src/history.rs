//! The history the window shows: which local day or hour a query covers,
//! and how the daemon's records read as rows. Consecutive screenshots of
//! one app fold into one row, and so do the minutes of one conversation, so
//! a busy afternoon stays readable. Deleting that row deletes everything in
//! it.

use jiff::SignedDuration;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use quant_api::History;
use quant_api::HistoryDevice;
use quant_api::ServedRecord;
use quant_core::DeviceId;
use quant_core::RecordId;
use quant_model::HistoryFilter;
use quant_model::HistoryKind;
use quant_model::HistoryQuery;
use quant_model::HistoryRow;
use quant_model::HistoryView;
use quant_model::Span;

use crate::words;

/// Most rows a history page asks the daemon for.
pub const LIMIT: usize = 600;
/// Longest text a row shows.
const TEXT: usize = 220;
/// Screenshots further apart than this start a new row.
const FOLD_GAP: SignedDuration = SignedDuration::from_mins(10);
/// A silence longer than this starts a new row of speech.
const SPEECH_GAP: SignedDuration = SignedDuration::from_mins(3);
/// The longest one row of speech runs, so a day of talking is not one row.
const SPEECH_RUN: SignedDuration = SignedDuration::from_mins(10);
/// Most text a page carries besides the short lines: the window takes its
/// answer as one message.
const FULL_TEXT: usize = 1024 * 1024;
/// How a stretch of kept sound is named to [`kept_sound`].
const SOUND: &str = "sound:";

/// The local day `days` back from `now`, as a range.
pub fn day_range(days: u32, now: Timestamp, tz: &TimeZone) -> Option<(Timestamp, Timestamp, Date)> {
	let today = now.to_zoned(tz.clone()).date();
	let day = today
		.checked_sub(SignedDuration::from_hours(24 * i64::from(days)))
		.ok()?;
	let start = day.to_zoned(tz.clone()).ok()?.timestamp();
	let end = day.tomorrow().ok()?.to_zoned(tz.clone()).ok()?.timestamp();
	Some((start, end, day))
}

/// The range a query or a span delete covers: a local day, one hour of it,
/// or the last minutes. A range never reaches past `now`.
pub fn range(span: Span, now: Timestamp, tz: &TimeZone) -> Option<(Timestamp, Timestamp)> {
	match span {
		Span::Recent { minutes } => {
			let minutes = i64::from(minutes.clamp(1, 60 * 24 * 7));
			Some((now - SignedDuration::from_mins(minutes), now))
		}
		Span::Day { day, hour } => {
			let (start, end, date) = day_range(day, now, tz)?;
			let (start, end) = match hour {
				None => (start, end),
				Some(hour) if hour < 24 => {
					let from = date
						.at(i8::try_from(hour).ok()?, 0, 0, 0)
						.to_zoned(tz.clone())
						.ok()?
						.timestamp();
					(from, (from + SignedDuration::from_hours(1)).min(end))
				}
				Some(_) => return None,
			};
			let end = end.min(now);
			(start < end).then_some((start, end))
		}
	}
}

/// The day a typed date names, as days back from today: `2019-05-20`,
/// `20 May 2019`, `May 2019` (its first day) or `2019`.
pub fn find_day(typed: &str, now: Timestamp, tz: &TimeZone) -> Result<u32, String> {
	let typed = typed.replace(',', " ");
	let words: Vec<&str> = typed.split_whitespace().collect();
	let year = |word: &str| word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit());
	// A month or a year alone starts on its first day.
	let day = match words.as_slice() {
		[only] if year(only) => format!("{only}-01-01"),
		[month, of] if year(of) => format!("1 {month} {of}"),
		_ => words.join(" "),
	};
	let date = ["%Y-%m-%d", "%d %B %Y", "%d %b %Y", "%B %d %Y", "%b %d %Y"]
		.into_iter()
		.find_map(|form| Date::strptime(form, &day).ok())
		// Nobody means the year 19.
		.filter(|date| date.year() >= 1900);
	let date = date.ok_or("Type a date such as 2019-05-20 or 20 May 2019")?;
	let back = now
		.to_zoned(tz.clone())
		.date()
		.duration_since(date)
		.as_hours()
		/ 24;
	u32::try_from(back).map_err(|_| "That day hasn't come yet".to_owned())
}

/// "Today", "Yesterday", "Monday 30 November", or "Monday 20 May 2019" in
/// another year.
pub fn day_label(days: u32, now: Timestamp, tz: &TimeZone) -> String {
	match days {
		0 => "Today".to_owned(),
		1 => "Yesterday".to_owned(),
		_ => {
			day_range(days, now, tz).map_or_else(
				|| format!("{days} days ago"),
				|(_, _, date)| {
					let this_year = date.year() == now.to_zoned(tz.clone()).year();
					let form = if this_year {
						"%A %-d %B"
					} else {
						"%A %-d %B %Y"
					};
					date.strftime(form).to_string()
				},
			)
		}
	}
}

/// The window's view of a daemon history page.
pub fn view(query: HistoryQuery, history: &History, now: Timestamp, tz: &TimeZone) -> HistoryView {
	let mut rows: Vec<HistoryRow> = Vec::new();
	// A call and the clip kept from it are one row.
	let calls: std::collections::HashMap<RecordId, &ServedRecord> = history
		.records
		.iter()
		.filter(|record| record.stream.as_str() == "comms.call")
		.map(|record| (record.id, record))
		.collect();
	let clips: std::collections::HashMap<RecordId, &ServedRecord> = history
		.records
		.iter()
		.filter(|record| record.stream.as_str() == "audio.clip")
		.filter_map(|record| linked(record, "call").map(|call| (call, record)))
		.filter(|(call, _)| calls.contains_key(call))
		.collect();
	// Records arrive newest first; a fold grows backwards in time.
	let mut fold: Option<Fold> = None;
	// Speech runs on under whatever the screen did meanwhile, so its row
	// waits at the place its newest words had. A search answers with the
	// minutes that matched, not with the talk around them.
	let mut speech: Option<(usize, Speech)> = None;
	let folds_speech = query.search.trim().is_empty();
	for record in &history.records {
		let kind = kind(record.stream.as_str());
		if kind == HistoryKind::Moment
			&& linked(record, "call").is_some_and(|call| calls.contains_key(&call))
		{
			continue;
		}
		if query.filter == HistoryFilter::Calls && kind != HistoryKind::Call {
			continue;
		}
		if folds_speech && from_the_buffer(record) {
			if let Some((_, open)) = &mut speech
				&& open.takes(record, tz)
			{
				open.add(record);
				continue;
			}
			if let Some(done) = fold.take() {
				rows.push(done.row(&history.devices, tz));
			}
			if let Some((at, done)) = speech.take() {
				rows[at] = done.row(tz);
			}
			speech = Some((rows.len(), Speech::new(record)));
			rows.push(row(record, kind, &history.devices, tz));
			continue;
		}
		if kind == HistoryKind::Screen {
			let app = app(record).unwrap_or_default();
			if let Some(open) = &mut fold
				&& open.app == app
				&& open.device == record.device
				&& open.earliest.duration_since(record.start) <= FOLD_GAP
			{
				open.add(record);
				continue;
			}
			if let Some(done) = fold.take() {
				rows.push(done.row(&history.devices, tz));
			}
			fold = Some(Fold::new(record, app));
			continue;
		}
		if let Some(done) = fold.take() {
			rows.push(done.row(&history.devices, tz));
		}
		let mut next = row(record, kind, &history.devices, tz);
		if kind == HistoryKind::Call {
			call_row(&mut next, record, clips.get(&record.id).copied());
		}
		rows.push(next);
	}
	if let Some(done) = fold.take() {
		rows.push(done.row(&history.devices, tz));
	}
	if let Some((at, done)) = speech.take() {
		rows[at] = done.row(tz);
	}
	let mut carried = 0;
	for row in &mut rows {
		carried += row.full.as_ref().map_or(0, String::len);
		if carried > FULL_TEXT {
			row.full = None;
		}
	}
	let hours = history
		.buckets
		.iter()
		.map(|count| u32::try_from(*count).unwrap_or(u32::MAX))
		.collect();
	HistoryView {
		day_label: day_label(query.day, now, tz),
		query,
		rows,
		hours,
		truncated: history.truncated,
		total: history.counts.iter().map(|tally| tally.count).sum(),
	}
}

/// What a stream's records are.
pub fn kind(stream: &str) -> HistoryKind {
	match stream {
		"audio.transcript" | "audio.ambient" => HistoryKind::Speech,
		"audio.clip" => HistoryKind::Moment,
		"comms.call" => HistoryKind::Call,
		s if s.starts_with("screen.") => HistoryKind::Screen,
		s if s.starts_with("apps.") => HistoryKind::App,
		s if s.starts_with("location.") => HistoryKind::Place,
		s if s.starts_with("memory.") => HistoryKind::Note,
		_ => HistoryKind::Reading,
	}
}

fn app(record: &ServedRecord) -> Option<String> {
	record
		.data
		.get("app")
		.and_then(|v| v.as_str())
		.filter(|app| !app.is_empty())
		.map(str::to_owned)
}

fn string(record: &ServedRecord, key: &str) -> Option<String> {
	record
		.data
		.get(key)
		.and_then(|v| v.as_str())
		.filter(|v| !v.trim().is_empty())
		.map(|v| v.trim().to_owned())
}

fn source(record: &ServedRecord, devices: &[HistoryDevice]) -> Option<String> {
	string(record, "source")
		.map(|source| {
			match source.as_str() {
				"screenpipe" => "Screenpipe".to_owned(),
				"activitywatch" => "ActivityWatch".to_owned(),
				"google-maps" => "Google Maps".to_owned(),
				"microphone" => "Microphone".to_owned(),
				"computer audio" => "Computer audio".to_owned(),
				_ => source,
			}
		})
		.or_else(|| {
			// The Mac's own captures need no label; anything another
			// registered device sent says where it came from.
			devices
				.iter()
				.find(|device| device.id == record.device)
				.filter(|device| device.platform != "macos")
				.map(|device| platform_name(&device.platform))
		})
}

fn platform_name(platform: &str) -> String {
	match platform {
		"android" | "ios" | "harmonyos" => "Phone".to_owned(),
		"wearos" | "watchos" | "harmonyos-watch" => "Watch".to_owned(),
		"macos" => "Mac".to_owned(),
		other => other.to_owned(),
	}
}

fn title(record: &ServedRecord, kind: HistoryKind) -> String {
	let app = app(record);
	match kind {
		HistoryKind::Speech => "Speech".to_owned(),
		HistoryKind::Call => {
			match app {
				Some(app) => format!("Call on {app}"),
				None => "Call".to_owned(),
			}
		}
		HistoryKind::Moment => string(record, "title").unwrap_or_else(|| "Saved moment".to_owned()),
		HistoryKind::Screen => app.unwrap_or_else(|| "Screen".to_owned()),
		HistoryKind::App => app.unwrap_or_else(|| "An app".to_owned()),
		HistoryKind::Place if record.stream.as_str() == "location.trip" => trip(record),
		HistoryKind::Place => {
			string(record, "name")
				.or_else(|| string(record, "place"))
				.unwrap_or_else(|| "Location".to_owned())
		}
		HistoryKind::Note => {
			match record.stream.as_str() {
				"memory.note" => "Note".to_owned(),
				"memory.daily" => "Daily summary".to_owned(),
				"memory.weekly" => "Weekly review".to_owned(),
				"memory.episode" => "Episode".to_owned(),
				_ => "Memory".to_owned(),
			}
		}
		HistoryKind::Reading => reading_title(record.stream.as_str()),
	}
}

/// "Walked 2.2 km", "Travelled by train 41 km".
fn trip(record: &ServedRecord) -> String {
	let mode = string(record, "mode").unwrap_or_default();
	let how = match mode.as_str() {
		"" | "unknown" => "Travelled".to_owned(),
		"walking" => "Walked".to_owned(),
		"running" => "Ran".to_owned(),
		"cycling" => "Cycled".to_owned(),
		"plane" => "Flew".to_owned(),
		// Skiing, sailing, swimming.
		doing if doing.ends_with("ing") => {
			let mut letters = doing.chars();
			letters.next().map_or_else(String::new, |first| {
				first.to_uppercase().chain(letters).collect()
			})
		}
		vehicle => format!("Travelled by {vehicle}"),
	};
	match record
		.data
		.get("distance_m")
		.and_then(serde_json::Value::as_f64)
		.filter(|metres| *metres >= 1.0)
	{
		Some(metres) => format!("{how} {}", words::distance(metres)),
		None => how,
	}
}

fn reading_title(stream: &str) -> String {
	let leaf = stream
		.rsplit('.')
		.next()
		.unwrap_or(stream)
		.replace('_', " ");
	let mut chars = leaf.chars();
	chars.next().map_or_else(String::new, |first| {
		first.to_uppercase().chain(chars).collect()
	})
}

fn text(record: &ServedRecord, kind: HistoryKind) -> Option<String> {
	if kind == HistoryKind::App {
		// The window title says what was in front; the app is the title.
		return string(record, "window")
			.or_else(|| string(record, "title"))
			.or_else(|| string(record, "url"));
	}
	if kind == HistoryKind::Place {
		if let Some(line) = string(record, "line") {
			return Some(format!("Line {line}"));
		}
		if let Some(address) = string(record, "address") {
			return words::snippet(&address, TEXT);
		}
		let lat = record.data.get("lat").and_then(serde_json::Value::as_f64);
		let lon = record.data.get("lon").and_then(serde_json::Value::as_f64);
		if let (Some(lat), Some(lon)) = (lat, lon) {
			return Some(format!("{lat:.4}, {lon:.4}"));
		}
	}
	record
		.snippet
		.as_deref()
		.or(record.text.as_deref())
		.and_then(|text| words::snippet(text, TEXT))
}

/// A call's row: what was said on it, and whether its audio was kept. The
/// clip's id rides along so deleting the row deletes both.
fn call_row(row: &mut HistoryRow, call: &ServedRecord, clip: Option<&ServedRecord>) {
	let clip_id = clip
		.map(|clip| clip.id)
		.or_else(|| linked(call, "clip"))
		.map(|id| id.to_string());
	let audio = string(call, "audio");
	let kept = clip_id.is_some();
	row.badge = Some(
		match (kept, audio.as_deref(), call.data.get("keep_audio")) {
			(true, ..) => "Recorded",
			(false, None, Some(serde_json::Value::Bool(true))) => "Saving…",
			_ => "Not recorded",
		}
		.to_owned(),
	);
	row.text = match clip {
		Some(clip) => {
			transcript(clip).or_else(|| {
				Some(match string(clip, "transcript_status").as_deref() {
					Some("pending") | None => "Transcribing on this computer…".to_owned(),
					Some("no speech found") => "No speech was heard.".to_owned(),
					Some(other) => format!("No transcript: {other}"),
				})
			})
		}
		None => {
			audio
				.as_deref()
				.and_then(|audio| audio.strip_prefix("not kept: "))
				.map(|why| words::snippet(why, TEXT).unwrap_or_else(|| why.to_owned()))
		}
	};
	row.play.clone_from(&clip.map(|clip| clip.id.to_string()));
	if let Some(clip_id) = clip_id
		&& !row.ids.contains(&clip_id)
	{
		row.ids.push(clip_id);
	}
}

/// A record id kept in another record's data. The data holds it as JSON,
/// which is not how ids display, so it is parsed to compare.
fn linked(record: &ServedRecord, key: &str) -> Option<RecordId> {
	string(record, key).and_then(|id| id.parse().ok())
}

/// A clip's transcript without the title it starts with.
fn transcript(clip: &ServedRecord) -> Option<String> {
	let text = clip.text.as_deref()?;
	let rest = match string(clip, "title") {
		Some(title) => text.strip_prefix(title.as_str()).unwrap_or(text),
		None => text,
	}
	.trim();
	(!rest.is_empty())
		.then(|| words::snippet(rest, TEXT))
		.flatten()
}

fn duration(start: Timestamp, end: Option<Timestamp>) -> Option<String> {
	let end = end?;
	(end > start).then(|| words::duration(end.duration_since(start)))
}

fn hour(at: Timestamp, tz: &TimeZone) -> u8 {
	u8::try_from(at.to_zoned(tz.clone()).hour()).unwrap_or(0)
}

fn row(
	record: &ServedRecord,
	kind: HistoryKind,
	devices: &[HistoryDevice],
	tz: &TimeZone,
) -> HistoryRow {
	HistoryRow {
		ids: vec![record.id.to_string()],
		kind,
		title: title(record, kind),
		time: words::clock(record.start, tz),
		duration: duration(record.start, record.end),
		text: text(record, kind),
		source: source(record, devices),
		hour: hour(record.start, tz),
		full: (kind == HistoryKind::Speech)
			.then(|| full(record.text.as_deref().unwrap_or_default()))
			.flatten(),
		play: if kind == HistoryKind::Speech {
			sound(record).map(|(from, to)| play_sound(from, to))
		} else {
			(kind == HistoryKind::Moment && record.media.is_some()).then(|| record.id.to_string())
		},
		badge: None,
	}
}

/// All of `text`, when a row's short line leaves some of it out.
fn full(text: &str) -> Option<String> {
	let text = text.trim();
	(text.chars().count() > TEXT).then(|| text.to_owned())
}

/// Whether a transcript is a minute of the rolling buffer written down,
/// rather than something said at one moment.
fn from_the_buffer(record: &ServedRecord) -> bool {
	record.stream.as_str() == "audio.transcript"
		&& string(record, "source_stream").as_deref() == Some("audio.buffer")
}

/// The span of a transcript whose sound was kept.
fn sound(record: &ServedRecord) -> Option<(Timestamp, Timestamp)> {
	let kept = string(record, "sound").as_deref() == Some("kept");
	let end = record.end.filter(|end| *end > record.start)?;
	kept.then_some((record.start, end))
}

/// What the window sends back to play a stretch of kept sound.
fn play_sound(from: Timestamp, to: Timestamp) -> String {
	format!("{SOUND}{from}/{to}")
}

/// The stretch of kept sound a row asked to play, if that is what it named.
pub fn kept_sound(play: &str) -> Option<(Timestamp, Timestamp)> {
	let (from, to) = play.strip_prefix(SOUND)?.split_once('/')?;
	let (from, to) = (from.parse().ok()?, to.parse().ok()?);
	(from < to).then_some((from, to))
}

/// A run of speech: minutes of the rolling buffer written down one after
/// another.
struct Speech {
	device: DeviceId,
	ids: Vec<String>,
	earliest: Timestamp,
	latest: Timestamp,
	/// When, from which input, and what, newest first.
	turns: Vec<(Timestamp, Option<String>, String)>,
	sound: Option<(Timestamp, Timestamp)>,
}

impl Speech {
	fn new(record: &ServedRecord) -> Self {
		let mut run = Self {
			device: record.device,
			ids: Vec::new(),
			earliest: record.start,
			latest: record.end.unwrap_or(record.start),
			turns: Vec::new(),
			sound: None,
		};
		run.add(record);
		run
	}

	/// Whether an older record carries on this run. A run stays inside the
	/// hour it is listed under.
	fn takes(&self, record: &ServedRecord, tz: &TimeZone) -> bool {
		let end = record.end.unwrap_or(record.start);
		self.device == record.device
			&& self.earliest.duration_since(end) <= SPEECH_GAP
			&& self.latest.duration_since(record.start) <= SPEECH_RUN
			&& hour(record.start, tz) == hour(self.earliest, tz)
	}

	fn add(&mut self, record: &ServedRecord) {
		self.ids.push(record.id.to_string());
		self.earliest = self.earliest.min(record.start);
		self.latest = self.latest.max(record.end.unwrap_or(record.start));
		if let Some(text) = record.text.as_deref().map(str::trim)
			&& !text.is_empty()
		{
			self.turns
				.push((record.start, source(record, &[]), text.to_owned()));
		}
		if let Some((from, to)) = sound(record) {
			self.sound = Some(self.sound.map_or((from, to), |(earliest, latest)| {
				(earliest.min(from), latest.max(to))
			}));
		}
	}

	fn row(mut self, tz: &TimeZone) -> HistoryRow {
		self.turns.sort_by_key(|(at, ..)| *at);
		let mut sources: Vec<&str> = Vec::new();
		for source in self
			.turns
			.iter()
			.filter_map(|(_, source, _)| source.as_deref())
		{
			if !sources.contains(&source) {
				sources.push(source);
			}
		}
		// One paragraph for as long as one input kept talking, named only
		// when there were two.
		let mut said = String::new();
		let mut last = None;
		for (_, source, text) in &self.turns {
			if last == Some(source) {
				said.push(' ');
			} else {
				if last.is_some() {
					said.push_str("\n\n");
				}
				if let Some(source) = source.as_ref().filter(|_| sources.len() > 1) {
					said.push_str(source);
					said.push_str(": ");
				}
			}
			said.push_str(text);
			last = Some(source);
		}
		let (from, to) = (
			words::clock(self.earliest, tz),
			words::clock(self.latest, tz),
		);
		HistoryRow {
			kind: HistoryKind::Speech,
			title: "Speech".to_owned(),
			time: if from == to {
				from
			} else {
				format!("{from} – {to}")
			},
			duration: duration(self.earliest, Some(self.latest)),
			text: words::snippet(&said, TEXT),
			full: full(&said),
			source: match sources.as_slice() {
				[] => None,
				[only] => Some((*only).to_owned()),
				_ => Some("Microphone and computer audio".to_owned()),
			},
			hour: hour(self.earliest, tz),
			play: self.sound.map(|(from, to)| play_sound(from, to)),
			badge: None,
			ids: self.ids,
		}
	}
}

/// A run of screenshots of one app.
struct Fold {
	app: String,
	device: DeviceId,
	ids: Vec<String>,
	earliest: Timestamp,
	latest: Timestamp,
	/// The newest frame's text, which shows what the run ended on.
	text: Option<String>,
	first: ServedRecord,
}

impl Fold {
	fn new(record: &ServedRecord, app: String) -> Self {
		Self {
			app,
			device: record.device,
			ids: vec![record.id.to_string()],
			earliest: record.start,
			latest: record.end.unwrap_or(record.start),
			text: text(record, HistoryKind::Screen),
			first: record.clone(),
		}
	}

	fn add(&mut self, record: &ServedRecord) {
		self.ids.push(record.id.to_string());
		self.earliest = self.earliest.min(record.start);
		if self.text.is_none() {
			self.text = text(record, HistoryKind::Screen);
		}
	}

	fn row(self, devices: &[HistoryDevice], tz: &TimeZone) -> HistoryRow {
		let count = self.ids.len();
		let title = if self.app.is_empty() {
			"Screen".to_owned()
		} else {
			self.app.clone()
		};
		let title = if count == 1 {
			title
		} else {
			format!("{title} · {count} screenshots")
		};
		let (from, to) = (
			words::clock(self.earliest, tz),
			words::clock(self.latest, tz),
		);
		HistoryRow {
			ids: self.ids,
			kind: HistoryKind::Screen,
			title,
			time: if count == 1 || from == to {
				from
			} else {
				format!("{from} – {to}")
			},
			duration: None,
			text: self.text,
			full: None,
			source: source(&self.first, devices),
			hour: hour(self.earliest, tz),
			play: None,
			badge: None,
		}
	}
}

/// What a delete came to: "Deleted 3 items" or "Nothing to delete".
pub fn deleted(records: usize, media: usize) -> String {
	match (records, media) {
		(0, _) => "Nothing was there to delete".to_owned(),
		(1, 0) => "Deleted 1 item".to_owned(),
		(n, 0) => format!("Deleted {n} items"),
		(1, 1) => "Deleted 1 item and its recording".to_owned(),
		(n, 1) => format!("Deleted {n} items and 1 file"),
		(n, m) => format!("Deleted {n} items and {m} files"),
	}
}

#[cfg(test)]
mod tests {
	use quant_core::RecordId;

	use super::*;

	fn mac() -> DeviceId {
		static MAC: std::sync::OnceLock<DeviceId> = std::sync::OnceLock::new();
		*MAC.get_or_init(DeviceId::new)
	}

	fn tz() -> TimeZone {
		TimeZone::get("Europe/London").unwrap()
	}

	fn at(text: &str) -> Timestamp {
		text.parse::<jiff::civil::DateTime>()
			.unwrap()
			.to_zoned(tz())
			.unwrap()
			.timestamp()
	}

	fn record(stream: &str, start: &str, app: Option<&str>, text: Option<&str>) -> ServedRecord {
		let mut data = serde_json::Map::new();
		if let Some(app) = app {
			data.insert("app".into(), app.into());
		}
		ServedRecord {
			id: RecordId::new(),
			stream: stream.parse().unwrap(),
			device: mac(),
			start: at(start),
			end: None,
			text: text.map(str::to_owned),
			snippet: None,
			data,
			media: None,
		}
	}

	fn history(records: Vec<ServedRecord>) -> History {
		History {
			from: at("2026-12-02T00:00"),
			to: at("2026-12-02T18:00"),
			records,
			truncated: false,
			counts: vec![quant_api::StreamTally {
				stream: "audio.buffer".into(),
				count: 60,
			}],
			buckets: vec![0; 18],
			devices: Vec::new(),
		}
	}

	#[test]
	fn ranges_follow_the_local_day_and_never_pass_now() {
		let now = at("2026-12-02T14:30");
		let (from, to) = range(Span::Day { day: 0, hour: None }, now, &tz()).unwrap();
		assert_eq!(from, at("2026-12-02T00:00"));
		assert_eq!(to, now);
		let (from, to) = range(
			Span::Day {
				day: 1,
				hour: Some(9),
			},
			now,
			&tz(),
		)
		.unwrap();
		assert_eq!((from, to), (at("2026-12-01T09:00"), at("2026-12-01T10:00")));
		assert!(
			range(
				Span::Day {
					day: 0,
					hour: Some(20)
				},
				now,
				&tz()
			)
			.is_none(),
			"an hour still to come has nothing to delete"
		);
		let (from, to) = range(Span::Recent { minutes: 15 }, now, &tz()).unwrap();
		assert_eq!((from, to), (at("2026-12-02T14:15"), now));
		assert_eq!(day_label(0, now, &tz()), "Today");
		assert_eq!(day_label(2, now, &tz()), "Monday 30 November");
	}

	#[test]
	fn consecutive_screenshots_of_one_app_fold_into_one_row() {
		let now = at("2026-12-02T18:00");
		let records = vec![
			record(
				"audio.transcript",
				"2026-12-02T14:40",
				None,
				Some("ship it on friday"),
			),
			record(
				"screen.frame",
				"2026-12-02T14:20",
				Some("Safari"),
				Some("Quarterly budget"),
			),
			record("screen.frame", "2026-12-02T14:12", Some("Safari"), None),
			record("screen.frame", "2026-12-02T14:02", Some("Safari"), None),
			record("screen.frame", "2026-12-02T13:00", Some("Safari"), None),
			record("screen.frame", "2026-12-02T12:59", Some("Zed"), None),
		];
		let view = view(HistoryQuery::default(), &history(records), now, &tz());
		let titles: Vec<_> = view.rows.iter().map(|r| r.title.as_str()).collect();
		assert_eq!(
			titles,
			["Speech", "Safari · 3 screenshots", "Safari", "Zed"]
		);
		let safari = &view.rows[1];
		assert_eq!(safari.ids.len(), 3);
		assert_eq!(safari.time, "14:02 – 14:20");
		assert_eq!(safari.text.as_deref(), Some("Quarterly budget"));
		assert_eq!(safari.hour, 14);
		assert_eq!(view.rows[0].text.as_deref(), Some("ship it on friday"));
		assert_eq!(view.total, 60);
		assert_eq!(view.day_label, "Today");
	}

	/// A minute of the rolling buffer, written down.
	fn said(start: &str, source: &str, text: &str) -> ServedRecord {
		let mut record = record("audio.transcript", start, None, Some(text));
		record.end = Some(record.start + SignedDuration::from_secs(50));
		record.data.insert("source".into(), source.into());
		record
			.data
			.insert("source_stream".into(), "audio.buffer".into());
		record
	}

	#[test]
	fn a_conversation_is_one_row_whatever_the_screen_did() {
		let now = at("2026-12-02T18:00");
		let shot = |start| record("screen.frame", start, Some("Safari"), None);
		let records = vec![
			said("2026-12-02T14:12", "microphone", "Friday then."),
			shot("2026-12-02T14:11"),
			said(
				"2026-12-02T14:10",
				"computer audio",
				"Can we ship on Friday?",
			),
			shot("2026-12-02T14:09"),
			said("2026-12-02T14:09", "microphone", "And the tests?"),
			said("2026-12-02T14:08", "microphone", "The build is green."),
			// Ten minutes after the run's end, and in the hour before.
			said("2026-12-02T14:01", "microphone", "Morning."),
			said("2026-12-02T13:59", "microphone", "Is this on?"),
		];
		let ids: Vec<_> = records.iter().map(|r| r.id.to_string()).collect();
		let page = history(records);
		let view = view(HistoryQuery::default(), &page, now, &tz());
		let titles: Vec<_> = view
			.rows
			.iter()
			.map(|r| (r.title.as_str(), r.time.as_str(), r.hour))
			.collect();
		assert_eq!(
			titles,
			[
				("Speech", "14:08 – 14:12", 14),
				("Safari · 2 screenshots", "14:09 – 14:11", 14),
				("Speech", "14:01", 14),
				("Speech", "13:59", 13),
			]
		);
		let talk = &view.rows[0];
		assert_eq!(
			talk.ids,
			[&ids[0], &ids[2], &ids[4], &ids[5]].map(Clone::clone)
		);
		assert_eq!(
			talk.text.as_deref(),
			Some(
				"Microphone: The build is green. And the tests? Computer audio: Can we ship on \
				 Friday? Microphone: Friday then."
			)
		);
		assert_eq!(talk.full, None);
		assert_eq!(
			talk.source.as_deref(),
			Some("Microphone and computer audio")
		);
		assert_eq!(talk.play, None);

		// A search shows the minutes that matched.
		let query = HistoryQuery {
			search: "friday".into(),
			..HistoryQuery::default()
		};
		assert_eq!(super::view(query, &page, now, &tz()).rows.len(), 8);
	}

	#[test]
	fn long_speech_reads_in_full_and_plays_what_was_kept() {
		let now = at("2026-12-02T18:00");
		let long = "word ".repeat(100);
		let mut kept = said("2026-12-02T14:02", "microphone", &long);
		kept.data.insert("sound".into(), "kept".into());
		let page = history(vec![
			said("2026-12-02T14:04", "microphone", "no sound here"),
			kept.clone(),
		]);
		let view = view(HistoryQuery::default(), &page, now, &tz());
		assert_eq!(view.rows.len(), 1);
		let row = &view.rows[0];
		assert!(row.text.as_deref().unwrap().ends_with('…'));
		assert!(row.full.as_deref().unwrap().ends_with("no sound here"));
		assert_eq!(row.source.as_deref(), Some("Microphone"));
		assert_eq!(
			kept_sound(row.play.as_deref().unwrap()),
			Some((kept.start, kept.end.unwrap()))
		);
		assert_eq!(kept_sound(&kept.id.to_string()), None);
		assert_eq!(kept_sound("sound:yesterday/today"), None);
	}

	#[test]
	fn rows_name_calls_places_and_other_devices() {
		let now = at("2026-12-02T18:00");
		let mut call = record(
			"comms.call",
			"2026-12-02T10:00",
			Some("Zoom"),
			Some("hello"),
		);
		call.end = Some(at("2026-12-02T10:25"));
		let mut place = record("location.fix", "2026-12-02T09:00", None, None);
		place.data.insert("lat".into(), 51.5.into());
		place.data.insert("lon".into(), (-0.12).into());
		place.device = DeviceId::new();
		let mut page = history(vec![call, place.clone()]);
		page.devices.push(HistoryDevice {
			id: place.device,
			name: "Pixel".into(),
			platform: "android".into(),
		});
		let view = view(HistoryQuery::default(), &page, now, &tz());
		assert_eq!(view.rows[0].title, "Call on Zoom");
		assert_eq!(view.rows[0].duration.as_deref(), Some("25 min"));
		assert_eq!(view.rows[0].kind, HistoryKind::Call);
		assert_eq!(view.rows[0].source, None);
		assert_eq!(view.rows[1].title, "Location");
		assert_eq!(view.rows[1].text.as_deref(), Some("51.5000, -0.1200"));
		assert_eq!(view.rows[1].source.as_deref(), Some("Phone"));
	}

	#[test]
	fn imported_visits_and_trips_read_as_places() {
		let now = at("2026-12-02T18:00");
		let imported = |stream: &str, fields: &[(&str, serde_json::Value)]| {
			let mut record = record(stream, "2019-05-20T09:00", None, None);
			record.end = Some(at("2019-05-20T10:30"));
			record.data.insert("source".into(), "google-maps".into());
			for (key, value) in fields {
				record.data.insert((*key).to_owned(), value.clone());
			}
			record
		};
		let page = history(vec![
			imported(
				"location.visit",
				&[
					("place", "National Gallery".into()),
					("address", "Trafalgar Square, London".into()),
					("lat", 51.5.into()),
					("lon", (-0.12).into()),
				],
			),
			imported(
				"location.visit",
				&[
					("place", "Unnamed place 3f9a1c".into()),
					("lat", 51.5.into()),
					("lon", (-0.12).into()),
				],
			),
			imported(
				"location.trip",
				&[("mode", "walking".into()), ("distance_m", 2160.0.into())],
			),
			imported(
				"location.trip",
				&[
					("mode", "bus".into()),
					("distance_m", 12_400.0.into()),
					("line", "176".into()),
				],
			),
			imported("location.trip", &[("mode", "sailing".into())]),
			imported("location.trip", &[("mode", "unknown".into())]),
		]);
		let day = find_day("20 May 2019", now, &tz()).unwrap();
		let query = HistoryQuery {
			day,
			..HistoryQuery::default()
		};
		let view = view(query, &page, now, &tz());
		assert_eq!(view.day_label, "Monday 20 May 2019");
		let rows: Vec<_> = view
			.rows
			.iter()
			.map(|row| (row.title.as_str(), row.text.as_deref()))
			.collect();
		assert_eq!(
			rows,
			[
				("National Gallery", Some("Trafalgar Square, London")),
				("Unnamed place 3f9a1c", Some("51.5000, -0.1200")),
				("Walked 2.2 km", None),
				("Travelled by bus 12 km", Some("Line 176")),
				("Sailing", None),
				("Travelled", None),
			]
		);
		for row in &view.rows {
			assert_eq!(row.kind, HistoryKind::Place);
			assert_eq!(row.source.as_deref(), Some("Google Maps"));
			assert_eq!(row.duration.as_deref(), Some("1 h 30 min"));
		}
	}

	#[test]
	fn a_typed_date_finds_its_day() {
		let now = at("2026-12-02T18:00");
		let find = |typed: &str| find_day(typed, now, &tz());
		assert_eq!(find("2026-12-02"), Ok(0));
		assert_eq!(find("1 December 2026"), Ok(1));
		for typed in [
			"2019-05-20",
			"20 May 2019",
			" 20  may 2019 ",
			"May 20, 2019",
		] {
			let day = find(typed).unwrap();
			assert_eq!(day_label(day, now, &tz()), "Monday 20 May 2019", "{typed}");
		}
		assert_eq!(find("May 2019"), find("2019-05-01"));
		assert_eq!(find("Sep 2019"), find("2019-09-01"));
		assert_eq!(find("2019"), find("2019-01-01"));
		assert_eq!(find("2026-12-03").unwrap_err(), "That day hasn't come yet");
		for typed in [
			"",
			"soon",
			"20 May",
			"20 May 19",
			"20/05/2019",
			"2019-13-01",
			"32 May 2019",
		] {
			assert!(find(typed).unwrap_err().contains("2019-05-20"), "{typed}");
		}
	}

	#[test]
	fn a_call_and_its_kept_audio_are_one_row() {
		let now = at("2026-12-02T18:00");
		let mut call = record(
			"comms.call",
			"2026-12-02T10:00",
			Some("FaceTime"),
			Some("Call on FaceTime"),
		);
		call.end = Some(at("2026-12-02T10:30"));
		call.data.insert("keep_audio".into(), true.into());
		let mut clip = record(
			"audio.clip",
			"2026-12-02T09:59",
			None,
			Some("Call on FaceTime\n\nwe agreed to move the launch"),
		);
		clip.data.insert("title".into(), "Call on FaceTime".into());
		// As the daemon writes them: ids as JSON.
		clip.data
			.insert("call".into(), serde_json::to_value(call.id).unwrap());
		clip.media = Some(quant_core::MediaRef::of(b"call", "audio/mp4"));
		call.data
			.insert("clip".into(), serde_json::to_value(clip.id).unwrap());
		call.data.insert("audio".into(), "kept".into());
		let moment = record("audio.clip", "2026-12-02T09:00", None, Some("Idea"));
		let page = history(vec![call.clone(), clip.clone(), moment]);

		let everything = view(HistoryQuery::default(), &page, now, &tz());
		assert_eq!(everything.rows.len(), 2);
		let row = &everything.rows[0];
		assert_eq!(row.title, "Call on FaceTime");
		assert_eq!(row.text.as_deref(), Some("we agreed to move the launch"));
		assert_eq!(row.badge.as_deref(), Some("Recorded"));
		assert_eq!(row.play, Some(clip.id.to_string()));
		assert_eq!(row.ids, vec![call.id.to_string(), clip.id.to_string()]);

		// The Calls filter fetches clips to show transcripts, but lists calls.
		let calls = view(
			HistoryQuery {
				filter: HistoryFilter::Calls,
				..HistoryQuery::default()
			},
			&page,
			now,
			&tz(),
		);
		assert_eq!(calls.rows.len(), 1);

		// A call whose audio could not be kept says why.
		let mut missed = call.clone();
		missed.data.remove("clip");
		missed.data.insert(
			"audio".into(),
			"not kept: Rewind had no audio for this call".into(),
		);
		let alone = view(HistoryQuery::default(), &history(vec![missed]), now, &tz());
		assert_eq!(alone.rows[0].badge.as_deref(), Some("Not recorded"));
		assert_eq!(
			alone.rows[0].text.as_deref(),
			Some("Rewind had no audio for this call")
		);
		assert_eq!(alone.rows[0].play, None);
	}

	#[test]
	fn words_for_deleting() {
		assert_eq!(deleted(0, 0), "Nothing was there to delete");
		assert_eq!(deleted(1, 1), "Deleted 1 item and its recording");
		assert_eq!(deleted(12, 3), "Deleted 12 items and 3 files");
		assert_eq!(reading_title("health.heart_rate"), "Heart rate");
	}
}
