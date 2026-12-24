//! The Ask segment: choose an approved agent from the vault directory, edit
//! and send a question with idempotent retry protection, and view actual
//! replies with citations.
//!
//! Typed questions, unresolved drafts, and answers live only in memory and
//! clear on vault or access changes. Quant never infers whether an agent is
//! online and never invents a reply.

use leptoskit::prelude::ActivityIndicator;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::TextInput;
use leptoskit::prelude::Update;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use leptoskit::prelude::WithUntracked;
use quant_model::phone::CompanionAgentRow;
use quant_model::phone::CompanionCapability;
use quant_model::phone::CompanionMessageRow;
use quant_model::phone::CompanionReplyStatus;
use quant_model::phone::StatsAccess;

use super::LoadState;
use super::State;
use super::companion;
use crate::palette::tint;
use crate::slot;
use crate::theme;

/// The composer and receipt check share one reservation per Ask session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Submission {
	#[default]
	Idle,
	Admitting,
	Dispatched,
	Checking,
}

/// In-memory session state for the Ask segment. Never persisted to disk or the
/// collector spool.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskUiState {
	/// Monotonic sequence for agent directory requests.
	pub agents_seq: u64,
	/// Monotonic sequence for message list / single-message refresh requests.
	pub messages_seq: u64,
	/// Monotonic sequence for send requests.
	pub send_seq: u64,
	/// Monotonic counter for minting unique idempotency keys within this
	/// launch.
	pub draft_counter: u64,
	/// Monotonic counter bumped only when the draft is programmatically
	/// cleared (after a successful send or reset) so typing never tears down
	/// the `TextInput`.
	pub draft_clear_epoch: u64,
	/// Progress of the agent directory read.
	pub agents_state: LoadState,
	/// Progress of the messages read.
	pub messages_state: LoadState,
	/// Approved agents returned by `companion_agents`.
	pub agents: Vec<CompanionAgentRow>,
	/// This companion's own messages returned by `companion_messages`.
	pub messages: Vec<CompanionMessageRow>,
	/// When messages were last refreshed.
	pub fetched: Option<String>,
	/// Currently chosen recipient agent id (survives segment switches).
	pub recipient_id: Option<String>,
	/// Editable question text (survives segment switches).
	pub draft_question: String,
	/// Idempotency key retained across unresolved retries of the same draft.
	pub draft_dedupe: Option<String>,
	pub(super) submission: Submission,
	pub(super) receipt_notice: Option<&'static str>,
	/// Last error loading agents or messages.
	pub load_error: Option<String>,
	/// Last error submitting the current draft.
	pub send_error: Option<String>,
	/// Current list limit (starts at 50, can grow up to 200).
	pub message_limit: usize,
}

impl AskUiState {
	/// Whether any session data, draft, or in-flight request is currently held.
	#[must_use]
	pub fn has_session_state(&self) -> bool {
		self.agents_state != LoadState::Idle
			|| self.messages_state != LoadState::Idle
			|| !self.agents.is_empty()
			|| !self.messages.is_empty()
			|| self.fetched.is_some()
			|| self.recipient_id.is_some()
			|| !self.draft_question.is_empty()
			|| self.draft_dedupe.is_some()
			|| self.submission != Submission::Idle
			|| self.receipt_notice.is_some()
			|| self.load_error.is_some()
			|| self.send_error.is_some()
			|| (self.message_limit != 0 && self.message_limit != 50)
	}

	/// Whether any transient load or send request is currently in flight.
	#[must_use]
	pub fn has_inflight(&self) -> bool {
		self.agents_state.loading()
			|| self.messages_state.loading()
			|| self.submission != Submission::Idle
	}

	pub(super) fn cancel_admission(&mut self) {
		if self.submission == Submission::Admitting {
			self.submission = Submission::Idle;
			self.send_seq = self.send_seq.wrapping_add(1);
		}
	}

	pub(super) fn change_draft(&mut self) {
		self.cancel_admission();
		self.draft_dedupe = None;
		self.send_error = None;
	}

	/// Clear fetched session data and unresolved drafts on vault or revoked
	/// access changes, bumping sequences so stale responses are ignored.
	pub fn clear_all(&mut self) {
		self.agents_seq = self.agents_seq.wrapping_add(1);
		self.messages_seq = self.messages_seq.wrapping_add(1);
		self.send_seq = self.send_seq.wrapping_add(1);
		self.agents_state = LoadState::Idle;
		self.messages_state = LoadState::Idle;
		self.agents.clear();
		self.messages.clear();
		self.fetched = None;
		self.recipient_id = None;
		self.draft_question.clear();
		self.draft_clear_epoch = self.draft_clear_epoch.wrapping_add(1);
		self.draft_dedupe = None;
		self.submission = Submission::Idle;
		self.receipt_notice = None;
		self.load_error = None;
		self.send_error = None;
		self.message_limit = 50;
	}

	/// Clear only transient in-flight loading state when the vault becomes
	/// temporarily unreachable, preserving the user's draft and its dedupe key
	/// for an idempotent retry once reachable again.
	pub fn clear_transient_offline(&mut self) {
		self.agents_seq = self.agents_seq.wrapping_add(1);
		self.messages_seq = self.messages_seq.wrapping_add(1);
		self.agents_state.cancel();
		self.messages_state.cancel();
		self.send_seq = self.send_seq.wrapping_add(1);
		if matches!(
			self.submission,
			Submission::Checking | Submission::Dispatched
		) {
			self.receipt_notice =
				Some("Submission unconfirmed. Check submission when the vault is available.");
		}
		self.submission = Submission::Idle;
	}

	/// Whether any loaded message is currently waiting for an agent reply.
	pub fn has_waiting(&self) -> bool {
		self.messages
			.iter()
			.any(|msg| msg.status == CompanionReplyStatus::Waiting)
	}
}

/// The Ask segment root.
pub(crate) fn ask_segment(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state_for_body = state.clone();
	View()
		.child(companion::access_card(
			state,
			CompanionCapability::AskAgents,
		))
		.child(slot::dyn_keyed(move || {
			if !snapshot.with(|s| s.ask.access == StatsAccess::Ready) {
				return None;
			}
			Some((1, ask_ready_view(&state_for_body)))
		}))
}

fn ask_ready_view(state: &State) -> Element {
	let sample = state.is_sample();
	let ask_ui = state.ask_ui;
	let retry_state = state.clone();
	let mut header_card = View()
		.class(theme::CARD)
		.child(Text(if sample { "Sample Ask" } else { "Ask an agent" }).class(theme::HEADING))
		.child(
			Text(if sample {
				"Prewritten fictional questions and replies showing how Ask works once paired. \
				 Read-only offline preview — nothing is sent and no live agent is contacted."
			} else {
				"A question waits until the chosen agent checks its whelmo inbox. Its saved reply \
				 appears here when it answers."
			})
			.class(theme::CAPTION)
			.test_id("ask-inbox-note"),
		);
	if sample {
		header_card = header_card.child(Text("Fictional sample · read-only").class(theme::CAPTION));
	} else {
		let refresh = state.clone();
		let manage = state.clone();
		header_card = header_card
			.child(
				View()
					.child(
						View()
							.class("flex-row items-center justify-between gap-2")
							.child(
								Button("Refresh")
									.class(theme::COMPACT)
									.test_id("ask-refresh")
									.on_press(move || refresh.reload_ask()),
							)
							.child(
								Button("Manage access")
									.class(theme::QUIET)
									.test_id("ask-manage-access")
									.on_press(move || {
										let now = !manage.manage_access.get_untracked();
										if now {
											manage.sync_capability_toggles(
												CompanionCapability::AskAgents,
											);
										}
										manage.manage_access.set(now);
									}),
							),
					)
					.child(slot::dyn_keyed(move || {
						ask_ui.with(|ui| {
							ui.fetched.as_deref().map(|when| {
								(
									1,
									Text(format!("Updated {when}"))
										.class(theme::CAPTION)
										.class("mt-3"),
								)
							})
						})
					})),
			)
			.child(submission_check(state));
	}
	View()
		.class(theme::STACK)
		.child(header_card)
		.child(
			View()
				.child(slot::dyn_keyed(move || {
					ask_ui.with(|ui| {
						let error = ui.load_error.as_ref()?;
						let retry = retry_state.clone();
						Some((
							1,
							View()
								.class(theme::CARD)
								.class("mb-4")
								.child(Text("Could not reach your vault").class(theme::HEADING))
								.child(
									Text(error.clone())
										.class(theme::PROBLEM)
										.test_id("ask-load-error"),
								)
								.child(
									Button("Try again")
										.class(theme::SECONDARY)
										.test_id("ask-retry-load")
										.on_press(move || retry.reload_ask()),
								),
						))
					})
				}))
				.child(agent_directory_card(state)),
		)
		.child(state.editor(composer_card))
		.child(messages_card(state))
}

// Checking a receipt never needs a draft or an open editor.
fn submission_check(state: &State) -> Element {
	let ask_ui = state.ask_ui;
	let check = state.clone();
	View()
		.class("gap-2")
		.child(
			Text("Interrupted send? Check the last pending submission without sending anything.")
				.class(theme::CAPTION),
		)
		.child(slot::dyn_view(move || {
			let check = check.clone();
			ask_ui.with(|ui| {
				let mut row = View().class("gap-2").child(
					Button(if ui.submission == Submission::Checking {
						"Checking submission…"
					} else {
						"Check submission"
					})
					.class(theme::SECONDARY)
					.accessibility_label("Check submission without resending the question")
					.test_id("ask-check-submission")
					.on_press(move || check.check_ask_submission()),
				);
				if let Some(notice) = ui.receipt_notice {
					row = row.child(
						Text(notice)
							.class(theme::BODY)
							.test_id("ask-receipt-status"),
					);
				}
				row
			})
		}))
}

fn agent_directory_card(state: &State) -> Element {
	let sample = state.is_sample();
	let ask_ui = state.ask_ui;
	let state = state.clone();
	slot::dyn_view(move || {
		ask_ui.with(|ui| {
			let mut card = View().class(theme::CARD).child(
				Text(if sample {
					"Sample agents"
				} else {
					"Approved agents"
				})
				.class(theme::HEADING),
			);

			if ui.agents_state.loading() && !ui.agents_state.loaded() {
				return card.child(
					View()
						.class("flex-row items-center gap-3")
						.child(ActivityIndicator(true))
						.child(
							Text("Loading agents…")
								.class(theme::MUTED)
								.test_id("ask-agents-loading"),
						),
				);
			}

			if ui.agents.is_empty() {
				return card.child(
					Text(
						"No agents are approved yet. Approve one in desktop whelmo to ask it \
						 questions here.",
					)
					.class(theme::MUTED)
					.test_id("ask-agents-empty"),
				);
			}

			for agent in &ui.agents {
				let trailing = if sample {
					theme::pill(theme::Pill::Muted, "SAMPLE")
				} else {
					let selected = ui.recipient_id.as_deref() == Some(agent.id.as_str());
					let choose = state.clone();
					let id = agent.id.clone();
					Button(if selected { "Selected" } else { "Choose" })
						.class(if selected {
							theme::COMPACT_ACTIVE
						} else {
							theme::COMPACT
						})
						.accessibility_label(format!("Choose agent {}", agent.name))
						.test_id(format!("agent-{}", agent.id))
						.on_press(move || choose.select_ask_recipient(id.clone()))
				};
				card =
					card.child(
						View().class(theme::ROW).child(
							View()
								.class("flex-row items-center justify-between gap-3")
								.child(
									View()
										.class("flex-1 gap-0.5")
										.child(Text(agent.name.clone()).class(theme::LABEL))
										.children(agent.detail.as_ref().map(|detail| {
											Text(detail.clone()).class(theme::CAPTION)
										})),
								)
								.child(trailing),
						),
					);
			}
			card
		})
	})
}

fn composer_card(state: &State) -> Element {
	if state.is_sample() {
		return View()
			.class(theme::CARD)
			.child(
				Text("Read-only sample")
					.class(theme::HEADING)
					.test_id("ask-sample-readonly"),
			)
			.child(
				Text(
					"Sending questions is disabled in Sample vault. Pair this phone with your own \
					 whelmo vault and approve Ask to message your approved agents.",
				)
				.class(theme::MUTED),
			);
	}
	let ask_ui = state.ask_ui;
	let typing = state.clone();
	let send = state.clone();

	View()
		.class(theme::CARD)
		.child(Text("Ask a question").class(theme::HEADING))
		.child(
			Text(move || {
				ask_ui.with(|ui| {
					ui.recipient_id
						.as_deref()
						.and_then(|id| ui.agents.iter().find(|agent| agent.id == id))
						.map_or_else(
							|| "To: choose an agent above".to_owned(),
							|agent| format!("To: {}", agent.name),
						)
				})
			})
			.class(theme::LABEL)
			.test_id("ask-recipient"),
		)
		.child(
			View()
				.child(slot::dyn_keyed(move || {
					// Key exclusively on `draft_clear_epoch` (bumped only when
					// cleared after sending or reset), so live typing never
					// tears down or refocuses the TextInput. The value is
					// bound instead: a phone puts it back after every letter.
					let epoch = ask_ui.with(|ui| ui.draft_clear_epoch);
					let typing = typing.clone();
					Some((
						epoch,
						theme::field(
							TextInput()
								.bind_value(move || ask_ui.with(|ui| ui.draft_question.clone()))
								.accessibility_label("Question for selected agent")
								.test_id("ask-question")
								.on_change(move |text: &str| {
									if typing.editor_open()
										&& ask_ui.with_untracked(|ui| ui.draft_clear_epoch == epoch)
									{
										typing.set_ask_draft(text);
									}
								}),
							"Ask this agent about your vault…",
							move || ask_ui.with(|ui| ui.draft_question.is_empty()),
						),
					))
				}))
				.child(slot::dyn_keyed(move || {
					ask_ui.with(|ui| {
						ui.send_error.as_ref().map(|_| {
							(
								1,
								Text(move || {
									ask_ui.with(|ui| ui.send_error.clone().unwrap_or_default())
								})
								.class(theme::PROBLEM)
								.class("mt-3")
								.test_id("ask-send-error"),
							)
						})
					})
				}))
				.child(slot::dyn_view(move || {
					let button_label = ask_ui.with(|ui| {
						if ui.submission == Submission::Admitting {
							"Checking before sending…"
						} else if ui.submission == Submission::Dispatched {
							"Sending…"
						} else if ui.draft_dedupe.is_some() && ui.send_error.is_some() {
							"Retry send"
						} else {
							"Send question"
						}
					});
					let send = send.clone();
					Button(button_label)
						.class(theme::PRIMARY)
						.class("mt-4")
						.test_id("ask-send")
						.on_press(move || send.submit_ask_question())
				}))
				.child(slot::dyn_keyed(move || {
					ask_ui.with(|ui| {
						(ui.submission == Submission::Admitting).then(|| {
							let sequence = ui.send_seq;
							(
								sequence,
								Button("Cancel send")
									.class(theme::SECONDARY)
									.class("mt-2")
									.test_id("ask-cancel-send")
									.on_press(move || {
										ask_ui.update(|ui| {
											if ui.send_seq == sequence {
												ui.cancel_admission();
											}
										});
									}),
							)
						})
					})
				})),
		)
}

fn messages_card(state: &State) -> Element {
	let sample = state.is_sample();
	let ask_ui = state.ask_ui;
	let state = state.clone();
	slot::dyn_view(move || {
		ask_ui.with(|ui| {
			let mut card = View().class(theme::CARD).child(
				Text(if sample {
					"Sample questions and replies"
				} else {
					"Your questions and replies"
				})
				.class(theme::HEADING),
			);

			if ui.messages_state.loading() && !ui.messages_state.loaded() {
				return card.child(
					View()
						.class("flex-row items-center gap-3")
						.child(ActivityIndicator(true))
						.child(
							Text("Loading replies…")
								.class(theme::MUTED)
								.test_id("ask-messages-loading"),
						),
				);
			}

			if ui.messages.is_empty() {
				return card.child(
					Text("Questions you send from this phone and the replies you get appear here.")
						.class(theme::MUTED)
						.test_id("ask-messages-empty"),
				);
			}

			for msg in &ui.messages {
				card = card.child(message_row(&state, msg));
			}

			let limit = ui.message_limit.max(50);
			if !sample && ui.messages.len() >= limit && limit < 200 {
				let more = state.clone();
				let next_limit = (limit + 50).min(200);
				card = card.child(
					Button("Load older replies")
						.class(theme::SECONDARY)
						.test_id("ask-load-more")
						.on_press(move || more.load_more_ask_messages(next_limit)),
				);
			}

			card
		})
	})
}

fn message_row(state: &State, msg: &CompanionMessageRow) -> Element {
	let sample = state.is_sample();
	let (badge_text, badge) = match msg.status {
		CompanionReplyStatus::Waiting => ("WAITING FOR AGENT", theme::Pill::Warn),
		CompanionReplyStatus::Answered if sample => ("SAMPLE REPLY", theme::Pill::Ok),
		CompanionReplyStatus::Answered => ("REPLIED", theme::Pill::Ok),
		CompanionReplyStatus::Closed => ("CLOSED", theme::Pill::Muted),
	};

	let mut row = View()
		.class(theme::ROW)
		.test_id(format!("msg-{}", msg.id))
		.child(
			View()
				.class("flex-row items-center justify-between gap-2")
				.child(Text(format!("To {}", msg.to_name)).class(theme::LABEL))
				.child(theme::pill(badge, badge_text).test_id(format!("msg-status-{}", msg.id))),
		)
		.child(Text(format!("Sent {}", msg.submitted)).class(theme::CAPTION))
		.child(Text(msg.question.clone()).class(theme::BODY));

	match msg.status {
		CompanionReplyStatus::Waiting => {
			row = row.child(
				Text(format!(
					"Waiting for {} to check its whelmo inbox. The saved reply appears here when \
					 it answers.",
					msg.to_name
				))
				.class(theme::MUTED),
			);
			if !sample {
				let check = state.clone();
				let check_id = msg.id.clone();
				let followup = state.clone();
				let followup_agent = msg.to_id.clone();
				row = row.child(
					View()
						.class("flex-row items-center gap-2")
						.child(
							Button("Check reply")
								.class(theme::COMPACT)
								.test_id(format!("msg-check-{}", msg.id))
								.on_press(move || check.check_ask_message(check_id.clone())),
						)
						.child(
							Button("Ask follow-up")
								.class(theme::QUIET)
								.test_id(format!("msg-followup-{}", msg.id))
								.on_press(move || {
									followup.prepare_ask_followup(followup_agent.clone());
								}),
						),
				);
			}
		}
		CompanionReplyStatus::Answered => {
			if let Some(answered) = &msg.answered {
				row = row.child(Text(format!("Answered {answered}")).class(theme::CAPTION));
			}
			if let Some(answer) = &msg.answer {
				row = row.child(
					View()
						.class(tint!("gap-2 p-4 rounded-2xl border border-edge bg-well"))
						.child(
							Text(answer.clone())
								.class(theme::BODY)
								.test_id(format!("msg-answer-{}", msg.id)),
						),
				);
			}
			if !msg.citations.is_empty() {
				let label = if msg.citations.len() == 1 {
					"1 citation".to_owned()
				} else {
					format!("{} citations", msg.citations.len())
				};
				row = row.child(
					View()
						.class("gap-1")
						.child(
							Text(label)
								.class(theme::EYEBROW)
								.test_id(format!("msg-citations-{}", msg.id)),
						)
						.children(
							msg.citations
								.iter()
								.map(|id| Text(id.clone()).class(theme::CAPTION)),
						),
				);
			}
			if !sample {
				let followup = state.clone();
				let followup_agent = msg.to_id.clone();
				row = row.child(
					Button("Ask follow-up")
						.class(theme::COMPACT)
						.test_id(format!("msg-followup-{}", msg.id))
						.on_press(move || followup.prepare_ask_followup(followup_agent.clone())),
				);
			}
		}
		CompanionReplyStatus::Closed => {
			row = row
				.child(Text("No reply arrived before this question closed.").class(theme::MUTED));
			if !sample {
				let followup = state.clone();
				let followup_agent = msg.to_id.clone();
				row = row.child(
					Button("Ask again")
						.class(theme::COMPACT)
						.test_id(format!("msg-followup-{}", msg.id))
						.on_press(move || followup.prepare_ask_followup(followup_agent.clone())),
				);
			}
		}
	}

	row
}
