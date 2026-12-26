//! What made-up streams of every kind need: numbers that look random, and somebody who
//! writes down the answers that a decoder gets.

use crate::{Error, bits::Source};

/// The same numbers in every run on every machine.
#[derive(Clone)]
pub(crate) struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        let mut random = Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491_4f6c_dd1d);
        // The first ones of neighbors are alike.
        (0..8).for_each(|_| _ = random.any());
        random
    }

    pub fn any(&mut self) -> u32 {
        self.0 = self.0.max(1);
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }

    /// A number below a limit, or zero.
    pub fn below(&mut self, limit: u32) -> u32 {
        self.any() % limit.max(1)
    }

    /// True once in so many times.
    pub fn once_in(&mut self, times: u32) -> bool {
        self.below(times) == 0
    }

    pub fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len() as u32) as usize]
    }

    /// A number with a sign and so many bits.
    pub fn signed(&mut self, bits: u32) -> i64 {
        let all = u64::from(self.any()) << 32 | u64::from(self.any());
        if bits == 0 {
            0
        } else {
            all.cast_signed() >> (64 - bits)
        }
    }

    /// Some sound with so many bits: silence, noise, tones, and jumps from one end to the
    /// other.
    pub fn sound(&mut self, len: usize, bits: u32) -> Vec<i64> {
        let most = (1_i64 << (bits - 1)) - 1;
        let quiet = self.below(bits + 1);
        let level = self.signed(bits);
        let step = f64::from(self.below(3000)) / 1000.;
        match self.below(10) {
            0 => vec![0; len],
            1 => vec![level; len],
            2 => (0..len).map(|_| self.signed(bits)).collect(),
            3 => (0..len)
                .map(|_| if self.once_in(2) { most } else { -most - 1 })
                .collect(),
            4 | 5 => (0..len).map(|_| self.signed(quiet)).collect(),
            _ => {
                let tone = |at: usize| (at as f64 * step).sin() * level as f64;
                let noisy = |at| (tone(at) as i64 + self.signed(quiet)).clamp(-most - 1, most);
                (0..len).map(noisy).collect()
            }
        }
    }
}

/// Answers the questions of a decoder with random values, and writes them down.
#[derive(Clone)]
pub(crate) struct Answers {
    pub random: Random,
    bytes: Vec<u8>,
    /// How many bits there are.
    len: usize,
}

impl Answers {
    pub fn new(random: Random) -> Self {
        Self {
            random,
            bytes: Vec::new(),
            len: 0,
        }
    }

    pub fn write(&mut self, count: u32, value: u64) {
        for bit in (0..count).rev() {
            if self.len.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if value >> bit & 1 == 1 {
                self.bytes[self.len / 8] |= 0x80 >> (self.len % 8);
            }
            self.len += 1;
        }
    }

    /// Everything so far, with zeros up to a whole byte.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Go on with the next byte.
    pub fn align(&mut self) {
        self.len = 8 * self.bytes.len();
    }
}

impl Source for Answers {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        let most = (1_u32 << count) - 1;
        let guess = (0..20)
            .map(|_| self.random.any() & most)
            .find(|value| test(*value));
        // A value that is hard to guess is one of a few.
        let value = guess.or_else(|| (0..=most).find(|value| test(*value)));
        let value = value.ok_or(Error::Damaged)?;
        self.write(count, value.into());
        Ok(value)
    }

    fn skip(&mut self, count: usize) -> Result<(), Error> {
        for _ in 0..count {
            self.take(1)?;
        }
        Ok(())
    }

    fn is_strict(&self) -> bool {
        true
    }
}

/// A made-up stream, with all that another decoder has to know about it.
#[derive(Clone, Debug)]
pub struct Stream {
    /// Samples per second.
    pub rate: u32,
    /// How many channels there are.
    pub channels: u32,
    /// How many bits a sample has.
    pub depth: u32,
    /// The most samples of a channel that a packet has.
    pub most: u32,
    /// What a decoder gets before the first packet.
    pub config: Vec<u8>,
    /// The packets, and how many samples of each channel they have.
    pub packets: Vec<(Vec<u8>, u32)>,
}
