//! From the frequencies of a block to its samples: ITU-T T.81, clause A.3.3.
//!
//! It calculates what the [transform](crate::transform) of the other formats does, but eight
//! lines at once, so that a compiler can use the wide registers of a processor. Here every
//! block goes through it, and it would take most of the time otherwise.

/// Bits behind the point of the factors.
const PLACES: u32 = 13;
/// Bits behind the point between the two passes. More would overflow in the second.
const BETWEEN: u32 = 4;

/// Half the cosine of so many sixteenths of a half turn.
const FACTORS: [i32; 8] = [4096, 4017, 3784, 3406, 2896, 2276, 1567, 799];

/// Eight samples from eight frequencies, so many times too large. The last four samples have
/// the same parts as the first four, with other signs.
#[inline(always)]
fn line([a, b, c, d, e, f, g, h]: [i32; 8], round: i32) -> [i32; 8] {
    let [_, one, two, three, four, five, six, seven] = FACTORS;
    let (sum, difference) = (four * (a + e) + round, four * (a - e) + round);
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

/// Transform as many lines at once as there are lanes. Only the first frequencies count, and
/// the others are zero.
#[inline(always)]
fn pass<const LANES: usize, const COUNT: usize>(
    values: &[[i16; 8]; 8],
    round: i32,
) -> [[i32; LANES]; 8] {
    let mut sums = [[0; LANES]; 8];
    for lane in 0..LANES {
        let used = |at: usize| {
            if at < COUNT {
                i32::from(values[at][lane])
            } else {
                0
            }
        };
        let all = line(std::array::from_fn(used), round);
        for (sum, value) in sums.iter_mut().zip(all) {
            sum[lane] = value;
        }
    }
    sums
}

/// The samples of a block whose frequencies all are among the first ones, across and down.
#[inline(always)]
fn invert_first<const COUNT: usize>(block: &[i16; 64]) -> [[u8; 8]; 8] {
    let (columns, _) = block.as_chunks::<8>();
    let columns: &[[i16; 8]; 8] = columns.try_into().unwrap_or(&[[0; 8]; 8]);
    let shift = PLACES - BETWEEN;
    let sums = pass::<COUNT, COUNT>(columns, 1 << (shift - 1));
    // Lines become columns.
    let mut between = [[0; 8]; 8];
    for (row, line) in between.iter_mut().enumerate().take(COUNT) {
        for (value, sum) in line.iter_mut().zip(&sums) {
            let limited = (sum[row] >> shift).clamp(i16::MIN.into(), i16::MAX.into());
            *value = limited as i16;
        }
    }
    let shift = PLACES + BETWEEN;
    // Zero stands for the middle of what a sample can be.
    let middle = (128 << shift) + (1 << (shift - 1));
    let sums = pass::<8, COUNT>(&between, middle);
    sums.map(|line| line.map(|sum| (sum >> shift).clamp(0, 255) as u8))
}

/// The samples for the frequencies of a block, line by line. All after the `last` one are zero,
/// in the order in which a stream has them.
#[inline]
pub(super) fn invert(block: &[i16; 64], last: usize) -> [[u8; 8]; 8] {
    match last {
        // Often there is nothing but an average.
        0 => {
            let sample = ((i32::from(block[0]) + 4) >> 3) + 128;
            [[sample.clamp(0, 255) as u8; 8]; 8]
        }
        // The first two or four diagonals.
        1..3 => invert_first::<2>(block),
        3..10 => invert_first::<4>(block),
        _ => invert_first::<8>(block),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tables::ZIGZAG;
    use super::*;
    use std::f64::consts::PI;

    /// What a frequency adds to a sample, for one direction.
    fn part(frequency: usize, sample: usize) -> f64 {
        let size = if frequency == 0 {
            0.125_f64.sqrt()
        } else {
            0.5
        };
        size * ((2 * sample + 1) as f64 * frequency as f64 * PI / 16.).cos()
    }

    /// The frequencies of samples from -128 to 127, as an encoder without a loss has them.
    fn frequencies(samples: &[i32; 64]) -> [i16; 64] {
        std::array::from_fn(|at| {
            let (across, down) = (at / 8, at % 8);
            let share = |(i, sample): (usize, &i32)| {
                f64::from(*sample) * part(across, i % 8) * part(down, i / 8)
            };
            let sum: f64 = samples.iter().enumerate().map(share).sum();
            sum.round() as i16
        })
    }

    fn exact(block: &[i16; 64]) -> [f64; 64] {
        std::array::from_fn(|at| {
            let share = |(i, value): (usize, &i16)| {
                f64::from(*value) * part(i / 8, at % 8) * part(i % 8, at / 8)
            };
            block.iter().enumerate().map(share).sum::<f64>() + 128.
        })
    }

    #[test]
    fn factors_are_halves_of_cosines() {
        for (at, factor) in FACTORS.into_iter().enumerate() {
            let exact = (at as f64 * PI / 16.).cos() / 2. * f64::from(1 << PLACES);
            assert!((f64::from(factor) - exact).abs() <= 0.5);
        }
    }

    #[test]
    fn it_is_as_exact_as_decoders_have_to_be() {
        // The limits of IEEE 1180. ITU-T T.83 allows more.
        let mut state = 1_u64;
        let mut random = |limit: i32| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 40) as i32 % (2 * limit + 1) - limit
        };
        for limit in [5, 100, 127] {
            let (mut errors, mut squares) = ([0.; 64], [0.; 64]);
            const TRIES: usize = 10_000;
            for _ in 0..TRIES {
                let block = frequencies(&std::array::from_fn(|_| random(limit)));
                let samples = invert(&block, 63);
                let all = samples.as_flattened().iter().zip(exact(&block));
                for (at, (ours, exact)) in all.enumerate() {
                    let error = f64::from(*ours) - exact.round().clamp(0., 255.);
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
    fn it_only_needs_to_know_where_the_frequencies_end() {
        for last in 0..64 {
            let mut block = [0; 64];
            for (at, place) in ZIGZAG.into_iter().enumerate().take(last + 1) {
                block[usize::from(place)] = 301 / (at as i16 + 1) * [1, -1, 1][at % 3];
            }
            let all = invert(&block, 63);
            for more in last..64 {
                assert_eq!(invert(&block, more), all, "{last} {more}");
            }
            for (ours, exact) in all.as_flattened().iter().zip(exact(&block)) {
                assert!((f64::from(*ours) - exact.clamp(0., 255.)).abs() < 0.6);
            }
        }
    }

    #[test]
    fn no_block_overflows() {
        // No encoder makes these, but damaged data can hold any number.
        for sign in 0..64_usize {
            let block = std::array::from_fn(|i| {
                let sum = part(i / 8, sign / 8) * part(i % 8, sign % 8);
                if sum < 0. { i16::MIN } else { i16::MAX }
            });
            let samples = invert(&block, 63);
            assert_eq!(samples[sign % 8][sign / 8], 255);
            invert(&block.map(|value| value.saturating_neg()), 63);
        }
        assert_eq!(invert(&[i16::MIN; 64], 0), [[0; 8]; 8]);
        assert_eq!(invert(&[i16::MAX; 64], 0), [[255; 8]; 8]);
    }
}
