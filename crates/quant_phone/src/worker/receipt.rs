//! One outstanding Ask operation per private phone directory. The stable
//! lock spans the exchange. A crash releases the lock but leaves the claim.

#[cfg(test)]
mod tests;

use std::fs;
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use quant_api::CompanionMessageId;
use quant_api::CompanionMessageReceipt;
use quant_api::CompanionMessageView;
use quant_api::CompanionSend;
use quant_client::Client;
use quant_client::ClientError;
use quant_client::Endpoint;
use quant_client::Identity;
use quant_core::ClientId;
use quant_core::paths::create_private;
use quant_model::phone::ReplyData;
use serde::Deserialize;
use serde::Serialize;
use tokio::time::timeout;

use super::Config;
use super::Saved;
use super::Worker;
use super::endpoint;

const STORAGE: &str = "Could not verify this phone's private Ask storage.";
const UNRESOLVED: &str = "A question may have been sent. Check its receipt before sending another.";
const CHANGED: &str = "Check the original vault and companion identity on this phone.";
const STALE: &str = "This draft is no longer current. Check sent questions.";
pub(super) const WAIT: Duration = Duration::from_secs(20);

// Only for the original send. The daemon checks grants and limits before
// insertion. Its audit can fail after commit, and a failed lookup says
// nothing about whether the original submission committed.
fn send_refusal(error: &ClientError) -> Option<&'static str> {
	let ClientError::Api { status, error } = error else {
		return None;
	};
	match (*status, error.code.as_str()) {
		(429, "rate_limited") => {
			Some("The vault reached its limit. Wait before sending this draft again.")
		}
		(403, "forbidden") => {
			Some("The vault refused this question. Check Ask access before sending again.")
		}
		_ => None,
	}
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Claim {
	key: CompanionMessageId,
	requester: ClientId,
	recipient: ClientId,
	binding: [u8; 32],
}

impl Claim {
	fn bound(
		client: &Client,
		recipient: ClientId,
		key: CompanionMessageId,
	) -> Result<Self, &'static str> {
		let (Endpoint::Tls { fingerprint, .. } | Endpoint::Relay { fingerprint, .. }) =
			client.endpoint()
		else {
			return Err(CHANGED);
		};
		let requester = client.identity().client.ok_or(CHANGED)?;
		if requester.0.is_nil() || recipient.0.is_nil() || key.0.is_nil() {
			return Err(CHANGED);
		}
		let mut hash = blake3::Hasher::new_derive_key("quant phone Ask receipt v1");
		hash.update(fingerprint);
		hash.update(client.identity().key().public().as_bytes());
		hash.update(requester.as_bytes());
		hash.update(recipient.as_bytes());
		hash.update(key.as_bytes());
		Ok(Self {
			key,
			requester,
			recipient,
			binding: *hash.finalize().as_bytes(),
		})
	}
}

pub(super) struct Slot {
	_lock: File,
	path: PathBuf,
}

fn private_file(path: &Path) -> Result<bool, &'static str> {
	let meta = match path.symlink_metadata() {
		Ok(meta) => meta,
		Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
		Err(_) => return Err(STORAGE),
	};
	if !meta.is_file() || meta.len() > 1024 {
		return Err(STORAGE);
	}
	#[cfg(unix)]
	{
		use std::os::unix::fs::MetadataExt;
		if meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
			return Err(STORAGE);
		}
	}
	Ok(true)
}

impl Slot {
	fn lock(config: &Config) -> Result<Self, &'static str> {
		let path = config.data.join("phone.ask.lock");
		if !private_file(&path)? {
			create_private(&path, &[]).map_err(|_| STORAGE)?;
		}
		let lock = File::options()
			.read(true)
			.write(true)
			.open(path)
			.map_err(|_| STORAGE)?;
		lock.try_lock()
			.map_err(|_| "Ask is busy or unavailable on this phone.")?;
		Ok(Self {
			_lock: lock,
			path: config.data.join("phone.ask.pending"),
		})
	}

	pub(super) fn empty(config: &Config) -> Result<Self, &'static str> {
		let slot = Self::lock(config)?;
		if private_file(&slot.path)? {
			return Err(UNRESOLVED);
		}
		Ok(slot)
	}

	fn pending(&self) -> Result<Claim, &'static str> {
		if !private_file(&self.path)? {
			return Err("No pending Ask receipt was found on this phone.");
		}
		serde_json::from_slice(&fs::read(&self.path).map_err(|_| STORAGE)?).map_err(|_| STORAGE)
	}

	fn record(&self, claim: &Claim) -> Result<(), &'static str> {
		let bytes = serde_json::to_vec(claim).map_err(|_| STORAGE)?;
		create_private(&self.path, &bytes).map_err(|_| STORAGE)?;
		File::options()
			.write(true)
			.open(&self.path)
			.and_then(|file| file.sync_all())
			.map_err(|_| STORAGE)?;
		#[cfg(unix)]
		File::open(self.path.parent().ok_or(STORAGE)?)
			.and_then(|dir| dir.sync_all())
			.map_err(|_| STORAGE)?;
		Ok(())
	}

	fn resolve(
		&self,
		worker: &Worker,
		claim: &Claim,
		receipt: CompanionMessageReceipt,
	) -> Result<(), &'static str> {
		if receipt.id.0.is_nil()
			|| receipt.requester != claim.requester
			|| receipt.recipient != claim.recipient
		{
			return Err(UNRESOLVED);
		}
		self.clear_current(worker, claim)
	}

	fn clear_current(&self, worker: &Worker, claim: &Claim) -> Result<(), &'static str> {
		worker.check_claim(self, claim)?;
		fs::remove_file(&self.path).map_err(|_| STORAGE)
	}
}

impl Worker {
	// Read only. Saved::load would initialise a missing file, and the normal
	// grant refresh can discard an identity on an authentication error.
	fn receipt_client(&self) -> Result<Client, &'static str> {
		let bytes = fs::read(self.config.saved()).map_err(|_| STORAGE)?;
		let saved: Saved = serde_json::from_slice(&bytes).map_err(|_| STORAGE)?;
		if saved.device != self.saved.device || saved.link != self.saved.link {
			return Err(CHANGED);
		}
		let vault = endpoint(saved.link.as_deref().ok_or(CHANGED)?).map_err(|_| CHANGED)?;
		let identity = Identity::load(&self.config.companion_identity()).map_err(|_| CHANGED)?;
		if let Some(cached) = &self.companion
			&& (cached.endpoint() != &vault
				|| cached.identity().client != identity.client
				|| cached.identity().key().public() != identity.key().public())
		{
			return Err(CHANGED);
		}
		Ok(Client::new(vault, identity))
	}

	fn check_claim(&self, slot: &Slot, claim: &Claim) -> Result<Client, &'static str> {
		let client = self.receipt_client()?;
		if Claim::bound(&client, claim.recipient, claim.key)? != *claim || slot.pending()? != *claim
		{
			return Err(CHANGED);
		}
		Ok(client)
	}

	pub(super) async fn recover_ask(
		&self,
		lookup: impl AsyncFnOnce(&Client, &str) -> Result<CompanionMessageReceipt, ClientError>,
	) -> Result<ReplyData, &'static str> {
		let slot = Slot::lock(&self.config)?;
		let claim = slot.pending()?;
		let client = self.check_claim(&slot, &claim)?;
		let receipt = timeout(WAIT, lookup(&client, &claim.key.to_string()))
			.await
			.map_err(|_| UNRESOLVED)?
			.map_err(|_| UNRESOLVED)?;
		slot.resolve(self, &claim, receipt)?;
		Ok(ReplyData::CompanionMessageRecovered {
			id: receipt.id.to_string(),
			recipient: receipt.recipient.to_string(),
		})
	}

	pub(super) async fn dispatch_ask(
		&mut self,
		slot: &Slot,
		client: &Client,
		to: ClientId,
		question: String,
		draft: &str,
		send: impl AsyncFnOnce(&Client, &CompanionSend) -> Result<CompanionMessageView, ClientError>,
	) -> Result<CompanionMessageView, &'static str> {
		let sequence = draft
			.strip_prefix("m-")
			.and_then(|id| id.strip_prefix(self.session_nonce.as_str()))
			.and_then(|id| id.strip_prefix('-'))
			.and_then(|n| n.parse::<u64>().ok())
			.filter(|n| *n > 0)
			.ok_or(STALE)?;
		if question.trim().is_empty() {
			return Err("Enter a question before sending.");
		}
		if let Some((last, stored)) = self.last_ask
			&& sequence <= last
		{
			// Preserve an old guest's same-draft readback after success.
			// A collision, stale draft or unresolved result can never dispatch.
			let id = stored.filter(|_| sequence == last).ok_or(STALE)?;
			let view = timeout(WAIT, client.companion_message(id))
				.await
				.map_err(|_| STALE)?
				.map_err(|_| STALE)?;
			if view.id != id
				|| Some(view.from) != client.identity().client
				|| view.to != to
				|| view.question != question
			{
				return Err(STALE);
			}
			self.receipt_client()?;
			return Ok(view);
		}
		let claim = Claim::bound(client, to, CompanionMessageId::new())?;
		if Claim::bound(&self.receipt_client()?, to, claim.key)? != claim {
			return Err(CHANGED);
		}
		slot.record(&claim)?;
		self.check_claim(slot, &claim)?;
		let previous = self.last_ask.replace((sequence, None));
		let request = CompanionSend {
			to,
			question,
			purpose: None,
			dedupe: claim.key.to_string(),
		};
		let view = match timeout(WAIT, send(client, &request)).await {
			Ok(Ok(view)) => view,
			Ok(Err(error)) => {
				let reason = send_refusal(&error).ok_or(UNRESOLVED)?;
				slot.clear_current(self, &claim)?;
				// Keep earlier drafts consumed. Only another guest command
				// can submit the refused draft again.
				self.last_ask = previous;
				return Err(reason);
			}
			Err(_) => return Err(UNRESOLVED),
		};
		slot.resolve(
			self,
			&claim,
			CompanionMessageReceipt {
				id: view.id,
				requester: view.from,
				recipient: view.to,
			},
		)?;
		self.last_ask = Some((sequence, Some(view.id)));
		Ok(view)
	}
}
