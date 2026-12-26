//! Decodes sound with FFmpeg.

use super::{
    decoder::{Decoder, Error},
    library::Library,
};
use crate::samples;
use xvp_core::file::Track;
use xvp_native::render::{Depth, Shape};

/// A decoder for sound. It does its work at once.
pub struct Sounds {
    decoder: Decoder,
    codec: &'static str,
    /// The time of the last packet.
    time: i64,
}

/// What came out of a packet.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The time of the packet.
    pub time: i64,
    pub shape: Shape,
    /// The samples, one of each channel after the other.
    pub bytes: Vec<u8>,
}

/// So many mistakes can be in one packet. After that, nothing good comes any more.
const MAX_DAMAGE: usize = 64;

impl Sounds {
    /// Open a decoder for a track.
    pub fn open(library: Library, track: &Track) -> Result<Self, Error> {
        Ok(Self {
            decoder: Decoder::new(library, track, 1)?,
            codec: track.codec,
            time: 0,
        })
    }

    /// Decode a packet. A damaged one brings less, or nothing.
    pub fn decode(&mut self, bytes: &[u8], time: i64) -> Result<Vec<Part>, Error> {
        self.time = time;
        match self.decoder.send(bytes, time, true) {
            Ok(()) | Err(Error::Damaged) => self.take(),
            Err(Error::Unsupported) => Err(Error::Unsupported),
        }
    }

    /// No packet follows for now. This is what the decoder still had.
    pub fn finish(&mut self) -> Vec<Part> {
        // Whoever cannot do that has nothing left.
        let done = self.decoder.finish().and_then(|()| self.take());
        done.unwrap_or_default()
    }

    /// Forget everything.
    pub fn forget(&mut self) {
        self.decoder.forget();
    }

    /// Everything that is there. The renderer wants one piece for each packet, and many
    /// decoders make several.
    fn take(&mut self) -> Result<Vec<Part>, Error> {
        let mut parts: Vec<Part> = Vec::new();
        let mut damage = 0;
        loop {
            let mut fresh = Vec::new();
            let bytes = match parts.last_mut() {
                Some(part) => &mut part.bytes,
                None => &mut fresh,
            };
            let before = bytes.len();
            let sound = match self.decoder.sound(bytes) {
                Ok(Some(sound)) => sound,
                Ok(None) => return Ok(parts),
                Err(Error::Damaged) if damage < MAX_DAMAGE => {
                    damage += 1;
                    continue;
                }
                Err(Error::Damaged) => return Ok(parts),
                Err(Error::Unsupported) => return Err(Error::Unsupported),
            };
            let speakers = samples::places(sound.speakers);
            let speakers = samples::speakers(self.codec, sound.channels, speakers);
            let depth = if sound.is_float {
                Depth::Float
            } else {
                Depth::Short
            };
            let shape = samples::shape(sound.rate, sound.channels, speakers, depth);
            let shape = shape.ok_or(Error::Unsupported)?;
            let last = parts.last_mut().map(|part| (part.time, part.shape));
            let time = sound.time.or(last.map(|(time, _)| time));
            let time = time.unwrap_or(self.time);
            if last != Some((time, shape)) {
                let bytes = match parts.last_mut() {
                    Some(part) => part.bytes.split_off(before),
                    None => fresh,
                };
                parts.push(Part { time, shape, bytes });
            }
            // Some of them say that something is there before they know what.
            parts.retain(|part| !part.bytes.is_empty());
        }
    }
}
