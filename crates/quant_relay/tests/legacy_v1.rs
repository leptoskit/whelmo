//! Freeze the original v1 daemon's JSON and routes (922eac0). Reuse the key
//! operations, but never use the current handshake writers for legacy traffic.

#![cfg(all(feature = "dial", feature = "server"))]

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use futures_util::SinkExt;
use futures_util::StreamExt;
use quant_relay::Limits;
use quant_relay::RelayKey;
use quant_relay::dial::Dial;
use quant_relay::proto::AcceptAnswer;
use quant_relay::proto::ListenAnswer;
use quant_relay::proto::OpenNotice;
use quant_relay::server::spawn_memory;
use serde::Deserialize;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

#[derive(Deserialize)]
struct LegacyChallenge {
	challenge: String,
}

#[derive(Deserialize)]
struct LegacyOpen {
	open: String,
}

#[test]
fn legacy_v1_notice_readers_agree_with_and_without_the_extension() {
	for (wire, expected) in [
		(r#"{"open":"conn1"}"#, None),
		(
			r#"{"open":"conn1","challenge":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#,
			Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
		),
	] {
		let old: LegacyOpen = serde_json::from_str(wire).unwrap();
		let current: OpenNotice = serde_json::from_str(wire).unwrap();
		assert_eq!(old.open, "conn1");
		assert_eq!(current.open, old.open);
		assert_eq!(current.challenge.as_deref(), expected);
	}
}

#[test]
fn legacy_v1_answers_share_two_required_fields() {
	let wire = r#"{"public_key":"daemon","signature":"proof"}"#;
	let listen: ListenAnswer = serde_json::from_str(wire).unwrap();
	let accept: AcceptAnswer = serde_json::from_str(wire).unwrap();
	assert_eq!(listen.public_key, "daemon");
	assert_eq!(listen.signature, "proof");
	assert_eq!(listen.invite, None);
	assert_eq!(accept.public_key, listen.public_key);
	assert_eq!(accept.signature, listen.signature);
	let expected: serde_json::Value = serde_json::from_str(wire).unwrap();
	assert_eq!(serde_json::to_value(listen).unwrap(), expected);
	assert_eq!(serde_json::to_value(accept).unwrap(), expected);
	for incomplete in [r#"{"public_key":"daemon"}"#, r#"{"signature":"proof"}"#] {
		assert!(serde_json::from_str::<ListenAnswer>(incomplete).is_err());
		assert!(serde_json::from_str::<AcceptAnswer>(incomplete).is_err());
	}
}

async fn text(socket: &mut Dial) -> String {
	let Message::Text(frame) = socket.next().await.unwrap().unwrap() else {
		panic!("expected a v1 JSON text frame");
	};
	frame.to_string()
}

async fn challenge(socket: &mut Dial) -> Vec<u8> {
	let frame: LegacyChallenge = serde_json::from_str(&text(socket).await).unwrap();
	let bytes = URL_SAFE_NO_PAD.decode(frame.challenge).unwrap();
	assert_eq!(bytes.len(), 32);
	bytes
}

fn answer(public_key: &str, signature: &str) -> Message {
	Message::text(format!(
		r#"{{"public_key":"{public_key}","signature":"{signature}"}}"#
	))
}

#[tokio::test]
async fn legacy_v1_headerless_accept_survives_a_malformed_answer() {
	tokio::time::timeout(Duration::from_secs(5), async {
		let (address, _) = spawn_memory(Limits::default()).await.unwrap();
		let host = address.to_string();
		let key = RelayKey::from_seed(&[7; 32]);
		let (mut control, _) = connect_async(format!("ws://{host}/v1/listen"))
			.await
			.unwrap();
		let listen = key.sign_listen(&host, &challenge(&mut control).await);
		control
			.send(answer(&listen.public_key, &listen.signature))
			.await
			.unwrap();

		// The control loop only answers a ping after installing the listener.
		control.send(Message::Ping(Bytes::new())).await.unwrap();
		assert_eq!(
			control.next().await.unwrap().unwrap(),
			Message::Pong(Bytes::new())
		);
		let (mut client, _) = connect_async(format!("ws://{host}/v1/connect/{}", key.rid()))
			.await
			.unwrap();
		let wire = text(&mut control).await;
		let notice: LegacyOpen = serde_json::from_str(&wire).unwrap();
		// Confirm the old reader really did skip a pre-issued challenge.
		let current: OpenNotice = serde_json::from_str(&wire).unwrap();
		assert_eq!(
			URL_SAFE_NO_PAD
				.decode(current.challenge.unwrap())
				.unwrap()
				.len(),
			32
		);
		let url = format!("ws://{host}/v1/accept/{}", notice.open);

		// Missing a required field must not consume the waiting client's slot.
		let (mut malformed, _) = connect_async(url.as_str()).await.unwrap();
		let _ = challenge(&mut malformed).await;
		malformed
			.send(Message::text(r#"{"public_key":"daemon"}"#))
			.await
			.unwrap();
		let Message::Close(Some(close)) = malformed.next().await.unwrap().unwrap() else {
			panic!("malformed accept was not refused");
		};
		assert_eq!(close.reason.as_str(), "relay handshake failed");

		// Reuse that exact connection ID, with no upgrade signature header.
		let (mut daemon, _) = connect_async(url.as_str()).await.unwrap();
		let accept = key.sign_accept(&host, &notice.open, &challenge(&mut daemon).await);
		daemon
			.send(answer(&accept.public_key, &accept.signature))
			.await
			.unwrap();
		let request = Message::binary(vec![0, 1, 255]);
		client.send(request.clone()).await.unwrap();
		assert_eq!(daemon.next().await.unwrap().unwrap(), request);
		let reply = Message::binary(vec![2, 0]);
		daemon.send(reply.clone()).await.unwrap();
		assert_eq!(client.next().await.unwrap().unwrap(), reply);
	})
	.await
	.expect("legacy v1 relay handshake and splice timed out");
}
