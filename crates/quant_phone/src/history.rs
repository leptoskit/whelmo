//! Which stretch of older health data to read next.
//!
//! The phone follows new health data through the store's own list of
//! changes. That list starts when the owner allows access, so everything
//! recorded before then has to be read separately. Each data type walks
//! backwards on its own, newest first, until it reaches the oldest data the
//! store may show. A type the owner allows later starts its own walk, and a
//! read that fails is asked for again with the same bounds, so its pages come
//! out the same and the vault keeps one copy.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::Serialize;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// 1 January 2010, before phones kept health data. A fixed date rather than
/// an age, so the last stretch has the same bounds when it is tried again.
const OLDEST_MS: i64 = 1_262_304_000_000;
/// What Health Connect shows without the permission for past data: the 30
/// days before access was first given.
const RECENT_MS: i64 = 30 * DAY_MS;
/// The longest stretch read at once, for types with little or no data.
const LONGEST_DAYS: i64 = 366;
/// Fewer samples than this and the next stretch is twice as long.
const FEW: u64 = 400;
/// More samples than this and the next stretch is half as long.
const MANY: u64 = 4_000;

/// How far back each health data type has been read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
	/// Whether the store shows data of any age.
	#[serde(default)]
	full: bool,
	/// Progress by the health plugin's data type code.
	#[serde(default)]
	types: BTreeMap<u32, Mark>,
}

/// How far back one data type has been read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
	/// Where the walk started. The store's changes cover everything after it.
	started_ms: i64,
	/// Everything from here to `started_ms` has been read.
	from_ms: i64,
	/// How long the next stretch is.
	span_days: i64,
	/// Whether any sample turned up on the way.
	found: bool,
	/// When the walk reached the oldest data it may read.
	finished_ms: Option<i64>,
}

/// One stretch to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
	/// The health plugin's data type code.
	pub data_type: u32,
	/// From, inclusive, in Unix milliseconds.
	pub since_ms: i64,
	/// To, exclusive, in Unix milliseconds.
	pub until_ms: i64,
}

/// How the walk stands, for the owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
	/// Every type has been read back to here, in Unix milliseconds.
	Reading(i64),
	/// Everything the store shows has been read.
	Done {
		/// Whether that is data of any age, or the last 30 days only.
		full: bool,
	},
}

impl History {
	/// Start a walk at `now_ms` for each type in the `types` mask that has
	/// none.
	pub fn start(&mut self, types: u32, now_ms: i64) {
		for data_type in (0..u32::BITS).filter(|code| types & (1 << code) != 0) {
			self.types.entry(data_type).or_insert(Mark {
				started_ms: now_ms,
				from_ms: now_ms,
				span_days: 1,
				found: false,
				finished_ms: None,
			});
		}
	}

	/// Remember whether the store shows data of any age. Allowing past data
	/// later carries on from where the walk stopped.
	pub fn set_full(&mut self, full: bool) -> bool {
		std::mem::replace(&mut self.full, full) != full
	}

	/// The next stretch among `types`, from the type that is furthest behind.
	///
	/// A store that hides refused access answers like an empty one, so a walk
	/// that found nothing is repeated a day later in case access was given
	/// since.
	pub fn next(&self, types: u32, now_ms: i64) -> Option<Stretch> {
		self.types
			.iter()
			.filter(|(code, _)| types.checked_shr(**code).is_some_and(|bits| bits & 1 == 1))
			.map(|(code, mark)| {
				let again = !mark.found
					&& mark
						.finished_ms
						.is_some_and(|finished| now_ms - finished >= DAY_MS);
				let until_ms = if again { mark.started_ms } else { mark.from_ms };
				(*code, mark, until_ms, self.oldest(mark))
			})
			.filter(|(_, _, until_ms, oldest)| until_ms > oldest)
			.max_by_key(|(code, _, until_ms, _)| (*until_ms, std::cmp::Reverse(*code)))
			.map(|(data_type, mark, until_ms, oldest)| {
				Stretch {
					data_type,
					since_ms: (until_ms - mark.span_days * DAY_MS).max(oldest),
					until_ms,
				}
			})
	}

	/// Note that a type has been read back to `since_ms`, finding `samples`.
	/// Answers whether anything changed.
	pub fn read(&mut self, data_type: u32, since_ms: i64, samples: u64, now_ms: i64) -> bool {
		let Some(oldest) = self.types.get(&data_type).map(|mark| self.oldest(mark)) else {
			return false;
		};
		let Some(mark) = self.types.get_mut(&data_type) else {
			return false;
		};
		if since_ms >= mark.started_ms || since_ms < oldest {
			return false;
		}
		mark.from_ms = since_ms;
		mark.found |= samples > 0;
		mark.finished_ms = (since_ms == oldest).then_some(now_ms);
		if samples < FEW {
			mark.span_days = (mark.span_days * 2).min(LONGEST_DAYS);
		} else if samples > MANY {
			mark.span_days = (mark.span_days / 2).max(1);
		}
		true
	}

	/// Note that the store holds samples of these types.
	pub fn found(&mut self, types: u32) {
		for (code, mark) in &mut self.types {
			mark.found |= types.checked_shr(*code).is_some_and(|bits| bits & 1 == 1);
		}
	}

	/// Whether the store holds any samples of a type.
	pub fn supplies(&self, data_type: u32) -> bool {
		self.types.get(&data_type).is_some_and(|mark| mark.found)
	}

	/// Whether a changed sample that starts at `start_ms` still lies ahead of
	/// its type's walk, which will read it. Taking it from the changes too
	/// would count it twice.
	pub fn will_read(&self, data_type: u32, start_ms: i64) -> bool {
		self.types
			.get(&data_type)
			.is_some_and(|mark| start_ms < mark.from_ms && start_ms >= self.oldest(mark))
	}

	/// How the walk stands, once it has started.
	pub fn progress(&self) -> Option<Progress> {
		if self.types.is_empty() {
			return None;
		}
		let behind = self
			.types
			.values()
			.filter(|mark| mark.from_ms > self.oldest(mark))
			.map(|mark| mark.from_ms)
			.max();
		if let Some(from_ms) = behind {
			return Some(Progress::Reading(from_ms));
		}
		self.types
			.values()
			.any(|mark| mark.found)
			.then_some(Progress::Done { full: self.full })
	}

	/// The oldest data the store shows for a walk.
	fn oldest(&self, mark: &Mark) -> i64 {
		if self.full {
			OLDEST_MS
		} else {
			mark.started_ms - RECENT_MS
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const NOW: i64 = 1_766_400_000_000;
	const STEPS: u32 = 4;
	const SLEEP: u32 = 5;
	const BOTH: u32 = 1 << STEPS | 1 << SLEEP;

	fn walk(history: &mut History, types: u32, samples: impl Fn(&Stretch) -> u64) -> Vec<Stretch> {
		let mut read = Vec::new();
		while let Some(stretch) = history.next(types, NOW) {
			assert!(stretch.since_ms < stretch.until_ms);
			let found = samples(&stretch);
			assert!(history.read(stretch.data_type, stretch.since_ms, found, NOW));
			read.push(stretch);
			assert!(read.len() < 20_000, "the walk must end");
		}
		read
	}

	#[test]
	fn every_day_is_read_exactly_once_and_newest_first() {
		let mut history = History::default();
		history.set_full(true);
		history.start(BOTH, NOW);
		let read = walk(&mut history, BOTH, |stretch| {
			if stretch.data_type == STEPS { 1_000 } else { 0 }
		});
		for code in [STEPS, SLEEP] {
			let mut until = NOW;
			for stretch in read.iter().filter(|stretch| stretch.data_type == code) {
				assert_eq!(stretch.until_ms, until);
				until = stretch.since_ms;
			}
			assert_eq!(until, OLDEST_MS);
		}
		assert_eq!(history.progress(), Some(Progress::Done { full: true }));
	}

	#[test]
	fn an_empty_type_costs_few_reads() {
		let mut history = History::default();
		history.set_full(true);
		history.start(1 << SLEEP, NOW);
		assert!(walk(&mut history, BOTH, |_| 0).len() < 30);
	}

	#[test]
	fn busy_stretches_get_shorter_and_quiet_ones_longer() {
		let mut history = History::default();
		history.set_full(true);
		history.start(1 << STEPS, NOW);
		let days = |history: &History| {
			let stretch = history.next(BOTH, NOW).unwrap();
			(stretch.until_ms - stretch.since_ms) / DAY_MS
		};
		let read = |history: &mut History, samples| {
			let stretch = history.next(BOTH, NOW).unwrap();
			assert!(history.read(STEPS, stretch.since_ms, samples, NOW));
		};
		assert_eq!(days(&history), 1);
		read(&mut history, 0);
		read(&mut history, 0);
		assert_eq!(days(&history), 4);
		read(&mut history, 1_000);
		assert_eq!(days(&history), 4);
		read(&mut history, 10_000);
		assert_eq!(days(&history), 2);
	}

	#[test]
	fn a_stretch_that_was_not_read_is_asked_for_again_unchanged() {
		let mut history = History::default();
		history.start(1 << STEPS, NOW);
		let first = history.next(BOTH, NOW);
		assert_eq!(history.next(BOTH, NOW + DAY_MS / 2), first);
		let kept: History =
			serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
		assert_eq!(kept.next(BOTH, NOW), first);
	}

	#[test]
	fn allowing_past_data_later_carries_on_from_30_days_back() {
		let mut history = History::default();
		history.start(1 << STEPS, NOW);
		walk(&mut history, BOTH, |_| 50);
		assert_eq!(history.progress(), Some(Progress::Done { full: false }));
		assert!(history.set_full(true));
		assert_eq!(history.next(BOTH, NOW).unwrap().until_ms, NOW - 30 * DAY_MS);
		assert_eq!(
			history.progress(),
			Some(Progress::Reading(NOW - 30 * DAY_MS))
		);
	}

	#[test]
	fn a_type_allowed_later_gets_its_own_walk() {
		let mut history = History::default();
		history.start(1 << STEPS, NOW);
		walk(&mut history, BOTH, |_| 50);
		let later = NOW + 3 * DAY_MS;
		history.start(BOTH, later);
		let next = history.next(BOTH, later).unwrap();
		assert_eq!((next.data_type, next.until_ms), (SLEEP, later));
	}

	#[test]
	fn a_type_that_is_no_longer_allowed_waits() {
		let mut history = History::default();
		history.start(BOTH, NOW);
		assert_eq!(history.next(1 << SLEEP, NOW).unwrap().data_type, SLEEP);
		assert_eq!(history.next(0, NOW), None);
	}

	#[test]
	fn a_walk_that_found_nothing_is_repeated_a_day_later() {
		let mut history = History::default();
		history.set_full(true);
		history.start(BOTH, NOW);
		walk(&mut history, BOTH, |stretch| {
			u64::from(stretch.data_type == STEPS)
		});
		assert_eq!(history.next(BOTH, NOW + DAY_MS / 2), None);
		let again = history.next(BOTH, NOW + DAY_MS).unwrap();
		assert_eq!((again.data_type, again.until_ms), (SLEEP, NOW));
	}

	#[test]
	fn changed_samples_the_walk_will_reach_are_left_to_it() {
		let mut history = History::default();
		assert!(!history.will_read(STEPS, NOW));
		history.start(1 << STEPS, NOW);
		assert!(history.will_read(STEPS, NOW - 1));
		assert!(!history.will_read(STEPS, NOW));
		assert!(!history.will_read(SLEEP, NOW - 1));
		// Older than the store shows: only the change itself brings it.
		assert!(!history.will_read(STEPS, NOW - 31 * DAY_MS));
		walk(&mut history, BOTH, |_| 1);
		assert!(!history.will_read(STEPS, NOW - 1));
	}

	#[test]
	fn a_reply_that_does_not_fit_the_walk_changes_nothing() {
		let mut history = History::default();
		history.start(1 << STEPS, NOW);
		let before = history.clone();
		assert!(!history.read(SLEEP, NOW - DAY_MS, 1, NOW));
		assert!(!history.read(STEPS, NOW, 1, NOW));
		assert!(!history.read(STEPS, NOW - 31 * DAY_MS, 1, NOW));
		assert_eq!(history, before);
	}
}
