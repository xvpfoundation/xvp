//! WAV and AIFF, which hold sound as it is, or packed in a simple way.
//!
//! Such a file is a row of chunks. One of them says what the sound is like, and another
//! one has all of it. So the time of a sample is its place, and a cursor gives its packets
//! without a look at the file.
//!
//! - WAV is `RIFF` with the kind `WAVE`. Beyond four gigabytes it is `RF64` or `BW64`, with
//!   its true lengths in the chunk `ds64`: EBU Tech 3306 and ITU-R BS.2088.
//! - AIFF is `FORM` with the kind `AIFF`, or `AIFC` if it names a codec. It is an older
//!   relative with the highest byte of a number first.
//!
//! Plain samples have no packets, so they get some of a length that suits the output of a
//! device. ADPCM comes in blocks. They are packets of their own, since only their size
//! tells a decoder how to read them. MPEG audio is a row of frames, see [`frames`].
//!
//! A program that wrote the file from start to end without a way back had to leave the
//! lengths open. Then the sound goes on to the end of the file, and so it does if the file
//! is shorter than it says. Tags can stand behind the sound. They are worth one more look,
//! but a file plays without them.

mod form;
mod frames;
mod open;
#[cfg(test)]
mod tests;

use super::{Sample, Step, Track};
pub use form::{IMA, MICROSOFT, adpcm, packed, place};
use frames::{Row, Walk};
pub use open::Opening;

/// Sound before the wanted moment, as from every other format.
const SETTLE: f64 = 0.1;

/// The kinds of files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    /// WAV. A `long` one has a chunk for lengths that need more than 32 bits.
    Wav { long: bool },
    /// AIFF. A `named` one says which codec it has.
    Aiff { named: bool },
}

impl Family {
    /// The one of a file that starts like this.
    fn of(bytes: &[u8]) -> Option<Self> {
        match (bytes.get(..4)?, bytes.get(8..12)?) {
            (b"RIFF", b"WAVE") => Some(Self::Wav { long: false }),
            (b"RF64" | b"BW64", b"WAVE") => Some(Self::Wav { long: true }),
            (b"FORM", b"AIFF") => Some(Self::Aiff { named: false }),
            (b"FORM", b"AIFC") => Some(Self::Aiff { named: true }),
            _ => None,
        }
    }
}

/// Whether a file starts like one.
pub(super) fn is(bytes: &[u8]) -> bool {
    Family::of(bytes).is_some()
}

/// Sound in equal parts, each of which has equally many samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    /// Where the first part begins.
    at: u64,
    /// How many bytes a part has, and how many samples of each channel.
    size: u32,
    samples: u32,
    /// How many parts make a packet, and how many there are.
    group: u32,
    parts: u64,
    /// How many samples there are. The last part can hold some that do not count.
    total: u64,
}

impl Grid {
    /// The packet with a number.
    fn sample(&self, number: u64) -> Option<Sample> {
        let first = number.checked_mul(self.group.into())?;
        let left = self.parts.checked_sub(first).filter(|&left| left > 0)?;
        let parts = u32::try_from(left).unwrap_or(u32::MAX).min(self.group);
        let time = first.checked_mul(self.samples.into())?;
        let duration = u64::from(parts) * u64::from(self.samples);
        Some(Sample {
            offset: self.at + first * u64::from(self.size),
            size: parts * self.size,
            time: time.try_into().ok()?,
            duration: duration.min(self.total.saturating_sub(time)),
            key: true,
            more: false,
        })
    }

    /// The number of the packet that has a sample.
    fn number(&self, sample: u64) -> u64 {
        sample / (u64::from(self.group) * u64::from(self.samples))
    }
}

enum Sound {
    Grid(Grid),
    Frames(Row),
}

/// A position in the sound.
pub(super) enum Cursor {
    /// The number of the next packet.
    Grid(u64),
    Frames(Box<Walk>),
}

impl Cursor {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Self::Frames(walk) = self {
            walk.provide(bytes);
        }
    }
}

/// A file as far as reading its samples takes.
pub(super) struct Wave {
    family: Family,
    /// The length of the file.
    size: u64,
    sound: Sound,
}

impl Wave {
    /// The short name of the format, as FFmpeg spells it.
    pub fn name(&self) -> &'static str {
        match self.family {
            Family::Wav { .. } => "wav",
            Family::Aiff { .. } => "aiff",
        }
    }

    /// See [`File::seek`](super::File::seek).
    pub fn cursor(&self, track: &Track, seconds: f64) -> Cursor {
        // Whatever comes before the start is the start.
        let goal = ((seconds - SETTLE) * f64::from(track.scale)) as u64;
        match &self.sound {
            Sound::Grid(grid) => Cursor::Grid(grid.number(goal)),
            Sound::Frames(row) => Cursor::Frames(Box::new(row.walk(goal, self.size))),
        }
    }

    /// The next sample of the only track.
    pub fn next(&self, cursor: &mut Cursor) -> Step<Option<Sample>> {
        match (&self.sound, cursor) {
            (Sound::Grid(grid), Cursor::Grid(number)) => {
                let sample = grid.sample(*number);
                *number += u64::from(sample.is_some());
                Step::Done(sample)
            }
            (Sound::Frames(row), Cursor::Frames(walk)) => row.next(walk),
            // A cursor of another file.
            _ => Step::Done(None),
        }
    }
}
