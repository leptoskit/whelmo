//! One owner-initiated pairing. The guest never reconstructs a command from
//! storage. A marker means dispatch may have happened, even on a fresh launch.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;
use leptoskit::prelude::WithUntracked;
use quant_model::phone::Command;
use quant_model::phone::Link;
use quant_model::phone::Reply;
use quant_model::phone::Snapshot;

use super::Invite;
use super::PairStatus;
use super::PairStatus::Locked;
use super::State;
use crate::theme;

const fn notice(message: &'static str) -> PairStatus {
	PairStatus::Ready(Some(message))
}

#[cfg(any(test, phone_rollout))]
pub(super) const DENIED: PairStatus =
	notice("Update whelmo before connecting a new vault. You can keep using other features.");
pub(super) const UNAVAILABLE: PairStatus =
	notice("Couldn’t check pairing safety. Unlock your phone and try Connect again later.");
pub(super) const LOST_SERVICE: PairStatus = Locked(
	"Vault status is unavailable. Check desktop whelmo and restart this app before connecting.",
);
const UNCERTAIN: &str = "The vault may have received this request. Restart whelmo and review this \
                         phone’s connection with desktop whelmo. Don’t resend the link.";
const UNKNOWN: PairStatus = Locked(UNCERTAIN);
const ACCEPTED_UNSAVED: &str = "Connection request accepted. Check desktop whelmo for approval. \
                                Restart this app to review the saved connection.";
const CHANGED: PairStatus =
	notice("Connection cancelled. Review the vault and link before connecting.");
const UNSETTLED: PairStatus = Locked(
	"Nothing was sent. Couldn’t finish cancelling the request. Restart whelmo before connecting.",
);

// Only builds without rollout can proceed without a token.
pub(super) trait Host {
	type Token;
	async fn pending(&self) -> Result<Option<Marker>, ()>;
	async fn snapshot(&self) -> Result<Snapshot, ()>;
	async fn begin(&self) -> Result<Option<Self::Token>, PairStatus>;
	async fn mark(&self, marker: Marker) -> Result<(), ()>;
	async fn acknowledge(&self, marker: Marker) -> Result<(), ()>;
	async fn send(&self, command: Command) -> Reply;
	async fn complete(&self, token: Self::Token) -> Result<(), ()>;
}

// Only the worker's per-launch random prefix and a local sequence number.
// The secure store has no compare-and-delete. An acknowledgement goes in a
// separate slot and can settle only this exact marker, even if it arrives late.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Marker([u8; 16]);

fn sequence() -> Option<u32> {
	static NEXT: AtomicUsize = AtomicUsize::new(1);
	let next = NEXT
		.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
		.ok()?;
	u32::try_from(next).ok()
}

impl Marker {
	fn new(session: &str) -> Option<Self> {
		if !Self::valid_session(session.as_bytes()) {
			return None;
		}
		let mut bytes = [0; 16];
		bytes[..12].copy_from_slice(session.as_bytes());
		bytes[12..].copy_from_slice(&sequence()?.to_le_bytes());
		Some(Self(bytes))
	}

	fn valid_session(session: &[u8]) -> bool {
		session.len() == 12 && session.iter().all(u8::is_ascii_hexdigit)
	}

	pub(super) fn decode(bytes: &[u8]) -> Result<Self, ()> {
		let marker = Self(bytes.try_into().map_err(|_| ())?);
		if !Self::valid_session(&marker.0[..12]) || marker.0[12..] == [0; 4] {
			return Err(());
		}
		Ok(marker)
	}

	pub(super) fn bytes(&self) -> &[u8] {
		&self.0
	}
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Recovery {
	Sending(Marker),
	Local(Marker, &'static str),
	Loading,
	Unavailable,
	Found(Marker),
	Checking(Marker, u32),
	Verify(Marker, u32),
	Confirming(Marker, u32),
	Saving(Marker, u32),
	Unresolved(Marker),
}

impl Recovery {
	pub(super) fn start(state: &State) -> Option<Self> {
		if state.is_sample() || state.pair_status.get_untracked() != PairStatus::Ready(None) {
			return None;
		}
		state.pair_status.set(PairStatus::Recovery(Self::Loading));
		Some(Self::Loading)
	}

	pub(super) fn message(self) -> &'static str {
		match self {
			Self::Sending(_) => "Waiting for the vault to answer…",
			Self::Local(_, message) => message,
			Self::Loading | Self::Checking(..) | Self::Confirming(..) => {
				"Checking the saved connection on this phone…"
			}
			Self::Unavailable => {
				"Couldn’t read the saved connection. Unlock this phone and check again."
			}
			Self::Found(_) => {
				"A previous connection may have gone through. Dismiss any open link and review \
				 this phone’s current connection. Nothing will be resent."
			}
			Self::Unresolved(_) => {
				"Couldn’t verify the connection. Dismiss any open link. Wait until the vault is \
				 connected or awaiting approval, then check again. If this persists, restart \
				 whelmo before checking again."
			}
			Self::Verify(..) => {
				"Check this vault and phone in desktop whelmo → Agents. Only keep this connection \
				 if they match. This won’t approve a device or send a link."
			}
			Self::Saving(..) => "Saving your choice on this phone…",
		}
	}

	pub(super) fn cancel(self, state: &State) {
		if state.pair_status.get_untracked() != PairStatus::Recovery(self) {
			return;
		}
		match self {
			Self::Checking(marker, _) | Self::Verify(marker, _) | Self::Confirming(marker, _) => {
				state
					.pair_status
					.set(PairStatus::Recovery(Self::Found(marker)));
			}
			// A local write may already have happened. Never unlock another owner.
			Self::Saving(..) => state.pair_status.set(UNKNOWN),
			_ => {}
		}
	}

	pub(super) fn view(self, state: &State, notice: Element) -> Element {
		let cancel = state.clone();
		let later = move || {
			Button("Not now")
				.class(theme::QUIET)
				.test_id("pair-cancel")
				.on_press(move || self.cancel(&cancel))
		};
		let (label, id) = match self {
			Self::Unavailable | Self::Unresolved(_) => ("Check again", "pair-recheck"),
			Self::Found(_) => ("Review saved connection", "pair-review"),
			Self::Verify(..) => ("I verified it on desktop", "pair-confirm"),
			Self::Checking(..) | Self::Confirming(..) => {
				return View().class(theme::CARD).child(notice).child(later());
			}
			_ => return notice,
		};
		let mut card = View().class(theme::CARD).child(notice);
		if matches!(self, Self::Verify(..)) {
			let detail = state.snapshot.with_untracked(|s| {
				let vault = s.vault.as_deref()?;
				match &s.link {
					Link::Pending { code } => {
						Some(format!(
							"{vault} · Waiting for approval. Match code {code} on desktop."
						))
					}
					Link::Ready => {
						Some(format!(
							"{vault} · Check that this phone is connected on desktop."
						))
					}
					_ => None,
				}
			});
			let Some(detail) = detail else { return card };
			card = card.child(Text(detail).class(theme::BODY).test_id("pair-detail"));
		}
		let owner = state.clone();
		card.child(
			Button(label)
				.class(theme::PRIMARY)
				.accessibility_label(label)
				.test_id(id)
				.on_press(move || {
					#[cfg(target_arch = "wasm32")]
					if let Some(check) = self.reserve(&owner) {
						super::collect::recover_pairing(owner.clone(), check);
					}
					// Host tests drive the reserved task without the Wasm
					// executor.
					#[cfg(not(target_arch = "wasm32"))]
					let _ = self.reserve(&owner);
				}),
		)
		.children(matches!(self, Self::Verify(..)).then(later))
	}

	// Reserve before spawning. A fresh sequence makes even a queued tap from
	// a cancelled review of the very same connection harmless.
	pub(super) fn reserve(self, state: &State) -> Option<Self> {
		if state.pair_status.get_untracked() != PairStatus::Recovery(self)
			|| state.is_sample()
			|| state.in_sample_vault()
		{
			return None;
		}
		let next = match self {
			Self::Unavailable => Self::Loading,
			Self::Found(marker) | Self::Unresolved(marker) => Self::Checking(marker, sequence()?),
			Self::Verify(marker, id) => Self::Confirming(marker, id),
			_ => return None,
		};
		state.pair_status.set(PairStatus::Recovery(next));
		Some(next)
	}

	pub(super) async fn run(self, state: &State, host: &impl Host) {
		let current = || state.pair_status.try_get_untracked() == Some(PairStatus::Recovery(self));
		if !current() {
			return;
		}
		let next = match self {
			Self::Loading => {
				match host.pending().await {
					Ok(None) => PairStatus::Ready(None),
					Ok(Some(marker)) => PairStatus::Recovery(Self::Found(marker)),
					Err(()) => PairStatus::Recovery(Self::Unavailable),
				}
			}
			Self::Checking(marker, id) | Self::Confirming(marker, id) => {
				let valid = host.pending().await == Ok(Some(marker))
					&& current()
					&& host.snapshot().await.is_ok_and(|fresh| {
						current()
							&& !state.in_sample_vault()
							&& state.invite.with_untracked(Option::is_none)
							&& state
								.snapshot
								.with_untracked(|seen| marker.matches(seen, &fresh))
					});
				if !valid {
					PairStatus::Recovery(Self::Unresolved(marker))
				} else if matches!(self, Self::Checking(..)) {
					PairStatus::Recovery(Self::Verify(marker, id))
				} else {
					// Last cancellable point. Only the reviewed marker is
					// acknowledged.
					let saving = PairStatus::Recovery(Self::Saving(marker, id));
					state.pair_status.set(saving);
					let saved = host.acknowledge(marker).await;
					let remaining = host.pending().await;
					if state.pair_status.try_get_untracked() == Some(saving) {
						if saved.is_ok() && remaining == Ok(None) {
							state.link.set(String::new());
							state
								.pair_status
								.set(notice("Saved your review on this phone. No link was sent."));
						} else if remaining == Ok(Some(marker)) {
							state
								.pair_status
								.set(PairStatus::Recovery(Self::Unresolved(marker)));
						} else {
							state.pair_status.set(UNKNOWN);
						}
					}
					return;
				}
			}
			_ => return,
		};
		if current() {
			let _ = state.pair_status.try_set(next);
		}
	}
}

impl Marker {
	fn matches(self, seen: &Snapshot, fresh: &Snapshot) -> bool {
		seen.version > 0
			&& fresh.version >= seen.version
			&& Self::valid_session(seen.session_nonce.as_bytes())
			&& !self.0.starts_with(seen.session_nonce.as_bytes())
			&& seen.session_nonce == fresh.session_nonce
			&& seen
				.device_id
				.as_ref()
				.is_some_and(|id| !id.trim().is_empty())
			&& seen.device_id == fresh.device_id
			&& seen.vault_generation != 0
			&& seen.vault_generation == fresh.vault_generation
			&& seen.vault.as_ref().is_some_and(|v| !v.trim().is_empty())
			&& seen.vault == fresh.vault
			&& seen.link == fresh.link
			&& match &fresh.link {
				Link::Ready => true,
				Link::Pending { code } => {
					code.len() == 9
						&& code.bytes().enumerate().all(|(i, b)| {
							if i == 4 {
								b == b'-'
							} else {
								b"ABCDEFGHJKMNPQRSTVWXYZ23456789".contains(&b)
							}
						})
				}
				_ => false,
			}
	}
}

pub(super) struct Forget {
	id: u32,
	state: State,
	before: Snapshot,
	previous: PairStatus,
}

impl Forget {
	pub(super) fn reserve(state: &State) -> Option<Self> {
		let previous = state.pair_status.get_untracked();
		if state.is_sample() || state.in_sample_vault() || previous.forget_id().is_some() {
			return None;
		}
		let before = state.snapshot.get_untracked();
		if before.link == Link::Unpaired {
			return None;
		}
		// Do not restore a superseded task's busy state on failure.
		let previous = match previous {
			PairStatus::Recovery(Recovery::Sending(marker)) => {
				PairStatus::Recovery(Recovery::Local(marker, UNCERTAIN))
			}
			PairStatus::Recovery(Recovery::Loading) => PairStatus::Recovery(Recovery::Unavailable),
			PairStatus::Checking | PairStatus::CANCELLING => UNKNOWN,
			other => other,
		};
		let id = sequence()?;
		state
			.pair_status
			.set(PairStatus::Forgetting { id, changed: false });
		Some(Self {
			id,
			state: state.clone(),
			before,
			previous,
		})
	}

	pub(super) async fn run(self, host: &impl Host) {
		let status = self.state.pair_status;
		let outcome = self.dispatch(host).await;
		if let Some(PairStatus::Forgetting { id, changed }) = status.try_get_untracked()
			&& id == self.id
		{
			status.set(if changed { UNKNOWN } else { outcome });
		}
	}

	async fn dispatch(&self, host: &impl Host) -> PairStatus {
		let state = &self.state;
		let current = || {
			state.pair_status.try_get_untracked()
				== Some(PairStatus::Forgetting {
					id: self.id,
					changed: false,
				})
		};
		let seen = &self.before;
		let owner = match self.previous {
			PairStatus::Recovery(Recovery::Found(marker) | Recovery::Unresolved(marker)) => {
				Some(marker)
			}
			PairStatus::Recovery(Recovery::Local(marker, _))
				if marker.0.starts_with(seen.session_nonce.as_bytes()) =>
			{
				Some(marker)
			}
			_ => None,
		};
		let pending = owner.is_some() && host.pending().await == Ok(owner);
		let Ok(before) = host.snapshot().await else {
			if current() {
				state.problem.set(Some(
					"Couldn’t check this phone’s connection. Nothing was forgotten.".into(),
				));
			}
			return self.previous;
		};
		if !current()
			|| !super::same_connection(seen, &before)
			|| before.version < seen.version
			|| state.snapshot.with_untracked(|s| {
				!super::same_connection(s, &before) || before.version < s.version
			}) {
			return self.previous;
		}
		// Forget stays available even if secure storage is locked. Only a
		// known marker can be settled, and never via an update admission.
		let reply = host.send(Command::Forget).await;
		if !current() {
			return UNKNOWN;
		}
		if reply != Reply::ok() {
			state.problem.set(reply.error);
			return self.previous;
		}
		let Ok(after) = host.snapshot().await else {
			return UNKNOWN;
		};
		if !current()
			|| !super::forgotten(&before, &after)
			|| state.snapshot.with_untracked(|s| {
				s.version > after.version
					|| (s.version == after.version && !super::same_connection(s, &after))
			}) {
			return UNKNOWN;
		}
		if state.snapshot.with_untracked(|s| s.version < after.version) {
			state.apply_snapshot(after);
		}
		let Some(marker) = owner else {
			return self.previous;
		};
		if seen.version == 0
			|| !Marker::valid_session(seen.session_nonce.as_bytes())
			|| seen
				.device_id
				.as_ref()
				.is_none_or(|id| id.trim().is_empty())
			|| seen.vault_generation == 0
			|| seen.vault.as_ref().is_none_or(|v| v.trim().is_empty())
			|| !pending
			|| host.pending().await != Ok(Some(marker))
			|| !current()
			|| host.acknowledge(marker).await.is_err()
			|| host.pending().await != Ok(None)
		{
			return UNKNOWN;
		}
		PairStatus::Ready(None)
	}
}

pub(super) struct Attempt {
	state: State,
	sent: Option<Marker>,
	link: String,
	incoming: bool,
	session: String,
	generation: u64,
}

impl Attempt {
	// Reserve synchronously, before spawning. apply_snapshot and the input
	// handlers invalidate Checking even if the owner later returns to it.
	pub(super) fn reserve(state: &State, link: String) -> Option<Self> {
		if state.is_sample()
			|| state.in_sample_vault()
			|| !state.pair_status.get_untracked().available()
		{
			return None;
		}
		let owner = state.snapshot.with_untracked(|s| {
			(!s.session_nonce.is_empty()
				&& s.device_id.as_ref().is_some_and(|id| !id.is_empty())
				&& s.vault_generation != 0
				&& !matches!(s.link, Link::Connecting | Link::Pending { .. }))
			.then(|| (s.session_nonce.clone(), s.vault_generation))
		});
		let Some((session, generation)) = owner else {
			state.pair_status.set(notice(
				"Check the current vault connection on this phone before starting another.",
			));
			return None;
		};
		let attempt = Self {
			state: state.clone(),
			sent: None,
			link,
			incoming: state.invite.with_untracked(Option::is_some),
			session,
			generation,
		};
		if !attempt.matches_input() || Invite::parse(&attempt.link).is_none() {
			state.pair_status.set(notice(
				"Review or dismiss any open invitation and use a complete link from desktop \
				 whelmo.",
			));
			return None;
		}
		state.pair_status.set(PairStatus::Checking);
		Some(attempt)
	}

	fn matches_input(&self) -> bool {
		let state = &self.state;
		if self.incoming {
			state
				.invite
				.with_untracked(|i| i.as_ref().is_some_and(|i| i.link() == self.link))
		} else {
			state.invite.with_untracked(Option::is_none)
				&& state.pairing.get_untracked()
				&& state.snapshot.with_untracked(|s| s.link == Link::Unpaired)
				&& state.link.with_untracked(|text| *text == self.link)
		}
	}

	fn same_owner(&self) -> bool {
		self.state.snapshot.try_with_untracked(|s| {
			s.session_nonce == self.session && s.vault_generation == self.generation
		}) == Some(true)
	}

	fn current(&self) -> bool {
		self.state.pair_status.try_get_untracked() == Some(PairStatus::Checking)
			&& self.same_owner()
			&& !self.state.in_sample_vault()
			&& self.matches_input()
	}

	pub(super) async fn run(mut self, host: &impl Host) {
		let status = self.state.pair_status;
		let outcome = self.dispatch(host).await;
		// Release our reservation without replacing a newer owner's feedback.
		let next = match (self.sent, status.try_get_untracked()) {
			(None, Some(PairStatus::Checking | PairStatus::CANCELLING))
				if outcome.available() && !self.same_owner() =>
			{
				PairStatus::Ready(None)
			}
			(None, Some(PairStatus::Checking | PairStatus::CANCELLING)) => outcome,
			(Some(sent), Some(PairStatus::Recovery(Recovery::Sending(marker))))
				if marker == sent =>
			{
				outcome
			}
			_ => return,
		};
		let _ = status.try_set(next);
	}

	async fn dispatch(&mut self, host: &impl Host) -> PairStatus {
		match host.pending().await {
			Ok(Some(_)) => return UNKNOWN,
			Err(()) => return UNAVAILABLE,
			Ok(None) => {}
		}
		if !self.current() {
			return CHANGED;
		}
		let Some(marker) = Marker::new(&self.session) else {
			return UNAVAILABLE;
		};
		let token = match host.begin().await {
			Ok(token) => token,
			Err(reason) => return if self.current() { reason } else { CHANGED },
		};
		let requested_marker = self.current();
		let marked = requested_marker && host.mark(marker).await.is_ok();
		if !marked || !self.current() {
			// No command was dispatched. Retire the unused token without
			// clearing the durable hold. Only acknowledge our own marker.
			if let Some(token) = token
				&& host.complete(token).await.is_err()
			{
				return UNSETTLED;
			}
			if requested_marker && !marked {
				return Locked(
					"Couldn’t save pairing status. Nothing was sent. Unlock your phone and \
					 restart whelmo.",
				);
			}
			if marked && host.acknowledge(marker).await.is_err() {
				return UNKNOWN;
			}
			return CHANGED;
		}
		let local = |message| PairStatus::Recovery(Recovery::Local(marker, message));
		let sending = PairStatus::Recovery(Recovery::Sending(marker));
		self.sent = Some(marker);
		self.state.pair_status.set(sending);
		if self.incoming {
			self.state.invite.set(None);
			self.state.pairing.set(true);
		}
		let reply = host
			.send(Command::Pair {
				link: std::mem::take(&mut self.link),
			})
			.await;
		if self.state.pair_status.try_get_untracked() != Some(sending) {
			return UNKNOWN;
		}
		// Only endpoint validation refuses before changing identity. A generic
		// failure can be a lost bridge reply or an error AFTER persisting a
		// link.
		let (result, unsaved) = match reply {
			Reply {
				ok: true,
				error: None,
				data: None,
			} => (PairStatus::Ready(None), local(ACCEPTED_UNSAVED)),
			Reply {
				ok: false,
				error: Some(error),
				data: None,
			} if matches!(
				error.as_str(),
				"That link can't be used: bad certificate fingerprint"
					| "That link can't be used: the link has no fp=<fingerprint> parameter"
					| "That link can't be used: the link has no addr=<host:port> parameter"
					| "That link can't be used: not a quant:// link"
					| "That link can't be used: it names no pinned certificate"
			) =>
			{
				(
					notice("Link refused. Generate a new link in desktop whelmo."),
					Locked("Link refused. Restart whelmo to check the saved connection."),
				)
			}
			_ => return local(UNCERTAIN),
		};
		if let Some(token) = token
			&& host.complete(token).await.is_err()
		{
			return unsaved;
		}
		if self.state.pair_status.try_get_untracked() != Some(sending)
			|| host.acknowledge(marker).await.is_err()
		{
			return unsaved;
		}
		result
	}
}

#[cfg(test)]
mod tests;
