//! The inverse of the transform that turns 8 by 8 samples into frequencies, for MPEG-2 and
//! MPEG-4.
//!
//! It takes all lines through each step together, and stays within 16 bits where it can, so
//! that a processor calculates eight samples with one instruction. Only the loudest blocks do
//! not fit, and those have a way of their own.

/// Values of a block. Within each of the eight parts they belong next to each other.
pub(crate) type Lines = [[i16; 8]; 8];

/// Bits behind the point after each of the two passes.
const FIRST: u32 = 9;
const SECOND: u32 = 17;

/// If all frequencies of a block add up to less, no value of the first pass is too large.
/// One of them makes eight times its value at most.
pub(crate) const LOUD: u32 = 4096;

/// Half the cosine of so many sixteenths of a half turn, with 13 bits behind the point.
const FACTORS: [i32; 8] = [4096, 4017, 3784, 3406, 2896, 2276, 1567, 799];

/// Eight samples from eight frequencies, so many times too large. The last four samples
/// have the same parts as the first four, with other signs.
#[inline(always)]
fn line([a, b, c, d, e, f, g, h]: [i32; 8], round: i32) -> [i32; 8] {
    let [_, one, two, three, four, five, six, seven] = FACTORS;
    let (sum, difference) = (four * a + four * e + round, four * a - four * e + round);
    let (high, low) = (two * c + six * g, six * c - two * g);
    let even = [sum + high, difference + low, difference - low, sum - high];
    let odd = [
        one * b + three * d + five * f + seven * h,
        three * b - seven * d - one * f - five * h,
        five * b - one * d + seven * f + three * h,
        seven * b - five * d + three * f - one * h,
    ];
    [
        even[0] + odd[0],
        even[1] + odd[1],
        even[2] + odd[2],
        even[3] + odd[3],
        even[3] - odd[3],
        even[2] - odd[2],
        even[1] - odd[1],
        even[0] - odd[0],
    ]
}

/// One pass over eight lines at once. With `LOW` there is nothing in the fifth, sixth and
/// seventh part.
#[inline(always)]
fn pass<const LOW: bool, const SHIFT: u32>(from: &Lines) -> Lines {
    let mut to = [[0; 8]; 8];
    for at in 0..8 {
        let part = |i: usize| match i {
            4..7 if LOW => 0,
            _ => i32::from(from[i][at]),
        };
        let line = line(std::array::from_fn(part), 1 << (SHIFT - 1));
        for (to, value) in to.iter_mut().zip(line) {
            to[at] = (value >> SHIFT) as i16;
        }
    }
    to
}

/// Turn lines into columns. A processor does not see how to do that with few instructions
/// unless it is done for each half.
#[inline(always)]
fn turned(from: &Lines) -> Lines {
    let mut halves = [[[0; 4]; 8]; 2];
    for (half, from) in halves.iter_mut().zip(from.as_chunks::<4>().0) {
        for (at, to) in half.iter_mut().enumerate() {
            *to = [from[0][at], from[1][at], from[2][at], from[3][at]];
        }
    }
    let [left, right] = halves;
    let mut to = [[0; 8]; 8];
    for (to, (left, right)) in to.iter_mut().zip(left.iter().zip(right)) {
        to[..4].copy_from_slice(left);
        to[4..].copy_from_slice(&right);
    }
    to
}

/// The samples of a block, line by line. Its frequencies come by columns.
#[inline(never)]
pub(crate) fn invert(values: &Lines) -> Lines {
    pass::<false, SECOND>(&turned(&pass::<false, FIRST>(values)))
}

/// The same for a block that has only frequencies from the lower half in both directions, and
/// maybe a one in the last place, where the format puts it to make a sum odd.
#[inline(never)]
pub(crate) fn invert_low(values: &Lines) -> Lines {
    /// What that one leaves after the first pass.
    const ONE: [i16; 8] = [2, -4, 7, -8, 8, -7, 4, -2];
    let mut low = *values;
    let last = std::mem::take(&mut low[7][7]);
    let mut between = turned(&pass::<true, FIRST>(&low));
    between[7] = ONE.map(|value| value * last);
    pass::<true, SECOND>(&between)
}

/// The same for blocks of any size. No picture has one that needs this, but damage can make
/// some.
#[cold]
#[inline(never)]
pub(crate) fn invert_loud(values: &Lines) -> Lines {
    let mut between = [[0; 8]; 8];
    for row in 0..8 {
        let line = line(values.map(|column| column[row].into()), 1 << (FIRST - 1));
        for (column, value) in between.iter_mut().zip(line) {
            column[row] = value >> FIRST;
        }
    }
    let mut samples = [[0; 8]; 8];
    for (at, column) in between.into_iter().enumerate() {
        for (to, value) in samples.iter_mut().zip(line(column, 1 << (SECOND - 1))) {
            to[at] = (value >> SECOND) as i16;
        }
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::{Block, Samples};
    use std::f64::consts::PI;

    /// The samples for frequencies that come row by row.
    fn inverse(values: &[i32; 64]) -> [i32; 64] {
        let samples = |all: bool| {
            let mut block = Block::EMPTY;
            for (at, value) in values.iter().enumerate() {
                // It knows only where there may be something, so it can also be told more.
                if all || *value != 0 {
                    block.set((at % 8 * 8 + at / 8) as u8, *value);
                }
            }
            match block.samples() {
                Samples::Flat(value) => [[value; 8]; 8],
                Samples::Lines(lines) => lines,
            }
        };
        assert_eq!(samples(true), samples(false));
        std::array::from_fn(|at| samples(true)[at / 8][at % 8].into())
    }

    fn exact(block: &[i32; 64]) -> [f64; 64] {
        let cos = |u: usize, x: usize| {
            let size = if u == 0 { 0.125_f64.sqrt() } else { 0.5 };
            size * ((2 * x + 1) as f64 * u as f64 * PI / 16.).cos()
        };
        std::array::from_fn(|at| {
            let (y, x) = (at / 8, at % 8);
            let part =
                |(i, &value): (usize, &i32)| f64::from(value) * cos(i / 8, y) * cos(i % 8, x);
            block.iter().enumerate().map(part).sum()
        })
    }

    #[test]
    fn it_is_as_exact_as_decoders_have_to_be() {
        // The limits of IEEE 1180, which the video standards ask for.
        let mut state = 1_u64;
        let mut random = |limit: i32| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 40) as i32 % (2 * limit + 1) - limit
        };
        for limit in [5, 256, 300] {
            let (mut errors, mut squares) = ([0.; 64], [0.; 64]);
            const TRIES: usize = 10_000;
            for _ in 0..TRIES {
                // Frequencies of samples that can exist.
                let samples: [f64; 64] = std::array::from_fn(|_| random(limit).into());
                let block: [i32; 64] = std::array::from_fn(|at| {
                    let (v, u) = (at / 8, at % 8);
                    let cos = |u: usize, x: usize| {
                        let size = if u == 0 { 0.125_f64.sqrt() } else { 0.5 };
                        size * ((2 * x + 1) as f64 * u as f64 * PI / 16.).cos()
                    };
                    let part = |(i, s): (usize, &f64)| s * cos(v, i / 8) * cos(u, i % 8);
                    let sum: f64 = samples.iter().enumerate().map(part).sum();
                    sum.round().clamp(-2048., 2047.) as i32
                });
                let all = inverse(&block).into_iter().zip(exact(&block));
                for (at, (ours, exact)) in all.enumerate() {
                    let error = f64::from(ours) - exact.round();
                    assert!(error.abs() <= 1.);
                    errors[at] += error;
                    squares[at] += error * error;
                }
            }
            let tries = TRIES as f64;
            let most = |all: &[f64]| all.iter().fold(0_f64, |a, b| a.max(b.abs())) / tries;
            let mean = |all: &[f64]| (all.iter().sum::<f64>() / 64. / tries).abs();
            assert!(most(&squares) <= 0.06, "{limit} {}", most(&squares));
            assert!(mean(&squares) <= 0.02, "{limit} {}", mean(&squares));
            assert!(most(&errors) <= 0.015, "{limit} {}", most(&errors));
            assert!(mean(&errors) <= 0.0015, "{limit} {}", mean(&errors));
        }
    }

    #[test]
    fn low_frequencies_alone_give_the_same() {
        for at in 0..64 {
            let mut values = [0; 64];
            values[0] = 800;
            values[at] = -700;
            for (ours, exact) in inverse(&values).iter().zip(exact(&values)) {
                assert!(
                    (f64::from(*ours) - exact).abs() < 0.6,
                    "{at}: {ours} {exact}"
                );
            }
        }
    }

    #[test]
    fn no_block_overflows() {
        for sign in 0..64_usize {
            // The loudest block for each sample.
            let block = std::array::from_fn(|i| {
                let cos = |u: usize, x: usize| ((2 * x + 1) as f64 * u as f64 * PI / 16.).cos();
                let sum = cos(i / 8, sign / 8) * cos(i % 8, sign % 8);
                if sum < 0. { -2048 } else { 2047 }
            });
            let ours = inverse(&block);
            for (ours, exact) in ours.iter().zip(exact(&block)) {
                assert!((f64::from(*ours) - exact).abs() < 20., "{ours} {exact}");
            }
        }
    }

    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 40) as u32 % limit
        }
    }

    #[test]
    fn every_way_gives_the_same_samples() {
        let mut random = Random(1);
        for round in 0..20_000 {
            // As loud as a block can be here, in few or many frequencies.
            let mut values = [[0; 8]; 8];
            let mut left = LOUD - 1;
            let side = if round % 2 == 0 { 4 } else { 8 };
            for _ in 0..1 + random.below(20) {
                let size = random.below(left.min(2047) + 1);
                let place = &mut values[random.below(side) as usize][random.below(side) as usize];
                if *place == 0 {
                    left -= size;
                    *place = size as i16 * if random.below(2) == 0 { 1 } else { -1 };
                }
            }
            // An average alone is the same everywhere, and does not get here.
            if values.iter().flatten().filter(|value| **value != 0).count() == 1 {
                values[0][0] = 0;
            }
            assert_eq!(invert(&values), invert_loud(&values), "{values:?}");
            if side == 4 {
                assert_eq!(invert_low(&values), invert_loud(&values), "{values:?}");
                values[7][7] = 1;
                assert_eq!(invert_low(&values), invert_loud(&values), "{values:?}");
            }
        }
    }

    #[test]
    fn the_factors_are_cosines() {
        for (turn, factor) in FACTORS.into_iter().enumerate() {
            let half = (turn as f64 * PI / 16.).cos() / 2.;
            assert_eq!(f64::from(factor), (half * 8192.).round());
        }
    }

    #[test]
    fn the_loudest_block_that_it_takes_fits() {
        // Each frequency makes less than half of its value, sixteen times too large.
        assert!((i64::from(LOUD) * i64::from(FACTORS[1])) >> FIRST <= i64::from(i16::MAX));
    }
}
