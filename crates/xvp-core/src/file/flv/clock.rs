//! Turn the stamps of tags into times that go on.
//!
//! A stamp counts milliseconds, and its clock can start anywhere. Some recordings are
//! several in one file, and each begins at zero again. Some writers forget the upper
//! byte, so that their clock starts over after less than five hours. Then the times here
//! go on where they were. A single stamp that is damaged moves nothing.

use super::tag::Tag;
use crate::file::Kind;

/// Tags that follow each other are no further apart than this, in milliseconds. If they
/// are, the next one has to agree.
const JUMP: i64 = 1000;
/// How far sound and pictures of the same moment can be apart in a file, in milliseconds.
pub const LEAD: i64 = 30_000;
/// Nobody waits this long for the next picture. The clock was set anew.
const PAUSE: i64 = 60 * 60 * 1000;
/// Where a clock starts over that lacks the upper byte.
const SHORT: i64 = 1 << 24;
/// A clock that is this close to its end started below zero.
const BELOW: u32 = u32::MAX - 10 * 60 * 1000;
/// How long the tag before a new start lasts, and how much later than the one before a
/// tag is whose stamp is damaged.
const STEP: i64 = 40;

/// A place from which on stamps mean something else than before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Restart {
    /// Where the first tag of the new kind lies.
    pub at: u64,
    /// Its time in milliseconds.
    pub time: i64,
    /// How much later than its stamp a tag is.
    pub shift: i64,
}

/// Knows the time of the last tags, and so what the next stamp means.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    shift: i64,
    /// The time of the last tag, or where to start.
    last: Option<i64>,
    /// The same for sound and for pictures alone, once there was one.
    own: [Option<i64>; 2],
}

fn index(tag: &Tag) -> usize {
    usize::from(tag.kind == Kind::Video)
}

impl Clock {
    /// Start in the middle of a file.
    pub fn new(part: Restart) -> Self {
        Self {
            shift: part.shift,
            last: Some(part.time),
            own: [None; 2],
        }
    }

    /// The time of a stamp, which is the one closest to the last tag.
    pub fn read(&self, stamp: u32) -> i64 {
        self.last.map_or_else(
            || i64::from(stamp) - if stamp > BELOW { 1 << 32 } else { 0 },
            |last| last + i64::from((i64::from(stamp) + self.shift - last) as i32),
        )
    }

    /// How much later than its stamp a tag is. That changes when the clock is set anew.
    pub fn shift(&self) -> i64 {
        self.shift
    }

    /// The time of the last tag.
    pub fn last(&self) -> i64 {
        self.last.unwrap_or(0)
    }

    /// Whether a tag comes about when it should. Sound and pictures can be far apart, but
    /// each of them goes on by itself.
    pub fn fits(&self, tag: &Tag) -> bool {
        let time = self.read(tag.stamp);
        let mut others = self.own.iter().flatten();
        let first = self.own[index(tag)].is_none() && others.all(|other| time > other - LEAD);
        first || self.continues(tag)
    }

    /// Whether a tag goes on where the last one or the last one of its kind was.
    pub fn continues(&self, tag: &Tag) -> bool {
        let time = self.read(tag.stamp);
        let last = [self.own[index(tag)], self.last];
        let mut last = last.iter().flatten();
        last.any(|last| (time - last).abs() <= JUMP)
    }

    /// Go on with a tag, and tell its time.
    pub fn accept(&mut self, tag: &Tag) -> i64 {
        self.go(tag, self.read(tag.stamp))
    }

    /// The same for a tag that does not fit although the next one goes on. So its stamp is
    /// damaged, unless it is the first of its kind. That can have a clock of its own.
    pub fn repair(&mut self, tag: &Tag) -> i64 {
        match self.own[index(tag)] {
            Some(last) => self.go(tag, last + STEP / 2),
            None => self.accept(tag),
        }
    }

    /// Go on with a tag that others like it follow, although it does not fit. The result
    /// has something if the clock was set anew.
    pub fn jump(&mut self, tag: &Tag) -> (i64, Option<Restart>) {
        let end = self.own.iter().flatten().max().copied();
        let end = end.unwrap_or(self.last());
        let stamp = i64::from(tag.stamp);
        // Back on the clock of the file, or on one that is too short.
        let mut known = [0, self.shift + SHORT].into_iter();
        let known = known.find(|shift| (stamp + shift - end).abs() <= JUMP);
        let shift = known.unwrap_or_else(|| {
            let pause = self.read(tag.stamp) - end;
            if (0..PAUSE).contains(&pause) {
                self.shift
            } else {
                end + STEP - stamp
            }
        });
        if shift == self.shift {
            return (self.accept(tag), None);
        }
        self.shift = shift;
        let time = self.go(tag, stamp + shift);
        let at = tag.at;
        (time, Some(Restart { at, time, shift }))
    }

    /// Go on with a tag at a place where the clock is known to be set anew.
    pub fn restart(&mut self, tag: &Tag, part: Restart) -> i64 {
        *self = Self {
            own: self.own,
            ..Self::new(part)
        };
        self.accept(tag)
    }

    fn go(&mut self, tag: &Tag, time: i64) -> i64 {
        self.last = Some(time);
        self.own[index(tag)] = self.last;
        time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(kind: u8, stamp: u32) -> Tag {
        let [high, a, b, c] = stamp.to_be_bytes();
        let body = if kind == 8 { 0x2f } else { 0x12 };
        let head = [kind, 0, 0, 2, a, b, c, high, 0, 0, 0, body, 1, 0, 0, 0, 13];
        Tag::read(77, &head).unwrap()
    }

    #[test]
    fn a_clock_can_start_anywhere_and_run_over() {
        let mut clock = Clock::default();
        assert_eq!(clock.accept(&tag(9, 3_600_000)), 3_600_000);
        assert_eq!(clock.accept(&tag(8, 3_599_990)), 3_599_990);
        // Close to its end, it began a little before zero.
        let mut clock = Clock::default();
        assert_eq!(clock.accept(&tag(9, u32::MAX - 20)), -21);
        assert_eq!(clock.accept(&tag(9, 19)), 19);
        // After seven weeks it starts over.
        let mut clock = Clock::default();
        let start = u32::MAX - 3_600_000;
        assert_eq!(clock.accept(&tag(9, start)), i64::from(start));
        for hour in 1..4 {
            let stamp = start.wrapping_add(hour * 1_000_000);
            let time = i64::from(start) + i64::from(hour) * 1_000_000;
            assert_eq!(clock.accept(&tag(9, stamp)), time);
        }
    }

    #[test]
    fn sound_and_pictures_can_be_far_apart() {
        let mut clock = Clock::default();
        for step in 0..10 {
            for tag in [tag(9, step * 40), tag(8, 5_000 + step * 40)] {
                assert!(clock.fits(&tag));
                clock.accept(&tag);
            }
        }
        // One picture for many packets of sound.
        for step in 0..500 {
            clock.accept(&tag(8, 5_400 + step * 20));
        }
        assert!(clock.fits(&tag(9, 15_400)));
        assert!(!clock.fits(&tag(9, 17_000)));
    }

    #[test]
    fn sound_does_not_begin_long_after_its_pictures() {
        let mut clock = Clock::default();
        clock.accept(&tag(9, 100_000));
        // Nobody knows yet how far ahead or behind it is, unless that is absurd.
        for stamp in [75_000, 99_990, 400_000] {
            assert!(clock.fits(&tag(8, stamp)), "{stamp}");
        }
        assert!(!clock.fits(&tag(8, 0)));
        // Only what is near proves that the clock is the old one.
        assert!(clock.continues(&tag(8, 99_990)));
        assert!(!clock.continues(&tag(8, 75_000)));
        // It is, so the sound has another one.
        assert_eq!(clock.repair(&tag(8, 0)), 0);
        assert_eq!(clock.accept(&tag(9, 100_040)), 100_040);
        assert_eq!(clock.accept(&tag(8, 23)), 23);
    }

    #[test]
    fn a_long_pause_stays_unless_nobody_would_wait_for_it() {
        let mut clock = Clock::default();
        clock.accept(&tag(9, 1_000));
        let late = tag(9, 600_000);
        assert!(!clock.fits(&late));
        assert_eq!(clock.jump(&late), (600_000, None));
        let (time, part) = clock.jump(&tag(9, 90_000_000));
        assert_eq!(time, 600_040);
        assert_eq!(part.unwrap().shift, 600_040 - 90_000_000);
        assert_eq!(clock.accept(&tag(9, 90_000_040)), 600_080);
    }

    #[test]
    fn a_new_start_goes_on_behind_the_end_of_both() {
        let mut clock = Clock::default();
        clock.accept(&tag(8, 10_020));
        clock.accept(&tag(9, 10_000));
        let (time, part) = clock.jump(&tag(9, 0));
        let expected = Restart {
            at: 77,
            time: 10_060,
            shift: 10_060,
        };
        assert_eq!((time, part), (10_060, Some(expected)));
        assert_eq!(clock.accept(&tag(8, 23)), 10_083);
        // Someone who comes from elsewhere knows it already.
        let mut other = Clock::default();
        other.accept(&tag(8, 10_020));
        assert_eq!(other.restart(&tag(9, 0), expected), 10_060);
        assert_eq!(Clock::new(expected).accept(&tag(8, 1_000)), 11_060);
        // The rest of the file has its first clock again.
        assert_eq!(clock.jump(&tag(9, 10_100)).0, 10_100);
    }

    #[test]
    fn a_clock_without_the_upper_byte_is_exact() {
        let mut clock = Clock::default();
        let mut starts = 0;
        for time in (0..3 * SHORT).step_by(700) {
            let tag = tag(9, (time % SHORT) as u32);
            if clock.fits(&tag) {
                assert_eq!(clock.accept(&tag), time);
            } else {
                assert_eq!(clock.jump(&tag).0, time);
                starts += 1;
            }
        }
        assert_eq!(starts, 2);
    }

    #[test]
    fn a_damaged_stamp_moves_nothing() {
        let mut clock = Clock::default();
        clock.accept(&tag(9, 1_000));
        let odd = tag(9, 500_000);
        assert!(!clock.fits(&odd));
        assert_eq!(clock.repair(&odd), 1_020);
        assert!(clock.fits(&tag(9, 1_080)));
        assert_eq!(clock.accept(&tag(9, 1_080)), 1_080);
    }
}
