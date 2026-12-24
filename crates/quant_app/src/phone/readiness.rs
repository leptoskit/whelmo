//! A local, owner-initiated check. No activation, network requests or replay.
//! A delivery backlog can be durable even when the vault is offline.

use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::Update;
use leptoskit::prelude::View;
use leptoskit::prelude::WithUntracked;
#[cfg(target_arch = "wasm32")]
use leptoskit_bridge::guest::rollout::Point;
use quant_model::phone::Link;
use quant_model::phone::Reply;
use quant_model::phone::ReplyData;
use quant_model::phone::Snapshot;
use quant_model::phone::StatsAccess;
use quant_model::phone::Storage;
#[cfg(all(test, not(target_arch = "wasm32")))]
use tests::ObservationPoint as Point;

use super::Segment;
use super::State;
use crate::theme;

#[cfg(target_arch = "wasm32")]
pub(super) mod mobile;
#[cfg(test)]
mod tests;

const EDITS: &str = "Finish your Ask draft and review open links or access changes first.";
const BUSY: &str = "Work is still in progress. Check again when it finishes.";
const PAIR: &str = "Review the last vault connection before checking again.";
const STORE: &str = "Check phone storage and any interrupted submission in Ask, then check again.";
const RESTART: &str = "Finish edits in every window first. If a request lost its reply, reopen \
                       whelmo after a full restart and check again.";
const CHANGED: &str = "Phone status changed. Check again when ready.";
const UNAVAILABLE: &str = "Couldn’t verify local work. Unlock your phone and finish edits in all \
                           windows. If a reply was lost, restart whelmo before checking again.";
const CHECKED: &str =
	"Local work checked. Any queued readings still await delivery. No update was started.";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
enum Status {
	#[default]
	Hidden,
	Available,
	Checking,
	Retry(&'static str),
	Checked,
}

#[derive(Clone, Copy)]
pub(super) struct Control {
	status: RwSignal<Status>,
	active: RwSignal<usize>,
	failed: RwSignal<bool>,
	handoffs: RwSignal<usize>,
	invalidated: RwSignal<bool>,
	probing: RwSignal<bool>,
	#[cfg(target_arch = "wasm32")]
	lease: RwSignal<mobile::Lease>,
}

impl Control {
	pub(super) fn new() -> Self {
		Self {
			status: RwSignal::new(Status::Hidden),
			active: RwSignal::new(0),
			failed: RwSignal::new(false),
			handoffs: RwSignal::new(0),
			invalidated: RwSignal::new(false),
			probing: RwSignal::new(false),
			#[cfg(target_arch = "wasm32")]
			lease: RwSignal::new(mobile::Lease::Closed),
		}
	}

	pub(super) fn follow(self, state: &State, next: &Snapshot) {
		if self.observing() && !state.snapshot.with_untracked(|old| stable(old, next)) {
			self.changed();
		}
	}

	#[cfg(target_arch = "wasm32")]
	pub(super) fn editor_open(self) -> bool {
		self.lease
			.with_untracked(|lease| matches!(lease, mobile::Lease::Open(_)))
	}

	fn observing(self) -> bool {
		self.probing.get_untracked() || self.status.get_untracked() == Status::Checking
	}

	pub(super) fn changed(self) {
		if self.observing() {
			self.invalidated.set(true);
		}
	}

	// Reserve synchronously before spawn. Even a command that starts and
	// finishes inside a single await invalidates the earlier checkpoint.
	pub(super) fn activity(self) -> Activity {
		self.changed();
		self.active.update(|count| *count += 1);
		Activity(self.active)
	}

	pub(super) fn handoff(self) -> Activity {
		self.changed();
		self.handoffs.update(|count| *count += 1);
		Activity(self.handoffs)
	}
}

pub(super) struct Activity(RwSignal<usize>);

impl Drop for Activity {
	fn drop(&mut self) {
		let _ = self.0.try_update(|count| *count -= 1);
	}
}

pub(super) fn view(state: &State) -> Element {
	let control = state.recovery;
	let segment = state.segment;
	let sample = state.sample_open;
	#[cfg(target_arch = "wasm32")]
	let owner = state.clone();
	For(
		move || {
			let status = control.status.get();
			(status != Status::Hidden && !sample.get() && segment.get() == Segment::Phone)
				.then_some(status)
				.into_iter()
				.collect::<Vec<_>>()
		},
		Clone::clone,
		move |status| {
			let message = match status {
				Status::Hidden | Status::Available => None,
				Status::Checking => Some("Checking local work…"),
				Status::Retry(text) => Some(text),
				Status::Checked => Some(CHECKED),
			};
			View()
				.class("gap-2")
				.children(message.map(|text| {
					Text(text)
						.aria_live(leptoskit::native::Live::Polite)
						.accessibility_label(text)
						.test_id("readiness-status")
						.class(theme::BODY)
				}))
				.children(
					matches!(status, Status::Available | Status::Retry(_)).then(|| {
						let button = Button("Check update readiness")
							.class(theme::QUIET)
							.accessibility_label("Check update readiness")
							.test_id("check-update-readiness");
						#[cfg(target_arch = "wasm32")]
						let button = {
							let state = owner.clone();
							button.on_press(move || mobile::check(&state))
						};
						button
					}),
				)
		},
	)
}

trait Host {
	type Receipt;
	async fn needs_recovery(&self, point: Point) -> Result<bool, ()>;
	async fn capture(&self) -> Result<Option<Self::Receipt>, ()>;
	async fn pending_pair(&self) -> Result<bool, ()>;
	async fn snapshot(&self) -> Result<Snapshot, ()>;
	async fn checkpoint(&self) -> Reply;
	async fn acknowledge(&self, receipt: Self::Receipt) -> Result<Status, ()>;
}

fn has_edits(state: &State) -> bool {
	state.invite.with_untracked(Option::is_some)
		|| state.link.with_untracked(|link| !link.is_empty())
		|| state.manage_access.get_untracked()
		|| state
			.ask_ui
			.with_untracked(|ui| !ui.draft_question.is_empty() || ui.draft_dedupe.is_some())
}

// A hidden Ask draft still belongs to this scene. Switching back to
// Phone, or closing an access card during a send, cannot release it.
fn editing(state: &State) -> bool {
	state.segment.get_untracked() != Segment::Phone
		|| (state.pairing.get_untracked()
			&& state.snapshot.with_untracked(|s| s.link == Link::Unpaired))
		|| has_edits(state)
}

fn clean(state: &State) -> Result<(), &'static str> {
	if state.is_sample()
		|| state.sample_open.get_untracked()
		|| state.segment.get_untracked() != Segment::Phone
	{
		return Err(CHANGED);
	}
	if !state.pair_status.get_untracked().available() {
		return Err(PAIR);
	}
	if state.snapshot.with_untracked(|s| s.link == Link::Ready)
		&& state.link.with_untracked(|text| !text.is_empty())
	{
		return Err(
			"Verify this connection on desktop. Finish your edits before restarting whelmo to \
			 check the saved connection.",
		);
	}
	if editing(state) {
		return Err(EDITS);
	}
	if state.recovery.failed.get_untracked()
		|| state.collection.with_untracked(|c| !c.blocked.is_empty())
	{
		return Err(RESTART);
	}
	#[cfg(target_arch = "wasm32")]
	if state
		.recovery
		.lease
		.with_untracked(|lease| matches!(lease, mobile::Lease::Failed))
	{
		return Err(UNAVAILABLE);
	}
	#[cfg(target_arch = "wasm32")]
	if !state
		.recovery
		.lease
		.with_untracked(|lease| matches!(lease, mobile::Lease::Closed))
		|| super::collect::busy()
	{
		return Err(BUSY);
	}
	if state.recovery.active.get_untracked() != 0
		|| state.recovery.handoffs.get_untracked() != 0
		|| state.collection.with_untracked(|c| c.pending.is_some())
		|| state
			.ask_ui
			.with_untracked(super::ask::AskUiState::has_inflight)
		|| state
			.vault_ui
			.with_untracked(|ui| ui.catalog_state.loading() || ui.loading_detail || ui.loading_more)
	{
		return Err(BUSY);
	}
	if state.collector.with_untracked(Option::is_some)
		|| state.problem.with_untracked(Option::is_some)
	{
		return Err(STORE);
	}
	Ok(())
}

fn stable(seen: &Snapshot, fresh: &Snapshot) -> bool {
	seen.version > 0
		&& fresh.version >= seen.version
		&& seen.session_nonce.len() == 12
		&& seen.session_nonce.bytes().all(|b| b.is_ascii_hexdigit())
		&& seen.session_nonce == fresh.session_nonce
		&& seen
			.device_id
			.as_ref()
			.is_some_and(|id| !id.trim().is_empty())
		&& seen.device_id == fresh.device_id
		&& seen.vault_generation != 0
		&& seen.vault_generation == fresh.vault_generation
		&& seen.vault == fresh.vault
		&& seen.link == fresh.link
		&& match &fresh.link {
			Link::Ready => fresh.vault.as_ref().is_some_and(|v| !v.trim().is_empty()),
			Link::Unpaired => fresh.vault.is_none(),
			_ => false,
		}
		&& seen.collecting == fresh.collecting
		&& seen.storage == Storage::Open
		&& fresh.storage == Storage::Open
		&& seen.companion_change.is_none()
		&& fresh.companion_change.is_none()
		&& seen.ask.access == fresh.ask.access
		&& seen.stats.access == fresh.stats.access
		&& !matches!(
			fresh.ask.access,
			StatsAccess::Pending { .. } | StatsAccess::Checking
		)
		&& !matches!(
			fresh.stats.access,
			StatsAccess::Pending { .. } | StatsAccess::Checking
		)
}

fn persisted(seen: &Snapshot, reply: &Reply) -> bool {
	// Only the worker barrier verifies the database, deferred settings
	// saves, queued writes and absence of a private Ask claim. Counts describe
	// stored work, not sync success.
	reply.ok
		&& reply.error.is_none()
		&& matches!(
			reply.data.as_ref(),
			Some(ReplyData::PersistenceCheckpoint { device_id, session_nonce, vault_generation, collecting, .. })
				if Some(device_id) == seen.device_id.as_ref()
					&& session_nonce == &seen.session_nonce && *vault_generation == seen.vault_generation
					&& *collecting == seen.collecting
		)
}

// Running defers staged bundles. A safe point lets the host request
// recovery. Ignore the prompt bit and only reveal the inline button.
async fn discover(state: &State, host: &impl Host) {
	let control = state.recovery;
	let idle = || {
		matches!(
			control.status.try_get_untracked(),
			Some(Status::Hidden | Status::Checked)
		) && clean(state).is_ok()
			&& state.snapshot.with_untracked(|s| stable(s, s))
	};
	if !idle() || control.probing.get_untracked() {
		return;
	}
	control.probing.set(true);
	control.invalidated.set(false);
	let eligible = host.needs_recovery(Point::SafePoint).await;
	if control.probing.try_get_untracked() != Some(true) {
		return;
	}
	control.probing.set(false);
	if eligible == Ok(true) && !control.invalidated.get_untracked() && idle() {
		control.status.set(Status::Available);
	}
}

fn reserve(state: &State) -> bool {
	if state.is_sample()
		|| state.in_sample_vault()
		|| state.segment.get_untracked() != Segment::Phone
		|| !matches!(
			state.recovery.status.get_untracked(),
			Status::Available | Status::Retry(_)
		) {
		return false;
	}
	state.recovery.invalidated.set(false);
	state.recovery.status.set(Status::Checking);
	true
}

async fn run(state: &State, host: &impl Host) {
	if state.recovery.status.try_get_untracked() != Some(Status::Checking) {
		return;
	}
	let status = verify(state, host).await.unwrap_or_else(Status::Retry);
	if state.recovery.status.try_get_untracked() == Some(Status::Checking) {
		state.recovery.status.set(status);
	}
}

async fn verify(state: &State, host: &impl Host) -> Result<Status, &'static str> {
	let Some(receipt) = host.capture().await.map_err(|()| UNAVAILABLE)? else {
		return Ok(Status::Hidden);
	};
	if state.recovery.status.try_get_untracked() != Some(Status::Checking) {
		return Err(CHANGED);
	}
	let seen = state.snapshot.get_untracked();
	let recheck = || {
		if state.recovery.status.try_get_untracked() != Some(Status::Checking)
			|| state.recovery.invalidated.get_untracked()
		{
			return Err(CHANGED);
		}
		clean(state)?;
		state
			.snapshot
			.with_untracked(|s| stable(&seen, s))
			.then_some(())
			.ok_or(CHANGED)
	};
	recheck()?;
	// A previous discovery is never permission to settle a new receipt.
	let eligible = host
		.needs_recovery(Point::SafePoint)
		.await
		.map_err(|()| UNAVAILABLE)?;
	recheck()?;
	if !eligible {
		return Ok(Status::Hidden);
	}
	if host.pending_pair().await.map_err(|()| UNAVAILABLE)? {
		return Err(PAIR);
	}
	recheck()?;
	let before = host.snapshot().await.map_err(|()| UNAVAILABLE)?;
	recheck()?;
	if !stable(&seen, &before) {
		return Err(CHANGED);
	}
	if !persisted(&before, &host.checkpoint().await) {
		return Err(STORE);
	}
	recheck()?;
	if host.pending_pair().await.map_err(|()| UNAVAILABLE)? {
		return Err(PAIR);
	}
	recheck()?;
	let after = host.snapshot().await.map_err(|()| UNAVAILABLE)?;
	recheck()?;
	if !stable(&before, &after) || !state.snapshot.with_untracked(|s| stable(s, &after)) {
		return Err(CHANGED);
	}
	let result = host.acknowledge(receipt).await.map_err(|()| RESTART)?;
	recheck()?;
	Ok(result)
}
