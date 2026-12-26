//! ALAC, the Apple Lossless Audio Codec.
//!
//! Written from what Apple has published about the format: its header, the "magic cookie",
//! an adaptive code for small numbers, and guesses whose weights learn from every miss. The
//! frame around it comes from AAC. Samples with up to 24 bits come out exactly as they went
//! in. The number that is returned for a longer one is the nearest that fits.
//!
//! Numbers go around at the end of 32 bits here, as they do in Apple's own decoder. Only a
//! damaged packet has some that are too large.

mod codes;
mod cookie;
mod element;
mod predict;
#[cfg(any(test, feature = "lab"))]
pub mod random;
#[cfg(test)]
mod tests;

use crate::{
    Error,
    Place::{self, *},
    Sound,
    bits::Bits,
};
use codes::Codes;
use cookie::Info;
use element::Element;

/// Turns packets into sound. No packet needs another one.
pub struct Decoder {
    info: Info,
    channels: Vec<Vec<i32>>,
    /// The low bits of samples, which some packets leave out of everything else.
    low: Vec<u16>,
}

/// What a packet can hold, by its number in AAC.
mod kind {
    /// One channel.
    pub const SINGLE: u32 = 0;
    /// Two channels.
    pub const PAIR: u32 = 1;
    /// One channel, for a subwoofer.
    pub const LOW: u32 = 3;
    /// Bytes that are not sound.
    pub const DATA: u32 = 4;
    /// Bytes without a meaning.
    pub const FILL: u32 = 6;
}

/// Where the channels play, in the order of a packet. There is one list for each number of
/// channels, and no way to state another one.
const PLACES: [&[Place]; 8] = [
    &[Center],
    &[Left, Right],
    &[Center, Left, Right],
    &[Center, Left, Right, BackCenter],
    &[Center, Left, Right, BackLeft, BackRight],
    &[Center, Left, Right, BackLeft, BackRight, Low],
    &[Center, Left, Right, BackLeft, BackRight, BackCenter, Low],
    &[
        Center,
        LeftOfCenter,
        RightOfCenter,
        Left,
        Right,
        BackLeft,
        BackRight,
        Low,
    ],
];

impl Decoder {
    /// Start with the "magic cookie", which has 24 bytes. The four bytes in front of it in
    /// MP4 can stay, and so can the atoms that old files wrap it in. None if it is not
    /// there, or if it makes no sense.
    pub fn new(cookie: &[u8]) -> Option<Self> {
        let info = Info::read(cookie)?;
        Some(Self {
            info,
            channels: vec![Vec::new(); info.channels],
            low: Vec::new(),
        })
    }

    /// Decode a packet.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Sound, Error> {
        self.read(&mut Bits::new(packet))?;
        let places = PLACES.get(self.info.channels - 1).ok_or(Error::Damaged)?;
        let quietest = 1. / (1_u32 << (self.info.depth - 1)) as f32;
        let sound = |channel: &Vec<i32>| {
            // Only damage makes one louder than that.
            let samples = channel
                .iter()
                .map(|&sample| (sample as f32 * quietest).clamp(-1., 1.));
            samples.collect()
        };
        let channels = places.iter().zip(&self.channels);
        let mut channels: Vec<_> = channels.map(|(place, all)| (*place, sound(all))).collect();
        channels.sort_by_key(|(place, _)| *place);
        Ok(Sound {
            rate: self.info.rate,
            channels,
        })
    }

    fn read(&mut self, bits: &mut impl Codes) -> Result<(), Error> {
        let mut rest = &mut self.channels[..];
        // All channels have as many samples as the first one.
        let mut samples = None;
        while !rest.is_empty() {
            let count = match bits.element()? {
                kind::SINGLE | kind::LOW => 1_u32,
                kind::PAIR => 2,
                kind::DATA => {
                    data(bits)?;
                    continue;
                }
                kind::FILL => {
                    fill(bits)?;
                    continue;
                }
                // The end, or what Apple has no use for.
                _ => return Err(Error::Damaged),
            };
            let (next, more) = rest
                .split_at_mut_checked(count as usize)
                .ok_or(Error::Damaged)?;
            let element = Element::read(bits, &self.info, samples, count)?;
            samples = Some(element.samples);
            element.decode(bits, &self.info, &mut self.low, next)?;
            rest = more;
        }
        Ok(())
    }
}

/// Go past bytes that somebody put between the channels for a purpose of their own.
fn data(bits: &mut impl Codes) -> Result<(), Error> {
    bits.take(4)?;
    let aligned = bits.flag()?;
    let mut count = bits.take(8)?;
    if count == 255 {
        count += bits.take(8)?;
    }
    if aligned {
        bits.align()?;
    }
    bits.skip(8 * count as usize)
}

/// Go past bytes that only make a packet longer.
fn fill(bits: &mut impl Codes) -> Result<(), Error> {
    let mut count = bits.take(4)?;
    if count == 15 {
        count += bits.take(8)?;
        count -= 1;
    }
    bits.skip(8 * count as usize)
}
