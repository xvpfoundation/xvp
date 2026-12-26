//! The code for differences: small ones are short, and it learns what small means.

use super::{
    cookie::Info,
    element::{Element, Guess},
};
use crate::{
    Error,
    bits::{Bits, Source},
};

/// So many ones in a row say that a number follows as it is.
const PLAIN: u32 = 9;

/// The numbers of a packet that a test has to choose with care, so that they lead to the
/// samples that it wants.
pub(super) trait Codes: Source {
    /// What comes next in the packet.
    fn element(&mut self) -> Result<u32, Error> {
        self.take(3)
    }

    /// Go on with the next whole byte.
    fn align(&mut self) -> Result<(), Error>;

    /// From here on, everything is about the samples of this element.
    fn begin(&mut self, _: &Element, _: &Info, _channels: usize) -> Result<(), Error> {
        Ok(())
    }

    /// A sample as it is.
    fn sample(&mut self, bits: u32) -> Result<i32, Error>;

    /// How two channels are mixed: how many bits a product loses, and the weight.
    fn mix(&mut self) -> Result<(u32, i32), Error> {
        Ok((self.valid(8, |shift| shift < 32)?, self.signed(8)?))
    }

    fn guess(&mut self) -> Result<Guess, Error>;

    /// The low bits of the next sample that are kept apart.
    fn low(&mut self, bits: u32) -> Result<u16, Error> {
        Ok(self.take(bits)? as u16)
    }

    /// What follows is how the samples of a channel differ from this guess.
    fn aim(&mut self, _channel: usize, _: &Guess, _depth: u32) -> Result<(), Error> {
        Ok(())
    }

    /// A number in the code: how many times it holds `scale`, and what is left with `low`
    /// bits. One that is large comes with all of its `bits`.
    fn code(&mut self, low: u32, scale: u32, bits: u32) -> Result<u32, Error>;

    /// How many zeros come next, in the same code.
    fn zeros(&mut self, low: u32, scale: u32) -> Result<u32, Error> {
        self.code(low, scale, 16)
    }
}

impl Codes for Bits<'_> {
    fn align(&mut self) -> Result<(), Error> {
        self.pass(self.left());
        self.check()
    }

    #[inline(always)]
    fn sample(&mut self, bits: u32) -> Result<i32, Error> {
        Ok(self.long(bits)? as i32)
    }

    fn guess(&mut self) -> Result<Guess, Error> {
        Guess::read(self)
    }

    #[inline(always)]
    fn code(&mut self, low: u32, scale: u32, bits: u32) -> Result<u32, Error> {
        let word = self.peek();
        let ones = word.leading_ones();
        if ones >= PLAIN {
            self.pass(PLAIN + bits);
            return Ok((word << PLAIN >> (64 - bits)) as u32);
        }
        let high = ones * scale;
        if low == 1 {
            self.pass(ones + 1);
            return Ok(high);
        }
        // Zero is one bit shorter than the others, and one is not used.
        let rest = (word << ones << 1 >> (64 - low)) as u32;
        self.pass(ones + low + u32::from(rest > 1));
        Ok(high + rest.saturating_sub(1))
    }
}

/// Read how each sample of a channel differs from its guess. `factor` changes how fast the
/// code learns, in quarters.
pub(super) fn differences(
    bits: &mut impl Codes,
    info: &Info,
    factor: u32,
    depth: u32,
    out: &mut [i32],
) -> Result<(), Error> {
    let speed = info.speed * factor / 4;
    // The usual size of a difference, times 512.
    let mut mean = info.mean;
    // One if the next difference cannot be zero, because zeros were counted before it.
    let mut more = 0;
    let len = out.len();
    let mut at = 0;
    while let Some(next) = out.get_mut(at) {
        let low = ((mean >> 9) + 3).ilog2().min(info.limit);
        let code = bits.code(low, (1 << low) - 1, depth)?;
        let value = code.wrapping_add(more);
        // Small numbers of both signs are small numbers without one: 0, -1, 1, -2 and so on.
        *next = (value >> 1) as i32 ^ -((value & 1) as i32);
        at += 1;
        more = 0;
        let learnt = value.wrapping_mul(speed).wrapping_add(mean);
        mean = learnt.wrapping_sub(mean.wrapping_mul(speed) >> 9);
        if code > 0xffff {
            mean = 0xffff;
        }
        if mean < 128 && at < len {
            // It is so quiet that the zeros in a row are counted.
            let low = mean.leading_zeros() - 24 + ((mean + 16) >> 6);
            let scale = ((1 << low) - 1) & ((1_u64 << info.limit.min(32)) - 1) as u32;
            let count = bits.zeros(low, scale)?;
            let zeros = out.get_mut(at..at + count as usize);
            zeros.ok_or(Error::Damaged)?.fill(0);
            at += count as usize;
            // Something else follows, unless the count could not go on.
            more = u32::from(count < 0xffff);
            mean = 0;
        }
    }
    // Whether the data had all of that.
    bits.skip(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::{Answers, Random};

    #[test]
    fn a_number_that_is_too_large_says_little_about_the_next_one() {
        let info = Info {
            samples: 5,
            depth: 20,
            speed: 40,
            mean: 10,
            limit: 14,
            channels: 1,
            rate: 1,
        };
        let mut bits = Answers::new(Random::new(0));
        // Zero, and no more zeros behind it. So the next number counts from one.
        bits.write(1, 0);
        bits.write(4, 0);
        // The largest one that is not too large, although it makes more with that one.
        bits.write(PLAIN, u64::MAX);
        bits.write(20, 0xffff);
        // Five, with the twelve low bits that such a number asks for.
        bits.write(1 + 12, 5 + 1);
        // One more is too large. It asks for no more than seven low bits. Then nine.
        bits.write(PLAIN, u64::MAX);
        bits.write(20, 0x1_0000);
        bits.write(1 + 7, 9 + 1);
        let mut out = [7; 5];
        let result = differences(&mut Bits::new(bits.bytes()), &info, 4, 20, &mut out);
        assert_eq!((result, out), (Ok(()), [0, 0x8000, -3, 0x8000, -5]));
    }
}
