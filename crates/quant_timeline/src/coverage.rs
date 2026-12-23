//! Which stretches of time have been imported already.
//!
//! The same week can be in several exports: a new export from a phone repeats
//! everything the last one had, and an old Takeout covers years the phone's
//! own file has too, with slightly different times. Record ids and batch
//! hashes only catch exact repeats, so the importer also remembers the time it
//! has covered and takes only what falls outside it.

use serde::Deserialize;
use serde::Serialize;

/// Positions closer together than this belong to one covered stretch.
const FIX_GAP_MS: i64 = 30 * 60 * 1000;
/// Visits and trips follow each other closely; only rounding separates them.
const STAY_GAP_MS: i64 = 60 * 1000;

/// Stretches of time, in Unix milliseconds: sorted, apart, ends included.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Spans(Vec<(i64, i64)>);

impl Spans {
	/// The first stretch that ends at or after `at`.
	fn from(&self, at: i64) -> usize {
		self.0.partition_point(|(_, end)| *end < at)
	}

	pub(crate) fn contains(&self, at: i64) -> bool {
		self.0
			.get(self.from(at))
			.is_some_and(|(start, _)| *start <= at)
	}

	/// Whether more than half of `start..=end` is covered.
	pub(crate) fn mostly_covers(&self, start: i64, end: i64) -> bool {
		if start >= end {
			return self.contains(start);
		}
		let covered: i64 = self.0[self.from(start)..]
			.iter()
			.take_while(|(from, _)| *from < end)
			.map(|(from, to)| (*to).min(end) - (*from).max(start))
			.sum();
		covered > (end - start) / 2
	}

	/// Add stretches, joining those closer together than `gap`.
	fn add(&mut self, more: impl Iterator<Item = (i64, i64)>, gap: i64) {
		self.0.extend(more);
		self.0.sort_unstable();
		self.0.dedup_by(|next, open| {
			let joins = next.0 <= open.1.saturating_add(gap);
			if joins {
				open.1 = open.1.max(next.1);
			}
			joins
		});
	}
}

/// The time earlier imports covered. Holds times only, never places.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Coverage {
	/// Visits and trips.
	pub(crate) stays: Spans,
	/// Positions a phone reported.
	pub(crate) raw: Spans,
	/// Positions along a path.
	pub(crate) path: Spans,
}

impl Coverage {
	pub(crate) fn add_stays(&mut self, stays: impl Iterator<Item = (i64, i64)>) {
		self.stays.add(stays, STAY_GAP_MS);
	}

	pub(crate) fn add_raw(&mut self, times: impl Iterator<Item = i64>) {
		self.raw.add(times.map(|at| (at, at)), FIX_GAP_MS);
	}

	pub(crate) fn add_path(&mut self, times: impl Iterator<Item = i64>) {
		self.path.add(times.map(|at| (at, at)), FIX_GAP_MS);
	}

	/// Whether nothing has been covered yet.
	pub fn is_empty(&self) -> bool {
		self == &Self::default()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn spans(list: &[(i64, i64)]) -> Spans {
		let mut spans = Spans::default();
		spans.add(list.iter().copied(), 10);
		spans
	}

	#[test]
	fn stretches_join_when_they_touch_or_nearly_do() {
		assert_eq!(
			spans(&[(100, 200), (0, 50), (205, 300), (120, 150), (311, 320)]),
			Spans(vec![(0, 50), (100, 300), (311, 320)])
		);
		let mut covered = spans(&[(0, 50), (100, 200)]);
		covered.add([(45, 95)].into_iter(), 10);
		assert_eq!(covered, Spans(vec![(0, 200)]));
	}

	#[test]
	fn moments_are_covered_up_to_both_ends() {
		let covered = spans(&[(0, 50), (100, 200)]);
		for at in [0, 25, 50, 100, 200] {
			assert!(covered.contains(at), "{at}");
		}
		for at in [-1, 51, 99, 201] {
			assert!(!covered.contains(at), "{at}");
		}
	}

	#[test]
	fn a_stay_is_covered_when_most_of_it_is() {
		let covered = spans(&[(0, 50), (100, 200)]);
		assert!(covered.mostly_covers(0, 50));
		assert!(covered.mostly_covers(20, 60));
		assert!(covered.mostly_covers(30, 150), "70 of 120");
		assert!(!covered.mostly_covers(50, 100), "it only touches");
		assert!(!covered.mostly_covers(150, 250), "exactly half");
		assert!(!covered.mostly_covers(200, 400));
		assert!(covered.mostly_covers(120, 120), "a moment inside");
		assert!(!covered.mostly_covers(60, 60));
	}

	#[test]
	fn coverage_round_trips_and_reads_older_state() {
		let mut coverage = Coverage::default();
		assert!(coverage.is_empty());
		coverage.add_stays([(5, 9)].into_iter());
		coverage.add_raw([1, 2, 3].into_iter());
		let json = serde_json::to_string(&coverage).unwrap();
		assert_eq!(json, r#"{"stays":[[5,9]],"raw":[[1,3]],"path":[]}"#);
		assert_eq!(serde_json::from_str::<Coverage>(&json).unwrap(), coverage);
		assert!(serde_json::from_str::<Coverage>("{}").unwrap().is_empty());
	}
}
