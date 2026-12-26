//! How a player lets another one use its halves for a while, such as a film for an ad.
//!
//! There is one display and one sound device. The player that steps aside keeps everything
//! that it has loaded, goes on loading, and hears of all that happens. It only cannot say
//! anything to the halves. When it comes back it gives them the media from its place on once
//! more, so nothing has to be loaded again.

use super::{Director, Heard, Moment, Role, index};
use crate::{
    playback::{Event, Lane},
    render::lane::Message,
};
use xvp_core::time::Time;

impl Director {
    /// Let somebody else talk to the halves, who has to [follow](Self::follow) this one. Take
    /// the [messages](Self::message) before, because there are none until
    /// [`Self::come_back`].
    pub fn step_aside(&mut self, moment: Moment) -> Heard {
        self.goal = self.position(moment);
        self.role = Role::Aside;
        self.messages.clear();
        self.heard()
    }

    /// Talk to the halves again, in the place of the one that did in between. The last picture
    /// of that one stays until there is one of this player. If the viewer wants to play, this
    /// has the number of the last pause.
    ///
    /// The orders for the clock count on from those of the other one.
    pub fn come_back(&mut self, mut before: Heard, plays: Option<u32>, moment: Moment) {
        (self.role, self.offset) = (Role::Front, Time::ZERO);
        self.messages.extend(before.begin(self.goal));
        (self.orders, self.placed) = (before.orders, before.orders);
        (self.steps, self.patience) = (0, None);
        self.renew(before, moment);
        if self.rate > 0. {
            self.order(self.rate, None);
        }
        if let Some(pause) = plays {
            self.send(Lane::Picture, Message::Release(pause));
        }
    }

    /// Give the halves the media from the goal on once more. They have heard this from others.
    pub(super) fn renew(&mut self, before: Heard, moment: Moment) {
        for (side, flushes) in self.sides.iter_mut().zip(before.flushes) {
            side.flushes = flushes;
            (side.is_hungry, side.dry) = (false, None);
        }
        if let Some(latency) = before.latency {
            self.latency(latency);
        }
        if self.spared != before.spared {
            self.spared = before.spared;
            self.prefer(moment);
        }
        for lane in Lane::ALL {
            // What they had is gone. If the player has begun anew since then, it knows.
            if std::mem::take(&mut self.sides[index(lane)].has_some) {
                self.tell(Event::Lost(lane), moment);
            }
        }
        // Not before the player knows it of both, or one of them would go on where it was.
        for lane in Lane::ALL {
            self.supply(lane);
        }
    }
}
