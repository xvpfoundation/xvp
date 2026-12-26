//! Made-up streams that use every part of the format.
//!
//! The decoder itself writes them: it reads from a source that answers every
//! question with a random value the decoder accepts, and that writes the answers
//! down. Another decoder must then hear the same.

use super::{
    block::Frame,
    header::{Header, Kind},
    values::Noise,
};
use crate::{Error, bits::Source, checksum::long};

/// What all frames of a stream have in common.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub enhanced: bool,
    /// The place of the sample rate: 48, 44.1 or 32 kHz.
    pub rate: usize,
    /// Which channels there are: Table 4.3.
    pub mode: usize,
    pub low: bool,
    /// Whether every decoder must get the same samples. There is then no noise, and
    /// no part that decoders often leave out.
    pub exact: bool,
    /// Where the channels of an extra part belong, one bit per place, if there is one:
    /// Table E.1.4.
    pub extra: Option<u32>,
}

/// Write a stream. The same number always gives the same one.
pub fn stream(shape: Shape, frames: usize, seed: u64) -> Vec<u8> {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut out = Vec::new();
    // All frames have as many blocks as the first one, and are of its kind.
    let mut same = None;
    let mut next = |kind, first, same| {
        let tries = std::iter::repeat_with(|| frame(shape, kind, first, same, &mut random));
        tries.filter_map(Result::ok).next().unwrap()
    };
    for at in 0..frames {
        let (bytes, header) = next(Kind::Whole, at == 0, same);
        out.extend(bytes);
        same = Some((header.blocks, header.enhanced));
        if shape.extra.is_some() {
            out.extend(next(Kind::Extra, at == 0, same).0);
        }
    }
    out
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
#[derive(Clone)]
struct Answers {
    random: u64,
    exact: bool,
    /// Where the channels of an extra part belong.
    places: Option<u32>,
    bits: Vec<bool>,
}

impl Answers {
    fn write(&mut self, count: u32, value: u32) {
        self.bits
            .extend((0..count).rev().map(|at| value >> at & 1 == 1));
    }
}

impl Source for Answers {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        let mut random = Random(self.random);
        let most = (1_u32 << count) - 1;
        let guess = std::iter::repeat_with(|| random.next() & most)
            .take(40)
            .find(|&v| test(v));
        self.random = random.0;
        // A value that is hard to guess is one of a few.
        let value = guess.or_else(|| (0..=most).find(|&value| test(value)));
        let value = value.ok_or(Error::Damaged)?;
        self.write(count, value);
        Ok(value)
    }

    fn noise(&mut self, count: u32) -> Result<u32, Error> {
        // The five bits say how clean the copied frequencies are.
        let wanted = if count == 1 { 0 } else { 31 };
        let exact = self.exact;
        self.valid(count, |value| !exact || value == wanted)
    }

    fn is_strict(&self) -> bool {
        true
    }

    fn optional(&mut self, count: u32) -> Result<Option<u32>, Error> {
        // Nothing but the places of extra channels has this many bits. A guess would
        // hardly ever fit.
        if count == 16
            && let Some(places) = self.places
        {
            self.write(1, 1);
            self.write(count, places);
            return Ok(Some(places));
        }
        self.flag()?.then(|| self.take(count)).transpose()
    }

    fn skip(&mut self, count: usize) -> Result<(), Error> {
        for _ in 0..count {
            self.take(1)?;
        }
        Ok(())
    }
}

/// Try to write a frame. It fails if its values do not fit into its size.
fn frame(
    shape: Shape,
    kind: Kind,
    first: bool,
    same: Option<(usize, Option<bool>)>,
    random: &mut Random,
) -> Result<(Vec<u8>, Header), Error> {
    let answers = |random: &mut Random| Answers {
        random: u64::from(random.next()) << 32 | u64::from(random.next()) | 1,
        exact: shape.exact,
        places: shape.extra.filter(|_| kind == Kind::Extra),
        bits: Vec::new(),
    };
    let (header, answers) = loop {
        let mut answers = answers(random);
        if let Ok(header) = Header::read(&mut answers, shape.enhanced)
            && (header.rate, header.kind, header.number) == (shape.rate, kind, 0)
            && (kind == Kind::Extra || (header.mode, header.low) == (shape.mode, shape.low))
            && header.places().is_ok()
            && same.is_none_or(|(blocks, enhanced)| {
                let whole = kind == Kind::Extra || header.enhanced == enhanced;
                header.blocks == blocks && whole
            })
            && 8 * header.size > answers.bits.len() + 600 * header.blocks
        {
            break (header, answers);
        }
    };
    let plan = (0..200).find_map(|_| {
        let mut next = answers.clone();
        next.random = u64::from(random.next()) << 32 | u64::from(random.next()) | 1;
        let frame = Frame::new(&header, &mut next).ok()?;
        (!shape.exact || frame.can_be_exact()).then_some((frame, next))
    });
    let (mut frame, mut answers) = plan.ok_or(Error::Damaged)?;
    let size = 8 * header.size;
    let start = answers.bits.len();
    for block in 0..header.blocks {
        // The end needs 18 bits.
        let most = start + (size - 18).saturating_sub(start) * (block + 1) / header.blocks;
        let next = (0..200).find_map(|_| {
            let mut frame = frame.clone();
            let mut next = answers.clone();
            next.random = u64::from(random.next()) << 32 | u64::from(random.next()) | 1;
            frame.read_block(&mut next, block, &mut Noise::new()).ok()?;
            let fits = next.bits.len() <= most && (!shape.exact || frame.is_exact());
            // When channels first differ in this, FFmpeg gives what is left of one to
            // another. At the start of the sound that is nothing.
            let splits = || frame.channels.iter().map(|channel| channel.split);
            let settled = !(first && block == 0 && shape.exact)
                || splits().count() < 2
                || splits().any(|split| split) && splits().any(|split| !split);
            (fits && settled).then_some((frame, next))
        });
        (frame, answers) = next.ok_or(Error::Damaged)?;
    }
    answers.bits.resize(size - 16, false);
    let mut bytes: Vec<u8> = answers
        .bits
        .chunks(8)
        .map(|bits| bits.iter().fold(0, |byte, &bit| byte << 1 | u8::from(bit)))
        .collect();
    if !shape.enhanced {
        // AC-3 has a second checksum near the start, over the first five eighths. Each
        // bit of its word changes the outcome in its own way, so they can be found one
        // by one.
        let words = header.size / 2;
        let end = 2 * (words / 2 + words / 8);
        bytes[2..4].fill(0);
        let outcome = long(&bytes[2..end]);
        bytes[2..4].copy_from_slice(&word_for(outcome, end - 2).to_be_bytes());
    }
    bytes.extend(long(&bytes[2..]).to_be_bytes());
    Ok((bytes, header))
}

/// The first word of `len` bytes whose checksum is this, if all others are zero.
fn word_for(mut outcome: u16, len: usize) -> u16 {
    let mut data = vec![0; len];
    let mut effects: Vec<(u16, u16)> = (0..16)
        .map(|bit| {
            data[..2].copy_from_slice(&(1_u16 << bit).to_be_bytes());
            (long(&data), 1 << bit)
        })
        .collect();
    let mut word = 0;
    for place in 0..16 {
        let Some(at) = effects
            .iter()
            .position(|(effect, _)| effect >> place & 1 == 1)
        else {
            continue;
        };
        let (effect, bits) = effects.swap_remove(at);
        for other in &mut effects {
            if other.0 >> place & 1 == 1 {
                *other = (other.0 ^ effect, other.1 ^ bits);
            }
        }
        if outcome >> place & 1 == 1 {
            outcome ^= effect;
            word ^= bits;
        }
    }
    word
}
