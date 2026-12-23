//! Every shape of Google Maps export, and what happens when they overlap.
//! The places and times are made up.

use jiff::Timestamp;
use quant_core::Record;
use quant_timeline::Coverage;
use quant_timeline::History;
use quant_timeline::Timeline;
use quant_timeline::TimelineError;
use quant_timeline::Window;

/// `Timeline.json`, as Android's "Export Timeline data" writes it.
const ANDROID: &str = r#"{
  "semanticSegments": [
    {
      "startTime": "2025-05-20T08:00:00.000+01:00",
      "endTime": "2025-05-20T10:00:00.000+01:00",
      "timelinePath": [
        { "point": "51.5007292°, -0.1246254°", "time": "2025-05-20T08:58:00.000+01:00" },
        { "point": "51.5033635°, -0.1276248°", "time": "2025-05-20T09:21:00.000+01:00" }
      ]
    },
    {
      "startTime": "2025-05-20T09:00:00.000+01:00",
      "endTime": "2025-05-20T09:25:00.000+01:00",
      "startTimeTimezoneUtcOffsetMinutes": 60,
      "endTimeTimezoneUtcOffsetMinutes": 60,
      "activity": {
        "start": { "latLng": "51.5007292°, -0.1246254°" },
        "end": { "latLng": "51.5080390°, -0.1280690°" },
        "distanceMeters": 2150.4,
        "probability": 0.913,
        "topCandidate": { "type": "WALKING", "probability": 0.7 }
      }
    },
    {
      "startTime": "2025-05-20T09:25:00.000+01:00",
      "endTime": "2025-05-20T12:00:00.000+01:00",
      "startTimeTimezoneUtcOffsetMinutes": 60,
      "endTimeTimezoneUtcOffsetMinutes": 60,
      "visit": {
        "hierarchyLevel": 0,
        "probability": 0.85,
        "topCandidate": {
          "placeId": "ChIJeclqF84EdkgRtKAjTmWFr0I",
          "semanticType": "UNKNOWN",
          "probability": 0.6,
          "placeLocation": { "latLng": "51.5089300°, -0.1282990°" }
        }
      }
    },
    {
      "startTime": "2025-05-20T10:00:00.000+01:00",
      "endTime": "2025-05-20T11:00:00.000+01:00",
      "visit": {
        "hierarchyLevel": 1,
        "probability": 0.5,
        "topCandidate": {
          "placeId": "ChIJcafe",
          "semanticType": "UNKNOWN",
          "placeLocation": { "latLng": "51.5088000°, -0.1283500°" }
        }
      }
    },
    {
      "startTime": "2025-05-20T18:00:00.000+01:00",
      "endTime": "2025-05-21T07:30:00.000+01:00",
      "visit": {
        "topCandidate": {
          "placeId": "ChIJhome",
          "semanticType": "INFERRED_HOME",
          "placeLocation": { "latLng": "51.4900000°, -0.1000000°" }
        }
      }
    },
    {
      "startTime": "2025-05-20T00:00:00.000+01:00",
      "endTime": "2025-05-22T00:00:00.000+01:00",
      "timelineMemory": { "trip": { "distanceFromOriginKms": 5, "destinations": [] } }
    }
  ],
  "rawSignals": [
    { "position": {
        "LatLng": "51.4900100°, -0.1000200°", "accuracyMeters": 13, "altitudeMeters": 24.5,
        "source": "WIFI", "timestamp": "2025-05-20T19:00:00.000+01:00", "speedMetersPerSecond": 0.0 } },
    { "wifiScan": { "deliveryTime": "2025-05-20T19:00:01.000+01:00",
        "devicesRecords": [ { "mac": 1234567890, "rawRssi": -60 } ] } },
    { "activityRecord": { "probableActivities": [ { "type": "STILL", "confidence": 0.9 } ],
        "timestamp": "2025-05-20T19:00:02.000+01:00" } }
  ],
  "userLocationProfile": {
    "frequentPlaces": [ { "placeId": "ChIJoffice", "placeLocation": "51.5, -0.1", "label": "WORK" } ]
  }
}"#;

/// `location-history.json`, as Google Maps on iPhone writes it.
const IPHONE: &str = r#"[
  {
    "endTime": "2025-03-22T14:05:20.999+09:00",
    "startTime": "2025-03-22T13:20:20.999+09:00",
    "activity": {
      "probability": "0.98",
      "end": "geo:35.658581,139.745433",
      "topCandidate": { "type": "in subway", "probability": "0.71" },
      "distanceMeters": "7421.500000",
      "start": "geo:35.681236,139.767125"
    }
  },
  {
    "endTime": "2025-03-22T16:00:00.000+09:00",
    "startTime": "2025-03-22T14:05:20.999+09:00",
    "visit": {
      "hierarchyLevel": "0",
      "topCandidate": {
        "probability": "0.77",
        "semanticType": "Unknown",
        "placeID": "ChIJCewJkL2LGGAR3Qmk0vCTGkg",
        "placeLocation": "geo:35.658581,139.745433"
      },
      "probability": "0.92"
    }
  },
  {
    "endTime": "2025-03-22T06:00:00.000Z",
    "startTime": "2025-03-22T04:00:00.000Z",
    "timelinePath": [
      { "point": "geo:35.681236,139.767125", "durationMinutesOffsetFromStartTime": "20" },
      { "point": "geo:35.670000,139.750000", "durationMinutesOffsetFromStartTime": "35" }
    ]
  }
]"#;

/// `Records.json` from an older Takeout: two phones, both ways of writing the
/// time, and a coordinate that overflowed.
const RECORDS: &str = r#"{ "locations": [
  { "latitudeE7": 515007292, "longitudeE7": -1246254, "accuracy": 20, "altitude": 35,
    "deviceTag": 111, "source": "WIFI", "timestamp": "2021-05-03T09:00:00.500Z",
    "activity": [ { "activity": [ { "type": "STILL", "confidence": 100 } ],
      "timestamp": "2021-05-03T09:00:00Z" } ] },
  { "latitudeE7": 515007300, "longitudeE7": -1246300, "accuracy": 18, "altitude": 35,
    "deviceTag": 111, "source": "GPS", "timestamp": "2021-05-03T09:02:00Z" },
  { "latitudeE7": 515007300, "longitudeE7": -1246300, "accuracy": 18, "altitude": 35,
    "deviceTag": 111, "source": "GPS", "timestamp": "2021-05-03T09:02:00Z" },
  { "timestampMs": "1620086400000", "latitudeE7": 3956399452, "longitudeE7": 3588484596,
    "accuracy": 1500, "deviceTag": -222 },
  { "timestamp": "2021-05-04T10:00:00Z", "accuracy": 10, "deviceTag": 111 }
] }"#;

const SETTINGS: &str = r#"{ "createdTime": "2015-01-01T00:00:00Z", "deviceSettings": [
  { "deviceTag": 111, "devicePrettyName": "Pixel 4", "platformType": "ANDROID" }
] }"#;

/// `2021_MAY.json` from an older Takeout.
const SEMANTIC: &str = r#"{ "timelineObjects": [
  { "placeVisit": {
      "location": { "latitudeE7": 515089300, "longitudeE7": -1282990,
        "placeId": "ChIJeclqF84EdkgRtKAjTmWFr0I", "name": "National Gallery",
        "address": "Trafalgar Square\nLondon WC2N 5DN\nUK", "locationConfidence": 90.1 },
      "duration": { "startTimestamp": "2021-05-03T10:00:00Z", "endTimestamp": "2021-05-03T12:30:00Z" },
      "placeConfidence": "HIGH_CONFIDENCE", "visitConfidence": 95,
      "childVisits": [ {
        "location": { "latitudeE7": 515088000, "longitudeE7": -1283500, "placeId": "ChIJcafe",
          "name": "Gallery Cafe" },
        "duration": { "startTimestampMs": "1620038400000", "endTimestampMs": "1620040200000" } } ] } },
  { "activitySegment": {
      "startLocation": { "latitudeE7": 515089300, "longitudeE7": -1282990 },
      "endLocation": { "latitudeE7": 514900000, "longitudeE7": -1000000 },
      "duration": { "startTimestamp": "2021-05-03T12:30:00Z", "endTimestamp": "2021-05-03T13:00:00Z" },
      "distance": 4100, "activityType": "IN_BUS", "confidence": "HIGH",
      "activities": [ { "activityType": "IN_BUS", "probability": 88.4 } ],
      "transitPath": { "name": "176", "transitStops": [] },
      "simplifiedRawPath": { "points": [
        { "latE7": 515000000, "lngE7": -1100000, "accuracyMeters": 12, "timestamp": "2021-05-03T12:45:00Z" }
      ] } } },
  { "placeVisit": {
      "location": { "latitudeE7": 514900000, "longitudeE7": -1000000, "placeId": "ChIJhome",
        "address": "1 Example Street\nLondon", "semanticType": "TYPE_HOME" },
      "duration": { "startTimestamp": "2021-05-03T13:00:00Z", "endTimestamp": "2021-05-04T08:00:00Z" } } },
  { "placeVisit": { "location": { "placeId": "ChIJnowhere" } } }
] }"#;

fn at(text: &str) -> Timestamp {
	text.parse().unwrap()
}

fn read_after(files: &[&str], covered: &Coverage) -> History {
	let mut timeline = Timeline::default();
	for file in files {
		assert!(timeline.read(file.as_bytes()).unwrap(), "recognised");
	}
	timeline.finish(covered, Window::default())
}

fn read(files: &[&str]) -> History {
	read_after(files, &Coverage::default())
}

fn stream<'a>(history: &'a History, name: &str) -> Vec<&'a Record> {
	history
		.records
		.iter()
		.filter(|record| record.stream.as_str() == name)
		.collect()
}

/// Every position as (time, device name, channels, values).
fn rows(history: &History) -> Vec<(Timestamp, String, Vec<String>, Vec<f64>)> {
	history
		.positions()
		.flat_map(|run| {
			run.batch.validate().unwrap();
			run.batch
				.rows()
				.map(|(at, row)| {
					(
						at,
						run.device_name.clone(),
						run.batch.channels.clone(),
						row.to_vec(),
					)
				})
				.collect::<Vec<_>>()
		})
		.collect()
}

#[test]
fn an_android_export_gives_visits_trips_and_positions() {
	let history = read(&[ANDROID]);
	assert_eq!(history.unusable, 0);

	let visits = stream(&history, "location.visit");
	assert_eq!(visits.len(), 3);
	let gallery = visits[0];
	assert_eq!(gallery.start, at("2025-05-20T08:25:00Z"));
	assert_eq!(gallery.end, Some(at("2025-05-20T11:00:00Z")));
	assert_eq!(gallery.data["lat"], 51.50893);
	assert_eq!(gallery.data["lon"], -0.128_299);
	assert_eq!(gallery.data["place_id"], "ChIJeclqF84EdkgRtKAjTmWFr0I");
	assert_eq!(gallery.data["confidence"], 0.85);
	assert_eq!(gallery.data["utc_offset_minutes"], 60);
	assert_eq!(gallery.data["source"], "google-maps");
	assert!(!gallery.data.contains_key("level"));
	// A phone's export has no names. The label tells places apart without
	// putting coordinates where a summary would show them.
	let label = gallery.data["place"].as_str().unwrap();
	assert!(label.starts_with("Unnamed place "), "{label}");
	assert_eq!(gallery.text, None);
	// The cafe inside the gallery overlaps it, and both are kept.
	assert_eq!(visits[1].data["level"], 1);
	assert_ne!(visits[1].data["place"], label);
	assert_eq!(visits[2].data["place"], "Home");

	let trips = stream(&history, "location.trip");
	assert_eq!(trips.len(), 1);
	assert_eq!(trips[0].data["mode"], "walking");
	assert_eq!(trips[0].data["distance_m"], 2150.0);
	assert_eq!(trips[0].data["from_lat"], 51.500_729_2);
	assert_eq!(trips[0].data["to_lon"], -0.128_069);

	let rows = rows(&history);
	assert_eq!(rows.len(), 3);
	assert_eq!(rows[0].0, at("2025-05-20T07:58:00Z"));
	assert_eq!(rows[0].2, ["lat", "lon"], "a path has no accuracy");
	assert_eq!(rows[0].3, [51.500_729_2, -0.124_625_4]);
	assert_eq!(rows[2].0, at("2025-05-20T18:00:00Z"));
	assert_eq!(rows[2].2, ["lat", "lon", "accuracy", "altitude"]);
	assert_eq!(rows[2].3, [51.49001, -0.10002, 13.0, 24.5]);
	assert_eq!(rows[2].1, "Google Maps");
}

#[test]
fn an_iphone_export_gives_the_same_kinds_of_records() {
	let history = read(&[IPHONE]);
	let visits = stream(&history, "location.visit");
	assert_eq!(visits.len(), 1);
	assert_eq!(visits[0].start, at("2025-03-22T05:05:20.999Z"));
	assert_eq!(visits[0].data["lat"], 35.658_581);
	assert_eq!(visits[0].data["place_id"], "ChIJCewJkL2LGGAR3Qmk0vCTGkg");
	assert_eq!(visits[0].data["confidence"], 0.92);

	let trips = stream(&history, "location.trip");
	assert_eq!(trips[0].data["mode"], "subway");
	assert_eq!(trips[0].data["distance_m"], 7422.0);

	let rows = rows(&history);
	assert_eq!(rows[0].0, at("2025-03-22T04:20:00Z"));
	assert_eq!(rows[1].0, at("2025-03-22T04:35:00Z"));
}

#[test]
fn takeout_records_keep_each_phone_apart() {
	let history = read(&[RECORDS, SETTINGS]);
	assert_eq!(history.unusable, 1, "a row without coordinates");
	let rows = rows(&history);
	assert_eq!(rows.len(), 3, "the repeated row is stored once: {rows:?}");
	assert_eq!(rows[0].0, at("2021-05-03T09:00:00.500Z"));
	assert_eq!(rows[0].1, "Google Maps (Pixel 4)");
	assert_eq!(rows[0].3, [51.500_729_2, -0.124_625_4, 20.0, 35.0]);

	let other = rows.iter().find(|row| row.1.contains("-222")).unwrap();
	assert_eq!(other.0, at("2021-05-04T00:00:00Z"));
	assert_eq!(other.2, ["lat", "lon", "accuracy"]);
	assert_eq!(other.3, [-33.856_784_4, -70.648_27, 1500.0]);

	// Learning a phone's name later does not make it another phone.
	let ids = |history: &History| {
		history
			.positions()
			.map(|run| run.batch.device)
			.collect::<Vec<_>>()
	};
	assert_eq!(ids(&history), ids(&read(&[RECORDS])));
}

#[test]
fn takeout_visits_carry_names_and_addresses() {
	let history = read(&[SEMANTIC]);
	assert_eq!(history.unusable, 1, "a visit without a time");
	let visits = stream(&history, "location.visit");
	assert_eq!(visits.len(), 3);
	assert_eq!(visits[0].data["place"], "National Gallery");
	assert_eq!(
		visits[0].text.as_deref(),
		Some("National Gallery, Trafalgar Square, London WC2N 5DN, UK")
	);
	assert_eq!(visits[0].data["confidence"], 0.95);
	assert_eq!(visits[1].data["place"], "Gallery Cafe");
	assert_eq!(visits[1].data["level"], 1);
	assert_eq!(visits[1].start, at("2021-05-03T10:40:00Z"));
	assert_eq!(visits[2].data["place"], "Home");
	assert_eq!(visits[2].data["address"], "1 Example Street, London");

	let trips = stream(&history, "location.trip");
	assert_eq!(trips[0].data["mode"], "bus");
	assert_eq!(trips[0].data["line"], "176");
	assert_eq!(trips[0].data["confidence"], 0.88);
	assert_eq!(rows(&history).len(), 1);
}

#[test]
fn an_older_takeout_names_the_places_in_a_phone_export() {
	// In either order: names are known before records are made.
	for files in [[ANDROID, SEMANTIC], [SEMANTIC, ANDROID]] {
		let history = read(&files);
		let visits = stream(&history, "location.visit");
		assert_eq!(visits.len(), 6);
		let later = visits
			.iter()
			.find(|visit| visit.start == at("2025-05-20T08:25:00Z"))
			.unwrap();
		assert_eq!(later.data["place"], "National Gallery");
	}
}

#[test]
fn a_file_only_adds_what_the_others_leave_out() {
	// The phone's own copy of a day Takeout has too, a few minutes different.
	let phone = r#"{ "semanticSegments": [
		{ "startTime": "2021-05-03T10:04:00Z", "endTime": "2021-05-03T12:28:00Z",
		  "visit": { "topCandidate": { "placeId": "ChIJeclqF84EdkgRtKAjTmWFr0I",
		    "placeLocation": { "latLng": "51.5089300°, -0.1282990°" } } } },
		{ "startTime": "2021-05-04T09:00:00Z", "endTime": "2021-05-04T17:00:00Z",
		  "visit": { "topCandidate": { "placeId": "ChIJoffice",
		    "placeLocation": { "latLng": "51.5200000°, -0.0800000°" } } } },
		{ "startTime": "2021-05-03T08:00:00Z", "endTime": "2021-05-03T10:00:00Z",
		  "timelinePath": [
		    { "point": "51.5007292°, -0.1246254°", "time": "2021-05-03T09:01:00Z" },
		    { "point": "51.5080000°, -0.1280000°", "time": "2021-05-03T09:50:00Z" } ] }
	] }"#;
	for files in [[phone, SEMANTIC, RECORDS], [RECORDS, SEMANTIC, phone]] {
		let history = read(&files);
		assert_eq!((history.visits.new, history.visits.repeated), (4, 1));
		// 09:01 falls among the raw positions; 09:50 and the bus do not.
		assert_eq!(history.positions.repeated, 1);
		let times: Vec<_> = rows(&history).into_iter().map(|row| row.0).collect();
		assert!(times.contains(&at("2021-05-03T09:50:00Z")), "{times:?}");
		assert!(times.contains(&at("2021-05-03T12:45:00Z")), "{times:?}");
	}
}

#[test]
fn reading_the_same_export_again_finds_nothing_new() {
	let first = read(&[ANDROID, RECORDS, SEMANTIC]);
	assert!(!first.is_empty());
	let again = read_after(&[ANDROID, RECORDS, SEMANTIC], &first.coverage);
	assert!(again.is_empty(), "{:?}", again.records);
	assert_eq!(again.coverage, first.coverage);
	assert_eq!(again.visits.known, first.visits.new);
	assert_eq!(again.trips.known, first.trips.new);

	// Without that memory, the ids and batches still come out the same, so
	// the vault stores each once.
	let replay = read(&[ANDROID, RECORDS, SEMANTIC]);
	assert_eq!(replay.records, first.records);
	assert!(replay.positions().eq(first.positions()));
}

#[test]
fn a_newer_export_adds_only_the_days_since() {
	let older = r#"[
		{ "startTime": "2025-01-01T09:00:00Z", "endTime": "2025-01-01T17:00:00Z",
		  "visit": { "topCandidate": { "placeID": "a", "placeLocation": "geo:51.5,-0.1" } } },
		{ "startTime": "2025-01-01T08:00:00Z", "endTime": "2025-01-01T10:00:00Z",
		  "timelinePath": [ { "point": "geo:51.5,-0.1", "durationMinutesOffsetFromStartTime": "5" } ] }
	]"#;
	let newer = r#"[
		{ "startTime": "2025-01-01T09:01:00Z", "endTime": "2025-01-01T17:00:00Z",
		  "visit": { "topCandidate": { "placeID": "a", "placeLocation": "geo:51.5,-0.1" } } },
		{ "startTime": "2025-01-02T09:00:00Z", "endTime": "2025-01-02T17:00:00Z",
		  "visit": { "topCandidate": { "placeID": "b", "placeLocation": "geo:51.6,-0.2" } } },
		{ "startTime": "2025-01-01T08:00:00Z", "endTime": "2025-01-01T10:00:00Z",
		  "timelinePath": [
		    { "point": "geo:51.5,-0.1", "durationMinutesOffsetFromStartTime": "5" },
		    { "point": "geo:51.5,-0.1", "durationMinutesOffsetFromStartTime": "115" } ] }
	]"#;
	let first = read(&[older]);
	let second = read_after(&[newer], &first.coverage);
	assert_eq!((second.visits.new, second.visits.known), (1, 1));
	assert_eq!(second.records[0].start, at("2025-01-02T09:00:00Z"));
	assert_eq!((second.positions.new, second.positions.known), (1, 1));
	assert_eq!(rows(&second)[0].0, at("2025-01-01T09:55:00Z"));
}

#[test]
fn a_window_limits_what_is_taken() {
	let mut timeline = Timeline::default();
	timeline.read(SEMANTIC.as_bytes()).unwrap();
	timeline.read(RECORDS.as_bytes()).unwrap();
	let history = timeline.finish(
		&Coverage::default(),
		Window {
			since: Some(at("2021-05-03T12:00:00Z")),
			until: Some(at("2021-05-03T12:59:00Z")),
		},
	);
	assert_eq!((history.visits.new, history.trips.new), (0, 1));
	assert_eq!(history.positions.new, 1, "the bus's path");
	assert_eq!(
		history.span(),
		Some((at("2021-05-03T12:30:00Z"), at("2021-05-03T13:00:00Z")))
	);
}

#[test]
fn takeout_timeline_edits_hold_recent_positions() {
	let edits = r#"{ "timelineEdits": [
		{ "deviceId": "0", "placeAggregates": { "windowSizeHrs": 2011 } },
		{ "deviceId": "-538926953", "rawSignal": { "signal": { "position": {
		    "point": { "latE7": 426974802, "lngE7": -778539156 }, "accuracyMm": 100000,
		    "altitudeMeters": 224.0, "source": "WIFI", "timestamp": "2024-02-17T04:14:41.412Z" } },
		  "additionalTimestamp": "2024-02-17T04:14:39.545Z" } }
	] }"#;
	let rows = rows(&read(&[edits]));
	assert_eq!(rows.len(), 1);
	assert_eq!(rows[0].3, [42.697_480_2, -77.853_915_6, 100.0, 224.0]);
}

#[test]
fn other_json_is_left_alone() {
	let mut timeline = Timeline::default();
	for json in [
		"{}",
		"[]",
		"[1, 2, 3]",
		r#"["a", "b"]"#,
		"42",
		r#"{ "name": "left-pad", "version": "1.0.0" }"#,
		r#"{ "locations": [ { "city": "Leeds" } ] }"#,
		r#"{ "locations": { "leeds": 1 } }"#,
		r#"[ { "type": "Feature" } ]"#,
	] {
		assert!(!timeline.read(json.as_bytes()).unwrap(), "{json}");
	}
	assert!(
		timeline
			.finish(&Coverage::default(), Window::default())
			.is_empty()
	);
}

#[test]
fn damaged_files_say_where_without_quoting_them() {
	let mut timeline = Timeline::default();
	let cut = &ANDROID[..ANDROID.len() / 2];
	let error = timeline.read(cut.as_bytes()).unwrap_err();
	assert!(matches!(error, TimelineError::Truncated { .. }), "{error}");

	let broken = ANDROID.replacen("\"visit\": {", "\"visit\": secret {", 1);
	let error = timeline.read(broken.as_bytes()).unwrap_err();
	assert!(matches!(error, TimelineError::Unreadable { .. }), "{error}");
	assert!(!error.to_string().contains("secret"));
}

#[test]
fn a_byte_order_mark_is_skipped() {
	let marked = format!("\u{feff}{IPHONE}");
	assert_eq!(read(&[&marked]).visits.new, 1);
}

#[test]
fn odd_values_cost_one_entry_and_not_the_file() {
	let odd = r#"{ "semanticSegments": [
		null,
		{ "startTime": "2025-01-01T10:00:00Z", "endTime": "2025-01-01T09:00:00Z",
		  "visit": { "topCandidate": { "placeLocation": { "latLng": "51.5°, -0.1°" } } } },
		{ "startTime": "2025-01-01T10:00:00Z", "endTime": "2025-01-01T11:00:00Z",
		  "visit": { "topCandidate": { "placeId": 7, "semanticType": null, "placeLocation": null } } },
		{ "startTime": "2025-01-01T12:00:00Z", "endTime": "2025-01-01T13:00:00Z",
		  "visit": { "probability": "high", "hierarchyLevel": null, "topCandidate": {
		    "placeId": 7, "placeLocation": { "latLng": "51.5°, -0.1°" } } } },
		{ "startTime": "2025-01-01T14:00:00Z", "endTime": "2025-01-01T15:00:00Z",
		  "activity": { "topCandidate": { "type": "IN_GONDOLA_LIFT" } } }
	] }"#;
	let history = read(&[odd]);
	assert_eq!(history.unusable, 2);
	assert_eq!((history.visits.new, history.trips.new), (1, 1));
	assert_eq!(
		stream(&history, "location.trip")[0].data["mode"],
		"gondola lift"
	);
}
