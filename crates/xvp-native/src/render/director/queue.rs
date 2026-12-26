//! How a player follows another one without a gap.
//!
//! The halves have one timeline, and decode some time ahead. So the packets of the second
//! player come right behind the last ones of the first, moved by where that one ends. To the
//! halves both are one film. The first player still says how time goes until playback has come
//! to the border, and the second one goes on from there. Nothing stops for that, nothing is
//! emptied, and no order says at which moment it has to be.
//!
//! Until then the first one can still change its mind, for example because the viewer goes
//! back. Then the halves forget all of it, and the second player waits as before.

use super::{Director, Heard, Moment, Role, index};
use crate::{
    playback::{Event, Lane},
    render::lane::Message,
};
use std::time::Duration;
use xvp_core::time::Time;

/// A player says that it has ended when there is less left than two milliseconds. The next one
/// has to be faster, or the clock stops.
const EDGE: Time = Time::from_millis(4);
/// Two pictures of one place are not further apart than this.
const SLIP: Time = Time::from_millis(1);

impl Director {
    /// Let another player follow this one without a gap, if `may` says so. Call this after
    /// everything that happens to one of them, before anybody takes the
    /// [messages](Self::message). Those of the other one come behind the ones of this.
    ///
    /// Each half gets it once this one has handed out all of its media. If a half has to forget
    /// what it has, it gets the end of this one again before the other one follows. If the
    /// other one may not follow any more, it waits again.
    pub fn lead(&mut self, next: &mut Self, may: bool, moment: Moment) {
        // None of the orders so far was one of the other player, so it is still at its start.
        let waits = Moment {
            orders: 0,
            ..moment
        };
        if let Role::Behind { joined, placed } = next.role {
            let border = next.goal + next.offset;
            let mut is_well = may && self.border().is_none_or(|own| own == border);
            for lane in Lane::ALL {
                let Some(flushes) = joined[index(lane)] else {
                    continue;
                };
                // It wants to begin with something else now.
                is_well &= next.sides[index(lane)].flushes == flushes;
                let side = &self.sides[index(lane)];
                if side.flushes != flushes {
                    next.fall_back(lane, waits);
                } else if !side.has_some {
                    // The viewer went somewhere else, and this one had nothing there to forget.
                    is_well &= self.placed == placed;
                }
            }
            let is_gone = !Lane::ALL.iter().any(|lane| next.has_joined(*lane));
            if is_gone || !is_well {
                next.step_back(waits);
            }
            if !is_gone && !is_well {
                self.begin_anew(moment);
            }
        }
        if !may || !next.player.is_primed() || next.end.is_none() {
            return;
        }
        let Some(border) = self.border() else {
            return;
        };
        let is_through = |lane| self.player.is_through(lane) || self.player.is_unused(lane);
        let is_through = Lane::ALL.map(is_through);
        if !is_through.contains(&true) {
            return;
        }
        if !next.is_behind() {
            next.line_up(border, &self.heard(), self.placed, waits);
        }
        for (lane, is_through) in Lane::ALL.into_iter().zip(is_through) {
            if is_through && next.join(lane, self.sides[index(lane)].flushes) {
                // The decoder goes on with the next film, so this is not the end.
                let is_end = |message: &Message| matches!(message, Message::Dry { .. });
                self.messages
                    .retain(|(other, message)| *other != lane || !is_end(message));
            }
        }
    }

    /// Whether the packets of this player come behind those of another one.
    pub const fn is_behind(&self) -> bool {
        matches!(self.role, Role::Behind { .. })
    }

    /// How things are for this player, as long as the next one is [behind](Self::is_behind) it.
    /// It does not get to hear that it is over, because it would stop the clock.
    pub fn within(&self, next: &Self, moment: Moment) -> Moment {
        let position = moment.position.min(self.edge(next));
        Moment { position, ..moment }
    }

    /// Whether playback has come to the player [behind](Self::is_behind) this one. `seen` is
    /// the time of the last picture that the display got. During a pause it has to be one of
    /// the next player, because no other one comes.
    pub fn has_passed(&self, next: &Self, moment: Moment, seen: Option<Time>) -> bool {
        moment.orders >= self.placed
            && moment.position >= self.edge(next)
            && (self.rate > 0. || next.is_seen(seen))
    }

    /// When that will be so.
    pub fn passes(&self, next: &Self, moment: Moment) -> Option<Duration> {
        let left = (self.edge(next) - moment.position).max(Time::ZERO);
        let left = (self.rate > 0.).then(|| left.as_seconds() / self.rate)?;
        Some(moment.now + Duration::try_from_secs_f64(left).ok()?)
    }

    /// Say how time goes from now on, because playback has [passed](Self::has_passed) the end
    /// of the player before. If the viewer wants to play, this has the number of the last
    /// pause. `seen` is the time of the last picture that the display got, and `landed` how
    /// many orders there were by then.
    pub fn take_over(
        &mut self,
        before: &Self,
        plays: Option<u32>,
        (seen, landed): (Option<Time>, u32),
        moment: Moment,
    ) {
        let joined = Lane::ALL.map(|lane| self.has_joined(lane));
        self.role = Role::Front;
        (self.orders, self.rate) = (before.orders, 0.);
        for (lane, has_joined) in Lane::ALL.into_iter().zip(joined) {
            if !has_joined {
                // It did not want what is left of the player before, for example because there
                // is no window for the pictures.
                self.sides[index(lane)].flushes = before.sides[index(lane)].flushes;
                self.flush(lane);
            }
        }
        self.placed = if self.is_seen(seen) {
            landed
        } else {
            self.orders + 1
        };
        if let Some(pause) = plays {
            self.play(pause, moment);
        }
        // The clock runs already, as the player before wanted it. An order that changes nothing
        // tells when a picture is one of this player.
        if self.rate != before.rate || self.orders < self.placed {
            self.order(self.rate, None);
        }
    }

    /// Where this ends for the halves. None if nobody can say that exactly.
    fn border(&self) -> Option<Time> {
        Some(self.player.exit()? + self.offset)
    }

    /// Whether the display has a picture of this player.
    fn is_seen(&self, seen: Option<Time>) -> bool {
        seen.is_some_and(|seen| seen + SLIP >= self.goal + self.offset)
    }

    /// From here on, playback belongs to the player behind this one.
    fn edge(&self, next: &Self) -> Time {
        let border = next.goal + next.offset;
        let end = self.end.map_or(border, |end| end + self.offset);
        border.min(end) - EDGE
    }

    /// Get ready to come behind somebody else, who ends at the border.
    fn line_up(&mut self, border: Time, before: &Heard, placed: u32, moment: Moment) {
        if let Some(latency) = before.latency {
            self.latency(latency);
        }
        if self.spared != before.spared {
            self.spared = before.spared;
            self.prefer(moment);
        }
        let joined = [None; 2];
        self.role = Role::Behind { joined, placed };
        self.offset = border - self.goal;
        self.messages.clear();
        for lane in Lane::ALL {
            self.fall_back(lane, moment);
        }
    }

    /// Whether a half has got all of the player before. What it wants from now on is of this
    /// one.
    pub fn has_joined(&self, lane: Lane) -> bool {
        matches!(self.role, Role::Behind { joined, .. } if joined[index(lane)].is_some())
    }

    /// Give a half everything, which has forgotten what it had so many times. False if it has
    /// that already.
    fn join(&mut self, lane: Lane, flushes: u32) -> bool {
        let Role::Behind { joined, .. } = &mut self.role else {
            return false;
        };
        if joined[index(lane)].replace(flushes).is_some() {
            return false;
        }
        let side = &mut self.sides[index(lane)];
        (side.flushes, side.dry) = (flushes, None);
        self.supply(lane);
        true
    }

    /// A half has nothing of this player any more. It gets everything once more when this
    /// [joins](Self::join) it.
    fn fall_back(&mut self, lane: Lane, moment: Moment) {
        if let Role::Behind { joined, .. } = &mut self.role {
            joined[index(lane)] = None;
        }
        self.messages.retain(|(other, _)| *other != lane);
        if std::mem::take(&mut self.sides[index(lane)].has_some) {
            self.tell(Event::Lost(lane), moment);
        }
    }

    /// Wait again until it is time to [follow](Self::follow).
    fn step_back(&mut self, moment: Moment) {
        (self.role, self.offset) = (Role::Front, Time::ZERO);
        self.messages.clear();
        (self.orders, self.placed) = (0, 0);
        self.order(0., Some(self.goal));
        let mut before = self.heard();
        before.flushes = [0; 2];
        self.renew(before, moment);
    }

    /// The halves have something that nobody wants any more. They forget all of it, and go on
    /// from the same place.
    fn begin_anew(&mut self, moment: Moment) {
        self.goal = self.position(moment);
        let steps = (self.steps, self.patience);
        self.come_back(self.heard(), None, moment);
        (self.steps, self.patience) = steps;
    }
}
