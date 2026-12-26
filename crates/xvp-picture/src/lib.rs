//! Decoders for pictures that a platform may not decode by itself.
//!
//! They are written from the published standards and hold no code of another
//! decoder. Each takes the packets of a track in their stored order and returns
//! pictures in the order in which to show them.

mod bits;
mod block;
pub mod jpeg;
pub mod mpeg2;
pub mod mpeg4;
mod rows;
mod transform;

use std::fmt;

/// One picture with its colors at half the size in both directions, as I420 stores it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    /// The part to show.
    pub width: usize,
    /// The part to show.
    pub height: usize,
    /// Brightness and two colors.
    pub planes: [Plane; 3],
}

/// One component of a picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plane {
    /// Samples from one line to the next. There can be more than the picture shows.
    pub stride: usize,
    /// The lines from top to bottom.
    pub samples: Vec<u8>,
}

impl Picture {
    /// A gray picture of a size, with room for whole blocks of 16 by 16.
    fn new(width: usize, height: usize) -> Self {
        let (stride, lines) = (width.next_multiple_of(16), height.next_multiple_of(16));
        let plane = |shrink: usize| Plane {
            stride: stride / shrink,
            samples: vec![128; stride / shrink * (lines / shrink)],
        };
        Self {
            width,
            height,
            planes: [plane(1), plane(2), plane(2)],
        }
    }

    /// The part to show, plane after plane without gaps.
    pub fn packed(&self) -> Vec<u8> {
        let (width, height) = (self.width, self.height);
        let mut out = Vec::with_capacity(width * height * 3 / 2 + width + height);
        for (i, plane) in self.planes.iter().enumerate() {
            let shrink = 1 + usize::from(i > 0);
            let lines = plane.samples.chunks_exact(plane.stride);
            for line in lines.take(height.div_ceil(shrink)) {
                out.extend_from_slice(&line[..width.div_ceil(shrink)]);
            }
        }
        out
    }
}

/// What a stream says about its colors, in the numbers of ITU-T H.273.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// Whether samples use all values of a byte, and not only those from 16 to 240.
    pub full: bool,
    /// Primaries, transfer and matrix, if the stream names them.
    pub names: Option<[u8; 3]>,
}

/// Why something cannot be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data breaks a rule of the format.
    Damaged,
    /// The data follows the format, but uses a part that no decoder here knows.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Damaged => "the pictures are damaged",
            Self::Unsupported => "the pictures use a part of the format that is not supported",
        })
    }
}

impl std::error::Error for Error {}
