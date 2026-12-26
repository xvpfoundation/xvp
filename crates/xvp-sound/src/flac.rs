//! FLAC, the Free Lossless Audio Codec.
//!
//! Written from RFC 9639, and section numbers refer to it. Samples with up to 24 bits come
//! out exactly as they went in. The number that is returned for a longer one is the nearest
//! that fits.

mod codes;
mod header;
mod number;
mod part;
mod predict;
#[cfg(any(test, feature = "lab"))]
pub mod random;
#[cfg(test)]
mod tests;

use crate::{
    Error, Place, Sound,
    bits::{Bits, Source},
    checksum, places,
};
use codes::Codes;
use header::{Header, Info};

/// Turns packets into sound. Each holds one frame, and no frame needs another one.
pub struct Decoder {
    info: Info,
    /// The places that a file names itself.
    places: Vec<Place>,
    channels: Vec<Vec<i32>>,
    /// A difference of two channels with 32 bits, which needs one more.
    wide: Vec<i64>,
}

impl Decoder {
    /// Start with the first block of a stream, STREAMINFO: section 8.2. It has 34 bytes. What
    /// a FLAC, Matroska or MP4 file has in front of it or behind it can stay. None if the
    /// block is not there, or if it makes no sense.
    pub fn new(config: &[u8]) -> Option<Self> {
        Some(Self {
            info: Info::read(config)?,
            places: Vec::new(),
            channels: Vec::new(),
            wide: Vec::new(),
        })
    }

    /// Play the channels where a WAV file's mask of them says. Files have it as
    /// WAVEFORMATEXTENSIBLE_CHANNEL_MASK if their channels are not the usual ones: section
    /// 8.6.2. Channels behind those in the mask are not for playing. An empty mask says that
    /// no channel has a place. They play as usual then, as nobody would hear them otherwise.
    #[must_use]
    pub fn with_mask(mut self, mask: u32) -> Self {
        self.places = places::masked(mask);
        self
    }

    /// Decode a packet with one frame.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Sound, Error> {
        let mut bits = Bits::new(packet);
        let header = Header::read(&mut bits, &self.info)?;
        let sum = packet.get(..bits.bytes()).map(checksum::short);
        if sum.map(u32::from) != Some(bits.take(8)?) {
            return Err(Error::Damaged);
        }
        for at in 0..header.channels as usize {
            self.channel(&header, at, &mut bits)?;
        }
        // The frame is filled up to whole bytes: section 9.3.
        let frame = packet.get(..bits.bytes() + 2).ok_or(Error::Damaged)?;
        if checksum::long(frame) != 0 {
            return Err(Error::Damaged);
        }
        if let [first, second, ..] = &mut self.channels[..] {
            let wide = (header.depth == 32).then_some(&self.wide[..]);
            header.pair.join(first, second, wide);
        }
        self.sound(&header)
    }

    /// Read what a channel was packed into.
    fn channel(&mut self, header: &Header, at: usize, bits: &mut impl Codes) -> Result<(), Error> {
        let samples = header.samples as usize;
        if self.channels.len() <= at {
            self.channels.resize_with(at + 1, Vec::new);
        }
        let channel = self.channels.get_mut(at).ok_or(Error::Damaged)?;
        channel.resize(samples, 0);
        match header.depth_of(at) {
            depth @ ..=32 => part::read(bits, depth, channel),
            depth => {
                self.wide.resize(samples, 0);
                part::read(bits, depth, &mut self.wide)?;
                for (out, wide) in channel.iter_mut().zip(&self.wide) {
                    *out = *wide as i32;
                }
                Ok(())
            }
        }
    }

    fn sound(&self, header: &Header) -> Result<Sound, Error> {
        let count = header.channels;
        let named = self.places.len() <= count as usize && count == self.info.channels;
        let places = match &self.places[..] {
            places @ [_, ..] if named => places,
            _ => places::usual(count as usize).ok_or(Error::Damaged)?,
        };
        let quietest = 1. / (1_u32 << (header.depth - 1)) as f32;
        let samples = |channel: &Vec<i32>| {
            // Only a wrong depth makes one louder than that.
            let samples = channel
                .iter()
                .map(|&sample| (sample as f32 * quietest).clamp(-1., 1.));
            samples.collect()
        };
        let channels = places.iter().zip(&self.channels);
        Ok(Sound {
            rate: header.rate,
            channels: channels
                .map(|(place, channel)| (*place, samples(channel)))
                .collect(),
        })
    }
}
