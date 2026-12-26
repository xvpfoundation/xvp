//! ADPCM with four bits for each sample, as old WAV and QuickTime files have it.
//!
//! Each number says how far away the next sample is, in steps that grow after large ones and
//! shrink after small ones. Written from "Recommended Practices for Enhancing Digital Audio
//! Compatibility in Multimedia Systems" of the IMA, from what Microsoft says about its two
//! kinds in "New Multimedia Data Types and Data Techniques", and from Apple's Technical Note
//! TN1081 about the one in QuickTime.
//!
//! Nothing in these formats tells a damaged packet from a good one, unless its header has a
//! number that nobody writes.

mod ima;
mod microsoft;
#[cfg(any(test, feature = "lab"))]
pub mod random;
#[cfg(test)]
mod tests;

use crate::{Error, Place, Sound, places};
use ima::Voice;

/// Turns packets into sound.
pub struct Decoder {
    kind: Kind,
    rate: u32,
    places: &'static [Place],
    /// How many bytes a block has, if a packet can have several of them.
    block: Option<usize>,
}

enum Kind {
    Ima,
    /// Pairs of weights, of which each block picks one for each channel.
    Microsoft(Vec<[i32; 2]>),
    /// Where the last packet left each channel.
    QuickTime(Vec<Option<Voice>>),
}

impl Decoder {
    /// The one of the IMA as WAV files have it, which FFmpeg calls `adpcm_ima_wav`. None if
    /// nobody knows where so many channels play.
    pub fn ima(channels: usize, rate: u32) -> Option<Self> {
        Self::new(Kind::Ima, channels, rate)
    }

    /// The one of Microsoft for one or two channels, which FFmpeg calls `adpcm_ms`. A file
    /// brings the weights in what its header has for the codec. Without that, the usual ones
    /// are taken.
    pub fn microsoft(channels: usize, rate: u32, config: &[u8]) -> Option<Self> {
        let kind = Kind::Microsoft(microsoft::weights(config));
        Self::new(kind, channels, rate).filter(|_| channels <= 2)
    }

    /// The one of the IMA as QuickTime files have it, which FFmpeg calls `adpcm_ima_qt`.
    pub fn quicktime(channels: usize, rate: u32) -> Option<Self> {
        Self::new(Kind::QuickTime(vec![None; channels.min(8)]), channels, rate)
    }

    fn new(kind: Kind, channels: usize, rate: u32) -> Option<Self> {
        let places = places::usual(channels)?;
        (rate > 0).then_some(Self {
            kind,
            rate,
            places,
            block: None,
        })
    }

    /// Take packets with several blocks, as Matroska can have them. What the header of a WAV
    /// file has for the codec begins with the number of samples in a block.
    #[must_use]
    pub fn with_blocks(mut self, config: &[u8]) -> Self {
        let samples = config.first_chunk().map(|two| u16::from_le_bytes(*two));
        let samples = usize::from(samples.unwrap_or(0));
        let channels = self.places.len();
        // Each channel begins with a header that holds the first ones.
        let (first, head) = match self.kind {
            Kind::Ima => (1, 4),
            Kind::Microsoft(_) => (2, 7),
            Kind::QuickTime(_) => return self,
        };
        let rest = samples.checked_sub(first).filter(|rest| *rest > 0);
        self.block = rest.map(|rest| rest * channels / 2 + head * channels);
        self
    }

    /// Forget the last packet. The next one comes from somewhere else.
    pub fn reset(&mut self) {
        if let Kind::QuickTime(voices) = &mut self.kind {
            voices.fill(None);
        }
    }

    /// Decode a packet. That is one block in WAV, and the last one of a file can be shorter
    /// than the others. In QuickTime it has 34 bytes for each channel, or some times that.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Sound, Error> {
        let block = self.block.filter(|block| packet.len() > *block);
        // Some headers state a wrong number. Then most parts begin with nonsense.
        let samples = block.and_then(|block| {
            let mut parts = packet.chunks(block);
            let first = self.block(parts.next()?)?;
            parts.try_fold(first, |mut all, part| {
                let part = self.block(part)?;
                for (all, part) in all.iter_mut().zip(part) {
                    all.extend(part);
                }
                Some(all)
            })
        });
        let Some(samples) = samples.or_else(|| self.block(packet)) else {
            self.reset();
            return Err(Error::Damaged);
        };
        Ok(Sound {
            rate: self.rate,
            channels: self.places.iter().copied().zip(samples).collect(),
        })
    }

    /// The samples of each channel in one block.
    fn block(&mut self, data: &[u8]) -> Option<Vec<Vec<f32>>> {
        let channels = self.places.len();
        match &mut self.kind {
            Kind::Ima => ima::block(data, channels),
            Kind::Microsoft(weights) => microsoft::block(data, channels, weights),
            Kind::QuickTime(voices) => ima::packets(data, voices),
        }
    }
}

/// A sample of 16 bits as others get it.
fn sound(sample: i32) -> f32 {
    sample as f32 / 32768.
}
