//! Work out when pictures are decoded and shown, also those that do not say so.

use super::{
    Packet,
    mpeg::PARTS,
    order::Order,
    pictures::{Coding, Shot},
    spans,
    timeline::{Moment, SECOND},
};
use std::collections::VecDeque;

/// A picture that is shown for longer than this stands in front of a hole.
const HOLE: i64 = 10 * SECOND * PARTS;
/// How long a picture lasts if nothing at all says so.
const USUAL: i64 = SECOND * PARTS / 25;
/// More pictures than this never wait for the next one that others need.
const MAX_WAITING: usize = 64;

/// A picture whose times are not all known yet. They count parts of a tick.
struct Waiting {
    shot: Shot,
    decode: i64,
    present: Option<i64>,
    lasts: Option<i64>,
}

/// See the [module](self).
pub struct Times {
    /// The numbers of H.264 and H.265. If pictures do not say when they are shown, these do,
    /// and for MPEG-1 and MPEG-2 there are rules for that.
    order: Option<Order>,
    /// How long a picture lasts by the headers, and whether they say so.
    usual: i64,
    stated: bool,
    /// When the next picture is decoded, if it does not say so.
    next: Option<i64>,
    /// How long the last picture that others need is shown.
    before: Option<i64>,
    /// Whether pictures that others need are shown at once, because no others ever come
    /// before them.
    prompt: bool,
    /// Whether nothing says when one of the pictures is shown. It is a guess then.
    pub guessed: bool,
    waiting: VecDeque<Waiting>,
}

impl Times {
    pub fn new(coding: Coding) -> Self {
        Self {
            order: match coding {
                Coding::Avc => Some(Order::new(2)),
                Coding::Hevc => Some(Order::new(1)),
                Coding::Mpeg => None,
            },
            usual: USUAL,
            stated: false,
            next: None,
            before: None,
            prompt: false,
            guessed: false,
            waiting: VecDeque::new(),
        }
    }

    /// Take in the next picture in decoding order. One before the first time is lost, since
    /// nobody knows when to show it.
    pub fn push(&mut self, shot: Shot) {
        let lasts = shot.seen.duration.map(|ticks| i64::from(ticks) * PARTS);
        if let Some(lasts) = lasts.filter(|lasts| (1..=HOLE).contains(lasts)) {
            (self.usual, self.stated) = (lasts, true);
        }
        let Moment { present, decode } = shot.moment;
        let present = present.map(|time| time * PARTS);
        let mut decode = decode.map(|time| time * PARTS);
        // One time alone stands for both.
        if shot.turn.free || present.is_some() {
            self.prompt = !shot.turn.free && decode.is_none_or(|decode| Some(decode) == present);
        }
        if self.order.is_some() || shot.turn.free {
            decode = decode.or(present);
        }
        let Some(decode) = decode.or(self.next).or(present) else {
            return;
        };
        let (present, lasts) = if let Some(order) = &mut self.order {
            if let Some(last) = self.waiting.back_mut() {
                let lasts = decode - last.decode;
                let fits = (1..=HOLE).contains(&lasts);
                last.lasts = Some(if fits { lasts } else { self.usual });
            }
            self.next = Some(decode + self.usual);
            let lasts = self.stated.then_some(self.usual);
            let (time, sure) = order.time(shot.seen.number, present, decode, lasts, PARTS);
            self.guessed |= !sure;
            (Some(time), None)
        } else {
            let lasts = if shot.turn.lasts > 0 {
                shot.turn.lasts
            } else {
                self.usual
            };
            // One that others need is shown when the next one of its kind is decoded.
            let at_once = shot.turn.free || self.prompt;
            let step = if at_once {
                lasts
            } else {
                self.show(decode);
                self.before.replace(lasts).unwrap_or(lasts)
            };
            self.next = Some(decode + step);
            (present.or(at_once.then_some(decode)), Some(lasts))
        };
        self.waiting.push_back(Waiting {
            shot,
            decode,
            present,
            lasts,
        });
        if self.waiting.len() > MAX_WAITING {
            self.show(decode);
        }
    }

    /// The first picture that waits for its times.
    pub fn first(&self) -> Option<&Shot> {
        self.waiting.front().map(|picture| &picture.shot)
    }

    // The pictures that wait for a time are shown now.
    fn show(&mut self, time: i64) {
        for picture in &mut self.waiting {
            picture.present.get_or_insert(time);
        }
    }

    /// Nothing follows.
    pub fn finish(&mut self) {
        let usual = self.usual;
        if let Some(next) = self.next {
            self.show(next);
        }
        for picture in &mut self.waiting {
            picture.lasts.get_or_insert(usual);
        }
    }

    /// The next picture in decoding order, once its times are known.
    pub fn pop(&mut self) -> Option<Packet> {
        let known = |picture: &mut Waiting| picture.present.is_some() && picture.lasts.is_some();
        let Waiting {
            shot,
            decode,
            present,
            lasts,
        } = self.waiting.pop_front_if(known)?;
        let ticks = |parts: i64| (parts + PARTS / 2).div_euclid(PARTS);
        let (time, lasts) = (present?, lasts?);
        let ready = time + i64::from(shot.seen.recovery) * self.usual;
        Some(Packet {
            parts: spans::parts(&shot.spans),
            time: ticks(time),
            duration: ticks(lasts).unsigned_abs(),
            decode: ticks(decode),
            ready: ticks(ready),
            key: shot.seen.key,
            open: shot.seen.open,
            needs: shot.seen.needs,
            shape: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::multiplex::mpeg::Turn;

    fn shot(present: Option<i64>, decode: Option<i64>, free: bool, lasts: i64) -> Shot {
        Shot {
            moment: Moment { present, decode },
            turn: Turn {
                free,
                lasts: lasts * PARTS,
            },
            ..Shot::default()
        }
    }

    /// The time, the decoding time and the duration of each picture.
    fn times(coding: Coding, shots: Vec<Shot>) -> Vec<(i64, i64, u64)> {
        let mut times = Times::new(coding);
        let mut found = Vec::new();
        let mut take = |times: &mut Times| {
            while let Some(packet) = times.pop() {
                found.push((packet.time, packet.decode, packet.duration));
            }
        };
        for shot in shots {
            times.push(shot);
            take(&mut times);
        }
        times.finish();
        take(&mut times);
        found
    }

    #[test]
    fn a_picture_lasts_until_the_next_one_is_decoded() {
        let shots = [(7200, 0), (18000, 3600), (10800, 7300), (14400, 1_000_000)];
        let shots = shots.map(|(present, decode)| shot(Some(present), Some(decode), false, 0));
        let expected = [
            (7200, 0, 3600),
            (18000, 3600, 3700),
            (10800, 7300, 3600),
            (14400, 1_000_000, 3600),
        ];
        assert_eq!(times(Coding::Avc, shots.into()), expected);
    }

    #[test]
    fn a_header_that_shows_a_picture_for_hours_does_not_count() {
        for (stated, lasts) in [(7200, 7200), (1_000_000, 3600), (u32::MAX, 3600)] {
            let shots = [Some(0), None].map(|present| {
                let mut shot = shot(present, None, false, 0);
                shot.seen.duration = Some(stated);
                shot
            });
            let next = lasts as i64;
            let expected = [(0, 0, lasts), (next, next, lasts)];
            assert_eq!(times(Coding::Avc, shots.into()), expected);
        }
    }

    #[test]
    fn pictures_without_times_go_on_at_the_usual_pace() {
        let shots = vec![
            shot(None, None, false, 0),
            shot(Some(9000), None, false, 0),
            shot(None, None, false, 0),
        ];
        let expected = [(9000, 9000, 3600), (12600, 12600, 3600)];
        assert_eq!(times(Coding::Avc, shots), expected);
    }

    #[test]
    fn the_rules_of_mpeg_say_when_a_picture_is_shown() {
        // Two that others need, each with two behind it that nobody needs.
        let shots = vec![
            shot(None, Some(0), false, 3600),
            shot(None, None, false, 3600),
            shot(None, None, true, 3600),
            shot(None, None, true, 5400),
            shot(None, None, false, 3600),
        ];
        let expected = [
            (3600, 0, 3600),
            (16200, 3600, 3600),
            (7200, 7200, 3600),
            (10800, 10800, 5400),
            (19800, 16200, 3600),
        ];
        assert_eq!(times(Coding::Mpeg, shots), expected);
    }

    #[test]
    fn without_pictures_in_between_each_is_shown_at_once() {
        let shots = vec![
            shot(Some(9000), None, false, 3600),
            shot(None, None, false, 3600),
            shot(Some(16200), None, false, 3600),
        ];
        let expected = [
            (9000, 9000, 3600),
            (12600, 12600, 3600),
            (16200, 16200, 3600),
        ];
        assert_eq!(times(Coding::Mpeg, shots), expected);
    }

    #[test]
    fn a_picture_does_not_wait_forever_for_the_next_of_its_kind() {
        let mut times = Times::new(Coding::Mpeg);
        times.push(shot(None, Some(0), false, 3600));
        for _ in 1..MAX_WAITING {
            times.push(shot(None, None, true, 3600));
        }
        assert_eq!(times.pop(), None);
        times.push(shot(None, None, true, 3600));
        assert!(times.pop().is_some());
    }

    #[test]
    fn stated_times_come_before_the_rules() {
        let shots = vec![
            shot(Some(10_000), Some(2_000), false, 3003),
            shot(Some(5_000), None, true, 3003),
            shot(Some(20_000), Some(11_000), false, 3003),
        ];
        let expected = [
            (10_000, 2_000, 3003),
            (5_000, 5_000, 3003),
            (20_000, 11_000, 3003),
        ];
        assert_eq!(times(Coding::Mpeg, shots), expected);
    }
}
