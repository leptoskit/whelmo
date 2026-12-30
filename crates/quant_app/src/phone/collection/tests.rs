use std::cell::Cell;
use std::cell::RefCell;
use std::future::poll_fn;
use std::pin::Pin;
use std::pin::pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;

use quant_model::phone::Snapshot;

use super::*;

const ON: Action = Action::Command(Command::Collect { enabled: true });
const OFF: Action = Action::Command(Command::Collect { enabled: false });
const LOCATION: Action = Action::Allow(Step::Location);

fn phone() -> State {
	let state = State::new(Arc::new(|_| panic!("unexpected action")));
	state.apply_snapshot(Snapshot {
		session_nonce: "session".into(),
		vault_generation: 1,
		device_id: Some("phone".into()),
		..Snapshot::default()
	});
	state
}

struct Calls {
	waiting: Cell<bool>,
	trace: RefCell<Vec<&'static str>>,
}

impl Calls {
	fn new() -> Self {
		Self {
			waiting: Cell::new(false),
			trace: RefCell::default(),
		}
	}

	async fn run(
		&self,
		state: &State,
		action: &Action,
		admission: Result<Option<u8>, &'static str>,
		result: Outcome,
		settled: bool,
	) -> bool {
		let Route::Check(attempt) = route(state, action) else {
			panic!("expected admission")
		};
		attempt
			.run(
				state,
				async {
					self.trace.borrow_mut().push("begin");
					poll_fn(|_| {
						if self.waiting.get() {
							Poll::Pending
						} else {
							Poll::Ready(())
						}
					})
					.await;
					admission
				},
				async |request| {
					self.trace.borrow_mut().push(match request {
						Start => "start",
						Allow(Step::Location) => "location",
						Allow(_) => panic!("wrong permission"),
					});
					result
				},
				async |token| {
					assert_eq!(token, 7);
					self.trace.borrow_mut().push("complete");
					settled
				},
			)
			.await
	}
}

fn poll(future: Pin<&mut impl Future<Output = bool>>) -> Poll<bool> {
	future.poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn denied_and_missing_host_stop_only_the_requested_effect() {
	for action in [ON, LOCATION] {
		for error in [DENIED, UNAVAILABLE] {
			let state = phone();
			let calls = Calls::new();
			assert!(
				poll(pin!(calls.run(
					&state,
					&action,
					Err(error),
					Outcome::Done,
					true
				)))
				.is_ready()
			);
			assert_eq!(*calls.trace.borrow(), ["begin"]);
			assert_eq!(state.collection.get_untracked().notice, Some(error));
			assert!(matches!(route(&state, &OFF), Route::Pass));
		}
	}
}

#[test]
fn disabled_and_granted_admit_once_and_only_issued_tokens_settle() {
	for (action, effect) in [(ON, "start"), (LOCATION, "location")] {
		for token in [None, Some(7)] {
			let state = phone();
			let calls = Calls::new();
			calls.waiting.set(true);
			let mut task = pin!(calls.run(&state, &action, Ok(token), Outcome::Done, true));
			assert!(poll(task.as_mut()).is_pending());
			assert!(matches!(route(&state, &action), Route::Ignore));
			assert_eq!(*calls.trace.borrow(), ["begin"]);
			calls.waiting.set(false);
			assert_eq!(poll(task.as_mut()), Poll::Ready(true));
			let mut expected = vec!["begin", effect];
			if token.is_some() {
				expected.push("complete");
			}
			assert_eq!(*calls.trace.borrow(), expected);
			assert!(state.collection.get_untracked().pending.is_none());
		}
	}
}

#[test]
fn stopping_bypasses_admission_and_invalidates_a_waiting_request() {
	for action in [ON, LOCATION] {
		for token in [None, Some(7)] {
			let state = phone();
			let calls = Calls::new();
			calls.waiting.set(true);
			let mut task = pin!(calls.run(&state, &action, Ok(token), Outcome::Done, true));
			assert!(poll(task.as_mut()).is_pending());
			assert!(matches!(route(&state, &OFF), Route::Pass));
			assert!(matches!(route(&state, &OFF), Route::Pass));
			assert!(matches!(route(&state, &action), Route::Ignore));
			calls.waiting.set(false);
			assert_eq!(poll(task.as_mut()), Poll::Ready(false));
			if token.is_some() {
				assert_eq!(*calls.trace.borrow(), ["begin", "complete"]);
			} else {
				assert_eq!(*calls.trace.borrow(), ["begin"]);
			}
		}
	}
}

#[test]
fn failed_unused_checkpoint_never_replays_or_blocks_stop() {
	let state = phone();
	let calls = Calls::new();
	calls.waiting.set(true);
	let mut task = pin!(calls.run(&state, &ON, Ok(Some(7)), Outcome::Done, false));
	assert!(poll(task.as_mut()).is_pending());
	assert!(matches!(route(&state, &OFF), Route::Pass));
	calls.waiting.set(false);
	assert_eq!(poll(task.as_mut()), Poll::Ready(false));
	assert!(matches!(route(&state, &ON), Route::Ignore));
	assert!(matches!(route(&state, &OFF), Route::Pass));
	assert_eq!(*calls.trace.borrow(), ["begin", "complete"]);
}

#[test]
fn changed_owner_grant_or_intent_cannot_revive_a_request() {
	for change in [
		"session",
		"vault",
		"device",
		"collecting",
		"permission",
		"sample",
		"different",
	] {
		let state = phone();
		let calls = Calls::new();
		calls.waiting.set(true);
		let mut task = pin!(calls.run(&state, &LOCATION, Ok(Some(7)), Outcome::Done, true));
		assert!(poll(task.as_mut()).is_pending());
		match change {
			"permission" => state.permissions.update(|p| p.location = Grant::Granted),
			"sample" => {
				assert!(state.enter_sample_vault());
				state.exit_sample_vault();
			}
			"different" => {
				assert!(matches!(
					route(&state, &Action::Allow(Step::Usage)),
					Route::Ignore
				));
			}
			_ => {
				let old = state.snapshot.get_untracked();
				let mut next = old.clone();
				match change {
					"session" => next.session_nonce = "new".into(),
					"vault" => next.vault_generation += 1,
					"device" => next.device_id = Some("other".into()),
					_ => next.collecting = !next.collecting,
				}
				state.apply_snapshot(next);
				state.apply_snapshot(old);
			}
		}
		calls.waiting.set(false);
		assert_eq!(poll(task.as_mut()), Poll::Ready(false));
		assert_eq!(*calls.trace.borrow(), ["begin", "complete"]);
		assert!(state.collection.get_untracked().notice.is_none());
	}
}

#[test]
fn background_location_requires_foreground_access_through_admission() {
	let state = phone();
	let always = Action::Allow(Step::Always);
	assert!(matches!(route(&state, &always), Route::Ignore));
	state.permissions.update(|p| p.location = Grant::Granted);
	let calls = Calls::new();
	calls.waiting.set(true);
	let mut task = pin!(calls.run(&state, &always, Ok(Some(7)), Outcome::Done, true));
	assert!(poll(task.as_mut()).is_pending());
	state.permissions.update(|p| p.location = Grant::Needed);
	calls.waiting.set(false);
	assert_eq!(poll(task.as_mut()), Poll::Ready(false));
	assert_eq!(*calls.trace.borrow(), ["begin", "complete"]);
}

#[test]
fn an_unconfirmed_effect_keeps_its_hold_without_blocking_stop_or_other_requests() {
	for (action, outcome) in [
		(ON, Outcome::started(&Reply::failed("save failed"))),
		(LOCATION, Outcome::Unknown),
	] {
		let state = phone();
		let calls = Calls::new();
		assert!(poll(pin!(calls.run(&state, &action, Ok(Some(7)), outcome, true))).is_ready());
		assert!(!calls.trace.borrow().contains(&"complete"));
		assert_eq!(state.collection.get_untracked().notice, Some(UNKNOWN));
		assert!(matches!(route(&state, &action), Route::Ignore));
		assert!(matches!(route(&state, &OFF), Route::Pass));
		assert!(matches!(
			route(&state, &Action::Allow(Step::Usage)),
			Route::Check(_)
		));
	}
}

#[test]
fn refusal_settles_and_checkpoint_failure_does_not_replay_success() {
	let state = phone();
	let calls = Calls::new();
	assert!(
		poll(pin!(calls.run(
			&state,
			&LOCATION,
			Ok(Some(7)),
			Outcome::Refused,
			true
		)))
		.is_ready()
	);
	assert_eq!(*calls.trace.borrow(), ["begin", "location", "complete"]);
	calls.trace.borrow_mut().clear();
	assert!(
		poll(pin!(calls.run(
			&state,
			&ON,
			Ok(Some(7)),
			Outcome::started(&Reply::ok()),
			false
		)))
		.is_ready()
	);
	let notice = state.collection.get_untracked().notice;
	assert!(notice.unwrap().starts_with("Request processed"));
	assert!(matches!(route(&state, &ON), Route::Ignore));
	assert_eq!(state.collection.get_untracked().notice, notice);
	assert_eq!(*calls.trace.borrow(), ["begin", "start", "complete"]);
}

#[test]
fn existing_collection_and_sync_continue_during_admission() {
	let state = phone();
	state.snapshot.update(|s| s.collecting = true);
	let calls = Calls::new();
	calls.waiting.set(true);
	let mut task = pin!(calls.run(&state, &LOCATION, Ok(Some(7)), Outcome::Done, true));
	assert!(poll(task.as_mut()).is_pending());
	for command in [
		Command::Tick,
		Command::Upload,
		Command::HealthPlan,
		Command::UsagePlan,
	] {
		assert!(matches!(
			route(&state, &Action::Command(command)),
			Route::Pass
		));
	}
	let mut next = state.snapshot.get_untracked();
	next.waiting += 1;
	next.version += 1;
	state.apply_snapshot(next);
	assert!(state.snapshot.get_untracked().collecting);
	calls.waiting.set(false);
	assert_eq!(poll(task.as_mut()), Poll::Ready(true));
	assert_eq!(*calls.trace.borrow(), ["begin", "location", "complete"]);
}
