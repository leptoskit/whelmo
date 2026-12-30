//! The collector: the only code that can reach the phone's plugins.
//!
//! The app's native service holds the encrypted spool and the vault
//! connection, and cannot call a plugin. The screen's guest can, so it runs
//! the collection: it fetches the spool key from the keystore, asks for
//! permissions, starts the background service and location updates, and
//! hands every plugin reply to the service as it arrived. It decodes a reply
//! only to learn whether to ask again.
//!
//! Android and iOS keep collecting in the background differently. Android
//! needs the background plugin's location-typed foreground service running
//! before it allows background location. iOS has no such service: location
//! updates themselves keep the app running once the owner chose "Always".
//! There the background plugin only schedules app refresh, which wakes the
//! service to deliver while Quant is suspended. The iOS app has no
//! notification to announce, so it leaves out the notifications plugin, and
//! that step and the battery step report themselves unavailable.
//!
//! The guest has no clock. Stretches of time come from the service
//! ([`Command::UsagePlan`]), and the service stamps what arrives.

use std::cell::Cell;
use std::cell::RefCell;
use std::time::Duration;

#[cfg(feature = "watch")]
use base64::Engine;
#[cfg(feature = "watch")]
use base64::engine::general_purpose::STANDARD;
use leptoskit::guest::sleep;
use leptoskit::guest::spawn;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Set;
use leptoskit::prelude::Update;
use leptoskit::prelude::WithUntracked;
use leptoskit_bridge::Error;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::guest::Client;
#[cfg(phone_rollout)]
use leptoskit_bridge::guest::rollout;
use leptoskit_plugin_app_usage as app_usage;
use leptoskit_plugin_app_usage::guest::AppUsage;
use leptoskit_plugin_background as background;
use leptoskit_plugin_background::guest::Background;
use leptoskit_plugin_battery as battery;
use leptoskit_plugin_battery::guest::Battery;
use leptoskit_plugin_ble as ble;
use leptoskit_plugin_ble::gatt;
use leptoskit_plugin_ble::guest::Ble;
use leptoskit_plugin_health as health;
use leptoskit_plugin_health::guest::Health;
#[cfg(feature = "widgets")]
use leptoskit_plugin_home_widgets::guest::HomeWidgets;
#[cfg(feature = "widgets")]
use leptoskit_plugin_home_widgets::layout::Widget;
use leptoskit_plugin_location as location;
use leptoskit_plugin_location::guest::Location;
use leptoskit_plugin_notifications as notifications;
use leptoskit_plugin_notifications::guest::Notifications;
use leptoskit_plugin_pedometer as pedometer;
use leptoskit_plugin_pedometer::guest::Pedometer;
use leptoskit_plugin_secure_store::Key;
use leptoskit_plugin_secure_store::guest::SecureStore;
use leptoskit_plugin_thermal as thermal;
use leptoskit_plugin_thermal::guest::Thermal;
use leptoskit_plugin_watch_sync::SyncStatus;
use leptoskit_plugin_watch_sync::guest::WatchSync;
#[cfg(feature = "watch")]
use leptoskit_plugin_wearable as wearable;
#[cfg(feature = "watch")]
use leptoskit_plugin_wearable::guest::Wearable;
#[cfg(companion_ui)]
use quant_model::Appearance;
use quant_model::phone::Command;
#[cfg(companion_ui)]
use quant_model::phone::CompanionAgentsReply;
#[cfg(companion_ui)]
use quant_model::phone::CompanionMessageReply;
#[cfg(companion_ui)]
use quant_model::phone::CompanionMessagesReply;
use quant_model::phone::HEALTH_SECONDS;
#[cfg(any(feature = "android", feature = "ios"))]
use quant_model::phone::LINK_NEXT;
#[cfg(any(feature = "android", feature = "ios"))]
use quant_model::phone::LINK_PLUGIN;
use quant_model::phone::Link;
use quant_model::phone::MAX_EVENT_PAGES;
#[cfg(companion_ui)]
use quant_model::phone::MAX_STATS_STREAMS;
use quant_model::phone::Reading;
use quant_model::phone::ReplyData;
#[cfg(feature = "widgets")]
use quant_model::phone::Snapshot;
#[cfg(companion_ui)]
use quant_model::phone::StatsAccess;
#[cfg(companion_ui)]
use quant_model::phone::StatsReply;
use quant_model::phone::Storage;
#[cfg(companion_ui)]
use quant_model::phone::StreamDetailReply;
use quant_model::phone::TICK_SECONDS;
use quant_model::phone::USAGE_SECONDS;

use super::Action;
use super::Grant;
#[cfg(any(feature = "android", feature = "ios"))]
use super::Invite;
#[cfg(companion_ui)]
use super::Segment;
use super::State;
use super::Step;
use super::bridge;

/// Where the spool key lives in the phone's keystore.
const KEY_SERVICE: &str = "dev.leptoskit.quant";
const KEY_NAME: &str = "spool-key";
/// Where the light or dark choice lives, beside it.
#[cfg(companion_ui)]
const APPEARANCE_NAME: &str = "appearance";
/// How often location is sampled, and how far the phone must move.
const LOCATION_INTERVAL_MS: u32 = 60_000;
const LOCATION_DISTANCE_M: f64 = 25.0;
/// How long to wait before asking a plugin again after it failed.
const RETRY: Duration = Duration::from_secs(30);
/// How long to wait before asking for an inbound link again after a plugin
/// failure or an empty answer.
#[cfg(any(feature = "android", feature = "ios"))]
const LINK_RETRY: Duration = Duration::from_secs(5);
/// How often battery and thermal are read when the plugin can't wait for a
/// change.
const POWER_POLL: Duration = Duration::from_mins(5);
/// Samples in one page from the health store. Fixed, so that reading a stretch
/// again gives the same pages and the vault keeps one copy.
const HEALTH_PAGE: u32 = 200;
/// The health plugin's method that waits until the store is written to.
/// `HealthKit` announces that, and SDK releases after 0.5.1 pass it on; every
/// other host answers an error, and the regular reads are all there is.
const HEALTH_WAIT: MethodId = MethodId(7);
/// How many seconds a change read from the health store gets to be delivered
/// before the app waits for the next, which lets iOS suspend it again.
const HEALTH_DELIVERY_SECONDS: u32 = 15;
/// How long older health data waits for deliveries to catch up.
#[cfg(not(feature = "watch"))]
const DELIVERY_PAUSE: Duration = Duration::from_secs(10);
/// An app usage reply holding nothing: a count of zero.
const NO_SESSIONS: [u8; 4] = [0; 4];
/// Whether this is the iPhone app, which collects in the background through
/// the "Always" location grant instead of a foreground service.
const IOS: bool = cfg!(feature = "ios");
/// Whether this guest is running on a watch target.
const WATCH: bool = cfg!(feature = "watch");
/// Companion topic for pushing the vault pairing link from phone to watch.
const TOPIC_PAIR_LINK: &str = "/quant/pair";
/// Companion topic for ferrying a watch reading through a paired phone.
#[cfg(feature = "watch")]
const TOPIC_READING_FRAME: &str = "/quant/reading";

thread_local! {
	/// What the collector has running. The guest is single-threaded.
	static RUN: Running = const { Running::new() };
}

struct Running {
	/// Whether the background service was started.
	background: Cell<bool>,
	/// Foreground service type bitmask currently active on Android / Wear OS.
	background_types: Cell<u32>,
	/// Whether location updates were started.
	location: Cell<bool>,
	/// Whether the running location updates continue in the background.
	location_background: Cell<bool>,
	/// Bumped whenever location updates start or stop, so a loop left over
	/// from an earlier start knows to end.
	generation: Cell<u32>,
	/// Whether an app usage read is under way.
	usage: Cell<bool>,
	/// Whether a health-store read is under way.
	health: Cell<bool>,
	/// What the health store last let this app read.
	health_access: Cell<Option<HealthAccess>>,
	/// Whether the health store was asked to announce what is written to it.
	listening: Cell<bool>,
	/// Whether older health data is being read.
	#[cfg(not(feature = "watch"))]
	importing: Cell<bool>,
	/// Whether on-watch passive sensor monitoring is running.
	#[cfg(feature = "watch")]
	wearable: Cell<bool>,
	/// Whether a high-frequency live wrist-sensor / workout session is active.
	#[cfg(feature = "watch")]
	live_workout: Cell<bool>,
	/// Whether the wearable batch drainer task is running.
	#[cfg(feature = "watch")]
	#[allow(clippy::struct_field_names)]
	wearable_loop_running: Cell<bool>,
	/// Whether BLE GATT notification draining is running.
	ble: Cell<bool>,
	/// BLE peripheral device IDs connected by this session, for clean
	/// disconnection on pause/stop.
	ble_connected: RefCell<Vec<String>>,
	/// Monotonic counter for durable watch companion transfer IDs.
	#[cfg(feature = "watch")]
	ferry_seq: Cell<u64>,
	/// Whether plugins are being started or stopped, and whether that needs
	/// doing again once it finishes.
	syncing: Cell<bool>,
	again: Cell<bool>,
	battery: Cell<Option<battery::Snapshot>>,
	thermal: Cell<Option<thermal::Snapshot>>,
}

impl Running {
	const fn new() -> Self {
		Self {
			background: Cell::new(false),
			background_types: Cell::new(0),
			location: Cell::new(false),
			location_background: Cell::new(false),
			generation: Cell::new(0),
			usage: Cell::new(false),
			health: Cell::new(false),
			health_access: Cell::new(None),
			listening: Cell::new(false),
			#[cfg(not(feature = "watch"))]
			importing: Cell::new(false),
			#[cfg(feature = "watch")]
			wearable: Cell::new(false),
			#[cfg(feature = "watch")]
			live_workout: Cell::new(false),
			#[cfg(feature = "watch")]
			wearable_loop_running: Cell::new(false),
			ble: Cell::new(false),
			ble_connected: RefCell::new(Vec::new()),
			#[cfg(feature = "watch")]
			ferry_seq: Cell::new(0),
			syncing: Cell::new(false),
			again: Cell::new(false),
			battery: Cell::new(None),
			thermal: Cell::new(None),
		}
	}
}

/// How often the visible Ask segment polls for replies while a message is
/// waiting for an agent.
#[cfg(companion_ui)]
const ASK_REFRESH: Duration = Duration::from_secs(10);

/// Start following the service and collecting.
pub fn start(state: &State) {
	#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
	if let Some(check) = super::pairing::Recovery::start(state) {
		recover_pairing(state.clone(), check);
	}
	#[cfg(feature = "watchos")]
	crate::watch::complication::update(state);
	spawn(follow(state.clone()));
	spawn(run(state.clone()));
	#[cfg(companion_ui)]
	spawn(wear_kept_appearance(state.clone()));
	#[cfg(companion_ui)]
	spawn(ask_autorefresh(state.clone()));
	#[cfg(any(feature = "android", feature = "ios"))]
	spawn(watch_links(state.clone()));
}

/// Automatically refresh the visible Ask conversation while at least one
/// message is waiting for an agent reply. Stops querying whenever Ask is not
/// visible or Ask access is not Ready.
#[cfg(companion_ui)]
async fn ask_autorefresh(state: State) {
	loop {
		if sleep(ASK_REFRESH).await.is_err() {
			return;
		}
		if state.in_sample_vault() {
			continue;
		}
		if state.segment.get_untracked() != Segment::Ask {
			continue;
		}
		if state
			.snapshot
			.with_untracked(|s| s.ask.access != StatsAccess::Ready)
		{
			continue;
		}
		let should_refresh = state
			.ask_ui
			.with_untracked(|ui| ui.has_waiting() && !ui.messages_state.loading());
		if should_refresh {
			state.refresh_ask_messages();
		}
	}
}

// A configured phone guest requires a live permit. A disabled or missing
// plugin on such a host is a deployment mismatch, never a store build.
#[cfg(phone_rollout)]
async fn begin_sensitive<E>(denied: E, unavailable: E) -> Result<Option<rollout::Token>, E> {
	use rollout::Admission;
	match rollout::begin(
		rollout::Work::InFlight,
		true,
		rollout::Connectivity::Offline,
	)
	.await
	{
		Ok(Admission::Granted { token, .. }) => Ok(Some(token)),
		Ok(Admission::Denied(_)) => Err(denied),
		Ok(Admission::Disabled) | Err(_) => Err(unavailable),
	}
}

#[cfg(phone_rollout)]
async fn complete_sensitive(token: rollout::Token) -> bool {
	rollout::complete(&token, rollout::Connectivity::Offline)
		.await
		.is_ok()
}

#[cfg(phone_rollout)]
pub(super) fn busy() -> bool {
	RUN.with(|r| r.health.get() || r.usage.get() || r.syncing.get() || r.again.get())
}

fn spawn_action(owner: &State, task: impl Future<Output = ()> + 'static) {
	#[cfg(phone_rollout)]
	{
		let state = owner.clone();
		let activity = state.recovery.activity();
		spawn(async move {
			task.await;
			drop(activity);
			super::readiness::mobile::update_lease(&state, false);
			super::readiness::mobile::discover(&state);
		});
	}
	#[cfg(not(phone_rollout))]
	{
		let _ = owner;
		spawn(task);
	}
}

/// Carry out something the owner asked for on the screen.
pub fn act(state: &State, action: Action) {
	#[cfg(companion_ui)]
	if state.is_sample() || state.in_sample_vault() {
		return;
	}
	#[cfg(companion_ui)]
	match &action {
		// Only the reserved composer action can submit a question.
		Action::Command(Command::SendCompanionMessage { .. }) => return,
		Action::Command(Command::RecoverCompanionMessage) => {
			let seq = state.ask_ui.with_untracked(|ui| ui.send_seq);
			let owner = state.clone();
			spawn_action(state, async move {
				super::submission::check(&owner, seq, bounded_call).await;
			});
			return;
		}
		_ => {}
	}
	#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
	match super::collection::route(state, &action) {
		super::collection::Route::Pass => {}
		super::collection::Route::Ignore => return,
		super::collection::Route::Check(attempt) => {
			spawn_action(state, admit_collection(state.clone(), attempt));
			return;
		}
	}
	#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
	if matches!(action, Action::Command(Command::Forget)) {
		if let Some(forget) = super::pairing::Forget::reserve(state) {
			spawn_action(state, async move { forget.run(&mobile_pair::Mobile).await });
		}
		return;
	}
	#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
	if let Action::Command(Command::Pair { link }) = action {
		if let Some(attempt) = super::pairing::Attempt::reserve(state, link) {
			spawn_action(
				state,
				async move { attempt.run(&mobile_pair::Mobile).await },
			);
		}
		return;
	}
	let owner = state;
	let state = state.clone();
	spawn_action(owner, async move {
		match action {
			Action::Command(command) => {
				let reply = bridge::send(&command).await;
				if !reply.ok {
					state.problem.set(reply.error);
				}
			}
			Action::Allow(step) => {
				let result = request_permission(step).await;
				finish_permission(&state, step, result).await;
			}
			Action::ResetStorage => {
				open_storage(&state, true).await;
				sync(&state);
			}
			#[cfg(companion_ui)]
			Action::KeepAppearance(choice) => {
				if let Err(problem) = keep_appearance(choice).await {
					state.problem.set(Some(problem));
				}
			}
			Action::PushPairLinkToWatch => {
				push_pair_link_to_watch(&state).await;
			}
			Action::ScanBleSensors => {
				scan_and_subscribe_ble(&state).await;
			}
			Action::ToggleLiveWorkout => {
				#[cfg(feature = "watch")]
				toggle_live_workout(&state).await;
			}
			#[cfg(companion_ui)]
			Action::LoadVaultCatalog {
				window,
				offset,
				append,
				request_id,
			} => {
				let reply = bridge::send(&Command::VaultCatalog {
					window,
					offset,
					limit: MAX_STATS_STREAMS,
				})
				.await;
				let stats = match reply.data {
					Some(ReplyData::VaultStats { stats }) => stats,
					_ => {
						StatsReply {
							access: state.snapshot.with_untracked(|s| s.stats.access.clone()),
							approve: None,
							problem: reply
								.error
								.or_else(|| Some("Could not load Vault stats".to_owned())),
							summary: None,
						}
					}
				};
				state.apply_vault_catalog(request_id, append, stats);
			}
			#[cfg(companion_ui)]
			Action::LoadStreamDetail {
				stream,
				window,
				channel_offset,
				group_offset,
				append_channels,
				append_groups,
				request_id,
			} => {
				let reply = bridge::send(&Command::VaultStreamDetail {
					stream,
					window,
					channel_offset,
					group_offset,
				})
				.await;
				let detail = match reply.data {
					Some(ReplyData::VaultStreamDetail { detail }) => *detail,
					_ => {
						StreamDetailReply {
							access: state.snapshot.with_untracked(|s| s.stats.access.clone()),
							approve: None,
							problem: reply
								.error
								.or_else(|| Some("Could not load stream detail".to_owned())),
							window,
							span: window.label().to_owned(),
							from: None,
							to: None,
							from_ms: None,
							to_ms: None,
							fetched: None,
							stream: None,
							channel_offset: 0,
							total_channels: 0,
							next_channel_offset: None,
							group_offset: 0,
							total_groups: 0,
							next_group_offset: None,
						}
					}
				};
				state.apply_stream_detail(request_id, append_channels, append_groups, detail);
			}
			#[cfg(companion_ui)]
			Action::LoadAskAgents { request_id } => {
				let reply = bridge::send(&Command::CompanionAgents).await;
				let agents = match reply.data {
					Some(ReplyData::CompanionAgents { reply }) => reply,
					_ => {
						CompanionAgentsReply {
							access: state.snapshot.with_untracked(|s| s.ask.access.clone()),
							approve: None,
							problem: reply
								.error
								.or_else(|| Some("Could not load approved agents".to_owned())),
							agents: Vec::new(),
						}
					}
				};
				state.apply_ask_agents(request_id, agents);
			}
			#[cfg(companion_ui)]
			Action::LoadAskMessages { limit, request_id } => {
				let reply = bridge::send(&Command::CompanionMessages { limit: Some(limit) }).await;
				let messages = match reply.data {
					Some(ReplyData::CompanionMessages { reply }) => reply,
					_ => {
						CompanionMessagesReply {
							access: state.snapshot.with_untracked(|s| s.ask.access.clone()),
							approve: None,
							problem: reply
								.error
								.or_else(|| Some("Could not load agent replies".to_owned())),
							messages: Vec::new(),
							fetched: None,
						}
					}
				};
				state.apply_ask_messages(request_id, messages);
			}
			#[cfg(companion_ui)]
			Action::SendAskMessage {
				to,
				question,
				dedupe,
				request_id,
			} => {
				let command = Command::SendCompanionMessage {
					to,
					question,
					dedupe,
				};
				super::submission::send(
					&state,
					request_id,
					command,
					#[cfg(phone_rollout)]
					begin_sensitive(super::submission::DENIED, super::submission::UNAVAILABLE),
					#[cfg(not(phone_rollout))]
					std::future::ready(Ok(None::<std::convert::Infallible>)),
					bridge::watch(0),
					bounded_call,
					#[cfg(phone_rollout)]
					complete_sensitive,
					#[cfg(not(phone_rollout))]
					async |never| match never {},
				)
				.await;
			}
			#[cfg(companion_ui)]
			Action::CheckAskMessage { id, request_id } => {
				let reply = bridge::send(&Command::CompanionMessage { id }).await;
				let msg = match reply.data {
					Some(ReplyData::CompanionMessage { reply }) => reply,
					_ => {
						CompanionMessageReply {
							access: state.snapshot.with_untracked(|s| s.ask.access.clone()),
							approve: None,
							problem: reply
								.error
								.or_else(|| Some("Could not check reply".to_owned())),
							message: None,
						}
					}
				};
				state.apply_ask_message(request_id, msg);
			}
		}
	});
}

#[cfg(companion_ui)]
pub(super) async fn bounded_call(command: &Command) -> quant_model::phone::Reply {
	super::submission::bounded(bridge::send(command), async {
		let _ = sleep(Duration::from_secs(60)).await;
	})
	.await
}

#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
async fn admit_collection(state: State, attempt: super::collection::Attempt) {
	use super::CollectionRequest;
	use super::collection::Outcome;

	let mut permission = None;
	let current = attempt
		.run(
			&state,
			#[cfg(phone_rollout)]
			begin_sensitive(super::collection::DENIED, super::collection::UNAVAILABLE),
			#[cfg(not(phone_rollout))]
			std::future::ready(Ok(None::<std::convert::Infallible>)),
			async |request| {
				match request {
					CollectionRequest::Start => {
						Outcome::started(&bridge::send(&Command::Collect { enabled: true }).await)
					}
					CollectionRequest::Allow(step) => {
						let result = request_permission(step).await;
						let outcome = match result {
							Ok(_) => Outcome::Done,
							Err(Error::Unavailable | Error::PermissionDenied) => Outcome::Refused,
							// InvalidArgument can come from decoding a malformed
							// reply. Cancellation can also mean the reply was lost.
							Err(_) => Outcome::Unknown,
						};
						if !matches!(outcome, Outcome::Unknown) {
							permission = Some((step, result));
						}
						outcome
					}
				}
			},
			#[cfg(phone_rollout)]
			complete_sensitive,
			#[cfg(not(phone_rollout))]
			async |never| match never {},
		)
		.await;
	// Stale or ambiguous replies leave reconciliation to the ordinary
	// periodic permission refresh, never another prompt.
	if current && let Some((step, result)) = permission {
		finish_permission(&state, step, result).await;
	}
}

#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
pub(super) fn recover_pairing(owner: State, check: super::pairing::Recovery) {
	let state = owner.clone();
	spawn_action(&state, async move {
		check.run(&owner, &mobile_pair::Mobile).await;
	});
}

// Pairing markers and local review also protect store installs without
// CodePush.
#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
pub(super) mod mobile_pair {
	use quant_model::phone::Reply;

	use super::super::PairStatus;
	#[cfg(phone_rollout)]
	use super::super::pairing::DENIED;
	use super::super::pairing::Host;
	use super::super::pairing::Marker;
	#[cfg(phone_rollout)]
	use super::super::pairing::UNAVAILABLE;
	use super::Command;
	use super::KEY_SERVICE;
	use super::Key;
	use super::SecureStore;
	use super::bridge;

	pub(in crate::phone) struct Mobile;

	fn key(name: &'static str) -> Result<Key<'static>, ()> {
		Key::new(KEY_SERVICE, name).map_err(|_| ())
	}

	impl Host for Mobile {
		#[cfg(phone_rollout)]
		type Token = super::rollout::Token;
		#[cfg(not(phone_rollout))]
		type Token = std::convert::Infallible;

		async fn pending(&self) -> Result<Option<Marker>, ()> {
			let store = SecureStore::new().map_err(|_| ())?;
			let reviewed = store
				.get(key("pairing-reviewed")?)
				.await
				.map_err(|_| ())?
				.as_deref()
				.map(Marker::decode)
				.transpose()?;
			let Some(bytes) = store.get(key("pairing-pending")?).await.map_err(|_| ())? else {
				return Ok(None);
			};
			let marker = Marker::decode(&bytes)?;
			Ok((reviewed != Some(marker)).then_some(marker))
		}

		async fn snapshot(&self) -> Result<quant_model::phone::Snapshot, ()> {
			// Local watch only. Never wake the vault or enqueue a command.
			bridge::watch(0).await.map_err(|_| ())
		}

		fn begin(&self) -> impl Future<Output = Result<Option<Self::Token>, PairStatus>> {
			#[cfg(phone_rollout)]
			{
				super::begin_sensitive(DENIED, UNAVAILABLE)
			}
			#[cfg(not(phone_rollout))]
			{
				std::future::ready(Ok(None))
			}
		}

		async fn mark(&self, marker: Marker) -> Result<(), ()> {
			SecureStore::new()
				.map_err(|_| ())?
				.set(key("pairing-pending")?, marker.bytes())
				.await
				.map_err(|_| ())?;
			// A restarted guest could repeat its sequence on the same worker.
			// Never dispatch with a marker already covered by an old receipt.
			(self.pending().await? == Some(marker))
				.then_some(())
				.ok_or(())
		}

		async fn acknowledge(&self, marker: Marker) -> Result<(), ()> {
			SecureStore::new()
				.map_err(|_| ())?
				.set(key("pairing-reviewed")?, marker.bytes())
				.await
				.map_err(|_| ())
		}

		async fn send(&self, command: Command) -> Reply {
			bridge::send(&command).await
		}

		async fn complete(&self, token: Self::Token) -> Result<(), ()> {
			#[cfg(phone_rollout)]
			{
				super::complete_sensitive(token)
					.await
					.then_some(())
					.ok_or(())
			}
			#[cfg(not(phone_rollout))]
			match token {}
		}
	}
}

/// Wait for a link the operating system opened, and put it in front of the
/// owner.
///
/// The platform host holds the link until the guest takes it, so a cold
/// launch is not lost. Taking one changes no collection state: the card's
/// Connect action is the only thing that sends [`Command::Pair`], and Not now
/// drops the link. A host that has no link plugin answers `Unavailable`, and
/// the guest simply carries on with the paste field.
#[cfg(any(feature = "android", feature = "ios"))]
async fn watch_links(state: State) {
	loop {
		let client = match Client::new(LINK_PLUGIN) {
			Ok(client) => client,
			Err(Error::Unavailable) => return,
			Err(_) => {
				let _ = sleep(LINK_RETRY).await;
				continue;
			}
		};
		let call = match client.call(MethodId(LINK_NEXT), &[]) {
			Ok(call) => call.await,
			Err(error) => Err(error),
		};
		match call {
			// The host is closing this guest's plugin.
			Ok(bytes) if bytes.is_empty() => return,
			Ok(bytes) => {
				#[cfg(companion_ui)]
				state.cancel_pair();
				match std::str::from_utf8(&bytes).ok().and_then(Invite::parse) {
					Some(invite) => {
						#[cfg(companion_ui)]
						state.exit_sample_vault();
						// What went wrong before this link is no longer news.
						state.problem.set(None);
						state.invite.set(Some(invite));
						#[cfg(phone_rollout)]
						super::readiness::mobile::editors(&state);
					}
					None => {
						state.problem.set(Some(
							"That link can't be used. Make a new one in desktop whelmo, under \
							 Devices."
								.to_owned(),
						));
					}
				}
			}
			Err(Error::Cancelled | Error::Unavailable) => return,
			Err(_) => {
				let _ = sleep(LINK_RETRY).await;
			}
		}
	}
}

/// Follow the service's snapshots, and start or stop the plugins when the
/// owner's choice or the storage changes.
async fn follow(state: State) {
	let mut seen = 0;
	let mut last = None;
	#[cfg(feature = "widgets")]
	let mut drawn = None;
	loop {
		match bridge::watch(seen).await {
			Ok(snapshot) => {
				seen = snapshot.version;
				#[cfg(feature = "widgets")]
				draw_widget(&snapshot, &mut drawn).await;
				let now = (snapshot.collecting, snapshot.storage == Storage::Open);
				#[cfg(phone_rollout)]
				let changed_link = state
					.snapshot
					.with_untracked(|previous| previous.link != snapshot.link);
				state.apply_snapshot(snapshot);
				#[cfg(phone_rollout)]
				if changed_link {
					super::readiness::mobile::editors(&state);
				}
				#[cfg(feature = "watchos")]
				crate::watch::complication::update(&state);
				if last != Some(now) {
					last = Some(now);
					sync(&state);
				}
			}
			Err(error) => {
				#[cfg(all(any(feature = "android", feature = "ios"), not(feature = "watch")))]
				{
					state.cancel_collection_request();
					state.cancel_ask_admission();
					state.pair_status.set(super::pairing::LOST_SERVICE);
				}
				#[cfg(feature = "watchos")]
				crate::watch::complication::service_failed();
				state.problem.set(Some(error));
				return;
			}
		}
	}
}

/// Bring the home screen's widget up to date. Most readings change nothing it
/// shows.
#[cfg(feature = "widgets")]
async fn draw_widget(snapshot: &Snapshot, drawn: &mut Option<Widget>) {
	let picture = quant_widgets::phone::picture(snapshot);
	if drawn.as_ref() == Some(&picture) {
		return;
	}
	// A build without widgets answers `Unavailable`, and the app works the
	// same without one.
	if let Ok(widgets) = HomeWidgets::new() {
		let _ = widgets.publish(&picture).await;
	}
	*drawn = Some(picture);
}

async fn run(state: State) {
	open_storage(&state, false).await;
	refresh(&state).await;
	sync(&state);
	spawn(power(state.clone()));
	spawn(watch_sync_loop(state.clone()));
	read_usage(&state);
	read_health(&state);
	read_pedometer(&state);
	let every_usage = (USAGE_SECONDS / TICK_SECONDS).max(1);
	let every_health = (HEALTH_SECONDS / TICK_SECONDS).max(1);
	let mut ticks: u64 = 0;
	loop {
		if sleep(Duration::from_secs(TICK_SECONDS)).await.is_err() {
			// Without a timer the background wake still delivers; only the
			// periodic reads are skipped.
			return;
		}
		ticks += 1;
		bridge::send(&Command::Tick).await;
		// The owner may have changed a permission in the system's settings.
		refresh(&state).await;
		sync(&state);
		if ticks.is_multiple_of(every_usage) {
			read_usage(&state);
		}
		if ticks.is_multiple_of(every_health) {
			read_health(&state);
			read_pedometer(&state);
		}
	}
}

/// Fetch the spool key from the keystore, making one on first launch, and
/// hand it to the service. With `reset`, replace a key the spool no longer
/// opens with.
async fn open_storage(state: &State, reset: bool) {
	if let Err(problem) = try_open_storage(reset).await {
		state.problem.set(Some(problem));
	}
}

async fn try_open_storage(reset: bool) -> Result<(), String> {
	let keystore = |error: Error| {
		format!("This phone's keystore can't be used, so nothing is stored: {error}")
	};
	let store = SecureStore::new().map_err(keystore)?;
	let name = Key::new(KEY_SERVICE, KEY_NAME).map_err(keystore)?;
	// Only a key the keystore says is absent is replaced. A keystore that
	// fails to answer must never cost the readings already waiting.
	let saved = if reset {
		None
	} else {
		store
			.get(name)
			.await
			.map_err(keystore)?
			.and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
	};
	let (key, fresh) = if let Some(key) = saved {
		(key, false)
	} else {
		let reply = bridge::send(&Command::NewStorageKey).await;
		let Some(ReplyData::StorageKey { key }) = reply.data else {
			return Err(reply
				.error
				.unwrap_or_else(|| "The service made no storage key".to_owned()));
		};
		// Saved before it is used: a key that seals readings and is then
		// lost would strand them.
		store.set(name, key.as_bytes()).await.map_err(keystore)?;
		(key, true)
	};
	let reply = bridge::send(&Command::OpenStorage { key, fresh }).await;
	if reply.ok {
		Ok(())
	} else {
		Err(reply
			.error
			.unwrap_or_else(|| "This phone's storage could not be opened".to_owned()))
	}
}

/// Draw the app the way the owner last chose. This finishes under the launch
/// screen, so the app never opens in one appearance and turns to the other. A
/// phone that kept no choice, or can't say, follows its own setting.
#[cfg(companion_ui)]
async fn wear_kept_appearance(state: State) {
	let Ok(store) = SecureStore::new() else {
		return;
	};
	let Ok(name) = Key::new(KEY_SERVICE, APPEARANCE_NAME) else {
		return;
	};
	let Ok(Some(kept)) = store.get(name).await else {
		return;
	};
	if let Ok(choice) = serde_json::from_slice(&kept) {
		crate::theme::wear(choice);
		state.appearance.set(choice);
	}
}

/// Keep the owner's light or dark choice for the next launch.
#[cfg(companion_ui)]
async fn keep_appearance(choice: Appearance) -> Result<(), String> {
	let lost =
		|error: &dyn std::fmt::Display| format!("whelmo won't remember this appearance: {error}");
	let kept = serde_json::to_vec(&choice).map_err(|error| lost(&error))?;
	let store = SecureStore::new().map_err(|error| lost(&error))?;
	let name = Key::new(KEY_SERVICE, APPEARANCE_NAME).map_err(|error| lost(&error))?;
	store.set(name, &kept).await.map_err(|error| lost(&error))
}

/// Ask the system where each permission stands. Nothing here prompts.
async fn refresh(state: &State) {
	let mut permissions = state.permissions.get_untracked();
	permissions.location = match Location::new() {
		Err(_) => Grant::Unavailable,
		Ok(plugin) => {
			match plugin.permission().await {
				Ok(permission) if permission.status == location::Status::Granted => Grant::Granted,
				Ok(_) => Grant::Needed,
				Err(Error::Unavailable) => Grant::Unavailable,
				Err(_) => permissions.location,
			}
		}
	};
	// The system offers no way to read the "all the time" grant without
	// asking for it, so it stays as the last request left it.
	if permissions.location != Grant::Granted && permissions.always == Grant::Granted {
		permissions.always = Grant::Unknown;
	}
	if permissions.location == Grant::Unavailable {
		permissions.always = Grant::Unavailable;
	}
	permissions.notifications = match Notifications::new() {
		Err(_) => Grant::Unavailable,
		Ok(plugin) => {
			match plugin.permission().await {
				Ok(notifications::Permission::Granted | notifications::Permission::Provisional) => {
					Grant::Granted
				}
				Ok(_) => Grant::Needed,
				Err(Error::Unavailable) => Grant::Unavailable,
				Err(_) => permissions.notifications,
			}
		}
	};
	permissions.usage = usage_grant(permissions.usage).await;
	permissions.battery = match Background::new() {
		Err(_) => Grant::Unavailable,
		Ok(plugin) => {
			match plugin.status().await {
				Ok(status) => battery_grant(status.battery_optimization()),
				Err(Error::Unavailable) => Grant::Unavailable,
				Err(_) => permissions.battery,
			}
		}
	};
	permissions.health = match Health::new() {
		Err(_) => Grant::Unavailable,
		Ok(plugin) => {
			match plugin.availability().await {
				Ok(health::Availability::Available) => {
					match plugin.granted_permissions().await {
						Ok(grants) if !grants.read.is_empty() => Grant::Granted,
						// HealthKit hides read authorization status for privacy
						// (`exact == false`); keep Granted if already prompted
						// this session, otherwise Unknown so the prompt button
						// remains available while queries still run on restart.
						Ok(grants) if !grants.exact => {
							if permissions.health == Grant::Granted {
								Grant::Granted
							} else {
								Grant::Unknown
							}
						}
						Ok(_) => Grant::Needed,
						Err(Error::Unavailable) => Grant::Unavailable,
						Err(_) => permissions.health,
					}
				}
				Ok(_) | Err(Error::Unavailable) => Grant::Unavailable,
				Err(_) => permissions.health,
			}
		}
	};
	permissions.wearable = wearable_grant(permissions.wearable).await;
	permissions.bluetooth = match Ble::new() {
		Err(_) => Grant::Unavailable,
		Ok(plugin) => {
			match plugin.availability().await {
				Ok(ble::BleAvailability::PoweredOn) => Grant::Granted,
				// PoweredOff means Bluetooth is off, not ready to scan.
				Ok(ble::BleAvailability::PoweredOff) => Grant::Unknown,
				Ok(ble::BleAvailability::Unauthorized) => Grant::Needed,
				Ok(ble::BleAvailability::Unsupported) | Err(Error::Unavailable) => {
					Grant::Unavailable
				}
				Err(_) => permissions.bluetooth,
			}
		}
	};
	if permissions != state.permissions.get_untracked() {
		state.permissions.set(permissions);
	}
	#[cfg(feature = "watchos")]
	crate::watch::complication::update(state);
}

/// Where the on-watch sensor permission stands.
#[cfg(feature = "watch")]
async fn wearable_grant(current: Grant) -> Grant {
	match Wearable::new() {
		Err(_) => Grant::Unavailable,
		Ok(plugin) => {
			match plugin.permission().await {
				Ok(
					wearable::Permission::GrantedForeground
					| wearable::Permission::GrantedBackground,
				) => Grant::Granted,
				// watchOS HealthKit hides read authorization status.
				Ok(wearable::Permission::Unknown) => {
					if current == Grant::Granted {
						Grant::Granted
					} else {
						Grant::Unknown
					}
				}
				Ok(wearable::Permission::Unsupported) | Err(Error::Unavailable) => {
					Grant::Unavailable
				}
				Ok(_) => Grant::Needed,
				Err(_) => current,
			}
		}
	}
}

/// Phones have no wrist sensors.
#[cfg(not(feature = "watch"))]
#[allow(clippy::unused_async, reason = "matches the watch signature")]
async fn wearable_grant(_current: Grant) -> Grant {
	Grant::Unavailable
}

/// Where Usage Access stands, keeping `current` when the plugin can't say.
async fn usage_grant(current: Grant) -> Grant {
	match AppUsage::new() {
		Err(_) => Grant::Unavailable,
		Ok(plugin) => {
			match plugin.usage_access_status().await {
				Ok(app_usage::UsageAccessStatus::Granted) => Grant::Granted,
				Ok(app_usage::UsageAccessStatus::Denied) => Grant::Needed,
				Ok(app_usage::UsageAccessStatus::Unknown) => Grant::Unknown,
				Err(Error::Unavailable) => Grant::Unavailable,
				Err(_) => current,
			}
		}
	}
}

fn battery_grant(optimization: background::BatteryOptimization) -> Grant {
	match optimization {
		background::BatteryOptimization::Exempted => Grant::Granted,
		background::BatteryOptimization::NotExempted => Grant::Needed,
		// Only Android has battery optimisation to be exempt from.
		background::BatteryOptimization::Unknown => Grant::Unavailable,
	}
}

/// Ask the system for one permission. Each request shows the system's own
/// prompt or settings screen.
async fn request_permission(step: Step) -> Result<Option<Grant>, Error> {
	match step {
		Step::Location => {
			match Location::new() {
				Ok(plugin) => plugin.request_permission(true).await.map(|_| None),
				Err(error) => Err(error),
			}
		}
		Step::Always => {
			match Location::new() {
				Ok(plugin) => {
					plugin
						.request_background_permission()
						.await
						.map(|permission| {
							Some(if permission.status == location::Status::Granted {
								Grant::Granted
							} else {
								Grant::Needed
							})
						})
				}
				Err(error) => Err(error),
			}
		}
		Step::Notifications => {
			match Notifications::new() {
				Ok(plugin) => plugin.request_permission().await.map(|_| None),
				Err(error) => Err(error),
			}
		}
		Step::Usage => {
			match AppUsage::new() {
				Ok(plugin) => plugin.open_usage_access_settings().await.map(|()| None),
				Err(error) => Err(error),
			}
		}
		Step::Battery => {
			match Background::new() {
				Ok(plugin) => {
					plugin
						.request_ignore_battery_optimizations()
						.await
						.map(|optimization| Some(battery_grant(optimization)))
				}
				Err(error) => Err(error),
			}
		}
		Step::Health => {
			match Health::new() {
				Ok(plugin) => {
					plugin
						.request_permissions(
							&health::DataType::ALL,
							health::Extra {
								background: true,
								history: true,
							},
						)
						.await
						.map(|grants| {
							Some(if !grants.read.is_empty() || !grants.exact {
								Grant::Granted
							} else {
								Grant::Needed
							})
						})
				}
				Err(error) => Err(error),
			}
		}
		#[cfg(not(feature = "watch"))]
		Step::Wearable => Ok(Some(Grant::Unavailable)),
		#[cfg(feature = "watch")]
		Step::Wearable => {
			match Wearable::new() {
				Ok(plugin) => {
					plugin
						.request_permission(wearable::SensorMask::ALL)
						.await
						.map(|perm| {
							Some(match perm {
								// On watchOS HealthKit keeps read status Unknown after
								// prompting; mark Granted for this session so sensors start
								// immediately.
								wearable::Permission::GrantedForeground
								| wearable::Permission::GrantedBackground
								| wearable::Permission::Unknown => Grant::Granted,
								wearable::Permission::Unsupported => Grant::Unavailable,
								wearable::Permission::Denied => Grant::Needed,
							})
						})
				}
				Err(error) => Err(error),
			}
		}
		Step::Bluetooth => {
			match Ble::new() {
				Ok(plugin) => {
					plugin.request_permission().await.map(|avail| {
						Some(match avail {
							ble::BleAvailability::PoweredOn => Grant::Granted,
							ble::BleAvailability::PoweredOff => Grant::Unknown,
							ble::BleAvailability::Unsupported => Grant::Unavailable,
							ble::BleAvailability::Unauthorized => Grant::Needed,
						})
					})
				}
				Err(error) => Err(error),
			}
		}
	}
}

async fn finish_permission(state: &State, step: Step, outcome: Result<Option<Grant>, Error>) {
	match outcome {
		Ok(Some(grant)) => {
			let mut permissions = state.permissions.get_untracked();
			permissions.set(step, grant);
			state.permissions.set(permissions);
			#[cfg(feature = "watchos")]
			crate::watch::complication::update(state);
		}
		Ok(None) | Err(Error::Cancelled) => {}
		Err(Error::InvalidArgument) if step == Step::Always => {
			state.problem.set(Some(
				"Allow location first, then allow it all the time".to_owned(),
			));
		}
		Err(error) => {
			state.problem.set(Some(format!(
				"The system did not open that request: {error}"
			)));
		}
	}
	if step == Step::Usage {
		// The grant happens on the system's screen, some time after this
		// returns. Look again for a while so the screen catches up.
		for _ in 0..30 {
			if sleep(Duration::from_secs(2)).await.is_err() {
				break;
			}
			// Only Usage Access can change here; asking every plugin again
			// would cost seven host calls per poll.
			let usage = usage_grant(state.permissions.get_untracked().usage).await;
			if usage != state.permissions.with_untracked(|p| p.usage) {
				state.permissions.update(|p| p.usage = usage);
			}
			if usage == Grant::Granted {
				read_usage(state);
				break;
			}
		}
	}
	if step == Step::Health {
		read_health(state);
	}
	refresh(state).await;
	sync(state);
}

/// Start or stop the plugins to match what the owner chose. Calls made
/// while one is under way are folded into one more pass.
fn sync(state: &State) {
	if RUN.with(|run| run.syncing.replace(true)) {
		RUN.with(|run| run.again.set(true));
		return;
	}
	let state = state.clone();
	spawn(async move {
		loop {
			RUN.with(|run| run.again.set(false));
			sync_once(&state).await;
			if !RUN.with(|run| run.again.get()) {
				break;
			}
		}
		RUN.with(|run| run.syncing.set(false));
		// The existing periodic sync also notices a bundle staged after launch.
		// Probe only after the collector releases its busy flag.
		#[cfg(phone_rollout)]
		super::readiness::mobile::discover(&state);
	});
}

async fn sync_once(state: &State) {
	let (collecting, storage_open) = state
		.snapshot
		.with_untracked(|s| (s.collecting, s.storage == Storage::Open));
	if !collecting {
		stop(state).await;
		state.collector.set(None);
		return;
	}
	if !storage_open {
		// Nothing can be queued yet; the storage card says why.
		return;
	}
	let perms = state.permissions.get_untracked();
	let mut problem = None;

	// Start the foreground / background service whenever collecting is active,
	// decoupled from Location so watches (and health/BLE-only users) still keep
	// collecting in the background using the appropriate service type.
	let types = desired_background_types(perms.location == Grant::Granted);
	let needs_start =
		RUN.with(|run| !run.background.get() || run.background_types.get() != types.bits());
	if needs_start {
		match start_background(types).await {
			Ok(()) => {
				RUN.with(|run| {
					run.background.set(true);
					run.background_types.set(types.bits());
				});
			}
			Err(Error::Unavailable) => {}
			Err(_) if IOS => {}
			Err(error) => {
				problem = Some(format!(
					"whelmo can't keep collecting in the background on this device: {error}"
				));
			}
		}
	}

	#[cfg(feature = "watch")]
	start_wearable_if_ready(state).await;

	match perms.location {
		Grant::Granted => {}
		Grant::Unavailable => {
			state.collector.set(problem);
			return;
		}
		// Not asked the system yet; the next pass knows.
		Grant::Unknown => return,
		Grant::Needed => {
			stop_location().await;
			if !WATCH && problem.is_none() {
				problem = Some(
					"Allow location to record where this phone goes in the background.".to_owned(),
				);
			}
			state.collector.set(problem);
			return;
		}
	}

	let background = background_wanted(state);
	if RUN.with(|run| run.location.get() && run.location_background.get() != background) {
		// Started before the background service or the "Always" grant;
		// start again so updates continue in the background.
		stop_location().await;
	}
	if !RUN.with(|run| run.location.get()) {
		match start_location_for(state, background).await {
			// Busy means updates are already running from an earlier start.
			Ok(started) => {
				let generation = RUN.with(|run| {
					run.location.set(true);
					run.location_background.set(started);
					run.generation.set(run.generation.get().wrapping_add(1));
					run.generation.get()
				});
				spawn(location_loop(state.clone(), generation));
			}
			Err(error) => problem = Some(format!("Location updates could not start: {error}")),
		}
	}
	if IOS && problem.is_none() && !RUN.with(|run| run.location_background.get()) {
		problem = Some(
			"Allow location all the time to keep collecting while whelmo is in the background. \
			 Until then this iPhone collects only while whelmo is open."
				.to_owned(),
		);
	}
	state.collector.set(problem);
}

fn desired_background_types(location_granted: bool) -> background::ForegroundServiceTypes {
	if WATCH {
		background::ForegroundServiceTypes::HEALTH
	} else if location_granted {
		background::ForegroundServiceTypes::LOCATION
	} else {
		background::ForegroundServiceTypes::DATA_SYNC
	}
}

/// Whether location updates should continue in the background. Android
/// needs the background service running. iOS needs the "Always" grant, which
/// nothing can read without a prompt, so an unknown grant is tried and the
/// start reveals it.
fn background_wanted(state: &State) -> bool {
	if IOS {
		state.permissions.get_untracked().always != Grant::Needed
	} else {
		RUN.with(|run| {
			run.background.get()
				&& run.background_types.get() == background::ForegroundServiceTypes::LOCATION.bits()
		})
	}
}

/// Start location updates, in the background when `background`. Returns
/// whether they continue in the background. On iOS a refused background
/// start means the owner allowed location only while Quant is in use: that
/// is recorded, and updates start for the foreground instead.
async fn start_location_for(state: &State, background: bool) -> Result<bool, Error> {
	match start_location(background).await {
		Ok(()) | Err(Error::Busy) => {
			if IOS && background {
				note_always(state, Grant::Granted);
			}
			Ok(background)
		}
		Err(Error::PermissionDenied) if IOS && background => {
			note_always(state, Grant::Needed);
			match start_location(false).await {
				Ok(()) | Err(Error::Busy) => Ok(false),
				Err(error) => Err(error),
			}
		}
		Err(error) => Err(error),
	}
}

fn note_always(state: &State, grant: Grant) {
	let mut permissions = state.permissions.get_untracked();
	if permissions.always != grant {
		permissions.always = grant;
		state.permissions.set(permissions);
	}
}

async fn start_background(types: background::ForegroundServiceTypes) -> Result<(), Error> {
	let body = if WATCH {
		"Wrist sensors and health readings go to your vault."
	} else {
		"Health, location, app usage and battery readings go to your vault."
	};
	let options = background::Options::new(
		"whelmo is collecting",
		body,
		types,
		u32::try_from(TICK_SECONDS).unwrap_or(background::DEFAULT_WAKE_INTERVAL),
	)?;
	Background::new()?.start(&options).await
}

async fn start_location(background: bool) -> Result<(), Error> {
	let options = location::UpdateOptions::new(location::UpdateAccuracy::Balanced)
		.with_interval_ms(LOCATION_INTERVAL_MS)?
		.with_distance_filter_m(LOCATION_DISTANCE_M)?
		.with_background(background)
		// iOS only. A paused update never resumes while the app is in the
		// background, so standing still would end collection until Quant is
		// opened. The blue indicator shows the owner Quant is collecting, as
		// Android's notification does.
		.with_pauses_automatically(false)
		.with_show_background_indicator(true);
	Location::new()?.start_updates(options).await
}

async fn stop(state: &State) {
	#[cfg(not(feature = "watch"))]
	let _ = state;
	stop_location().await;
	#[cfg(feature = "watch")]
	stop_wearable(state).await;
	if RUN.with(|run| run.ble.replace(false)) {
		let ids = RUN.with(|run| std::mem::take(&mut *run.ble_connected.borrow_mut()));
		if let Ok(plugin) = Ble::new() {
			for id in ids {
				let _ = plugin.disconnect(&id).await;
			}
		}
	}
	if RUN.with(|run| run.background.replace(false)) {
		RUN.with(|run| run.background_types.set(0));
		if let Ok(plugin) = Background::new() {
			let _ = plugin.stop().await;
		}
	}
}

#[cfg(feature = "watch")]
async fn stop_wearable(state: &State) {
	if RUN.with(|run| run.live_workout.replace(false)) {
		state.live_workout.set(false);
		if let Ok(plugin) = Wearable::new() {
			let _ = plugin.stop_live().await;
		}
	}
	if RUN.with(|run| run.wearable.replace(false))
		&& let Ok(plugin) = Wearable::new()
	{
		let _ = plugin.stop_passive().await;
	}
}

async fn stop_location() {
	let location = RUN.with(|run| {
		run.generation.set(run.generation.get().wrapping_add(1));
		run.location_background.set(false);
		run.location.replace(false)
	});
	if location && let Ok(plugin) = Location::new() {
		// The waiting loop is answered with what is buffered, then ends.
		let _ = plugin.stop_updates().await;
	}
}

/// Hand every batch of fixes to the service until updates stop.
async fn location_loop(state: State, generation: u32) {
	let current = || RUN.with(|run| run.generation.get()) == generation;
	let Ok(client) = Client::new(location::NAME) else {
		return;
	};
	while current() {
		let reply = match client.call(location::NEXT_UPDATES, &[]) {
			Ok(call) => call.await,
			Err(error) => Err(error),
		};
		match reply {
			Ok(bytes) => {
				// `None` is the stream's end. Anything else goes to the
				// service unread, including a reply it will refuse: the
				// service is what shows the owner why.
				if matches!(location::decode_updates(&bytes), Ok(None)) {
					break;
				}
				hand_over(&state, &Reading::Location(&bytes)).await;
			}
			// A loop from an earlier start is still waiting; it ends first.
			Err(Error::Busy) => {
				if sleep(Duration::from_secs(2)).await.is_err() {
					break;
				}
			}
			Err(error) => {
				if current() {
					state
						.collector
						.set(Some(format!("Location updates stopped: {error}")));
				}
				if sleep(RETRY).await.is_err() {
					break;
				}
			}
		}
	}
	if current() {
		// Updates ended on their own, as when the owner takes the permission
		// away. The next pass starts them again if it can.
		RUN.with(|run| run.location.set(false));
	}
}

/// Read the next stretch of app usage, unless a read is already under way.
fn read_usage(state: &State) {
	if state.permissions.get_untracked().usage != Grant::Granted
		|| RUN.with(|run| run.usage.replace(true))
	{
		return;
	}
	let state = state.clone();
	spawn(async move {
		if let Err(error) = usage(&state).await {
			state
				.collector
				.set(Some(format!("App usage could not be read: {error}")));
		}
		RUN.with(|run| run.usage.set(false));
		#[cfg(phone_rollout)]
		super::readiness::mobile::discover(&state);
	});
}

async fn usage(state: &State) -> Result<(), Error> {
	let reply = bridge::send(&Command::UsagePlan).await;
	let Some(ReplyData::UsageRange { since_ms, until_ms }) = reply.data else {
		return Ok(());
	};
	let client = Client::new(app_usage::NAME)?;
	let range = app_usage::UsageRange::new(since_ms, until_ms)?;
	let sessions = match client.call(app_usage::SESSIONS, &range.encode())?.await {
		Ok(bytes) => bytes.to_vec(),
		// iOS gives third-party apps no per-app usage; its lock and unlock
		// events still arrive below.
		Err(Error::Unavailable) => NO_SESSIONS.to_vec(),
		Err(error) => return Err(error),
	};
	// The system caps one reply, so a busy stretch arrives in pages. Each
	// page starts at the last event of the one before; the spool stores a
	// repeated event once.
	let mut pages = Vec::new();
	let mut from = since_ms;
	let mut reached = until_ms;
	while from <= until_ms {
		let mut payload = app_usage::UsageRange::new(from, until_ms)?
			.encode()
			.to_vec();
		payload.extend_from_slice(&app_usage::MAX_EVENTS.to_le_bytes());
		let bytes = client.call(app_usage::EVENTS, &payload)?.await?;
		let events = app_usage::decode_events(&bytes)?;
		let full = u32::try_from(events.len()).is_ok_and(|count| count >= app_usage::MAX_EVENTS);
		let last = events.last().map(|event| event.timestamp_ms);
		pages.push(bytes);
		let Some(last) = last.filter(|_| full) else {
			break;
		};
		if pages.len() == MAX_EVENT_PAGES {
			// More remains than one reading carries; the next read starts
			// where this one stopped.
			reached = last;
			break;
		}
		from = if last > from { last } else { from + 1 };
	}
	let reading = Reading::Usage {
		until_ms: reached,
		sessions: &sessions,
		events: pages.iter().map(|page| &page[..]).collect(),
	};
	hand_over(state, &reading).await;
	Ok(())
}

/// Report battery and thermal state now, then whenever either changes.
async fn power(state: State) {
	let battery = Battery::new().ok();
	let thermal = Thermal::new().ok();
	if let Some(plugin) = battery
		&& let Ok(snapshot) = plugin.snapshot().await
	{
		RUN.with(|run| run.battery.set(Some(snapshot)));
	}
	if let Some(plugin) = thermal
		&& let Ok(snapshot) = plugin.snapshot().await
	{
		RUN.with(|run| run.thermal.set(Some(snapshot)));
	}
	report_power(&state).await;
	if let Some(plugin) = battery {
		spawn(battery_loop(state.clone(), plugin));
	}
	if let Some(plugin) = thermal {
		spawn(thermal_loop(state, plugin));
	}
}

async fn battery_loop(state: State, plugin: Battery) {
	loop {
		let next = match RUN.with(|run| run.battery.get()) {
			Some(last) => plugin.wait_for_change(last).await,
			None => plugin.snapshot().await,
		};
		if let Ok(snapshot) = next {
			RUN.with(|run| run.battery.set(Some(snapshot)));
			report_power(&state).await;
		} else {
			// A platform that can't wait for a change is read now and then.
			// The last reading stays in place meanwhile, so the other
			// loop's reports never show this half as missing.
			if sleep(POWER_POLL).await.is_err() {
				return;
			}
			if let Ok(snapshot) = plugin.snapshot().await
				&& RUN.with(|run| run.battery.replace(Some(snapshot))) != Some(snapshot)
			{
				report_power(&state).await;
			}
		}
	}
}

async fn thermal_loop(state: State, plugin: Thermal) {
	loop {
		let next = match RUN.with(|run| run.thermal.get()) {
			Some(last) => plugin.wait_for_change(last).await,
			None => plugin.snapshot().await,
		};
		if let Ok(snapshot) = next {
			RUN.with(|run| run.thermal.set(Some(snapshot)));
			report_power(&state).await;
		} else {
			// A platform that can't wait for a change is read now and then.
			// The last reading stays in place meanwhile, so the other
			// loop's reports never show this half as missing.
			if sleep(POWER_POLL).await.is_err() {
				return;
			}
			if let Ok(snapshot) = plugin.snapshot().await
				&& RUN.with(|run| run.thermal.replace(Some(snapshot))) != Some(snapshot)
			{
				report_power(&state).await;
			}
		}
	}
}

/// The service wants the latest of both readings each time either changes.
async fn report_power(state: &State) {
	let battery = RUN
		.with(|run| run.battery.get())
		.map(battery::Snapshot::encode);
	let thermal = RUN
		.with(|run| run.thermal.get())
		.map(thermal::Snapshot::encode);
	if battery.is_none() && thermal.is_none() {
		return;
	}
	let reading = Reading::Power {
		battery: battery.as_deref(),
		thermal: thermal.as_deref(),
	};
	hand_over(state, &reading).await;
}

async fn hand_over(state: &State, reading: &Reading<'_>) {
	let Some(frame) = reading.encode() else {
		state.collector.set(Some(
			"A reading was too large to hand to the service".to_owned(),
		));
		return;
	};
	#[cfg(phone_rollout)]
	let _handoff = state.recovery.handoff();
	let reply = bridge::reading(&frame).await;
	if !reply.ok {
		state.collector.set(reply.error);
	}
	// On a watch whose vault is currently out of reach, ferry readings to the
	// paired phone over `watch-sync` as a companion fallback. Deterministic
	// BLAKE3 record IDs and series content hashes deduplicate cleanly when the
	// watch later reaches the vault directly.
	#[cfg(feature = "watch")]
	if !matches!(reading, Reading::WatchSync(_)) {
		ferry_when_out_of_reach(state, &frame).await;
	}
}

/// Send a reading to the paired phone while the vault can't be reached.
#[cfg(feature = "watch")]
async fn ferry_when_out_of_reach(state: &State, frame: &[u8]) {
	if state
		.snapshot
		.with_untracked(|s| matches!(s.link, Link::Unreachable { .. } | Link::Unpaired))
	{
		ferry_reading_to_phone(state, frame).await;
	}
}

/// Start on-watch passive wrist biometric monitoring when permitted (or when
/// watchOS `HealthKit` keeps read authorization status `Unknown`).
#[cfg(feature = "watch")]
async fn start_wearable_if_ready(state: &State) {
	let grant = state.permissions.get_untracked().wearable;
	if !matches!(grant, Grant::Granted | Grant::Unknown) {
		return;
	}
	if RUN.with(|run| run.wearable.get()) {
		return;
	}
	let Ok(plugin) = Wearable::new() else {
		return;
	};
	let Ok(caps) = plugin.capabilities().await else {
		return;
	};
	if caps.sensors.is_empty() {
		return;
	}
	if plugin.start_passive(caps.sensors).await.is_ok() {
		RUN.with(|run| run.wearable.set(true));
		ensure_wearable_loop(state);
	}
}

/// Start or stop a live continuous wrist-sensor / workout session on a watch.
#[cfg(feature = "watch")]
async fn toggle_live_workout(state: &State) {
	let Ok(plugin) = Wearable::new() else {
		state.problem.set(Some(
			"Wrist sensors are not available on this device".to_owned(),
		));
		return;
	};
	if RUN.with(|run| run.live_workout.get()) {
		match plugin.stop_live().await {
			Ok(()) => {
				RUN.with(|run| run.live_workout.set(false));
				state.live_workout.set(false);
			}
			Err(error) => {
				state.problem.set(Some(format!(
					"Could not stop live workout session: {error}"
				)));
			}
		}
		return;
	}
	let caps = match plugin.capabilities().await {
		Ok(caps) => caps,
		Err(error) => {
			state
				.problem
				.set(Some(format!("Could not inspect watch sensors: {error}")));
			return;
		}
	};
	if caps.sensors.is_empty() {
		state.problem.set(Some(
			"No live wrist sensors are supported on this watch".to_owned(),
		));
		return;
	}
	// Passive monitoring already counts steps and the like, workout or not.
	let sensors = if RUN.with(|run| run.wearable.get()) {
		without_amounts(caps.sensors)
	} else {
		caps.sensors
	};
	let options = wearable::LiveOptions {
		sensors,
		interval_ms: 1_000,
		workout_activity: 0,
	};
	match plugin.start_live(options).await {
		Ok(()) => {
			RUN.with(|run| run.live_workout.set(true));
			state.live_workout.set(true);
			ensure_wearable_loop(state);
		}
		Err(error) => {
			state.problem.set(Some(format!(
				"Could not start live workout session: {error}"
			)));
		}
	}
}

/// The sensors whose readings don't add up over time, or all of them when
/// there are no such ones to follow.
#[cfg(feature = "watch")]
fn without_amounts(sensors: wearable::SensorMask) -> wearable::SensorMask {
	let amounts = wearable::SensorMask::STEPS
		.union(wearable::SensorMask::FLOORS)
		.union(wearable::SensorMask::CALORIES)
		.union(wearable::SensorMask::DISTANCE);
	match wearable::SensorMask::from_bits(sensors.bits() & !amounts.bits()) {
		Ok(rest) if !rest.is_empty() => rest,
		_ => sensors,
	}
}

#[cfg(feature = "watch")]
fn ensure_wearable_loop(state: &State) {
	if !RUN.with(|run| run.wearable_loop_running.replace(true)) {
		spawn(wearable_loop(state.clone()));
	}
}

#[cfg(feature = "watch")]
async fn wearable_loop(state: State) {
	let Ok(client) = Client::new(wearable::NAME) else {
		RUN.with(|run| run.wearable_loop_running.set(false));
		return;
	};
	while RUN.with(|run| run.wearable.get() || run.live_workout.get()) {
		let reply = match client.call(wearable::NEXT_BATCH, &[]) {
			Ok(call) => call.await,
			Err(error) => Err(error),
		};
		match reply {
			Ok(bytes) => {
				if !bytes.is_empty() {
					hand_over(&state, &Reading::Wearable(&bytes)).await;
				}
			}
			Err(Error::Unavailable) => {
				RUN.with(|run| {
					run.wearable.set(false);
					run.live_workout.set(false);
				});
				state.live_workout.set(false);
				break;
			}
			Err(_) => {
				if sleep(RETRY).await.is_err() {
					break;
				}
			}
		}
	}
	RUN.with(|run| run.wearable_loop_running.set(false));
}

/// Read `HealthKit` / Health Connect / `HarmonyOS` Health: what is new, and
/// what was recorded before this app was allowed to look.
fn read_health(state: &State) {
	// Allow both Granted and Unknown (HealthKit hides read authorization
	// across restarts; Health Connect explicitly returns Needed when denied).
	let grant = state.permissions.get_untracked().health;
	if !matches!(grant, Grant::Granted | Grant::Unknown) || RUN.with(|run| run.health.replace(true))
	{
		return;
	}
	let state = state.clone();
	spawn(async move {
		if let Err(error) = health_sync_once(&state).await {
			report_health(&state, error);
		}
		RUN.with(|run| run.health.set(false));
		#[cfg(phone_rollout)]
		super::readiness::mobile::discover(&state);
	});
}

fn report_health(state: &State, error: Error) {
	if !matches!(error, Error::Unavailable | Error::PermissionDenied) {
		state
			.collector
			.set(Some(format!("Health store sync paused: {error}")));
	}
}

/// The health data this app may read.
#[derive(Clone, Copy)]
struct HealthAccess {
	types: health::DataTypes,
	/// Whether data of any age is shown. Health Connect stops 30 days before
	/// access was given unless past data is allowed too.
	#[cfg_attr(
		feature = "watch",
		expect(dead_code, reason = "watches read no history")
	)]
	full: bool,
}

async fn health_access(plugin: Health) -> Result<HealthAccess, Error> {
	let grants = plugin.granted_permissions().await?;
	if grants.exact {
		return Ok(HealthAccess {
			types: grants.read,
			full: grants.history,
		});
	}
	// `HealthKit` never says what it refuses; those reads come back empty.
	Ok(HealthAccess {
		types: plugin.features().await?.types,
		full: true,
	})
}

/// Follow what changed in the health store since last time, then carry on
/// with what was there before.
async fn health_sync_once(state: &State) -> Result<(), Error> {
	let plugin = Health::new()?;
	let access = health_access(plugin).await?;
	if access.types.is_empty() {
		return Ok(());
	}
	let client = Client::new(health::NAME)?;
	follow_health(state, plugin, &client, access.types).await?;
	RUN.with(|run| run.health_access.set(Some(access)));
	listen_for_health(state);
	// A watch keeps only a few days, and its phone reads the same store.
	#[cfg(not(feature = "watch"))]
	import_health(state);
	Ok(())
}

/// Read the health store as soon as something is written to it, rather than
/// at the next regular read. iOS wakes the app in the background for this.
fn listen_for_health(state: &State) {
	if RUN.with(|run| run.listening.replace(true)) {
		return;
	}
	let state = state.clone();
	spawn(async move {
		// It ends where the store announces nothing, and is not tried again.
		let _ = read_announced_health(&state).await;
	});
}

async fn read_announced_health(state: &State) -> Result<(), Error> {
	const MOMENT: Duration = Duration::from_secs(1);
	let client = Client::new(health::NAME)?;
	while let Some(access) = RUN.with(|run| run.health_access.get()) {
		let request = health::types_request(access.types, 0)?;
		match client.call(HEALTH_WAIT, &request)?.await {
			Ok(_) => {}
			Err(error @ (Error::Unavailable | Error::PermissionDenied)) => return Err(error),
			Err(_) => {
				sleep(RETRY).await?;
				continue;
			}
		}
		// A read already under way may have passed what was just written.
		while RUN.with(|run| run.health.get()) {
			sleep(MOMENT).await?;
		}
		read_health(state);
		while RUN.with(|run| run.health.get()) {
			sleep(MOMENT).await?;
		}
		bridge::send(&Command::Tick).await;
		for _ in 0..HEALTH_DELIVERY_SECONDS {
			let delivering = state
				.snapshot
				.with_untracked(|s| s.link == Link::Ready && s.waiting > 0);
			if !delivering {
				break;
			}
			sleep(MOMENT).await?;
		}
	}
	Ok(())
}

/// Read what the health store recorded since last time.
async fn follow_health(
	state: &State,
	plugin: Health,
	client: &Client,
	types: health::DataTypes,
) -> Result<(), Error> {
	let Some(ReplyData::HealthPlan {
		since_ms,
		now_ms,
		token,
		types: followed,
	}) = bridge::send(&Command::HealthPlan).await.data
	else {
		return Ok(());
	};
	let wanted: Vec<_> = types.iter().collect();
	let changed = followed != types.bits();
	// A new token is taken before anything is read, so whatever is written
	// meanwhile shows up in its changes.
	let mut fresh = if token.is_none() || changed {
		plugin.changes_token(&wanted).await.ok()
	} else {
		None
	};
	let mut up_to_date = false;
	if let Some(token) = token {
		up_to_date = match read_health_changes(state, client, token).await {
			// The old token names a type that is no longer allowed.
			Err(Error::Native | Error::PermissionDenied) if changed => false,
			outcome => outcome?,
		};
		if up_to_date && (!changed || fresh.is_none()) {
			return Ok(());
		}
	}
	if !up_to_date {
		if fresh.is_none() {
			fresh = plugin.changes_token(&wanted).await.ok();
		}
		let followed = health::DataTypes::from_bits(followed).unwrap_or_default();
		let missed: Vec<_> = types
			.iter()
			.filter(|kind| followed.contains(*kind))
			.collect();
		catch_up_health(state, client, &missed, since_ms, now_ms).await?;
	}
	bridge::send(&Command::FollowHealth {
		token: fresh.map(|token| token.as_str().to_owned()),
		types: types.bits(),
		now_ms,
	})
	.await;
	Ok(())
}

/// Hand over every change since `token`. The service keeps each next token
/// with the changes it came with. Answers whether the token still worked.
async fn read_health_changes(state: &State, client: &Client, token: String) -> Result<bool, Error> {
	let mut current = health::ChangesToken::new(token);
	loop {
		let request = health::changes_request(&current)?;
		let bytes = client.call(health::CHANGES, &request)?.await?;
		let changes = health::Changes::decode(&bytes)?;
		hand_over_health(state, true, &bytes).await?;
		if changes.token_expired {
			return Ok(false);
		}
		match changes.next_token {
			Some(next) if changes.has_more && next != current => current = next,
			_ => return Ok(true),
		}
	}
}

/// Read the time a lost token leaves uncovered, a day at a time so that an
/// interruption costs one day at most.
async fn catch_up_health(
	state: &State,
	client: &Client,
	types: &[health::DataType],
	since_ms: i64,
	now_ms: i64,
) -> Result<(), Error> {
	const DAY_MS: i64 = 24 * 60 * 60 * 1000;
	let mut since_ms = since_ms;
	while since_ms < now_ms && !types.is_empty() {
		let until_ms = now_ms.min(since_ms + DAY_MS);
		for data_type in types {
			read_health_stretch(state, client, *data_type, since_ms, until_ms).await?;
		}
		bridge::send(&Command::AdvanceHealthUntil { until_ms }).await;
		since_ms = until_ms;
	}
	Ok(())
}

/// Read what the health store held before this app was allowed to look,
/// newest first, until nothing is left. It runs beside the periodic reads
/// and carries on from the same place after an interruption.
#[cfg(not(feature = "watch"))]
fn import_health(state: &State) {
	if RUN.with(|run| run.importing.replace(true)) {
		return;
	}
	let state = state.clone();
	spawn(async move {
		if let Err(error) = import_health_history(&state).await {
			report_health(&state, error);
		}
		RUN.with(|run| run.importing.set(false));
	});
}

#[cfg(not(feature = "watch"))]
async fn import_health_history(state: &State) -> Result<(), Error> {
	let client = Client::new(health::NAME)?;
	while let Some(access) = RUN.with(|run| run.health_access.get()) {
		let plan = Command::HealthHistoryPlan {
			types: access.types.bits(),
			full: access.full,
		};
		match bridge::send(&plan).await.data {
			Some(ReplyData::HealthHistory {
				data_type,
				since_ms,
				until_ms,
			}) => {
				let kind = health::DataType::from_code(data_type)?;
				let samples = read_health_stretch(state, &client, kind, since_ms, until_ms).await?;
				bridge::send(&Command::HealthHistoryRead {
					data_type,
					since_ms,
					samples,
				})
				.await;
			}
			Some(ReplyData::HealthHistoryLater) => {
				let ready = state.snapshot.with_untracked(|s| s.link == Link::Ready);
				sleep(if ready { DELIVERY_PAUSE } else { RETRY }).await?;
			}
			_ => return Ok(()),
		}
		// Deliver as it goes, rather than letting years of data pile up.
		bridge::send(&Command::Tick).await;
	}
	Ok(())
}

/// Hand over every sample of one type that starts in `since_ms..until_ms`,
/// and count them. An error means the whole stretch has to be read again.
async fn read_health_stretch(
	state: &State,
	client: &Client,
	data_type: health::DataType,
	since_ms: i64,
	until_ms: i64,
) -> Result<u64, Error> {
	let mut samples = 0;
	let mut page_size = HEALTH_PAGE;
	let mut token: Option<String> = None;
	loop {
		let request =
			health::read_request(data_type, since_ms, until_ms, page_size, token.as_deref())?;
		let bytes = match client.call(health::READ, &request)?.await {
			// One heart rate record can hold thousands of measurements.
			Err(Error::TooLarge) if page_size > 1 => {
				page_size /= 2;
				continue;
			}
			reply => reply?,
		};
		let page = health::Page::decode(&bytes)?;
		if !page.samples.is_empty() {
			hand_over_health(state, false, &bytes).await?;
			samples += page.samples.len() as u64;
		}
		match page.next_page_token {
			None => return Ok(samples),
			// The same page again would never end.
			Some(next) if token.as_ref() == Some(&next) => return Err(Error::Native),
			next => token = next,
		}
	}
}

/// Hand over a health reading and make sure it was kept: the store is moved
/// through once, so a part that was not kept has to be read again. The
/// service shows why on the source's row.
async fn hand_over_health(state: &State, is_changes: bool, payload: &[u8]) -> Result<(), Error> {
	let reading = Reading::Health {
		is_changes,
		payload,
	};
	let frame = reading.encode().ok_or(Error::TooLarge)?;
	let kept = bridge::reading(&frame).await.ok;
	#[cfg(feature = "watch")]
	ferry_when_out_of_reach(state, &frame).await;
	#[cfg(not(feature = "watch"))]
	let _ = state;
	if kept {
		Ok(())
	} else {
		Err(Error::Unavailable)
	}
}

/// Take a single bounded pedometer reading when the step counter is available.
fn read_pedometer(state: &State) {
	let state = state.clone();
	spawn(async move {
		let Ok(plugin) = Pedometer::new() else {
			return;
		};
		if !matches!(plugin.available().await, Ok(true)) {
			return;
		}
		if matches!(
			plugin.permission().await,
			Ok(pedometer::Permission::Denied | pedometer::Permission::Restricted)
		) {
			return;
		}
		let Ok(client) = Client::new(pedometer::NAME) else {
			return;
		};
		let timeout_ms: u32 = 5_000;
		if let Ok(call) = client.call(pedometer::NEXT, &timeout_ms.to_le_bytes())
			&& let Ok(bytes) = call.await
		{
			hand_over(&state, &Reading::Pedometer(&bytes)).await;
		}
	});
}

/// Listen for companion messages, durable transfers, and peer reachability
/// changes over `watch-sync`.
async fn watch_sync_loop(state: State) {
	let Ok(plugin) = WatchSync::new() else {
		return;
	};
	let Ok(status) = plugin.status().await else {
		return;
	};
	if !status.supported {
		return;
	}
	report_watch_status(&status).await;
	spawn(watch_status_loop(plugin, status));
	loop {
		match plugin.next_incoming().await {
			Ok(envelope) => {
				if !envelope.payload.is_empty() {
					hand_over(&state, &Reading::WatchSync(&envelope.payload)).await;
				}
				if !envelope.id.is_empty() {
					let _ = plugin.ack(&envelope.id).await;
				}
			}
			Err(Error::Unavailable) => return,
			Err(_) => {
				if sleep(RETRY).await.is_err() {
					return;
				}
			}
		}
	}
}

async fn watch_status_loop(plugin: WatchSync, mut last: SyncStatus) {
	loop {
		match plugin.watch_status(&last).await {
			Ok(next) => {
				report_watch_status(&next).await;
				last = next;
			}
			Err(Error::Unavailable) => return,
			Err(_) => {
				if sleep(RETRY).await.is_err() {
					return;
				}
				if let Ok(next) = plugin.status().await
					&& next != last
				{
					report_watch_status(&next).await;
					last = next;
				}
			}
		}
	}
}

async fn report_watch_status(status: &SyncStatus) {
	let _ = bridge::send(&Command::WatchPeerStatus {
		connected: status.paired && status.reachable,
		name: status.peer_name.clone(),
	})
	.await;
}

/// Push the phone's saved vault pairing link to the paired watch over
/// `watch-sync`.
async fn push_pair_link_to_watch(state: &State) {
	let reply = bridge::send(&Command::ExportPairLink).await;
	let Some(ReplyData::PairLink { link }) = reply.data else {
		state.problem.set(
			reply
				.error
				.or_else(|| Some("Connect this phone to your vault first".to_owned())),
		);
		return;
	};
	let Ok(plugin) = WatchSync::new() else {
		state.problem.set(Some(
			"Watch companion sync is not available on this device".to_owned(),
		));
		return;
	};
	let payload = pair_link_payload(&link);
	if let Err(error) = plugin
		.queue_transfer("quant-pair-link", TOPIC_PAIR_LINK, payload.as_bytes())
		.await
	{
		state.problem.set(Some(format!(
			"Could not send pairing link to watch: {error}"
		)));
	}
}

/// The `pair_link` message the watch reads.
fn pair_link_payload(link: &str) -> String {
	format!("{{\"kind\":\"pair_link\",\"link\":{}}}", json_string(link))
}

/// `value` as a JSON string literal, without building a `serde_json::Value`.
fn json_string(value: &str) -> String {
	serde_json::to_string(value).unwrap_or_default()
}

#[cfg(feature = "watch")]
async fn ferry_reading_to_phone(state: &State, frame: &[u8]) {
	let Ok(plugin) = WatchSync::new() else {
		return;
	};
	let device_id = state.snapshot.with_untracked(|s| s.device_id.clone());
	let watch_name = if cfg!(feature = "watchos") {
		"Apple Watch"
	} else if cfg!(feature = "harmonyos-watch") {
		"Huawei Watch"
	} else {
		"Wear OS watch"
	};
	let payload = format!(
		"{{\"kind\":\"reading_frame\",\"device_id\":{},\"watch_name\":\"{watch_name}\",\"\
		 frame_b64\":\"{}\"}}",
		device_id
			.as_deref()
			.map_or_else(|| "null".to_owned(), json_string),
		STANDARD.encode(frame),
	);
	if plugin
		.send_message(TOPIC_READING_FRAME, payload.as_bytes())
		.await
		.is_err()
	{
		let seq = RUN.with(|run| {
			let next = run.ferry_seq.get().wrapping_add(1);
			run.ferry_seq.set(next);
			next
		});
		let transfer_id = format!("quant-reading-{seq}");
		let _ = plugin
			.queue_transfer(&transfer_id, TOPIC_READING_FRAME, payload.as_bytes())
			.await;
	}
}

/// Scan for nearby BLE GATT wearable sensors (heart-rate straps, pulse
/// oximeters, thermometers, battery, running cadence, cycling power) and
/// subscribe to their standard characteristics.
async fn scan_and_subscribe_ble(state: &State) {
	let Ok(plugin) = Ble::new() else {
		state.problem.set(Some(
			"Bluetooth sensors are not available on this device".to_owned(),
		));
		return;
	};
	if let Ok(ble::BleAvailability::PoweredOff) = plugin.availability().await {
		state.problem.set(Some(
			"Turn on Bluetooth to scan for straps and sensors".to_owned(),
		));
		return;
	}
	let options = ble::ScanOptions {
		service_uuids: vec![
			gatt::SERVICE_HEART_RATE.to_owned(),
			gatt::SERVICE_PULSE_OXIMETER.to_owned(),
			gatt::SERVICE_HEALTH_THERMOMETER.to_owned(),
			gatt::SERVICE_RUNNING_SPEED_CADENCE.to_owned(),
			gatt::SERVICE_CYCLING_POWER.to_owned(),
		],
		timeout_ms: 5_000,
	};
	let devices = match plugin.scan(&options).await {
		Ok(devices) => devices,
		Err(error) => {
			state
				.problem
				.set(Some(format!("Bluetooth scan failed: {error}")));
			return;
		}
	};
	if devices.is_empty() {
		state.problem.set(Some(
			"No Bluetooth heart-rate straps or fitness sensors found nearby".to_owned(),
		));
		return;
	}
	let mut subscribed_devices = 0usize;
	for dev in devices {
		if plugin.connect(&dev.id).await.is_err() {
			continue;
		}
		let mut dev_subscribed = false;
		for (service, ch) in [
			(gatt::SERVICE_HEART_RATE, gatt::CHAR_HEART_RATE_MEASUREMENT),
			(gatt::SERVICE_PULSE_OXIMETER, gatt::CHAR_PLX_CONTINUOUS),
			(gatt::SERVICE_PULSE_OXIMETER, gatt::CHAR_PLX_SPOT_CHECK),
			(
				gatt::SERVICE_HEALTH_THERMOMETER,
				gatt::CHAR_TEMPERATURE_MEASUREMENT,
			),
			(gatt::SERVICE_BATTERY, gatt::CHAR_BATTERY_LEVEL),
			(
				gatt::SERVICE_RUNNING_SPEED_CADENCE,
				gatt::CHAR_RSC_MEASUREMENT,
			),
			(
				gatt::SERVICE_CYCLING_POWER,
				gatt::CHAR_CYCLING_POWER_MEASUREMENT,
			),
		] {
			if plugin
				.subscribe(&ble::Subscription {
					device_id: &dev.id,
					service_uuid: service,
					characteristic_uuid: ch,
				})
				.await
				.is_ok()
			{
				dev_subscribed = true;
			}
		}
		if dev_subscribed {
			subscribed_devices += 1;
			RUN.with(|run| {
				let mut connected = run.ble_connected.borrow_mut();
				if !connected.contains(&dev.id) {
					connected.push(dev.id.clone());
				}
			});
		} else {
			let _ = plugin.disconnect(&dev.id).await;
		}
	}
	if subscribed_devices == 0 {
		state.problem.set(Some(
			"Found Bluetooth devices, but none offered supported health sensors".to_owned(),
		));
		return;
	}
	if !RUN.with(|run| run.ble.replace(true)) {
		spawn(ble_loop(state.clone()));
	}
}

async fn ble_loop(state: State) {
	let Ok(client) = Client::new(ble::NAME) else {
		RUN.with(|run| run.ble.set(false));
		return;
	};
	while RUN.with(|run| run.ble.get()) {
		let reply = match client.call(ble::NEXT_NOTIFICATIONS, &[]) {
			Ok(call) => call.await,
			Err(error) => Err(error),
		};
		match reply {
			Ok(bytes) => {
				if !bytes.is_empty() {
					hand_over(&state, &Reading::Ble(&bytes)).await;
				}
			}
			Err(Error::Unavailable) => {
				RUN.with(|run| run.ble.set(false));
				return;
			}
			Err(_) => {
				if sleep(RETRY).await.is_err() {
					return;
				}
			}
		}
	}
}
