//! Layers I and II of MPEG audio, which files call MP1 and MP2.
//!
//! Films in MPEG-1 and MPEG-2, television over the air and many old recordings have it.
//! Written from ISO/IEC 11172-3, which clause and table numbers refer to unless they say
//! something else, and from ISO/IEC 13818-3 for lower rates.
//!
//! Layer III, known as MP3, is left out. So are the further channels that ISO/IEC 13818-3
//! hides behind the values of a frame. The two in front have the sound of all of them, and
//! that is what plays.

mod filter;
mod frame;
mod header;
#[cfg(any(test, feature = "lab"))]
pub mod random;
mod tables;
#[cfg(test)]
mod tests;
mod window;

use crate::{
    Error, Place, Sound,
    bits::{Bits, Source},
};
use filter::{BANDS, Filter};
use frame::{Frame, Values};
use header::{HEADER, Header};

/// More samples than any packet brings, for each channel. Frames can be very small, and a
/// packet made of nothing else would fill the memory.
const MOST: usize = 1 << 20;

/// So many wrong checksums in a row say that whoever wrote them did not know how.
const PATIENCE: u32 = 8;

/// How many bytes the frame at the start of a plain stream has. None if no frame starts here.
/// It can have more than the data, if its end is not here yet. Some do not say how long they
/// are, and end where the next one begins.
pub fn packet_len(data: &[u8]) -> Option<usize> {
    let mut bits = Bits::new(data);
    let header = Header::read(&mut bits).ok()?;
    header.size().or_else(|| {
        // The next one cannot begin before all values of this one were there.
        let body = body(&header);
        let room = (8 * data.len()).saturating_sub(body);
        bits.skip(body - HEADER).ok()?;
        let frame = Frame::read(&header, &mut bits, room);
        let from = frame.map_or(body, |frame| body + frame.size).div_ceil(8);
        let next = data.get(from..).and_then(|rest| find(rest, &header));
        Some(next.map_or(data.len(), |next| from + next))
    })
}

/// Where the next frame of the same stream begins.
fn find(data: &[u8], like: &Header) -> Option<usize> {
    (0..data.len()).find(|&at| {
        let header = Header::read(&mut Bits::new(&data[at..]));
        header.is_ok_and(|header| {
            header.is_like(like) && header.size().is_none_or(|size| at + size <= data.len())
        })
    })
}

/// Where the content of a frame starts, in bits.
fn body(header: &Header) -> usize {
    HEADER + if header.has_checksum { 16 } else { 0 }
}

/// Turns packets into sound. Each packet needs what the one before it left behind.
#[derive(Default)]
pub struct Decoder {
    /// One for each channel.
    filters: [Filter; 2],
    /// Whether the last frame had one channel.
    mono: bool,
    /// Whether there was a sound. A frame of an unknown layer is damaged then.
    known: bool,
    /// How many more wrong checksums are taken for damage. Some writers leave them wrong, and
    /// then they say nothing. Two right ones in a row bring the patience back.
    patience: u32,
}

impl Decoder {
    /// Forget the packets before, for a jump to another place.
    pub fn reset(&mut self) {
        self.filters = Default::default();
    }

    /// Decode a packet of one or more frames. If some of them are damaged, they are silent and
    /// the others play.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Sound, Error> {
        let sound = self.frames(packet);
        match sound {
            Ok(_) => self.known = true,
            // What comes next starts from silence instead of from half a frame.
            Err(_) => self.reset(),
        }
        sound
    }

    fn frames(&mut self, packet: &[u8]) -> Result<Sound, Error> {
        let first = Header::read(&mut Bits::new(packet));
        // One wrong bit is enough to make a frame of layer III out of ours.
        let first = first.map_err(|error| if self.known { Error::Damaged } else { error })?;
        let mut sound = Sound {
            rate: first.rate,
            ..Sound::default()
        };
        let (mut rest, mut start) = (packet, 0);
        while start < MOST
            && let Ok(header) = Header::read(&mut Bits::new(rest))
            && let Some(size) = packet_len(rest)
        {
            let frame = rest.get(..size).ok_or(Error::Damaged);
            let played = frame.and_then(|frame| self.frame(&header, frame, start, &mut sound));
            if played.is_err() {
                self.reset();
            }
            start += header.samples();
            // Something else can stand between the frames, such as further channels.
            rest = rest.get(size..).unwrap_or(&[]);
            rest = &rest[find(rest, &first).unwrap_or(rest.len())..];
        }
        if sound.is_empty() {
            return Err(Error::Damaged);
        }
        // Those at the end can be damaged, too.
        for (_, samples) in &mut sound.channels {
            samples.resize(start, 0.);
        }
        Ok(sound)
    }

    fn frame(
        &mut self,
        header: &Header,
        data: &[u8],
        start: usize,
        sound: &mut Sound,
    ) -> Result<(), Error> {
        let mut bits = Bits::new(data);
        let body = body(header);
        bits.skip(body)?;
        let frame = Frame::read(header, &mut bits, 8 * data.len() - body)?;
        if header.has_checksum {
            self.check(data, frame.protected)?;
        }
        let mut values: Values = [[[[0.; 12]; BANDS]; 3]; 2];
        frame.values(&mut bits, &mut values)?;
        if self.mono && !header.mono {
            // Until now both sides had the same sound.
            self.filters[1] = self.filters[0].clone();
        }
        self.mono = header.mono;
        let places: &[Place] = if header.mono {
            &[Place::Center]
        } else {
            &[Place::Left, Place::Right]
        };
        let parts = if header.simple { 1 } else { 3 };
        for ((place, filter), values) in places.iter().zip(&mut self.filters).zip(&values) {
            let mut samples = [[[0.; BANDS]; 12]; 3];
            for (values, samples) in values.iter().zip(&mut samples).take(parts) {
                filter.run(values, samples);
            }
            let samples = samples[..parts].as_flattened().as_flattened();
            sound.place(*place, start, samples);
        }
        Ok(())
    }

    /// Whether a frame is what its writer wrote.
    fn check(&mut self, frame: &[u8], protected: usize) -> Result<(), Error> {
        let (Some(high), Some(low)) = (frame.get(4), frame.get(5)) else {
            return Err(Error::Damaged);
        };
        if checksum(frame, protected) == u16::from_be_bytes([*high, *low]) {
            // In a long film with wrong ones, some are right by accident. That costs a single
            // frame.
            self.patience = if self.patience == 0 { 1 } else { PATIENCE };
        } else if self.patience > 0 {
            self.patience -= 1;
            return Err(Error::Damaged);
        }
        Ok(())
    }
}

/// The checksum of a frame: clause 2.4.3.1. It protects the second half of the header, and so
/// many bits behind the checksum itself.
fn checksum(frame: &[u8], protected: usize) -> u16 {
    (16..32).chain(48..48 + protected).fold(0xffff, |sum, at| {
        let byte = frame.get(at / 8).map_or(0, |&byte| u16::from(byte));
        let bit = byte >> (7 - at % 8) & 1;
        sum << 1 ^ if sum >> 15 ^ bit == 1 { 0x8005 } else { 0 }
    })
}
