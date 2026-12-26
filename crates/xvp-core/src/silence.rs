//! Detect a silent lead-in from a known media position. Never infer silence
//! from missing data or use mixed samples that can cancel across channels.
use crate::extract::{Interval, Selection};

/// The only permitted seek target is just before an observed sound.
pub struct SilentLead {
    interval: Interval,
    start: f64,
    next: f64,
    threshold: f32,
    minimum: f64,
    target: Option<f64>,
    done: bool,
}

impl SilentLead {
    /// Analyze at most 30 seconds. Require at least 250 ms of quiet.
    pub fn new(origin: f64, start: f64, duration: f64, db: f64, minimum: f64) -> Option<Self> {
        if !(-90.0..=-30.0).contains(&db) || !(0.25..=10.).contains(&minimum) {
            return None;
        }
        let interval = Interval::new(origin, start, duration.min(start + 30.), duration)?;
        Some(Self {
            interval,
            start,
            next: start,
            threshold: 10f64.powf(db / 20.) as f32,
            minimum,
            target: None,
            done: false,
        })
    }

    /// Check a planar block. Return true when no more data is needed.
    pub fn push(&mut self, micros: f64, rate: u32, channels: usize, samples: &[f32]) -> bool {
        let valid = (1..=8).contains(&channels) && samples.len().is_multiple_of(channels);
        let length = if valid { samples.len() / channels } else { 0 };
        self.block(micros, rate, length, |first, count, threshold| {
            let mut quiet = count;
            for plane in samples.chunks_exact(length) {
                let span = &plane[first..first + count];
                if !span.iter().all(|v| v.is_finite()) {
                    return None;
                }
                if let Some(i) = span[..quiet].iter().position(|v| v.abs() > threshold) {
                    quiet = i;
                }
            }
            Some(quiet)
        })
    }

    /// Interleaved signed 16-bit stereo before gain, EQ or routing. Reject
    /// incomplete frames. Opposite-polarity samples must not cancel out.
    pub fn push_stereo(&mut self, micros: f64, rate: u32, samples: &[i16]) -> bool {
        let length = if samples.len().is_multiple_of(2) {
            samples.len() / 2
        } else {
            0
        };
        self.block(micros, rate, length, |first, count, threshold| {
            let limit = threshold * 32768.;
            Some(
                samples[first * 2..(first + count) * 2]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .position(|frame| frame.iter().any(|&v| f32::from(v).abs() > limit))
                    .unwrap_or(count),
            )
        })
    }

    fn block(
        &mut self,
        micros: f64,
        rate: u32,
        length: usize,
        scan: impl FnOnce(usize, usize, f32) -> Option<usize>,
    ) -> bool {
        if self.done {
            return true;
        }
        if !(8000..=384000).contains(&rate) || length == 0 {
            self.done = true;
            return true;
        }
        let (position, first, count) = match self.interval.select(micros, rate, length) {
            Some(Selection::Earlier) => return false,
            Some(Selection::Include {
                position,
                first,
                count,
            }) => (position, first, count),
            _ => {
                self.done = true;
                return true;
            }
        };
        let hz = f64::from(rate);
        // Allow sub-sample alignment at the initial seek and microsecond
        // timestamp rounding. Never bridge a missing or overlapping block.
        let tolerance = if self.next == self.start {
            1. / hz + 0.000002
        } else {
            0.000002
        };
        if (position - self.next).abs() > tolerance {
            self.done = true;
            return true;
        }
        let Some(quiet) = scan(first, count, self.threshold) else {
            self.done = true;
            return true;
        };
        self.next = position + quiet as f64 / hz;
        if quiet < count {
            self.done = true;
            if self.next - self.start >= self.minimum {
                self.target = Some(self.next - 0.08);
            }
        }
        self.done
    }

    /// Once complete, later blocks cannot change the decision.
    pub fn finished(&self) -> bool {
        self.done
    }

    /// Media time in seconds. EOF without a new sound yields no target.
    pub fn target(&self) -> Option<f64> {
        self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_matches_planar_with_extremes_cancellation_and_discontinuity() {
        for pair in [[0, i16::MIN], [6000, -6000], [104, 0], [103, 103]] {
            let mut a = SilentLead::new(0., 0., 2., -50., 0.5).unwrap();
            let mut b = SilentLead::new(0., 0., 2., -50., 0.5).unwrap();
            assert!(!a.push_stereo(0., 8000, &[0; 8000]));
            assert!(!b.push(0., 8000, 2, &[0.; 8000]));
            let done = a.push_stereo(500000., 8000, &pair);
            assert_eq!(
                done,
                b.push(500000., 8000, 2, &pair.map(|v| f32::from(v) / 32768.))
            );
            assert_eq!(a.target(), b.target());
            assert_eq!(a.target(), (pair != [103, 103]).then_some(0.5 - 0.08));
        }
        for (micros, data) in [(500000., &[0][..]), (510000., &[3000, 0][..])] {
            let mut scan = SilentLead::new(0., 0., 2., -50., 0.5).unwrap();
            assert!(!scan.push_stereo(0., 8000, &[0; 8000]));
            assert!(scan.push_stereo(micros, 8000, data));
            assert!(scan.target().is_none());
        }
    }

    #[test]
    fn checks_all_planes_and_leaves_preroll() {
        let mut scan = SilentLead::new(1., 0.125, 4., -50., 0.5).unwrap();
        let mut pcm = vec![0.; 16000];
        pcm[999] = 1.;
        pcm[7000] = 0.1;
        pcm[8000 + 6000] = -0.1;
        assert!(scan.push(1e6, 8000, 2, &pcm));
        assert_eq!(scan.target(), Some(0.75 - 0.08));
    }

    #[test]
    fn stops_at_missing_or_damaged_samples_and_ignores_short_quiet() {
        for gap in [0., 1., -1.] {
            let mut scan = SilentLead::new(0., 0., 4., -50., 0.5).unwrap();
            assert!(!scan.push(0., 8000, 1, &[0.; 4000]));
            assert!(scan.push(500000. + gap * 125., 8000, 1, &[1.]));
            assert_eq!(scan.target().is_some(), gap == 0.);
        }
        for sample in [0., 1., f32::NAN, f32::INFINITY] {
            let mut scan = SilentLead::new(0., 0., 4., -50., 0.5).unwrap();
            scan.push(0., 8000, 1, &[sample]);
            assert_eq!(scan.target(), None);
        }
    }
}
