//! Prepare a finite, sample-contiguous program. The caller collects emitted
//! float PCM in order and prepends the WAVE header only after all tracks
//! succeed. The mixer retains at most one overlap, never the whole program.

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_BLOCK: usize = 65536;

/// A single format across the program avoids implicit resampling, channel
/// loss and hidden delay at boundaries. Discard the mixer on any error.
pub struct Sequence {
    rate: u32,
    channels: usize,
    fade: usize,
    clips: usize,
    total: usize,
    start: usize,
    length: usize,
    consumed: usize,
    tail: Vec<[f32; 2]>,
    emitted: usize,
}

/// Require exact sample boundaries, allowing source PTS rounding to µs.
fn sample(seconds: f64, rate: u32) -> Option<usize> {
    let n = seconds * f64::from(rate);
    let rounded = n.round();
    (seconds >= 0.
        && rounded <= f64::from(u32::MAX)
        && (rounded - n).abs() <= f64::from(rate) * 0.000_001)
        .then_some(rounded as usize)
}

impl Sequence {
    /// Create a mono or stereo program. A zero overlap joins without mixing.
    pub fn new(rate: u32, channels: usize, overlap: f64) -> Option<Self> {
        if !(8000..=96000).contains(&rate)
            || !matches!(channels, 1 | 2)
            || !(0.0..=5.0).contains(&overlap)
        {
            return None;
        }
        let fade = sample(overlap, rate)?;
        if overlap > 0. && fade < 2 {
            return None;
        }
        Some(Self {
            rate,
            channels,
            fade,
            clips: 0,
            total: 0,
            start: 0,
            length: 0,
            consumed: 0,
            tail: Vec::new(),
            emitted: 0,
        })
    }

    /// Begin the next interval and return the frame at which it starts in
    /// the program. Adjacent fades cannot overlap one another.
    pub fn begin(&mut self, start: f64, end: f64) -> Option<usize> {
        let start = sample(start, self.rate)?;
        let length = sample(end, self.rate)?.checked_sub(start)?;
        if self.clips >= 32
            || self.consumed != self.length
            || length == 0
            || length < self.fade
            || (self.clips >= 2 && self.length < 2 * self.fade)
        {
            return None;
        }
        let offset = if self.clips == 0 {
            0
        } else {
            self.total.checked_sub(self.fade)?
        };
        let total = offset.checked_add(length)?;
        if total > (MAX_BYTES - 56) / (4 * self.channels) {
            return None;
        }
        self.total = total;
        self.start = start;
        self.consumed = 0;
        self.length = length;
        self.clips += 1;
        Some(offset)
    }

    fn emit(&mut self, out: &mut Vec<u8>, frame: [f32; 2]) {
        for channel in &frame[..self.channels] {
            out.extend_from_slice(&channel.to_le_bytes());
        }
        self.emitted += 1;
    }

    /// Supply one consecutive planar block. Return interleaved little-endian
    /// samples ready for the host. No inferred silence or duplicate samples.
    pub fn push(&mut self, position: f64, left: &[f32], right: &[f32]) -> Option<Vec<u8>> {
        if left.is_empty()
            || left.len() > MAX_BLOCK
            || right.len() != left.len() * (self.channels - 1)
            || left.len() > self.length - self.consumed
            || sample(position, self.rate)? != self.start + self.consumed
            || !left.iter().chain(right).all(|s| s.is_finite())
        {
            return None;
        }
        let mut out = Vec::with_capacity(left.len() * self.channels * 4);
        for (i, &l) in left.iter().enumerate() {
            let at = self.consumed;
            let mut frame = [l, right.get(i).copied().unwrap_or_default()];
            if self.clips > 1 && at < self.fade {
                // Complementary linear gains keep identical sources at unity.
                let incoming = at as f32 / (self.fade - 1) as f32;
                let old = self.tail[at];
                for c in 0..self.channels {
                    frame[c] = old[c] * (1. - incoming) + frame[c] * incoming;
                }
                if at + 1 == self.fade {
                    self.tail.clear();
                }
            }
            // A short final clip may be entirely inside the last overlap.
            // If another track follows, begin() requires the full next tail.
            if at >= self.length - self.fade && (self.clips == 1 || at >= self.fade) {
                self.tail.push(frame);
            } else {
                self.emit(&mut out, frame);
            }
            self.consumed += 1;
        }
        Some(out)
    }

    /// Flush the last overlap and return (WAVE header, last PCM bytes).
    /// No complete file is available until the frame count is exact.
    pub fn finish(mut self) -> Option<(Vec<u8>, Vec<u8>)> {
        if self.clips < 2
            || self.consumed != self.length
            || self.emitted + self.tail.len() != self.total
        {
            return None;
        }
        let mut last = Vec::new();
        for frame in std::mem::take(&mut self.tail) {
            self.emit(&mut last, frame);
        }
        Some((wave_header(self.rate, self.channels, self.total)?, last))
    }
}

/// A bounded IEEE float PCM header for decoded mono or stereo output.
/// Callers must supply exactly the stated number of interleaved frames.
pub fn wave_header(rate: u32, channels: usize, frames: usize) -> Option<Vec<u8>> {
    if !(8000..=96000).contains(&rate)
        || !matches!(channels, 1 | 2)
        || frames == 0
        || frames > (MAX_BYTES - 56) / (4 * channels)
    {
        return None;
    }
    let stride = channels as u16 * 4;
    let size = frames as u32 * u32::from(stride);
    let mut h = Vec::with_capacity(56);
    h.extend(b"RIFF");
    h.extend((size + 48).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend(3u16.to_le_bytes());
    h.extend((channels as u16).to_le_bytes());
    h.extend(rate.to_le_bytes());
    h.extend((rate * u32::from(stride)).to_le_bytes());
    h.extend(stride.to_le_bytes());
    h.extend(32u16.to_le_bytes());
    h.extend(b"fact");
    h.extend(4u32.to_le_bytes());
    h.extend((frames as u32).to_le_bytes());
    h.extend(b"data");
    h.extend(size.to_le_bytes());
    Some(h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn float_wave_header_obeys_the_program_budget() {
        for channels in [1, 2] {
            let last = (MAX_BYTES - 56) / (channels * 4);
            let header = wave_header(96000, channels, last).unwrap();
            assert_eq!(header.len(), 56);
            assert_eq!(&header[44..48], &(last as u32).to_le_bytes());
            assert_eq!(&header[52..], &((MAX_BYTES - 56) as u32).to_le_bytes());
            for frames in [0, last + 1, usize::MAX] {
                assert!(wave_header(48000, channels, frames).is_none());
            }
        }
        for channels in [0, 3, usize::MAX] {
            assert!(wave_header(48000, channels, 1).is_none());
        }
        for rate in [7999, 96001, u32::MAX] {
            assert!(wave_header(rate, 1, 1).is_none());
        }
    }

    fn seconds(frame: usize) -> f64 {
        frame as f64 / 8000.
    }

    #[test]
    fn exact_splice_with_uneven_blocks_and_a_short_final_clip() {
        for fade in [0, 2, 4, 6] {
            for chunk in 1..=12 {
                let mut mix = Sequence::new(8000, 2, seconds(fade)).unwrap();
                let mut pcm = Vec::new();
                for (i, n) in [12, 12, 7].into_iter().enumerate() {
                    let level = [0.25, 0.75, -0.5][i];
                    assert_eq!(
                        mix.begin(seconds(13), seconds(13 + n)),
                        Some(i * (12 - fade))
                    );
                    for j in (0..n).step_by(chunk) {
                        let block = vec![level; chunk.min(n - j)];
                        pcm.extend(
                            mix.push(seconds(13 + j), &block, &vec![-level; block.len()])
                                .unwrap(),
                        );
                    }
                }
                let (header, tail) = mix.finish().unwrap();
                pcm.extend(tail);
                assert_eq!(header.len(), 56);
                assert_eq!(pcm.len(), (31 - 2 * fade) * 8);
                assert_eq!(&header[52..], &(pcm.len() as u32).to_le_bytes());
                let f = |i: usize| f32::from_le_bytes(pcm[i * 4..i * 4 + 4].try_into().unwrap());
                for n in 0..pcm.len() / 8 {
                    assert_eq!(f(n * 2), -f(n * 2 + 1));
                    let target = if n < 12 - fade {
                        0.25
                    } else if n < 12 {
                        0.25 + 0.5 * ((n + fade - 12) as f32 / (fade - 1) as f32)
                    } else if n < 24 - 2 * fade {
                        0.75
                    } else if n < 24 - fade {
                        0.75 - 1.25 * ((n + 2 * fade - 24) as f32 / (fade - 1) as f32)
                    } else {
                        -0.5
                    };
                    assert!((f(n * 2) - target).abs() < 0.000001);
                }
            }
        }
    }

    #[test]
    fn rejects_discontinuities_truncation_overlapping_fades_and_unbounded_input() {
        assert!(Sequence::new(8000, 3, 0.).is_none());
        assert!(Sequence::new(8000, 1, seconds(1)).is_none());
        let mut mix = Sequence::new(8000, 1, seconds(4)).unwrap();
        assert_eq!(mix.begin(0., seconds(3)), None);
        assert_eq!(mix.begin(0., seconds(8)), Some(0));
        assert!(mix.push(seconds(1), &[1.], &[]).is_none());
        assert!(mix.push(0., &[f32::NAN], &[]).is_none());
        assert!(mix.push(0., &[1.], &[0.]).is_none());
        assert!(mix.push(0., &[0.; 9], &[]).is_none());
        mix.push(0., &[0.; 8], &[]).unwrap();
        assert_eq!(mix.begin(0., seconds(5)), Some(4));
        assert!(mix.begin(0., seconds(8)).is_none());
        mix.push(0., &[0.; 5], &[]).unwrap();
        assert!(mix.begin(0., seconds(8)).is_none());
        let mut big = Sequence::new(96000, 2, 0.).unwrap();
        assert!(big.begin(0., 60.).is_none());
        assert!(big.begin(0., 1.).is_some());
        assert!(big.finish().is_none());
    }
}
