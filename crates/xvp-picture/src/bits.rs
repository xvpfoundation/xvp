//! Reading single bits and codes of variable length.

use crate::Error;

/// The units of a packet of MPEG video: a number that says what each is, and its data.
pub(crate) fn units(data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    // Where two zeros and a one begin. Every third byte is enough to find them.
    let next = |from: usize| {
        let mut at = from + 2;
        loop {
            match data.get(at)? {
                0 => at += 1,
                1 if data[at - 2..at] == [0, 0] => return (at + 1 < data.len()).then_some(at - 2),
                _ => at += 3,
            }
        }
    };
    let mut at = next(0);
    std::iter::from_fn(move || {
        let start = at?;
        at = next(start + 4);
        Some((data[start + 3], &data[start + 4..at.unwrap_or(data.len())]))
    })
}

/// Where a decoder gets its values from. Outside of tests this is a packet. A test
/// can also make up a stream: it answers with any value that the decoder accepts,
/// and writes it down.
pub(crate) trait Source {
    /// The next bits as a number, at most 16 of them, if it passes the test. A
    /// number that does not is a sign of damage.
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error>;

    /// What the next code stands for, if it passes the test.
    fn symbol<T: Copy>(&mut self, codes: &Codes<T>, test: impl Fn(T) -> bool) -> Result<T, Error>;

    /// The same with the bit after the code.
    fn symbol_and_flag<T: Copy>(
        &mut self,
        codes: &Codes<T>,
        test: impl Fn(T) -> bool,
    ) -> Result<(T, bool), Error> {
        Ok((self.symbol(codes, test)?, self.flag()?))
    }

    /// Whether a marker follows: filling up to a whole byte, so many zeros, and a one.
    /// Goes past it.
    fn marker(&mut self, zeros: u32) -> bool;

    /// Something begins that can only be read as a whole.
    fn begin(&mut self) {}

    /// Whether to try again what began last, because it went wrong.
    fn again(&mut self) -> bool {
        false
    }

    /// Whether every value has to be the only right one, even where a decoder can live
    /// with others. A made-up stream has to be correct.
    fn is_strict(&self) -> bool {
        false
    }

    /// Whether to leave out what FFmpeg reads in a way of its own. Only a made-up stream has
    /// that choice.
    fn is_plain(&self) -> bool {
        false
    }

    /// Go to the next marker after damage, and past it. False if there is none.
    fn recover(&mut self, _zeros: u32) -> bool {
        false
    }

    fn take(&mut self, count: u32) -> Result<u32, Error> {
        self.valid(count, |_| true)
    }

    fn flag(&mut self) -> Result<bool, Error> {
        Ok(self.take(1)? == 1)
    }

    /// A bit that is always set, so that no part of the stream looks like a marker.
    fn one(&mut self) -> Result<(), Error> {
        self.valid(1, |bit| bit == 1).map(drop)
    }
}

/// A set of codes, none of which is the beginning of another.
pub(crate) struct Codes<T> {
    longest: u32,
    /// What each value of the next bits begins with: the length of the code, or zero,
    /// and what it stands for.
    table: Vec<(u8, T)>,
    #[cfg(any(test, feature = "lab"))]
    pub list: Vec<(u32, u32, T)>,
}

impl<T: Copy> Codes<T> {
    /// Codes with their length in bits and what each stands for.
    pub fn new(list: &[(u32, u32, T)]) -> Self {
        let longest = list.iter().map(|code| code.1).max().unwrap_or(0);
        let mut table = vec![(0, list[0].2); 1 << longest];
        for &(code, length, value) in list {
            let free = longest - length;
            let from = (code << free) as usize;
            for entry in &mut table[from..from + (1 << free)] {
                debug_assert!(entry.0 == 0, "two codes begin with {code:b}");
                *entry = (length as u8, value);
            }
        }
        Self {
            longest,
            table,
            #[cfg(any(test, feature = "lab"))]
            list: list.to_vec(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    // The next 25 bits or more, in the highest places. Zeros follow the data.
    fn peek(&self) -> u32 {
        let from = self.at / 8;
        let word = match self.data.get(from..).and_then(|data| data.first_chunk()) {
            Some(bytes) => u32::from_be_bytes(*bytes),
            None => {
                let byte = |i| u32::from(*self.data.get(from + i).unwrap_or(&0));
                byte(0) << 24 | byte(1) << 16 | byte(2) << 8
            }
        };
        word << (self.at % 8)
    }

    fn advance(&mut self, count: u32) -> Result<(), Error> {
        self.at += count as usize;
        if self.at > 8 * self.data.len() {
            return Err(Error::Damaged);
        }
        Ok(())
    }

    /// The next 57 bits or more, in the highest places, which is enough for several values.
    /// Zeros follow the data.
    #[inline(always)]
    pub fn ahead(&self) -> u64 {
        let from = self.at / 8;
        let bytes = self.data.get(from..from + 8);
        let word = match bytes.and_then(|bytes| bytes.first_chunk()) {
            Some(bytes) => u64::from_be_bytes(*bytes),
            None => last(self.data.get(from..).unwrap_or_default()),
        };
        word << (self.at % 8)
    }

    /// Go past some bits, which may be more than there are.
    #[inline(always)]
    pub fn skip(&mut self, count: u32) {
        self.at += count as usize;
    }

    /// How many zeros begin at a bit, up to a limit.
    fn zeros(&self, at: usize, limit: u32) -> u32 {
        let bit = |i: usize| self.data.get(i / 8).map(|byte| byte >> (7 - i % 8) & 1);
        (0..limit)
            .find(|&i| bit(at + i as usize) != Some(0))
            .unwrap_or(limit)
    }
}

/// Fewer than eight bytes in the highest places of a number.
#[cold]
#[inline(never)]
fn last(rest: &[u8]) -> u64 {
    let places = (0..8).rev().map(|place| 8 * place);
    let bytes = rest.iter().zip(places);
    bytes.fold(0, |word, (byte, place)| word | u64::from(*byte) << place)
}

impl Source for Bits<'_> {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        debug_assert!(count <= 16, "a value of a stream is never longer");
        let value = (u64::from(self.peek()) >> (32 - count)) as u32;
        self.advance(count)?;
        if test(value) {
            Ok(value)
        } else {
            Err(Error::Damaged)
        }
    }

    fn symbol<T: Copy>(&mut self, codes: &Codes<T>, test: impl Fn(T) -> bool) -> Result<T, Error> {
        let (length, value) = codes.table[(self.peek() >> (32 - codes.longest)) as usize];
        self.advance(length.into())?;
        if length > 0 && test(value) {
            Ok(value)
        } else {
            Err(Error::Damaged)
        }
    }

    fn marker(&mut self, zeros: u32) -> bool {
        // A zero and then ones fill the byte, even if it is whole already.
        let fill = 8 - (self.at % 8) as u32;
        let filled = self.peek() >> (32 - fill) == (1 << (fill - 1)) - 1;
        let at = self.at + fill as usize;
        if !filled || self.zeros(at, zeros + 1) != zeros || at / 8 >= self.data.len() {
            return false;
        }
        self.at = at + zeros as usize + 1;
        true
    }

    fn recover(&mut self, zeros: u32) -> bool {
        let from = self.at.div_ceil(8);
        let found = (from..self.data.len().saturating_sub(2))
            .find(|&at| self.data[at] == 0 && self.zeros(8 * at, zeros + 1) == zeros);
        if let Some(at) = found {
            self.at = 8 * at + zeros as usize + 1;
        }
        found.is_some()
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
        assert_eq!(bits.take(16), Ok(0xff00));
        assert_eq!(bits.take(1), Err(Error::Damaged));
        assert_eq!(Bits::new(&[0xff]).valid(3, |v| v < 7), Err(Error::Damaged));
    }

    #[test]
    fn codes_are_told_apart() {
        let codes = Codes::new(&[(1, 1, 'a'), (1, 2, 'b'), (1, 3, 'c')]);
        let mut bits = Bits::new(&[0b1010_0110, 0b0000_0000]);
        let mut next = || bits.symbol(&codes, |_| true);
        assert_eq!(next(), Ok('a'));
        assert_eq!(next(), Ok('b'));
        assert_eq!(next(), Ok('c'));
        assert_eq!(next(), Ok('a'));
        assert_eq!(next(), Err(Error::Damaged));
        let refused = Bits::new(&[0x80]).symbol(&codes, |c| c != 'a');
        assert_eq!(refused, Err(Error::Damaged));
    }

    #[test]
    fn a_marker_follows_what_fills_the_byte() {
        // Three bits, five that fill the byte, 16 zeros, a one and seven bits.
        let data = [0b1010_1111, 0, 0, 0b1110_0001];
        let mut bits = Bits::new(&data);
        assert_eq!(bits.take(3), Ok(0b101));
        assert!(!bits.clone().marker(17));
        assert!(bits.marker(16));
        assert_eq!(bits.take(7), Ok(0b110_0001));
        // A whole byte fills one that is complete.
        let mut bits = Bits::new(&[0b0111_1111, 0, 0, 0b1000_0000]);
        assert!(bits.marker(16));
        assert!(!Bits::new(&data).marker(16));
        assert!(!Bits::new(&[0b0111_1111]).marker(16));
        let mut lost = Bits::new(&[0xff, 0xff, 0, 0, 0b1010_0000]);
        assert!(lost.recover(16));
        assert_eq!(lost.take(3), Ok(0b010));
        assert!(!lost.recover(16));
    }
}
