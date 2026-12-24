use std::cell::Cell;
use std::future::pending;
use std::future::ready;
use std::sync::Arc;
use std::sync::Mutex;
use std::task::Context;
use std::task::Waker;

use leptoskit::prelude::Set;
use quant_model::phone::CompanionAgentRow;
use quant_model::phone::CompanionMessageReply;
use quant_model::phone::CompanionMessageRow;
use quant_model::phone::CompanionReplyStatus;
use quant_model::phone::StatsState;

use super::*;
use crate::phone::Action;

const AGENT: &str = "cli_11111111111111111111111111111111";
const ID: &str = "ques_22222222222222222222222222222222";

fn run(future: impl Future<Output = ()>) {
	assert!(
		pin!(future)
			.poll(&mut Context::from_waker(Waker::noop()))
			.is_ready()
	);
}

fn phone() -> (State, Arc<Mutex<Vec<Action>>>) {
	let actions = Arc::new(Mutex::new(Vec::new()));
	let log = Arc::clone(&actions);
	let state = State::new(Arc::new(move |action| log.lock().unwrap().push(action)));
	state.apply_snapshot(Snapshot {
		session_nonce: "abc123def456".into(),
		vault_generation: 1,
		device_id: Some("phone".into()),
		vault: Some("vault".into()),
		link: Link::Ready,
		ask: StatsState {
			access: StatsAccess::Ready,
			..StatsState::default()
		},
		..Snapshot::default()
	});
	state.segment.set(Segment::Ask);
	(state, actions)
}

fn reserve() -> (State, u64, Command) {
	let (state, actions) = phone();
	state.ask_ui.update(|ui| {
		ui.agents.push(CompanionAgentRow {
			id: AGENT.into(),
			name: "Agent".into(),
			detail: None,
		});
	});
	state.select_ask_recipient(AGENT.into());
	state.set_ask_draft("First");
	state.submit_ask_question();
	state.submit_ask_question();
	state.check_ask_submission();
	let mut actions = actions.lock().unwrap();
	assert_eq!(actions.len(), 1);
	let Action::SendAskMessage {
		request_id,
		to,
		question,
		dedupe,
	} = actions.pop().unwrap()
	else {
		panic!("expected a single send")
	};
	(
		state,
		request_id,
		Command::SendCompanionMessage {
			to,
			question,
			dedupe,
		},
	)
}

fn sent() -> Reply {
	Reply::data(ReplyData::CompanionMessage {
		reply: CompanionMessageReply {
			access: StatsAccess::Ready,
			approve: None,
			problem: None,
			message: Some(CompanionMessageRow {
				id: ID.into(),
				to_id: AGENT.into(),
				to_name: "Agent".into(),
				question: "Redacted".into(),
				submitted: "Today".into(),
				submitted_ms: 1,
				status: CompanionReplyStatus::Waiting,
				answer: None,
				answered: None,
				answered_ms: None,
				citations: Vec::new(),
			}),
		},
	})
}

fn receipt() -> Reply {
	Reply::data(ReplyData::CompanionMessageRecovered {
		id: ID.into(),
		recipient: AGENT.into(),
	})
}

#[test]
fn denied_or_unavailable_keeps_the_draft_and_never_dispatches() {
	for reason in [DENIED, UNAVAILABLE] {
		let (state, seq, command) = reserve();
		run(send(
			&state,
			seq,
			command,
			ready(Err::<Option<u8>, _>(reason)),
			pending(),
			async |_| panic!("sent"),
			async |_| panic!("settled"),
		));
		let ui = state.ask_ui.get_untracked();
		assert_eq!(ui.submission, Submission::Idle);
		assert_eq!(ui.draft_question, "First");
		assert_eq!(ui.receipt_notice, Some(reason));
	}
}

#[test]
fn disabled_and_granted_dispatch_once_and_only_a_live_grant_settles() {
	for token in [None, Some(7)] {
		let (state, seq, command) = reserve();
		let settled = Cell::new(None);
		run(send(
			&state,
			seq,
			command,
			ready(Ok(token)),
			ready(Ok(state.snapshot.get_untracked())),
			async |cmd| {
				assert!(matches!(cmd, Command::SendCompanionMessage { .. }));
				assert_eq!(
					state.ask_ui.get_untracked().submission,
					Submission::Dispatched
				);
				sent()
			},
			async |grant| {
				assert_eq!(settled.replace(Some(grant)), None);
				false // A failed completion cannot undo a confirmed submission.
			},
		));
		assert_eq!(settled.get(), token);
		let ui = state.ask_ui.get_untracked();
		assert_eq!(ui.messages[0].id, ID);
		assert_eq!(ui.draft_question, "");
		assert!(ui.draft_dedupe.is_none());
		assert_eq!(ui.draft_clear_epoch, 1);
		assert_eq!(ui.receipt_notice.is_some(), token.is_some());
	}
}

#[test]
fn late_grant_after_edit_cancel_or_leaving_ask_is_unused() {
	for change in 0..4 {
		let (state, seq, command) = reserve();
		let settled = Cell::new(None);
		run(send(
			&state,
			seq,
			command,
			async {
				match change {
					0 => {
						state.set_ask_draft("Second");
						state.set_ask_draft("First");
					}
					1 => state.cancel_ask_admission(),
					2 => {
						state.select_segment(Segment::Phone);
						state.select_segment(Segment::Ask);
					}
					_ => state.select_ask_recipient("different".into()),
				}
				Ok(Some(7))
			},
			pending(),
			async |_| panic!("stale send"),
			async |grant| {
				settled.set(Some(grant));
				true
			},
		));
		assert_eq!(settled.get(), Some(7));
		assert_eq!(state.ask_ui.get_untracked().draft_question, "First");
	}
}

#[test]
fn fresh_owner_is_required_and_edits_during_the_watch_cancel_dispatch() {
	for change in 0..4 {
		let (state, seq, command) = reserve();
		let settled = Cell::new(false);
		run(send(
			&state,
			seq,
			command,
			ready(Ok(Some(7))),
			async {
				let mut fresh = state.snapshot.get_untracked();
				match change {
					0 => fresh.session_nonce = "999999999999".into(),
					1 => fresh.vault_generation += 1,
					2 => state.set_ask_draft("Second"),
					_ => return Err("worker stopped".into()),
				}
				Ok(fresh)
			},
			async |_| panic!("stale send"),
			async |grant| {
				assert_eq!(grant, 7);
				settled.set(true);
				true
			},
		));
		assert!(settled.get());
		assert_eq!(state.ask_ui.get_untracked().submission, Submission::Idle);
	}
}

#[test]
fn late_confirmation_never_clears_a_later_edit_or_enters_a_new_session() {
	for restart in [false, true] {
		let (state, seq, command) = reserve();
		let settled = Cell::new(false);
		run(send(
			&state,
			seq,
			command,
			ready(Ok(Some(7))),
			ready(Ok(state.snapshot.get_untracked())),
			async |_| {
				if restart {
					let mut fresh = state.snapshot.get_untracked();
					fresh.session_nonce = "999999999999".into();
					state.apply_snapshot(fresh);
				}
				state.set_ask_draft("Second");
				sent()
			},
			async |_| {
				settled.set(true);
				true
			},
		));
		assert!(settled.get());
		let ui = state.ask_ui.get_untracked();
		assert_eq!(ui.messages.is_empty(), restart);
		assert_eq!(ui.draft_question, "Second");
	}
}

#[test]
fn lost_or_unreadable_send_never_settles_and_check_preserves_the_editor() {
	let mut wrong = sent();
	if let Some(ReplyData::CompanionMessage { reply }) = &mut wrong.data {
		reply.message.as_mut().unwrap().to_id = "other".into();
	}
	for reply in [
		None,
		Some(Reply::failed("private diagnostic")),
		Some(Reply::ok()),
		Some(receipt()),
		Some(wrong),
		Some(Reply::data(ReplyData::CompanionMessage {
			reply: CompanionMessageReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: Some("diagnostic without a typed refusal".into()),
				message: None,
			},
		})),
	] {
		let (state, seq, command) = reserve();
		run(send(
			&state,
			seq,
			command,
			ready(Ok(Some(7))),
			ready(Ok(state.snapshot.get_untracked())),
			async |_| {
				match reply {
					Some(reply) => reply,
					None => bounded(pending(), ready(())).await,
				}
			},
			async |_| panic!("ambiguous settlement"),
		));
		let ui = state.ask_ui.get_untracked();
		assert_eq!(ui.submission, Submission::Idle);
		assert_eq!(ui.receipt_notice, Some(UNKNOWN));
		assert_eq!(ui.draft_question, "First");
		assert!(ui.draft_dedupe.is_some());
		state.check_ask_submission();
		run(check(
			&state,
			state.ask_ui.get_untracked().send_seq,
			async |cmd| {
				assert_eq!(*cmd, Command::RecoverCompanionMessage);
				receipt()
			},
		));
		assert_eq!(state.ask_ui.get_untracked().draft_question, "First");
	}
}

#[test]
fn restart_recovery_is_explicit_read_only_and_independent_of_the_editor() {
	let (state, actions) = phone();
	state.reload_ask();
	state.refresh_ask_messages();
	assert!(actions.lock().unwrap().drain(..).all(|a| {
		matches!(
			a,
			Action::LoadAskAgents { .. } | Action::LoadAskMessages { .. }
		)
	}));
	assert!(state.ask_ui.get_untracked().draft_question.is_empty());
	state.check_ask_submission();
	state.check_ask_submission();
	state.submit_ask_question();
	assert_eq!(
		*actions.lock().unwrap(),
		[Action::Command(Command::RecoverCompanionMessage)]
	);
	let seq = state.ask_ui.get_untracked().send_seq;
	run(check(&state, seq, async |cmd| {
		assert_eq!(*cmd, Command::RecoverCompanionMessage);
		state.set_ask_draft("New draft");
		receipt()
	}));
	let ui = state.ask_ui.get_untracked();
	assert_eq!(ui.receipt_notice, Some(RECOVERED));
	assert_eq!(ui.draft_question, "New draft");
	assert!(ui.messages.is_empty());
	run(check(&state, seq, async |_| panic!("duplicate check")));
}

#[test]
fn missing_malformed_or_old_host_receipt_and_stale_success_are_inconclusive() {
	let mut failed = receipt();
	failed.ok = false;
	for reply in [
		Reply::failed("unknown command"),
		Reply::ok(),
		failed,
		sent(),
		Reply::data(ReplyData::CompanionMessageRecovered {
			id: ID.into(),
			recipient: String::new(),
		}),
	] {
		let (state, _) = phone();
		state.check_ask_submission();
		let seq = state.ask_ui.get_untracked().send_seq;
		run(check(&state, seq, async |_| reply));
		assert_eq!(state.ask_ui.get_untracked().receipt_notice, Some(UNKNOWN));
		state.check_ask_submission();
		let next = state.ask_ui.get_untracked().send_seq;
		run(check(&state, next, async |_| {
			let mut fresh = state.snapshot.get_untracked();
			fresh.device_id = Some("another phone".into());
			state.apply_snapshot(fresh);
			receipt()
		}));
		assert!(state.ask_ui.get_untracked().receipt_notice.is_none());
	}
}
