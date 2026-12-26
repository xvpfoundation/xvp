//! What a decoder gets, and when it has to start over.
//!
//! A decoder takes one packet after the other and gives out what it makes of them later.
//! Between two recordings it has to give out everything that it still holds and forget the
//! rest, and for another kind of media there has to be another one. All of that takes time,
//! so it happens while the pictures and the sound from before are still waiting for their
//! moment.

use crate::playback::{Format, Packet};
use std::{collections::VecDeque, sync::Arc};
use xvp_core::time::Time;

/// Ask for more once there is less than this. The packets lie in the memory of the player
/// anyway, but as long as they are here, it cannot let go of them.
const LITTLE: Time = Time::from_millis(500);
/// A decoder gets so many packets again at most, for one picture that comes out early.
const FEW: usize = 8;

/// What the decoder should do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// There is none. Open one for [`Intake::front`].
    Open,
    /// Take the next packet, see [`Intake::feed`].
    Feed,
    /// Give out everything that is left. No packet follows for now.
    Drain,
    /// Forget everything.
    Flush,
    /// Go away. What comes next is for another one.
    Close,
}

/// How a packet goes together with the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    /// The decoder goes on with it.
    On,
    /// The decoder can take it once it has forgotten the ones before.
    Anew,
    /// Only another decoder can.
    Other,
}

/// What the player said last about its packets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Supply {
    /// Nothing since the start, or since it took everything back.
    #[default]
    None,
    /// There are more.
    More,
    /// There are no more for now.
    Dry,
    /// There are no more at all.
    Ended,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Closed,
    Opening,
    /// It works. `fed` tells whether it got something since it was opened or flushed.
    Open {
        fed: bool,
    },
    /// It gives out what it has left.
    Draining,
    /// It has given out everything, and takes nothing before it is flushed.
    Drained,
    /// It has packets that nobody wants any more.
    Stale,
}

/// Packets on their way into a decoder.
#[derive(Debug, Default)]
pub struct Intake {
    queue: VecDeque<Packet>,
    supply: Supply,
    state: State,
    /// What the decoder got last, or was opened for.
    format: Option<Arc<Format>>,
    /// The first packets that it got since it was empty, as long as they are few.
    first: Vec<Packet>,
    /// The last one of them is a picture that somebody waits for. Decoders hold pictures
    /// back until there are more packets, and that can take a second here.
    is_glimpse: bool,
}

impl Intake {
    // From the player.

    /// The player has handed out a packet.
    pub fn supply(&mut self, packet: Packet) {
        self.supply = Supply::More;
        self.queue.push_back(packet);
    }

    /// It has no more packets for now, or none at all.
    pub fn stop(&mut self, ended: bool) {
        self.supply = if ended { Supply::Ended } else { Supply::Dry };
    }

    /// No decoder can do anything with packets of such formats.
    pub fn leave_out(&mut self, is_odd: impl Fn(&Format) -> bool) {
        self.queue.retain(|packet| !is_odd(&packet.format));
    }

    /// It took everything back.
    pub fn clear(&mut self) {
        self.queue.clear();
        self.supply = Supply::None;
        self.forget();
        self.state = match self.state {
            State::Open { fed: true } | State::Draining | State::Drained => State::Stale,
            state => state,
        };
    }

    /// Whether the player should hand out packets, if it has any.
    pub fn is_hungry(&self, position: Time) -> bool {
        self.length() < LITTLE || self.ends_before(position)
    }

    /// A decoder that is far behind can only catch up if it gets to see what is due now.
    fn ends_before(&self, position: Time) -> bool {
        let last = self.queue.back();
        last.is_some_and(|last| last.present < position)
    }

    fn length(&self) -> Time {
        match (self.queue.front(), self.queue.back()) {
            (Some(first), Some(last)) => last.decode - first.decode + last.duration,
            _ => Time::ZERO,
        }
    }

    /// Whether the player hands out packets, or the decoder does not have all of them yet.
    pub fn is_awaited(&self) -> bool {
        match self.supply {
            Supply::None => false,
            Supply::More => true,
            Supply::Dry => !self.queue.is_empty(),
            Supply::Ended => !self.is_done(),
        }
    }

    /// When the next picture or sound begins that is not only there for the decoder.
    pub fn awaited(&self) -> Option<Time> {
        let mut shown = self.queue.iter().filter(|packet| packet.shown);
        shown.next().map(|packet| packet.present)
    }

    /// Whether the player has ended, and everything went through the decoder.
    pub fn is_done(&self) -> bool {
        let has_more = matches!(self.state, State::Open { fed: true } | State::Draining);
        self.supply == Supply::Ended && self.queue.is_empty() && !has_more
    }

    /// The decoder has fallen behind, and is not worth waiting for. Go on with the last key
    /// picture that is due, and leave out everything before it. This tells how many pictures
    /// that were which somebody misses, or none if there is no such place.
    pub fn jump(
        &mut self,
        is_due: impl Fn(&Packet) -> bool,
        is_missed: impl Fn(&Packet) -> bool,
    ) -> Option<usize> {
        let is_due = |packet: &Packet| packet.key && packet.shown && is_due(packet);
        let at = self.queue.iter().rposition(is_due)?;
        let left = self.queue.drain(..at);
        let left = left.filter(|packet| packet.shown && is_missed(packet));
        let count = left.count();
        self.forget();
        if self.is_fed() {
            self.state = State::Stale;
        }
        Some(count)
    }

    // For the decoder.

    /// What to do next, or nothing. `join` tells how a packet goes together with what the
    /// decoder got last.
    pub fn task(&self, join: impl Fn(&Format, &Packet) -> Join) -> Option<Task> {
        let next = self.queue.front();
        let join = |packet| {
            let format = self.format.as_ref();
            format.map_or(Join::On, |format| join(format, packet))
        };
        let is_over = self.supply == Supply::Ended || self.is_glimpse;
        match (self.state, next) {
            (State::Closed, Some(_)) => Some(Task::Open),
            (State::Open { fed }, Some(packet)) => Some(match (join(packet), fed) {
                (Join::On, _) | (Join::Anew, false) => Task::Feed,
                (_, true) => Task::Drain,
                (Join::Other, false) => Task::Close,
            }),
            (State::Open { fed: true }, None) if is_over => Some(Task::Drain),
            (State::Drained | State::Stale, Some(packet)) => Some(match join(packet) {
                Join::Other => Task::Close,
                _ => Task::Flush,
            }),
            // What comes next can take a while, and then it has to be fast.
            (State::Stale, None) => Some(Task::Flush),
            _ => None,
        }
    }

    /// The next packet.
    pub fn front(&self) -> Option<&Packet> {
        self.queue.front()
    }

    /// The decoder takes the next packet.
    pub fn feed(&mut self) -> Option<Packet> {
        let State::Open { fed } = self.state else {
            return None;
        };
        let packet = self.queue.pop_front()?;
        self.state = State::Open { fed: true };
        self.format = Some(packet.format.clone());
        let goes_on = fed && !self.first.is_empty() && !self.is_glimpse;
        if self.first.len() == FEW || (fed && !goes_on) {
            self.forget();
        } else {
            self.is_glimpse = packet.at_once;
            self.first.push(packet.clone());
        }
        Some(packet)
    }

    fn forget(&mut self) {
        self.first.clear();
        self.is_glimpse = false;
    }

    /// Somebody opens a decoder.
    pub fn opening(&mut self) {
        self.state = State::Opening;
        self.format = self.queue.front().map(|packet| packet.format.clone());
    }

    /// The decoder is there.
    pub fn opened(&mut self) {
        self.state = State::Open { fed: false };
    }

    /// The decoder has forgotten everything. If a glimpse is still missing, this was too soon.
    pub fn flushed(&mut self, is_missing: bool) {
        let goes_on = self.queue.front().is_some_and(|next| !next.fresh);
        if self.state == State::Drained && self.is_glimpse && goes_on {
            // It needs the same packets again for the next ones.
            for packet in self.first.drain(..).rev() {
                self.queue.push_front(Packet {
                    shown: packet.shown && is_missing,
                    at_once: packet.at_once && is_missing,
                    ..packet
                });
            }
        }
        self.forget();
        self.state = State::Open { fed: false };
    }

    /// The decoder was told to give out everything.
    pub fn draining(&mut self) {
        self.state = State::Draining;
    }

    /// The decoder has given out everything.
    pub fn drained(&mut self) {
        if self.state == State::Draining {
            self.state = State::Drained;
        }
    }

    /// The decoder is gone. If it had something that nobody saw, the player has to hand out
    /// the packets again.
    pub fn closed(&mut self) {
        self.state = State::Closed;
        self.format = None;
        self.forget();
    }

    /// Whether somebody opens a decoder at the moment.
    pub fn is_opening(&self) -> bool {
        self.state == State::Opening
    }

    /// Whether the decoder has something that somebody still wants.
    pub fn is_fed(&self) -> bool {
        let is_open = matches!(self.state, State::Open { fed: true });
        is_open || matches!(self.state, State::Draining | State::Drained)
    }

    /// Whether nobody wants what the decoder has.
    pub fn is_stale(&self) -> bool {
        self.state == State::Stale
    }

    /// Whether the decoder gives out what it has left.
    pub fn is_draining(&self) -> bool {
        self.state == State::Draining
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{
        Lane,
        testing::{format, packet},
    };

    fn ms(milliseconds: i64) -> Time {
        Time::from_millis(milliseconds)
    }

    /// The first number of a format stands for the kind of its decoder.
    fn join(last: &Format, next: &Packet) -> Join {
        if last.number / 10 != next.format.number / 10 {
            Join::Other
        } else if next.fresh {
            Join::Anew
        } else {
            Join::On
        }
    }

    fn supply(intake: &mut Intake, number: u32, times: std::ops::Range<i64>, fresh: bool) {
        let format = format(number, Lane::Picture);
        for time in times.clone() {
            let first = time == times.start;
            let mut packet = packet(&format, ms(time * 40), ms(40), first);
            packet.fresh = first && fresh;
            intake.supply(packet);
        }
    }

    /// Do everything that there is to do, and write it down.
    fn work(intake: &mut Intake) -> String {
        let mut log = String::new();
        while let Some(task) = intake.task(join) {
            match task {
                Task::Open => {
                    intake.opening();
                    assert_eq!(intake.task(join), None);
                    intake.opened();
                    log.push_str("open ");
                }
                Task::Feed => {
                    let begins = intake.state == State::Open { fed: false };
                    let packet = intake.feed().unwrap();
                    let at = packet.present.units() / ms(40).units();
                    let mark = if begins { "!" } else { "" };
                    let hidden = if packet.shown { "" } else { "-" };
                    log.push_str(&format!("{at}{mark}{hidden} "));
                }
                Task::Drain => {
                    intake.draining();
                    assert_eq!(intake.task(join), None);
                    intake.drained();
                    log.push_str("drain ");
                }
                Task::Flush => {
                    intake.flushed(false);
                    log.push_str("flush ");
                }
                Task::Close => {
                    intake.closed();
                    log.push_str("close ");
                }
            }
        }
        log
    }

    #[test]
    fn packets_go_in_one_after_the_other() {
        let mut intake = Intake::default();
        assert_eq!(work(&mut intake), "");
        supply(&mut intake, 1, 0..3, true);
        assert_eq!(work(&mut intake), "open 0! 1 2 ");
        supply(&mut intake, 1, 3..5, false);
        assert_eq!(work(&mut intake), "3 4 ");
        // Another number does not mean another film.
        supply(&mut intake, 2, 5..6, false);
        assert_eq!(work(&mut intake), "5 ");
    }

    #[test]
    fn another_recording_comes_after_everything_before() {
        let mut intake = Intake::default();
        supply(&mut intake, 1, 0..2, true);
        supply(&mut intake, 2, 5..7, true);
        assert_eq!(work(&mut intake), "open 0! 1 drain flush 5! 6 ");
        supply(&mut intake, 11, 7..9, true);
        assert_eq!(work(&mut intake), "drain close open 7! 8 ");
    }

    #[test]
    fn the_end_brings_out_the_rest() {
        let mut intake = Intake::default();
        supply(&mut intake, 1, 0..2, true);
        work(&mut intake);
        assert!(intake.is_awaited());
        intake.stop(false);
        assert!(!intake.is_awaited());
        assert_eq!(work(&mut intake), "");
        intake.stop(true);
        assert!(intake.is_awaited() && !intake.is_done());
        assert_eq!(work(&mut intake), "drain ");
        assert!(!intake.is_awaited() && intake.is_done());
        // The viewer goes back.
        intake.clear();
        assert!(!intake.is_done());
        assert_eq!(work(&mut intake), "flush ");
        supply(&mut intake, 1, 0..2, true);
        assert_eq!(work(&mut intake), "0! 1 ");
    }

    #[test]
    fn a_seek_empties_the_decoder_only_if_it_has_something() {
        let mut intake = Intake::default();
        supply(&mut intake, 1, 0..2, true);
        intake.opening();
        intake.clear();
        intake.opened();
        supply(&mut intake, 1, 10..12, true);
        assert_eq!(work(&mut intake), "10! 11 ");
        intake.clear();
        intake.clear();
        supply(&mut intake, 1, 20..21, true);
        assert_eq!(work(&mut intake), "flush 20! ");
        // It was about to give out the rest.
        intake.draining();
        intake.clear();
        intake.drained();
        supply(&mut intake, 1, 30..31, true);
        assert_eq!(work(&mut intake), "flush 30! ");
    }

    #[test]
    fn a_decoder_that_was_opened_for_nothing_is_closed() {
        let mut intake = Intake::default();
        supply(&mut intake, 1, 0..1, true);
        intake.opening();
        intake.clear();
        intake.opened();
        supply(&mut intake, 11, 5..6, true);
        assert_eq!(work(&mut intake), "close open 5! ");
    }

    /// Two packets for the decoder, and then the picture of the place where the viewer went.
    fn glimpse(intake: &mut Intake) {
        let format = format(1, Lane::Picture);
        for time in 10..13 {
            let mut packet = packet(&format, ms(time * 40), ms(40), time == 10);
            packet.fresh = time == 10;
            packet.shown = time == 12;
            packet.at_once = time == 12;
            intake.supply(packet);
        }
    }

    #[test]
    fn the_first_picture_of_a_download_comes_out_before_the_others_are_there() {
        let mut intake = Intake::default();
        glimpse(&mut intake);
        assert_eq!(work(&mut intake), "open 10!- 11- 12 drain ");
        // The others go on behind it, so the decoder has to know it.
        supply(&mut intake, 1, 13..15, false);
        assert_eq!(work(&mut intake), "flush 10!- 11- 12- 13 14 ");
        // They do not have to.
        glimpse(&mut intake);
        intake.clear();
        glimpse(&mut intake);
        assert_eq!(work(&mut intake), "flush 10!- 11- 12 drain ");
        supply(&mut intake, 1, 50..51, true);
        assert_eq!(work(&mut intake), "flush 50! ");
    }

    #[test]
    fn a_picture_that_is_not_alone_needs_nothing_special() {
        let mut intake = Intake::default();
        glimpse(&mut intake);
        supply(&mut intake, 1, 13..15, false);
        assert_eq!(work(&mut intake), "open 10!- 11- 12 13 14 ");
        assert!(intake.first.is_empty());
    }

    #[test]
    fn many_packets_are_not_worth_a_glimpse() {
        let mut intake = Intake::default();
        let format = format(1, Lane::Picture);
        for time in 0..20 {
            let mut packet = packet(&format, ms(time * 40), ms(40), time == 0);
            packet.fresh = time == 0;
            packet.shown = time == 19;
            packet.at_once = time == 19;
            intake.supply(packet);
        }
        assert!(work(&mut intake).ends_with(" 17- 18- 19 "));
        assert!(intake.first.is_empty());
    }

    #[test]
    fn whoever_is_far_behind_goes_on_with_a_key_picture() {
        let mut intake = Intake::default();
        supply(&mut intake, 1, 0..3, true);
        work(&mut intake);
        supply(&mut intake, 1, 3..6, false);
        for from in [6, 9, 12] {
            supply(&mut intake, 1, from..from + 3, false);
        }
        assert_eq!(
            intake.jump(|packet| packet.present < ms(100), |_| true),
            None
        );
        assert_eq!(
            intake.jump(|packet| packet.present < ms(10 * 40), |_| true),
            Some(6)
        );
        assert_eq!(work(&mut intake), "flush 9! 10 11 12 13 14 ");
    }

    #[test]
    fn it_takes_no_more_than_it_needs() {
        let mut intake = Intake::default();
        assert!(intake.is_hungry(ms(0)));
        supply(&mut intake, 1, 0..20, true);
        assert!(!intake.is_hungry(ms(0)));
        // Unless what it has is over anyway.
        assert!(intake.is_hungry(ms(800)));
        work(&mut intake);
        assert!(intake.is_hungry(ms(0)));
    }
}
