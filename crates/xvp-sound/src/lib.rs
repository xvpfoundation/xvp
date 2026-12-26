//! Decoders for sound that a platform may not decode by itself.
//!
//! They are written from the published standards and hold no code of another
//! decoder. Every one takes a packet as a file or a stream stores it and returns
//! samples of which 1 is the loudest that fits, one list per channel.

pub mod ac3;
pub mod adpcm;
pub mod alac;
mod bits;
mod checksum;
pub mod flac;
#[cfg(any(test, feature = "lab"))]
mod made;
pub mod mpeg;
mod places;
mod transform;

use std::fmt;

/// Where a channel plays. The order and the numbers are the ones of WAV files and
/// other players.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// In front, to the left.
    Left = 0,
    /// In front, to the right.
    Right = 1,
    /// In front, in the middle.
    Center = 2,
    /// Low sounds, for a subwoofer.
    Low = 3,
    /// Behind, to the left.
    BackLeft = 4,
    /// Behind, to the right.
    BackRight = 5,
    /// In front, between the left and the middle.
    LeftOfCenter = 6,
    /// In front, between the right and the middle.
    RightOfCenter = 7,
    /// Behind, in the middle.
    BackCenter = 8,
    /// At the left side.
    SideLeft = 9,
    /// At the right side.
    SideRight = 10,
    /// Right above.
    TopCenter = 11,
    /// Above, in front, to the left.
    TopFrontLeft = 12,
    /// Above, in front, in the middle.
    TopFrontCenter = 13,
    /// Above, in front, to the right.
    TopFrontRight = 14,
    /// Above, behind, to the left.
    TopBackLeft = 15,
    /// Above, behind, in the middle.
    TopBackCenter = 16,
    /// Above, behind, to the right.
    TopBackRight = 17,
    /// In front, beyond the left.
    WideLeft = 31,
    /// In front, beyond the right.
    WideRight = 32,
    /// Around, sent straight to the left.
    DirectLeft = 33,
    /// Around, sent straight to the right.
    DirectRight = 34,
    /// Low sounds, for a second subwoofer.
    SecondLow = 35,
    /// Above, at the left side.
    TopSideLeft = 36,
    /// Above, at the right side.
    TopSideRight = 37,
}

/// The sound of one packet. All channels have the same length.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    /// Samples per second.
    pub rate: u32,
    /// The channels in the order of their places.
    pub channels: Vec<(Place, Vec<f32>)>,
}

impl Sound {
    /// How many samples each channel has.
    pub fn len(&self) -> usize {
        self.channels
            .iter()
            .map(|(_, samples)| samples.len())
            .max()
            .unwrap_or(0)
    }

    /// Whether there is nothing to hear.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The places of all channels, as one bit each.
    pub fn places(&self) -> u64 {
        let bits = self.channels.iter().map(|(place, _)| 1 << *place as u64);
        bits.sum()
    }

    /// Set the samples of a place from `start` on. A place that is new has been
    /// silent until then.
    fn place(&mut self, place: Place, start: usize, samples: &[f32]) {
        let at = match self
            .channels
            .binary_search_by_key(&place, |(place, _)| *place)
        {
            Ok(at) => at,
            Err(at) => {
                self.channels.insert(at, (place, Vec::new()));
                at
            }
        };
        let channel = &mut self.channels[at].1;
        channel.resize(start, 0.);
        channel.extend_from_slice(samples);
    }

    fn even_out(&mut self) {
        let len = self.len();
        for (_, samples) in &mut self.channels {
            samples.resize(len, 0.);
        }
    }
}

/// Why a packet gives no sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It ends early or contradicts itself. The next one may be fine.
    Damaged,
    /// It uses something that this decoder does not know.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Damaged => "the packet is damaged",
            Self::Unsupported => "the packet uses an unknown feature",
        })
    }
}

impl std::error::Error for Error {}
