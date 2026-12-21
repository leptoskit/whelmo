//! Each scene has its own Wasm memory. Only host admissions are shared.
//! Never use a guest static or a secure-store read/modify/write as a lock.

use leptoskit::guest::spawn;
use leptoskit::native::reactive::For;
use leptoskit::prelude::Element;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::Update;
use leptoskit::prelude::With;
use leptoskit::prelude::WithUntracked;
use leptoskit_bridge::guest::rollout;
use leptoskit_bridge::guest::rollout::Admission;
use leptoskit_bridge::guest::rollout::Connectivity::Offline;
use leptoskit_bridge::guest::rollout::Observation;
use leptoskit_bridge::guest::rollout::RecoveryCapture;
use leptoskit_bridge::guest::rollout::Work;
use quant_model::phone::Command;
use quant_model::phone::Reply;
use quant_model::phone::Snapshot;

use super::super::collect;
use super::super::collect::mobile_pair::Mobile;
use super::super::pairing::Host as PairHost;
use super::Host;
use super::Segment;
use super::State;
use super::Status;
use super::editing;
use super::reserve;
use super::run;
use crate::theme;

pub(in crate::phone) fn discover(state: &State) {
	let state = state.clone();
	spawn(async move {
		super::discover(&state, &Mobile).await;
	});
}

// Protect local-only edits before mounting an editor. A distinct live
// token prevents another scene from acknowledging this scene's draft.
// It never substitutes for admission to send, pair or request permission.
pub(super) enum Lease {
	Closed,
	Opening,
	Open(Option<rollout::Token>),
	Failed,
}

pub(in crate::phone) fn editors(state: &State) {
	if state.is_sample() {
		return;
	}
	state.recovery.changed();
	update_lease(state, true);
	if state.segment.get_untracked() == Segment::Phone {
		discover(state);
	}
}

pub(in crate::phone) fn update_lease(state: &State, allow_open: bool) {
	let control = state.recovery;

	if editing(state) {
		if allow_open
			&& control
				.lease
				.with_untracked(|l| matches!(l, Lease::Closed | Lease::Failed))
		{
			control.lease.set(Lease::Opening);
			let state = state.clone();
			spawn(async move {
				let lease = match rollout::begin(Work::Unsaved, false, Offline).await {
					Ok(Admission::Granted { token, .. }) => Lease::Open(Some(token)),
					Ok(Admission::Disabled) => Lease::Open(None),
					_ => Lease::Failed,
				};
				let opened = matches!(lease, Lease::Open(_));
				let _ = control.lease.try_set(lease);
				if opened && control.status.try_get_untracked().is_some() {
					update_lease(&state, false);
				}
			});
		}
	} else if control.editor_open() && control.active.get_untracked() == 0 {
		let mut previous = Lease::Closed;
		control
			.lease
			.update(|lease| std::mem::swap(lease, &mut previous));
		if let Lease::Open(Some(token)) = previous {
			let settling = control.activity();
			let state = state.clone();
			spawn(async move {
				// An ambiguous reply never justifies settling this token again.
				if rollout::complete(&token, Offline).await.is_err() {
					control.failed.set(true);
				}
				drop(settling);
				update_lease(&state, false);
				discover(&state);
			});
		}
	}
}

pub(in crate::phone) fn editor(
	state: &State,
	render: impl Fn(&State) -> Element + Send + Sync + 'static,
) -> Element {
	let state = state.clone();
	let lease = state.recovery.lease;
	For(
		move || {
			vec![lease.with(|lease| {
				match lease {
					Lease::Open(_) => Ok(()),
					Lease::Failed => {
						Err("Couldn’t protect new edits. Reopen this section to try again.")
					}
					_ => Err("Preparing to edit…"),
				}
			})]
		},
		Clone::clone,
		move |ready| {
			match ready {
				Ok(()) => render(&state),
				Err(message) => {
					Text(message)
						.aria_live(leptoskit::native::Live::Polite)
						.class(theme::BODY)
				}
			}
		},
	)
}

pub(in crate::phone) fn check(state: &State) {
	if reserve(state) {
		let state = state.clone();
		spawn(async move { run(&state, &Mobile).await });
	}
}

impl Host for Mobile {
	type Receipt = rollout::RecoveryReceipt;

	async fn needs_recovery(&self, point: rollout::Point) -> Result<bool, ()> {
		Ok(matches!(
			rollout::observe(point, Offline).await.map_err(|_| ())?,
			Observation::Enabled(Some(decision)) if decision.action == rollout::Action::SaveOrRecover
		))
	}

	async fn capture(&self) -> Result<Option<Self::Receipt>, ()> {
		match rollout::capture_recovery().await.map_err(|_| ())? {
			RecoveryCapture::Disabled => Ok(None),
			RecoveryCapture::Captured(receipt) => Ok(Some(receipt)),
		}
	}

	async fn pending_pair(&self) -> Result<bool, ()> {
		self.pending().await.map(|marker| marker.is_some())
	}

	async fn snapshot(&self) -> Result<Snapshot, ()> {
		PairHost::snapshot(self).await
	}

	async fn checkpoint(&self) -> Reply {
		collect::bounded_call(&Command::PersistenceCheckpoint).await
	}

	async fn acknowledge(&self, receipt: Self::Receipt) -> Result<Status, ()> {
		// The host alone can atomically reject a live permit or admissions
		// made since capture, including from a different scene.
		match rollout::saved_or_recovered_with(receipt, Offline).await {
			Ok(Observation::Disabled) => Ok(Status::Hidden),
			Ok(Observation::Enabled(Some(decision)))
				if decision.action == rollout::Action::SaveOrRecover =>
			{
				Err(())
			}
			Ok(Observation::Enabled(_)) => Ok(Status::Checked),
			Err(_) => Err(()),
		}
	}
}
