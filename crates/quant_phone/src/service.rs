//! The [`AppService`] the host polls on the guest's thread while the screen
//! runs. It routes the screen's calls to the worker and answers them as
//! results arrive.

use std::collections::HashMap;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::thread::JoinHandle;

use leptoskit_bridge::Bridge;
use leptoskit_bridge::Bytes;
use leptoskit_bridge::CallId;
use leptoskit_bridge::Error;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::PluginId;
use leptoskit_bridge::Request as Call;
use leptoskit_bridge_ffi::app::AppService;
use leptoskit_bridge_ffi::app::ServiceClose;
use leptoskit_bridge_ffi::app::ServiceWakeReason;
use leptoskit_bridge_ffi::app::ServiceWork;
use leptoskit_native::HeadlessBackend;
use leptoskit_wasm::WasmHost;
use quant_model::phone;
use quant_model::phone::Command;
use quant_model::phone::Reading;
use quant_model::phone::Reply;
use quant_model::phone::Snapshot;
use tokio::sync::mpsc::UnboundedSender;

use crate::worker;
use crate::worker::Config;
use crate::worker::Job;
use crate::worker::Request;
use crate::worker::Shared;

/// Register the screen's capability and start the worker.
pub fn start(
	host: &mut WasmHost<HeadlessBackend>,
	config: Config,
	shared: Shared,
) -> Result<Box<dyn AppService>, Error> {
	let methods = [
		MethodId(phone::WATCH),
		MethodId(phone::COMMAND),
		MethodId(phone::READING),
	];
	let bridge = host.plugins();
	let plugin = bridge.register(phone::SERVICE, methods)?;
	for method in methods {
		bridge.grant(plugin, method, true)?;
	}
	let shared = Arc::new(shared);
	let (jobs, thread) = worker::spawn(config, Arc::clone(&shared)).map_err(|_| Error::Native)?;
	Ok(Box::new(Service {
		shared,
		jobs,
		thread,
		plugin,
		watchers: Vec::new(),
		commands: HashMap::new(),
		next_ticket: 0,
		snapshot: Snapshot::default(),
		woken: false,
	}))
}

struct Service {
	shared: Arc<Shared>,
	jobs: UnboundedSender<Request>,
	thread: JoinHandle<()>,
	plugin: PluginId,
	/// Watch calls, with the version each has seen.
	watchers: Vec<(CallId, u64)>,
	/// Command calls waiting for the worker, by ticket.
	commands: HashMap<u64, CallId>,
	next_ticket: u64,
	snapshot: Snapshot,
	/// Whether the platform's background wake caused this poll.
	woken: bool,
}

impl Service {
	fn send(&self, job: Job, ticket: Option<u64>) -> Result<(), Error> {
		self.jobs
			.send(Request { job, ticket })
			.map_err(|_| Error::Native)
	}

	/// Take this capability's calls and cancellations; pass on the rest.
	/// Returns whether any call was answered on the spot.
	fn admit(&mut self, bridge: &mut Bridge, work: &mut ServiceWork) -> Result<bool, Error> {
		while let Some(call) = bridge.next_cancelled() {
			let before = self.watchers.len() + self.commands.len();
			self.watchers.retain(|(id, _)| *id != call);
			self.commands.retain(|_, id| *id != call);
			if before == self.watchers.len() + self.commands.len() {
				work.cancelled.push(call);
			}
		}
		let mut answered = false;
		while let Some(call) = bridge.next_request() {
			if call.plugin == self.plugin {
				answered |= self.call(bridge, &call)?;
			} else {
				work.requests.push(call);
			}
		}
		Ok(answered)
	}

	/// Route one call. Returns whether it was answered on the spot.
	fn call(&mut self, bridge: &mut Bridge, call: &Call) -> Result<bool, Error> {
		match call.method.0 {
			phone::WATCH => {
				let seen = call
					.payload
					.get(..8)
					.and_then(|b| b.try_into().ok())
					.map_or(0, u64::from_le_bytes);
				self.watchers.push((call.id, seen));
				Ok(false)
			}
			phone::COMMAND => {
				let Ok(command) = serde_json::from_slice::<Command>(&call.payload) else {
					bridge.complete(call.id, Err(Error::InvalidArgument))?;
					return Ok(true);
				};
				self.next_ticket += 1;
				if let Err(error) = self.send(Job::Command(command), Some(self.next_ticket)) {
					bridge.complete(call.id, Err(error))?;
					return Ok(true);
				}
				self.commands.insert(self.next_ticket, call.id);
				Ok(false)
			}
			phone::READING => {
				// The frame is checked here so a malformed one fails its
				// call; the plugin replies inside it are decoded by the
				// worker, off the guest's thread.
				if Reading::decode(&call.payload).is_none() {
					bridge.complete(call.id, Err(Error::InvalidArgument))?;
					return Ok(true);
				}
				match self.send(Job::Reading(call.payload.to_vec()), None) {
					Ok(()) => reply(bridge, call.id, &Reply::ok())?,
					Err(error) => bridge.complete(call.id, Err(error))?,
				}
				Ok(true)
			}
			_ => {
				bridge.complete(call.id, Err(Error::InvalidArgument))?;
				Ok(true)
			}
		}
	}

	/// A worker can exit after accepting a command. Its exit wakes this poll
	/// even when there is no snapshot change or command reply.
	fn answer_pending(&mut self, bridge: &mut Bridge) -> Result<bool, Error> {
		let replies = self.shared.take_replies();
		if self.jobs.is_closed() {
			let pending = !self.commands.is_empty() || !self.watchers.is_empty();
			for (_, call) in self.commands.drain() {
				bridge.complete(call, Err(Error::Native))?;
			}
			for (call, _) in self.watchers.drain(..) {
				bridge.complete(call, Err(Error::Native))?;
			}
			return Ok(pending);
		}
		let mut answered = false;
		for (ticket, answer) in replies {
			if let Some(call) = self.commands.remove(&ticket) {
				reply(bridge, call, &answer)?;
				answered = true;
			}
		}
		if let Some(snapshot) = self.shared.snapshot_since(self.snapshot.version) {
			self.snapshot = snapshot;
		}
		let version = self.snapshot.version;
		if !self.watchers.iter().any(|(_, seen)| *seen != version) {
			return Ok(answered);
		}
		let bytes = Bytes::from(serde_json::to_vec(&self.snapshot).map_err(|_| Error::Native)?);
		let (ready, waiting): (Vec<_>, Vec<_>) = self
			.watchers
			.drain(..)
			.partition(|(_, seen)| *seen != version);
		self.watchers = waiting;
		for (call, _) in ready {
			bridge.complete(call, Ok(bytes.clone()))?;
		}
		Ok(true)
	}
}

fn reply(bridge: &mut Bridge, call: CallId, reply: &Reply) -> Result<(), Error> {
	let bytes = serde_json::to_vec(reply).map_err(|_| Error::Native)?;
	bridge.complete(call, Ok(Bytes::from(bytes)))
}

impl AppService for Service {
	fn poll(
		&mut self,
		host: &mut WasmHost<HeadlessBackend>,
		context: &mut Context<'_>,
	) -> Result<ServiceWork, Error> {
		self.shared.set_waker(context.waker());
		if std::mem::take(&mut self.woken) {
			// The platform's background wake: deliver what is waiting, even
			// when the screen's own timer is not running.
			// No caller waits on a wake. A closed queue is handled below.
			let _ = self.send(Job::Wake, None);
		}
		let mut work = ServiceWork::default();
		// Waking runs the guest's tasks, which ask again at once (the next
		// watch). Take those calls now: left in the queue, they would reach
		// the platform's router, which does not know this capability.
		loop {
			let mut answered = self.admit(host.plugins(), &mut work)?;
			answered |= self.answer_pending(host.plugins())?;
			if !answered {
				break;
			}
			host.wake_plugins().map_err(|_| Error::Native)?;
		}
		Ok(work)
	}

	fn set_wake_reason(&mut self, reason: ServiceWakeReason) {
		self.woken |= reason == ServiceWakeReason::Background;
	}

	fn close(self: Box<Self>) -> ServiceClose {
		let Self {
			shared,
			jobs,
			thread,
			..
		} = *self;
		// The worker finishes the job it is on, which a delivery's deadline
		// bounds, and stops when it finds the channel closed.
		drop(jobs);
		let mut thread = Some(thread);
		Box::pin(std::future::poll_fn(move |context| {
			if !shared.stopped(context.waker()) {
				return Poll::Pending;
			}
			if let Some(thread) = thread.take() {
				let _ = thread.join();
			}
			Poll::Ready(Ok(()))
		}))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn enqueue_is_not_a_checkpoint_and_worker_exit_fails_outstanding_and_new_calls() {
		let mut bridge = Bridge::default();
		let methods = [
			MethodId(phone::COMMAND),
			MethodId(phone::READING),
			MethodId(phone::WATCH),
		];
		let plugin = bridge.register(phone::SERVICE, methods).unwrap();
		for method in methods {
			bridge.grant(plugin, method, true).unwrap();
		}
		// Hold the receiver ourselves so nothing can race the simulated exit.
		let (jobs, mut queue) = tokio::sync::mpsc::unbounded_channel();
		let mut service = Service {
			shared: Arc::new(Shared::default()),
			jobs,
			thread: std::thread::spawn(|| {}),
			plugin,
			watchers: Vec::new(),
			commands: HashMap::new(),
			next_ticket: 0,
			snapshot: Snapshot::default(),
			woken: false,
		};
		let reading = Bytes::from(Reading::Location(&[0; 8]).encode().unwrap());
		let checkpoint = Bytes::from_static(br#""persistence_checkpoint""#);
		let mut work = ServiceWork::default();
		let frame = bridge
			.submit(plugin, MethodId(phone::READING), reading.clone())
			.unwrap();
		let check = bridge
			.submit(plugin, MethodId(phone::COMMAND), checkpoint.clone())
			.unwrap();
		let watch = bridge
			.submit(plugin, MethodId(phone::WATCH), Bytes::new())
			.unwrap();
		assert!(service.admit(&mut bridge, &mut work).unwrap());
		let queued = bridge.take_result(frame).unwrap().unwrap().unwrap();
		assert_eq!(
			serde_json::from_slice::<Reply>(&queued).unwrap(),
			Reply::ok()
		);
		assert!(matches!(
			queue.try_recv().unwrap(),
			Request {
				job: Job::Reading(_),
				ticket: None
			}
		));
		assert!(matches!(
			queue.try_recv().unwrap(),
			Request {
				job: Job::Command(Command::PersistenceCheckpoint),
				ticket: Some(1)
			}
		));
		assert!(!service.answer_pending(&mut bridge).unwrap());
		assert!(bridge.take_result(check).unwrap().is_none());

		drop(queue);
		assert!(service.answer_pending(&mut bridge).unwrap());
		for id in [check, watch] {
			assert_eq!(bridge.take_result(id).unwrap(), Some(Err(Error::Native)));
		}
		assert!(!service.answer_pending(&mut bridge).unwrap());
		for (method, payload) in [(phone::COMMAND, checkpoint), (phone::READING, reading)] {
			let id = bridge.submit(plugin, MethodId(method), payload).unwrap();
			assert!(service.admit(&mut bridge, &mut work).unwrap());
			assert_eq!(bridge.take_result(id).unwrap(), Some(Err(Error::Native)));
		}
		assert!(service.commands.is_empty());
		service.thread.join().unwrap();
	}
}
