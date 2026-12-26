//! How long playback has moved.

use super::lasting;
use std::time::Duration;
use xvp_core::time::Time;

/// Adds up the time in which the clock moved. It goes by the positions, so whatever waits for
/// a picture or for a sound device is no part of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    total: Duration,
    /// Everything up to this position is in there.
    counted: Time,
}

impl Ran {
    /// How long it was once the clock has come to a position at this speed.
    pub fn at(&self, position: Time, rate: f64) -> Duration {
        let way = position - self.counted;
        if rate > 0. && way > Time::ZERO {
            self.total + lasting(way, rate)
        } else {
            self.total
        }
    }

    /// The clock has come to a position at this speed. Say so before the speed changes.
    pub fn count(&mut self, position: Time, rate: f64) {
        self.total = self.at(position, rate);
        self.counted = position;
    }

    /// The clock goes on from here. What lies between was not played.
    pub fn jump(&mut self, to: Time) {
        self.counted = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(milliseconds: i64) -> Time {
        Time::from_millis(milliseconds)
    }

    #[test]
    fn only_a_clock_that_moves_counts() {
        let mut ran = Ran::default();
        ran.jump(ms(5000));
        ran.count(ms(5000), 1.);
        assert_eq!(ran.at(ms(5000), 1.), Duration::ZERO);
        ran.count(ms(6000), 1.);
        // Twice as fast takes half of the time.
        ran.count(ms(8000), 2.);
        assert_eq!(ran.at(ms(8000), 0.), Duration::from_secs(2));
        // Neither the way to another place nor a step back is playback.
        ran.jump(ms(60_000));
        ran.count(ms(59_000), 1.);
        assert_eq!(ran.at(ms(59_500), 1.), Duration::from_millis(2500));
    }
}
