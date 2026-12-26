//! Times on a clock that starts again after 26 and a half hours, and wherever somebody
//! joined two files.

use super::pes::Stamp;
use std::collections::VecDeque;

/// Ticks in a second. Both kinds of files count the times of pictures and sound like this.
pub const SECOND: i64 = 90_000;
/// How much earlier than the first time of a file another one can be. Everything beyond that
/// is what follows after a whole lap.
const MARGIN: i64 = 600 * SECOND;
/// A stream can have a pause this long. A longer one is a mistake, unless the next time
/// agrees with it.
const PAUSE: i64 = 30 * SECOND;
/// A recording without its breaks has holes, and they stay. A clock that is further ahead than
/// this is another one.
pub const HOLE: i64 = 3600 * SECOND;
/// No guess about the length of a film goes beyond this. It is some years.
pub const LONGEST: f64 = (1_i64 << 45) as f64;
/// No film has more clocks than this. Each new one is compared with all of them.
const MAX_SECTIONS: usize = 4096;
/// More packets than this never begin before a picture does.
const MAX_STAMPS: usize = 4096;

/// When something is shown or heard and when it is decoded, in ticks on the timeline of the
/// file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    pub present: Option<i64>,
    pub decode: Option<i64>,
}

impl Moment {
    /// The earlier one of both.
    fn first(self) -> Option<i64> {
        self.decode.or(self.present)
    }
}

/// The times that a packet states, as far as anybody can believe them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stated {
    pub moment: Moment,
    /// Whether it states some that count only if the next packet agrees.
    pub doubt: bool,
    /// The times of the packet before this one, if they were in doubt and are right.
    pub before: Option<Moment>,
}

/// A part of a file whose clock goes on without a jump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Section {
    /// Where it starts in the file.
    from: u64,
    /// No time in it is earlier than this.
    base: i64,
    /// What to add to its times.
    shift: i64,
}

impl Section {
    fn ticks(&self, raw: u64) -> i64 {
        let ahead = (raw.cast_signed() - self.base).rem_euclid(Timeline::LAP);
        self.shift + self.base + ahead
    }
}

/// Puts all times of a file in one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline {
    first: Section,
    /// In the order of the file.
    others: Vec<Section>,
}

impl Timeline {
    /// After so many ticks a clock is back where it was.
    pub const LAP: i64 = 1 << 33;

    /// Begin with one of the first times that a file states.
    pub fn new(first: u64) -> Self {
        let base = first.cast_signed() - MARGIN;
        Self {
            first: Section {
                from: 0,
                base,
                shift: 0,
            },
            others: Vec::new(),
        }
    }

    /// From this place in the file on, another clock counts. What it calls `raw` comes next,
    /// at a moment of this timeline. It can also be one from before, if somebody only put
    /// something in between. Then what is missing stays a hole.
    pub fn join(&mut self, from: u64, raw: u64, next: i64) {
        let known = std::iter::once(&self.first).chain(&self.others);
        let mut times = known.map(|section| section.ticks(raw));
        let at = times.find(|time| (next..next + HOLE).contains(time));
        let at = at.unwrap_or(next);
        self.others.retain(|section| section.from < from);
        if self.others.len() < MAX_SECTIONS {
            self.others.push(Section {
                from,
                base: raw.cast_signed() - MARGIN,
                shift: at - raw.cast_signed(),
            });
        }
    }

    /// Where the last other clock begins to count, and what it shows there. None if there is
    /// only one.
    pub fn last_start(&self) -> Option<(u64, u64)> {
        let section = self.others.last()?;
        Some((section.from, (section.base + MARGIN).cast_unsigned()))
    }

    /// Where on the timeline a time is that lies at this place in the file.
    pub fn ticks(&self, at: u64, raw: u64) -> i64 {
        let section = self.others.iter().rfind(|section| section.from <= at);
        section.unwrap_or(&self.first).ticks(raw)
    }

    /// How far one time lies behind another one on the same clock. Negative if it comes
    /// before it, which is more likely than half a lap.
    pub fn distance(from: u64, to: u64) -> i64 {
        let ahead = (to.cast_signed() - from.cast_signed()).rem_euclid(Self::LAP);
        if ahead > Self::LAP / 2 {
            ahead - Self::LAP
        } else {
            ahead
        }
    }

    fn moment(&self, at: u64, stamp: Stamp) -> Moment {
        let present = stamp.present.map(|raw| self.ticks(at, raw));
        let decode = stamp.decode.map(|raw| self.ticks(at, raw));
        // Nothing is shown before it is decoded.
        let late = |decode: &i64| present.is_none_or(|present| *decode <= present);
        Moment {
            present,
            decode: decode.filter(late),
        }
    }
}

/// Whether the times of a stream make sense. A single mistake must not lead a whole film
/// astray, so a time far from the last one only counts if others agree with it.
#[derive(Clone, Copy, Debug, Default)]
struct Trust {
    last: Option<i64>,
    /// The first times that did not make sense, and their place in the file.
    odd: Option<(u64, Stamp)>,
    /// The last one of those that did not, and how many there were.
    doubt: Option<(i64, u32)>,
    /// How far apart the last two good ones were.
    step: i64,
}

/// Whether a time can follow another one.
fn is_near(from: i64, time: i64) -> bool {
    (-SECOND..=PAUSE).contains(&(time - from))
}

impl Trust {
    /// Whether a time makes sense. After so many that did not, but that agree with each
    /// other, it does as well.
    fn admits(&mut self, time: i64, patience: u32) -> bool {
        let count = match self.doubt {
            _ if self.last.is_none_or(|last| is_near(last, time)) => patience,
            Some((odd, count)) if is_near(odd, time) => count + 1,
            _ => 1,
        };
        if count < patience {
            self.doubt = Some((time, count));
            return false;
        }
        let step = self.last.map_or(0, |last| time - last);
        *self = Self {
            last: Some(time),
            odd: None,
            doubt: None,
            step: if (1..SECOND).contains(&step) {
                step
            } else {
                self.step
            },
        };
        true
    }
}

/// Reads the times that packets state, one after the other.
#[derive(Clone, Debug)]
pub struct Clocks {
    pub timeline: Timeline,
    /// The stream whose times say where another clock begins.
    guide: usize,
    /// By the number of the stream.
    trusts: Vec<Trust>,
}

impl Clocks {
    pub fn new(timeline: Timeline, guide: usize) -> Self {
        Self {
            timeline,
            guide,
            trusts: Vec::new(),
        }
    }

    /// Go on at another place in the file.
    pub fn jump(&mut self) {
        self.trusts.clear();
    }

    /// How far the guide got.
    pub fn reached(&self) -> Option<i64> {
        self.trusts.get(self.guide)?.last
    }

    /// What to make of the times in a stream that has something only now and then. Its last
    /// one says nothing about the next, but the guide is never far away.
    pub fn beside(&self, at: u64, stamp: Stamp) -> Stated {
        let moment = self.timeline.moment(at, stamp);
        let is_near = |time: i64| {
            let last = self.reached();
            last.is_none_or(|last| (-PAUSE..=PAUSE).contains(&(time - last)))
        };
        if moment.first().is_none_or(is_near) {
            return Stated {
                moment,
                ..Stated::default()
            };
        }
        Stated {
            doubt: true,
            ..Stated::default()
        }
    }

    /// What to make of the times that a packet of a stream states at a place in the file.
    pub fn read(&mut self, stream: usize, at: u64, stamp: Stamp) -> Stated {
        let mut stated = Stated {
            moment: self.timeline.moment(at, stamp),
            ..Stated::default()
        };
        if self.trusts.len() <= stream {
            self.trusts.resize(stream + 1, Trust::default());
        }
        let (Some(time), Some(trust)) = (stated.moment.first(), self.trusts.get_mut(stream)) else {
            return stated;
        };
        let before = *trust;
        let goes_on = |last: i64| (last - SECOND..last + HOLE).contains(&time);
        let other = before.last.is_some_and(|last| !goes_on(last));
        // The guide finds out where another clock begins. Until then the others wait.
        let patience = if other && stream != self.guide { 16 } else { 2 };
        if !trust.admits(time, patience) {
            if trust.doubt.is_some_and(|(_, count)| count == 1) {
                trust.odd = Some((at, stamp));
            }
            return Stated {
                doubt: true,
                ..Stated::default()
            };
        }
        // If this one goes on where the last good one was, the others were mistakes.
        let mistaken = before.last.is_none_or(|last| is_near(last, time));
        let Some((from, odd)) = before.odd.filter(|_| !mistaken) else {
            return stated;
        };
        if other
            && stream == self.guide
            && let Some(first) = odd.decode.or(odd.present)
        {
            let next = before.last.unwrap_or(time) + before.step;
            self.timeline.join(from, first, next);
            stated.moment = self.timeline.moment(at, stamp);
            (trust.last, trust.step) = (stated.moment.first(), before.step);
        }
        if before.doubt.is_some_and(|(_, count)| count == 1) {
            stated.before = Some(self.timeline.moment(from, odd));
        }
        stated
    }
}

/// The times that packets state, by where they begin in their stream.
#[derive(Debug, Default)]
pub struct Stamps(VecDeque<(u64, Stated)>);

impl Stamps {
    pub fn push(&mut self, at: u64, stated: Stated) {
        if let (Some(moment), Some((_, last))) = (stated.before, self.0.back_mut()) {
            (last.moment, last.doubt) = (moment, false);
        }
        self.0.push_back((at, stated));
        if self.0.len() > MAX_STAMPS {
            self.0.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// What belongs to a picture or a frame that begins here: the times of the packet in
    /// which it begins, if it is the first one there.
    pub fn take(&mut self, at: u64) -> Stated {
        let mut stated = Stated::default();
        while let Some((_, next)) = self.0.pop_front_if(|(from, _)| *from <= at) {
            stated = next;
        }
        stated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(raw: u64) -> Stamp {
        Stamp {
            present: Some(raw),
            decode: None,
        }
    }

    #[test]
    fn times_go_on_after_a_lap() {
        let first = Timeline::LAP as u64 - 1000;
        let timeline = Timeline::new(first);
        let ticks = |raw| timeline.ticks(0, raw) - first as i64;
        assert_eq!((ticks(first), ticks(first + 999)), (0, 999));
        assert_eq!(
            (ticks(0), ticks(5 * SECOND as u64)),
            (1000, 1000 + 5 * SECOND)
        );
        assert_eq!(ticks(first - 500), -500);
        assert_eq!(Timeline::distance(first, 0), 1000);
        assert_eq!(Timeline::distance(0, first), -1000);
    }

    #[test]
    fn what_comes_now_and_then_is_measured_by_the_guide() {
        let mut clocks = Clocks::new(Timeline::new(0), 0);
        let raw = |seconds: i64| (seconds * SECOND) as u64;
        let beside = |clocks: &Clocks, seconds| {
            let stated = clocks.beside(0, stamp(raw(seconds)));
            (
                stated.moment.present.map(|time| time / SECOND),
                stated.doubt,
            )
        };
        // Nobody knows better yet.
        assert_eq!(beside(&clocks, 70), (Some(70), false));
        for second in 0..5000 {
            clocks.read(0, 0, stamp(raw(second)));
        }
        // The last one was over an hour ago.
        assert_eq!(beside(&clocks, 5010), (Some(5010), false));
        assert_eq!(beside(&clocks, 4990), (Some(4990), false));
        assert_eq!(beside(&clocks, 5100), (None, true));
        assert_eq!(beside(&clocks, 70), (None, true));
        // Without a time there is nothing to doubt.
        assert_eq!(clocks.beside(0, Stamp::default()), Stated::default());
    }

    #[test]
    fn what_comes_before_the_start_of_the_clock_is_negative() {
        let timeline = Timeline::new(100);
        assert_eq!(timeline.ticks(0, 0), 0);
        assert_eq!(timeline.ticks(0, Timeline::LAP as u64 - 900), -900);
    }

    #[test]
    fn nothing_is_decoded_after_it_is_shown() {
        let timeline = Timeline::new(0);
        let decode = |present: Option<u64>, decode: u64| {
            let decode = Some(decode);
            timeline.moment(0, Stamp { present, decode }).decode
        };
        assert_eq!(decode(Some(7200), 7200), Some(7200));
        assert_eq!(decode(Some(7200), 7201), None);
        assert_eq!(decode(None, 7201), Some(7201));
    }

    #[test]
    fn another_clock_goes_on_where_the_first_one_ended() {
        let mut timeline = Timeline::new(50_000);
        timeline.join(1_000, 700, 140_000);
        timeline.join(5_000, 90_000, 230_000);
        assert_eq!(timeline.ticks(999, 60_000), 60_000);
        assert_eq!(timeline.ticks(1_000, 700), 140_000);
        assert_eq!(timeline.ticks(4_999, 90_700), 230_000);
        assert_eq!(timeline.ticks(1 << 40, 0), 140_000);
    }

    #[test]
    fn a_clock_that_always_starts_again_takes_no_room() {
        let mut timeline = Timeline::new(0);
        for place in 1..=200_000 {
            timeline.join(place, 0, place as i64 * HOLE);
        }
        assert_eq!(timeline.others.len(), MAX_SECTIONS);
    }

    #[test]
    fn one_mistake_does_not_lead_astray() {
        let mut clocks = Clocks::new(Timeline::new(0), 0);
        let mut time = |raw| clocks.read(0, raw, stamp(raw)).moment.present;
        assert_eq!(time(3600), Some(3600));
        assert_eq!(time(9_000_000), None);
        assert_eq!(time(7200), Some(7200));
        // A long pause is no mistake, as the next time shows.
        assert_eq!(time(90_000_000), None);
        assert_eq!(time(90_003_600), Some(90_003_600));
    }

    #[test]
    fn a_clock_that_starts_again_goes_on() {
        let mut clocks = Clocks::new(Timeline::new(9_000_000), 0);
        let mut at = 0;
        let mut time = |stream, raw| {
            at += 10;
            clocks.read(stream, at, stamp(raw)).moment.present
        };
        for raw in [9_000_000, 9_003_600, 9_007_200] {
            assert_eq!(time(0, raw), Some(raw as i64));
            assert_eq!(time(1, raw + 9), Some(raw as i64 + 9));
        }
        // The sound can be there before the first picture, and nobody knows its time.
        assert_eq!(time(1, 500), None);
        assert_eq!(time(1, 2300), None);
        assert_eq!(time(0, 1000), None);
        assert_eq!(time(1, 4100), None);
        assert_eq!(time(0, 4600), Some(9_014_400));
        assert_eq!(time(1, 4600), Some(9_014_400));
        assert_eq!(clocks.reached(), Some(9_014_400));
    }

    #[test]
    fn a_clock_far_ahead_is_another_one() {
        let mut clocks = Clocks::new(Timeline::new(0), 0);
        let mut at = 0;
        let mut time = |raw: i64| {
            at += 10;
            clocks.read(0, at, stamp(raw as u64)).moment.present
        };
        assert_eq!((time(0), time(3600)), (Some(0), Some(3600)));
        // Less than an hour is a hole.
        let later = 3000 * SECOND;
        assert_eq!(
            (time(later), time(later + 3600)),
            (None, Some(later + 3600))
        );
        let other = 10 * HOLE;
        assert_eq!(
            (time(other), time(other + 3600)),
            (None, Some(later + 10_800))
        );
        // And back to the first one, which went on in between.
        let back = later + 30 * SECOND;
        assert_eq!((time(back), time(back + 3600)), (None, Some(back + 3600)));
    }

    #[test]
    fn a_picture_gets_the_times_of_the_packet_in_which_it_begins() {
        let mut stamps = Stamps::default();
        for (at, present) in [(0, 1), (10, 2), (20, 3)] {
            let moment = Moment {
                present: Some(present),
                decode: None,
            };
            stamps.push(
                at,
                Stated {
                    moment,
                    ..Stated::default()
                },
            );
        }
        assert_eq!(stamps.take(15).moment.present, Some(2));
        // Another one in the same packet has none.
        assert_eq!(stamps.take(18), Stated::default());
        assert_eq!(stamps.take(20).moment.present, Some(3));
    }

    #[test]
    fn a_time_in_doubt_counts_once_the_next_one_agrees() {
        let mut clocks = Clocks::new(Timeline::new(0), 0);
        let mut stamps = Stamps::default();
        let mut push = |stamps: &mut Stamps, raw: i64| {
            let stated = clocks.read(0, raw as u64, stamp(raw as u64));
            stamps.push(raw as u64, stated);
        };
        push(&mut stamps, 0);
        let later = 60 * SECOND;
        push(&mut stamps, later);
        assert_eq!(stamps.take(0).moment.present, Some(0));
        push(&mut stamps, later + 3600);
        let stated = stamps.take(later as u64);
        assert_eq!((stated.moment.present, stated.doubt), (Some(later), false));
        // This one was a mistake, and still is.
        push(&mut stamps, 600 * SECOND);
        push(&mut stamps, later + 7200);
        let stated = stamps.take(600 * SECOND as u64);
        assert_eq!(stated.moment.present, Some(later + 7200));
    }
}
