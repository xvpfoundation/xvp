//! Bounded display sets for bitmap subtitle decoders. Pixels stay with the
//! renderer. A new display always supersedes the last one, even if empty.

#[derive(Debug)]
struct Display {
    start: f64,
    end: Option<f64>,
    bytes: usize,
}

/// Timing and retention for host-owned display sets in presentation order.
#[derive(Default, Debug)]
pub struct Schedule {
    sets: Vec<Display>,
    bytes: usize,
}

impl Schedule {
    /// An absent duration means hold until the next display set. Clear events
    /// count against both limits and keep the order of the input packets.
    pub fn push(&mut self, start: f64, duration: f64, bytes: usize) -> bool {
        if !start.is_finite()
            || !duration.is_finite()
            || duration < 0.
            || !(start + duration).is_finite()
            || self.sets.last().is_some_and(|s| s.start > start)
            || self.sets.len() >= 64
            || !(1..=8 * 1024 * 1024).contains(&bytes)
            || self.bytes + bytes > 32 * 1024 * 1024
        {
            return false;
        }
        self.sets.push(Display {
            start,
            end: (duration > 0.).then_some(start + duration),
            bytes,
        });
        self.bytes += bytes;
        true
    }

    /// The matching host buffer, relative to the retained prefix.
    pub fn visible(&self, time: f64) -> Option<usize> {
        if !time.is_finite() {
            return None;
        }
        let i = self
            .sets
            .partition_point(|set| set.start <= time)
            .checked_sub(1)?;
        self.sets[i].end.is_none_or(|end| time < end).then_some(i)
    }

    /// Drop only sets that can never be visible at or after the lower bound.
    /// The renderer must discard the returned number of buffers from its front.
    pub fn discard_before(&mut self, time: f64) -> usize {
        if !time.is_finite() {
            return 0;
        }
        let n = self.sets.partition_point(|set| set.start <= time);
        let keep = n.saturating_sub(usize::from(self.visible(time).is_some()));
        for set in self.sets.drain(..keep) {
            self.bytes -= set.bytes;
        }
        keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiration_never_revives_an_older_set() {
        let mut s = Schedule::default();
        assert!(s.push(-0.2, 0., 12));
        assert!(s.push(1., 0.5, 12));
        assert!(s.push(3., 0., 12));
        assert!(s.push(3., 0., 12));
        assert_eq!(s.visible(0.9), Some(0));
        assert_eq!(s.visible(1.), Some(1));
        assert_eq!(s.visible(1.5), None);
        assert_eq!(s.visible(3.), Some(3));
        assert_eq!(s.discard_before(1.), 1);
        assert_eq!(s.discard_before(1.5), 1);
        assert_eq!(s.discard_before(3.), 1);
        assert_eq!(s.visible(3.), Some(0));
    }

    #[test]
    fn invalid_or_excessive_sets_leave_the_current_picture_intact() {
        let mut s = Schedule::default();
        let limit = 8 * 1024 * 1024;
        for i in 0..4 {
            assert!(s.push(i as f64, 1., limit));
        }
        assert!(!s.push(4., 1., 1));
        assert_eq!(s.discard_before(3.), 3);
        assert!(!s.push(2., 1., 1));
        assert!(!s.push(4., 1., limit + 1));
        assert!(!s.push(4., f64::NAN, 1));
        assert!(!s.push(f64::INFINITY, 0., 1));
        assert_eq!(s.visible(3.), Some(0));
        for _ in 1..64 {
            assert!(s.push(4., 0., 12));
        }
        assert!(!s.push(4., 0., 12));
    }
}
