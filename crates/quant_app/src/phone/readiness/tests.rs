use std::cell::Cell;
use std::cell::RefCell;
use std::future::poll_fn;
use std::pin::pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;

use leptoskit_testing::Queries;
use leptoskit_testing::WidgetTester;

use super::*;
use crate::phone::CollectionRequest;
use crate::phone::PairStatus;

// The bridge guest dependency exists only on Wasm. Model just the two
// observation points so host tests exercise the production choice of point.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ObservationPoint {
	Running,
	SafePoint,
}

fn hidden_phone() -> State {
	let state = State::new(Arc::new(|_| {
		panic!("readiness must never dispatch a UI action")
	}));
	state.apply_snapshot(Snapshot {
		version: 3,
		device_id: Some("phone".into()),
		session_nonce: "0123456789ab".into(),
		vault_generation: 2,
		link: Link::Ready,
		vault: Some("vault".into()),
		collecting: true,
		storage: Storage::Open,
		..Snapshot::default()
	});
	state
}

fn phone() -> State {
	let state = hidden_phone();
	let service = Service::new(&state);
	assert_eq!(service.probe(&state), Status::Available);
	state
}

struct Receipt(u64);

struct Service {
	log: RefCell<Vec<&'static str>>,
	worker: RefCell<Snapshot>,
	barrier: Reply,
	paused: Cell<Option<&'static str>>,
	marker: Cell<Result<bool, ()>>,
	enabled: Result<bool, ()>,
	staged: Cell<bool>,
	admissions: Cell<u64>,
	live: Cell<bool>,
	cleared: Cell<bool>,
}

impl Service {
	fn new(state: &State) -> Self {
		let snapshot = state.snapshot.get_untracked();
		Self {
			log: RefCell::default(),
			worker: RefCell::new(snapshot),
			barrier: Reply::data(ReplyData::PersistenceCheckpoint {
				device_id: "phone".into(),
				session_nonce: "0123456789ab".into(),
				vault_generation: 2,
				collecting: true,
				pending_records: 5,
				pending_batches: 2,
			}),
			paused: Cell::default(),
			marker: Cell::new(Ok(false)),
			enabled: Ok(true),
			staged: Cell::new(true),
			admissions: Cell::new(7),
			live: Cell::new(false),
			cleared: Cell::new(false),
		}
	}

	async fn step(&self, step: &'static str) {
		self.log.borrow_mut().push(step);
		poll_fn(|_| {
			if self.paused.get() == Some(step) {
				Poll::Pending
			} else {
				Poll::Ready(())
			}
		})
		.await;
	}

	fn probe(&self, state: &State) -> Status {
		assert!(
			pin!(discover(state, self))
				.poll(&mut Context::from_waker(Waker::noop()))
				.is_ready()
		);
		state.recovery.status.get_untracked()
	}

	fn check(&self, state: &State) -> Status {
		assert!(reserve(state));
		assert!(!reserve(state));
		assert!(
			pin!(run(state, self))
				.poll(&mut Context::from_waker(Waker::noop()))
				.is_ready()
		);
		state.recovery.status.get_untracked()
	}

	fn interrupt(&self, state: &State, step: &'static str, change: impl FnOnce()) {
		assert!(reserve(state));
		self.paused.set(Some(step));
		let mut check = pin!(run(state, self));
		let mut cx = Context::from_waker(Waker::noop());
		assert!(check.as_mut().poll(&mut cx).is_pending());
		assert!(!reserve(state));
		change();
		self.paused.set(None);
		assert!(check.as_mut().poll(&mut cx).is_ready());
		assert!(!self.cleared.get());
		assert!(matches!(
			state.recovery.status.get_untracked(),
			Status::Retry(_)
		));
	}
}

impl Host for Service {
	type Receipt = Receipt;

	async fn needs_recovery(&self, point: Point) -> Result<bool, ()> {
		// Running always defers, even when a bundle is staged.
		let staged = self.staged.get();
		match point {
			Point::Running => Ok(false),
			Point::SafePoint => {
				self.step("safe-point").await;
				Ok(self.enabled? && staged)
			}
		}
	}

	async fn capture(&self) -> Result<Option<Receipt>, ()> {
		let receipt = Receipt(self.admissions.get());
		self.step("capture").await;
		Ok(self.enabled?.then_some(receipt))
	}

	async fn pending_pair(&self) -> Result<bool, ()> {
		self.step("marker").await;
		self.marker.get()
	}

	async fn snapshot(&self) -> Result<Snapshot, ()> {
		self.step("watch").await;
		Ok(self.worker.borrow().clone())
	}

	async fn checkpoint(&self) -> Reply {
		self.step("checkpoint").await;
		self.barrier.clone()
	}

	async fn acknowledge(&self, receipt: Receipt) -> Result<Status, ()> {
		self.step("ack").await;
		if self.live.get() || self.admissions.get() != receipt.0 {
			return Err(());
		}
		assert!(!self.cleared.replace(true));
		Ok(Status::Checked)
	}
}

#[test]
fn owner_check_captures_first_and_accepts_durable_offline_backlog_without_stopping() {
	let state = hidden_phone();
	let service = Service::new(&state);
	assert_eq!(service.probe(&state), Status::Available);
	assert_eq!(service.check(&state), Status::Checked);
	assert!(service.cleared.get());
	assert_eq!(
		*service.log.borrow(),
		[
			"safe-point",
			"capture",
			"safe-point",
			"marker",
			"watch",
			"checkpoint",
			"marker",
			"watch",
			"ack"
		]
	);
	assert!(state.snapshot.get_untracked().collecting);
	assert!(!reserve(&state));
}

#[test]
fn delayed_staging_is_discovered_on_idle_phone_without_repeated_invitations() {
	let state = hidden_phone();
	let service = Service::new(&state);
	service.staged.set(false);
	assert_eq!(service.probe(&state), Status::Hidden);
	state.select_segment(Segment::Ask);
	service.staged.set(true);
	assert_eq!(service.probe(&state), Status::Hidden);
	state.select_segment(Segment::Phone);
	let activity = state.recovery.activity();
	assert_eq!(service.probe(&state), Status::Hidden);
	drop(activity);
	assert_eq!(
		pin!(service.needs_recovery(Point::Running)).poll(&mut Context::from_waker(Waker::noop())),
		Poll::Ready(Ok(false))
	);
	assert_eq!(service.probe(&state), Status::Available);
	assert_eq!(service.probe(&state), Status::Available);
	assert_eq!(*service.log.borrow(), ["safe-point", "safe-point"]);
	// The offer can disappear after discovery. Capture still has to
	// precede a fresh safe-point decision, and nothing can be cleared.
	service.staged.set(false);
	assert_eq!(service.check(&state), Status::Hidden);
	assert_eq!(
		*service.log.borrow(),
		["safe-point", "safe-point", "capture", "safe-point"]
	);
	assert!(!service.cleared.get());
}

#[test]
fn concurrent_and_stale_discovery_cannot_reveal_an_action() {
	let state = hidden_phone();
	let service = Service::new(&state);
	service.paused.set(Some("safe-point"));
	let mut pending = pin!(discover(&state, &service));
	let mut cx = Context::from_waker(Waker::noop());
	assert!(pending.as_mut().poll(&mut cx).is_pending());
	assert_eq!(service.probe(&state), Status::Hidden);
	drop(state.recovery.activity());
	service.paused.set(None);
	assert!(pending.as_mut().poll(&mut cx).is_ready());
	assert_eq!(state.recovery.status.get_untracked(), Status::Hidden);
	assert_eq!(*service.log.borrow(), ["safe-point"]);
	assert_eq!(service.probe(&state), Status::Available);
	service.interrupt(&state, "safe-point", || state.set_ask_draft("new"));
	assert!(!service.log.borrow().contains(&"checkpoint"));
}

#[test]
fn disabled_and_unavailable_discovery_stay_hidden() {
	for enabled in [Ok(false), Err(())] {
		let state = hidden_phone();
		let mut service = Service::new(&state);
		service.enabled = enabled;
		assert_eq!(service.probe(&state), Status::Hidden);
		assert!(!reserve(&state));
		assert_eq!(*service.log.borrow(), ["safe-point"]);
	}
}

#[test]
fn disabled_or_missing_host_never_reaches_the_worker() {
	for enabled in [Ok(false), Err(())] {
		let state = phone();
		let mut service = Service::new(&state);
		service.enabled = enabled;
		assert_eq!(
			service.check(&state),
			if enabled.is_ok() {
				Status::Hidden
			} else {
				Status::Retry(UNAVAILABLE)
			}
		);
		assert_eq!(*service.log.borrow(), ["capture"]);
	}
}

#[test]
fn only_a_typed_checkpoint_for_this_worker_can_acknowledge() {
	let state = phone();
	let mut service = Service::new(&state);
	for reply in [
		Reply::ok(),
		Reply::failed("pending Ask claim"),
		Reply::data(ReplyData::PersistenceCheckpoint {
			device_id: "phone".into(),
			session_nonce: "abcdefabcdef".into(),
			vault_generation: 2,
			collecting: true,
			pending_records: 0,
			pending_batches: 0,
		}),
	] {
		service.barrier = reply;
		assert_eq!(service.check(&state), Status::Retry(STORE));
	}
	assert!(!service.log.borrow().contains(&"ack"));
}

#[test]
fn edits_pending_permissions_and_interrupted_work_remain_protected() {
	let state = phone();
	let service = Service::new(&state);
	state.set_ask_draft(" ");
	assert!(editing(&state));
	assert_eq!(service.check(&state), Status::Retry(EDITS));
	assert_eq!(state.ask_ui.get_untracked().draft_question, " ");
	state.set_ask_draft("");
	state.link.set("unsubmitted".into());
	assert!(matches!(service.check(&state), Status::Retry(_)));
	state.link.set(String::new());
	state
		.collection
		.update(|c| c.pending = Some(CollectionRequest::Allow(crate::phone::Step::Location)));
	assert_eq!(service.check(&state), Status::Retry(BUSY));
	state.collection.update(|c| c.pending = None);
	state.pair_status.set(PairStatus::Checking);
	assert_eq!(service.check(&state), Status::Retry(PAIR));
	state.pair_status.set(PairStatus::Ready(None));
	service.marker.set(Err(()));
	assert_eq!(service.check(&state), Status::Retry(UNAVAILABLE));
	service.marker.set(Ok(true));
	assert_eq!(service.check(&state), Status::Retry(PAIR));
	assert!(!service.log.borrow().contains(&"checkpoint"));
}

#[test]
fn a_new_session_new_marker_or_even_completed_local_work_invalidates_the_check() {
	for change in ["session", "draft", "marker", "command", "reading", "owner"] {
		let state = phone();
		let service = Service::new(&state);
		service.interrupt(&state, "checkpoint", || {
			match change {
				"session" => service.worker.borrow_mut().session_nonce = "abcdefabcdef".into(),
				"draft" => state.set_ask_draft("new"),
				"marker" => service.marker.set(Ok(true)),
				"command" => drop(state.recovery.activity()),
				"reading" => drop(state.recovery.handoff()),
				_ => {
					let original = state.snapshot.get_untracked();
					let mut changed = original.clone();
					changed.vault_generation += 1;
					state.apply_snapshot(changed);
					state.apply_snapshot(original);
				}
			}
		});
		assert!(!service.log.borrow().contains(&"ack"));
	}
}

#[test]
fn switching_sessions_during_capture_cannot_authorize_the_replacement() {
	let state = phone();
	let service = Service::new(&state);
	service.interrupt(&state, "capture", || {
		let mut next = state.snapshot.get_untracked();
		next.session_nonce = "fedcba654321".into();
		service.worker.replace(next.clone());
		state.apply_snapshot(next);
	});
	assert_eq!(*service.log.borrow(), ["capture"]);
}

#[test]
fn host_refuses_other_scene_edits_even_if_the_permit_settles_during_ack() {
	let state = phone();
	let other = phone();
	let service = Service::new(&state);
	other.segment.set(Segment::Ask);
	assert!(editing(&other));
	service.interrupt(&state, "ack", || {
		service.admissions.set(8);
		other.set_ask_draft("unsent");
		other.segment.set(Segment::Phone);
		assert!(editing(&other));
		other.set_ask_draft("");
		assert!(!editing(&other));
	});
	service.live.set(true);
	assert_eq!(service.check(&state), Status::Retry(RESTART));
	assert!(!service.cleared.get());
	assert!(service.live.get());
	assert_eq!(
		service
			.log
			.borrow()
			.iter()
			.filter(|s| **s == "capture")
			.count(),
		2
	);
}

#[test]
fn readiness_is_hidden_by_default_and_announces_a_blocked_check_inline() {
	let state = hidden_phone();
	let service = Service::new(&state);
	let owner = state.clone();
	let mut tester = WidgetTester::new(move || View().child(view(&owner)), 390.0, 840.0).unwrap();
	let label = "Check update readiness";
	assert!(tester.query_by_text(label).unwrap().is_none());
	assert_eq!(service.probe(&state), Status::Available);
	tester.pump();
	tester.get_by_text(label).unwrap();
	service.marker.set(Ok(true));
	assert_eq!(service.check(&state), Status::Retry(PAIR));
	tester.pump();
	tester.get_by_text(PAIR).unwrap();
	state.sample_open.set(true);
	tester.pump();
	assert!(tester.query_by_text(label).unwrap().is_none());
}
