//! Optional file PCM transposition with a fixed number of output frames.
//!
//! The transport still advances at the chosen playback speed. Resample
//! short grains, align adjacent waveforms and overlap-add them on the
//! original timeline. All channels always take the same alignment.

use std::f64::consts::{LN_2, PI, TAU};

const TAPS: usize = 24;
const PHASES: usize = 128;
const MAX_FRAMES: usize = 65_536;

/// Streaming, planar pitch shifter for up to eight channels.
pub struct Pitch {
    ratio: f64,
    hop: usize,
    past: usize,
    ahead: usize,
    filter: Vec<[f32; TAPS]>,
    fade: Vec<f32>,
    input: Vec<Vec<f32>>,
    tail: Vec<Vec<f32>>,
    primed: bool,
    ended: bool,
}

impl Pitch {
    /// Shift relative to the original recording. Zero preserves pitch at
    /// the specified transport speed. The caller bypasses unity processing.
    pub fn new(rate: u32, channels: usize, semitones: f64, speed: f64) -> Option<Self> {
        if !(8000..=192_000).contains(&rate)
            || !(1..=8).contains(&channels)
            || !(-12.0..=12.0).contains(&semitones)
            || !(0.25..=3.0).contains(&speed)
        {
            return None;
        }
        let ratio = (semitones / 12. * LN_2).exp() / speed;
        let hop = (rate as usize * 12 + 500) / 1000;
        // A grain extends one scaled hop either side of the next boundary.
        // Leave half a hop for alignment and keep the usual lookahead up to 4:1.
        let reach = (ratio.ceil() as usize).max(4);
        let past = reach * hop + TAPS;
        let ahead = (reach + 2) * hop + TAPS;
        let fade = (0..hop)
            .map(|i| (0.5 - 0.5 * cosine(0.5 * i as f64 / hop as f64)) as f32)
            .collect();
        Some(Self {
            ratio,
            hop,
            past,
            ahead,
            filter: kernels(ratio),
            fade,
            input: vec![vec![0.; past]; channels],
            tail: vec![vec![0.; hop]; channels],
            primed: false,
            ended: false,
        })
    }

    /// Interleaved stereo signed PCM. The platform retains the original
    /// timestamps and packet sizes while the grain lookahead fills. Submit
    /// an empty slice with end set to recover the exact remaining samples.
    pub fn stereo_i16(&mut self, data: &[i16], end: bool) -> Option<Vec<i16>> {
        if self.input.len() != 2 || !data.len().is_multiple_of(2) || data.len() > MAX_FRAMES * 2 {
            return None;
        }
        let mut planar = Vec::with_capacity(data.len());
        for channel in 0..2 {
            planar.extend(
                data.iter()
                    .skip(channel)
                    .step_by(2)
                    .map(|&s| f32::from(s) / 32768.),
            );
        }
        let out = self.process(&planar, end)?;
        let (left, right) = out.split_at(out.len() / 2);
        // Rounding before the saturating cast keeps negative and positive
        // samples symmetric, including transients outside the S16 range.
        let sample = |s: f32| (s * 32768.).round() as i16;
        Some(
            left.iter()
                .zip(right)
                .flat_map(|(&a, &b)| [sample(a), sample(b)])
                .collect(),
        )
    }

    /// Submit at most 65,536 frames. Pass an empty block with `end`
    /// to drain the exact remaining frame count. Reject use after drain.
    pub fn process(&mut self, data: &[f32], end: bool) -> Option<Vec<f32>> {
        let channels = self.input.len();
        if self.ended
            || !data.len().is_multiple_of(channels)
            || data.len() > MAX_FRAMES * channels
            || data.iter().any(|s| !s.is_finite() || s.abs() > 16.)
        {
            return None;
        }
        self.ended = end;
        let frames = data.len() / channels;
        let total = self.input[0].len() - self.past + frames;
        for (c, plane) in self.input.iter_mut().enumerate() {
            plane.extend_from_slice(&data[c * frames..(c + 1) * frames]);
            if end {
                plane.resize(plane.len() + self.ahead, 0.);
            }
        }
        let count = if end {
            total
        } else {
            total.saturating_sub(self.ahead) / self.hop * self.hop
        };
        let mut out = vec![0.; channels * count];
        for at in (0..count).step_by(self.hop) {
            let origin = at + self.past;
            let nominal = origin as f64 + self.hop as f64 * (1. - self.ratio);
            let start = if self.primed {
                self.align(nominal)
            } else {
                nominal
            };
            for (c, plane) in self.input.iter().enumerate() {
                let tail = &mut self.tail[c];
                for i in 0..self.hop {
                    let offset = i as f64 * self.ratio;
                    if at + i < count {
                        let old = if self.primed {
                            tail[i]
                        } else {
                            sample(plane, origin as f64 + offset, &self.filter)
                        };
                        let new = sample(plane, start + offset, &self.filter);
                        let weight = self.fade[i];
                        out[c * count + at + i] = old * (1. - weight) + new * weight;
                    }
                    tail[i] = sample(
                        plane,
                        start + offset + self.hop as f64 * self.ratio,
                        &self.filter,
                    );
                }
            }
            self.primed = true;
        }
        for plane in &mut self.input {
            plane.drain(..count);
        }
        Some(out)
    }

    // Minimize overlap error over all channels. A coarse search followed
    // by local refinement bounds the work at high sample rates. Prefer
    // the closest equally good splice to avoid shifting transients.
    fn align(&self, nominal: f64) -> f64 {
        let half = (self.hop / 2) as isize;
        let step = (self.hop / 192).max(1);
        // A whole shift moves every compared position by the same amount.
        let points: Vec<(usize, isize)> = (0..self.hop)
            .step_by(self.hop / 48)
            .map(|i| (i, (nominal + i as f64 * self.ratio).round() as isize))
            .collect();
        let mut best = 0;
        let mut error = f64::INFINITY;
        for stride in [step, 1] {
            let radius = if stride == 1 && step > 1 {
                step as isize
            } else {
                half
            };
            let lo = (best - radius).max(-half);
            let hi = (best + radius).min(half);
            for shift in (lo..=hi).step_by(stride) {
                let mut cost = 0.;
                for (plane, tail) in self.input.iter().zip(&self.tail) {
                    for &(i, at) in &points {
                        let delta = f64::from(plane[(at + shift) as usize] - tail[i]);
                        cost += delta * delta;
                    }
                    if cost > error {
                        break;
                    }
                }
                if cost < error || (cost == error && shift.abs() < best.abs()) {
                    error = cost;
                    best = shift;
                }
            }
            if stride == 1 {
                break;
            }
        }
        // Integer splices can accumulate a pitch error at fractional
        // ratios. Fit the local minimum using the actual filtered grain.
        let start = nominal + best as f64;
        let [left, center, right] = [-1., 0., 1.].map(|shift| {
            let mut cost = 0.;
            for (plane, tail) in self.input.iter().zip(&self.tail) {
                for i in (0..self.hop).step_by(self.hop / 48) {
                    let x = sample(plane, start + shift + i as f64 * self.ratio, &self.filter);
                    cost += f64::from(x - tail[i]).powi(2);
                }
            }
            cost
        });
        let curvature = left + right - 2. * center;
        if curvature > 0. {
            start + (0.5 * (left - right) / curvature).clamp(-1., 1.)
        } else {
            start
        }
    }
}

// The cosine of some turns, to nine digits. Tables of `f32` need no more, and
// the exact functions bring a large table of their own into the web build.
fn cosine(turns: f64) -> f64 {
    // Fold every angle into the first quarter turn.
    let half = (turns - turns.round()).abs();
    let (x, sign) = if half > 0.25 {
        (0.5 - half, -1.)
    } else {
        (half, 1.)
    };
    let square = (TAU * x) * (TAU * x);
    let mut sum = 1.;
    for n in (1..=8).rev() {
        sum = 1. - square / f64::from((2 * n - 1) * 2 * n) * sum;
    }
    sign * sum
}

// Hann-windowed sinc. Limit input bandwidth before decimating.
fn kernels(ratio: f64) -> Vec<[f32; TAPS]> {
    let cutoff = ratio.recip().min(1.);
    (0..PHASES)
        .map(|phase| {
            let mut taps = [0.; TAPS];
            let mut sum = 0.;
            for (n, t) in taps.iter_mut().enumerate() {
                let x = n as f64 - (TAPS / 2 - 1) as f64 - phase as f64 / PHASES as f64;
                let sinc = if x == 0. {
                    cutoff
                } else {
                    cosine(0.5 * x * cutoff - 0.25) / (PI * x)
                };
                *t = (sinc * (0.5 + 0.5 * cosine(x / TAPS as f64))) as f32;
                sum += *t;
            }
            for t in &mut taps {
                *t /= sum;
            }
            taps
        })
        .collect()
}

fn sample(plane: &[f32], at: f64, filter: &[[f32; TAPS]]) -> f32 {
    let index = at as usize;
    let phase = ((at - index as f64) * PHASES as f64) as usize;
    let start = index - (TAPS / 2 - 1);
    // Independent sums let the processor work on several taps at once.
    let mut sums = [0.; 4];
    for (x, k) in plane[start..start + TAPS]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(filter[phase].as_chunks::<4>().0)
    {
        for lane in 0..4 {
            sums[lane] += x[lane] * k[lane];
        }
    }
    sums[0] + sums[1] + sums[2] + sums[3]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(rate: usize, n: usize, hz: f64) -> Vec<f32> {
        (0..n)
            .map(|i| (TAU * hz * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    fn amplitude(data: &[f32], hz: f64) -> f64 {
        let (mut sin, mut cos) = (0., 0.);
        for (i, s) in data.iter().enumerate() {
            let phase = TAU * hz * i as f64 / 48000.;
            sin += phase.sin() * f64::from(*s);
            cos += phase.cos() * f64::from(*s);
        }
        sin.hypot(cos) * 2. / data.len() as f64
    }

    #[test]
    fn signed_stereo_drains_to_the_same_length_for_irregular_packets() {
        let input: Vec<i16> = tone(48000, 48_013, 375.)
            .into_iter()
            .flat_map(|s| [(s * 26000.) as i16, 0])
            .collect();
        let mut pitch = Pitch::new(48000, 2, 12., 1.).unwrap();
        assert!(pitch.stereo_i16(&[1], false).is_none());
        let mut shifted = Vec::new();
        for packet in input.chunks(2042) {
            shifted.extend(pitch.stereo_i16(packet, false).unwrap());
        }
        assert!(shifted.len() < input.len());
        shifted.extend(pitch.stereo_i16(&[], true).unwrap());
        assert_eq!(shifted.len(), input.len());
        assert!(shifted.iter().skip(1).step_by(2).all(|s| *s == 0));
        let left: Vec<f32> = shifted
            .iter()
            .step_by(2)
            .map(|s| f32::from(*s) / 26000.)
            .collect();
        assert!(amplitude(&left[4800..43200], 750.) > 0.95);
        assert!(amplitude(&left[4800..43200], 375.) < 0.03);
        assert!(pitch.stereo_i16(&[], true).is_none());
        assert!(
            Pitch::new(48000, 1, 1., 1.)
                .unwrap()
                .stereo_i16(&[], true)
                .is_none()
        );
    }

    #[test]
    fn pitch_and_rate_change_independently() {
        let input = tone(48000, 48000, 375.);
        for (semitones, speed) in [
            (12., 1.),
            (-12., 1.),
            (0., 2.),
            (0., 0.5),
            (0., 0.25),
            (0., 3.),
            (12., 0.25),
            (-12., 3.),
            (7., 1.25),
            (0., 1.5),
            (-12., 2.),
            (12., 0.5),
        ] {
            let mut pitch = Pitch::new(48000, 1, semitones, speed).unwrap();
            let out = pitch.process(&input, true).unwrap();
            assert_eq!(out.len(), input.len());
            let expected = 375. * (semitones / 12.).exp2() / speed;
            let peak = amplitude(&out[4800..43200], expected);
            assert!(
                (0.95..1.02).contains(&peak),
                "{semitones} at {speed}, expected {expected} Hz, got amplitude {peak}"
            );
        }
    }

    #[test]
    fn independent_of_packet_boundaries_and_same_alignment_for_stereo() {
        let source = tone(44100, 22053, 251.);
        let mut pitch = Pitch::new(44100, 1, 3., 0.75).unwrap();
        let wanted = pitch.process(&source, true).unwrap();
        let mut stereo = Pitch::new(44100, 2, 3., 0.75).unwrap();
        let mut result = Vec::new();
        for part in source.chunks(509).chain([&[][..]]) {
            let data = part
                .iter()
                .copied()
                .chain(part.iter().map(|x| -*x))
                .collect::<Vec<_>>();
            let both = stereo.process(&data, part.is_empty()).unwrap();
            let (left, right) = both.split_at(both.len() / 2);
            assert!(left.iter().zip(right).all(|(l, r)| *l == -*r));
            result.extend_from_slice(left);
        }
        assert_eq!(result.len(), wanted.len());
        assert!(result == wanted);
    }

    #[test]
    fn keeps_every_surround_channel_at_its_own_pitch() {
        // One alignment has to suit every channel, so use one harmonic series.
        let tones = [200., 300., 400., 100., 500., 600., 700., 800.];
        let input: Vec<f32> = tones
            .iter()
            .flat_map(|hz| tone(48000, 48000, *hz))
            .collect();
        let speed = 1.5;
        let mut pitch = Pitch::new(48000, 8, 0., speed).unwrap();
        let out = pitch.process(&input, true).unwrap();
        // The transport plays these samples faster, which restores the tones.
        for (hz, plane) in tones.iter().zip(out.chunks(48000)) {
            let peak = amplitude(&plane[4800..43200], hz / speed);
            assert!(peak > 0.7, "{hz} Hz came back at {peak}");
            assert!(amplitude(&plane[4800..43200], *hz) < 0.1);
        }
    }

    #[test]
    fn rejects_folded_high_frequencies_and_preserves_a_quiet_gap() {
        let input = tone(48000, 48000, 18000.);
        let mut pitch = Pitch::new(48000, 1, 12., 1.).unwrap();
        let out = pitch.process(&input, true).unwrap();
        assert!(out[4800..43200].iter().all(|x| x.abs() < 0.01));
        let mut input = tone(48000, 48000, 375.);
        input[12000..36000].fill(0.);
        let mut pitch = Pitch::new(48000, 1, -7., 1.5).unwrap();
        let out = pitch.process(&input, true).unwrap();
        assert!(out[16800..31200].iter().all(|v| *v == 0.));
    }

    #[test]
    fn extreme_speeds_preserve_every_frame_across_short_packets() {
        for rate in [8000, 44100, 48000, 192000] {
            for (shift, speed) in [(12., 0.25), (-12., 3.)] {
                let mut pitch = Pitch::new(rate, 2, shift, speed).unwrap();
                let mut frames = 0;
                for chunk in [3, 555, 2, 1024, 24017, 7] {
                    let block = tone(rate as usize, chunk * 2, 220.);
                    let out = pitch.process(&block, false).unwrap();
                    assert!(out.iter().all(|sample| sample.is_finite()));
                    frames += out.len() / 2;
                }
                frames += pitch.process(&[], true).unwrap().len() / 2;
                assert_eq!(frames, 25608);
            }
        }
    }

    #[test]
    fn bounds_short_input_and_exact_drain() {
        for (rate, channels, shift, speed) in [
            (0, 1, 0., 1.),
            (48000, 9, 0., 1.),
            (8000, 2, f64::NAN, 1.),
            (96000, 1, 0., 0.),
            (48000, 1, 0., 0.249),
            (48000, 1, 0., 3.001),
            (48000, 1, 0., f64::NAN),
        ] {
            assert!(Pitch::new(rate, channels, shift, speed).is_none());
        }
        for rate in [8000, 11025, 44100, 96000, 192_000] {
            for shift in [-12., 12.] {
                let mut pitch = Pitch::new(rate, 2, shift, 0.5).unwrap();
                assert!(pitch.process(&[0.], false).is_none());
                assert!(pitch.process(&[0., f32::NAN], false).is_none());
                assert!(
                    pitch
                        .process(&vec![0.; 2 * (MAX_FRAMES + 1)], false)
                        .is_none()
                );
                assert_eq!(pitch.process(&[0.; 6], false), Some(vec![]));
                assert_eq!(pitch.process(&[], true), Some(vec![0.; 6]));
                assert!(pitch.process(&[], true).is_none());
            }
        }
    }
}
