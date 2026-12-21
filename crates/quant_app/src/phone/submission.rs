//! A send belongs to one live editor reservation. A receipt belongs to the
//! worker's private claim, which may predate this editor or even this guest.

use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;

use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Update;
use leptoskit::prelude::WithUntracked;
use quant_model::phone::Command;
use quant_model::phone::Link;
use quant_model::phone::Reply;
use quant_model::phone::ReplyData;
use quant_model::phone::Snapshot;
use quant_model::phone::StatsAccess;

use super::Segment;
use super::State;
use super::ask::Submission;

const UNKNOWN: &str = "Couldn’t confirm submission. Check submission and refresh your questions \
                       before sending again.";
const RECOVERED: &str = "The vault received a pending question. Refresh your questions to review \
                         it. Nothing was resent.";
const CHANGED: &str = "Nothing sent. Check your vault and selected agent before sending.";
#[cfg(any(
	test,
	all(any(feature = "ios", feature = "android"), not(feature = "watch"))
))]
pub(super) const DENIED: &str = "Update whelmo before sending. You can still check a submission.";
#[cfg(any(
	test,
	all(any(feature = "ios", feature = "android"), not(feature = "watch"))
))]
pub(super) const UNAVAILABLE: &str = "Couldn’t check whether sending is allowed. Try again later.";

// The native worker bounds its own calls. Bound the guest callback too. A
// missing reply is inconclusive, even if the worker finished in the meantime.
pub(super) async fn bounded(
	call: impl Future<Output = Reply>,
	deadline: impl Future<Output = ()>,
) -> Reply {
	let mut call = pin!(call);
	let mut deadline = pin!(deadline);
	poll_fn(|cx| {
		if let Poll::Ready(reply) = call.as_mut().poll(cx) {
			return Poll::Ready(reply);
		}
		deadline.as_mut().poll(cx).map(|()| Reply::failed(UNKNOWN))
	})
	.await
}

fn current(state: &State, seq: u64, phase: Submission) -> bool {
	state
		.ask_ui
		.try_with_untracked(|ui| ui.send_seq == seq && ui.submission == phase)
		== Some(true)
}

fn finish(state: &State, seq: u64, phase: Submission, notice: &'static str) {
	let _ = state.ask_ui.try_update(|ui| {
		if ui.send_seq == seq && ui.submission == phase {
			ui.submission = Submission::Idle;
			ui.receipt_notice = Some(notice);
		}
	});
}

fn valid_id(value: &str, prefix: &str) -> bool {
	value.strip_prefix(prefix).is_some_and(|id| {
		id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) && id.bytes().any(|b| b != b'0')
	})
}

pub(super) async fn check(state: &State, seq: u64, call: impl AsyncFnOnce(&Command) -> Reply) {
	if !current(state, seq, Submission::Checking) {
		return;
	}
	// The worker validates the original requester, recipient and vault.
	// Neither ID correlates this receipt with a live draft or rollout token.
	let reply = call(&Command::RecoverCompanionMessage).await;
	let confirmed = reply.ok
		&& reply.error.is_none()
		&& matches!(
			reply.data,
			Some(ReplyData::CompanionMessageRecovered { id, recipient })
				if valid_id(&id, "ques_") && valid_id(&recipient, "cli_")
		);
	finish(
		state,
		seq,
		Submission::Checking,
		if confirmed { RECOVERED } else { UNKNOWN },
	);
}

fn same_owner(state: &State, fresh: &Snapshot) -> bool {
	state.snapshot.with_untracked(|s| {
		s.ask.access == StatsAccess::Ready
			&& fresh.ask.access == StatsAccess::Ready
			&& s.link == Link::Ready
			&& fresh.link == Link::Ready
			&& s.device_id.as_ref().is_some_and(|id| !id.is_empty())
			&& s.device_id == fresh.device_id
			&& s.vault.is_some()
			&& s.vault == fresh.vault
			&& s.vault_generation != 0
			&& s.vault_generation == fresh.vault_generation
			&& s.session_nonce == fresh.session_nonce
			&& s.companion_change == fresh.companion_change
	})
}

/// On iOS and Android only explicit Disabled yields Ok(None). Recheck the live
/// editor and a fresh local worker snapshot after admission, before the one
/// possible send.
pub(super) async fn send<T>(
	state: &State,
	seq: u64,
	command: Command,
	begin: impl Future<Output = Result<Option<T>, &'static str>>,
	snapshot: impl Future<Output = Result<Snapshot, String>>,
	call: impl AsyncFnOnce(&Command) -> Reply,
	complete: impl AsyncFnOnce(T) -> bool,
) {
	let Command::SendCompanionMessage {
		to,
		question,
		dedupe,
	} = &command
	else {
		return;
	};
	let wanted = || {
		current(state, seq, Submission::Admitting)
			&& !state.is_sample()
			&& !state.sample_open.get_untracked()
			&& state.segment.get_untracked() == Segment::Ask
			&& state.ask_ui.with_untracked(|ui| {
				ui.draft_dedupe.as_ref() == Some(dedupe)
					&& ui.draft_question.trim() == question.as_str()
					&& ui.recipient_id.as_ref() == Some(to)
					&& ui.agents.iter().any(|agent| agent.id == *to)
			})
	};
	if !wanted() || !valid_id(to, "cli_") {
		finish(state, seq, Submission::Admitting, CHANGED);
		return;
	}
	let token = match begin.await {
		Ok(token) => token,
		Err(reason) => {
			finish(state, seq, Submission::Admitting, reason);
			return;
		}
	};
	if !wanted()
		|| !snapshot
			.await
			.is_ok_and(|fresh| wanted() && same_owner(state, &fresh))
	{
		finish(state, seq, Submission::Admitting, CHANGED);
		if let Some(token) = token
			&& !complete(token).await
		{
			finish(
				state,
				seq,
				Submission::Idle,
				"Nothing sent. The update check is still pending.",
			);
		}
		return;
	}
	state
		.ask_ui
		.update(|ui| ui.submission = Submission::Dispatched);
	let reply = call(&command).await;
	if reply.ok
		&& reply.error.is_none()
		&& let Some(ReplyData::CompanionMessage { reply: sent }) = reply.data
		&& sent.access == StatsAccess::Ready
		&& sent.problem.is_none()
		&& sent
			.message
			.as_ref()
			.is_some_and(|m| valid_id(&m.id, "ques_") && m.to_id == *to)
	{
		// The vault can redact the visible question. The direct call and
		// its recipient identify the result, not a comparison of visible text.
		state.apply_ask_send(seq, sent);
		if let Some(token) = token
			&& !complete(token).await
		{
			finish(
				state,
				seq,
				Submission::Idle,
				"Question sent. The update check is still pending.",
			);
		}
	} else {
		// The worker has no typed refusal on this wire. A problem string
		// cannot prove non-delivery or authorize settlement.
		finish(state, seq, Submission::Dispatched, UNKNOWN);
	}
}

#[cfg(test)]
mod tests;
