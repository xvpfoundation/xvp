//! Stored numbers and what they stand for: clauses 6.1, 6.3 and E.2.4.

use super::{plan::REUSE, vectors::VECTORS};
use crate::{Error, bits::Source};
use std::{f32::consts::SQRT_2, ops::Range};

/// What an exponent stands for: a number of halvings.
pub fn halved(exponent: u8) -> f32 {
    f32::from_bits((127 - u32::from(exponent)) << 23)
}

/// A scale of a band: a fraction with an exponent of its own.
pub fn scale(bits: &mut impl Source, width: u32, more: u8) -> Result<f32, Error> {
    let exponent = bits.take(4)? as u8;
    let digits = bits.take(width)? as f32;
    let whole = (1 << width) as f32;
    // Unless the exponent is the smallest one, the first digit is known to be 1.
    let fraction = if exponent == 15 {
        digits / whole
    } else {
        (digits + whole) / whole / 2.
    };
    Ok(fraction * halved(exponent + more))
}

/// Read exponents that differ by at most two from the ones before them. `last` is the
/// one before the range.
pub fn exponents(
    bits: &mut impl Source,
    strategy: u8,
    mut last: u8,
    range: Range<usize>,
    out: &mut [u8; 256],
) -> Result<(), Error> {
    debug_assert_ne!(strategy, REUSE, "there is nothing to read");
    let steps = |code: u32| [code / 25, code / 5 % 5, code % 5].map(|step| step as i32 - 2);
    let repeat = 1 << (strategy - 1);
    let mut at = range.start;
    while at < range.end {
        let fits = |code: u32| {
            let mut value = i32::from(last);
            code < 125
                && steps(code).iter().all(|step| {
                    value += step;
                    (0..=24).contains(&value)
                })
        };
        for step in steps(bits.valid(7, fits)?) {
            last = (i32::from(last) + step) as u8;
            // The last group can go further than the range.
            let end = (at + repeat).min(out.len());
            out[at.min(end)..end].fill(last);
            at += repeat;
        }
    }
    Ok(())
}

/// The mantissas of a block. Some levels put several into one number, which can then
/// belong to several channels.
#[derive(Default)]
pub struct Mantissas {
    waiting: [Group; 3],
}

#[derive(Clone, Copy, Default)]
struct Group {
    code: u32,
    left: u32,
}

impl Mantissas {
    /// Read a value of a level above zero: Tables 6.17 to 6.23.
    pub fn read(&mut self, bits: &mut impl Source, level: u8) -> Result<f32, Error> {
        match level {
            1 => self.grouped::<3, 3>(bits, 0, 5),
            2 => self.grouped::<5, 3>(bits, 1, 7),
            3 => Ok(value::<7>(bits.valid(3, |code| code < 7)?)),
            4 => self.grouped::<11, 2>(bits, 2, 7),
            5 => Ok(value::<15>(bits.valid(4, |code| code < 15)?)),
            _ => {
                let width = [5, 6, 7, 8, 9, 10, 11, 12, 14, 16][usize::from(level) - 6];
                Ok(bits.signed(width.into())? as f32 * halved(width - 1))
            }
        }
    }

    /// One of `COUNT` values with `STEPS` steps each. The first one is the highest digit of
    /// their number.
    fn grouped<const STEPS: u32, const COUNT: u32>(
        &mut self,
        bits: &mut impl Source,
        kind: usize,
        width: u32,
    ) -> Result<f32, Error> {
        let group = &mut self.waiting[kind];
        if group.left == 0 {
            group.code = bits.valid(width, |code| code < STEPS.pow(COUNT))?;
            group.left = COUNT;
        }
        group.left -= 1;
        let highest = STEPS.pow(COUNT - 1);
        let code = group.code / highest;
        group.code = group.code % highest * STEPS;
        Ok(value::<STEPS>(code))
    }
}

/// What a step stands for, if all of them lie evenly around zero.
fn value<const STEPS: u32>(code: u32) -> f32 {
    (2 * code as i32 - (STEPS as i32 - 1)) as f32 / STEPS as f32
}

/// The values of a channel for all six blocks of a frame, before the exponents.
pub type Fine = [[f32; 6]; 256];

/// Read values that went through a second transform over the six blocks.
pub fn fine(
    bits: &mut impl Source,
    range: Range<usize>,
    levels: &[u8; 256],
) -> Result<Box<Fine>, Error> {
    let mode = bits.take(2)?;
    let tuned = |level: u8| level > 7 && level < if mode < 2 { 12 } else { 17 };
    // How much smaller the small values of a frequency are stored: Table E.2.3.
    let mut shifts = [0; 256];
    if mode > 0 {
        let mut group = Group::default();
        for at in range.clone().filter(|&at| tuned(levels[at])) {
            shifts[at] = if mode < 3 {
                mode * bits.take(1)?
            } else {
                if group.left == 0 {
                    group = Group {
                        code: bits.valid(5, |code| code < 27)?,
                        left: 3,
                    };
                }
                group.left -= 1;
                group.code / 3_u32.pow(group.left) % 3
            };
        }
    }
    let mut out = Box::new([[0.; 6]; 256]);
    for at in range {
        let level = usize::from(levels[at]);
        let values: [f32; 6] = match level {
            0 => continue,
            1..=7 => {
                let width = [2, 3, 4, 5, 7, 8, 9][level - 1];
                let vector = &VECTORS[level - 1][bits.take(width)? as usize];
                vector.map(|value| f32::from(value) / 32768.)
            }
            _ => {
                let width = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16][level - 8];
                let mut values = [0.; 6];
                for value in &mut values {
                    *value = tuned_value(bits, width, shifts[at])?;
                }
                values
            }
        };
        out[at] = second_transform(&values);
    }
    Ok(out)
}

/// A value that takes few bits if it is small: Tables E.2.5 and E.2.6.
fn tuned_value(bits: &mut impl Source, width: u32, shift: u32) -> Result<f32, Error> {
    if shift == 0 {
        return Ok(bits.signed(width)? as f32 * 2. / ((1 << width) - 1) as f32);
    }
    let short = width - shift;
    let small = bits.signed(short)?;
    if small != -1 << (short - 1) {
        return Ok(small as f32 / (1 << (width - 1)) as f32);
    }
    // The smallest number announces a large value. Those start where the small ones
    // end, and the last one stands half a step below 1.
    let start = halved(shift as u8);
    let long = if shift == 1 { width - 1 } else { width };
    let large = bits.signed(long)?;
    let step = (1. - start) / ((1 << (long - 1)) as f32 - 0.5);
    let distance = if large < 0 { -1 - large } else { large };
    let value = start + distance as f32 * step;
    Ok(if large < 0 { -value } else { value })
}

/// Clause E.2.4.5.
fn second_transform(values: &[f32; 6]) -> [f32; 6] {
    // The cosines of a twelfth of half a turn and its multiples.
    const COS: [f32; 6] = [
        1.,
        0.965_925_8,
        0.866_025_4,
        std::f32::consts::FRAC_1_SQRT_2,
        0.5,
        0.258_819_04,
    ];
    let cos = |twelfths: usize| match twelfths % 24 {
        part @ 0..6 => COS[part],
        6 | 18 => 0.,
        part @ 7..=12 => -COS[12 - part],
        part @ 13..18 => -COS[part - 12],
        part => COS[24 - part],
    };
    std::array::from_fn(|block| {
        let waves = (1..6).map(|j| values[j] * cos(j * (2 * block + 1)));
        values[0] + SQRT_2 * waves.sum::<f32>()
    })
}

/// Even noise from a simple generator. It stands for sound too quiet to be stored.
pub struct Noise(u32);

impl Noise {
    pub fn new() -> Self {
        Self(0x9e37_79b9)
    }

    /// A number between -1 and 1.
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 / (1_u32 << 31) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::Bits;

    #[test]
    fn halvings_and_scales() {
        assert_eq!(halved(0), 1.);
        assert_eq!(halved(24), 1. / 16_777_216.);
        assert_eq!(scale(&mut Bits::new(&[0x3f]), 4, 0), Ok(31. / 32. / 8.));
        assert_eq!(
            scale(&mut Bits::new(&[0xf4]), 4, 3),
            Ok(4. / 16. / 262_144.)
        );
    }

    #[test]
    fn a_group_of_exponents_holds_three_steps() {
        let mut out = [9; 256];
        // Steps of 2, 0 and -1, each for two frequencies.
        let code = 4 * 25 + 2 * 5 + 1;
        exponents(&mut Bits::new(&[code << 1]), 2, 5, 1..7, &mut out).unwrap();
        assert_eq!(out[..8], [9, 7, 7, 7, 7, 6, 6, 9]);
        let below = exponents(&mut Bits::new(&[0]), 1, 1, 1..4, &mut out);
        assert_eq!(below, Err(Error::Damaged));
    }

    #[test]
    fn large_values_start_where_small_ones_end() {
        // Three bits with one shift: two bits for small values, 10 for a large one.
        let read = |byte: u8, width, shift| tuned_value(&mut Bits::new(&[byte]), width, shift);
        assert_eq!(read(0b0100_0000, 3, 1), Ok(0.25));
        assert_eq!(read(0b1000_0000, 3, 1), Ok(0.5));
        assert_eq!(read(0b1001_0000, 3, 1), Ok(0.5 + 1. / 3.));
        assert_eq!(read(0b1011_0000, 3, 1), Ok(-0.5));
        assert_eq!(read(0b1010_0000, 3, 1), Ok(-0.5 - 1. / 3.));
        // With two shifts there are three bits for a large one.
        assert_eq!(read(0b1000_0000, 3, 2), Ok(0.25));
        assert_eq!(read(0b1011_0000, 3, 2), Ok(0.25 + 9. / 14.));
        assert_eq!(read(0b0110_0000, 3, 0), Ok(6. / 7.));
    }

    #[test]
    fn a_coarse_value_names_its_vector() {
        let read = |level: u8, byte: u8| {
            let mut levels = [0; 256];
            levels[0] = level;
            fine(&mut Bits::new(&[byte]), 0..1, &levels).unwrap()[0]
        };
        let vector = |values: [i16; 6]| second_transform(&values.map(|v| f32::from(v) / 32768.));
        // Two bits come first. FFmpeg takes the vector behind this one at level 4, and
        // Apple's decoder this one.
        let wanted = vector([-1196, -17574, 20150, 11462, -401, 2619]);
        assert_eq!(read(4, 28 << 1), wanted);
        assert_eq!(
            read(3, 5 << 2),
            vector([-135, -23391, 962, 8115, -644, 382])
        );
        assert_eq!(read(1, 0), vector([7167, 4739, 1106, 4269, 10412, 4820]));
    }

    #[test]
    fn noise_is_even() {
        let mut noise = Noise::new();
        let all: Vec<_> = (0..100_000).map(|_| noise.next()).collect();
        assert!(all.iter().all(|sample| sample.abs() <= 1.));
        let mean = |part: fn(f32) -> f32| all.iter().map(|&v| part(v)).sum::<f32>() / 1e5;
        assert!(mean(|v| v).abs() < 0.01);
        assert!((mean(|v| v * v) - 1. / 3.).abs() < 0.01);
    }

    #[test]
    fn the_second_transform_follows_its_formula() {
        let values = [0.3, -0.2, 0.7, 0.1, -0.5, 0.25];
        for (block, found) in second_transform(&values).iter().enumerate() {
            let wanted: f64 = (0..6)
                .map(|j| {
                    let angle = std::f64::consts::PI * f64::from(j * (2 * block as u32 + 1)) / 12.;
                    let scale = if j == 0 { 1. } else { 2_f64.sqrt() };
                    scale * f64::from(values[j as usize]) * angle.cos()
                })
                .sum();
            assert!((f64::from(*found) - wanted).abs() < 1e-6, "{block}");
        }
    }
}
