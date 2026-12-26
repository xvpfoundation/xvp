//! Find a moment in a file without an index, by the times that its packets state.

use super::timeline::{LONGEST, SECOND, Timeline};
use super::{Found, Walk, pes::Stamp};
use crate::file::window::{Need, Window};

/// How long before the wanted moment to land, at most and at least. Pictures build on
/// others from before, so a reader has to begin earlier anyway.
const EARLY: (i64, i64) = (3 * SECOND, SECOND);
/// Within this many bytes it is as well to read on.
const CLOSE: u64 = 256 * 1024;
/// How far to look for a time from one place on.
const REACH: u64 = 2 * 1024 * 1024;
/// It takes no more places than this to find one byte among all that a file can have.
const MAX_PLACES: u32 = 64;

/// A place in a file, and what the clock shows there.
pub type Place = (u64, i64);

/// Looks for the next time in a file, from one place on.
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    from: u64,
    /// Where the packets begin that it looks at. There can be none at all for a while.
    begin: u64,
    /// The first time in another stream.
    other: Option<(u64, u64)>,
}

impl Probe {
    /// Send a walk to a place, and look there.
    pub fn new(walk: &mut Walk, from: u64) -> Self {
        walk.jump(from);
        Self {
            from,
            begin: from,
            other: None,
        }
    }

    /// Where it began.
    pub fn from(&self) -> u64 {
        self.from
    }

    /// A time of the guide, as the file states it, and its place. If there is none close to
    /// where the packets begin, that of another stream has to do. None if there are none at
    /// all.
    pub fn run(
        &mut self,
        walk: &mut Walk,
        window: &Window,
        guide: usize,
    ) -> Result<Option<(u64, u64)>, Need> {
        loop {
            let near = CLOSE / if self.other.is_some() { 2 } else { 1 };
            let passed = walk.at().saturating_sub(self.begin);
            if passed > near && self.other.is_some() || passed > REACH {
                return Ok(self.other);
            }
            match walk.next(window)? {
                // It would take many reads to go through a hole. So look further ahead each time.
                Found::Nothing if walk.hole().is_some() => {
                    let passed = walk.at().saturating_sub(self.from);
                    if passed > REACH {
                        return Ok(self.other);
                    }
                    self.begin = self.from + (4 * passed).min(REACH);
                    walk.jump(self.begin);
                }
                Found::Nothing => {}
                Found::End => return Ok(self.other),
                Found::Piece(piece) => {
                    let raw = piece
                        .stamp
                        .and_then(|Stamp { present, decode }| decode.or(present));
                    let Some(raw) = raw else { continue };
                    if piece.stream == guide {
                        return Ok(Some((piece.at, raw)));
                    }
                    self.other.get_or_insert((piece.at, raw));
                }
            }
        }
    }
}

/// A stretch of the file without a time that makes sense. It is damage, or something else
/// that somebody put into the film, with a clock of its own.
#[derive(Clone, Copy, Debug)]
struct Odd {
    /// Where it was found, and the last place in it.
    from: u64,
    last: u64,
}

/// Finds the place to begin with, so that a moment comes soon after it.
pub struct Hunt {
    goal: i64,
    /// A place before it, and one behind it.
    low: Place,
    high: Place,
    /// Whether the time of the latter is only a guess.
    guessed: bool,
    /// The stretch on whose other side it looks for a time.
    odd: Option<Odd>,
    /// The last place in the stretch that begins at the upper end, and the first one behind
    /// that.
    beyond: Option<(u64, Place)>,
    /// The end of such a stretch, once it is clear that the moment lies in it or behind it.
    floor: u64,
    count: u32,
    probe: Option<Probe>,
}

impl Hunt {
    /// Look for a moment between the start and the end of a file. `guessed` says that nobody
    /// knows the time of the end, because it is the last to arrive.
    pub fn new(goal: i64, low: Place, high: Place, guessed: bool) -> Self {
        Self {
            goal,
            low,
            high,
            guessed,
            odd: None,
            beyond: None,
            floor: 0,
            count: 0,
            probe: None,
        }
    }

    /// Look for an earlier moment, by so many ticks. Say so before the first step.
    pub fn lead(&mut self, ticks: i64) {
        self.goal -= ticks;
    }

    /// The place, once it is found.
    pub fn run(
        &mut self,
        walk: &mut Walk,
        window: &Window,
        timeline: &Timeline,
        guide: usize,
    ) -> Result<u64, Need> {
        loop {
            let Some(probe) = &mut self.probe else {
                let Some(next) = self.next() else {
                    return Ok(self.low.0);
                };
                self.probe = Some(Probe::new(walk, next));
                continue;
            };
            let found = probe.run(walk, window, guide)?;
            let Probe { from, begin, .. } = *probe;
            self.probe = None;
            if self.learn(from, begin, found.map(|(at, raw)| timeline.ticks(at, raw))) {
                return Ok(begin);
            }
        }
    }

    // Take in the time at a place, and where the packets with it begin. True if that is the
    // one to begin with.
    fn learn(&mut self, from: u64, begin: u64, time: Option<i64>) -> bool {
        self.count += 1;
        let last = if self.guessed {
            i64::MAX
        } else {
            self.high.1 + SECOND
        };
        let sense = self.low.1 - SECOND..=last;
        match (time.filter(|time| sense.contains(time)), &mut self.odd) {
            (None, Some(odd)) => odd.last = from,
            (None, None) if self.floor > self.low.0 => self.floor = from,
            (None, None) => self.odd = Some(Odd { from, last: from }),
            (Some(time), odd) if time > self.goal - EARLY.1 => {
                let odd = odd.take();
                self.beyond = odd.map(|odd| (odd.last, (from, time)));
                self.high = (odd.map_or(from, |odd| odd.from), time);
                self.guessed = false;
            }
            (Some(time), odd) => {
                *odd = None;
                if self.guessed {
                    // This tells more about how many bytes a second takes.
                    let (bytes, ticks) = (begin - self.low.0, time - self.low.1);
                    let rest = self.high.0.saturating_sub(begin) as f64 / bytes.max(1) as f64;
                    self.high.1 = time + (rest * ticks.max(1) as f64).min(LONGEST) as i64;
                }
                self.low = (begin, time);
                return time >= self.goal - EARLY.0;
            }
        }
        false
    }

    // Where to look next. None if the place before the moment is as good as any.
    fn next(&mut self) -> Option<u64> {
        if self.count >= MAX_PLACES {
            return None;
        }
        if let Some(Odd { from, last }) = self.odd {
            // What follows tells on which side of it the moment lies. If the upper end is in
            // such a stretch too, one look halfway shows whether they are the same.
            let next = match self.beyond {
                None => last + (last - from).max(REACH),
                Some(_) if last == from => from.midpoint(self.high.0).max(from + CLOSE),
                Some(_) => self.high.0,
            };
            if next < self.high.0 {
                return Some(next);
            }
            self.odd = None;
            self.beyond.get_or_insert((last, self.high));
            self.high.0 = from;
        }
        let next = self.guess();
        if next.is_none()
            && self.low.1 < self.goal - EARLY.0
            && let Some((last, behind)) = self.beyond.take()
        {
            (self.floor, self.high) = (last, behind);
            return self.guess();
        }
        next
    }

    fn guess(&self) -> Option<u64> {
        let ((from, start), (to, end)) = (self.low, self.high);
        let from = from.max(self.floor);
        let aim = self.goal - (EARLY.0 + EARLY.1) / 2;
        let size = to.saturating_sub(from);
        if aim <= start || size <= CLOSE {
            return None;
        }
        // Files have about as many bytes in every second. If that leads nowhere, half of the
        // way always does.
        let part = (aim - start) as f64 / (end - start).max(1) as f64;
        // The same if nobody knows the end. What lies far behind the moment is not here yet.
        let half = self.count % 3 == 2 || self.guessed && part > 0.5;
        let part = if half { 0.5 } else { part };
        let step = (size as f64 * part) as u64;
        Some(from + step.clamp(CLOSE / 4, size - CLOSE / 4))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many places it takes to find a moment in a file that has a clock like this, and
    /// what it shows in the last one.
    fn places(size: u64, clock: impl Fn(u64) -> i64, goal: i64) -> (u32, i64) {
        let mut hunt = Hunt::new(goal, (0, clock(0)), (size, clock(size)), false);
        while let Some(next) = hunt.next() {
            assert!(next > hunt.low.0 && next < hunt.high.0);
            assert!(hunt.count < MAX_PLACES);
            let time = Some(clock(next)).filter(|&time| time != i64::MIN);
            if hunt.learn(next, next, time) {
                return (hunt.count, clock(next));
            }
        }
        (hunt.count, hunt.low.1)
    }

    #[test]
    fn a_steady_file_takes_one_look() {
        // Two hours with a megabyte in every second.
        let clock = |at: u64| at as i64 * SECOND / 1_000_000;
        for goal in [10, 60, 3_000, 7_199] {
            let (count, time) = places(7_200_000_000, clock, goal * SECOND);
            assert_eq!(count, 1, "{goal}");
            assert!((SECOND..=3 * SECOND).contains(&(goal * SECOND - time)));
        }
        // The first seconds are close enough.
        assert_eq!(places(7_200_000_000, clock, SECOND), (0, 0));
    }

    #[test]
    fn an_unsteady_file_takes_a_few() {
        // The second half has ten times as many bytes as the first one.
        let clock = |at: u64| {
            let first = at.min(400_000_000) * 9;
            let second = at.saturating_sub(400_000_000);
            (first + second) as i64 / 1_000 * SECOND / 1_000
        };
        for goal in (100..7_000).step_by(171) {
            let (count, time) = places(4_000_000_000, clock, goal * SECOND);
            assert!(count <= 14, "{goal}: {count}");
            let early = goal * SECOND - time;
            assert!(early >= SECOND, "{goal}");
        }
    }

    #[test]
    fn a_moment_is_found_if_the_time_of_the_end_is_only_a_guess() {
        // An hour with a megabyte in every second. The guess is a quarter of that, or more.
        let size = 3_600_000_000;
        for end in [900, 3_600, 14_400] {
            for goal in (10..3_600).step_by(97) {
                let mut hunt = Hunt::new(goal * SECOND, (0, 0), (size, end * SECOND), true);
                let mut most = 0;
                while let Some(next) = hunt.next() {
                    most = most.max(next);
                    if hunt.learn(next, next, Some(next as i64 * SECOND / 1_000_000)) {
                        break;
                    }
                }
                let early = goal - hunt.low.0 as i64 / 1_000_000;
                assert!((1..=3).contains(&early), "{end} {goal} {early}");
                assert!(hunt.count < 12, "{end} {goal} {}", hunt.count);
                // Nobody waits for more than half of what comes behind the moment.
                let moment = goal as u64 * 1_000_000;
                assert!(most <= u64::midpoint(moment, size), "{end} {goal} {most}");
            }
        }
    }

    #[test]
    fn a_time_behind_a_hole_can_lie_past_the_upper_end() {
        let mut hunt = Hunt::new(60 * SECOND, (0, 0), (4_000_000, 90 * SECOND), true);
        assert!(!hunt.learn(2_000_000, 5_000_000, Some(SECOND)));
        assert_eq!(hunt.next(), None);
    }

    #[test]
    fn a_guess_about_the_end_has_a_limit() {
        // A day passes within a few bytes of the largest file.
        let day = 86_400 * SECOND;
        let mut hunt = Hunt::new(9 * day, (0, 0), (1 << 50, 2 * day), true);
        assert!(!hunt.learn(200, 200, Some(day)));
        assert!(hunt.high.1 > 9 * day);
    }

    #[test]
    fn what_has_no_place_in_the_film_does_not_lead_astray() {
        // An hour with half a megabyte in every second. In two places lie some minutes of
        // damage, or of something else that has another clock.
        for other in [i64::MIN, 0, 80_000 * SECOND] {
            let clock = |at: u64| match at {
                500_000_000..600_000_000 | 900_000_000..1_000_000_000 => other,
                _ => at as i64 * SECOND / 500_000 + 10_000 * SECOND,
            };
            for goal in [100, 1_205, 1_500, 1_700, 1_799, 2_004, 2_100, 3_500] {
                let goal = (goal + 10_000) * SECOND;
                let (count, time) = places(1_800_000_000, clock, goal);
                let early = goal - time;
                assert!(
                    (SECOND..=3 * SECOND).contains(&early),
                    "{other} {goal} {early}"
                );
                assert!(count <= 40, "{other} {goal} {count}");
            }
            // Only the way through all of that leads to this one.
            let (count, time) = places(1_800_000_000, clock, 12_001 * SECOND);
            assert!(
                (11_798..11_800).contains(&(time / SECOND)),
                "{other} {time}"
            );
            assert!(count <= 40, "{other} {count}");
        }
    }

    #[test]
    fn a_moment_right_behind_a_hole_is_found() {
        // The rest of the film has more bytes in a second, so the first guess lies in the hole,
        // and the first place behind that is already too late.
        let clock = |at: u64| {
            let seconds = match at {
                500_000_000..600_000_000 => return i64::MIN,
                0..600_000_000 => at as f64 / 600e6 * 1_100.,
                _ => 1_100. + (at as f64 - 600e6) / 1_200e6 * 2_500.,
            };
            (seconds * SECOND as f64) as i64
        };
        for goal in 1_104..1_120 {
            let (count, time) = places(1_800_000_000, clock, goal * SECOND);
            let early = goal * SECOND - time;
            assert!(
                (SECOND..=3 * SECOND).contains(&early) && count <= 40,
                "{goal} {early} {count}"
            );
        }
    }

    #[test]
    fn a_few_looks_are_enough_wherever_the_holes_are() {
        let mut state = 1_u64;
        let mut random = |most: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005) + 1;
            (state >> 33) % most.max(1)
        };
        let (mut sum, mut far) = (0, 0);
        for _ in 0..4_000 {
            let size = 200_000_000 + random(3_000_000_000);
            let holes = [0, 1].map(|_| {
                let from = random(size);
                (from, (from + 1_000_000 + random(150_000_000)).min(size))
            });
            // From some place on, the film has up to six times as many bytes in a second.
            let (dense, share) = (random(size), 1. / (1 + random(6)) as f64);
            let other = [i64::MIN, 0, 80_000 * SECOND][random(3) as usize];
            let clock = |at: u64| {
                if (1..size).contains(&at) && holes.iter().any(|(a, b)| (a..b).contains(&&at)) {
                    return other;
                }
                let lost = holes.map(|(from, to)| at.min(to).saturating_sub(from));
                let at = at.saturating_sub(lost.iter().sum());
                let bytes = at.min(dense) as f64 + at.saturating_sub(dense) as f64 * share;
                (bytes / 500e3 * SECOND as f64) as i64 + 10_000 * SECOND
            };
            let (start, end) = (clock(0), clock(size));
            let goal = start + random((end - start) as u64) as i64;
            let (count, time) = places(size, clock, goal);
            assert!(goal - time >= SECOND || time < start + 3 * SECOND);
            sum += count;
            far += u32::from(goal - time > 3 * SECOND);
        }
        // Between two holes close to each other, a moment is hard to find.
        assert!(sum < 6 * 4_000 && far < 10, "{sum} {far}");
    }

    #[test]
    fn a_clock_that_makes_no_sense_ends_the_search() {
        for clock in [
            |_| 0,
            |at: u64| -(at as i64),
            |at: u64| (at as i64 * 7919) % 100_000_007,
        ] {
            places(1 << 40, clock, 50_000_000);
        }
    }
}
