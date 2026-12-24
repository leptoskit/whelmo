//! Disposable phone storage and injected replies. No vault or socket.

use std::cell::Cell;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use quant_collector::Spool;
use quant_core::paths::write_private;
use quant_model::phone::Command;

use super::*;
use crate::worker::Shared;

fn restart(config: &Config) -> Worker {
	Worker::new(config.clone(), Arc::new(Shared::default()))
}

fn fixture() -> (tempfile::TempDir, Worker, Client) {
	let dir = tempfile::tempdir().unwrap();
	let config = Config::for_app(dir.path().to_owned());
	let mut worker = restart(&config);
	worker.saved.link = Some(format!(
		"quant://link?addr=127.0.0.1:1&fp={}",
		"ab".repeat(32)
	));
	worker.save().unwrap();
	let mut identity = Identity::generate("fixture companion");
	identity.client = Some(ClientId::new());
	identity.save(&config.companion_identity()).unwrap();
	let client = worker.receipt_client().unwrap();
	worker.companion = Some(client.clone());
	(dir, worker, client)
}

fn pending(worker: &Worker, client: &Client) -> Claim {
	let claim = Claim::bound(client, ClientId::new(), CompanionMessageId::new()).unwrap();
	Slot::empty(&worker.config).unwrap().record(&claim).unwrap();
	claim
}

fn matched(claim: &Claim) -> CompanionMessageReceipt {
	CompanionMessageReceipt {
		id: CompanionMessageId::new(),
		requester: claim.requester,
		recipient: claim.recipient,
	}
}

fn api_error(status: u16, code: &str) -> ClientError {
	ClientError::Api {
		status,
		error: quant_api::ApiError {
			code: code.into(),
			message: "private server diagnostic".into(),
		},
	}
}

#[tokio::test]
async fn definitive_send_refusals_allow_only_an_explicit_same_draft_retry() {
	for (status, code, action) in [
		(429, "rate_limited", "Wait"),
		(403, "forbidden", "Check Ask access"),
	] {
		let (_dir, mut worker, client) = fixture();
		let previous = Some((1, Some(CompanionMessageId::new())));
		worker.last_ask = previous;
		let draft = format!("m-{}-2", worker.session_nonce);
		let target = ClientId::new();
		let slot = Slot::empty(&worker.config).unwrap();
		let mut keys = Vec::new();
		let reason = worker
			.dispatch_ask(
				&slot,
				&client,
				target,
				"draft".into(),
				&draft,
				async |_, request: &CompanionSend| {
					keys.push(request.dedupe.clone());
					Err(api_error(status, code))
				},
			)
			.await
			.unwrap_err();
		assert!(reason.contains(action));
		assert!(!reason.contains("private server diagnostic"));
		assert_eq!(worker.last_ask, previous);
		assert_eq!(keys.len(), 1);
		drop(slot);

		let slot = Slot::empty(&worker.config).unwrap();
		let result = worker
			.dispatch_ask(
				&slot,
				&client,
				target,
				"draft".into(),
				&draft,
				async |_, request: &CompanionSend| {
					assert_eq!(request.question, "draft");
					keys.push(request.dedupe.clone());
					Err(ClientError::Http("lost reply".into()))
				},
			)
			.await;
		assert_eq!(result.unwrap_err(), UNRESOLVED);
		assert_eq!(keys.len(), 2);
		assert_ne!(keys[0], keys[1]);
		assert_eq!(slot.pending().unwrap().key.to_string(), keys[1]);
		assert_eq!(worker.last_ask, Some((2, None)));
	}
}

#[tokio::test]
async fn ambiguous_send_errors_keep_the_claim_and_consume_the_draft() {
	for (status, code) in [
		(500, "internal"), // The audit can fail after the message is stored.
		(503, "rate_limited"),
		(429, "http"),
		(403, "rate_limited"),
		(429, "forbidden"),
		(404, "not_found"),
		(400, "invalid"),
	] {
		let (_dir, mut worker, client) = fixture();
		let slot = Slot::empty(&worker.config).unwrap();
		let draft = format!("m-{}-1", worker.session_nonce);
		let target = ClientId::new();
		let result = worker
			.dispatch_ask(
				&slot,
				&client,
				target,
				"draft".into(),
				&draft,
				async |_, _| Err(api_error(status, code)),
			)
			.await;
		assert_eq!(result.unwrap_err(), UNRESOLVED);
		assert_eq!(slot.pending().unwrap().recipient, target);
		assert_eq!(worker.last_ask, Some((1, None)));
	}
}

#[tokio::test]
async fn late_send_refusal_cannot_clear_a_changed_claim_or_identity() {
	for change_owner in [false, true] {
		let (_dir, mut worker, client) = fixture();
		let identity = worker.config.companion_identity();
		let slot = Slot::empty(&worker.config).unwrap();
		let draft = format!("m-{}-1", worker.session_nonce);
		let target = ClientId::new();
		let mut retained = None;
		let result = worker
			.dispatch_ask(
				&slot,
				&client,
				target,
				"draft".into(),
				&draft,
				async |_, _| {
					if change_owner {
						fs::remove_file(&identity).unwrap();
					} else {
						let other =
							Claim::bound(&client, target, CompanionMessageId::new()).unwrap();
						write_private(&slot.path, &serde_json::to_vec(&other).unwrap()).unwrap();
					}
					retained = Some(slot.pending().unwrap());
					Err(api_error(429, "rate_limited"))
				},
			)
			.await;
		assert_eq!(result.unwrap_err(), CHANGED);
		assert!(retained == Some(slot.pending().unwrap()));
		assert_eq!(worker.last_ask, Some((1, None)));
	}
}

#[tokio::test]
async fn lost_reply_survives_restart_and_only_a_positive_lookup_unblocks_the_checkpoint() {
	let (_dir, mut worker, client) = fixture();
	let slot = Slot::empty(&worker.config).unwrap();
	let draft = format!("m-{}-1", worker.session_nonce);
	let target = ClientId::new();
	let config = worker.config.clone();
	let sends = Cell::new(0);
	let lost = worker
		.dispatch_ask(
			&slot,
			&client,
			target,
			"private question".into(),
			&draft,
			async |_, request: &CompanionSend| {
				sends.set(sends.get() + 1);
				let claim = slot.pending().unwrap();
				assert_eq!(claim.key.to_string(), request.dedupe);
				assert_ne!(request.dedupe, draft);
				assert_eq!(claim.recipient, request.to);
				assert!(Slot::empty(&config).is_err());
				Err(ClientError::Http("private answer".into()))
			},
		)
		.await;
	assert_eq!(lost.unwrap_err(), UNRESOLVED);
	let claim = slot.pending().unwrap();
	let stored = fs::read_to_string(&slot.path).unwrap();
	assert_eq!(stored, serde_json::to_string(&claim).unwrap());
	assert_eq!(
		serde_json::from_str::<serde_json::Value>(&stored)
			.unwrap()
			.as_object()
			.unwrap()
			.len(),
		4
	);
	for entry in fs::read_dir(&config.data).unwrap() {
		let contents = fs::read_to_string(entry.unwrap().path()).unwrap();
		assert!(!contents.contains("private question"));
		assert!(!contents.contains("private answer"));
	}
	for text in ["fixture companion", "quant://", &draft] {
		assert!(!stored.contains(text));
	}
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		assert_eq!(
			slot.path.metadata().unwrap().permissions().mode() & 0o777,
			0o600
		);
	}
	drop(slot);
	drop(worker);
	let mut next = restart(&config);
	next.open_storage(&STANDARD.encode([8; 32]), false).unwrap();
	assert!(next.checkpoint(Spool::pending_from_store).is_err());
	let blocked = next
		.send_companion_message(
			&target.to_string(),
			"another".into(),
			format!("m-{}-1", next.session_nonce),
		)
		.await;
	assert_eq!(blocked.problem.as_deref(), Some(UNRESOLVED));
	assert!(next.companion.is_none());
	let receipt = matched(&claim);
	let recovered = next
		.recover_ask(async |caller: &Client, key: &str| {
			assert_eq!(caller.identity().client, Some(claim.requester));
			assert_eq!(key, claim.key.to_string());
			Ok(receipt)
		})
		.await
		.unwrap();
	assert_eq!(
		recovered,
		ReplyData::CompanionMessageRecovered {
			id: receipt.id.to_string(),
			recipient: target.to_string(),
		}
	);
	assert!(next.checkpoint(Spool::pending_from_store).is_ok());
	assert!(
		next.command(Command::RecoverCompanionMessage)
			.await
			.is_err()
	);
	let slot = Slot::empty(&config).unwrap();
	assert_eq!(
		next.dispatch_ask(
			&slot,
			&client,
			target,
			"private question".into(),
			&draft,
			async |_, _| panic!("old guest command was sent again")
		)
		.await
		.unwrap_err(),
		STALE
	);
	assert_eq!(sends.get(), 1);
}

#[tokio::test]
async fn only_a_matching_send_reply_releases_the_slot_and_the_next_key_is_fresh() {
	let (_dir, mut worker, client) = fixture();
	let target = ClientId::new();
	let mut previous = None;
	for sequence in 1..=2 {
		let slot = Slot::empty(&worker.config).unwrap();
		let draft = format!("m-{}-{sequence}", worker.session_nonce);
		let result = worker
			.dispatch_ask(
				&slot,
				&client,
				target,
				"question".into(),
				&draft,
				async |_, request: &CompanionSend| {
					assert_ne!(
						previous.replace(request.dedupe.clone()),
						Some(request.dedupe.clone())
					);
					Ok(CompanionMessageView {
						id: CompanionMessageId::new(),
						from: client.identity().client.unwrap(),
						from_name: String::new(),
						to: if sequence == 1 {
							target
						} else {
							ClientId::new()
						},
						to_name: String::new(),
						submitted_at: jiff::Timestamp::now(),
						question: request.question.clone(),
						purpose: None,
						status: quant_api::CompanionMessageStatus::Open,
						answer: None,
						answered_at: None,
						citations: Vec::new(),
					})
				},
			)
			.await;
		if sequence == 1 {
			assert!(result.is_ok());
			assert!(!slot.path.try_exists().unwrap());
		} else {
			assert_eq!(result.unwrap_err(), UNRESOLVED);
			assert_eq!(slot.pending().unwrap().recipient, target);
		}
	}
}

#[tokio::test]
async fn unavailable_or_mismatched_receipts_retain_the_exact_claim() {
	let (_dir, worker, client) = fixture();
	let claim = pending(&worker, &client);
	let receipt = matched(&claim);
	for reply in [
		Err(ClientError::Http("unknown route".into())),
		Err(api_error(404, "not_found")),
		Err(api_error(403, "forbidden")),
		Err(api_error(429, "rate_limited")),
		Ok(CompanionMessageReceipt {
			requester: ClientId::new(),
			..receipt
		}),
		Ok(CompanionMessageReceipt {
			recipient: ClientId::new(),
			..receipt
		}),
		Ok(CompanionMessageReceipt {
			id: CompanionMessageId::from_bytes([0; 16]),
			..receipt
		}),
	] {
		assert_eq!(
			worker
				.recover_ask(async move |_, _| reply)
				.await
				.unwrap_err(),
			UNRESOLVED
		);
		assert!(Slot::lock(&worker.config).unwrap().pending().unwrap() == claim);
	}
}

#[tokio::test]
async fn another_identity_or_vault_cannot_look_up_a_pending_key() {
	let (_dir, worker, client) = fixture();
	let claim = pending(&worker, &client);
	let mut other = worker.saved.clone();
	other.link = Some(format!(
		"quant://link?addr=127.0.0.1:1&fp={}",
		"cd".repeat(32)
	));
	other.save(&worker.config.saved()).unwrap();
	let wrong = restart(&worker.config);
	assert_eq!(
		wrong
			.recover_ask(async |_, _| panic!("sent key to a different vault"))
			.await
			.unwrap_err(),
		CHANGED
	);
	worker.saved.save(&worker.config.saved()).unwrap();
	let path = worker.config.companion_identity();
	fs::remove_file(&path).unwrap();
	let mut replacement = Identity::generate("replacement");
	replacement.client = Some(claim.requester);
	replacement.save(&path).unwrap();
	assert_eq!(
		restart(&worker.config)
			.recover_ask(async |_, _| panic!("used a different signing identity"))
			.await
			.unwrap_err(),
		CHANGED
	);
	assert!(Slot::lock(&worker.config).unwrap().pending().unwrap() == claim);
}

#[tokio::test]
async fn a_late_result_cannot_clear_a_replacement_claim_or_changed_owner() {
	let (_dir, worker, client) = fixture();
	let claim = pending(&worker, &client);
	let replacement = Claim::bound(&client, claim.recipient, CompanionMessageId::new()).unwrap();
	let path = worker.config.data.join("phone.ask.pending");
	let result = worker
		.recover_ask(async |_, _| {
			write_private(&path, &serde_json::to_vec(&replacement).unwrap()).unwrap();
			Ok(matched(&claim))
		})
		.await;
	assert_eq!(result.unwrap_err(), CHANGED);
	let result = worker
		.recover_ask(async |_, _| {
			fs::remove_file(worker.config.companion_identity()).unwrap();
			Ok(matched(&replacement))
		})
		.await;
	assert_eq!(result.unwrap_err(), CHANGED);
	assert!(Slot::lock(&worker.config).unwrap().pending().unwrap() == replacement);
}

#[tokio::test]
async fn failed_claim_write_or_corrupt_storage_never_authorizes_dispatch() {
	let (_dir, mut worker, client) = fixture();
	let slot = Slot::empty(&worker.config).unwrap();
	let path = slot.path.clone();
	create_private(&path, b"").unwrap();
	let draft = format!("m-{}-1", worker.session_nonce);
	let error = worker
		.dispatch_ask(
			&slot,
			&client,
			ClientId::new(),
			"draft".into(),
			&draft,
			async |_, _| panic!("sent despite failed persistence"),
		)
		.await
		.unwrap_err();
	assert_eq!(error, STORAGE);
	drop(slot);
	for bytes in [b"".as_slice(), b"{}", b"malformed"] {
		write_private(&path, bytes).unwrap();
		assert!(
			worker
				.command(Command::RecoverCompanionMessage)
				.await
				.is_err()
		);
		assert_eq!(fs::read(&path).unwrap(), bytes);
		assert!(Slot::empty(&worker.config).is_err());
	}
}

#[tokio::test]
async fn interrupted_send_excludes_other_workers_and_consumes_the_guest_draft() {
	let (_dir, mut worker, client) = fixture();
	let second = restart(&worker.config);
	let slot = Slot::empty(&worker.config).unwrap();
	assert!(Slot::empty(&second.config).is_err());
	let target = ClientId::new();
	let draft = format!("m-{}-1", worker.session_nonce);
	tokio::select! {
		biased;
		_ = worker.dispatch_ask(&slot, &client, target, "draft".into(), &draft, async |_, _| {
			assert!(Slot::lock(&second.config).is_err());
			std::future::pending().await
		}) => panic!("the send should still be waiting"),
		() = std::future::ready(()) => {}
	}
	let claim = slot.pending().unwrap();
	drop(slot);
	assert!(Slot::empty(&second.config).is_err());
	second
		.recover_ask(async |_, _| Ok(matched(&claim)))
		.await
		.unwrap();
	let slot = Slot::empty(&worker.config).unwrap();
	assert_eq!(
		worker
			.dispatch_ask(
				&slot,
				&client,
				target,
				"draft".into(),
				&draft,
				async |_, _| panic!("replayed after recovery")
			)
			.await
			.unwrap_err(),
		STALE
	);
}
