//! Finds Google Maps location history in files, folders and Takeout zips, and
//! sends what is new to the vault. [`quant_timeline`] reads the files.

use std::fs::File;
use std::io::BufReader;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;

use jiff::Timestamp;
use quant_api::IngestRecords;
use quant_api::IngestSeries;
use quant_api::Ingested;
use quant_timeline::Coverage;
use quant_timeline::DEVICE_NAME;
use quant_timeline::History;
use quant_timeline::Positions;
use quant_timeline::SOURCE;
use quant_timeline::Timeline;
use quant_timeline::Window;
use serde::Deserialize;

use crate::BATCH;
use crate::ImportError;
use crate::ImportReport;
use crate::Importer;
use crate::RATE_PAUSE;
use crate::patiently;
use crate::state_file;
use crate::watermark;
use crate::watermark::Checkpoint;

/// Positions per ingest request.
const ROWS: usize = 50_000;
/// Exports are read in large steps; `Records.json` can pass a gigabyte.
const BUFFER: usize = 1 << 20;
/// Folders inside folders to look through. Takeout nests four deep.
const DEPTH: usize = 8;

/// Options for one Google Maps import.
#[derive(Clone, Debug, Default)]
pub struct GoogleMapsOptions {
	/// Export files, folders holding them, and Takeout zips.
	pub paths: Vec<PathBuf>,
	/// Import from this time (inclusive).
	pub since: Option<Timestamp>,
	/// Import up to this time (inclusive).
	pub until: Option<Timestamp>,
	/// Send everything, also what an earlier import brought in: for after it
	/// was deleted from the vault.
	pub again: bool,
	/// Count and print what would be imported, without writing anything.
	pub dry_run: bool,
}

/// What a Google Maps import read and stored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoogleMapsReport {
	/// What was stored. Positions count one each.
	pub import: ImportReport,
	/// Files that held location history.
	pub files: usize,
	/// Entries told by more than one of the files, taken once.
	pub repeated: usize,
	/// Entries without a usable time or position.
	pub unusable: usize,
	/// Files in a folder or zip that could not be read, and why.
	pub problems: Vec<String>,
}

/// This importer has only ever kept one kind of checkpoint.
#[derive(Deserialize)]
enum NoLegacy {}

impl Importer {
	/// Import Google Maps location history from exports on this computer.
	pub async fn google_maps(
		&mut self,
		options: GoogleMapsOptions,
	) -> Result<GoogleMapsReport, ImportError> {
		// One checkpoint for every export: they all tell of the same life.
		let state_path = state_file(&self.state_dir, SOURCE, "", &self.vault_id);
		let covered = match Checkpoint::<Coverage, NoLegacy>::load(&state_path)? {
			Some(state) => state.migrate(|never| match never {}),
			None => Coverage::default(),
		};
		let GoogleMapsOptions {
			paths,
			since,
			until,
			again,
			dry_run,
		} = options;
		let (found, history) = tokio::task::spawn_blocking(move || {
			let mut found = Found::default();
			for path in &paths {
				found.path(path)?;
			}
			let timeline = std::mem::take(&mut found.timeline);
			let nothing = Coverage::default();
			let covered = if again { &nothing } else { &covered };
			let history = timeline.finish(covered, Window { since, until });
			Ok::<_, ImportError>((found, history))
		})
		.await
		.map_err(ImportError::message)??;

		if found.files == 0 {
			return Err(ImportError::Other(match found.problems.first() {
				Some(problem) => problem.clone(),
				None => {
					"no Google Maps location history there. Export it from the phone first: on \
					 Android, Settings > Location > Location services > Timeline > Export Timeline \
					 data; on iPhone, Google Maps > your picture > Settings > Location & privacy > \
					 Export Timeline data"
						.into()
				}
			}));
		}
		let mut report = GoogleMapsReport {
			files: found.files,
			problems: found.problems,
			unusable: history.unusable,
			..GoogleMapsReport::default()
		};
		for (stream, tally) in history.tallies() {
			report.repeated += tally.repeated;
			report.import.duplicate += tally.known;
			if tally.new + tally.known > 0 {
				report
					.import
					.counts
					.insert(stream.to_owned(), tally.new + tally.known);
			}
		}
		if let Some((from, to)) = history.span() {
			(report.import.from, report.import.to) = (Some(from), Some(to));
		}
		if !dry_run && !history.is_empty() {
			self.send(&history, &mut report.import).await?;
			watermark::save(&state_path, &history.coverage)?;
		}
		Ok(report)
	}

	async fn send(
		&mut self,
		history: &History,
		report: &mut ImportReport,
	) -> Result<(), ImportError> {
		for records in history.records.chunks(BATCH) {
			let request = IngestRecords {
				records: records.to_vec(),
				device_name: Some(DEVICE_NAME.into()),
				platform: Some(SOURCE.into()),
			};
			let Ingested { stored, duplicate } =
				patiently(RATE_PAUSE, || self.client.ingest_records(&request)).await?;
			report.stored += stored;
			report.duplicate += duplicate;
			self.report_progress(report);
		}

		// Each request names one device, so a change of phone starts another.
		let mut request = IngestSeries {
			batches: Vec::new(),
			device_name: None,
			platform: Some(SOURCE.into()),
		};
		let mut rows = 0;
		for Positions { device_name, batch } in history.positions() {
			let full = rows + batch.len() > ROWS;
			let other = request
				.batches
				.first()
				.is_some_and(|first| first.device != batch.device);
			if full || other {
				self.send_positions(&mut request, report).await?;
				rows = 0;
			}
			rows += batch.len();
			request.device_name = Some(device_name);
			request.batches.push(batch);
		}
		self.send_positions(&mut request, report).await
	}

	async fn send_positions(
		&mut self,
		request: &mut IngestSeries,
		report: &mut ImportReport,
	) -> Result<(), ImportError> {
		if request.batches.is_empty() {
			return Ok(());
		}
		let Ingested { duplicate, .. } =
			patiently(RATE_PAUSE, || self.client.ingest_series(request)).await?;
		// The answer counts batches. Duplicates are what an interrupted import
		// got through before it stopped, and so come first.
		for (index, batch) in request.batches.drain(..).enumerate() {
			if index < duplicate {
				report.duplicate += batch.len();
			} else {
				report.stored += batch.len();
			}
		}
		self.report_progress(report);
		Ok(())
	}
}

/// Location history found so far.
#[derive(Default)]
struct Found {
	timeline: Timeline,
	files: usize,
	problems: Vec<String>,
}

impl Found {
	/// Read a path the owner named, which must be there and be readable.
	fn path(&mut self, path: &Path) -> Result<(), ImportError> {
		let named = |error: String| ImportError::Other(format!("{}: {error}", path.display()));
		let about = std::fs::metadata(path).map_err(|error| named(error.to_string()))?;
		if about.is_dir() {
			self.folder(path, DEPTH);
			return Ok(());
		}
		if is(path, "zip") {
			return self.zip(path).map_err(named);
		}
		let file = File::open(path).map_err(|error| named(error.to_string()))?;
		if self.json(file).map_err(named)? {
			Ok(())
		} else {
			Err(named(
				"this is not a Google Maps location history export".into(),
			))
		}
	}

	/// Look through a folder for exports. Google translates the names inside a
	/// Takeout, so every JSON file is tried and the others are passed over.
	fn folder(&mut self, folder: &Path, depth: usize) {
		let entries = match std::fs::read_dir(folder) {
			Ok(entries) => entries,
			Err(error) => {
				self.problem(folder, &error.to_string());
				return;
			}
		};
		let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
		paths.sort();
		for path in paths {
			// Links are not followed, so a folder cannot lead back to itself.
			let Ok(about) = std::fs::symlink_metadata(&path) else {
				continue;
			};
			let read = if about.is_dir() {
				if depth > 0 {
					self.folder(&path, depth - 1);
				}
				continue;
			} else if !about.is_file() {
				continue;
			} else if is(&path, "zip") {
				self.zip(&path)
			} else if is(&path, "json") {
				File::open(&path)
					.map_err(|error| error.to_string())
					.and_then(|file| self.json(file).map(|_| ()))
			} else {
				continue;
			};
			if let Err(error) = read {
				self.problem(&path, &error);
			}
		}
	}

	/// Read the exports inside a zip without unpacking it.
	fn zip(&mut self, path: &Path) -> Result<(), String> {
		let file = File::open(path).map_err(|error| error.to_string())?;
		let mut archive =
			zip::ZipArchive::new(BufReader::new(file)).map_err(|error| error.to_string())?;
		for index in 0..archive.len() {
			let entry = match archive.by_index(index) {
				Ok(entry) => entry,
				Err(error) => {
					self.problem(path, &error.to_string());
					continue;
				}
			};
			let Ok(inside) = entry.name().map(|name| PathBuf::from(name.as_ref())) else {
				continue;
			};
			if !entry.is_file() || !is(&inside, "json") {
				continue;
			}
			if let Err(error) = self.json(entry) {
				self.problem(&path.join(inside), &error);
			}
		}
		Ok(())
	}

	fn json(&mut self, input: impl Read) -> Result<bool, String> {
		let recognised = self
			.timeline
			.read(BufReader::with_capacity(BUFFER, input))
			.map_err(|error| error.to_string())?;
		self.files += usize::from(recognised);
		Ok(recognised)
	}

	fn problem(&mut self, path: &Path, error: &str) {
		self.problems.push(format!("{}: {error}", path.display()));
	}
}

/// Whether a path has this extension, in any case.
fn is(path: &Path, extension: &str) -> bool {
	path.extension()
		.is_some_and(|found| found.eq_ignore_ascii_case(extension))
}
