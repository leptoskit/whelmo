//! The compiled phone screen against a synthetic health store, all the way
//! to a vault.

use std::task::Context;
use std::task::Waker;

use leptoskit_bridge::Bytes;
use leptoskit_bridge::CallId;
use leptoskit_bridge::Error;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::PluginId;
use leptoskit_bridge_ffi::app::AppService;
use leptoskit_native::HeadlessBackend;
use leptoskit_plugin_health as health;
use leptoskit_plugin_health::DataType;
use leptoskit_plugin_health::DataTypes;
use leptoskit_wasm::WasmHost;

use super::health::DAY_MS;
use super::health::Steps;
use super::health::delivered;
use super::health::in_vault;
use super::health::paired;
use super::health::samples;
use super::*;

const ABSENT: [u8; 4] = [0xFF; 4];
/// The method the health plugin has in SDK releases after 0.5.1.
const WAIT_FOR_CHANGE: MethodId = MethodId(7);

#[tokio::test]
#[ignore = "requires the compiled phone guest at QUANT_PHONE_TEST_WASM"]
async fn the_phone_screen_brings_a_health_store_into_the_vault_exactly_once() {
	let wasm = std::fs::read(std::env::var_os("QUANT_PHONE_TEST_WASM").unwrap()).unwrap();
	let daemon = daemon().await;
	let (mut worker, key) = paired(&daemon).await;
	worker.stop();
	let data = worker.dir.path().join("data");

	let now_ms = Timestamp::now().as_millisecond();
	// A sample every four hours for 120 days, and one from long before.
	let mut steps: Steps = (1..=120 * 6)
		.map(|n| (now_ms - n * DAY_MS / 6, 10))
		.collect();
	steps.push((now_ms - 7 * 365 * DAY_MS, 3));
	let mut written = steps.len();
	let mut store = Store::new(steps);

	// Health Connect hides anything older than 30 days until past data is
	// allowed as well. One read fails on the way and is made up for.
	store.failing_read = Some(5);
	let mut phone = Phone::open(&wasm, &data, &key, store);
	phone
		.until(|phone| phone.store.failing_read.is_none() && phone.shows("Older data read back to"))
		.await;
	assert!(phone.shows("Older data read back to"));
	let mut phone = phone.reopen(&wasm).await;
	phone
		.until(|phone| phone.shows("Read from 30 days before"))
		.await;
	assert!(phone.shows("Read from 30 days before"));
	assert_eq!(phone.store.failing_read, None);
	let hidden = phone.store.reads.iter().map(|(_, since, _)| since).min();
	assert!(*hidden.unwrap() >= now_ms - 31 * DAY_MS);

	// New steps are followed.
	phone.store.write(Timestamp::now().as_millisecond(), 50);
	let changes = phone.store.changes_answered;
	let mut phone = phone.reopen(&wasm).await;
	let readings = phone.readings_shown();
	phone.store.reads.clear();
	phone
		.until(|phone| phone.store.changes_answered > changes && phone.readings_shown() > readings)
		.await;
	phone.settle().await;
	assert_eq!(phone.store.reads, []);

	// The token expires, so the time since is read instead.
	phone.store.write(Timestamp::now().as_millisecond(), 60);
	phone.store.expired = true;
	written += 2;
	let reads = phone.store.reads.len();
	let mut phone = phone.reopen(&wasm).await;
	let readings = phone.readings_shown();
	phone
		.until(|phone| {
			!phone.store.expired
				&& phone.store.reads.len() >= reads + 2
				&& phone.readings_shown() > readings
		})
		.await;
	phone.settle().await;
	assert!(!phone.store.expired);
	assert_eq!(phone.store.reads.len(), 2);

	// Past data is allowed at last.
	phone.store.history = true;
	phone = phone.reopen(&wasm).await;
	phone
		.until(|phone| phone.shows("All older data read"))
		.await;
	assert!(phone.shows("All older data read"));
	phone.close().await;

	let mut worker = worker.restart();
	worker.open_storage_with(&key, false).await;
	let (count, total) = delivered(&daemon, &mut worker).await;
	assert_eq!(count, written);
	let expected = 120.0 * 6.0 * 10.0 + 3.0 + 50.0 + 60.0;
	assert!((total - expected).abs() < 1e-6, "{total} is not {expected}");
}

#[tokio::test]
#[ignore = "requires the compiled phone guest at QUANT_PHONE_TEST_WASM"]
async fn the_phone_screen_reads_a_store_that_keeps_no_list_of_changes() {
	let wasm = std::fs::read(std::env::var_os("QUANT_PHONE_TEST_WASM").unwrap()).unwrap();
	let daemon = daemon().await;
	let (mut worker, key) = paired(&daemon).await;
	worker.stop();
	let data = worker.dir.path().join("data");

	let now_ms = Timestamp::now().as_millisecond();
	let mut store = Store::new(vec![(now_ms - 3 * DAY_MS, 10)]);
	store.history = true;
	store.updates = Updates::Unlisted;
	let mut phone = Phone::open(&wasm, &data, &key, store);
	phone
		.until(|phone| phone.shows("All older data read"))
		.await;
	assert!(phone.shows("All older data read"));
	phone.store.write(Timestamp::now().as_millisecond(), 50);
	let reads = phone.store.reads.len();
	let mut phone = phone.reopen(&wasm).await;
	let readings = phone.readings_shown();
	phone
		.until(|phone| phone.store.reads.len() >= reads + 2 && phone.readings_shown() > readings)
		.await;
	phone.settle().await;
	let phone = phone.reopen(&wasm).await;
	phone.close().await;

	let mut worker = worker.restart();
	worker.open_storage_with(&key, false).await;
	assert_eq!(delivered(&daemon, &mut worker).await, (2, 60.0));
}

#[tokio::test]
#[ignore = "requires the compiled phone guest at QUANT_PHONE_TEST_WASM"]
async fn the_phone_screen_delivers_what_the_store_announces() {
	let wasm = std::fs::read(std::env::var_os("QUANT_PHONE_TEST_WASM").unwrap()).unwrap();
	let daemon = daemon().await;
	let (mut worker, key) = paired(&daemon).await;
	worker.stop();
	let data = worker.dir.path().join("data");

	let mut store = Store::new(Vec::new());
	store.updates = Updates::Announced;
	let mut phone = Phone::open(&wasm, &data, &key, store);
	phone.settle().await;
	// No tick and no reopening: the next regular read is minutes away.
	phone.store.write(Timestamp::now().as_millisecond(), 40);
	phone.until(|_| in_vault(&daemon) == (1, 40.0)).await;
	phone.settle().await;
	// The next delivery rests for a minute, but the reading is already safe.
	phone.store.write(Timestamp::now().as_millisecond(), 70);
	phone.until(|phone| phone.store.seen == 1).await;
	phone.settle().await;
	phone.close().await;

	let mut worker = worker.restart();
	worker.open_storage_with(&key, false).await;
	assert_eq!(delivered(&daemon, &mut worker).await, (2, 110.0));
}

/// A call waiting for the store to be written to, and the size of the store
/// it already knows about.
struct Wait {
	call: CallId,
	written: usize,
}

/// How an app learns what a health store was given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Updates {
	/// It keeps no list of changes, so there are no tokens for one.
	Unlisted,
	/// It lists changes for apps that ask, as Health Connect does.
	Listed,
	/// It also says when it is written to, as `HealthKit` does.
	Announced,
}

/// A health store shaped like Health Connect, holding steps and no sleep.
struct Store {
	steps: Steps,
	/// What was written since the last token, in order.
	changes: Steps,
	/// How many changes the outstanding token has seen.
	seen: usize,
	/// Whether data older than 30 days shows.
	history: bool,
	updates: Updates,
	expired: bool,
	/// The read, counting from now, that fails once.
	failing_read: Option<usize>,
	/// Every stretch read: its type and bounds.
	reads: Vec<(u32, i64, i64)>,
	/// How many times the store answered a changes read.
	changes_answered: usize,
	opened_ms: i64,
}

impl Store {
	fn new(mut steps: Steps) -> Self {
		steps.sort_unstable();
		Self {
			steps,
			changes: Vec::new(),
			seen: 0,
			history: false,
			updates: Updates::Listed,
			expired: false,
			failing_read: None,
			reads: Vec::new(),
			changes_answered: 0,
			opened_ms: Timestamp::now().as_millisecond(),
		}
	}

	fn write(&mut self, at_ms: i64, count: i64) {
		self.steps.push((at_ms, count));
		self.steps.sort_unstable();
		self.changes.push((at_ms, count));
	}

	fn answer(&mut self, method: MethodId, payload: &[u8]) -> Result<Vec<u8>, Error> {
		let types = DataTypes::of(&[DataType::Steps, DataType::Sleep]).bits();
		let mask = |flags: u32| [types.to_le_bytes(), flags.to_le_bytes()].concat();
		match method {
			health::AVAILABILITY => Ok(vec![0; 4]),
			health::FEATURES => Ok(mask(0b11)),
			health::GRANTED | health::REQUEST => Ok(mask(0b101 | u32::from(self.history) << 1)),
			health::READ => self.read(payload),
			health::CHANGES_TOKEN if self.updates == Updates::Unlisted => Err(Error::Unavailable),
			health::CHANGES_TOKEN => {
				self.expired = false;
				Ok(string(&self.changes.len().to_string()))
			}
			health::CHANGES => {
				self.changes_answered += 1;
				if self.expired {
					let mut reply = vec![0; 8];
					reply.extend(ABSENT);
					reply.extend(1u32.to_le_bytes());
					return Ok(reply);
				}
				self.seen = text(payload).parse().unwrap();
				let mut reply = samples(&self.changes[self.seen..]);
				reply.extend(0u32.to_le_bytes());
				reply.extend(string(&self.changes.len().to_string()));
				reply.extend(0u32.to_le_bytes());
				Ok(reply)
			}
			_ => unreachable!(),
		}
	}

	fn read(&mut self, payload: &[u8]) -> Result<Vec<u8>, Error> {
		let number = |at: usize| u32::from_le_bytes(payload[at..at + 4].try_into().unwrap());
		let time = |at: usize| i64::from_le_bytes(payload[at..at + 8].try_into().unwrap());
		let (kind, since_ms, until_ms, size) = (number(0), time(4), time(12), number(20) as usize);
		let from = if payload[24..] == ABSENT {
			self.reads.push((kind, since_ms, until_ms));
			0
		} else {
			text(&payload[24..]).parse().unwrap()
		};
		match self.failing_read {
			Some(0) => {
				self.failing_read = None;
				return Err(Error::Native);
			}
			Some(left) => self.failing_read = Some(left - 1),
			None => {}
		}
		let shown_ms = if self.history {
			i64::MIN
		} else {
			self.opened_ms - 30 * DAY_MS
		};
		let found: Steps = self
			.steps
			.iter()
			.filter(|(at, _)| {
				kind == DataType::Steps.code() && (since_ms.max(shown_ms)..until_ms).contains(at)
			})
			.copied()
			.collect();
		let until = found.len().min(from + size);
		let mut reply = samples(&found[from..until]);
		if until < found.len() {
			reply.extend(string(&until.to_string()));
		} else {
			reply.extend(ABSENT);
		}
		Ok(reply)
	}
}

fn string(value: &str) -> Vec<u8> {
	let mut out = u32::try_from(value.len()).unwrap().to_le_bytes().to_vec();
	out.extend(value.as_bytes());
	out
}

fn text(payload: &[u8]) -> &str {
	std::str::from_utf8(&payload[4..]).unwrap()
}

/// The phone app: the compiled screen, its native service, and the plugins
/// the test stands in for.
struct Phone {
	host: WasmHost<HeadlessBackend>,
	service: Box<dyn AppService>,
	health: PluginId,
	secure_store: PluginId,
	data: PathBuf,
	key: String,
	store: Store,
	/// How many calls the health store answered.
	answered: usize,
	/// The app's outstanding wait for the store to be written to.
	waiting: Option<Wait>,
	/// How much was written when the last wait was answered.
	announced: Option<usize>,
}

impl Phone {
	fn open(wasm: &[u8], data: &std::path::Path, key: &str, store: Store) -> Self {
		let mut host = WasmHost::headless(wasm).unwrap();
		let service = quant_phone::from_app_dirs(data, data).unwrap()(&mut host).unwrap();
		let bridge = host.plugins();
		let mut plugin = |name: &str, methods: &[MethodId]| {
			let id = bridge.register(name, methods.iter().copied()).unwrap();
			for method in methods {
				bridge.grant(id, *method, true).unwrap();
			}
			id
		};
		let mut methods = health::METHODS.to_vec();
		if store.updates == Updates::Announced && !methods.contains(&WAIT_FOR_CHANGE) {
			methods.push(WAIT_FOR_CHANGE);
		}
		let health = plugin(health::NAME, &methods);
		let secure_store = plugin("secure-store", &[MethodId(0), MethodId(1)]);
		host.enable_timers().unwrap();
		host.start(390.0, 2600.0).unwrap();
		Self {
			host,
			service,
			health,
			secure_store,
			data: data.to_owned(),
			key: key.to_owned(),
			store,
			answered: 0,
			waiting: None,
			announced: None,
		}
	}

	/// Close the app and open it again, which reads the health store at once.
	async fn reopen(self, wasm: &[u8]) -> Self {
		self.service.close().await.unwrap();
		Self::open(wasm, &self.data, &self.key, self.store)
	}

	async fn close(self) {
		self.service.close().await.unwrap();
	}

	/// Run until `done`, which the phone has to reach by itself.
	async fn until(&mut self, done: impl Fn(&Self) -> bool) {
		let reached = tokio::time::timeout(Duration::from_secs(120), async {
			while !done(self) {
				self.pump();
				tokio::time::sleep(Duration::from_millis(3)).await;
			}
		})
		.await;
		assert!(
			reached.is_ok(),
			"the phone did not reach the expected state: answered={} failing={:?} reads={} \
			 changes={} waiting={:?} texts={:?}",
			self.answered,
			self.store.failing_read,
			self.store.reads.len(),
			self.store.changes_answered,
			self.waiting.as_ref().map(|wait| wait.written),
			self.texts(),
		);
	}

	/// Run until the health store has not been asked anything for a while.
	async fn settle(&mut self) {
		let mut quiet = 0;
		tokio::time::timeout(Duration::from_secs(30), async {
			while quiet < 60 || self.answered == 0 {
				let before = self.answered;
				self.pump();
				quiet = if self.answered == before {
					quiet + 1
				} else {
					0
				};
				tokio::time::sleep(Duration::from_millis(3)).await;
			}
		})
		.await
		.expect("the phone kept asking the health store");
	}

	fn pump(&mut self) {
		let work = self
			.service
			.poll(&mut self.host, &mut Context::from_waker(Waker::noop()))
			.unwrap();
		for call in work.cancelled {
			self.host.cancel_timer(call);
		}
		for request in work.requests {
			if self.host.serve(&request) {
				continue;
			}
			let reply = if request.plugin == self.health && request.method == WAIT_FOR_CHANGE {
				assert!(self.waiting.is_none(), "one wait at a time");
				if self.store.updates == Updates::Announced {
					// The first answers at once: anything may have happened.
					let written = self.announced.unwrap_or(usize::MAX);
					self.waiting = Some(Wait {
						call: request.id,
						written,
					});
					continue;
				}
				Err(Error::Unavailable)
			} else if request.plugin == self.health {
				self.answered += 1;
				self.store
					.answer(request.method, &request.payload)
					.map(Bytes::from)
			} else {
				assert_eq!(request.plugin, self.secure_store);
				assert_eq!(request.method, MethodId(0), "the key was already saved");
				let mut found = 1u32.to_le_bytes().to_vec();
				found.extend(self.key.as_bytes());
				Ok(Bytes::from(found))
			};
			self.host.plugins().complete(request.id, reply).unwrap();
		}
		let written = self.store.changes.len();
		if let Some(wait) = self.waiting.take_if(|wait| wait.written != written) {
			self.announced = Some(written);
			let steps = DataTypes::of(&[DataType::Steps]).bits();
			let reply = [steps.to_le_bytes(), [0; 4]].concat();
			self.host
				.plugins()
				.complete(wait.call, Ok(Bytes::from(reply)))
				.unwrap();
		}
		self.host.poll_due_timers().unwrap();
		self.host.wake_plugins().unwrap();
	}

	/// Every text currently on the screen.
	fn texts(&self) -> Vec<String> {
		let surface = self.host.surface();
		let mut pending: Vec<_> = surface.root().into_iter().collect();
		let mut texts = Vec::new();
		while let Some(node) = pending.pop() {
			if let Some(text) = surface.props(node).text.as_deref() {
				texts.push(text.to_owned());
			}
			pending.extend_from_slice(surface.children(node));
		}
		texts
	}

	/// Whether some text on the screen starts with `label`.
	fn shows(&self, label: &str) -> bool {
		self.texts().iter().any(|text| text.starts_with(label))
	}

	/// How many readings the source rows say the phone has stored.
	fn readings_shown(&self) -> u64 {
		self.texts()
			.iter()
			.filter_map(|text| {
				let (count, rest) = text.split_once(' ')?;
				let row = matches!(rest, "reading" | "readings")
					|| rest.starts_with("reading · ")
					|| rest.starts_with("readings · ");
				if row { count.parse::<u64>().ok() } else { None }
			})
			.sum()
	}
}
