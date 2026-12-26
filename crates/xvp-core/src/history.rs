//! What an output keeps for a viewer who goes back. A replay needs no server, so
//! it does not depend on how long the server keeps its media.

use crate::time::Time;

/// How much to keep behind the playhead. An output that is short of memory can
/// have less.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct History {
    length: Time,
    /// There is no memory for more than this.
    most: Time,
}

/// Decoders and ordinary seeks need this much, whatever a viewer replays.
const LEAST: Time = Time::from_millis(25_000);
/// Without the memory for that, this much stays. Half of it can go at once.
const SCARCE: Time = Time::from_millis(6_000);
/// Media goes in batches of at least this much.
const BATCH: Time = Time::from_millis(10_000);

impl Default for History {
    fn default() -> Self {
        Self::of(LEAST)
    }
}

impl History {
    const fn of(length: Time) -> Self {
        let most = Time::MAX;
        Self { length, most }
    }

    /// Keep 5 to 120 seconds, or 25 unless the application says something else.
    pub fn new(seconds: Option<u32>) -> Option<Self> {
        match seconds {
            None => Some(Self::default()),
            Some(n @ 5..=120) => Some(Self::of(Time::from_millis(i64::from(n) * 1_000))),
            Some(_) => None,
        }
    }

    /// The same if there is no memory for more than this. It counts before anything that
    /// somebody could want back.
    #[must_use]
    pub fn within(self, most: Time) -> Self {
        let most = most.max(SCARCE);
        Self { most, ..self }
    }

    /// How much gathers before it goes.
    fn batch(self) -> Time {
        BATCH.min(self.most.half())
    }

    /// The first position worth keeping.
    pub fn since(self, position: Time) -> Time {
        position - self.length.max(LEAST).min(self.most - self.batch())
    }

    /// Up to where media can go now, if enough has gathered since the last time.
    pub fn release(self, position: Time, released: Time) -> Option<Time> {
        Some(self.since(position)).filter(|until| *until > released + self.batch())
    }

    /// Where a replay that ends at the playhead can start. The output has all of
    /// this stretch, without a hole.
    pub fn start(self, position: Time, first: Time, end: Time) -> Option<Time> {
        let first = first.max(Time::ZERO);
        (first < position && position <= end).then(|| first.max(position - self.length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(seconds: i64) -> Time {
        Time::from_millis(seconds * 1_000)
    }

    #[test]
    fn a_replay_is_no_longer_than_asked_for_even_if_more_is_left() {
        assert_eq!(History::new(Some(4)), None);
        assert_eq!(History::new(Some(121)), None);
        let five = History::new(Some(5)).unwrap();
        let start = |position, first, end| {
            let start = five.start(seconds(position), seconds(first), seconds(end));
            start.map(Time::as_seconds)
        };
        assert_eq!(start(12, 1, 14), Some(7.));
        assert_eq!(start(12, 10, 14), Some(10.));
        assert_eq!(start(12, 10, 12), Some(10.));
        assert_eq!(start(3, -9, 14), Some(0.));
        assert_eq!(start(12, 13, 14), None);
        assert_eq!(start(12, 2, 11), None);
        assert_eq!(start(0, 0, 14), None);
    }

    #[test]
    fn media_goes_in_batches_and_never_what_a_seek_needs() {
        for length in [None, Some(5), Some(25)] {
            let history = History::new(length).unwrap();
            let release =
                |position, released| history.release(seconds(position), seconds(released));
            assert_eq!(release(35, 0), None);
            assert_eq!(release(36, 0), Some(seconds(11)));
            assert_eq!(release(8, 11), None);
        }
        let most = History::new(Some(120)).unwrap();
        assert_eq!(most.release(seconds(130), Time::ZERO), None);
        assert_eq!(most.release(seconds(131), Time::ZERO), Some(seconds(11)));
        assert_eq!(most.release(seconds(133), seconds(11)), None);
    }

    #[test]
    fn a_limit_for_memory_counts_more_than_what_somebody_wants_back() {
        let history = History::new(Some(120)).unwrap();
        let release = |most: i64, position, released| {
            let history = history.within(seconds(most));
            history.release(seconds(position), seconds(released))
        };
        // There is never more than this behind the position.
        assert_eq!(release(30, 30, 0), None);
        assert_eq!(release(30, 31, 0), Some(seconds(11)));
        assert_eq!(release(30, 41, 11), None);
        assert_eq!(release(30, 42, 11), Some(seconds(22)));
        // With less, smaller batches go.
        assert_eq!(release(8, 8, 0), None);
        assert_eq!(release(8, 9, 0), Some(seconds(5)));
        // Some seconds stay even without any memory.
        assert_eq!(release(0, 6, 0), None);
        assert_eq!(release(0, 9, 0), Some(seconds(6)));
        assert_eq!(release(-3, 9, 0), Some(seconds(6)));
        // A lot of it changes nothing.
        assert_eq!(
            release(1_000, 130, 0),
            history.release(seconds(130), Time::ZERO)
        );
        assert_eq!(release(1_000, 131, 0), Some(seconds(11)));
    }
}
