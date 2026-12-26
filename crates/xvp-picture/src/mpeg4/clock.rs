//! When a picture is shown, in ticks of the clock of the stream.
//!
//! A picture between two others moves as far as its place in time says, so a wrong time
//! is a wrong picture.

use super::header::{Head, Kind, Layer};
use super::motion::Between;

/// Counts seconds from one reference to the next.
#[derive(Default)]
pub(super) struct Clock {
    seconds: i64,
    /// The second of the reference before the last one.
    before: i64,
    /// How many ticks a picture lasts, once a picture between two others told.
    step: Option<i64>,
}

impl Clock {
    /// The stream describes itself, maybe again. How long a picture lasts is measured
    /// anew after that. So it does not matter from which key picture on somebody watches.
    pub fn restart(&mut self) {
        self.step = None;
    }

    /// The stream says which second it is.
    pub fn set(&mut self, seconds: i64) {
        self.before = self.seconds;
        self.seconds = seconds;
    }

    /// When a picture is shown.
    pub fn time(&mut self, layer: &Layer, head: &Head) -> i64 {
        let passed = i64::from(head.seconds);
        let second = if head.kind == Kind::Between {
            self.before + passed
        } else {
            self.before = self.seconds;
            self.seconds += passed;
            self.seconds
        };
        second * i64::from(layer.clock) + i64::from(head.ticks)
    }

    /// Where a picture is between two others.
    pub fn between(&mut self, older: i64, time: i64, newer: i64, top_first: bool) -> Between {
        let whole = (newer - older).max(1);
        // Only damage can put it anywhere else.
        let since = (time - older).clamp(0, whole);
        let step = *self.step.get_or_insert(since.max(1));
        let count = |time: i64| (time + step / 2).div_euclid(step);
        let first = count(older);
        let mut fields = (
            2 * (count(older + since) - first),
            2 * (count(older + whole) - first),
        );
        if fields.0 <= 0 || fields.0 >= fields.1 {
            // Pictures that last differently, and rounding put this one on another. There
            // is no rule for that, so the exact times are the best guess.
            fields = (2 * since, 2 * whole);
        }
        Between {
            since,
            whole,
            fields,
            top_first,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(clock: u32) -> Layer {
        Layer {
            clock,
            ..Layer::simple(16, 16)
        }
    }

    fn head(kind: Kind, seconds: u32, ticks: u32) -> Head {
        Head {
            seconds,
            ticks,
            ..Head::new(kind)
        }
    }

    #[test]
    fn seconds_pass_from_one_reference_to_the_next() {
        let mut clock = Clock::default();
        let layer = layer(25);
        let mut time = |kind, seconds, ticks| clock.time(&layer, &head(kind, seconds, ticks));
        assert_eq!(time(Kind::Intra, 0, 0), 0);
        // One that needs a later one counts from the second of the one before both.
        assert_eq!(time(Kind::Predicted, 1, 2), 27);
        assert_eq!(time(Kind::Between, 0, 24), 24);
        assert_eq!(time(Kind::Between, 1, 0), 25);
        assert_eq!(time(Kind::Warped, 0, 5), 30);
        assert_eq!(time(Kind::Between, 0, 3), 28);
        assert_eq!(time(Kind::Predicted, 3, 0), 100);
        assert_eq!(time(Kind::Between, 1, 0), 50);
    }

    #[test]
    fn a_stream_can_set_the_clock() {
        let mut clock = Clock::default();
        let layer = layer(1);
        assert_eq!(clock.time(&layer, &head(Kind::Intra, 2, 0)), 2);
        clock.set(100);
        assert_eq!(clock.time(&layer, &head(Kind::Intra, 0, 0)), 100);
        assert_eq!(clock.time(&layer, &head(Kind::Between, 0, 0)), 100);
        assert_eq!(clock.time(&layer, &head(Kind::Predicted, 1, 0)), 101);
    }

    #[test]
    fn the_first_picture_between_others_says_how_long_one_lasts() {
        let mut clock = Clock::default();
        let fields =
            |clock: &mut Clock, older, time, newer| clock.between(older, time, newer, false).fields;
        assert_eq!(fields(&mut clock, 0, 1001, 3003), (2, 6));
        assert_eq!(fields(&mut clock, 3003, 5005, 6006), (4, 6));
        // Times that are not exact are still whole pictures.
        assert_eq!(fields(&mut clock, 6000, 7010, 8000), (2, 4));
        // A longer one does not change that, unless the stream begins anew.
        assert_eq!(fields(&mut clock, 0, 2002, 4004), (4, 8));
        clock.restart();
        assert_eq!(fields(&mut clock, 0, 2002, 4004), (2, 4));
    }

    #[test]
    fn a_picture_that_rounding_puts_on_another_keeps_its_exact_time() {
        let mut clock = Clock::default();
        clock.between(0, 2002, 7007, true);
        assert_eq!(clock.between(7007, 8008, 12012, true).fields, (2002, 10010));
        assert_eq!(clock.between(0, 7007, 8008, true).fields, (14014, 16016));
    }

    #[test]
    fn damaged_times_stay_between_the_others() {
        let mut clock = Clock::default();
        for (older, time, newer) in [(5, 5, 5), (9, 2, 4), (0, 900, 3), (7, 3, 9)] {
            let between = clock.between(older, time, newer, false);
            assert!(between.whole > 0 && between.fields.1 > 0, "{between:?}");
            assert!((0..=between.whole).contains(&between.since), "{between:?}");
            assert!(
                (0..=between.fields.1).contains(&between.fields.0),
                "{between:?}"
            );
        }
    }
}
