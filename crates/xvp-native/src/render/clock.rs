//! Where playback is.
//!
//! A sound device tells only now and then what was heard, and never exactly. Pictures
//! need to know for every moment, also for those to come. So the position is a line that
//! goes on by the steady clock of the device, and what the sound says bends it a little.

use std::{
    collections::VecDeque,
    ops::{Add, Sub},
    time::Duration,
};
use xvp_core::time::Time;

/// A moment on the steady clock of the device, which counts nanoseconds from any origin.
/// Displays, decoders and sound devices all have to use the same one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(i64);

impl Instant {
    /// The moment at which the clock shows this.
    pub const fn from_nanos(nanos: i64) -> Self {
        Self(nanos)
    }

    /// What the clock shows.
    pub const fn nanos(self) -> i64 {
        self.0
    }

    /// How many nanoseconds after another moment this is. Negative if it was before.
    pub const fn since(self, other: Self) -> i64 {
        self.0.saturating_sub(other.0)
    }

    /// This many nanoseconds later, or earlier if negative.
    pub const fn shifted(self, nanos: i64) -> Self {
        Self(self.0.saturating_add(nanos))
    }
}

impl Add<Duration> for Instant {
    type Output = Self;
    fn add(self, duration: Duration) -> Self {
        self.shifted(i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX))
    }
}

impl Sub<Duration> for Instant {
    type Output = Self;
    fn sub(self, duration: Duration) -> Self {
        self.shifted(-i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX))
    }
}

/// Units of media time in a nanosecond.
const UNITS: f64 = Time::PER_SECOND as f64 / 1e9;

/// How much of a difference to make up for at a time. Most of it is noise.
const GAIN: f64 = 0.25;
/// The line bends by no more than this part of the time that passed, so that no picture
/// moves to another refresh because of it.
const BEND: f64 = 0.005;
/// If it has to go further, it is a bit slower or faster for so many nanoseconds. Nobody sees
/// that, but everybody sees when a picture stands still or some are left out.
const EASE: i64 = 600_000_000;

/// A line from a position on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Line {
    /// The moment at which the line begins.
    pub from: Instant,
    /// The position at that moment.
    pub at: Time,
    /// How much media goes by in the same time. Zero stands still.
    pub rate: f64,
}

impl Line {
    /// The position at a moment. Before its beginning, the line stands still.
    pub fn position(&self, now: Instant) -> Time {
        self.reckon(now.max(self.from))
    }

    /// Where the line would be at a moment if it had no beginning.
    fn reckon(&self, at: Instant) -> Time {
        let passed = at.since(self.from) as f64 * self.rate * UNITS;
        self.at + Time::from_units(passed.round() as i64)
    }

    /// When the line gets to a position. A position before its beginning lies in the past.
    /// None if it never gets there.
    fn when(&self, time: Time) -> Option<Instant> {
        if self.rate <= 0. {
            return None;
        }
        let distance = (time - self.at).units() as f64 / (self.rate * UNITS);
        Some(self.from.shifted(distance.round() as i64))
    }
}

/// The clock of one player.
///
/// It is a short list of lines. A change of speed is heard only after what the device has
/// already, so it is planned as a line that begins a moment later. If the viewer turns the
/// speed further and further, several of them can wait.
#[derive(Debug)]
pub struct Clock {
    /// Each one counts until the next one begins.
    lines: VecDeque<Line>,
    /// Playback has come this far, and never goes back.
    told: Time,
    /// When the sound told its position last.
    heard: Option<Instant>,
}

impl Clone for Clock {
    fn clone(&self) -> Self {
        Self {
            lines: self.lines.clone(),
            ..*self
        }
    }

    /// This happens all the time, so it does not ask for new memory.
    fn clone_from(&mut self, other: &Self) {
        self.lines.clone_from(&other.lines);
        (self.told, self.heard) = (other.told, other.heard);
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            lines: [Line::default()].into(),
            told: Time::ZERO,
            heard: None,
        }
    }
}

impl Clock {
    /// The position at a moment.
    pub fn position(&self, now: Instant) -> Time {
        self.told.max(position(self.lines.iter(), now))
    }

    /// When the clock gets to a position, or when it was there. None if it stands still.
    pub fn when(&self, time: Time) -> Option<Instant> {
        let ends = self.lines.iter().skip(1).map(|next| Some(next.from));
        let mut lines = self.lines.iter().zip(ends.chain([None]));
        lines.find_map(|(line, end)| {
            let when = line.when(time)?;
            end.is_none_or(|end| when < end).then_some(when)
        })
    }

    /// The lines that count now and later, in their order, and the position before which
    /// it is not. With them, others can tell the position without asking.
    pub fn lines(&self) -> (impl Iterator<Item = &Line>, Time) {
        (self.lines.iter(), self.told)
    }

    /// The last line, which counts from its beginning on.
    pub fn line(&self) -> Line {
        self.lines.back().copied().unwrap_or_default()
    }

    /// Whether it moves, or will as soon as its last line begins.
    pub fn is_running(&self) -> bool {
        self.line().rate > 0.
    }

    /// Stand still at a position. This is the only way back.
    pub fn stand(&mut self, at: Time) {
        self.lines.clear();
        self.lines.push_back(Line {
            at,
            ..Line::default()
        });
        self.told = at;
        self.heard = None;
    }

    /// Go on from a position that counts at this moment. The moment can lie ahead: until
    /// then everything stays as it was.
    pub fn run(&mut self, at: Time, from: Instant, rate: f64, now: Instant) {
        self.told = self.position(now);
        // What was planned for later is not wanted any more.
        while self.lines.back().is_some_and(|line| line.from >= from) {
            self.lines.pop_back();
        }
        self.lines.push_back(Line { from, at, rate });
        self.tidy(now);
        self.heard = None;
    }

    /// Change the speed from a moment on, wherever the clock is by then.
    pub fn bend(&mut self, from: Instant, rate: f64, now: Instant) {
        let from = from.max(now);
        let at = position(self.lines.iter(), from);
        self.run(at, from, rate, now);
    }

    /// The device plays slower or faster than expected. From now on the clock does the same,
    /// or as soon as its last line begins. What the sound has said about that line still
    /// counts.
    pub fn pace(&mut self, rate: f64, now: Instant) {
        let heard = self.heard;
        self.bend(self.line().from, rate, now);
        self.heard = heard;
    }

    /// Others could see until this moment where playback was. It does not go back behind
    /// that.
    pub fn seen(&mut self, until: Instant) {
        self.told = self.position(until);
    }

    /// Go on like another clock, but from here, and never back.
    pub fn take(&mut self, other: Self, now: Instant) {
        self.told = self.position(now);
        self.lines = other.lines;
        self.heard = other.heard;
    }

    fn tidy(&mut self, now: Instant) {
        while self.lines.get(1).is_some_and(|line| line.from <= now) {
            self.lines.pop_front();
        }
    }

    /// By how much the sound is ahead of the line, if it was heard at this moment. None if
    /// that says nothing about it, because the clock stands or had another speed.
    pub fn off(&self, heard: Time, at: Instant) -> Option<Time> {
        let line = self.line();
        // At a start and on its way to the sound, the line is only planned, but it is the
        // right one. After a change of the speed, the sound can still be from before that.
        let before = self.lines.iter().rev().nth(1);
        let is_start = before.is_none_or(|before| before.rate <= 0.);
        let is_after = at >= line.from && heard >= line.at;
        let is_known = is_start || self.heard.is_some() || is_after;
        (line.rate > 0. && is_known).then(|| heard - line.reckon(at))
    }

    /// What is heard at a moment. The pictures can still be on their way to that.
    pub fn sound(&self, at: Instant) -> Time {
        match self.heard {
            Some(_) => self.line().reckon(at),
            None => position(self.lines.iter(), at),
        }
    }

    /// When a position is heard, or was heard. None if the clock stands still.
    pub fn hears(&self, time: Time) -> Option<Instant> {
        match self.heard {
            Some(_) => self.line().when(time),
            None => self.when(time),
        }
    }

    /// How far it is from where the clock is now to where the sound is now, if that was heard
    /// at a moment.
    pub fn way(&self, heard: Time, at: Instant, now: Instant) -> Time {
        let rate = self.line().rate;
        let line = Line {
            from: at,
            at: heard,
            rate,
        };
        line.reckon(now) - self.position(now)
    }

    /// Go with the sound. At a moment, playback had come so far for whoever listens. No
    /// clock counts exactly like another one, so this bends the line a little every time.
    pub fn follow(&mut self, heard: Time, at: Instant, now: Instant) {
        let last = self.heard.unwrap_or(self.line().from);
        let Some(off) = self.off(heard, at).filter(|_| at > last) else {
            return;
        };
        let most = at.since(last) as f64 * BEND * UNITS;
        let step = (off.units() as f64 * GAIN).clamp(-most, most);
        self.told = self.position(now);
        self.heard = Some(at);
        for line in &mut self.lines {
            line.at += Time::from_units(step as i64);
        }
        self.tidy(now);
    }

    /// The sound has just begun, and only now it is known when it is heard. So this counts,
    /// however far it is from here. If the sound comes later than expected, the clock waits
    /// until the sound is there.
    pub fn adopt(&mut self, heard: Time, at: Instant, now: Instant) {
        let rate = self.line().rate;
        if rate <= 0. {
            return;
        }
        self.told = self.position(now);
        // The moment can lie ahead, and the line has to count now.
        let from = at.min(now);
        let line = Line {
            from: at,
            at: heard,
            rate,
        };
        self.lines.clear();
        self.lines.push_back(Line {
            from,
            at: line.reckon(from),
            rate,
        });
        self.heard = Some(at);
    }

    /// The same without a jump, if the sound is not far away. The clock gets there within a
    /// moment.
    pub fn ease(&mut self, heard: Time, at: Instant, now: Instant) {
        let rate = self.line().rate;
        if rate <= 0. {
            return;
        }
        let goal = Line {
            from: at,
            at: heard,
            rate,
        };
        let from = now.shifted(EASE);
        let goal = Line {
            from,
            at: goal.reckon(from),
            rate,
        };
        let here = self.position(now);
        let way = (goal.at - here).units() as f64;
        let line = Line {
            from: now,
            at: here,
            rate: (way / (EASE as f64 * UNITS)).max(0.),
        };
        self.told = here;
        self.lines = [line, goal].into();
        self.heard = Some(at);
    }
}

/// Where lines are at a moment, each of which counts until the next one begins.
pub fn position<'a>(lines: impl Iterator<Item = &'a Line>, now: Instant) -> Time {
    let mut lines = lines.peekable();
    let mut counts = lines.next();
    while let Some(line) = lines.next_if(|line| line.from <= now) {
        counts = Some(line);
    }
    counts.map_or(Time::ZERO, |line| line.position(now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::scaled;

    const START: Instant = Instant::from_nanos(5_000_000_000);

    fn ms(milliseconds: i64) -> Time {
        Time::from_millis(milliseconds)
    }

    fn after(milliseconds: i64) -> Instant {
        START.shifted(milliseconds * 1_000_000)
    }

    fn running(rate: f64) -> Clock {
        let mut clock = Clock::default();
        clock.stand(ms(1000));
        clock.run(ms(1000), START, rate, START);
        clock
    }

    #[test]
    fn a_line_goes_both_ways() {
        for rate in [0.25, 0.5, 1., 1.05, 2., 4.] {
            let clock = running(rate);
            for milliseconds in [0, 1, 16, 999, 3_600_000, 86_400_000] {
                let now = after(milliseconds);
                let position = clock.position(now);
                let expected = 1000. + milliseconds as f64 * rate;
                assert!((position.as_seconds() * 1000. - expected).abs() < 1e-6);
                let when = clock.when(position).unwrap();
                assert!(when.since(now).abs() <= 3, "{rate} {milliseconds}");
            }
            // Something that was due before the line began lies in the past.
            assert!(clock.when(ms(900)).unwrap() < START);
        }
    }

    #[test]
    fn a_clock_that_stands_gets_nowhere() {
        let mut clock = running(1.);
        clock.stand(clock.position(after(500)));
        assert_eq!(clock.position(after(9000)), ms(1500));
        assert_eq!(clock.when(ms(1500)), None);
        assert!(!clock.is_running());
        // Sound that comes late says nothing about it.
        clock.follow(ms(1700), after(600), after(610));
        clock.adopt(ms(1700), after(600), after(610));
        assert_eq!(clock.position(after(9000)), ms(1500));
    }

    #[test]
    fn the_speed_can_change_in_the_moment_of_the_start() {
        let mut clock = Clock::default();
        clock.stand(ms(700));
        clock.run(ms(700), START, 1., START);
        clock.bend(START, 2., START);
        assert_eq!(clock.position(START), ms(700));
        assert_eq!(clock.position(after(100)), ms(900));
    }

    #[test]
    fn a_line_that_begins_later_leaves_the_old_one_until_then() {
        // From twice the speed to half of it, 100 ms ahead.
        let mut clock = running(2.);
        clock.bend(after(200), 0.5, after(100));
        assert_eq!(clock.position(after(150)), ms(1300));
        assert_eq!(clock.position(after(200)), ms(1400));
        assert_eq!(clock.position(after(400)), ms(1500));
        assert_eq!(clock.when(ms(1300)), Some(after(150)));
        assert_eq!(clock.when(ms(1500)), Some(after(400)));
        // One that stood still begins to move.
        let mut clock = Clock::default();
        clock.stand(ms(700));
        clock.run(ms(700), after(80), 1., START);
        assert!(clock.is_running());
        assert_eq!(clock.position(after(79)), ms(700));
        assert_eq!(clock.position(after(90)), ms(710));
        // A picture can lie before the position that shows it, and come late.
        assert_eq!(clock.when(ms(690)), Some(after(70)));
    }

    #[test]
    fn many_changes_of_speed_can_wait_at_the_same_time() {
        // Each one is heard 200 ms later.
        let mut clock = running(1.);
        clock.bend(after(200), 1.25, START);
        clock.bend(after(250), 1.5, after(50));
        clock.bend(after(300), 2., after(100));
        let position = |at| clock.position(after(at));
        assert_eq!(position(100), ms(1100));
        assert_eq!(position(200), ms(1200));
        assert_eq!(position(240), ms(1250));
        assert_eq!(position(290), Time::from_micros(1_322_500));
        assert_eq!(position(400), Time::from_micros(1_537_500));
        assert_eq!(clock.when(ms(1250)), Some(after(240)));
        assert_eq!(clock.when(Time::from_micros(1_537_500)), Some(after(400)));
        // A faster device can take the place of those that wait.
        clock.bend(after(150), 1., after(110));
        assert_eq!(clock.position(after(300)), ms(1300));
        assert_eq!(clock.lines().0.count(), 2);
    }

    #[test]
    fn the_first_word_of_the_sound_counts() {
        // It came out 80 ms later than expected, so the clock waits for it.
        let mut clock = running(1.);
        clock.adopt(ms(1020), after(100), after(110));
        assert_eq!(clock.position(after(110)), ms(1110));
        assert_eq!(clock.position(after(189)), ms(1110));
        assert_eq!(clock.position(after(200)), ms(1120));
        assert_eq!(clock.when(ms(1130)), Some(after(210)));
        // Or earlier.
        let mut clock = running(1.);
        clock.adopt(ms(1120), after(100), after(110));
        assert_eq!(clock.position(after(110)), ms(1130));
        // Or even before the line begins.
        let mut clock = Clock::default();
        clock.stand(ms(700));
        clock.run(ms(700), after(80), 1., START);
        clock.adopt(ms(700), after(50), after(60));
        assert_eq!(clock.position(after(60)), ms(710));
        // A device can also know what will be heard soon.
        let mut clock = Clock::default();
        clock.stand(ms(700));
        clock.run(ms(700), after(80), 1., START);
        clock.adopt(ms(705), after(65), after(50));
        assert_eq!(clock.position(after(55)), ms(700));
        assert_eq!(clock.position(after(65)), ms(705));
    }

    #[test]
    fn the_sound_is_where_the_clock_still_has_to_go() {
        let mut clock = running(1.);
        // As long as nobody has heard it, it is where the clock is.
        assert_eq!(clock.sound(after(100)), ms(1100));
        assert_eq!(clock.hears(ms(1100)), Some(after(100)));
        clock.ease(ms(1200), after(100), after(100));
        assert_eq!(clock.position(after(100)), ms(1100));
        assert_eq!(clock.sound(after(100)), ms(1200));
        assert_eq!(clock.hears(ms(1300)), Some(after(200)));
        assert_eq!(clock.position(after(800)), clock.sound(after(800)));
    }

    #[test]
    fn nobody_sees_how_the_clock_gets_to_the_sound() {
        for (rate, off) in [(1., 60), (1., -60), (2., 100), (0.5, -30), (4., 0)] {
            let mut clock = running(rate);
            let (at, now) = (after(100), after(110));
            let heard = clock.position(at) + ms(off);
            let mut last = clock.position(now);
            clock.ease(heard, at, now);
            assert_eq!(clock.position(now), last);
            // What comes in the meantime is compared with where it goes.
            let sound = |after: i64| heard + scaled(ms(after - 100), rate);
            assert_eq!(clock.off(sound(300), after(300)), Some(Time::ZERO));
            for step in 12..111 {
                let position = clock.position(after(step * 10));
                let passed = (position - last).as_seconds() * 100. / rate;
                assert!((0.89..1.11).contains(&passed), "{rate} {off}: {passed}");
                last = position;
            }
            let micro = Time::from_micros(1);
            assert!(last.is_near(sound(1100), micro), "{rate} {off}: {last:?}");
            assert_eq!(clock.line().rate.to_bits(), rate.to_bits());
        }
        // On its way, it hears that the device is slower than everybody thought.
        let mut clock = running(1.);
        clock.ease(ms(1160), after(100), after(100));
        clock.pace(0.9, after(300));
        assert_eq!(clock.position(after(700)), ms(1760));
        assert_eq!(clock.position(after(800)), ms(1850));
        assert_eq!(clock.off(ms(1850), after(800)), Some(Time::ZERO));
        assert_eq!(clock.off(ms(1490), after(400)), Some(Time::ZERO));
        // Before a start, everybody knows how it will go on.
        let mut clock = Clock::default();
        clock.stand(ms(700));
        clock.run(ms(700), after(200), 1., START);
        assert_eq!(clock.off(ms(720), after(50)), Some(ms(170)));
        // One that stands has nowhere to go.
        let mut clock = Clock::default();
        clock.stand(ms(700));
        clock.ease(ms(730), START, START);
        assert_eq!(clock.position(after(1000)), ms(700));
    }

    #[test]
    fn a_change_of_speed_that_is_planned_stays_planned() {
        let mut clock = running(1.);
        clock.bend(after(300), 2., after(100));
        // This was heard at the old speed, and nobody can compare it with the new one.
        assert_eq!(clock.off(ms(1150), after(150)), None);
        clock.follow(ms(1150), after(150), after(200));
        assert_eq!(clock.position(after(200)), ms(1200));
        assert_eq!(clock.position(after(400)), ms(1500));
    }

    #[test]
    fn noise_does_not_move_pictures() {
        let mut clock = running(1.);
        clock.follow(ms(1000), START, START);
        for n in 1..200 {
            let [at, now] = [after(n * 500), after(n * 500 + 8)];
            let noise = [3, -4, 0, 5, -5, 2][n as usize % 6];
            let before = clock.position(now);
            clock.follow(ms(1000 + n * 500 + noise), at, now);
            // It moves a little, and never back.
            let step = (clock.position(now) - before).as_seconds();
            assert!((0. ..=0.0025).contains(&step), "{step}");
            let later = clock.position(now + Duration::from_millis(5));
            assert!(later.is_near(ms(1013 + n * 500), ms(4)), "{later:?}");
        }
    }

    #[test]
    fn a_device_that_counts_faster_is_followed() {
        // 300 millionths, which is more than any crystal is off.
        for off in [150, -150] {
            let mut clock = running(1.);
            for n in 0..240 {
                let heard = Time::from_micros(1_000_000 + n * 500_000 + n * off);
                let at = after(n * 500);
                clock.follow(heard, at, at);
                let position = clock.position(at + Duration::from_millis(5));
                assert!(position.is_near(heard + ms(5), ms(1)));
            }
        }
    }

    #[test]
    fn what_was_taken_before_a_line_says_nothing_about_it() {
        let mut clock = running(1.);
        clock.bend(after(100), 2., after(50));
        // It is heard later than expected, and still at the old speed.
        assert_eq!(clock.off(ms(1090), after(130)), None);
        assert_eq!(clock.off(ms(1110), after(130)), Some(ms(-50)));
    }

    #[test]
    fn words_that_come_out_of_order_change_nothing() {
        let mut clock = running(1.);
        clock.follow(ms(2003), after(1000), after(1000));
        let line = clock.line();
        clock.follow(ms(1400), after(500), after(1001));
        clock.follow(ms(1900), after(1000), after(1002));
        assert_eq!(clock.line(), line);
    }
}
