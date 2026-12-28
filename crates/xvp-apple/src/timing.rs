//! Presentation policy for decoded samples. Source timestamps always stay intact.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, Ordering};

const MAX_DELAY: f64 = 0.2;

/// Interleaved streams are limited to half the renderer lookahead.
/// A local file can read the sound and picture independently.
#[derive(Default)]
pub(crate) struct AudioDelay {
    micros: AtomicI64,
    local: bool,
}

impl AudioDelay {
    pub fn local() -> Self {
        Self {
            local: true,
            ..Self::default()
        }
    }

    pub fn set(&self, seconds: f64) -> bool {
        let limit = if self.local { 5. } else { MAX_DELAY };
        if !(-limit..=limit).contains(&seconds) {
            return false;
        }
        self.micros
            .store((seconds * 1e6).round() as i64, Ordering::Relaxed);
        true
    }

    pub fn seconds(&self) -> f64 {
        self.micros.load(Ordering::Relaxed) as f64 / 1e6
    }
}

/// A backwards adjustment can put new PCM on top of already submitted
/// audio. Skip overlapping blocks until the new timeline catches up.
#[derive(Default)]
pub(crate) struct AudioBoundary {
    delay: f64,
    end: Option<f64>,
    catching_up: bool,
}

impl AudioBoundary {
    pub fn accept(&mut self, pts: f64, duration: f64, delay: f64) -> bool {
        self.catching_up |= delay < self.delay;
        self.delay = delay;
        // On a stream the full change overlaps at most 400 ms. Files seek and reset.
        // A larger jump is a new source timeline. Let recovery see it instead
        // of discarding all audio until the original timestamp is reached.
        if self.catching_up
            && self.end.is_some_and(|end| {
                let overlap = end - pts;
                overlap > 0.000_001 && overlap <= 2. * MAX_DELAY + 0.001
            })
        {
            return false;
        }
        self.catching_up = false;
        self.end = Some(pts + duration);
        true
    }
}

pub(crate) const FRAME_HISTORY: usize = 128;

struct FrameTime {
    us: i64,
    seek_us: i64,
    previous: Option<i64>,
    measured: bool,
}

/// Only timestamps are retained. Even 240 fps fits inside this history
/// at the normal lookahead limit. The last polled frame may still be
/// waiting for the renderer, so callers supply the submitted count.
pub(crate) struct FrameTimes {
    times: VecDeque<FrameTime>,
    count: u64,
}

impl Default for FrameTimes {
    fn default() -> Self {
        Self {
            times: VecDeque::with_capacity(FRAME_HISTORY),
            count: 0,
        }
    }
}

impl FrameTimes {
    pub fn record(&mut self, pts: f64, measured: bool, preroll: f64) {
        if self.times.len() == FRAME_HISTORY {
            self.times.pop_front();
        }
        let us = (pts * 1e6).round() as i64;
        let measured = measured && pts.is_finite();
        // Round up when seeking so an exact fractional timestamp cannot
        // land on the final fraction of the preceding picture.
        let previous = if !measured {
            None
        } else if let Some(last) = self.times.back() {
            if last.measured && last.us == us {
                last.previous
            } else {
                (last.measured && last.us >= 0 && last.us < us).then_some(last.seek_us)
            }
        } else if self.count == 0 && (0.0..pts).contains(&preroll) {
            Some((preroll * 1e6).ceil() as i64)
        } else {
            None
        };
        self.times.push_back(FrameTime {
            us,
            seek_us: (pts * 1e6).ceil() as i64,
            previous: previous.filter(|&time| time < us),
            measured,
        });
        self.count += 1;
    }

    fn submitted(&self, submitted: u64) -> Option<impl ExactSizeIterator<Item = &FrameTime>> {
        let pending = self.count.checked_sub(submitted)?;
        let available = self
            .times
            .len()
            .checked_sub(usize::try_from(pending).ok()?)?;
        Some(self.times.iter().take(available))
    }

    pub fn after(&self, position: f64, submitted: u64) -> Option<i64> {
        let cursor = (position * 1e6).round() as i64;
        self.submitted(submitted)?
            .map(|frame| frame.us)
            .find(|&time| time > cursor)
    }

    /// Find the picture covering the paused clock, then its distinct
    /// predecessor. A seek into a long-held picture must skip that picture.
    pub fn before(&self, position: f64, submitted: u64) -> Option<i64> {
        if !position.is_finite() || position < 0. {
            return None;
        }
        let cursor = (position * 1e6).round() as i64;
        let mut frames = self.submitted(submitted)?;
        let first = frames.next()?;
        // Core Media can truncate the clock one microsecond below the
        // rounded PTS after a seek. Admit only the first submitted picture
        // in that case. Never select a later picture ahead of the clock.
        let frame = frames
            .filter(|frame| frame.us <= cursor)
            .last()
            .or_else(|| (first.us <= cursor.saturating_add(1)).then_some(first))?;
        if frame.measured && frame.us == 0 {
            return Some(-1);
        }
        frame.previous
    }

    /// Snapshot under the worker lock. The cadence fit runs after release.
    /// Extrapolated PTS still support stepping but cannot prove a rate.
    pub fn measured<'a>(
        &self,
        submitted: u64,
        out: &'a mut [i64; FRAME_HISTORY],
    ) -> Option<&'a [i64]> {
        let times = self.submitted(submitted)?;
        let out = &mut out[..times.len()];
        for (frame, time) in times.zip(out.iter_mut()) {
            if !frame.measured {
                return None;
            }
            *time = frame.us;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_local_clock_accepts_five_seconds() {
        let file = AudioDelay::local();
        for value in [-5., -0.201, 0.001, 5.] {
            assert!(file.set(value));
            assert_eq!(file.seconds(), value);
        }
        for value in [-5.001, 5.001, f64::NAN, f64::INFINITY] {
            assert!(!file.set(value));
            assert_eq!(file.seconds(), 5.);
        }
    }

    #[test]
    fn adjustments_are_bounded_and_do_not_overlap() {
        let delay = AudioDelay::default();
        assert!(delay.set(0.125));
        for value in [f64::NAN, f64::INFINITY, -0.201, 0.201] {
            assert!(!delay.set(value));
            assert_eq!(delay.seconds(), 0.125);
        }
        let mut audio = AudioBoundary::default();
        assert!(audio.accept(1.0, 0.02, 0.1));
        assert!(!audio.accept(0.92, 0.02, 0.));
        assert!(!audio.accept(1.00, 0.02, 0.));
        assert!(audio.accept(1.02, 0.02, 0.));
        assert!(audio.accept(0.0, 0.02, 0.)); // ordinary source discontinuity
    }

    #[test]
    fn backwards_correction_cannot_suppress_a_restarted_broadcast() {
        let mut audio = AudioBoundary::default();
        assert!(audio.accept(7200.2, 0.02, MAX_DELAY));
        assert!(!audio.accept(7199.82, 0.02, -MAX_DELAY));
        assert!(audio.accept(0.0, 0.02, -MAX_DELAY));
        assert!(audio.accept(0.02, 0.02, -MAX_DELAY));
    }

    #[test]
    fn pending_frames_do_not_change_evidence_until_submitted() {
        let mut frames = FrameTimes::default();
        let mut times = [0; FRAME_HISTORY];
        for n in 0..200 {
            frames.record(f64::from(n) / 25., true, f64::NAN);
        }
        assert!(frames.measured(71, &mut times).is_none());
        assert!(frames.measured(201, &mut times).is_none());
        frames.record(8., false, f64::NAN);
        assert_eq!(frames.after(7.96, 201), Some(8_000_000));
        let valid = frames.measured(200, &mut times).unwrap();
        assert_eq!(valid.len(), FRAME_HISTORY - 1);
        assert_eq!(xvp_core::pacing::content_rate(valid), Some(25.));
        assert!(frames.measured(201, &mut times).is_none());
        for n in 1..128 {
            frames.record(8. + f64::from(n) / 50., true, f64::NAN);
        }
        assert!(frames.measured(328, &mut times).is_none());
        frames.record(8. + 128. / 50., true, f64::NAN);
        frames.record(f64::NAN, true, f64::NAN);
        let valid = frames.measured(329, &mut times).unwrap();
        assert_eq!(xvp_core::pacing::content_rate(valid), Some(50.));
        assert!(frames.measured(330, &mut times).is_none());
    }

    #[test]
    fn backward_cursor_allows_truncation_only_on_the_first_picture() {
        let mut frames = FrameTimes::default();
        frames.record(25. / 24., true, 1.);
        frames.record(26. / 24., true, 25. / 24.);
        assert_eq!(frames.before(1.041666, 0), None);
        assert_eq!(frames.before(1.041665, 2), None);
        assert_eq!(frames.before(1.041666, 2), Some(1_000_000));
        assert_eq!(frames.before(1.083332, 2), Some(1_000_000));
        assert_eq!(frames.before(1.083333, 2), Some(1_041_667));
    }

    #[test]
    fn previous_picture_excludes_the_current_hold_and_pending_frames() {
        let mut frames = FrameTimes::default();
        frames.record(0.68, true, 0.44);
        frames.record(0.68, true, 0.68);
        frames.record(0.92, true, 0.68);
        assert_eq!(frames.before(0.8, 0), None);
        assert_eq!(frames.before(0.8, 1), Some(440_000));
        assert_eq!(frames.before(0.92, 2), Some(440_000));
        assert_eq!(frames.before(0.92, 3), Some(680_000));
        assert_eq!(frames.before(0.92, 4), None);
        assert_eq!(frames.before(f64::NAN, 1), None);
        assert_eq!(frames.before(-1., 1), None);
    }

    #[test]
    fn unavailable_or_extrapolated_history_is_never_guessed() {
        let mut frames = FrameTimes::default();
        frames.record(0., true, f64::NAN);
        frames.record(1. / 24., true, 0.);
        frames.record(2. / 24., true, 1. / 24.);
        frames.record(3. / 24., false, 2. / 24.);
        frames.record(4. / 24., true, 3. / 24.);
        assert_eq!(frames.before(0.02, 5), Some(-1));
        assert_eq!(frames.before(0.05, 5), Some(0));
        assert_eq!(frames.before(0.1, 5), Some(41667));
        assert_eq!(frames.before(0.13, 5), None);
        assert_eq!(frames.before(0.17, 5), None);
        for n in 1..=200 {
            frames.record(f64::from(n), true, f64::NAN);
        }
        assert_eq!(frames.before(0.1, 205), None);
        assert_eq!(frames.before(200., 205), Some(199_000_000));
    }

    #[test]
    fn next_frame_uses_only_submitted_distinct_timestamps() {
        let mut frames = FrameTimes::default();
        for time in [0., 0.03333333, 0.03333333, 0.15, 0.166] {
            frames.record(time, true, f64::NAN);
        }
        assert_eq!(frames.after(0., 1), None);
        assert_eq!(frames.after(0., 2), Some(33333));
        assert_eq!(frames.after(0.033333, 3), None);
        assert_eq!(frames.after(0.033333, 4), Some(150000));
        assert_eq!(frames.after(0.15, 5), Some(166000));
        assert_eq!(frames.after(0.166, 5), None);
        for n in 1..=999 {
            frames.record(n as f64, true, f64::NAN);
        }
        assert_eq!(frames.times.len(), 128);
        assert_eq!(frames.after(998., 1004), Some(999000000));
    }
}
