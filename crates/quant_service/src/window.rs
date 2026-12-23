//! The views' capability on Linux and Windows, and the runner's side of the
//! core.
//!
//! The Linux and Windows hosts are the app's own Rust runners (GTK and
//! Win32), whose plugin host takes async plugins rather than the app
//! services the Apple and Android hosts poll. [`plugin`] answers the same two
//! methods as [`crate::service`] (`WATCH` for snapshots, `COMMAND` for work)
//! over the same core, so a guest is identical on every desktop. The window
//! and the panel each have one.
//!
//! The runner calls [`start`] on its UI thread, then [`poll`] whenever the
//! hook it gave [`on_wake`] fires, and carries out what that returns.

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use leptoskit_bridge::Bytes;
use leptoskit_bridge::Error;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::async_host::AsyncPlugin;
use leptoskit_bridge::async_host::CancellationToken;
use leptoskit_bridge::async_host::PluginFuture;
use quant_model::Command;
use quant_model::Reply;
pub use quant_model::Surface;
use tokio::sync::Notify;
use tokio::sync::oneshot;

pub use crate::autostart::BACKGROUND;
use crate::daemon::Config;
use crate::daemon::Shared;
pub use crate::desktop::Anchor;
pub use crate::desktop::Request;
pub use crate::desktop::ask;
pub use crate::desktop::on_wake;
pub use crate::desktop::set_window_open;
#[cfg(windows)]
pub use crate::desktop::show_menu;
use crate::resident::Handle;
pub use crate::resident::has_item;
pub use crate::resident::is_panel_pinned;
#[cfg(windows)]
pub use crate::resident::panel_place;
pub use crate::resident::poll;
pub use crate::resident::set_panel_open;
pub use crate::resident::set_panel_pinned;
#[cfg(windows)]
pub use crate::resident::set_panel_place;
pub use crate::resident::stop;

/// The most a snapshot or a reply may take on the wire: History pages and
/// QR codes are the largest, well under this.
///
/// The runner's host reserves twice this for every call in flight out of
/// 32 MiB in all, and the window always has a watch waiting. At 8 MiB a
/// second call was refused as "bridge capacity exceeded"; 2 MiB leaves room
/// for seven.
const REPLY_LIMIT: usize = 2 * 1024 * 1024;

/// Start the core on the UI thread: the daemon worker and the tray icon.
/// `cache` is where clips wait while they play.
pub fn start(cache: &Path) -> std::io::Result<()> {
	crate::resident::start(Config::from_env(cache.to_path_buf())).map(|_| ())
}

/// The capability for one view's guest, starting the core if the runner has
/// not. The guest draws `surface`.
pub fn plugin(cache: &Path, surface: Surface) -> std::io::Result<Arc<dyn AsyncPlugin>> {
	let core = crate::resident::start(Config::from_env(cache.to_path_buf()))?;
	Ok(View::new(core, surface))
}

/// Where to put a panel of `size` so that it hangs from `item` inside `room`,
/// the part of the screen the taskbar leaves free: its top left corner. All in
/// physical pixels. Without an item it goes in the lower right corner, where
/// the Windows tray is.
///
/// The taskbar can be on any side. An item on it is outside the room, so
/// keeping the panel inside puts it against that side. An item in the tray's
/// overflow is inside the room, and the panel goes above it, or below when
/// there is no space.
#[must_use]
pub fn place(item: Option<Anchor>, room: Anchor, size: (i32, i32), margin: i32) -> (i32, i32) {
	let (width, height) = size;
	let left = room.x + margin;
	let top = room.y + margin;
	let right = (room.x + room.width - margin - width).max(left);
	let bottom = (room.y + room.height - margin - height).max(top);
	let Some(item) = item else {
		return (right, bottom);
	};
	let x = item.x + item.width / 2 - width / 2;
	let below = item.y + item.height;
	let inside = item.y >= room.y
		&& below <= room.y + room.height
		&& item.x >= room.x
		&& item.x + item.width <= room.x + room.width;
	let y = if !inside {
		item.y + item.height / 2 - height / 2
	} else if item.y - margin - height >= top {
		item.y - margin - height
	} else {
		below + margin
	};
	(x.clamp(left, right), y.clamp(top, bottom))
}

struct View {
	shared: Arc<Shared>,
	surface: Surface,
	/// Dropped at shutdown, after which calls are refused.
	core: Mutex<Option<Handle>>,
	/// Woken whenever the snapshot changes or a reply arrives.
	changed: Notify,
	/// Command calls waiting for the worker, by ticket.
	waiting: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
	/// What takes this view off the core's list again.
	listener: Mutex<Option<u64>>,
}

impl View {
	fn new(core: Handle, surface: Surface) -> Arc<Self> {
		let shared = Arc::clone(&core.shared);
		let view = Arc::new(Self {
			shared: Arc::clone(&shared),
			surface,
			core: Mutex::new(Some(core)),
			changed: Notify::new(),
			waiting: Mutex::new(HashMap::new()),
			listener: Mutex::new(None),
		});
		let notified = Arc::downgrade(&view);
		let listener = shared.listen(Arc::new(move || {
			if let Some(view) = notified.upgrade() {
				view.deliver();
			}
		}));
		*lock(&view.listener) = Some(listener);
		view
	}

	/// Hand the worker's replies to the calls waiting for them, and wake
	/// every watch. Runs on whichever thread changed the state.
	fn deliver(&self) {
		let mut waiting = lock(&self.waiting);
		let replies = self
			.shared
			.take_replies(|ticket| waiting.contains_key(&ticket));
		for (ticket, reply) in replies {
			if let Some(sender) = waiting.remove(&ticket) {
				let _ = sender.send(reply);
			}
		}
		drop(waiting);
		self.changed.notify_waiters();
	}

	async fn watch(&self, seen: u64, cancellation: CancellationToken) -> Result<Bytes, Error> {
		loop {
			let changed = self.changed.notified();
			if let Some(mut snapshot) = self.shared.snapshot_since(seen) {
				snapshot.surface = self.surface;
				return serde_json::to_vec(&snapshot)
					.map(Bytes::from)
					.map_err(|_| Error::Native);
			}
			tokio::select! { biased;
				() = cancellation.cancelled() => return Err(Error::Cancelled),
				() = changed => {}
			}
		}
	}

	async fn command(
		&self,
		command: Command,
		cancellation: CancellationToken,
	) -> Result<Bytes, Error> {
		let Some(job) = crate::service::job_for(command) else {
			return encode(&Reply {
				ok: true,
				error: None,
				data: None,
			});
		};
		let ticket = self.shared.ticket();
		let (sender, receiver) = oneshot::channel();
		// Waiting before the work is queued, so its answer finds the call.
		lock(&self.waiting).insert(ticket, sender);
		let Some(core) = lock(&self.core).clone() else {
			self.forget(ticket);
			return Err(Error::Unavailable);
		};
		core.send(job, Some(ticket));
		tokio::select! { biased;
			() = cancellation.cancelled() => {
				self.forget(ticket);
				Err(Error::Cancelled)
			}
			reply = receiver => encode(&reply.map_err(|_| Error::Unavailable)?),
		}
	}

	fn forget(&self, ticket: u64) {
		lock(&self.waiting).remove(&ticket);
		self.shared.abandon(ticket);
	}
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn encode(reply: &Reply) -> Result<Bytes, Error> {
	serde_json::to_vec(reply)
		.map(Bytes::from)
		.map_err(|_| Error::Native)
}

impl AsyncPlugin for View {
	fn name(&self) -> &'static str {
		quant_model::SERVICE
	}

	fn methods(&self) -> &'static [MethodId] {
		const METHODS: [MethodId; 2] =
			[MethodId(quant_model::WATCH), MethodId(quant_model::COMMAND)];
		&METHODS
	}

	fn reply_limit(&self, method: MethodId) -> Result<usize, Error> {
		if self.methods().contains(&method) {
			Ok(REPLY_LIMIT)
		} else {
			Err(Error::Unavailable)
		}
	}

	fn invoke(
		&self,
		method: MethodId,
		payload: Bytes,
		cancellation: CancellationToken,
	) -> PluginFuture<'_> {
		Box::pin(async move {
			match method.0 {
				quant_model::WATCH => {
					let seen = payload
						.get(..8)
						.and_then(|bytes| bytes.try_into().ok())
						.map_or(0, u64::from_le_bytes);
					self.watch(seen, cancellation).await.map(Into::into)
				}
				quant_model::COMMAND => {
					let command: Command =
						serde_json::from_slice(&payload).map_err(|_| Error::InvalidArgument)?;
					self.command(command, cancellation).await.map(Into::into)
				}
				_ => Err(Error::Unavailable),
			}
		})
	}

	fn shutdown(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
		Box::pin(async move {
			// The core outlives the view; `stop` ends it.
			lock(&self.core).take();
			if let Some(listener) = lock(&self.listener).take() {
				self.shared.unlisten(listener);
			}
			for (ticket, _) in std::mem::take(&mut *lock(&self.waiting)) {
				self.shared.abandon(ticket);
			}
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::daemon::Request as Work;

	const fn area(x: i32, y: i32, width: i32, height: i32) -> Anchor {
		Anchor {
			x,
			y,
			width,
			height,
		}
	}

	#[test]
	fn the_panel_hangs_from_the_item_whichever_side_the_taskbar_is_on() {
		let size = (360, 540);
		// 1920 by 1080, with the taskbar on each side in turn.
		let icon = |x, y| Some(area(x, y, 24, 40));
		assert_eq!(
			place(icon(1600, 1036), area(0, 0, 1920, 1032), size, 12),
			(1432, 480),
			"below"
		);
		assert_eq!(
			place(icon(1600, 4), area(0, 48, 1920, 1032), size, 12),
			(1432, 60),
			"above"
		);
		assert_eq!(
			place(icon(20, 900), area(64, 0, 1856, 1080), size, 12),
			(76, 528),
			"on the left"
		);
		assert_eq!(
			place(icon(1890, 900), area(0, 0, 1856, 1080), size, 12),
			(1484, 528),
			"on the right"
		);
	}

	#[test]
	fn the_panel_never_leaves_the_screen_or_covers_the_overflow() {
		let room = area(0, 0, 1920, 1032);
		let size = (360, 540);
		assert_eq!(
			place(Some(area(1900, 1036, 24, 40)), room, size, 12),
			(1548, 480),
			"the last item"
		);
		assert_eq!(
			place(Some(area(1700, 960, 24, 24)), room, size, 12),
			(1532, 408),
			"an item in the overflow"
		);
		assert_eq!(place(None, room, size, 12), (1548, 480), "no item");
		// A second screen to the left has negative places.
		assert_eq!(
			place(
				Some(area(-200, 1036, 24, 40)),
				area(-1920, 0, 1920, 1032),
				size,
				12
			),
			(-372, 480)
		);
		// A screen too small for it keeps the panel's top left corner in view.
		assert_eq!(place(None, area(0, 0, 300, 400), size, 12), (12, 12));
	}

	/// A core whose worker is this test.
	fn core() -> (Handle, tokio::sync::mpsc::UnboundedReceiver<Work>) {
		Handle::for_tests()
	}

	#[tokio::test]
	async fn each_view_gets_its_own_answers_and_its_own_surface() {
		let (core, mut work) = core();
		let shared = Arc::clone(&core.shared);
		let window = View::new(core.clone(), Surface::Window);
		let panel = View::new(core, Surface::Panel);
		shared.update(|s| s.headline = "Recording".into());

		for (view, surface) in [(&window, Surface::Window), (&panel, Surface::Panel)] {
			let bytes = view.watch(0, CancellationToken::new()).await.unwrap();
			let snapshot: quant_model::Snapshot = serde_json::from_slice(&bytes).unwrap();
			assert_eq!(snapshot.surface, surface);
			assert_eq!(snapshot.headline, "Recording");
		}

		let calls = async {
			tokio::join!(
				window.command(Command::Save { minutes: 5 }, CancellationToken::new()),
				panel.command(Command::Save { minutes: 60 }, CancellationToken::new()),
			)
		};
		let worker = async {
			for _ in 0..2 {
				let Work { job, ticket } = work.recv().await.unwrap();
				let crate::daemon::Job::Save(minutes) = job else {
					panic!("not a save");
				};
				shared.answer(
					ticket,
					Reply {
						ok: false,
						error: Some(format!("no {minutes}")),
						data: None,
					},
				);
			}
		};
		let ((first, second), ()) = tokio::join!(calls, worker);
		let error = |bytes: Result<Bytes, Error>| {
			serde_json::from_slice::<Reply>(&bytes.unwrap())
				.unwrap()
				.error
				.unwrap()
		};
		assert_eq!(error(first), "no 5");
		assert_eq!(error(second), "no 60");
	}

	#[tokio::test]
	async fn a_closed_view_refuses_calls_and_drops_late_answers() {
		let (core, mut work) = core();
		let shared = Arc::clone(&core.shared);
		let view = View::new(core, Surface::Panel);
		let asked = {
			let view = Arc::clone(&view);
			tokio::spawn(async move {
				view.command(Command::Resume, CancellationToken::new())
					.await
			})
		};
		let ticket = work.recv().await.unwrap().ticket;
		view.shutdown().await;
		assert!(matches!(asked.await.unwrap(), Err(Error::Unavailable)));
		shared.answer(
			ticket,
			Reply {
				ok: true,
				error: None,
				data: None,
			},
		);
		assert!(shared.take_replies(|_| true).is_empty(), "nobody waits");
		assert!(matches!(
			view.command(Command::Resume, CancellationToken::new())
				.await,
			Err(Error::Unavailable)
		));
	}
}
