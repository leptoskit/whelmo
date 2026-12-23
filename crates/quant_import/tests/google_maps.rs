//! Google Maps imports against a live daemon: files, folders and zips, and
//! what a second import adds. The places are made up.

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use jiff::Timestamp;
use quant_api::ApproveRequest;
use quant_api::ClientKind;
use quant_client::Client;
use quant_client::Endpoint;
use quant_client::Identity;
use quant_client::OwnerSession;
use quant_core::Record;
use quant_core::TimeRange;
use quant_crypto::KdfParams;
use quant_daemon::State;
use quant_import::GoogleMapsOptions;
use quant_import::GoogleMapsReport;
use quant_import::ImportError;
use quant_import::Importer;
use quant_store::RecordQuery;
use quant_store::Selector;
use quant_store::Vault;
use quant_store::VaultPaths;
use serde_json::json;

const PASS: &str = "correct horse battery staple";

/// `Timeline.json` from an Android phone: one visit, one trip and a path for
/// each of the first `days` days of June 2025.
fn phone_export(days: u32) -> String {
	let segments: Vec<_> = (1..=days)
		.flat_map(|day| {
			let at = |time: &str| format!("2025-06-{day:02}T{time}:00.000Z");
			[
				json!({
					"startTime": at("08:00"), "endTime": at("08:30"),
					"activity": {
						"start": { "latLng": "51.5007292°, -0.1246254°" },
						"end": { "latLng": "51.5089300°, -0.1282990°" },
						"distanceMeters": 1200.0,
						"topCandidate": { "type": "WALKING" },
					},
				}),
				json!({
					"startTime": at("08:30"), "endTime": at("17:00"),
					"visit": { "topCandidate": {
						"placeId": "ChIJgallery", "semanticType": "UNKNOWN",
						"placeLocation": { "latLng": "51.5089300°, -0.1282990°" },
					} },
				}),
				json!({
					"startTime": at("08:00"), "endTime": at("10:00"),
					"timelinePath": [
						{ "point": "51.5007292°, -0.1246254°", "time": at("08:01") },
						{ "point": "51.5050000°, -0.1260000°", "time": at("08:16") },
					],
				}),
			]
		})
		.collect();
	json!({ "semanticSegments": segments, "rawSignals": [] }).to_string()
}

/// A folder laid out as Takeout does, with other products' files around it.
fn takeout(root: &Path) {
	let history = root.join("Takeout/Location History (Timeline)");
	let months = history.join("Semantic Location History/2021");
	std::fs::create_dir_all(&months).unwrap();
	std::fs::write(
		history.join("Records.json"),
		json!({ "locations": [
			{ "latitudeE7": 515_007_292, "longitudeE7": -1_246_254, "accuracy": 20,
			  "deviceTag": 111, "timestamp": "2021-05-03T09:00:00Z" },
			{ "latitudeE7": 515_007_300, "longitudeE7": -1_246_300, "accuracy": 18,
			  "deviceTag": 111, "timestamp": "2021-05-03T09:02:00Z" },
			{ "latitudeE7": 515_100_000, "longitudeE7": -1_300_000, "accuracy": 40,
			  "deviceTag": 222, "timestamp": "2021-05-03T09:03:00Z" },
		] })
		.to_string(),
	)
	.unwrap();
	std::fs::write(
		months.join("2021_MAY.json"),
		json!({ "timelineObjects": [ { "placeVisit": {
			"location": { "latitudeE7": 515_089_300, "longitudeE7": -1_282_990,
				"placeId": "ChIJgallery", "name": "National Gallery",
				"address": "Trafalgar Square\nLondon" },
			"duration": { "startTimestamp": "2021-05-03T10:00:00Z",
				"endTimestamp": "2021-05-03T12:30:00Z" },
		} } ] })
		.to_string(),
	)
	.unwrap();
	std::fs::write(
		history.join("Settings.json"),
		json!({ "deviceSettings": [ { "deviceTag": 111, "devicePrettyName": "Pixel 4" } ] })
			.to_string(),
	)
	.unwrap();
	std::fs::write(root.join("Takeout/archive_browser.html"), "<html>").unwrap();
	std::fs::write(root.join("Takeout/Playlists.json"), r#"["one", "two"]"#).unwrap();
}

struct Harness {
	state: Arc<State>,
	importer: Importer,
}

async fn start(dir: &Path, scope: &str) -> Harness {
	let paths = VaultPaths::new(dir.join("v"));
	let state = Arc::new(
		State::new(Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap()).unwrap(),
	);
	let socket = paths.socket();
	let serving = Arc::clone(&state);
	let path = socket.clone();
	tokio::spawn(async move {
		quant_daemon::serve_socket(serving, &path, std::future::pending())
			.await
			.unwrap();
	});
	while !socket.exists() {
		tokio::time::sleep(std::time::Duration::from_millis(5)).await;
	}
	let endpoint = Endpoint::Unix(socket);
	let mut client = Client::new(endpoint.clone(), Identity::generate("importer"));
	let pairing = client.pair(ClientKind::Device, &[], None).await.unwrap();
	OwnerSession::open(endpoint, PASS)
		.await
		.unwrap()
		.approve(&ApproveRequest {
			client: pairing.pairing_code,
			scopes: Some(vec![scope.into()]),
			label: None,
			lookback_hours: None,
			expires_in_hours: None,
			limits: None,
			unredacted: false,
			deny_classes: None,
		})
		.await
		.unwrap();
	let importer = Importer::new(client, dir.join("state")).await.unwrap();
	Harness { state, importer }
}

impl Harness {
	async fn import(&mut self, path: &Path) -> GoogleMapsReport {
		self.importer.google_maps(options(path)).await.unwrap()
	}

	fn records(&self, stream: &str) -> Vec<Record> {
		self.state
			.vault
			.store
			.records(&RecordQuery::new(
				Selector::stream(stream.parse().unwrap()),
				ever(),
			))
			.unwrap()
	}

	fn positions(&self) -> usize {
		self.state
			.vault
			.store
			.series(&"location.fix".parse().unwrap(), ever(), 100_000)
			.unwrap()
			.iter()
			.map(quant_core::SeriesBatch::len)
			.sum()
	}
}

fn ever() -> TimeRange {
	TimeRange::new(
		"2010-01-01T00:00:00Z".parse::<Timestamp>().unwrap(),
		"2030-01-01T00:00:00Z".parse::<Timestamp>().unwrap(),
	)
	.unwrap()
}

fn options(path: &Path) -> GoogleMapsOptions {
	GoogleMapsOptions {
		paths: vec![path.to_owned()],
		..GoogleMapsOptions::default()
	}
}

#[tokio::test]
async fn a_phone_export_lands_beside_whelmos_own_location_history() {
	let dir = tempfile::tempdir().unwrap();
	let file = dir.path().join("Timeline.json");
	std::fs::write(&file, phone_export(3)).unwrap();
	let mut harness = start(dir.path(), "location:write").await;

	let dry = harness
		.importer
		.google_maps(GoogleMapsOptions {
			dry_run: true,
			..options(&file)
		})
		.await
		.unwrap();
	assert_eq!(dry.import.counts["location.visit"], 3);
	assert_eq!(dry.import.stored, 0);
	assert_eq!(harness.records("location.visit").len(), 0);

	let report = harness.import(&file).await;
	assert_eq!(report.files, 1);
	assert_eq!(report.import.counts["location.visit"], 3);
	assert_eq!(report.import.counts["location.trip"], 3);
	assert_eq!(report.import.counts["location.fix"], 6);
	assert_eq!((report.import.stored, report.import.duplicate), (12, 0));
	assert_eq!(harness.records("location.visit").len(), 3);
	assert_eq!(harness.records("location.trip").len(), 3);
	assert_eq!(harness.positions(), 6);

	// A later export repeats the first days and adds two.
	std::fs::write(&file, phone_export(5)).unwrap();
	let report = harness.import(&file).await;
	assert_eq!((report.import.stored, report.import.duplicate), (8, 12));
	assert_eq!(harness.records("location.visit").len(), 5);
	assert_eq!(harness.positions(), 10);
}

#[tokio::test]
async fn a_lost_checkpoint_or_a_forced_run_stores_nothing_twice() {
	let dir = tempfile::tempdir().unwrap();
	let file = dir.path().join("Timeline.json");
	std::fs::write(&file, phone_export(3)).unwrap();
	let mut harness = start(dir.path(), "location:write").await;
	harness.import(&file).await;

	let again = harness
		.importer
		.google_maps(GoogleMapsOptions {
			again: true,
			..options(&file)
		})
		.await
		.unwrap();
	assert_eq!((again.import.stored, again.import.duplicate), (0, 12));

	std::fs::remove_dir_all(dir.path().join("state")).unwrap();
	let replay = harness.import(&file).await;
	assert_eq!((replay.import.stored, replay.import.duplicate), (0, 12));
	assert_eq!(harness.positions(), 6);
}

#[tokio::test]
async fn the_checkpoint_holds_times_and_no_places() {
	let dir = tempfile::tempdir().unwrap();
	let file = dir.path().join("Timeline.json");
	std::fs::write(&file, phone_export(1)).unwrap();
	let mut harness = start(dir.path(), "location:write").await;
	harness.import(&file).await;
	let kept: Vec<_> = std::fs::read_dir(dir.path().join("state/import"))
		.unwrap()
		.map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
		.collect();
	assert_eq!(kept.len(), 1);
	assert!(
		!kept[0].contains("51.5") && !kept[0].contains("ChIJ"),
		"{}",
		kept[0]
	);
}

#[tokio::test]
async fn a_takeout_folder_and_its_zip_read_the_same() {
	let dir = tempfile::tempdir().unwrap();
	let downloads = dir.path().join("Downloads");
	takeout(&downloads);

	let zipped = dir.path().join("takeout-20210601T000000Z-001.zip");
	let mut zip = zip::ZipWriter::new(std::fs::File::create(&zipped).unwrap());
	let plain = zip::write::SimpleFileOptions::default();
	for name in [
		"Takeout/archive_browser.html",
		"Takeout/Playlists.json",
		"Takeout/Location History (Timeline)/Records.json",
		"Takeout/Location History (Timeline)/Settings.json",
		"Takeout/Location History (Timeline)/Semantic Location History/2021/2021_MAY.json",
	] {
		zip.start_file(name, plain).unwrap();
		zip.write_all(&std::fs::read(downloads.join(name)).unwrap())
			.unwrap();
	}
	zip.finish().unwrap();

	let mut harness = start(dir.path(), "location:write").await;
	let report = harness.import(&downloads).await;
	assert_eq!(report.files, 3);
	assert_eq!(report.problems, Vec::<String>::new());
	assert_eq!(report.import.stored, 4, "one visit and three positions");
	let visit = &harness.records("location.visit")[0];
	assert_eq!(visit.data["place"].as_str(), Some("National Gallery"));

	let names: Vec<_> = harness
		.state
		.vault
		.store
		.series(&"location.fix".parse().unwrap(), ever(), 100)
		.unwrap()
		.iter()
		.map(|batch| {
			harness
				.state
				.vault
				.store
				.device_info(batch.device)
				.unwrap()
				.unwrap()
				.0
		})
		.collect();
	assert!(
		names.contains(&"Google Maps (Pixel 4)".to_owned()),
		"{names:?}"
	);
	assert_eq!(names.len(), 2);

	let report = harness.import(&zipped).await;
	assert_eq!(report.files, 3);
	assert_eq!((report.import.stored, report.import.duplicate), (0, 4));
}

#[tokio::test]
async fn unusable_paths_are_explained() {
	let dir = tempfile::tempdir().unwrap();
	let mut harness = start(dir.path(), "location:write").await;
	let mut refusal = async |path: &Path| {
		harness
			.importer
			.google_maps(options(path))
			.await
			.unwrap_err()
			.to_string()
	};

	let missing = refusal(&dir.path().join("nothing.json")).await;
	assert!(missing.contains("nothing.json"), "{missing}");

	let other = dir.path().join("package.json");
	std::fs::write(&other, r#"{ "name": "left-pad" }"#).unwrap();
	let error = refusal(&other).await;
	assert!(error.contains("not a Google Maps"), "{error}");

	let folder = dir.path().join("empty");
	std::fs::create_dir(&folder).unwrap();
	let error = refusal(&folder).await;
	assert!(error.contains("Export Timeline data"), "{error}");

	let cut = dir.path().join("Timeline.json");
	std::fs::write(&cut, &phone_export(2)[..400]).unwrap();
	let error = refusal(&cut).await;
	assert!(error.contains("ends early"), "{error}");
}

#[tokio::test]
async fn one_bad_file_in_a_folder_does_not_stop_the_rest() {
	let dir = tempfile::tempdir().unwrap();
	let folder = dir.path().join("exports");
	std::fs::create_dir(&folder).unwrap();
	std::fs::write(folder.join("a.json"), &phone_export(2)[..400]).unwrap();
	std::fs::write(folder.join("b.json"), phone_export(2)).unwrap();
	let mut harness = start(dir.path(), "location:write").await;
	let report = harness.import(&folder).await;
	assert_eq!(report.files, 1);
	assert_eq!(report.import.stored, 8);
	assert_eq!(report.problems.len(), 1);
	assert!(
		report.problems[0].contains("a.json"),
		"{:?}",
		report.problems
	);
}

#[tokio::test]
async fn a_grant_without_location_is_refused_and_leaves_no_checkpoint() {
	let dir = tempfile::tempdir().unwrap();
	let file = dir.path().join("Timeline.json");
	std::fs::write(&file, phone_export(1)).unwrap();
	let mut harness = start(dir.path(), "apps:write").await;
	let error = harness
		.importer
		.google_maps(options(&file))
		.await
		.unwrap_err();
	assert!(
		matches!(
			&error,
			ImportError::Remote(quant_client::ClientError::Api { status: 403, .. })
		),
		"{error}"
	);
	assert!(!dir.path().join("state/import").exists());
}
