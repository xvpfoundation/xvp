//! One channel of a frame: section 9.2.

use super::{codes::Codes, number::Number, predict};
use crate::Error;

/// Read a channel whose samples have so many bits.
pub(super) fn read<N: Number>(
    bits: &mut impl Codes,
    depth: u32,
    out: &mut [N],
) -> Result<(), Error> {
    bits.valid(1, |bit| bit == 0)?;
    let kind = bits.valid(6, |kind| matches!(kind, 0 | 1 | 8..=12 | 32..))?;
    // Low bits that are zero in all samples are not written.
    let unused = if bits.flag()? { bits.zeros()? + 1 } else { 0 };
    let depth = depth.checked_sub(unused).filter(|depth| *depth > 0);
    let depth = depth.ok_or(Error::Damaged)?;
    match kind {
        0 => out.fill(N::keep(bits.sample(depth)?)),
        1 => bits.samples(depth, out)?,
        8..=12 => {
            let order = kind as usize - 8;
            first(bits, order, depth, out)?;
            bits.aim(predict::USUAL[order], 0)?;
            differences(bits, order, out)?;
            predict::usual(order, out);
        }
        _ => {
            let order = kind as usize - 31;
            first(bits, order, depth, out)?;
            let precision = bits.valid(4, |less| less < 15)? + 1;
            // It is a number with a sign, but nobody may move the sum up.
            let shift = bits.valid(5, |shift| shift < 16)?;
            let mut weights = [0; predict::MOST];
            let weights = &mut weights[..order];
            for weight in &mut *weights {
                *weight = bits.signed(precision)?;
            }
            bits.aim(weights, shift)?;
            differences(bits, order, out)?;
            predict::weighed(weights, shift, depth, out);
        }
    }
    if unused > 0 {
        for out in out {
            *out = out.shifted(unused);
        }
    }
    Ok(())
}

/// The samples that have too few before them to guess from.
fn first<N: Number>(
    bits: &mut impl Codes,
    order: usize,
    depth: u32,
    out: &mut [N],
) -> Result<(), Error> {
    bits.samples(depth, out.get_mut(..order).ok_or(Error::Damaged)?)
}

/// How the samples differ from the guesses: section 9.2.7. There are as many parts as a
/// power of two, and the first one is shorter by the samples that are there already.
fn differences<N: Number>(bits: &mut impl Codes, order: usize, out: &mut [N]) -> Result<(), Error> {
    let width = 4 + bits.valid(2, |method| method < 2)?;
    let (samples, strict) = (out.len(), bits.is_strict());
    let parts = bits.valid(4, |parts| {
        let len = samples >> parts;
        len << parts == samples && len >= order + usize::from(strict)
    })?;
    let len = samples >> parts;
    let mut rest = out.get_mut(order..).ok_or(Error::Damaged)?;
    for part in 0..1 << parts {
        let count = if part == 0 { len - order } else { len };
        let (part, more) = rest.split_at_mut_checked(count).ok_or(Error::Damaged)?;
        let low = bits.parameter(width, count)?;
        // The highest number stands for differences without a code.
        if low == (1 << width) - 1 {
            let width = bits.width(count)?;
            bits.plain(width, part)?;
        } else {
            bits.rice(low, part)?;
        }
        rest = more;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bits::Bits,
        made::{Answers, Random},
    };

    /// Read a channel of four samples with eight bits. Each of its numbers has so many bits,
    /// and nothing but ones follows.
    fn four(numbers: &[(u32, u64)]) -> Result<[i32; 4], Error> {
        let mut bits = Answers::new(Random::new(0));
        for (count, value) in numbers.iter().chain(&[(64, u64::MAX); 2]) {
            bits.write(*count, *value);
        }
        let mut out = [0; 4];
        read(&mut Bits::new(bits.bytes()), 8, &mut out)?;
        Ok(out)
    }

    // A checksum hides all of this from the tests that damage whole frames.
    #[test]
    fn a_channel_of_a_kind_that_is_reserved_is_damage() {
        assert_eq!(four(&[(1, 0), (6, 0), (1, 0), (8, 5)]), Ok([5; 4]));
        assert_eq!(four(&[(1, 1), (6, 0), (1, 0), (8, 5)]), Err(Error::Damaged));
        for kind in (2..8).chain(13..32) {
            let channel = four(&[(1, 0), (6, kind), (1, 0)]);
            assert_eq!(channel, Err(Error::Damaged), "{kind}");
        }
    }

    #[test]
    fn a_guess_has_numbers_that_the_standard_allows() {
        // One sample, and one weight of one for the others, which are one less each time.
        let guess = |precision: u64, shift, method, parts| {
            let start = [(1, 0), (6, 32), (1, 0), (8, 5)];
            let weight = [(4, precision - 1), (5, shift), (precision as u32, 1)];
            four(&[&start[..], &weight, &[(2, method), (4, parts)]].concat())
        };
        assert_eq!(guess(15, 0, 0, 0), Ok([5, 4, 3, 2]));
        assert_eq!(guess(2, 0, 1, 1), Ok([5, 4, 3, 2]));
        assert_eq!(guess(2, 15, 0, 0), Ok([5, -1, -2, -2]));
        // Too precise, a sum that moves up, a code that is reserved, and more parts than
        // samples.
        for (precision, shift, method, parts) in [
            (16, 0, 0, 0),
            (2, 16, 0, 0),
            (2, 31, 0, 0),
            (2, 0, 2, 0),
            (2, 0, 3, 0),
            (2, 0, 0, 3),
        ] {
            let channel = guess(precision, shift, method, parts);
            assert_eq!(channel, Err(Error::Damaged), "{shift} {method} {parts}");
        }
    }

    #[test]
    fn a_guess_has_the_samples_that_it_needs() {
        let usual = |order: u32, parts| {
            let first = (8 * order, 0);
            four(&[
                (1, 0),
                (6, 8 + u64::from(order)),
                (1, 0),
                first,
                (2, 0),
                (4, parts),
            ])
        };
        assert!(usual(4, 0).is_ok() && usual(2, 1).is_ok());
        // The first of two parts is shorter than that.
        assert_eq!(usual(3, 1), Err(Error::Damaged));
        // Five of four samples.
        assert_eq!(four(&[(1, 0), (6, 36), (1, 0)]), Err(Error::Damaged));
    }

    #[test]
    fn a_sample_keeps_at_least_one_bit() {
        // So many low bits are left out, and the last one of eight cannot be.
        let left = |zeros: u32| four(&[(1, 0), (6, 0), (1, 1), (zeros + 1, 1), (8, 0xff)]);
        assert_eq!(left(0), Ok([-2; 4]));
        assert_eq!(left(6), Ok([-128; 4]));
        assert_eq!(left(7), Err(Error::Damaged));
    }
}
