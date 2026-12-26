//! AC-3 and Enhanced AC-3, also known as Dolby Digital and Dolby Digital Plus.
//!
//! Written from ETSI TS 102 366 V1.4.1. Clause and table numbers refer to it.
//!
//! Two parts of the standard are left out: rates below 32 kHz, and the offer to
//! cover the noise before a sudden loud sound. A stream with separate objects plays
//! as the ordinary channels that it also has.

mod allocation;
mod bands;
mod block;
mod copy;
mod header;
mod plan;
#[cfg(any(test, feature = "lab"))]
pub mod random;
mod share;
mod tables;
#[cfg(test)]
mod tests;
mod values;
mod vectors;

use crate::{
    Error, Sound,
    bits::{Bits, Source},
    checksum,
    transform::{BLOCK, Transform},
};
use block::Frame;
use header::{Header, Kind, RATES};
use values::Noise;

/// So many wrong checksums in a row say that whoever wrote them did not know how.
const PATIENCE: u32 = 8;

/// How many bytes the packet at the start of a plain stream has: a frame, and those
/// that add channels to it. None if no frame starts here. The data should hold more
/// than one packet, or the last extra frames may be missed.
pub fn packet_len(data: &[u8]) -> Option<usize> {
    let read = |data: &[u8]| Header::read(&mut Bits::new(data), Header::is_enhanced(data)).ok();
    let mut len = read(data)?.size;
    while let Some(extra) = data.get(len..).and_then(read)
        && extra.kind == Kind::Extra
    {
        len += extra.size;
    }
    Some(len)
}

/// Turns packets into sound. Each packet needs what the one before it left behind.
pub struct Decoder {
    transform: Transform,
    noise: Noise,
    /// The main part, and those that add channels to it.
    parts: Vec<Part>,
    /// How many frames with a wrong checksum count as damaged. Some writers leave all of them
    /// wrong, and then they say nothing.
    patience: u32,
}

/// What the last block of each channel adds to the next one.
type Part = [[f32; BLOCK]; 6];

impl Default for Decoder {
    fn default() -> Self {
        Self {
            transform: Transform::new(),
            noise: Noise::new(),
            parts: Vec::new(),
            patience: 0,
        }
    }
}

impl Decoder {
    /// Forget the packets before, for a jump to another place.
    pub fn reset(&mut self) {
        self.parts.clear();
    }

    /// Decode a packet of one or more frames. Only the first program is played.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Sound, Error> {
        let sound = self.frames(packet);
        if sound.is_err() {
            // What comes next starts from silence instead of from half a frame.
            self.reset();
        }
        sound
    }

    fn frames(&mut self, mut packet: &[u8]) -> Result<Sound, Error> {
        let mut sound = Sound::default();
        // Where the last frame of the first program starts, while its extra parts can
        // follow.
        let mut main = None;
        while !packet.is_empty() {
            let mut bits = Bits::new(packet);
            let header = Header::read(&mut bits, Header::is_enhanced(packet))?;
            let frame = packet.get(..header.size).ok_or(Error::Damaged)?;
            packet = &packet[header.size..];
            if checksum::long(&frame[2..]) == 0 {
                // In a long film with wrong ones, some are right by accident. That costs a single
                // frame.
                self.patience = if self.patience == 0 { 1 } else { PATIENCE };
            } else if self.patience > 0 {
                self.patience -= 1;
                return Err(Error::Damaged);
            }
            let (start, part) = match (header.kind, main) {
                (Kind::Whole, _) if header.number == 0 => (sound.len(), 0),
                (Kind::Extra, Some(start)) => (start, 1 + header.number as usize),
                _ => {
                    main = None;
                    continue;
                }
            };
            main = Some(start);
            let rate = RATES[header.rate];
            if sound.rate != 0 && sound.rate != rate {
                return Err(Error::Damaged);
            }
            sound.rate = rate;
            self.frame(&header, &mut bits, part, start, &mut sound)?;
        }
        if sound.is_empty() {
            return Err(Error::Damaged);
        }
        sound.even_out();
        Ok(sound)
    }

    fn frame(
        &mut self,
        header: &Header,
        bits: &mut impl Source,
        part: usize,
        start: usize,
        sound: &mut Sound,
    ) -> Result<(), Error> {
        let places = header.places()?;
        let mut channels = vec![Vec::with_capacity(BLOCK * header.blocks); places.len()];
        if self.parts.len() <= part {
            self.parts.resize(part + 1, [[0.; BLOCK]; 6]);
        }
        let mut frame = Frame::new(header, bits)?;
        for block in 0..header.blocks {
            frame.read_block(bits, block, &mut self.noise)?;
            let full = frame
                .channels
                .iter()
                .map(|channel| (channel.values(), channel.split));
            let low = frame.low_values().map(|values| (values, false));
            for (((values, split), rest), out) in full
                .chain(low)
                .zip(&mut self.parts[part])
                .zip(&mut channels)
            {
                self.transform.run(values, split, rest, out);
            }
        }
        for (place, samples) in places.into_iter().zip(channels) {
            sound.place(place, start, &samples);
        }
        Ok(())
    }
}
