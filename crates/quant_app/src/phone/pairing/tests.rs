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

fn link() -> String {
	format!("quant://link?addr=localhost:7717&fp={}", "ab".repeat(32))
}

fn phone() -> State {
	let state = State::new(Arc::new(|_| panic!("unexpected action")));
	state.apply_snapshot(Snapshot {
		session_nonce: "abc123def456".into(),
		device_id: Some("phone".into()),
		vault_generation: 1,
		..Snapshot::default()
	});
	state.pairing.set(true);
	state.link.set(link());
	state
}

struct Service {
	admission: Result<Option<u8>, PairStatus>,
	reply: Reply,
	pause: Cell<Option<&'static str>>,
	marker: Cell<Option<Marker>>,
	reviewed: Cell<Option<Marker>>,
	worker: RefCell<Option<Snapshot>>,
	storage_error: Option<&'static str>,
	calls: RefCell<Vec<&'static str>>,
	checkpoint: Result<(), ()>,
}

impl Service {
	fn granted() -> Self {
		Self {
			admission: Ok(Some(7)),
			reply: Reply::ok(),
			pause: Cell::new(None),
			marker: Cell::default(),
			reviewed: Cell::default(),
			worker: RefCell::default(),
			storage_error: None,
			calls: RefCell::default(),
			checkpoint: Ok(()),
		}
	}

	fn pending_marker(&self) -> Option<Marker> {
		self.marker
			.get()
			.filter(|marker| Some(*marker) != self.reviewed.get())
	}

	async fn step(&self, name: &'static str) {
		self.calls.borrow_mut().push(name);
		poll_fn(|_| {
			if self.pause.get() == Some(name) {
				Poll::Pending
			} else {
				Poll::Ready(())
			}
		})
		.await;
	}
}

impl Host for Service {
	type Token = u8;

	async fn pending(&self) -> Result<Option<Marker>, ()> {
		self.step("read").await;
		if self.storage_error == Some("read") {
			return Err(());
		}
		Ok(self.pending_marker())
	}

	async fn snapshot(&self) -> Result<Snapshot, ()> {
		self.step("watch").await;
		self.worker.borrow().clone().ok_or(())
	}

	async fn begin(&self) -> Result<Option<u8>, PairStatus> {
		self.step("begin").await;
		self.admission
	}

	async fn mark(&self, marker: Marker) -> Result<(), ()> {
		if self.storage_error == Some("reserve") {
			self.step("reserve").await;
			return Err(());
		}
		assert!(self.pending_marker().is_none());
		self.marker.set(Some(marker));
		self.step("reserve").await;
		Ok(())
	}

	async fn acknowledge(&self, marker: Marker) -> Result<(), ()> {
		self.step("clear").await;
		if self.storage_error == Some("clear") {
			return Err(());
		}
		self.reviewed.set(Some(marker));
		Ok(())
	}

	async fn send(&self, command: Command) -> Reply {
		if command == Command::Forget {
			// The worker publishes its new snapshot even if the bridge
			// subsequently loses the reply.
			{
				let mut worker = self.worker.borrow_mut();
				let snapshot = worker.as_mut().unwrap();
				snapshot.version += 1;
				// clear_companion and forget each advance the generation.
				snapshot.vault_generation += 2;
				snapshot.vault = None;
				snapshot.link = Link::Unpaired;
			}
			self.step("forget").await;
			return self.reply.clone();
		}
		assert!(self.pending_marker().is_some());
		assert!(matches!(command, Command::Pair { link: value } if value == link()));
		self.step("send").await;
		self.reply.clone()
	}

	async fn complete(&self, token: u8) -> Result<(), ()> {
		assert_eq!(token, 7);
		self.step("complete").await;
		self.checkpoint
	}
}

fn poll(future: Pin<&mut impl Future<Output = ()>>) -> Poll<()> {
	future.poll(&mut Context::from_waker(Waker::noop()))
}

fn submit(state: &State, service: &Service) {
	let attempt = Attempt::reserve(state, link()).unwrap();
	assert!(poll(pin!(attempt.run(service))).is_ready());
}

#[test]
fn disabled_sends_once_without_a_checkpoint_and_granted_settles_once() {
	for token in [None, Some(7)] {
		let service = Service {
			admission: Ok(token),
			..Service::granted()
		};
		let state = phone();
		state.invite.set(Invite::parse(&link()));
		service.pause.set(Some("begin"));
		let attempt = Attempt::reserve(&state, link()).unwrap();
		let mut task = pin!(attempt.run(&service));
		assert!(poll(task.as_mut()).is_pending());
		assert_eq!(*service.calls.borrow(), ["read", "begin"]);
		assert!(Recovery::start(&state).is_none());
		assert!(Attempt::reserve(&state, link()).is_none());
		assert!(state.invite.get_untracked().is_some());
		service.pause.set(Some("send"));
		assert!(poll(task.as_mut()).is_pending());
		assert!(Recovery::start(&state).is_none());
		assert!(Attempt::reserve(&state, link()).is_none());
		assert!(state.invite.get_untracked().is_none());
		service.pause.set(None);
		assert!(poll(task.as_mut()).is_ready());
		let mut expected = vec!["read", "begin", "reserve", "send"];
		if token.is_some() {
			expected.push("complete");
		}
		expected.push("clear");
		assert_eq!(*service.calls.borrow(), expected);
		assert!(service.pending_marker().is_none());
	}
}

#[test]
fn denied_and_unavailable_leave_the_link_and_do_not_submit() {
	for reason in [DENIED, UNAVAILABLE] {
		let service = Service {
			admission: Err(reason),
			..Service::granted()
		};
		let state = phone();
		state.invite.set(Invite::parse(&link()));
		submit(&state, &service);
		assert!(state.pair_status.get_untracked() == reason);
		assert!(state.invite.get_untracked().is_some());
		assert_eq!(*service.calls.borrow(), ["read", "begin"]);
	}
}

#[test]
fn late_grant_or_marker_cannot_revive_a_changed_request() {
	for pause in ["begin", "reserve"] {
		for change in [
			"edit", "back", "reopen", "dismiss", "replace", "vault", "session", "owner", "cancel",
		] {
			let state = phone();
			if change == "dismiss" {
				state.invite.set(Invite::parse(&link()));
			}
			let service = Service::granted();
			service.pause.set(Some(pause));
			let attempt = Attempt::reserve(&state, link()).unwrap();
			let mut task = pin!(attempt.run(&service));
			assert!(poll(task.as_mut()).is_pending());
			match change {
				"edit" => state.link.set("different".into()),
				"back" => state.pairing.set(false),
				"reopen" => {
					assert!(state.go_back());
					assert!(!state.pairing.get_untracked());
					// Restore exactly the same input before the pending call
					// returns.
					state.pairing.set(true);
					assert_eq!(state.link.get_untracked(), link());
				}
				"dismiss" => state.invite.set(None),
				"replace" => state.invite.set(Invite::parse(&link())),
				"vault" | "session" | "owner" => {
					let original = state.snapshot.get_untracked();
					let mut changed = original.clone();
					if change == "vault" {
						changed.vault_generation += 1;
					} else {
						changed.session_nonce = "restarted".into();
					}
					state.apply_snapshot(changed);
					if change != "owner" {
						state.apply_snapshot(original);
					}
				}
				_ => state.cancel_pair(),
			}
			assert!(Attempt::reserve(&state, link()).is_none());
			service.pause.set(None);
			assert!(poll(task.as_mut()).is_ready());
			let expected_status = if change == "owner" {
				PairStatus::Ready(None)
			} else {
				CHANGED
			};
			assert!(state.pair_status.get_untracked() == expected_status);
			assert!(service.pending_marker().is_none());
			let expected: &[&str] = if pause == "begin" {
				&["read", "begin", "complete"]
			} else {
				&["read", "begin", "reserve", "complete", "clear"]
			};
			assert_eq!(service.calls.borrow().as_slice(), expected);
		}
	}
}

#[test]
fn cancelled_without_a_grant_never_completes() {
	for admission in [Ok(None), Err(DENIED), Err(UNAVAILABLE)] {
		let service = Service {
			admission,
			..Service::granted()
		};
		let state = phone();
		service.pause.set(Some("begin"));
		let attempt = Attempt::reserve(&state, link()).unwrap();
		let mut task = pin!(attempt.run(&service));
		assert!(poll(task.as_mut()).is_pending());
		state.cancel_pair();
		service.pause.set(None);
		assert!(poll(task.as_mut()).is_ready());
		assert_eq!(*service.calls.borrow(), ["read", "begin"]);
	}
}

#[test]
fn failed_unused_settlement_keeps_the_marker_and_never_retries() {
	let service = Service {
		checkpoint: Err(()),
		..Service::granted()
	};
	let state = phone();
	service.pause.set(Some("reserve"));
	let attempt = Attempt::reserve(&state, link()).unwrap();
	let mut task = pin!(attempt.run(&service));
	assert!(poll(task.as_mut()).is_pending());
	state.cancel_pair();
	service.pause.set(Some("complete"));
	assert!(poll(task.as_mut()).is_pending());
	assert!(Attempt::reserve(&state, link()).is_none());
	service.pause.set(None);
	assert!(poll(task.as_mut()).is_ready());
	assert!(state.pair_status.get_untracked() == UNSETTLED);
	assert!(service.pending_marker().is_some());
	assert!(Attempt::reserve(&state, link()).is_none());
	submit(&phone(), &service);
	assert_eq!(
		*service.calls.borrow(),
		["read", "begin", "reserve", "complete", "read"]
	);
}

#[test]
fn late_unused_settlement_leaves_the_new_owner_alone() {
	let service = Service::granted();
	let state = phone();
	service.pause.set(Some("begin"));
	let attempt = Attempt::reserve(&state, link()).unwrap();
	let mut task = pin!(attempt.run(&service));
	assert!(poll(task.as_mut()).is_pending());
	state.cancel_pair();
	service.pause.set(Some("complete"));
	assert!(poll(task.as_mut()).is_pending());
	let mut next = state.snapshot.get_untracked();
	next.vault_generation += 1;
	state.apply_snapshot(next);
	state.pair_status.set(DENIED);
	state.pairing.set(false);
	service.pause.set(None);
	assert!(poll(task.as_mut()).is_ready());
	assert!(state.pair_status.get_untracked() == DENIED);
	assert!(!state.pairing.get_untracked());
	assert_eq!(*service.calls.borrow(), ["read", "begin", "complete"]);
}

#[test]
fn only_definitive_refusal_settles_and_allows_a_new_request() {
	let service = Service {
		reply: Reply::failed("That link can't be used: bad certificate fingerprint"),
		..Service::granted()
	};
	let state = phone();
	submit(&state, &service);
	assert_eq!(
		*service.calls.borrow(),
		["read", "begin", "reserve", "send", "complete", "clear"]
	);
	assert!(state.pair_status.get_untracked().available());
}

#[test]
fn uncertain_outcomes_and_interruption_never_replay_on_restart() {
	for pause in [None, Some("reserve"), Some("send"), Some("complete")] {
		let service = Service {
			reply: if pause.is_none() {
				Reply::failed("The vault did not answer: timeout")
			} else {
				Reply::ok()
			},
			..Service::granted()
		};
		service.pause.set(pause);
		let state = phone();
		{
			let attempt = Attempt::reserve(&state, link()).unwrap();
			let mut task = pin!(attempt.run(&service));
			assert_eq!(poll(task.as_mut()).is_pending(), pause.is_some());
		}
		assert!(service.pending_marker().is_some());
		assert!(Attempt::reserve(&state, link()).is_none());
		assert_eq!(
			service.calls.borrow().contains(&"complete"),
			pause == Some("complete")
		);
		service.calls.borrow_mut().clear();
		service.pause.set(None);
		let restarted = phone();
		submit(&restarted, &service);
		assert!(restarted.pair_status.get_untracked() == UNKNOWN);
		assert_eq!(*service.calls.borrow(), ["read"]);
	}
}

#[test]
fn lost_snapshot_stream_disallows_late_and_future_requests() {
	let service = Service::granted();
	let state = phone();
	service.pause.set(Some("begin"));
	let attempt = Attempt::reserve(&state, link()).unwrap();
	let mut task = pin!(attempt.run(&service));
	assert!(poll(task.as_mut()).is_pending());
	state.pair_status.set(LOST_SERVICE);
	service.pause.set(None);
	assert!(poll(task.as_mut()).is_ready());
	assert!(Attempt::reserve(&state, link()).is_none());
	assert!(state.pair_status.get_untracked() == LOST_SERVICE);
	assert_eq!(*service.calls.borrow(), ["read", "begin", "complete"]);
}

#[test]
fn marker_errors_never_send_without_a_claim_or_reverse_success() {
	for failed in ["read", "reserve", "clear"] {
		let service = Service {
			storage_error: Some(failed),
			..Service::granted()
		};
		let state = phone();
		submit(&state, &service);
		if failed == "clear" {
			assert!(
				review(&state)
					== Recovery::Local(service.pending_marker().unwrap(), ACCEPTED_UNSAVED)
			);
			assert!(service.pending_marker().is_some());
			assert_eq!(
				*service.calls.borrow(),
				["read", "begin", "reserve", "send", "complete", "clear"]
			);
		} else if failed == "reserve" {
			assert!(!state.pair_status.get_untracked().available());
			assert_eq!(
				*service.calls.borrow(),
				["read", "begin", "reserve", "complete"]
			);
		} else {
			assert_eq!(*service.calls.borrow(), ["read"]);
		}
	}
}

#[test]
fn unrecognized_and_contradictory_replies_never_acknowledge_a_hold() {
	for reply in [
		Reply::failed("cancelled"),
		Reply::failed("That link can't be used: unexpected response"),
		Reply {
			ok: true,
			error: Some("transport".into()),
			data: None,
		},
	] {
		let service = Service {
			reply,
			..Service::granted()
		};
		let state = phone();
		submit(&state, &service);
		assert!(review(&state) == Recovery::Local(service.pending_marker().unwrap(), UNCERTAIN));
		assert!(service.pending_marker().is_some());
		assert_eq!(
			*service.calls.borrow(),
			["read", "begin", "reserve", "send"]
		);
	}
}

#[test]
fn failed_checkpoint_preserves_accepted_result_and_marker() {
	let service = Service {
		checkpoint: Err(()),
		..Service::granted()
	};
	let state = phone();
	submit(&state, &service);
	assert!(review(&state) == Recovery::Local(service.pending_marker().unwrap(), ACCEPTED_UNSAVED));
	assert!(Attempt::reserve(&state, link()).is_none());
	assert!(service.pending_marker().is_some());
	assert_eq!(
		*service.calls.borrow(),
		["read", "begin", "reserve", "send", "complete"]
	);
}

fn lost_reply() -> Service {
	let service = Service {
		reply: Reply::failed("reply lost"),
		..Service::granted()
	};
	let original = phone();
	submit(&original, &service);
	assert!(review(&original) == Recovery::Local(service.pending_marker().unwrap(), UNCERTAIN));
	assert!(Attempt::reserve(&original, link()).is_none());
	assert_eq!(
		*service.calls.borrow(),
		["read", "begin", "reserve", "send"]
	);
	service.calls.borrow_mut().clear();
	service
}

fn restart(service: &Service, connection: Link) -> State {
	let state = phone();
	let snapshot = Snapshot {
		version: 3,
		session_nonce: "fedcba654321".into(),
		vault: Some("vault.local:7717".into()),
		link: connection,
		..state.snapshot.get_untracked()
	};
	state.apply_snapshot(snapshot.clone());
	service.worker.replace(Some(snapshot));
	let startup = Recovery::start(&state).unwrap();
	assert!(Recovery::start(&state).is_none());
	assert!(Attempt::reserve(&state, link()).is_none());
	assert!(poll(pin!(startup.run(&state, service))).is_ready());
	state
}

fn review(state: &State) -> Recovery {
	let PairStatus::Recovery(current) = state.pair_status.get_untracked() else {
		panic!("expected a local connection review")
	};
	current
}

fn press(state: &State, service: &Service) {
	let button = review(state);
	let task = button.reserve(state).unwrap();
	assert!(button.reserve(state).is_none());
	assert!(Attempt::reserve(state, link()).is_none());
	assert!(poll(pin!(task.run(state, service))).is_ready());
}

#[test]
fn restart_requires_desktop_confirmation_and_never_replays_the_link() {
	for link_state in [
		Link::Ready,
		Link::Pending {
			code: "K7QD-M2XA".into(),
		},
	] {
		let service = lost_reply();
		let state = restart(&service, link_state.clone());
		assert!(matches!(review(&state), Recovery::Found(_)));
		assert!(Attempt::reserve(&state, link()).is_none());
		press(&state, &service);
		let confirm = review(&state);
		assert!(matches!(confirm, Recovery::Verify(..)));
		assert!(service.pending_marker().is_some());
		assert_eq!(*service.calls.borrow(), ["read", "read", "watch"]);
		press(&state, &service);
		assert!(confirm.reserve(&state).is_none());
		assert!(state.pair_status.get_untracked().available());
		assert_eq!(state.snapshot.get_untracked().link, link_state);
		assert!(state.link.get_untracked().is_empty());
		assert!(service.pending_marker().is_none());
		assert_eq!(
			*service.calls.borrow(),
			["read", "read", "watch", "read", "watch", "clear", "read"]
		);
		let next = restart(&service, link_state);
		assert!(next.pair_status.get_untracked() == PairStatus::Ready(None));
		assert_eq!(service.calls.borrow().last(), Some(&"read"));
	}
}

#[test]
fn offline_or_unsafe_worker_waits_for_an_explicit_local_recheck() {
	for unavailable in [
		Link::Unpaired,
		Link::Revoked,
		Link::Connecting,
		Link::Unreachable {
			reason: "offline".into(),
		},
		Link::Pending {
			code: String::new(),
		},
	] {
		let service = lost_reply();
		let state = restart(&service, unavailable);
		press(&state, &service);
		assert!(matches!(review(&state), Recovery::Unresolved(_)));
		let mut next = state.snapshot.get_untracked();
		next.version += 1;
		next.link = Link::Ready;
		state.apply_snapshot(next.clone());
		service.worker.replace(None);
		press(&state, &service);
		assert!(matches!(review(&state), Recovery::Unresolved(_)));
		service.worker.replace(Some(next));
		assert!(service.pending_marker().is_some());
		press(&state, &service);
		assert!(matches!(review(&state), Recovery::Verify(..)));
		assert!(
			service
				.calls
				.borrow()
				.iter()
				.all(|step| matches!(*step, "read" | "watch"))
		);
	}
}

#[test]
fn confirmation_requires_the_same_fresh_live_connection_and_no_open_invitation() {
	for change in [
		"version",
		"device",
		"session",
		"generation",
		"vault",
		"code",
		"invite",
		"missing",
		"marker",
	] {
		let service = lost_reply();
		let state = restart(
			&service,
			Link::Pending {
				code: "K7QD-M2XA".into(),
			},
		);
		press(&state, &service);
		let mut different = state.snapshot.get_untracked();
		match change {
			"version" => different.version -= 1,
			"device" => different.device_id = None,
			"session" => different.session_nonce = "123456789abc".into(),
			"generation" => different.vault_generation += 1,
			"vault" => different.vault = Some("another vault".into()),
			"code" => {
				different.link = Link::Pending {
					code: "K7QD-M2XB".into(),
				}
			}
			"invite" => state.invite.set(Invite::parse(&link())),
			"marker" => service.marker.set(Marker::new("111111111111")),
			_ => {}
		}
		service
			.worker
			.replace((change != "missing").then_some(different));
		press(&state, &service);
		assert!(matches!(review(&state), Recovery::Unresolved(_)));
		assert!(service.pending_marker().is_some());
		assert_eq!(state.invite.get_untracked().is_some(), change == "invite");
		assert!(!service.calls.borrow().contains(&"clear"));
	}
}

#[test]
fn cancelled_or_replaced_review_never_authorizes_a_late_confirmation() {
	for change in ["cancel", "owner", "service"] {
		let service = lost_reply();
		let state = restart(&service, Link::Ready);
		press(&state, &service);
		let old = review(&state);
		old.cancel(&state);
		press(&state, &service);
		assert!(old.reserve(&state).is_none());
		let confirm = review(&state);
		let check = confirm.reserve(&state).unwrap();
		service.pause.set(Some("watch"));
		let mut waiting = pin!(check.run(&state, &service));
		assert!(poll(waiting.as_mut()).is_pending());
		assert!(confirm.reserve(&state).is_none());
		assert!(Attempt::reserve(&state, link()).is_none());
		match change {
			"cancel" => state.cancel_pair(),
			"owner" => {
				let original = state.snapshot.get_untracked();
				let mut next = original.clone();
				next.vault_generation += 1;
				state.apply_snapshot(next);
				state.apply_snapshot(original);
			}
			_ => state.pair_status.set(LOST_SERVICE),
		}
		service.pause.set(None);
		assert!(poll(waiting.as_mut()).is_ready());
		assert!(confirm.reserve(&state).is_none());
		assert!(service.pending_marker().is_some());
		assert!(!service.calls.borrow().contains(&"clear"));
		assert!(!state.pair_status.get_untracked().available());
	}
}

#[test]
fn pending_marker_is_opaque_and_needs_a_different_worker_even_on_guest_restart() {
	let service = lost_reply();
	let marker = service.pending_marker().unwrap();
	assert!(Marker::decode(marker.bytes()) == Ok(marker));
	assert_eq!(marker.bytes().len(), 16);
	assert!(Marker::decode(b"pending").is_err());
	assert!(Marker::decode(b"abc123def456\0\0\0\0").is_err());
	assert!(Marker::decode(b"abc123def45z\x01\0\0\0").is_err());
	assert!(Marker::decode(link().as_bytes()).is_err());
	assert!(Marker::new("abc123def456").unwrap() != marker);
	let state = restart(&service, Link::Ready);
	let mut snapshot = state.snapshot.get_untracked();
	snapshot.session_nonce = "abc123def456".into();
	state.apply_snapshot(snapshot.clone());
	service.worker.replace(Some(snapshot));
	press(&state, &service);
	assert!(matches!(review(&state), Recovery::Unresolved(_)));
	assert!(service.pending_marker() == Some(marker));
	assert!(!service.calls.borrow().contains(&"clear"));
}

#[test]
fn storage_failure_and_late_acknowledgement_cannot_clear_another_attempt() {
	let mut service = lost_reply();
	service.storage_error = Some("read");
	let state = restart(&service, Link::Ready);
	assert!(matches!(review(&state), Recovery::Unavailable));
	service.storage_error = None;
	press(&state, &service);
	press(&state, &service);
	service.storage_error = Some("clear");
	press(&state, &service);
	assert!(service.pending_marker().is_some());
	assert!(!state.pair_status.get_untracked().available());
	service.storage_error = None;
	let state = restart(&service, Link::Ready);
	press(&state, &service);
	let check = review(&state).reserve(&state).unwrap();
	service.pause.set(Some("clear"));
	let mut task = pin!(check.run(&state, &service));
	assert!(poll(task.as_mut()).is_pending());
	let other = Marker::new("123456789abc").unwrap();
	service.marker.set(Some(other));
	service.pause.set(None);
	assert!(poll(task.as_mut()).is_ready());
	assert!(service.pending_marker() == Some(other));
	assert!(!state.pair_status.get_untracked().available());
	assert!(
		service
			.calls
			.borrow()
			.iter()
			.all(|step| matches!(*step, "read" | "watch" | "clear"))
	);
}

#[test]
fn recovery_shows_the_desktop_check_and_allows_backing_out_without_sending() {
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	let service = lost_reply();
	let state = restart(
		&service,
		Link::Pending {
			code: "K7QD-M2XA".into(),
		},
	);
	let view = state.clone();
	let mut tester =
		WidgetTester::new(move || super::super::Screen(view.clone()), 390.0, 840.0).unwrap();
	tester.tap(&Finder::test_id("pair-review")).unwrap();
	// The native test drives the reserved task in place of the Wasm executor.
	assert!(poll(pin!(review(&state).run(&state, &service))).is_ready());
	tester.pump();
	tester
		.get_by_text("vault.local:7717 · Waiting for approval. Match code K7QD-M2XA on desktop.")
		.unwrap();
	tester.tap(&Finder::test_id("pair-confirm")).unwrap();
	assert!(matches!(review(&state), Recovery::Confirming(..)));
	tester.tap(&Finder::test_id("pair-cancel")).unwrap();
	assert!(matches!(review(&state), Recovery::Found(_)));
	assert!(service.pending_marker().is_some());
	assert_eq!(*service.calls.borrow(), ["read", "read", "watch"]);
}

fn offline() -> Link {
	Link::Unreachable {
		reason: "timed out".into(),
	}
}

#[test]
fn forget_after_unreachable_pair_allows_a_new_invite_on_the_next_launch() {
	use leptoskit_testing::Finder;
	use leptoskit_testing::WidgetTester;

	use super::super::Action;

	for cold in [false, true] {
		let mut service = Service {
			reply: Reply::failed("The vault did not answer: timeout"),
			..Service::granted()
		};
		let original = phone();
		original.invite.set(Invite::parse(&link()));
		submit(&original, &service);
		let saved = Snapshot {
			version: 2,
			link: offline(),
			vault: Some("vault.local:7717".into()),
			vault_generation: 3,
			..original.snapshot.get_untracked()
		};
		original.apply_snapshot(saved.clone());
		service.worker.replace(Some(saved));
		assert_eq!(
			*service.calls.borrow(),
			["read", "begin", "reserve", "send"]
		);
		let marker = service.pending_marker().unwrap();
		let mut state = if cold {
			let state = restart(&service, offline());
			state.pairing.set(false);
			state.invite.set(Invite::parse(&link()));
			state
		} else {
			original
		};
		let (sender, receiver) = std::sync::mpsc::channel();
		state.act = Arc::new(move |action| sender.send(action).unwrap());
		let view = state.clone();
		let mut tester =
			WidgetTester::new(move || super::super::Screen(view.clone()), 390.0, 4000.0).unwrap();
		if cold {
			tester.tap(&Finder::test_id("invite-dismiss")).unwrap();
		}
		tester.tap(&Finder::test_id("forget")).unwrap();
		assert_eq!(
			receiver.try_recv().unwrap(),
			Action::Command(Command::Forget)
		);
		assert!(receiver.try_recv().is_err());
		service.calls.borrow_mut().clear();
		service.reply = Reply::ok();
		service.pause.set(Some("forget"));
		let forget = Forget::reserve(&state).unwrap();
		let mut task = pin!(forget.run(&service));
		assert!(poll(task.as_mut()).is_pending());
		assert!(Forget::reserve(&state).is_none());
		if cold {
			state.apply_snapshot(service.worker.borrow().clone().unwrap());
		}
		service.pause.set(Some("clear"));
		assert!(poll(task.as_mut()).is_pending());
		tester.pump();
		assert!(tester.find(&Finder::test_id("welcome")).is_err());
		assert!(Attempt::reserve(&state, link()).is_none());
		assert!(service.pending_marker() == Some(marker));
		service.pause.set(None);
		assert!(poll(task.as_mut()).is_ready());
		tester.pump();
		if cold {
			tester.find(&Finder::test_id("welcome")).unwrap();
		}
		assert!(state.pair_status.get_untracked().available());
		assert!(service.reviewed.get() == Some(marker));
		assert!(Forget::reserve(&state).is_none());
		assert_eq!(
			*service.calls.borrow(),
			["read", "watch", "forget", "watch", "read", "clear", "read"]
		);

		let next = phone();
		next.pairing.set(false);
		next.invite.set(Invite::parse(&link()));
		let startup = Recovery::start(&next).unwrap();
		assert!(poll(pin!(startup.run(&next, &service))).is_ready());
		let tester =
			WidgetTester::new(move || super::super::Screen(next.clone()), 390.0, 840.0).unwrap();
		tester.find(&Finder::test_id("invite-connect")).unwrap();
	}
}

#[test]
fn forget_needs_a_clean_reply_fresh_transition_and_the_same_marker_and_owner() {
	for change in [
		"failure",
		"contradiction",
		"session",
		"device",
		"generation",
		"version",
		"vault",
		"link",
		"missing",
		"owner",
		"marker",
		"replaced",
		"read",
		"clear",
		"lost",
	] {
		let mut service = lost_reply();
		let state = restart(&service, offline());
		service.reply = match change {
			"failure" => Reply::failed("reply lost"),
			"contradiction" => {
				Reply {
					ok: true,
					error: Some("transport".into()),
					data: None,
				}
			}
			_ => Reply::ok(),
		};
		service.storage_error = match change {
			"read" => Some("read"),
			"clear" => Some("clear"),
			_ => None,
		};
		if change == "marker" {
			service.marker.set(Marker::new("123456789abc"));
		}
		service.pause.set(Some("forget"));
		let mut task = pin!(Forget::reserve(&state).unwrap().run(&service));
		assert!(poll(task.as_mut()).is_pending());
		let mut after = service.worker.borrow().clone().unwrap();
		match change {
			"session" => after.session_nonce = "123456789abc".into(),
			"device" => after.device_id = None,
			"generation" => after.vault_generation += 1,
			"version" => after.version -= 1,
			"vault" => after.vault = Some("other".into()),
			"link" => after.link = Link::Ready,
			"replaced" => service.marker.set(Marker::new("123456789abc")),
			"lost" => state.pair_status.set(LOST_SERVICE),
			"owner" => {
				let original = state.snapshot.get_untracked();
				let mut other = original.clone();
				other.vault_generation += 1;
				state.apply_snapshot(other);
				state.apply_snapshot(original);
			}
			_ => state.apply_snapshot(after.clone()),
		}
		service
			.worker
			.replace((change != "missing").then_some(after));
		service.pause.set(None);
		assert!(poll(task.as_mut()).is_ready());
		assert!(!state.pair_status.get_untracked().available(), "{change}");
		assert!(service.pending_marker().is_some(), "{change}");
		assert_eq!(
			service.calls.borrow().contains(&"clear"),
			change == "clear",
			"{change}"
		);
		let startup = review(&restart(&service, Link::Unpaired));
		if change == "read" {
			assert!(startup == Recovery::Unavailable);
		} else {
			assert!(startup == Recovery::Found(service.pending_marker().unwrap()));
		}
	}
}

#[test]
fn ordinary_forget_does_not_need_storage_and_a_stale_button_cannot_forget_a_replacement() {
	let service = Service::granted();
	let state = restart(&service, Link::Ready);
	service.calls.borrow_mut().clear();
	let mut other = state.snapshot.get_untracked();
	other.vault_generation += 1;
	service.worker.replace(Some(other.clone()));
	assert!(poll(pin!(Forget::reserve(&state).unwrap().run(&service))).is_ready());
	assert_eq!(*service.calls.borrow(), ["watch"]);
	state.apply_snapshot(other);
	assert!(poll(pin!(Forget::reserve(&state).unwrap().run(&service))).is_ready());
	assert_eq!(
		*service.calls.borrow(),
		["watch", "watch", "forget", "watch"]
	);
	assert_eq!(state.snapshot.get_untracked().link, Link::Unpaired);
	assert!(state.pair_status.get_untracked().available());
}

#[test]
fn late_pair_reply_and_late_forget_receipt_cannot_unlock_a_replacement() {
	let service = Service::granted();
	let state = phone();
	service.pause.set(Some("send"));
	let mut pair = pin!(Attempt::reserve(&state, link()).unwrap().run(&service));
	assert!(poll(pair.as_mut()).is_pending());
	let saved = Snapshot {
		version: 2,
		link: offline(),
		vault: Some("vault.local:7717".into()),
		vault_generation: 3,
		..state.snapshot.get_untracked()
	};
	state.apply_snapshot(saved.clone());
	service.worker.replace(Some(saved));
	service.pause.set(Some("clear"));
	let mut forget = pin!(Forget::reserve(&state).unwrap().run(&service));
	assert!(poll(forget.as_mut()).is_pending());
	let newer = Marker::new("abc123def456").unwrap();
	service.marker.set(Some(newer));
	service.pause.set(None);
	assert!(poll(forget.as_mut()).is_ready());
	assert!(poll(pair.as_mut()).is_ready());
	assert!(service.pending_marker() == Some(newer));
	assert!(!state.pair_status.get_untracked().available());
	assert!(!service.calls.borrow().contains(&"complete"));
}
