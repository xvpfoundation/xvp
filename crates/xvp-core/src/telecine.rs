//! Recover progressive timing from a known, uninterrupted 2:3 pull-down.
//! Field order is a property of the host's pixel reconstruction. The
//! timing and pairing are the same for top-first and bottom-first video.

/// How the host should handle a decoded interlaced picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldAction {
    /// Discard decoder preroll before the requested group.
    Skip,
    /// Use both fields, retimed to the recovered film timestamp.
    Picture,
    /// Keep the second field for the next input.
    Retain,
    /// Combine the retained field with the first field of this input.
    Weave,
}

/// Per-seek cadence state. Explicitly limited to aligned 30 and 30000/1001
/// fps sources with a complete initial frame and a repeating 2:3 sequence.
pub struct Cadence {
    origin: f64,
    tick: f64,
    first: u64,
    next: u64,
    timestamp: f64,
}

impl Cadence {
    /// `origin` and `start` are absolute seconds. Decode from the previous
    /// complete group so a backward step can cross the seek boundary.
    pub fn new(fps: f64, origin: f64, start: f64) -> Option<Self> {
        let tick = if (fps - 30.).abs() <= 0.001 {
            1_000_000. / 30.
        } else if (fps - 30_000. / 1001.).abs() <= 0.001 {
            1_001_000. / 30.
        } else {
            return None;
        };
        if !origin.is_finite() || !start.is_finite() || !(0.0..=4.3e9).contains(&(start - origin)) {
            return None;
        }
        let group = ((start - origin) * 1e6 / (5. * tick)).floor() as u64;
        let first = group.saturating_sub(1) * 5;
        Some(Self {
            origin: origin * 1e6,
            tick,
            first,
            next: first,
            timestamp: 0.,
        })
    }

    /// Absolute reader start in seconds, just before the group's first PTS.
    pub fn start(&self) -> f64 {
        (self.origin + (self.first as f64 * self.tick - 1001.).max(0.)) / 1e6
    }

    /// Feed absolute microseconds. Reject a missing, repeated or mistimed
    /// picture rather than combining fields across a discontinuity.
    pub fn accept(&mut self, micros: f64) -> Option<FieldAction> {
        let delta = micros - self.origin;
        if !delta.is_finite() {
            return None;
        }
        if self.next == self.first && delta < (self.first as f64 - 0.5) * self.tick {
            return Some(FieldAction::Skip);
        }
        if (delta - self.next as f64 * self.tick).abs() > 1001. {
            return None;
        }
        let phase = self.next % 5;
        let group = self.next / 5;
        self.next += 1;
        // AA BB BC CD DD becomes A B C D.
        let (offset, action) = match phase {
            0 => (0, FieldAction::Picture),
            1 => (1, FieldAction::Picture),
            2 => return Some(FieldAction::Retain),
            3 => (2, FieldAction::Weave),
            _ => (3, FieldAction::Picture),
        };
        self.timestamp = (self.origin + (group * 4 + offset) as f64 * self.tick * 1.25).round();
        Some(action)
    }

    /// Absolute PTS of the latest recovered frame, in microseconds.
    pub fn timestamp(&self) -> f64 {
        self.timestamp
    }

    /// A complete stream must contain one or more complete five-frame groups.
    pub fn complete(&self) -> bool {
        self.next > self.first && self.next.is_multiple_of(5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FieldAction::*;

    #[test]
    fn exact_film_clock_after_a_long_fractional_seek() {
        let mut c = Cadence::new(30000. / 1001., -0.1, 7199.9).unwrap();
        assert!((7199.5..7199.9).contains(&c.start()));
        assert_eq!(c.accept((c.start() - 0.033) * 1e6), Some(Skip));
        let first = c.first;
        let mut film = first / 5 * 4;
        for i in first..first + 100 {
            let time = (i as f64 * 1_001_000. / 30. - 100000.).round();
            let step = c.accept(time).unwrap();
            assert_eq!(
                step,
                [Picture, Picture, Retain, Weave, Picture][i as usize % 5]
            );
            if step != Retain {
                assert_eq!(
                    c.timestamp(),
                    (film as f64 * 1_001_000. / 24. - 100000.).round()
                );
                film += 1;
            }
        }
        assert!(c.complete());
    }

    #[test]
    fn rejects_gaps_bad_cadence_and_truncation() {
        for rate in [24., 25., 29., 60., f64::NAN] {
            assert!(Cadence::new(rate, 0., 0.).is_none());
        }
        let mut c = Cadence::new(30., 0., 0.).unwrap();
        assert_eq!(c.accept(0.), Some(Picture));
        assert_eq!(c.accept(0.), None);
        assert_eq!(c.accept(33000.), Some(Picture));
        assert_eq!(c.accept(67000.), Some(Retain));
        assert!(!c.complete());
        assert_eq!(c.accept(111000.), None);
        assert_eq!(c.accept(133333.), None);
    }
}
