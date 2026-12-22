//! Following a phone's health store and reading what it held before the
//! owner allowed access, against a made-up store.

use leptoskit_plugin_health::DataType;
use leptoskit_plugin_health::DataTypes;

use super::*;

pub(crate) const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const PAGE: usize = 200;

/// Step counts by when they started, the way a health store lists them.
pub(crate) type Steps = Vec<(i64, i64)>;

pub(crate) fn samples(steps: &[(i64, i64)]) -> Vec<u8> {
	let mut out = u32::try_from(steps.len()).unwrap().to_le_bytes().to_vec();
	for (start_ms, count) in steps {
		let id = format!("steps-{start_ms}");
		out.extend(u32::try_from(id.len()).unwrap().to_le_bytes());
		out.extend(id.as_bytes());
		out.extend(DataType::Steps.code().to_le_bytes());
		out.extend(start_ms.to_le_bytes());
		out.extend((start_ms + 60_000).to_le_bytes());
		out.extend([0xFF; 12]);
		out.extend(count.to_le_bytes());
	}
	out
}

fn page(steps: &[(i64, i64)]) -> Vec<u8> {
	let mut payload = samples(steps);
	payload.extend([0xFF; 4]);
	Reading::Health {
		is_changes: false,
		payload: &payload,
	}
	.encode()
	.unwrap()
}

fn changes(steps: &[(i64, i64)], next: &str) -> Vec<u8> {
	let mut payload = samples(steps);
	payload.extend(0u32.to_le_bytes());
	payload.extend(u32::try_from(next.len()).unwrap().to_le_bytes());
	payload.extend(next.as_bytes());
	payload.extend(0u32.to_le_bytes());
	Reading::Health {
		is_changes: true,
		payload: &payload,
	}
	.encode()
	.unwrap()
}

/// Read older data the way the screen does, until nothing is left or
/// `stretches` were read. Answers whether nothing is left.
async fn read_back(
	worker: &mut WorkerHarness,
	store: &Steps,
	types: DataTypes,
	full: bool,
	stretches: usize,
) -> bool {
	for _ in 0..stretches {
		let plan = Command::HealthHistoryPlan {
			types: types.bits(),
			full,
		};
		let Some(ReplyData::HealthHistory {
			data_type,
			since_ms,
			until_ms,
		}) = worker.send(Job::Command(plan)).await.data
		else {
			return true;
		};
		let found: Steps = store
			.iter()
			.filter(|(at, _)| {
				data_type == DataType::Steps.code() && (since_ms..until_ms).contains(at)
			})
			.copied()
			.collect();
		for part in found.chunks(PAGE) {
			assert!(worker.send(Job::Reading(page(part))).await.ok);
		}
		let read = Command::HealthHistoryRead {
			data_type,
			since_ms,
			samples: found.len() as u64,
		};
		assert!(worker.send(Job::Command(read)).await.ok);
	}
	false
}

/// Deliver everything and add up the steps the vault holds.
pub(crate) async fn delivered(daemon: &Daemon, worker: &mut WorkerHarness) -> (usize, f64) {
	for _ in 0..200 {
		assert!(worker.send(Job::Command(Command::Upload)).await.ok);
		if worker.snapshot().waiting == 0 {
			break;
		}
	}
	assert_eq!(worker.snapshot().waiting, 0);
	in_vault(daemon)
}

/// How many step samples the vault holds, and their sum.
pub(crate) fn in_vault(daemon: &Daemon) -> (usize, f64) {
	let range = TimeRange {
		start: Timestamp::UNIX_EPOCH,
		end: Timestamp::now() + SignedDuration::from_hours(1),
	};
	let batches = daemon
		.state
		.vault
		.store
		.series(&"health.steps".parse().unwrap(), range, 1_000_000)
		.unwrap();
	(
		batches.iter().map(|batch| batch.values.len()).sum(),
		batches.iter().flat_map(|batch| &batch.values).sum(),
	)
}

/// A phone the vault already accepts, and the key to its spool.
pub(crate) async fn paired(daemon: &Daemon) -> (WorkerHarness, String) {
	let mut worker = WorkerHarness::start("Pixel 9", false);
	let key = worker.open_storage().await;
	let link = daemon.link.clone();
	assert!(worker.send(Job::Command(Command::Pair { link })).await.ok);
	let Link::Pending { code } = worker.snapshot().link else {
		panic!("expected a pending link");
	};
	daemon.approve_with(&code, &PHONE_SCOPES).await;
	assert!(worker.send(Job::Command(Command::Upload)).await.ok);
	assert_eq!(worker.snapshot().link, Link::Ready);
	(worker, key)
}

async fn follow(worker: &mut WorkerHarness, types: DataTypes, now_ms: i64) {
	let follow = Command::FollowHealth {
		token: Some("token-1".into()),
		types: types.bits(),
		now_ms,
	};
	assert!(worker.send(Job::Command(follow)).await.ok);
}

#[tokio::test]
async fn older_health_data_reaches_the_vault_once_however_the_import_is_interrupted() {
	let daemon = daemon().await;
	let (mut worker, _) = paired(&daemon).await;
	let now_ms = Timestamp::now().as_millisecond();
	let types = DataTypes::of(&[DataType::Steps, DataType::Sleep]);
	// One sample an hour for two months, then one three years ago.
	let mut store: Steps = (1..=60 * 24)
		.map(|hours| (now_ms - hours * DAY_MS / 24, 10))
		.collect();
	store.push((now_ms - 3 * 365 * DAY_MS, 7));
	store.sort_unstable();

	follow(&mut worker, types, now_ms).await;
	assert!(!read_back(&mut worker, &store, types, true, 5).await);

	// The app closes after handing over a stretch and before saying so.
	let plan = Command::HealthHistoryPlan {
		types: types.bits(),
		full: true,
	};
	let next = worker.send(Job::Command(plan.clone())).await.data;
	let Some(ReplyData::HealthHistory {
		since_ms, until_ms, ..
	}) = next
	else {
		panic!("expected another stretch, got {next:?}");
	};
	let cut_short: Steps = store
		.iter()
		.filter(|(at, _)| (since_ms..until_ms).contains(at))
		.copied()
		.collect();
	for part in cut_short.chunks(PAGE) {
		assert!(worker.send(Job::Reading(page(part))).await.ok);
	}
	let before = delivered(&daemon, &mut worker).await;
	assert_eq!(worker.send(Job::Command(plan)).await.data, next);

	let note = worker.snapshot().health_history.unwrap();
	assert!(note.starts_with("Older data read back to "), "{note}");
	assert!(read_back(&mut worker, &store, types, true, 500).await);
	assert_eq!(
		worker.snapshot().health_history.as_deref(),
		Some("All older data read")
	);
	let (count, total) = delivered(&daemon, &mut worker).await;
	assert!(before.0 < count);
	assert_eq!(count, store.len());
	assert!((total - (60.0 * 24.0 * 10.0 + 7.0)).abs() < 1e-6, "{total}");
}

#[tokio::test]
async fn a_late_change_is_left_to_the_import_that_will_reach_it() {
	let daemon = daemon().await;
	let (mut worker, _) = paired(&daemon).await;
	let now_ms = Timestamp::now().as_millisecond();
	let types = DataTypes::of(&[DataType::Steps]);
	follow(&mut worker, types, now_ms).await;

	// A watch delivers steps from ten days ago along with new ones.
	let late = (now_ms - 10 * DAY_MS, 100);
	let new = (now_ms, 5);
	let store = vec![late, new];
	let frame = changes(&store, "token-2");
	assert!(worker.send(Job::Reading(frame)).await.ok);
	assert_eq!(delivered(&daemon, &mut worker).await, (1, 5.0));

	assert!(read_back(&mut worker, &store, types, false, 100).await);
	assert_eq!(delivered(&daemon, &mut worker).await, (2, 105.0));
	let note = worker.snapshot().health_history.unwrap();
	assert!(note.starts_with("Read from 30 days before"), "{note}");

	// The import has passed that day, so the next late change is kept.
	let later = (now_ms - 9 * DAY_MS, 20);
	assert!(
		worker
			.send(Job::Reading(changes(&[later], "token-3")))
			.await
			.ok
	);
	assert_eq!(delivered(&daemon, &mut worker).await, (3, 125.0));
}

#[tokio::test]
async fn a_health_reading_that_was_not_kept_says_so() {
	let mut worker = WorkerHarness::start("Pixel 9", false);
	let frame = page(&[(1_766_000_000_000, 5)]);
	assert!(!worker.send(Job::Reading(frame.clone())).await.ok);
	worker.open_storage().await;
	assert!(worker.send(Job::Reading(frame.clone())).await.ok);
	let pause = Command::Collect { enabled: false };
	assert!(worker.send(Job::Command(pause)).await.ok);
	assert!(!worker.send(Job::Reading(frame)).await.ok);
	let plan = Command::HealthHistoryPlan {
		types: DataTypes::ALL.bits(),
		full: true,
	};
	assert_eq!(worker.send(Job::Command(plan)).await.data, None);
}

#[tokio::test]
async fn steps_the_health_store_counts_are_not_stored_from_the_pedometer_too() {
	let mut worker = WorkerHarness::start("Pixel 9", false);
	worker.open_storage().await;
	let now_ms = Timestamp::now().as_millisecond();
	let pedometer = |steps| {
		Job::Reading(
			Reading::Pedometer(&bounded_boot_counter(10.0, steps))
				.encode()
				.unwrap(),
		)
	};
	assert!(worker.send(pedometer(1_000)).await.ok);
	assert!(worker.send(pedometer(1_100)).await.ok);
	assert_eq!(worker.snapshot().waiting, 1);

	follow(&mut worker, DataTypes::of(&[DataType::Steps]), now_ms).await;
	let frame = changes(&[(now_ms, 50)], "token-2");
	assert!(worker.send(Job::Reading(frame)).await.ok);
	assert_eq!(worker.snapshot().waiting, 2);
	assert!(worker.send(pedometer(1_300)).await.ok);
	assert_eq!(worker.snapshot().waiting, 2);
	assert_eq!(worker.snapshot().steps_today, Some(300));
}
