//! Looking ahead, for numbers and codes that are longer than what a header has.

use super::Bits;
use crate::Error;

/// So many of the next bits are always there to see.
pub(crate) const AHEAD: u32 = 57;

impl Bits<'_> {
    /// How many bytes have been read. One that was only begun counts as well.
    pub fn bytes(&self) -> usize {
        self.at.div_ceil(8)
    }

    /// How many bits are left of a byte that was begun.
    pub fn left(&self) -> u32 {
        (8 * self.bytes() - self.at) as u32
    }

    /// The next bits, the first one in the highest place. There are at least [`AHEAD`] of
    /// them, and zeros follow the last one of the data.
    #[inline(always)]
    pub fn peek(&self) -> u64 {
        let rest = self.data.get(self.at / 8..).unwrap_or_default();
        let word = match rest.first_chunk() {
            Some(eight) => u64::from_be_bytes(*eight),
            None => last(rest),
        };
        word << (self.at % 8)
    }

    /// Go past bits that were seen already, and maybe past the end of the data. Only zeros
    /// are there, so a loop can wait with [`Self::check`] until it is through.
    #[inline(always)]
    pub fn pass(&mut self, count: u32) {
        self.at += count as usize;
    }

    /// Whether the data had all the bits that were read.
    pub fn check(&self) -> Result<(), Error> {
        if self.at > 8 * self.data.len() {
            return Err(Error::Damaged);
        }
        Ok(())
    }

    /// A number with a sign and up to 33 bits.
    #[inline(always)]
    pub fn long(&mut self, count: u32) -> Result<i64, Error> {
        debug_assert!((1..=33).contains(&count), "no sample has {count} bits");
        let value = self.peek().cast_signed() >> (64 - count);
        self.pass(count);
        self.check()?;
        Ok(value)
    }
}

/// The word that begins with fewer than eight bytes.
#[cold]
fn last(rest: &[u8]) -> u64 {
    let add = |word: u64, byte: &u8| word >> 8 | u64::from(*byte) << 56;
    rest.iter().rev().fold(0, add)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::Source;

    #[test]
    fn the_next_bits_are_there_to_see_and_zeros_behind_them() {
        let data: Vec<u8> = (1..=12).map(|byte| byte * 17).collect();
        let bit =
            |at: usize| u64::from(data.get(at / 8).map_or(0, |byte| byte >> (7 - at % 8) & 1));
        let mut bits = Bits::new(&data);
        for at in 0..8 * data.len() {
            let wanted = (at..at + AHEAD as usize).fold(0, |word, at| word << 1 | bit(at));
            assert_eq!(bits.peek() >> (64 - AHEAD), wanted, "{at}");
            assert_eq!(bits.bytes(), at.div_ceil(8));
            bits.pass(1);
            assert_eq!(bits.check(), Ok(()));
        }
        assert_eq!(bits.peek(), 0);
        bits.pass(1);
        assert_eq!(bits.check(), Err(Error::Damaged));
        assert_eq!(bits.peek(), 0);
    }

    #[test]
    fn a_long_number_has_a_sign() {
        let mut bits = Bits::new(&[0b1010_0000, 0, 0, 0, 0b0101_1111, 0xff, 0xff, 0xff]);
        assert_eq!(bits.take(1), Ok(1));
        assert_eq!(bits.long(32), Ok(1 << 30));
        assert_eq!(bits.long(1), Ok(-1));
        // Three bits are missing.
        assert_eq!(bits.long(33), Err(Error::Damaged));
        let mut bits = Bits::new(&[0x80, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff]);
        assert_eq!(bits.long(33), Ok(-1 << 32));
        // Two bits are missing.
        assert_eq!(bits.long(33), Err(Error::Damaged));
        assert_eq!(
            Bits::new(&[0x7f, 0xff, 0xff, 0xff, 0xff]).long(33),
            Ok((1 << 32) - 1)
        );
    }
}
