//! Reading the data of a scan: ITU-T T.81, clauses B.1.1.5 and F.2.2.

use super::codes::{Codes, signed};
use super::header::{self, marker};
use crate::Error;

/// So many zeros, and then a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub zeros: u32,
    pub value: i32,
}

/// Where a decoder gets its values from. Outside of tests this is a packet. A test can also
/// make up a picture: it answers with any value that the decoder accepts, and writes it down.
///
/// The tests that come with a question only count there. For a packet, they would cost more
/// than reading does, so the decoder looks at the result where it matters.
pub(super) trait Source {
    /// Whether the decoder should add up what it needs for these tests.
    const IS_MADE_UP: bool = false;

    /// How much an average differs from the last one.
    fn difference(&mut self, codes: &Codes, test: impl Fn(i32) -> bool) -> Result<i32, Error>;

    /// The next frequency that is not zero, or that there is none.
    fn step(&mut self, codes: &Codes, test: impl Fn(Step) -> bool) -> Result<Step, Error>;

    /// What the next code stands for.
    fn symbol(&mut self, codes: &Codes, test: impl Fn(u8) -> bool) -> Result<u8, Error>;

    /// The next bits as a number, at most 16 of them.
    fn take(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error>;

    /// Whether everything so far was in the data.
    fn is_within(&self) -> bool;

    /// Go past the next restart marker, which should have this number. Says how many are
    /// missing before it. None if no other follows.
    fn restart(&mut self, number: usize) -> Option<usize>;
}

/// Reads a scan from a packet. It ends at a marker, and zeros follow.
#[derive(Clone, Copy)]
pub(super) struct Bits<'a> {
    data: &'a [u8],
    /// Behind the last byte that was read, but never behind a marker.
    at: usize,
    /// The next bits, in the highest places.
    hold: u64,
    /// How many there are. Below zero, so many were not there.
    count: i32,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8], at: usize) -> Self {
        Self {
            data,
            at,
            hold: 0,
            count: 0,
        }
    }

    /// A place before the end of the scan, but behind all that was used.
    pub fn place(&self) -> usize {
        self.at
    }

    /// Make sure that there are 32 bits. That is enough for a code and what belongs to it.
    #[inline(always)]
    fn fill(&mut self) {
        if self.count >= 32 {
            return;
        }
        let next = self.data.get(self.at..).and_then(|rest| rest.first_chunk());
        if let Some(bytes) = next {
            let word = u32::from_be_bytes(*bytes);
            // Bytes of ones are special: a zero follows, or they are the beginning of a marker.
            // Here none of them is one.
            if (!word).wrapping_sub(0x0101_0101) & word & 0x8080_8080 == 0 {
                self.hold |= u64::from(word) << (32 - self.count);
                self.at += 4;
                self.count += 32;
                return;
            }
        }
        *self = self.crawl();
    }

    /// Fill it byte after byte.
    #[cold]
    #[inline(never)]
    fn crawl(mut self) -> Self {
        while (0..=56).contains(&self.count) {
            let rest = self.data.get(self.at..).unwrap_or_default();
            let (byte, length) = match *rest {
                [0xff, 0, ..] => (0xff, 2),
                // One that only fills up, before a marker.
                [0xff, 0xff, ..] => {
                    self.at += 1;
                    continue;
                }
                [0xff, ..] | [] => break,
                [byte, ..] => (byte, 1),
            };
            self.hold |= u64::from(byte) << (56 - self.count);
            self.at += length;
            self.count += 8;
        }
        self
    }

    #[inline(always)]
    fn skip(&mut self, count: u32) {
        self.hold <<= count;
        self.count -= count as i32;
    }

    /// The next bits as a number. There have to be so many.
    #[inline(always)]
    fn next(&mut self, count: u32) -> u32 {
        // A shift by all 64 would be a mistake.
        let bits = (self.hold >> 1 >> (63 - count)) as u32;
        self.skip(count);
        bits
    }

    /// Read a code that did not come with its value.
    #[inline]
    fn code(&mut self, codes: &Codes) -> Result<u8, Error> {
        let (length, symbol) = codes.read(self.hold).ok_or(Error::Damaged)?;
        self.skip(length);
        Ok(symbol)
    }
}

impl Source for Bits<'_> {
    #[inline(always)]
    fn difference(&mut self, codes: &Codes, _: impl Fn(i32) -> bool) -> Result<i32, Error> {
        self.fill();
        let found = codes.look(self.hold);
        if found.is_whole() {
            self.skip(found.length());
            return Ok(found.value());
        }
        let size = u32::from(self.code(codes)?);
        if size > 15 {
            return Err(Error::Damaged);
        }
        Ok(signed(self.next(size), size))
    }

    #[inline(always)]
    fn step(&mut self, codes: &Codes, _: impl Fn(Step) -> bool) -> Result<Step, Error> {
        self.fill();
        let found = codes.look(self.hold);
        if found.is_whole() {
            self.skip(found.length());
            return Ok(Step {
                zeros: found.zeros(),
                value: found.value(),
            });
        }
        let symbol = if found.length() > 0 {
            self.skip(found.length());
            found.zeros() as u8
        } else {
            self.code(codes)?
        };
        let (zeros, size) = (u32::from(symbol >> 4), u32::from(symbol & 15));
        match (zeros, size) {
            (0, 0) => Ok(Step {
                zeros: super::codes::REST,
                value: 0,
            }),
            (1..15, 0) => Err(Error::Damaged),
            _ => Ok(Step {
                zeros,
                value: signed(self.next(size), size),
            }),
        }
    }

    #[inline]
    fn symbol(&mut self, codes: &Codes, _: impl Fn(u8) -> bool) -> Result<u8, Error> {
        self.fill();
        self.code(codes)
    }

    #[inline]
    fn take(&mut self, count: u32, _: impl Fn(u32) -> bool) -> Result<u32, Error> {
        debug_assert!(count <= 16, "a value of a scan is never longer");
        self.fill();
        Ok(self.next(count))
    }

    #[inline(always)]
    fn is_within(&self) -> bool {
        self.count >= 0
    }

    fn restart(&mut self, number: usize) -> Option<usize> {
        let mut at = self.at;
        loop {
            let (place, name) = marker(self.data, at)?;
            at = place + 2;
            if let 0xd0..=0xd7 = name {
                let missing = usize::from(name - 0xd0 + 8 - number as u8 % 8) % 8;
                // One or two too few are from before, where the data is damaged.
                if missing < 6 {
                    *self = Self::new(self.data, at);
                    return Some(missing);
                }
            } else if header::can_follow(name) {
                self.at = place;
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::codes::{REST, Use};
    use super::*;

    fn any<T>(_: T) -> bool {
        true
    }

    #[test]
    fn a_byte_of_ones_brings_a_zero_that_does_not_count() {
        for before in 0..9 {
            // Behind it is a marker, and in front of that are bytes that fill up.
            let data = [&vec![0x12; before], &[0xff, 0, 0x34, 0xff, 0xff, 0xd9][..]].concat();
            let mut bits = Bits::new(&data, 0);
            for _ in 0..before {
                assert_eq!(bits.take(8, any), Ok(0x12));
            }
            assert_eq!(bits.take(12, any), Ok(0xff3));
            assert_eq!(bits.take(4, any), Ok(4));
            assert!(bits.is_within());
            assert_eq!(bits.take(1, any), Ok(0));
            assert!(!bits.is_within());
            // It stays there, however often somebody asks.
            for _ in 0..100 {
                assert_eq!(bits.take(16, any), Ok(0));
            }
            assert_eq!(data[bits.place()..], [0xff, 0xd9], "{before}");
        }
    }

    #[test]
    fn a_step_can_have_a_code_and_a_value_of_any_length() {
        let mut counts = [0; 16];
        (counts[1], counts[15]) = (2, 3);
        let codes = Codes::new(&counts, &[0x00, 0x2f, 0x1a, 0xf0, 0x40], Use::Rest).unwrap();
        let step = |zeros, value| Ok(Step { zeros, value });
        // Two bits and 15 more, then 16 and ten, and 16 without any.
        let data = [0b0110_0000, 0, 0];
        let mut bits = Bits::new(&data, 0);
        assert_eq!(bits.step(&codes, any), step(2, 1 << 14));
        assert_eq!(bits.take(1, any), Ok(0));
        let mut long = Bits::new(&[0x80, 0, 0b0111_1111, 0x80, 0x80, 0x01, 0, 0x80, 0x02], 0);
        assert_eq!(long.step(&codes, any), step(1, -513));
        assert_eq!(long.take(6, any), Ok(0));
        assert_eq!(long.step(&codes, any), step(15, 0));
        assert_eq!(long.take(8, any), Ok(0));
        // Four zeros and nothing after them.
        assert_eq!(long.step(&codes, any), Err(Error::Damaged));
        assert_eq!(
            Bits::new(&[0xff, 0], 0).step(&codes, any),
            Err(Error::Damaged)
        );
        assert_eq!(Bits::new(&[0], 0).step(&codes, any), step(REST, 0));
    }

    #[test]
    fn an_average_changes_by_what_follows_its_code() {
        let mut counts = [0; 16];
        (counts[1], counts[11]) = (3, 1);
        let codes = Codes::new(&counts, &[0, 4, 11, 16], Use::Averages).unwrap();
        let mut bits = Bits::new(&[0b0001_1111, 0b1000_0000, 0b0000_0011, 0, 0], 0);
        assert_eq!(bits.difference(&codes, any), Ok(0));
        assert_eq!(bits.difference(&codes, any), Ok(15));
        assert_eq!(bits.difference(&codes, any), Ok(-2047));
        // Nothing here has 16 bits.
        assert_eq!(bits.take(1, any), Ok(0));
        assert_eq!(bits.difference(&codes, any), Err(Error::Damaged));
    }

    #[test]
    fn a_restart_says_what_is_missing_before_it() {
        let data = [
            1, 2, 0xff, 0, 0xff, 0xd3, 7, 0xff, 0xd6, 0xff, 0xff, 0xd4, 9, 0xff, 0xd9,
        ];
        let after = |number| {
            let mut bits = Bits::new(&data, 0);
            let missing = bits.restart(number)?;
            Some((missing, data[bits.place()]))
        };
        assert_eq!(after(3), Some((0, 7)));
        assert_eq!(after(11), Some((0, 7)));
        assert_eq!(after(2), Some((1, 7)));
        assert_eq!(after(6), Some((5, 7)));
        // The first one was due already, and so was the second one.
        assert_eq!(after(5), Some((1, 0xff)));
        assert_eq!(after(0), Some((3, 7)));
        let mut bits = Bits::new(&data, 7);
        assert_eq!(bits.restart(4), Some(2));
        assert_eq!(bits.restart(4), Some(0));
        assert_eq!(bits.restart(5), None);
        assert_eq!(data[bits.place()..], [0xff, 0xd9]);
        // What no picture has here is damage.
        let mut odd = Bits::new(&[0xff, 0xc3, 5, 0xff, 0xd0, 1], 0);
        assert_eq!(odd.restart(0), Some(0));
        assert_eq!(odd.take(8, any), Ok(1));
        assert_eq!(odd.restart(1), None);
    }
}
