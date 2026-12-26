//! Clip raw decoder outputs to a finite, half-open presentation interval.
//! The source may have a nonzero origin, negative preroll or padded audio.

/// Sampling decision for an output with media-relative time in seconds.
#[derive(Debug, PartialEq)]
pub enum Selection {
    /// Discard this output and continue decoding.
    Earlier,
    /// Deliver the selected portion of this output.
    Include {
        /// Media time of the first selected frame in seconds.
        position: f64,
        /// Zero-based offset into the block, in frames per channel for PCM.
        first: usize,
        /// Number of consecutive frames to emit, always one for video.
        count: usize,
    },
    /// The output starts at or beyond the exclusive end.
    Finished,
}

/// One interval shared by independently paced video and PCM readers.
pub struct Interval {
    origin: f64,
    start: f64,
    end: f64,
}

impl Interval {
    /// Validate a finite clip of up to 300 seconds within the media duration.
    /// Times are in seconds, with start and end relative to the source origin.
    pub fn new(origin: f64, start: f64, end: f64, duration: f64) -> Option<Self> {
        ([origin, start, end, duration]
            .into_iter()
            .all(f64::is_finite)
            && start >= 0.
            && end > start
            && end <= duration
            && end - start <= 300.)
            .then_some(Self { origin, start, end })
    }

    /// Absolute source time in seconds for the initial decoder seek.
    pub fn seek_time(&self) -> f64 {
        self.origin + self.start
    }

    /// The decoder supplies microsecond timestamps. Round the origin on
    /// that same grid so an integral boundary cannot disappear by subtraction.
    pub fn select(&self, micros: f64, rate: u32, length: usize) -> Option<Selection> {
        if !micros.is_finite() || length == 0 || rate == 0 {
            return None;
        }
        let time = (micros.round() - (self.origin * 1e6).round()) / 1e6;
        if time >= self.end {
            return Some(Selection::Finished);
        }
        let rate = f64::from(rate);
        // Sample centers are clocked at n/rate. Compensate for sub-microsecond
        // timestamp quantization at exact sample boundaries.
        let boundary = |edge: f64| {
            let frame = (edge - time) * rate;
            let nearest = frame.round();
            let index = if (frame - nearest).abs() <= rate * 0.000_001 {
                nearest
            } else {
                frame.ceil()
            };
            (index as usize).min(length)
        };
        let first = boundary(self.start);
        let last = boundary(self.end);
        if last <= first {
            return Some(Selection::Earlier);
        }
        Some(Selection::Include {
            position: (time + first as f64 / rate).max(self.start),
            first,
            count: last - first,
        })
    }

    /// A video is sampled by its presentation timestamps, independently of fps.
    pub fn picture(&self, micros: f64) -> Option<Selection> {
        if !micros.is_finite() {
            return None;
        }
        let position = (micros.round() - (self.origin * 1e6).round()) / 1e6;
        Some(if position < self.start {
            Selection::Earlier
        } else if position >= self.end {
            Selection::Finished
        } else {
            Selection::Include {
                position,
                first: 0,
                count: 1,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decoder_preroll_and_nonzero_origin() {
        let w = Interval::new(-1.25, 1., 2., 3.).unwrap();
        assert_eq!(w.seek_time(), -0.25);
        assert_eq!(w.picture(-250001.), Some(Selection::Earlier));
        assert_eq!(
            w.picture(-250000.),
            Some(Selection::Include {
                position: 1.,
                first: 0,
                count: 1
            })
        );
        assert_eq!(w.picture(750000.), Some(Selection::Finished));
        assert_eq!(w.picture(f64::NAN), None);
    }
    #[test]
    fn pcm_boundary_samples_belong_to_only_one_interval() {
        for rate in [8000, 44100, 48000, 96000, 192000] {
            let w = Interval::new(0., 0.25, 1.25, 2.).unwrap();
            let mut selected = 0;
            for begin in (0..rate * 2).step_by(1024) {
                let micros = (f64::from(begin) * 1e6 / f64::from(rate)).round();
                if let Some(Selection::Include { first, count, .. }) = w.select(micros, rate, 1024)
                {
                    assert_eq!(begin as usize + first, rate as usize / 4 + selected);
                    selected += count;
                }
            }
            assert_eq!(selected, rate as usize);
        }
    }
    #[test]
    fn reject_invalid_windows() {
        for (start, end) in [
            (-1., 1.),
            (1., 1.),
            (0., 301.),
            (f64::NAN, 1.),
            (1., f64::INFINITY),
        ] {
            assert!(Interval::new(0., start, end, 1000.).is_none());
        }
    }
}
