//! Gain and routing policy for decoded PCM in decoder channel order.

/// A stereo output matrix needs one coefficient per input channel in each
/// row. Bound each full-scale sum independently, even with inverted phase.
pub fn valid_stereo(channels: usize, left: &[f64], right: &[f64]) -> bool {
    (1..=8).contains(&channels)
        && [left, right]
            .into_iter()
            .all(|row| row.len() == channels && row.iter().map(|x| x.abs()).sum::<f64>() <= 1.0)
}

/// Validate one mono object per selected channel. Records use decoded channel
/// index, x/y/z in metres and linear gain. Bound the total input to the
/// spatializer. The browser's binaural filters can still change sample peaks.
pub fn valid_scene(channels: usize, records: &[[f64; 5]]) -> bool {
    if !(1..=8).contains(&channels) || !(1..=channels).contains(&records.len()) {
        return false;
    }
    let mut used = [false; 8];
    let mut total = 0.0;
    for &[index, x, y, z, gain] in records {
        let i = index as usize;
        if i >= channels
            || index != i as f64
            || used[i]
            || ![x, y, z].iter().all(|v| v.abs() <= 1000.0)
            || !(0.0..=1.0).contains(&gain)
        {
            return false;
        }
        used[i] = true;
        total += gain;
    }
    total <= 1.0
}

/// Convert a track gain in dB to linear amplitude. Bound amplification to
/// 12 dB and never amplify beyond the supplied full-scale sample peak.
pub fn track_gain(db: f64, peak: f64) -> Option<f64> {
    if !(-60.0..=60.0).contains(&db)
        || !peak.is_finite()
        || !(0.0..=16.0).contains(&peak)
        || peak == 0.0
    {
        return None;
    }
    Some(10.0_f64.powf(db.min(12.0) / 20.0).min(1.0 / peak))
}

/// Stereo dialogue enhancement preserves common content and attenuates
/// the difference signal by the requested number of decibels. Each output
/// gets this fraction of the opposite channel and the rest of its own.
pub fn dialogue_crossfeed(db: f64) -> Option<f64> {
    (0.0..=12.0)
        .contains(&db)
        .then(|| (1.0 - 10.0_f64.powf(-db / 20.0)) / 2.0)
}

/// Linked peak compression for one continuous span of planar audio.
/// Instant attack, eight milliseconds of hold and an exponential return
/// to unity. No lookahead, amplification, implicit makeup or added delay.
pub struct Compressor {
    threshold: f64,
    exponent: f64,
    release_ms: f64,
    gain: f64,
    hold: usize,
}

impl Compressor {
    /// Threshold in dBFS, ratio above threshold, release time constant in ms.
    pub fn new(threshold_db: f64, ratio: f64, release_ms: f64) -> Option<Self> {
        if !(-60.0..=0.0).contains(&threshold_db)
            || !(1.0..=20.0).contains(&ratio)
            || !(20.0..=2000.0).contains(&release_ms)
        {
            return None;
        }
        Some(Self {
            threshold: 10.0_f64.powf(threshold_db / 20.0),
            exponent: 1.0 / ratio - 1.0,
            release_ms,
            gain: 1.0,
            hold: 0,
        })
    }

    /// Validate the whole block before changing samples or detector state.
    /// All channels share a gain so the stereo image stays in place.
    pub fn process(&mut self, pcm: &mut [f32], channels: usize, rate: u32) -> bool {
        if !(1..=8).contains(&channels)
            || !(8000..=192000).contains(&rate)
            || pcm.is_empty()
            || pcm.len() > channels * 65536
            || !pcm.len().is_multiple_of(channels)
            || pcm.iter().any(|x| !x.is_finite())
        {
            return false;
        }
        let step = -(-1000.0 / (f64::from(rate) * self.release_ms)).exp_m1();
        let frames = pcm.len() / channels;
        for i in 0..frames {
            let peak = (0..channels)
                .map(|c| pcm[c * frames + i].abs())
                .fold(0.0, f32::max);
            let peak = f64::from(peak);
            let required = if peak > self.threshold {
                (peak / self.threshold).powf(self.exponent)
            } else {
                1.0
            };
            if required < 1.0 && required <= self.gain {
                self.gain = required;
                self.hold = rate as usize / 125;
            } else if self.hold > 0 {
                self.hold -= 1;
            } else {
                self.gain = (self.gain + (1.0 - self.gain) * step).min(required);
            }
            for c in 0..channels {
                pcm[c * frames + i] *= self.gain as f32;
            }
        }
        true
    }
}

/// A fixed stereo mix from stereo or normalized 5.1 interleaved S16.
/// The input layout is L, R and optionally C, LFE, Ls, Rs in that order.
/// Mixing precedes gain, dialogue crossfeed and linked compression.
pub struct StereoProcessor {
    matrix: [[f64; 6]; 2],
    channels: usize,
    gain: f64,
    feed: f64,
    compressor: Option<Compressor>,
    rate: u32,
}

impl StereoProcessor {
    /// Gain is [track correction in dB, sample peak]. Compression is
    /// [threshold in dBFS, ratio, release milliseconds].
    pub fn new(
        left: &[f64],
        right: &[f64],
        gain: Option<[f64; 2]>,
        dialogue_db: f64,
        compression: Option<[f64; 3]>,
    ) -> Option<Self> {
        let channels = left.len();
        if !matches!(channels, 2 | 6) || !valid_stereo(channels, left, right) {
            return None;
        }
        let mut matrix = [[0.; 6]; 2];
        matrix[0][..channels].copy_from_slice(left);
        matrix[1][..channels].copy_from_slice(right);
        Some(Self {
            matrix,
            channels,
            gain: match gain {
                Some([db, peak]) => track_gain(db, peak)?,
                None => 1.,
            },
            feed: dialogue_crossfeed(dialogue_db)?,
            compressor: match compression {
                Some([threshold, ratio, release]) => {
                    Some(Compressor::new(threshold, ratio, release)?)
                }
                None => None,
            },
            rate: 0,
        })
    }

    /// Required input channel count.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// A seek or discontinuity starts an independent detector window.
    pub fn reset(&mut self) {
        if let Some(c) = &mut self.compressor {
            c.gain = 1.;
            c.hold = 0;
        }
        self.rate = 0;
    }

    /// Compact the result into the first two samples per frame, preserving
    /// frame count and timing. Reject unsupported formats before writing.
    pub fn process(&mut self, pcm: &mut [i16], channels: usize, rate: u32) -> bool {
        if channels != self.channels
            || pcm.is_empty()
            || !pcm.len().is_multiple_of(channels)
            || !(8000..=192000).contains(&rate)
        {
            return false;
        }
        if self.rate != rate {
            self.reset();
            self.rate = rate;
        }
        // Copy only one small planar block. Writing two channels per frame
        // cannot overwrite unread samples even when compacting six inputs.
        let mut stereo = [0f32; 512];
        let frames = pcm.len() / channels;
        for start in (0..frames).step_by(256) {
            let count = (frames - start).min(256);
            let block = &mut stereo[..count * 2];
            for i in 0..count {
                let frame = &pcm[(start + i) * channels..][..channels];
                let [left, right] = self.matrix.each_ref().map(|row| {
                    row.iter()
                        .zip(frame)
                        .map(|(coefficient, &sample)| coefficient * f64::from(sample))
                        .sum::<f64>()
                        * (self.gain / 32768.)
                });
                let side = (right - left) * self.feed;
                block[i] = (left + side) as f32;
                block[count + i] = (right - side) as f32;
            }
            if let Some(c) = &mut self.compressor
                && !c.process(block, 2, rate)
            {
                return false;
            }
            for i in 0..count {
                pcm[2 * (start + i)] = (block[i] * 32768.).round() as i16;
                pcm[2 * (start + i) + 1] = (block[count + i] * 32768.).round() as i16;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interleaved_matrix_compacts_without_corrupting_future_frames() {
        let mut processor = StereoProcessor::new(
            &[0., 0., 1., 0., 0., 0.],
            &[0., 0., 0., 0., 0., -1.],
            None,
            0.,
            None,
        )
        .unwrap();
        let mut pcm: Vec<_> = (0..1001i16).flat_map(|i| [1, 2, i, 3, 4, i + 1]).collect();
        let original = pcm.clone();
        assert!(!processor.process(&mut pcm, 2, 48000));
        assert!(!processor.process(&mut pcm, 6, 0));
        assert_eq!(pcm, original);
        assert!(processor.process(&mut pcm, 6, 48000));
        for i in 0..1001 {
            assert_eq!(pcm[2 * i..2 * i + 2], [i as i16, -(i as i16) - 1]);
        }
    }

    #[test]
    fn linked_dynamics_ignore_block_splits_and_reset_after_seeks() {
        let mut processor =
            StereoProcessor::new(&[1., 0.], &[0., 1.], None, 0., Some([-20., 4., 100.])).unwrap();
        let mut a = [30000, -15000, 300, -150].repeat(501);
        let mut b = a.clone();
        assert!(processor.process(&mut a, 2, 48000));
        assert!(a[0] < 6000 && a[2] < 60 && (a[0] + a[1] * 2).abs() <= 1);
        processor.reset();
        for part in b.chunks_mut(62) {
            assert!(processor.process(part, 2, 48000));
        }
        assert_eq!(a, b);
        let mut quiet = [300, -150];
        assert!(processor.process(&mut quiet, 2, 44100));
        assert_eq!(quiet, [300, -150]);
    }

    #[test]
    fn interleaved_gain_and_dialogue_are_bounded() {
        let mut processor =
            StereoProcessor::new(&[1., 0.], &[0., 1.], Some([12., 0.5]), 6., None).unwrap();
        let mut pcm = [1000, 1000, 1000, -1000, 32767, 32767];
        assert!(processor.process(&mut pcm, 2, 48000));
        assert_eq!(pcm, [2000, 2000, 1002, -1002, 32767, 32767]);
        assert!(StereoProcessor::new(&[1., 0.], &[0., 1.], Some([1., 0.]), 0., None).is_none());
        assert!(StereoProcessor::new(&[1., 0.], &[0., 1.], None, 13., None).is_none());
        assert!(StereoProcessor::new(&[1., 0.], &[0., 1.], None, 0., Some([1., 2., 3.])).is_none());
    }

    #[test]
    fn dialogue_preserves_center_and_halves_side_at_six_db() {
        let x = dialogue_crossfeed(20.0 * 2.0_f64.log10()).unwrap();
        assert!((x - 0.25).abs() < 1e-12);
        assert_eq!(dialogue_crossfeed(0.0), Some(0.0));
        assert_eq!((1.0 - x) + x, 1.0);
        assert!(((1.0 - x) - x - 0.5).abs() < 1e-12);
        for db in [-0.1, 12.1, f64::INFINITY, f64::NAN] {
            assert!(dialogue_crossfeed(db).is_none());
        }
    }

    #[test]
    fn compressor_links_channels_and_survives_packet_boundaries() {
        let new = || Compressor::new(20.0 * 0.125_f64.log10(), 2.0, 100.0).unwrap();
        let mut stage = new();
        let mut pair = [0.5, -0.125];
        assert!(stage.process(&mut pair, 2, 48000));
        assert_eq!(pair, [0.25, -0.0625]);
        let mut tail = vec![0.0625; 5184];
        assert!(stage.process(&mut tail, 1, 48000));
        assert_eq!(tail[383], 0.03125);
        assert!((tail[5183] - 0.0625 * (1.0 - 0.5 / std::f32::consts::E)).abs() < 1e-6);
        let mut whole = vec![0.0625; 5185];
        whole[0] = 0.5;
        assert!(new().process(&mut whole, 1, 48000));
        assert_eq!(whole[1..], tail);
    }

    #[test]
    fn bad_blocks_do_not_partly_compress_or_change_history() {
        let mut stage = Compressor::new(-24.0, 4.0, 200.0).unwrap();
        let mut bad = [1.0, f32::NAN];
        assert!(!stage.process(&mut bad, 1, 48000));
        assert_eq!(bad[0], 1.0);
        assert!(!stage.process(&mut [0.0; 3], 2, 48000));
        assert!(!stage.process(&mut [0.0], 0, 48000));
        assert!(!stage.process(&mut [0.0], 1, 0));
        assert!(!stage.process(&mut vec![0.0; 65537], 1, 48000));
        let mut quiet = [0.01];
        assert!(stage.process(&mut quiet, 1, 48000));
        assert_eq!(quiet, [0.01]);
        assert!(Compressor::new(-61.0, 2.0, 100.0).is_none());
        assert!(Compressor::new(-30.0, f64::NAN, 100.0).is_none());
        assert!(Compressor::new(-30.0, 2.0, 0.0).is_none());
    }

    #[test]
    fn reject_overdrive_and_channel_mismatch() {
        assert!(valid_stereo(2, &[0., 1.], &[-1., 0.]));
        assert!(valid_stereo(6, &[0.5, 0., 0.25, 0., 0.25, 0.], &[0.; 6]));
        for invalid in [f64::NAN, f64::INFINITY, -0.51, 0.51] {
            assert!(!valid_stereo(2, &[0.; 2], &[0.5, invalid]));
        }
        assert!(!valid_stereo(0, &[], &[]));
        assert!(!valid_stereo(2, &[1.], &[0.; 2]));
        assert!(!valid_stereo(9, &[0.; 9], &[0.; 9]));
    }

    #[test]
    fn spatial_objects_have_finite_unique_channels_and_shared_headroom() {
        let a = [0., -1., 0., 0., 0.5];
        let b = [7., 1., 0., 0., 0.5];
        assert!(valid_scene(8, &[a, b]));
        assert!(!valid_scene(7, &[a, b]));
        assert!(!valid_scene(8, &[a, a]));
        assert!(!valid_scene(9, &[a]));
        assert!(!valid_scene(1, &[]));
        for (field, invalid) in [
            (0, 0.5),
            (0, -1.),
            (0, f64::NAN),
            (1, 1001.),
            (2, f64::INFINITY),
            (3, f64::NAN),
            (4, -0.5),
            (4, 0.51),
        ] {
            let mut other = b;
            other[field] = invalid;
            assert!(!valid_scene(8, &[a, other]));
        }
    }

    #[test]
    fn measured_peak_and_gain_limits() {
        assert_eq!(track_gain(0., 1.), Some(1.));
        assert_eq!(track_gain(6., 0.8), Some(1.25));
        assert_eq!(track_gain(-20., 1.), Some(0.1));
        assert_eq!(track_gain(60., 0.01), track_gain(12., 0.01));
        for invalid in [f64::NAN, f64::INFINITY, -1., 0., 17.] {
            assert_eq!(track_gain(1., invalid), None);
        }
        for invalid in [f64::NAN, f64::NEG_INFINITY, 61., -61.] {
            assert_eq!(track_gain(invalid, 1.), None);
        }
    }
}
