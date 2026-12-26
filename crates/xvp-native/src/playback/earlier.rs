//! What the segments of a transport stream leave for those behind them.

use super::unpack::Past;
use xvp_core::engine::{RequestId, Track};

/// So many changes of the headers are worth remembering. A quality counts as one.
const KEPT: usize = 32;

/// Where a segment is among all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spot {
    pub track: Track,
    pub quality: usize,
    /// The header that the list names for it.
    pub setup: Option<RequestId>,
    /// Media with another number was recorded apart.
    pub recording: u64,
    /// Counts the segments, and the parts of one.
    pub number: (u64, u16),
}

impl Spot {
    /// Whether the headers of one can count for the other.
    fn is_related(&self, other: &Self) -> bool {
        let start = |spot: &Self| Self {
            number: (0, 0),
            ..*spot
        };
        start(self) == start(other)
    }

    /// Whether this one comes right behind.
    fn follows(&self, other: &Self) -> bool {
        let (number, part) = self.number;
        let before = if part > 0 {
            other.number == (number, part - 1)
        } else {
            Some(other.number.0) == number.checked_sub(1)
        };
        before && self.is_related(other)
    }
}

/// The headers that segments had, and half a frame of sound.
#[derive(Default)]
pub(super) struct Earlier {
    known: Vec<(Spot, Past)>,
    /// The last segment of each track, whose sound can go on in the next.
    last: [Option<(Spot, Past)>; 2],
}

impl Earlier {
    /// What counts for a segment, if anything does.
    pub fn find(&self, spot: Spot) -> Option<&Past> {
        let last = self.last.iter().flatten();
        let mut last = last.filter(|(before, _)| spot.follows(before));
        let last = last.next().map(|(_, past)| past);
        last.or_else(|| self.nearest(spot))
    }

    /// What the nearest segment before this one says, or this one the last time.
    fn nearest(&self, spot: Spot) -> Option<&Past> {
        let known = self.known.iter();
        let before = known.filter(|(at, _)| at.is_related(&spot) && at.number <= spot.number);
        let nearest = before.max_by_key(|(at, _)| at.number);
        nearest.map(|(_, past)| past)
    }

    /// Remember the headers that count from a segment on.
    pub fn learn(&mut self, spot: Spot, past: Past) {
        if self.nearest(spot) == Some(&past) {
            return;
        }
        self.known.retain(|(at, _)| *at != spot);
        if self.known.len() == KEPT {
            self.known.remove(0);
        }
        self.known.push((spot, past));
    }

    /// Take in what a segment leaves that was just converted.
    pub fn follow(&mut self, spot: Spot, past: Past) {
        self.learn(spot, past.apart());
        self.last[super::stream::index(spot.track)] = Some((spot, past));
    }
}
