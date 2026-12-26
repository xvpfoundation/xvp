//! Keeps the distance to a sender whose clock is not quite that of the device.
//!
//! A sender delivers in bursts, so what counts is the least that was ready within a while.
//! That stays the same as long as both clocks agree. When it grows by a second, playback
//! hurries a little until it is as before. When it gets short, playback takes its time.
//! Nobody hears either. How large the distance is follows from what the sender had ready
//! at the start, and from how often there was nothing left to play.

use std::{collections::VecDeque, time::Duration};
use xvp_core::{live_rate::LiveRate, time::Time};

/// Begin once this much is ready, and after each interruption with more.
const LEAST: Time = Time::from_millis(1_000);
const MOST: Time = Time::from_millis(4_000);
/// The least of so many seconds counts. It takes so many to know what is usual, without the
/// first half, in which a sender can still deliver what it had ready.
const WINDOW: usize = 20;
/// This much slower gains a second in half a minute.
const SLOW: f64 = 0.97;
/// Less than this at the worst moment is too close.
const CLOSE: Time = Time::from_millis(300);

/// See the [module](self).
pub struct Pace {
    /// How much has to be ready to begin.
    pub enough: Time,
    /// The least in each of the last seconds.
    lows: VecDeque<(u64, Time)>,
    /// The distance to hold.
    hold: Option<Time>,
    /// Whether the viewer is as close to now as possible, and how far away that is.
    is_live: bool,
    usual: Time,
    catching: LiveRate,
    rate: f64,
    /// Whether somebody who plays faster has caught up with the sender.
    is_close: bool,
}

impl Pace {
    pub fn new() -> Self {
        Self {
            enough: LEAST,
            lows: VecDeque::new(),
            hold: None,
            is_live: true,
            usual: LEAST,
            catching: LiveRate::default(),
            rate: 1.,
            is_close: false,
        }
    }

    /// How much faster or slower to play than the viewer wants. Nobody can be faster than
    /// the sender for long.
    pub fn rate(&self, wanted: f64) -> f64 {
        if wanted == 1. {
            self.rate
        } else if self.is_close && wanted > 1. {
            1. / wanted
        } else {
            1.
        }
    }

    /// How far behind the last media somebody is who hears what is on now.
    pub fn distance(&self) -> Time {
        self.usual.max(self.enough)
    }

    /// Playback goes on from another place, which can be as close to now as possible.
    pub fn restart(&mut self, is_live: bool) {
        (self.hold, self.rate, self.is_live) = (None, 1., is_live);
        self.catching = LiveRate::default();
        self.lows.clear();
    }

    /// The clock runs again, perhaps after a pause that took it further away.
    pub fn resume(&mut self, after_pause: bool) {
        self.restart(self.is_live && !after_pause);
    }

    /// There was nothing left to play.
    pub fn ran_dry(&mut self) {
        self.enough = (self.enough + LEAST).min(MOST);
        self.usual = self.enough;
        self.restart(true);
    }

    /// So much is ready now, while the clock runs at another speed than usual.
    pub fn approach(&mut self, ready: Time) {
        let more = if self.is_close {
            MOST.half()
        } else {
            Time::ZERO
        };
        self.is_close = ready < self.distance() + more;
    }

    /// So much is ready now, while the clock runs.
    pub fn observe(&mut self, now: Duration, ready: Time) {
        let second = now.as_secs();
        match self.lows.back_mut() {
            Some((last, low)) if *last == second => *low = (*low).min(ready),
            _ => self.lows.push_back((second, ready)),
        }
        while self.lows.len() > WINDOW {
            self.lows.pop_front();
        }
        let lows = self.lows.iter().map(|low| low.1);
        let low = lows.min().unwrap_or(ready);
        let Some(hold) = self.hold else {
            if self.lows.len() == WINDOW {
                let lows = self.lows.iter().skip(WINDOW / 2).map(|low| low.1);
                let hold = lows.min().unwrap_or(low).max(CLOSE);
                self.hold = Some(hold);
                if self.is_live {
                    self.usual = hold;
                }
            }
            return;
        };
        let seconds = |time: Time| Duration::try_from_secs_f64(time.as_seconds());
        let [hold_for, low_for] = [hold, low].map(|time| seconds(time).unwrap_or_default());
        let fast = self.catching.sample(now, hold_for, low_for, low_for);
        // Only the last seconds say whether it is enough again.
        let recent = self.lows.iter().rev().take(WINDOW / 4).map(|low| low.1);
        let recent = recent.min().unwrap_or(ready);
        let slow = if self.rate < 1. {
            recent < hold
        } else {
            low < hold.half().max(CLOSE).min(hold - CLOSE.half())
        };
        self.rate = if slow { SLOW } else { fast };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Play for some hours from a sender whose clock is off by some millionths, and give the
    /// least and the most that was ready.
    fn listen(off: f64, hours: u64) -> (Time, Time) {
        let mut pace = Pace::new();
        let (mut ready, mut least, mut most) = (2.0_f64, f64::MAX, 0.0_f64);
        for step in 0..hours * 3600 * 4 {
            let now = Duration::from_millis(step * 250);
            pace.observe(now, Time::from_seconds(ready).unwrap());
            ready -= 0.25 * pace.rate(1.);
            least = least.min(ready);
            if step % 4 == 3 {
                ready += 1. + off / 1e6;
            }
            most = most.max(ready);
        }
        let time = |seconds| Time::from_seconds(seconds).unwrap();
        (time(least), time(most))
    }

    #[test]
    fn the_distance_stays_the_same_for_a_day_whatever_the_clocks_do() {
        for off in [-2000., -100., 0., 100., 2000.] {
            let (least, most) = listen(off, 24);
            assert!(least > Time::from_millis(300), "{off} {least:?}");
            assert!(most < Time::from_millis(4_500), "{off} {most:?}");
        }
    }
}
