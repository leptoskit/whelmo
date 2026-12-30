//! Admission applies only to a new start or permission prompt. Existing
//! collector work and stopping never wait for the rollout host.

use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Update;
use leptoskit::prelude::WithUntracked;
use quant_model::phone::Command;
use quant_model::phone::Reply;

use super::Action;
use super::CollectionRequest;
use super::CollectionRequest::Allow;
use super::CollectionRequest::Start;
use super::Grant;
use super::Segment;
use super::State;
use super::Step;

const UNKNOWN: &str = "Couldn’t confirm the request. Check collection and system permissions \
                       before restarting whelmo.";
#[cfg(any(test, phone_rollout))]
pub(super) const DENIED: &str =
	"Update whelmo to start collection or request a permission. You can still stop collection.";
#[cfg(any(test, phone_rollout))]
pub(super) const UNAVAILABLE: &str =
	"Couldn’t check whether this request is allowed. Try again later.";

pub(super) enum Route {
	Pass,
	Ignore,
	Check(Attempt),
}

pub(super) struct Attempt {
	request: CollectionRequest,
	session: String,
	generation: u64,
	collecting: bool,
	grant: Option<Grant>,
}

pub(super) enum Outcome {
	Done,
	Refused,
	Unknown,
}

impl Outcome {
	pub(super) fn started(reply: &Reply) -> Self {
		// The worker sets collecting before saving. A failure may follow a
		// change, and bridge failures use the same reply type.
		if *reply == Reply::ok() {
			Self::Done
		} else {
			Self::Unknown
		}
	}
}

/// Reserve before spawning so two taps cannot both reach begin.
pub(super) fn route(state: &State, action: &Action) -> Route {
	let request = match action {
		Action::Command(Command::Collect { enabled: true }) => Start,
		Action::Allow(step) => Allow(*step),
		Action::Command(
			Command::Collect { enabled: false } | Command::Forget | Command::Pair { .. },
		) => {
			state.cancel_collection_request();
			return Route::Pass;
		}
		_ => return Route::Pass,
	};
	if state.is_sample()
		|| state.sample_open.get_untracked()
		|| state.segment.get_untracked() != Segment::Phone
	{
		return Route::Ignore;
	}
	if state.pair_status.get_untracked() == super::pairing::LOST_SERVICE {
		state.collection.update(|c| {
			c.notice = Some("Collection status is unavailable. Restart whelmo before continuing.");
		});
		return Route::Ignore;
	}
	if let Some(pending) = state.collection.with_untracked(|c| c.pending) {
		if pending != request {
			state.cancel_collection_request();
			state.collection.update(|c| {
				c.notice = Some("Wait for the previous request to finish, then try again.");
			});
		}
		return Route::Ignore;
	}
	if let Some(reason) = state
		.collection
		.with_untracked(|c| c.blocked_reason(request))
	{
		state.collection.update(|c| c.notice = Some(reason));
		return Route::Ignore;
	}
	if request == Allow(Step::Always)
		&& state
			.permissions
			.with_untracked(|p| p.location != Grant::Granted)
	{
		state
			.collection
			.update(|c| c.notice = Some("Allow location first, then allow it all the time."));
		return Route::Ignore;
	}
	let grant = match request {
		Start => None,
		Allow(step) => {
			match state.permissions.with_untracked(|p| p.get(step)) {
				Grant::Granted | Grant::Unavailable => return Route::Ignore,
				grant => Some(grant),
			}
		}
	};
	let attempt = state.snapshot.with_untracked(|s| {
		(!s.session_nonce.is_empty()
			&& s.vault_generation != 0
			&& s.device_id.as_ref().is_some_and(|id| !id.is_empty())
			&& !(request == Start && s.collecting))
			.then(|| {
				Attempt {
					request,
					session: s.session_nonce.clone(),
					generation: s.vault_generation,
					collecting: s.collecting,
					grant,
				}
			})
	});
	let Some(attempt) = attempt else {
		state.collection.update(|c| {
			c.notice = Some("Check the current collection status before trying again.");
		});
		return Route::Ignore;
	};
	state.collection.update(|c| {
		c.pending = Some(request);
		c.cancelled = false;
		c.notice = Some(match request {
			Start => "Checking before starting collection. Switch off to cancel.",
			Allow(_) => "Checking before opening system permissions…",
		});
	});
	Route::Check(attempt)
}

impl Attempt {
	fn current(&self, state: &State) -> bool {
		state
			.collection
			.try_with_untracked(|c| c.pending == Some(self.request) && !c.cancelled)
			== Some(true)
			&& !state.sample_open.get_untracked()
			&& state.segment.get_untracked() == Segment::Phone
			&& state.snapshot.with_untracked(|s| {
				s.session_nonce == self.session
					&& s.vault_generation == self.generation
					&& s.collecting == self.collecting
			})
			&& match self.request {
				Start => true,
				Allow(step) => {
					state.permissions.with_untracked(|p| {
						Some(p.get(step)) == self.grant
							&& (step != Step::Always || p.location == Grant::Granted)
					})
				}
			}
	}

	// Only builds without rollout pass Ok(None). All exits consume at most one
	// token. Unknown native effects keep the hold and never queue a retry.
	pub(super) async fn run<T>(
		self,
		state: &State,
		begin: impl Future<Output = Result<Option<T>, &'static str>>,
		execute: impl AsyncFnOnce(CollectionRequest) -> Outcome,
		complete: impl AsyncFnOnce(T) -> bool,
	) -> bool {
		let mut blocked = None;
		let mut notice = None;
		if self.current(state) {
			match begin.await {
				Err(reason) => notice = Some(reason),
				Ok(token) => {
					let outcome = if self.current(state) {
						Some(execute(self.request).await)
					} else {
						None
					};
					if matches!(outcome, Some(Outcome::Unknown)) {
						blocked = Some(UNKNOWN);
					} else if let Some(token) = token
						&& !complete(token).await
					{
						blocked = Some(match outcome {
							Some(Outcome::Done) => {
								"Request processed. Check the current status and restart whelmo to \
								 recover the update check."
							}
							Some(Outcome::Refused) => {
								"No new access was confirmed. Check system settings and restart \
								 whelmo."
							}
							None => {
								"Nothing was started. Restart whelmo to recover the update check."
							}
							Some(Outcome::Unknown) => UNKNOWN,
						});
					} else if matches!(outcome, Some(Outcome::Refused)) {
						notice = Some(
							"The system refused this request. Review access in system settings.",
						);
					}
				}
			}
		}
		let current = self.current(state);
		let _ = state.collection.try_update(|c| {
			if c.pending == Some(self.request) {
				c.pending = None;
				c.cancelled = false;
				if let Some(reason) = blocked {
					c.blocked.push((self.request, reason));
				}
				c.notice = if current { blocked.or(notice) } else { None };
			}
		});
		current
	}
}

#[cfg(test)]
mod tests;
