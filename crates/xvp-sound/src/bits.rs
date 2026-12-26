//! Reading single bits, the first one in the highest place of a byte.

mod ahead;

use crate::Error;
pub(crate) use ahead::AHEAD;

/// Where a decoder gets its values from. Outside of tests this is a packet. A test
/// can also make up a stream: it answers with any value that the decoder accepts,
/// and writes it down.
pub(crate) trait Source {
    /// The next bits as a number, at most 16 of them, if it passes the test. A
    /// number that does not is a sign of damage.
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error>;

    fn skip(&mut self, count: usize) -> Result<(), Error>;

    /// Whether to refuse what a standard forbids even where the decoder can live with
    /// it. A made-up stream has to be correct.
    fn is_strict(&self) -> bool {
        false
    }

    fn take(&mut self, count: u32) -> Result<u32, Error> {
        self.valid(count, |_| true)
    }

    fn flag(&mut self) -> Result<bool, Error> {
        Ok(self.take(1)? == 1)
    }

    /// How much noise to add to a sound. A test can do without it, so that another
    /// decoder must get the same samples.
    fn noise(&mut self, count: u32) -> Result<u32, Error> {
        self.take(count)
    }

    /// A value that comes only if the bit in front of it is set.
    fn optional(&mut self, count: u32) -> Result<Option<u32>, Error> {
        self.flag()?.then(|| self.take(count)).transpose()
    }

    /// A number with a sign.
    fn signed(&mut self, count: u32) -> Result<i32, Error> {
        let free = 32 - count;
        Ok((self.take(count)? << free) as i32 >> free)
    }
}

pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }
}

impl Source for Bits<'_> {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        debug_assert!(count <= 16, "a value of a stream is never longer");
        let end = self.at + count as usize;
        if end > 8 * self.data.len() {
            return Err(Error::Damaged);
        }
        let rest = self.data.get(self.at / 8..).unwrap_or_default();
        let word = match rest.first_chunk() {
            Some(bytes) => u32::from_be_bytes(*bytes),
            None => {
                let byte = |i| u32::from(*rest.get(i).unwrap_or(&0));
                byte(0) << 24 | byte(1) << 16 | byte(2) << 8
            }
        };
        let value = (u64::from(word << (self.at % 8)) >> (32 - count)) as u32;
        self.at = end;
        if test(value) {
            Ok(value)
        } else {
            Err(Error::Damaged)
        }
    }

    fn skip(&mut self, count: usize) -> Result<(), Error> {
        self.at += count;
        if self.at > 8 * self.data.len() {
            return Err(Error::Damaged);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_come_in_order_and_end_with_the_data() {
        let mut bits = Bits::new(&[0b1010_0110, 0b1100_0001, 0xff, 0x00]);
        assert_eq!(bits.take(3), Ok(0b101));
        assert_eq!(bits.take(0), Ok(0));
        assert_eq!(bits.take(13), Ok(0b0_0110_1100_0001));
        assert_eq!(bits.optional(7), Ok(Some(0b111_1111)));
        assert_eq!(bits.optional(7), Ok(None));
        assert_eq!(bits.take(8), Err(Error::Damaged));
        assert_eq!(bits.take(7), Ok(0));
        assert_eq!(bits.flag(), Err(Error::Damaged));
        assert_eq!(Bits::new(&[0]).skip(9), Err(Error::Damaged));
    }

    #[test]
    fn a_value_reaches_into_the_last_of_three_bytes() {
        let mut bits = Bits::new(&[0x01, 0xff, 0x80]);
        assert_eq!(bits.take(7), Ok(0));
        assert_eq!(bits.take(10), Ok(0b11_1111_1111));
    }

    #[test]
    fn a_value_can_have_a_sign_or_a_limit() {
        let mut bits = Bits::new(&[0b1000_1111, 0b0111_0000]);
        assert_eq!(bits.signed(4), Ok(-8));
        assert_eq!(bits.signed(4), Ok(-1));
        assert_eq!(bits.signed(4), Ok(7));
        assert_eq!(Bits::new(&[0xff]).valid(3, |v| v < 7), Err(Error::Damaged));
        assert_eq!(Bits::new(&[0xdf]).valid(3, |v| v < 7), Ok(6));
    }
}
