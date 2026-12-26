//! Hold only the original audio packets needed for grain lookahead. Return
//! them at their exact sample counts and timestamps, including at EOF.
use super::{Result, Sample};
use std::collections::VecDeque;
use xvp_core::pitch::Pitch;

unsafe extern "C" {
    fn xvp_stereo_pcm(sample: *const Sample, pcm: *mut i16, count: usize, replace: i32) -> i32;
}

pub(super) struct Transposition {
    semitones: f64,
    filter: Option<(u32, Pitch)>,
    pending: VecDeque<Sample>,
    output: VecDeque<i16>,
}

impl Transposition {
    pub fn new(semitones: f64) -> Self {
        Self {
            semitones,
            filter: None,
            pending: VecDeque::new(),
            output: VecDeque::new(),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.semitones);
    }

    pub fn submit(&mut self, sample: Sample) -> Result<()> {
        // Defend against a demuxer returning one PCM frame per packet.
        if self.pending.len() >= 512 || !(1..=65536).contains(&sample.pcm_frames) {
            return Err(-1);
        }
        let rate = sample.pcm_rate;
        let mut pcm = vec![0i16; 2 * sample.pcm_frames as usize];
        // SAFETY: Private retained stereo sample and a writable allocation
        // for exactly count values. The synchronous bridge checks the size.
        if unsafe { xvp_stereo_pcm(&sample, pcm.as_mut_ptr(), pcm.len(), 0) } == 0 {
            return Err(-1);
        }
        if self.filter.is_none() {
            // Apple adjusts transport speed separately on the synchronizer.
            self.filter = Some((rate, Pitch::new(rate, 2, self.semitones, 1.).ok_or(-1)?));
        }
        let (initial, filter) = self.filter.as_mut().ok_or(-1)?;
        if *initial != rate {
            return Err(-1);
        }
        self.output
            .extend(filter.stereo_i16(&pcm, false).ok_or(-1)?);
        self.pending.push_back(sample);
        Ok(())
    }

    pub fn finish(&mut self) -> Result<()> {
        if let Some((_, mut filter)) = self.filter.take() {
            self.output.extend(filter.stereo_i16(&[], true).ok_or(-1)?);
        }
        if self.output.len()
            != self
                .pending
                .iter()
                .map(|s| s.pcm_frames as usize * 2)
                .sum::<usize>()
        {
            return Err(-1);
        }
        Ok(())
    }

    pub fn ready(&mut self) -> Result<Option<Sample>> {
        let Some(packet) = self.pending.front() else {
            return Ok(None);
        };
        let count = packet.pcm_frames as usize * 2;
        if self.output.len() < count {
            return Ok(None);
        }
        let sample = self.pending.pop_front().ok_or(-1)?;
        let bytes = &mut self.output.make_contiguous()[..count];
        // SAFETY: The decoder still owns the sample exclusively. No reader
        // has seen its block. The C copy consumes exactly count signed values.
        if unsafe { xvp_stereo_pcm(&sample, bytes.as_mut_ptr(), count, 1) } == 0 {
            return Err(-1);
        }
        self.output.drain(..count);
        Ok(Some(sample))
    }
}
