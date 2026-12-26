//! When the clock can start, after an open or a seek.
//!
//! With [`RESERVE`] ready, playback survives a network that falters, whatever anybody knows
//! about it. But most networks are many times faster than the media. A viewer who waits
//! there for all of the reserve waits for nothing, because the rest of it arrives while the
//! first moments play. So [`can_begin`] asks how long the network takes for another reserve
//! behind what is ready, and expects it to become half as fast at once. The clock can start
//! if the reserve fills up in spite of that, and soon: what is ready lasts until the next
//! reserve is here, or the reserve is full after two seconds.
//!
//! The price is a network that brings nothing at all for about a second right after the
//! start. What is ready does not last that long.
//!
//! On a network that is less than twice as fast as the media, this never allows more than
//! the reserve does, and on one that nobody has measured it allows nothing. Once the clock
//! ran, only the reserve counts: whoever had to stop on a network gives it no more credit.
//!
//! [`Flow`] measures the network while a download is still on its way. An average of whole
//! downloads comes too late for this: the first one can be all that there is of a song.

use crate::time::Time;
use std::time::Duration;

/// Start once this much is ready, whatever the network does.
pub const RESERVE: Time = Time::from_millis(2_500);
/// Never start with less. Outputs need a little to begin with, and bytes come in lumps.
const LEAST: Time = Time::from_millis(500);
/// The network has to be this many times faster than necessary.
const MARGIN: f64 = 2.;
/// With this many seconds ready, a reserve that grows while they play is enough. With less,
/// a short silence would stop the clock.
const SHORT: f64 = 0.75;
/// The seconds that a reserve has to grow.
const GROWTH: f64 = 2.;
/// What the network did before this many seconds counts for half.
const MEMORY: f64 = 1.;
/// After so long without a download, nobody knows how fast the network is.
const REST: Duration = Duration::from_secs(5);
/// Nobody can measure less than this many seconds. A platform hands over in one moment
/// what came while it was busy, and a server has the first part of a film at hand. A fast
/// network brings so much in this time that it makes no difference there.
const MOMENT: f64 = 0.1;

/// Whether the clock can start with `ready` from its position on, at this rate. `reserve` is
/// what is always enough: [`RESERVE`], or less close to live, where there is never much.
/// `next` is how long the network takes for as much as plays in that time, behind what is
/// ready, or None if nobody can say that.
pub fn can_begin(ready: Time, reserve: Time, rate: f64, next: Option<Duration>) -> bool {
    let [plays, all] = [ready, reserve].map(|media| media.as_seconds() / rate.max(1.));
    let in_time = |next: Duration| {
        let next = next.as_secs_f64() * MARGIN;
        // Every second brings so much more than it plays.
        let growth = all / next - 1.;
        next <= plays || plays >= SHORT && all - plays <= growth * GROWTH
    };
    ready >= reserve || plays >= LEAST.as_seconds() && next.is_some_and(in_time)
}

/// How fast bytes arrive at the moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flow {
    /// What came lately, and in how many seconds.
    bytes: f64,
    time: f64,
    /// Up to when that is counted.
    until: Duration,
    /// How long the last answer took to begin.
    wait: Duration,
    /// Whether the next bytes come with an answer, and what came with the last one.
    fresh: bool,
    lump: f64,
    /// Whether a connection was lost, and nothing has come since.
    lost: bool,
}

impl Flow {
    /// A server answers what somebody asked for at a time. If nothing else is arriving, no
    /// bytes were due until now, and that says nothing about the network. It does if a
    /// connection was lost.
    pub fn answer(&mut self, asked: Duration, alone: bool, now: Duration) {
        self.wait = now.saturating_sub(asked);
        if alone {
            let passed = self.pass(now);
            if std::mem::take(&mut self.lost) {
                self.time += passed;
            }
            self.fresh = true;
        }
    }

    /// Bytes arrived.
    pub fn arrive(&mut self, bytes: usize, now: Duration) {
        self.time += self.pass(now);
        self.lost = false;
        if std::mem::take(&mut self.fresh) {
            // These had time to gather somewhere on the way. That shows how much fits
            // there, and not how fast the next ones follow.
            self.lump = bytes as f64;
        } else {
            self.bytes += bytes as f64;
        }
    }

    /// A connection was lost. Until there is another one, the network brings nothing.
    pub fn lose(&mut self) {
        self.lost = true;
    }

    /// Time goes on, and what was counts less. Tells how much that is.
    fn pass(&mut self, now: Duration) -> f64 {
        let passed = now.saturating_sub(self.until);
        if passed > REST {
            (self.bytes, self.time, self.lump) = (0., 0., 0.);
        }
        let passed = passed.as_secs_f64();
        let keep = MEMORY / (MEMORY + passed);
        self.bytes *= keep;
        self.time *= keep;
        self.until = now;
        passed
    }

    /// Whether all that is `coming` is here before the answer to another request could be,
    /// or soon after that.
    pub fn is_ending(&self, coming: u64, now: Duration) -> bool {
        let rest = self.takes(coming as f64, coming, now);
        rest.is_some_and(|rest| rest <= self.wait * 2)
    }

    /// How long so many more bytes take, if the network goes on as it does. `coming` of them
    /// are arriving, and the others need another request. None if nothing came lately.
    pub fn takes(mut self, bytes: f64, coming: u64, now: Duration) -> Option<Duration> {
        let passed = self.pass(now);
        if coming > 0 || self.lost {
            // Silence is slow as well.
            self.time += passed;
        }
        let pace = if self.bytes > 0. {
            self.time.max(MOMENT) / self.bytes
        } else {
            // It is at least this fast.
            (self.wait.as_secs_f64() + self.time).max(MOMENT) / self.lump
        };
        let takes = |bytes: f64| Duration::try_from_secs_f64(bytes * pace).ok();
        let coming = coming as f64;
        // Whoever asks in time does not wait for the answer.
        let wait = self.wait.saturating_sub(takes(coming)?);
        Some(takes(bytes)? + if bytes > coming { wait } else { Duration::ZERO })
    }

    /// How long the last answer took to begin.
    pub const fn wait(&self) -> Duration {
        self.wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(millis: i64) -> Time {
        Time::from_millis(millis)
    }

    const fn wait(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn a_reserve_is_always_enough_and_a_moment_never() {
        for next in [None, Some(Duration::ZERO), Some(Duration::MAX)] {
            assert!(can_begin(RESERVE, RESERVE, 1., next));
            assert!(!can_begin(ms(490), RESERVE, 1., next));
        }
    }

    #[test]
    fn it_begins_if_the_next_reserve_comes_in_half_the_time() {
        assert!(can_begin(ms(500), RESERVE, 1., Some(wait(250))));
        assert!(!can_begin(ms(500), RESERVE, 1., Some(wait(260))));
        assert!(!can_begin(ms(1_000), RESERVE, 1., None));
        // The same media lasts half as long.
        assert!(can_begin(ms(1_000), RESERVE, 2., Some(wait(250))));
        assert!(!can_begin(ms(1_000), RESERVE, 2., Some(wait(300))));
        assert!(!can_begin(ms(900), RESERVE, 2., Some(Duration::ZERO)));
        // Who watches slowly does not begin with less.
        assert!(!can_begin(ms(300), RESERVE, 0.5, Some(Duration::ZERO)));
        // Close to live there is never much.
        assert!(can_begin(ms(400), ms(400), 1., None));
    }

    #[test]
    fn it_begins_if_the_reserve_fills_up_at_half_the_speed() {
        // A network four times as fast as the media brings a reserve in 625 milliseconds.
        assert!(can_begin(ms(750), RESERVE, 1., Some(wait(625))));
        assert!(!can_begin(ms(740), RESERVE, 1., Some(wait(625))));
        assert!(can_begin(ms(1_500), RESERVE, 2., Some(wait(400))));
        assert!(!can_begin(ms(1_480), RESERVE, 2., Some(wait(400))));
        // One that is three times as fast needs longer to fill it up.
        assert!(can_begin(ms(1_510), RESERVE, 1., Some(wait(833))));
        assert!(!can_begin(ms(1_490), RESERVE, 1., Some(wait(833))));
        // Half of this one is no more than the media takes.
        assert!(!can_begin(ms(2_490), RESERVE, 1., Some(wait(1_250))));
    }

    /// How long playback stops if the network is `speed` times as fast as the media, and
    /// `share` of that for some seconds from the start on.
    fn stops(ready: f64, speed: f64, share: f64, seconds: f64) -> f64 {
        const STEP: f64 = 0.001;
        let (mut held, mut stopped) = (ready, 0.);
        for step in 0..20_000 {
            let bad = f64::from(step) * STEP < seconds;
            held += speed * if bad { share } else { 1. } * STEP;
            if held >= STEP {
                held -= STEP;
            } else {
                stopped += STEP;
            }
        }
        stopped
    }

    #[test]
    fn a_network_can_get_worse_right_after_the_start() {
        for speed in 11..200 {
            let speed = f64::from(speed) / 10.;
            let next = Duration::from_secs_f64(RESERVE.as_seconds() / speed);
            let begins = |millis: &i64| can_begin(ms(*millis), RESERVE, 1., Some(next));
            let ready = (0..=2_500).find(begins).unwrap() as f64 / 1_000.;
            // Half as fast for ever, a quarter for two seconds, and nothing for half a one.
            for (share, seconds) in [(0.5, 20.), (0.25, 2.), (0., 0.45)] {
                if speed * share >= 1. || seconds < 20. {
                    let stopped = stops(ready, speed, share, seconds);
                    assert!(stopped < 0.001, "{speed} {ready} {share}: {stopped}");
                }
            }
        }
    }

    /// Seconds that 100,000 bytes take which are on their way.
    fn takes(flow: Flow, now: Duration) -> f64 {
        flow.takes(100_000., 100_000, now).unwrap().as_secs_f64()
    }

    #[test]
    fn a_flow_is_measured_while_it_lasts() {
        let mut flow = Flow::default();
        assert_eq!(flow.takes(1., 1, wait(5_000)), None);
        flow.answer(wait(4_960), true, wait(5_000));
        assert_eq!(flow.takes(1., 1, wait(5_000)), None);
        // The first bytes come with the answer. They took no longer than that.
        flow.arrive(40_000, wait(5_000));
        assert_eq!(takes(flow, wait(5_000)), 0.25);
        for step in 1..=100 {
            flow.arrive(1_000, wait(5_000 + step * 10));
        }
        let speed = takes(flow, wait(6_000));
        assert!((speed - 1.).abs() < 0.05, "{speed}");
        // Then it gets ten times slower.
        for step in 1..=20 {
            flow.arrive(1_000, wait(6_000 + step * 100));
        }
        let speed = takes(flow, wait(8_000));
        assert!((4. ..10.).contains(&speed), "{speed}");
    }

    #[test]
    fn what_nobody_asked_for_yet_takes_a_round_trip_more() {
        let mut flow = Flow::default();
        flow.answer(wait(0), true, wait(600));
        flow.arrive(600_000, wait(600));
        let takes = |bytes, coming| flow.takes(bytes, coming, wait(600));
        assert_eq!(takes(1_000_000., 1_000_000), Some(wait(1_000)));
        assert_eq!(takes(1_000_000., 0), Some(wait(1_600)));
        assert_eq!(takes(1_000_000., 400_000), Some(wait(1_200)));
        // The next request goes out before the last bytes of this one are here.
        assert_eq!(takes(1_000_000., 600_000), Some(wait(1_000)));
        assert_eq!(takes(0., 0), Some(wait(0)));
    }

    #[test]
    fn the_next_request_goes_out_a_round_trip_before_it_is_needed() {
        let mut flow = Flow::default();
        assert!(!flow.is_ending(0, wait(0)));
        flow.answer(wait(0), true, wait(100));
        assert!(!flow.is_ending(1_000, wait(100)));
        flow.arrive(100_000, wait(100));
        assert!(!flow.is_ending(300_000, wait(100)));
        assert!(flow.is_ending(200_000, wait(100)));
    }

    /// A flow that brought 100,000 bytes in a second.
    fn steady() -> Flow {
        let mut flow = Flow::default();
        flow.answer(wait(0), true, wait(0));
        for step in 0..=100 {
            flow.arrive(1_000, wait(step * 10));
        }
        flow
    }

    #[test]
    fn a_pause_between_downloads_is_not_slow_and_silence_is() {
        let flow = steady();
        let fast = takes(flow, wait(1_000));
        let mut rested = flow;
        rested.answer(wait(3_990), true, wait(4_000));
        assert!((takes(rested, wait(4_000)) - fast).abs() < 0.001);
        assert!(takes(flow, wait(4_000)) > fast * 3.);
        // Another download went on in the meantime.
        let mut other = flow;
        other.answer(wait(3_900), false, wait(4_000));
        other.arrive(1_000, wait(4_000));
        assert!(takes(other, wait(4_000)) > fast * 3.);
        // Something went wrong, and now the network has to make up for that.
        let mut lost = flow;
        lost.lose();
        assert!(lost.takes(100_000., 0, wait(4_000)).unwrap() > wait(3_000));
        lost.answer(wait(3_990), true, wait(4_000));
        lost.arrive(1_000, wait(4_000));
        assert!(takes(lost, wait(4_000)) > fast * 3.);
    }

    #[test]
    fn what_was_measured_long_ago_does_not_count() {
        let mut flow = steady();
        let later = wait(60_000);
        assert_eq!(flow.takes(1_000., 0, later), None);
        flow.answer(wait(59_900), true, later);
        assert_eq!(flow.takes(1_000., 1_000, later), None);
        // This network is ten times slower.
        for step in 0..=30 {
            flow.arrive(100, later + wait(step * 10));
        }
        assert!(takes(flow, later + wait(300)) > 9.);
    }

    #[test]
    fn a_little_that_comes_at_once_does_not_show_a_fast_network() {
        let mut flow = Flow::default();
        flow.answer(wait(0), true, wait(10));
        for _ in 0..3 {
            flow.arrive(50_000, wait(10));
        }
        assert_eq!(takes(flow, wait(10)), 0.1);
        // More of it does.
        flow.arrive(900_000, wait(20));
        assert!(takes(flow, wait(20)) < 0.011);
    }
}
