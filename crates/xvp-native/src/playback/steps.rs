//! Finds the picture before or after the one on the screen.

use super::Packet;
use std::{collections::BTreeMap, ops::Bound};
use xvp_core::time::Time;

/// So many pictures are remembered, which is more than an output takes ahead.
const MOST: usize = 4096;
/// The clock can be this much before the picture that it was set to.
const SLIP: Time = Time::from_millis(1);

/// Where a picture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub at: Time,
    /// Whether the output has it already. Otherwise the time can be inside the picture
    /// instead of at its beginning.
    pub here: bool,
}

/// The pictures that an output got since it was empty. They follow each other without a
/// gap, because one part of the timeline is always supplied from a key picture on.
#[derive(Debug, Default)]
pub(super) struct Steps {
    /// When each begins, and how long it lasts.
    pictures: BTreeMap<Time, Time>,
    /// Nothing before this can still come.
    sure: Option<Time>,
    /// How much later than it is shown a picture can be decoded. Some files count both
    /// from the first picture, so the one that waits longest tells. It stays as well.
    early: Time,
    /// How long the last one lasts. It stays when the output drops them all.
    usual: Time,
}

impl Steps {
    pub fn clear(&mut self) {
        self.pictures.clear();
        self.sure = None;
    }

    pub fn add(&mut self, packet: &Packet) {
        self.usual = packet.duration;
        self.pictures.insert(packet.present, packet.duration);
        self.early = self.early.max(packet.decode - packet.present);
        self.sure = Some(packet.decode - self.early);
        if self.pictures.len() > MOST {
            self.pictures.pop_first();
        }
    }

    /// The picture at a position, unless it is on its way.
    fn current(&self, position: Time, ended: bool) -> Option<(Time, Time)> {
        let (&start, &duration) = self.pictures.range(..=position + SLIP).next_back()?;
        // Where one picture ends, the next one begins, although it can still be missing. Both
        // times are rounded, so at its beginning the one before can seem to go on. That one is
        // often only there for the decoder.
        let is_here = position + SLIP < start + duration || self.reach(position + SLIP, ended);
        is_here.then_some((start, duration))
    }

    /// Whether the picture that a viewer sees at a position is here. In front of the first one,
    /// that is the first one. `ended` tells that the output has the last one.
    pub fn has(&self, position: Time, ended: bool) -> bool {
        self.current(position, ended).is_some()
            || match self.pictures.first_key_value() {
                Some((&first, _)) => first > position && self.reach(first, ended),
                None => ended,
            }
    }

    /// Whether every picture before a time is here.
    pub fn reach(&self, until: Time, ended: bool) -> bool {
        ended || self.sure >= Some(until)
    }

    /// The picture after the one at a position.
    pub fn after(&self, position: Time, ended: bool) -> Option<Found> {
        let guess = |at| Some(Found { at, here: false });
        let Some((start, duration)) = self.current(position, ended) else {
            return (self.usual > Time::ZERO)
                .then(|| guess(position + self.usual))
                .flatten();
        };
        let after = (Bound::Excluded(position + SLIP), Bound::Unbounded);
        let next = start + duration + SLIP;
        match self.pictures.range(after).next() {
            Some((&at, _)) if ended || at <= next || self.sure >= Some(at) => {
                Some(Found { at, here: true })
            }
            None if ended => None,
            // Pictures come in the order in which they are decoded, so one that is shown
            // earlier can be missing.
            _ => guess((start + duration).max(position) + SLIP),
        }
    }

    pub fn before(&self, position: Time, ended: bool) -> Option<Found> {
        // Whatever was there before the key picture probably lasted as long. The guess is
        // inside a picture, because one at its beginning could miss it.
        let at = if let Some((start, duration)) = self.current(position, ended) {
            // One in between can still be on its way, because it is decoded later.
            if let Some((&at, &lasts)) = self.pictures.range(..start).next_back()
                && (at + lasts + SLIP >= start || self.sure >= Some(start))
            {
                return Some(Found { at, here: true });
            }
            start - duration.half().max(SLIP)
        } else {
            position - self.usual.half() - self.usual.half().half()
        };
        let known = self.usual > Time::ZERO;
        (known && at >= Time::ZERO).then_some(Found { at, here: false })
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

    fn steps(pictures: &[(i64, i64)]) -> Steps {
        let mut steps = Steps::default();
        for &(decode, present) in pictures {
            steps.pictures.insert(ms(present), ms(40));
            steps.sure = Some(ms(decode));
        }
        steps.usual = ms(40);
        steps
    }

    fn at(found: Option<Found>) -> Option<(Time, bool)> {
        found.map(|found| (found.at, found.here))
    }

    #[test]
    fn a_picture_that_is_still_missing_is_not_skipped() {
        // I0 P3 B1 B2, and only the first two are here.
        let early = steps(&[(-40, 0), (0, 120)]);
        assert_eq!(at(early.after(ms(0), false)), Some((ms(41), false)));
        assert_eq!(at(early.before(ms(120), false)), Some((ms(100), false)));
        let all = steps(&[(-40, 0), (0, 120), (40, 40), (80, 80), (120, 240)]);
        assert_eq!(at(all.before(ms(120), false)), Some((ms(80), true)));
        assert_eq!(at(all.after(ms(0), false)), Some((ms(40), true)));
        assert_eq!(at(all.after(ms(50), false)), Some((ms(80), true)));
        // Nothing else can come.
        assert_eq!(at(all.after(ms(120), true)), Some((ms(240), true)));
        assert_eq!(all.after(ms(240), true), None);
    }

    #[test]
    fn a_file_can_count_both_times_from_the_first_picture() {
        let mut steps = Steps::default();
        let add = |steps: &mut Steps, decode: i64, present: i64| {
            let mut packet = packet(&format(1, Lane::Picture), ms(present), ms(40), false);
            packet.decode = ms(decode);
            steps.add(&packet);
        };
        // I0 P8 B4 B2 B1, and B3 is still missing.
        for (decode, present) in [(0, 0), (40, 320), (80, 160), (120, 80), (160, 40)] {
            add(&mut steps, decode, present);
        }
        assert_eq!(at(steps.before(ms(160), false)), Some((ms(140), false)));
        // Nothing here is at 120.
        assert_eq!(at(steps.before(ms(120), false)), Some((ms(90), false)));
        assert_eq!(at(steps.after(ms(80), false)), Some((ms(121), false)));
        assert_eq!(at(steps.after(ms(40), false)), Some((ms(80), true)));
        add(&mut steps, 200, 120);
        assert_eq!(at(steps.before(ms(160), false)), Some((ms(120), true)));
        assert_eq!(at(steps.after(ms(80), false)), Some((ms(120), true)));
    }

    #[test]
    fn a_later_picture_does_not_stand_for_those_before_it() {
        // I0 P3, and then B1 B2 P6.
        let early = steps(&[(-40, 0), (0, 120)]);
        let all = steps(&[(-40, 0), (0, 120), (40, 40), (80, 80), (120, 240)]);
        for (at, is_here) in [(0, true), (50, false), (130, true)] {
            assert_eq!(early.has(ms(at), false), is_here, "{at}");
            assert!(all.has(ms(at), false), "{at}");
        }
        assert!(!early.reach(ms(40), false));
        assert!(all.reach(ms(120), false));
        assert!(!all.reach(ms(121), false));
        // Nothing else comes.
        assert!(all.reach(ms(9_000), true));
    }

    #[test]
    fn what_only_the_decoder_sees_is_not_the_picture_of_a_place() {
        // The one before ends right after the place, so the next one counts there.
        let place = ms(80) - SLIP.half();
        let mut found = steps(&[(0, 0), (40, 40)]);
        assert!(!found.has(place, false));
        assert!(found.has(place, true));
        for (at, is_here) in [(160, false), (120, false), (80, true)] {
            let mut next = packet(&format(1, Lane::Picture), ms(at), ms(40), false);
            next.decode = ms(80);
            found.add(&next);
            assert_eq!(found.has(place, false), is_here, "{at}");
        }
        // The film begins only later. Nothing can come in front of this one.
        let late = |decode| steps(&[(decode, 500)]);
        assert!(late(500).has(ms(0), false));
        assert!(!late(460).has(ms(0), false));
    }

    #[test]
    fn a_picture_that_is_missing_can_begin_where_another_one_seems_to_go_on() {
        // I0 P3 B1 B2, with lengths that are rounded up.
        let mut early = steps(&[(-40, 0), (0, 120)]);
        early.pictures.insert(ms(0), ms(40) + SLIP.half());
        assert!(early.has(ms(20), false));
        assert!(!early.has(ms(40), false));
        assert_eq!(at(early.after(ms(40), false)), Some((ms(80), false)));
    }

    #[test]
    fn a_picture_can_last_long() {
        let mut slow = steps(&[(0, 0), (2_000, 2_000), (2_040, 2_040), (2_080, 2_080)]);
        slow.pictures.insert(ms(0), ms(2_000));
        assert_eq!(at(slow.after(ms(900), false)), Some((ms(2_000), true)));
        assert_eq!(at(slow.before(ms(2_050), false)), Some((ms(2_000), true)));
        assert_eq!(at(slow.before(ms(2_000), false)), Some((ms(0), true)));
    }

    #[test]
    fn before_the_key_picture_the_time_is_a_guess() {
        let later = steps(&[(4_000, 4_000), (4_040, 4_040)]);
        assert_eq!(at(later.before(ms(4_010), false)), Some((ms(3_980), false)));
        assert_eq!(steps(&[(0, 0)]).before(ms(0), false), None);
        assert_eq!(Steps::default().before(ms(0), false), None);
        assert_eq!(Steps::default().after(ms(0), false), None);
    }

    #[test]
    fn a_viewer_can_be_faster_than_the_pictures() {
        // The output dropped everything, or has only what is far away.
        let mut far = steps(&[(0, 0), (40, 40)]);
        for _ in 0..2 {
            assert_eq!(at(far.before(ms(9_000), false)), Some((ms(8_970), false)));
            assert_eq!(at(far.after(ms(9_000), false)), Some((ms(9_040), false)));
            far.clear();
        }
    }

    #[test]
    fn a_clock_a_little_early_is_at_its_picture() {
        let all = steps(&[(0, 0), (40, 40), (80, 80), (120, 120)]);
        let early = ms(40) - Time::from_millis(1).half();
        assert_eq!(at(all.after(early, false)), Some((ms(80), true)));
        assert_eq!(at(all.before(early, false)), Some((ms(0), true)));
    }
}
