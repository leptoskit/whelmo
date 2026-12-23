use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

macro_rules! uuid_id {
	($(#[$meta:meta])* $name:ident, $prefix:literal) => {
		$(#[$meta])*
		#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
		#[serde(transparent)]
		pub struct $name(pub Uuid);

		impl $name {
			/// A new, time-ordered identifier.
			pub fn new() -> Self {
				Self(Uuid::now_v7())
			}

			/// The prefix used when this id is shown to people.
			pub const PREFIX: &'static str = $prefix;

			/// The underlying 16 UUID bytes.
			pub const fn as_bytes(&self) -> &[u8; 16] {
				self.0.as_bytes()
			}

			/// Reconstruct from 16 raw UUID bytes.
			pub const fn from_bytes(bytes: [u8; 16]) -> Self {
				Self(Uuid::from_bytes(bytes))
			}
		}

		impl Default for $name {
			fn default() -> Self {
				Self::new()
			}
		}

		impl fmt::Display for $name {
			fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
				write!(f, "{}_{}", $prefix, self.0.simple())
			}
		}

		impl FromStr for $name {
			type Err = uuid::Error;

			fn from_str(s: &str) -> Result<Self, Self::Err> {
				let raw = s.strip_prefix(concat!($prefix, "_")).unwrap_or(s);
				Uuid::parse_str(raw).map(Self)
			}
		}
	};
}

uuid_id!(
	/// Identifies one record.
	RecordId,
	"rec"
);
uuid_id!(
	/// Identifies a capturing device: a laptop, a phone, a watch bridge.
	DeviceId,
	"dev"
);
uuid_id!(
	/// Identifies a client (an agent, the CLI, a device) that talks to the
	/// vault.
	ClientId,
	"cli"
);
uuid_id!(
	/// Identifies an access grant.
	GrantId,
	"grt"
);
uuid_id!(
	/// Identifies one claim about the owner.
	ClaimId,
	"clm"
);
uuid_id!(
	/// Identifies one question an agent asked of the vault, with the answer
	/// it gave.
	QuestionId,
	"ques"
);
uuid_id!(
	/// Identifies an owner device: a hardware key enrolled to unlock owner
	/// sessions.
	OwnerDeviceId,
	"owd"
);

impl RecordId {
	/// A deterministic id for an item imported from another tool: a `UUIDv7`
	/// whose timestamp bits come from the event time and whose remaining bits
	/// come from a hash of the source, the source event's id, and the stream,
	/// so importing the same event twice stores it once.
	#[must_use]
	pub fn derived(kind: &str, source_id: &str, at: Timestamp, stream: &str) -> Self {
		let mut hasher = blake3::Hasher::new();
		hasher.update(kind.as_bytes());
		hasher.update(&[0]);
		hasher.update(source_id.as_bytes());
		hasher.update(&[0]);
		hasher.update(stream.as_bytes());
		let hash = hasher.finalize();
		let millis = u64::try_from(at.as_millisecond())
			.unwrap_or(0)
			.min((1u64 << 48) - 1);
		let mut bytes = [0u8; 16];
		bytes[..6].copy_from_slice(&millis.to_be_bytes()[2..]);
		// Version 7, then 12 bits of hash, then the RFC 4122 variant and 62
		// more bits of hash.
		bytes[6] = 0x70 | (hash.as_bytes()[0] & 0x0F);
		bytes[7] = hash.as_bytes()[1];
		bytes[8] = 0x80 | (hash.as_bytes()[2] >> 2);
		bytes[9..].copy_from_slice(&hash.as_bytes()[3..10]);
		Self::from_bytes(bytes)
	}
}

impl DeviceId {
	/// The device that items imported from one of a tool's devices belong to.
	/// Deterministic, so re-imports keep them attached to the same device.
	#[must_use]
	pub fn derived(kind: &str, label: &str) -> Self {
		let id = RecordId::derived(
			kind,
			&format!("device:{label}"),
			Timestamp::UNIX_EPOCH,
			"device",
		);
		Self(id.0)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn ids_round_trip_with_and_without_prefix() {
		let id = RecordId::new();
		let shown = id.to_string();
		assert!(shown.starts_with("rec_"));
		assert_eq!(shown.parse::<RecordId>().unwrap(), id);
		assert_eq!(id.0.to_string().parse::<RecordId>().unwrap(), id);
	}

	#[test]
	fn ids_are_time_ordered() {
		let a = RecordId::new();
		let b = RecordId::new();
		assert!(a < b);
	}
}
