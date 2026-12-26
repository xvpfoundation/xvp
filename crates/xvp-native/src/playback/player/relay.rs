//! What a platform has to know to let one source follow another without a gap.
//!
//! Each source has a player. The platform keeps its clock and its outputs for both: it opens
//! the second one when the first [is ending](Player::is_ending), gives its media to the outputs
//! right behind that of the first, and lets it take over once the clock is there.

use super::{HOLE, Output, Player, Show};
use crate::playback::Lane;
use xvp_core::{stream::State, time::Time};

/// Get ready what comes next this long before the end. A slow server needs some seconds, and
/// whoever changes their mind before that has loaded nothing in vain.
const SOON: Time = Time::from_millis(10_000);
/// A source that is this close to its end is not over yet.
const BRIM: Time = Time::from_millis(10);

impl Player {
    /// Begin with what the player before this one knows about the connection, if both play a
    /// stream. Otherwise each stream of a queue begins in the lowest quality. Call this
    /// before the first event.
    pub fn expect(&mut self, before: &Self) {
        let Some(Show::Stream(stream)) = &before.show else {
            return;
        };
        let from = server(&before.source.address).filter(|_| !before.source.nearby);
        let Some((from, speed)) = from.zip(stream.known()) else {
            return;
        };
        self.expected = if server(&self.source.address) == Some(from) {
            speed.hand_on()
        } else {
            speed.hand_on_elsewhere()
        };
    }

    /// Whether it is time to open what comes after this source. It is over soon, and all that is
    /// left of it is here, so the next one takes nothing away from it. After that it is no
    /// longer time only if the viewer goes far enough back.
    pub fn is_ending(&self) -> bool {
        self.is_ending
    }

    /// The same if the viewer wants to stop at this time.
    pub fn is_ending_by(&self, stop: Option<Time>) -> bool {
        let end = self.finite_end();
        match stop.filter(|stop| end.is_none_or(|end| *stop < end)) {
            Some(stop) => self.is_near(stop) && self.has_all_until(stop),
            None => self.is_ending,
        }
    }

    pub(super) fn look_ahead(&mut self) {
        // Nobody knows for a moment when the source opens again.
        let Some(timeline) = self.timeline else {
            return;
        };
        let end = timeline.end;
        self.is_ending =
            !timeline.live && self.is_near(end) && (self.is_ending || self.has_all_until(end));
    }

    fn is_near(&self, end: Time) -> bool {
        (end - self.position).as_seconds() / self.rate.max(1.0) <= SOON.as_seconds()
    }

    fn has_all_until(&self, end: Time) -> bool {
        let is_here =
            |output: &Output| output.ended || end <= output.shelf.reaches(self.position) + HOLE;
        let mut used = self.outputs.iter().filter(|output| output.used);
        self.loaded && used.all(is_here)
    }

    /// Where the media of this source is over, if all of it is known and nothing else plays
    /// after it, such as an ad. Something else can follow right there. The source can say that
    /// it ends later, but the player skips that rest anyway, also if nothing follows.
    pub fn exit(&self) -> Option<Time> {
        let end = self.finite_end()?;
        let is_moving = self.seeking.is_some() || self.session.state() == State::Ended;
        let is_known = |lane: &Lane| {
            let output = &self.outputs[super::index(*lane)];
            output.ended || !output.used && !self.choices.has(*lane)
        };
        if self.over || !self.loaded || is_moving || !Lane::ALL.iter().all(is_known) {
            return None;
        }
        if self.has_ad_left() {
            return None;
        }
        let last = self.outputs.iter().filter(|output| output.used);
        let last = last.filter_map(|output| output.shelf.end()).max()?;
        // Media that the timeline cuts off would run into what follows.
        (last <= end + HOLE).then_some(last)
    }

    /// Whether something else follows at the exit now. Then this source is not over before that
    /// takes over, and the clock goes on.
    pub fn set_followed(&mut self, is_followed: bool) {
        let exit = self.exit().filter(|_| is_followed);
        let last = exit.zip(self.finite_end());
        self.brim = last.map(|(exit, end)| exit.min(end) - BRIM);
    }

    /// Where this source begins, if it can follow another one as soon as the viewer wants it to
    /// play. A live show has moved on by then, and an ad comes first.
    pub fn entrance(&self) -> Option<Time> {
        self.finite_end()?;
        let waits = !self.is_primed() || !self.placed || self.seeking.is_some();
        let has_break = self.source.breaks && self.intermission.is_due(self.position);
        (!self.over && !waits && !has_break).then_some(self.position)
    }

    fn finite_end(&self) -> Option<Time> {
        let timeline = self.timeline.filter(|timeline| !timeline.live);
        timeline.map(|timeline| timeline.end)
    }
}

/// Which server an address is about. None if the application has the bytes itself.
fn server(address: &str) -> Option<&str> {
    let (scheme, rest) = address.split_once("://")?;
    let is_network = ["http", "https"]
        .iter()
        .any(|name| scheme.eq_ignore_ascii_case(name));
    rest.split(['/', '?', '#']).next().filter(|_| is_network)
}
