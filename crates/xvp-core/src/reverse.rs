//! Reverse presentation from bounded forward decode windows. Host frames
//! stay in decoder-native storage. Only timing and memory costs live here.
use std::collections::VecDeque;

const MAX_FRAMES: usize = 60;
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// Decode decisions for a single seek and forward pass.
pub struct Window {
    origin_us: f64,
    edge_us: f64,
    bytes: usize,
    entries: VecDeque<(f64, usize)>,
}

/// What to do with the decoder's current picture.
#[derive(Debug, PartialEq)]
pub enum Decision {
    /// Keep the picture after retiring this many oldest pictures.
    Keep(usize),
    /// Reached the exclusive upper boundary.
    Stop,
    /// Duplicate PTS or preroll before the origin.
    Ignore,
}

impl Window {
    /// The upper bound is exclusive so successive windows never repeat frames.
    pub fn new(origin: f64, end: f64) -> Option<Self> {
        if !origin.is_finite() || !(0.0..=f64::from(u32::MAX)).contains(&end) || end == 0. {
            return None;
        }
        Some(Self {
            origin_us: (origin * 1e6).round(),
            edge_us: (end * 1e6).round(),
            bytes: 0,
            entries: VecDeque::new(),
        })
    }

    /// Absolute file time. A decoder may also yield one earlier preroll frame.
    pub fn seek_time(&self) -> f64 {
        (self.origin_us + (self.edge_us - 1e6).max(0.)) / 1e6
    }

    /// Inputs must be decoded in presentation order. Reject invalid timestamps
    /// and oversized individual pictures instead of silently omitting them.
    pub fn push(&mut self, timestamp_us: f64, bytes: usize) -> Option<Decision> {
        self.push_reserving(timestamp_us, bytes, 0, 0)
    }

    /// Preparing the previous window must share both limits with pictures
    /// still needed for presentation from the current window.
    pub fn push_reserving(
        &mut self,
        timestamp_us: f64,
        bytes: usize,
        retained: usize,
        retained_bytes: usize,
    ) -> Option<Decision> {
        let capacity = MAX_BYTES.checked_sub(retained_bytes)?;
        let limit = MAX_FRAMES.checked_sub(retained)?;
        if limit == 0 {
            return None;
        }
        let pts = timestamp_us.round() - self.origin_us;
        if !pts.is_finite() {
            return None;
        }
        if pts >= self.edge_us {
            return Some(Decision::Stop);
        }
        if pts < 0. || self.entries.back().is_some_and(|(t, _)| *t == pts) {
            return Some(Decision::Ignore);
        }
        if !(1..=capacity).contains(&bytes) || self.entries.back().is_some_and(|(t, _)| *t > pts) {
            return None;
        }
        self.bytes += bytes;
        let mut retired = 0;
        while self.bytes > capacity || self.entries.len() >= limit {
            self.bytes -= self.entries.pop_front()?.1;
            retired += 1;
        }
        self.entries.push_back((pts, bytes));
        Some(Decision::Keep(retired))
    }

    /// The next window ends at the earliest retained timestamp.
    pub fn edge(&self) -> Option<f64> {
        self.entries.front().map(|(pts, _)| pts / 1e6)
    }

    /// Time actually retained after eviction, with half a frame of slack
    /// for timestamp rounding. Only a hint for the next forward decode.
    pub fn lookback(&self) -> Option<f64> {
        let intervals = self.entries.len().checked_sub(1)?;
        let span = self.entries.back()?.0 - self.entries.front()?.0;
        if intervals < 2 || span <= 0. {
            return None;
        }
        Some((span * (1. + 0.5 / intervals as f64) / 1e6).min(1.))
    }
}

/// Deadline in monotonic seconds for the preceding distinct picture.
/// A host with asynchronous seeks can sleep before issuing the next seek.
pub fn deadline(last: f64, at: f64, position: f64, speed: f64) -> Option<f64> {
    if !last.is_finite()
        || !at.is_finite()
        || !(0.0..last).contains(&position)
        || !(0.5..=2.).contains(&speed)
    {
        return None;
    }
    let due = at + (last - position) / speed;
    due.is_finite().then_some(due)
}

/// Pace descending timestamps without dropping pictures on a slow host.
#[derive(Default)]
pub struct Clock {
    previous: Option<(f64, f64)>,
}

impl Clock {
    /// One call per display refresh. Re-anchor after delayed decode instead
    /// of bursting through the next pictures to make up the lost time.
    pub fn due(&mut self, position: f64, now: f64, speed: f64) -> bool {
        if !position.is_finite() || !now.is_finite() || !(0.5..=2.).contains(&speed) {
            return false;
        }
        let deadline = if let Some((last, at)) = self.previous {
            let Some(target) = deadline(last, at, position, speed) else {
                return false;
            };
            if now + 1e-6 < target {
                return false;
            }
            target.max(now - 1. / 60.)
        } else {
            now
        };
        self.previous = Some((position, deadline));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_trimming_reopens_before_the_oldest_retained_picture() {
        let mut batch = Window::new(1.25, 2.).unwrap();
        assert_eq!(batch.seek_time(), 2.25);
        for n in 0..100 {
            let time = 2_250_000. + f64::from(n) * 10000.;
            assert_eq!(
                batch.push(time, MAX_BYTES / 4),
                Some(Decision::Keep(usize::from(n >= 4)))
            );
        }
        assert_eq!(batch.edge(), Some(1.96));
        assert_eq!(batch.push(3_250_000., 1), Some(Decision::Stop));
        let mut prior = Window::new(1.25, batch.edge().unwrap()).unwrap();
        assert_eq!(prior.push(3_209_999., 1), Some(Decision::Keep(0)));
        assert_eq!(prior.push(3_210_000., 1), Some(Decision::Stop));
    }
    #[test]
    fn rejects_disorder_and_bounds_light_frames() {
        let mut batch = Window::new(0., 1.).unwrap();
        for n in 0..61 {
            batch.push(f64::from(n), 10).unwrap();
        }
        assert_eq!(batch.entries.len(), 60);
        assert_eq!(batch.push(60., 1), Some(Decision::Ignore));
        assert!(batch.push(40., 1).is_none());
        assert!(batch.push(70., MAX_BYTES + 1).is_none());
    }
    #[test]
    fn a_second_window_cannot_double_either_limit() {
        let mut window = Window::new(0., 1.).unwrap();
        let keep = Some(Decision::Keep(0));
        assert_eq!(window.push_reserving(1., 1, 60, 60), None);
        assert_eq!(window.push_reserving(1., 2, 1, MAX_BYTES - 1), None);
        assert_eq!(window.push_reserving(1., 1, 59, 59), keep);
        assert_eq!(
            window.push_reserving(2., 1, 59, 59),
            Some(Decision::Keep(1))
        );
        assert_eq!(window.push_reserving(3., 1, 58, 58), keep);
        assert_eq!(
            window.push_reserving(4., 1, 1, MAX_BYTES - 1),
            Some(Decision::Keep(2))
        );
    }

    #[test]
    fn estimate_uses_the_retained_span_after_eviction() {
        let mut window = Window::new(0., 2.).unwrap();
        assert_eq!(window.lookback(), None);
        for i in 0..24 {
            window.push(i as f64 * 40_000., 3 * 1024 * 1024).unwrap();
        }
        assert_eq!(window.edge(), Some(0.56));
        assert_eq!(window.lookback(), Some(0.38));
        window.push(1_950_000., 1).unwrap();
        assert_eq!(window.lookback(), Some(1.));
    }

    #[test]
    fn reverse_deadlines_require_finite_descending_positions() {
        assert_eq!(deadline(1., 3., 0.5, 2.), Some(3.25));
        assert_eq!(deadline(0.5, 0., 0., 0.5), Some(1.));
        for n in [-1., 1., 2., f64::INFINITY, f64::NAN] {
            assert!(deadline(1., 0., n, 1.).is_none());
        }
        assert!(deadline(1., 0., 0., 0.).is_none());
        assert!(deadline(f64::MAX, f64::MAX, 0., 0.5).is_none());
    }
    #[test]
    fn rate_tracks_variable_picture_intervals_and_slow_decodes() {
        let mut clock = Clock::default();
        assert!(clock.due(1., 5., 1.));
        assert!(!clock.due(0.9, 5.04, 2.));
        assert!(clock.due(0.9, 5.05, 2.));
        assert!(clock.due(0.84, 8., 1.));
        assert!(!clock.due(0.8, 8.01, 1.));
        assert!(clock.due(0.8, 8.04, 1.));
    }
}
