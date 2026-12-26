//! How a frame writes its numbers.

use super::number::Number;
use crate::{
    Error,
    bits::{AHEAD, Bits, Source},
};

/// The numbers of a frame that are more than a few bits. A test answers with those that
/// lead to the samples it has chosen.
pub(super) trait Codes: Source {
    /// The number of a frame or of its first sample. The order of packets is somebody
    /// else's business, so it only has to be one: section 9.1.5.
    fn number(&mut self, variable: bool) -> Result<(), Error> {
        let first = self.take(8)? as u8;
        let count = first.leading_ones();
        // Frames have shorter numbers than samples.
        if count == 1 || count > if variable { 7 } else { 6 } {
            return Err(Error::Damaged);
        }
        for _ in 1..count {
            self.valid(8, |more| more >> 6 == 2)?;
        }
        Ok(())
    }

    /// A sample as it is.
    fn sample(&mut self, depth: u32) -> Result<i64, Error>;

    fn samples<N: Number>(&mut self, depth: u32, out: &mut [N]) -> Result<(), Error> {
        for out in out {
            *out = N::keep(self.sample(depth)?);
        }
        Ok(())
    }

    /// How many zeros come before the next one.
    fn zeros(&mut self) -> Result<u32, Error>;

    /// From here on, samples are what these weights make of the ones before, and a
    /// difference. A test finds the differences now.
    fn aim(&mut self, _weights: &[i32], _shift: u32) -> Result<(), Error> {
        Ok(())
    }

    /// How many low bits the next differences have.
    fn parameter(&mut self, width: u32, _count: usize) -> Result<u32, Error> {
        self.take(width)
    }

    /// How many bits the next differences have if they are written as they are.
    fn width(&mut self, _count: usize) -> Result<u32, Error> {
        self.take(5)
    }

    /// Differences that are written as they are.
    fn plain<N: Number>(&mut self, width: u32, out: &mut [N]) -> Result<(), Error> {
        if width == 0 {
            out.fill(N::default());
            return Ok(());
        }
        self.samples(width, out)
    }

    /// Differences in codes: the high bits as so many zeros, a one, and the low bits.
    fn rice<N: Number>(&mut self, low: u32, out: &mut [N]) -> Result<(), Error>;
}

impl Codes for Bits<'_> {
    fn sample(&mut self, depth: u32) -> Result<i64, Error> {
        self.long(depth)
    }

    fn zeros(&mut self) -> Result<u32, Error> {
        let mut count: u32 = 0;
        loop {
            let zeros = self.peek().leading_zeros().min(AHEAD);
            count = count.saturating_add(zeros);
            let is_over = zeros < AHEAD;
            self.pass(zeros + u32::from(is_over));
            self.check()?;
            if is_over {
                return Ok(count);
            }
        }
    }

    fn rice<N: Number>(&mut self, low: u32, out: &mut [N]) -> Result<(), Error> {
        // With so many zeros, a code has more than 32 bits.
        let many = 1 << (32 - low).min(6);
        let (mut word, mut left) = (self.peek(), AHEAD);
        for out in out {
            let mut count = word.leading_zeros() + 1 + low;
            if count > left {
                // Several codes come out of one look at the data, and then it takes another.
                (word, left) = (self.peek(), AHEAD);
                count = word.leading_zeros() + 1 + low;
            }
            let zeros = count - 1 - low;
            let value = if count <= left && zeros < many {
                let rest = word << zeros << 1;
                self.pass(count);
                (word, left) = (word << count, left - count);
                zeros << low | (rest >> 1 >> (63 - low)) as u32
            } else {
                let value = rare(self, low)?;
                (word, left) = (self.peek(), AHEAD);
                value
            };
            *out = N::keep(signed(value).into());
        }
        self.check()
    }
}

/// A code that is longer than what [`Bits::peek`] shows, or that never ends. Nothing of it
/// has been passed.
#[cold]
fn rare(bits: &mut Bits, low: u32) -> Result<u32, Error> {
    let high = bits.zeros()?;
    if high.leading_zeros() < low {
        return Err(Error::Damaged);
    }
    let rest = if low == 0 {
        0
    } else {
        bits.long(low)? as u32 & ((1 << low) - 1)
    };
    Ok(high << low | rest)
}

/// Small numbers of both signs are small numbers without one: 0, -1, 1, -2 and so on.
#[inline(always)]
fn signed(value: u32) -> i32 {
    (value >> 1) as i32 ^ -((value & 1) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_has_a_shorter_number_than_a_sample() {
        let number = |data: &[u8], variable| Bits::new(data).number(variable);
        for data in [
            &b"\x7f"[..],
            b"\xc2\x80",
            b"\xef\xbf\xbf",
            b"\xf7\xbf\xbf\xbf",
            b"\xfb\xbf\xbf\xbf\xbf",
            b"\xfd\xbf\xbf\xbf\xbf\xbf",
        ] {
            assert_eq!(number(data, false), Ok(()));
            assert_eq!(number(data, true), Ok(()));
            assert_eq!(number(&data[1..], true), Err(Error::Damaged), "{data:?}");
        }
        let long = b"\xfe\xbf\xbf\xbf\xbf\xbf\xbf";
        assert_eq!(number(long, true), Ok(()));
        assert_eq!(number(long, false), Err(Error::Damaged));
        assert_eq!(
            number(b"\xff\xbf\xbf\xbf\xbf\xbf\xbf\xbf", true),
            Err(Error::Damaged)
        );
        assert_eq!(number(b"\xc2\x40", true), Err(Error::Damaged));
        assert_eq!(number(b"\xc2\xc0", true), Err(Error::Damaged));
    }

    #[test]
    fn zeros_are_counted_up_to_the_next_one() {
        for zeros in [0, 1, 7, 8, 56, 57, 58, 113, 114, 200] {
            let mut data = vec![0; 40];
            data[zeros / 8] = 0x80 >> (zeros % 8);
            let mut bits = Bits::new(&data);
            assert_eq!(bits.zeros(), Ok(zeros as u32));
            assert_eq!(bits.bytes(), zeros / 8 + 1);
            // There is no other one.
            assert_eq!(bits.zeros(), Err(Error::Damaged));
        }
    }

    /// The same differences in codes, written bit by bit.
    fn code(low: u32, values: &[i32]) -> Vec<u8> {
        let mut bits = Vec::new();
        for &value in values {
            let value = (value << 1 ^ value >> 31) as u32;
            bits.extend((0..value >> low).map(|_| false));
            bits.push(true);
            bits.extend((0..low).rev().map(|at| value >> at & 1 == 1));
        }
        let byte = |bits: &[bool]| {
            let set = bits.iter().enumerate().filter(|(_, bit)| **bit);
            set.map(|(at, _)| 0x80 >> at).sum()
        };
        bits.chunks(8).map(byte).collect()
    }

    #[test]
    fn codes_hold_their_differences_with_any_number_of_low_bits() {
        for low in 0..=30 {
            // The longest code has 401 bits in front of the low ones.
            let most = i32::try_from(200_i64 << low).unwrap_or(i32::MAX);
            let some = [0, -1, 1, 3, -4, 27, -28, 1000, most, 1 - most, 0, 2, 0];
            let some = some.map(|value| value.clamp(1 - most, most));
            let data = code(low, &some);
            let mut out = [7_i32; 13];
            assert_eq!(Bits::new(&data).rice(low, &mut out), Ok(()));
            assert_eq!(out, some, "{low} low bits");
            let mut wide = [7_i64; 13];
            assert_eq!(Bits::new(&data).rice(low, &mut wide), Ok(()));
            assert_eq!(wide, some.map(i64::from));
            // One code less ends early, and the data says so.
            let short = &data[..data.len() - 1 - low as usize / 8];
            assert_eq!(Bits::new(short).rice(low, &mut out), Err(Error::Damaged));
        }
    }

    #[test]
    fn a_code_can_have_no_more_than_32_bits() {
        let mut out = [0_i32];
        // Two bits above 30 low ones, and then three.
        assert_eq!(
            Bits::new(&[0b0001_1111, 255, 255, 255, 255]).rice(30, &mut out),
            Ok(())
        );
        assert_eq!(out, [i32::MIN]);
        let mut bits = Bits::new(&[0b0000_1111, 255, 255, 255, 255]);
        assert_eq!(bits.rice(30, &mut out), Err(Error::Damaged));
    }

    #[test]
    fn differences_can_be_written_as_they_are() {
        let mut out = [9_i32; 3];
        assert_eq!(
            Bits::new(&[0b1000_1101, 0b1100_0000]).plain(4, &mut out),
            Ok(())
        );
        assert_eq!(out, [-8, -3, -4]);
        assert_eq!(Bits::new(&[]).plain(0, &mut out), Ok(()));
        assert_eq!(out, [0; 3]);
        assert_eq!(Bits::new(&[1, 2]).plain(7, &mut out), Err(Error::Damaged));
    }
}
