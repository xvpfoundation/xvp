//! Made-up streams that use every part of the format.
//!
//! The decoder itself writes them: it reads from a source that answers every question with a
//! random value the decoder accepts, and that writes the answers down. Another decoder must
//! then hear the same.

use super::{checksum, frame::Frame, header::Header};
use crate::{Error, bits::Source};

/// What all frames of a stream have in common. FFmpeg reads one stream with one shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Layer I instead of layer II.
    pub simple: bool,
    /// Samples per second.
    pub rate: u32,
    /// One channel instead of two.
    pub mono: bool,
    /// Whether the frames keep their speed to themselves.
    pub free: bool,
}

const RATES: [u32; 9] = [
    48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8000,
];

impl Shape {
    /// How many there are.
    pub const COUNT: u64 = 72;

    /// All shapes, one after the other. Those of the first half say how long their frames are.
    pub fn new(number: u64) -> Self {
        Self {
            simple: number % 4 == 1,
            mono: number % 4 == 2,
            rate: RATES[(number / 4 % 9) as usize],
            free: number / 36 % 2 == 1,
        }
    }

    /// The name of the format, as FFmpeg spells it.
    pub fn codec(self) -> &'static str {
        if self.simple { "mp1" } else { "mp2" }
    }

    fn fits(self, header: &Header) -> bool {
        let free = header.speed.is_none();
        let own = (self.simple, self.rate, self.mono, self.free);
        own == (header.simple, header.rate, header.mono, free)
    }
}

/// Write a stream, frame by frame. The same number always gives the same one.
pub fn stream(shape: Shape, frames: usize, seed: u64) -> Vec<Vec<u8>> {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    // Frames without a speed have one all the same, and it does not change.
    let free = 30 + random.next() as usize % 400;
    let frames = (0..frames).map(|_| {
        let tries = std::iter::repeat_with(|| frame(shape, free, &mut random));
        tries.filter_map(Result::ok).next().unwrap()
    });
    frames.collect()
}

pub(super) struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }
}

/// Answers with random values and keeps them.
struct Answers<'a> {
    random: &'a mut Random,
    /// How many of four answers are the smallest one there is. A frame has few bits, and the
    /// lowest bands would take them all.
    small: u32,
    bits: Vec<bool>,
}

impl Answers<'_> {
    fn write(&mut self, count: u32, value: u32) {
        let bits = (0..count).rev().map(|at| value >> at & 1 == 1);
        self.bits.extend(bits);
    }
}

impl Source for Answers<'_> {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        let most = (1_u32 << count) - 1;
        let small = self.random.next() % 4 < self.small && test(0);
        let guesses = std::iter::repeat_with(|| self.random.next() & most);
        let guess = guesses.take(40).find(|&value| test(value));
        let value = if small { Some(0) } else { guess };
        // A value that is hard to guess is one of a few.
        let value = value.or_else(|| (0..=most).find(|&value| test(value)));
        let value = value.ok_or(Error::Damaged)?;
        self.write(count, value);
        Ok(value)
    }

    fn is_strict(&self) -> bool {
        true
    }

    fn skip(&mut self, count: usize) -> Result<(), Error> {
        for _ in 0..count {
            self.take(1)?;
        }
        Ok(())
    }
}

/// Try to write a frame. It fails if it is of another shape, or too small.
fn frame(shape: Shape, free: usize, random: &mut Random) -> Result<Vec<u8>, Error> {
    let mut answers = Answers {
        random,
        small: 0,
        bits: Vec::new(),
    };
    let header = Header::read(&mut answers)?;
    if !shape.fits(&header) {
        return Err(Error::Unsupported);
    }
    if header.has_checksum {
        // It comes in the end.
        answers.write(16, 0);
    }
    answers.small = answers.random.next() % 4;
    let unit = if shape.simple { 4 } else { 1 };
    let size = header.size();
    let size = size.unwrap_or(unit * (free + usize::from(header.padded)));
    let room = 8 * size - answers.bits.len();
    let frame = Frame::read(&header, &mut answers, room)?;
    frame.values(&mut answers, &mut [[[[0.; 12]; 32]; 3]; 2])?;
    // Others can hide something in the rest, and no decoder minds.
    answers.small = 0;
    answers.skip(8 * size - answers.bits.len())?;
    let bytes = answers.bits.chunks(8);
    let bytes = bytes.map(|bits| bits.iter().fold(0, |byte, &bit| byte << 1 | u8::from(bit)));
    let mut bytes: Vec<u8> = bytes.collect();
    if header.has_checksum {
        let checksum = checksum(&bytes, frame.protected);
        bytes[4..6].copy_from_slice(&checksum.to_be_bytes());
    }
    Ok(bytes)
}
