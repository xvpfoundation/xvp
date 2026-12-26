//! What to load for a reader that nobody can ask where it goes next.
//!
//! One that reads on gets ever larger pieces, before it needs them. One that jumps, to an
//! index or in search of a moment, first gets little, because it can jump again. Some
//! megabytes of where it was lately stay here, since readers come back.

use crate::playback::{
    Reason,
    film::{
        playing::{NEAR, SMALL},
        reads::{FIRST, LONG, MOST, Reads},
    },
    source::Outbox,
};
use std::time::Duration;
use xvp_core::memory::Memory;

/// The first read behind a jump.
const JUMP: u64 = 128 * 1024;
/// A request for less than this is not worth its way.
const LEAST: u64 = 64 * 1024;
/// The most to keep of where the reader was, and in how many places.
const KEPT: u64 = 16 * 1024 * 1024;
const PLACES: usize = 32;

/// Where the reader is.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub at: u64,
    /// How many bytes it waits for.
    pub lacks: Option<usize>,
}

/// See the [module](self).
pub struct Trail {
    place: u64,
    /// The end of the last request.
    next: u64,
    /// How much should be ahead of the reader.
    amount: u64,
    /// The stretches that the reader used, the latest at the end.
    uses: Vec<(u64, u64)>,
    /// How much to keep of them.
    kept: u64,
}

impl Trail {
    pub fn new(memory: Option<Memory>) -> Self {
        let mut trail = Self {
            place: 0,
            next: 0,
            amount: FIRST,
            uses: vec![(0, 0)],
            kept: KEPT,
        };
        trail.limit(memory);
        trail
    }

    /// Take no more memory than this from now on.
    pub fn limit(&mut self, memory: Option<Memory>) {
        self.kept = memory.map_or(KEPT, |memory| memory.behind().min(KEPT));
    }

    /// Load what the reader needs, and more if it should read on. Behind the place that this
    /// gives, there is something to load again. `opens` tells that the reader finds out
    /// what is in the file.
    pub fn follow(
        &mut self,
        place: Place,
        (filling, opens): (bool, bool),
        reads: &mut Reads,
        now: Duration,
        out: &mut Outbox,
    ) -> u64 {
        let Place { at, lacks } = place;
        let size = reads.size().unwrap_or(u64::MAX);
        self.note(at, reads);
        let mut edge = reads.frontier(at);
        if edge == at && at != self.next && at < size {
            self.amount = JUMP;
            reads.retain(out, |_, from, end| {
                // A reader that opens a file comes back to its beginning.
                let little = opens && end - from <= LONG;
                little || at < end && from < at + NEAR
            });
            edge = reads.frontier(at);
        }
        let flights = reads.count(Reason::Media);
        let free = flights == 0 || edge == at || flights == 1 && reads.is_nearly_done();
        let needs = filling || lacks.is_some();
        if needs && free && edge < size && edge - at < self.amount / 2 {
            let end = (at + self.amount.max(lacks.unwrap_or_default() as u64)).max(edge + LEAST);
            // The last bit comes with the rest.
            let end = if size.saturating_sub(end) < LEAST {
                size
            } else {
                end
            };
            reads.read(edge, end, Reason::Media, now, out);
            self.next = end;
            self.amount = (self.amount * 2).min(MOST);
            edge = reads.frontier(at);
        }
        if filling && free && edge < size {
            edge.saturating_sub(self.amount / 2)
        } else {
            u64::MAX
        }
    }

    /// Remember where the reader is.
    fn note(&mut self, at: u64, reads: &Reads) {
        let near = |used: &(u64, u64)| used.0 <= at && at <= used.1 + NEAR;
        if self.uses.last().is_some_and(near) {
            if let Some(last) = self.uses.last_mut() {
                last.1 = last.1.max(at);
            }
        } else {
            // What is ahead of the last place is of use when the reader comes back there.
            let ahead = reads.reach(self.place);
            if let Some(last) = self.uses.last_mut() {
                last.1 = last.1.max(ahead);
            }
            let known = self.uses.iter().position(near);
            let known = known.map(|known| self.uses.remove(known));
            let (from, end) = known.unwrap_or((at, at));
            self.uses.push((from, end.max(at)));
            if self.uses.len() > PLACES {
                self.uses.remove(0);
            }
        }
        self.place = at;
    }

    /// Let go of the bytes that nobody is likely to need.
    pub fn let_go(&self, nearby: bool, reads: &mut Reads) {
        if !nearby && reads.size().is_some_and(|size| size <= SMALL) {
            return;
        }
        let mut left = self.kept;
        let mut needs = vec![(self.place, reads.frontier(self.place).max(self.place + 1))];
        for (from, end) in self.uses.iter().rev() {
            let from = (*from).max(end.saturating_sub(left));
            needs.push((from, *end));
            left -= end - from;
            if left == 0 {
                break;
            }
        }
        reads.hold(&needs, None);
    }
}
