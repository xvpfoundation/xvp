//! The frequencies of a block in MPEG-2 and MPEG-4, and the samples that they stand for.

use crate::transform::{LOUD, Lines, invert, invert_loud, invert_low};

/// The frequencies of a block.
pub(crate) struct Block {
    /// By columns, because that is what the transform takes.
    pub values: Lines,
    /// The bits of all their places together. A bit that is not here is in none of them.
    places: u8,
    /// How large they are all together, without their signs.
    sum: u32,
}

/// The samples of a block, or what to add to those that are there.
pub(crate) enum Samples {
    /// All are the same.
    Flat(i16),
    Lines(Lines),
}

impl Block {
    pub const EMPTY: Self = Self {
        values: [[0; 8]; 8],
        places: 0,
        sum: 0,
    };

    /// Set a frequency from -2048 to 2047. The places go down the first column, and then on.
    #[inline(always)]
    pub fn set(&mut self, place: u8, value: i32) {
        self.values.as_flattened_mut()[usize::from(place % 64)] = value as i16;
        self.places |= place;
        self.sum += value.unsigned_abs();
    }

    /// Encoders and decoders that round differently drift apart less if the sum of all
    /// frequencies is odd, so the format makes it odd. `matters` says whether a block that has
    /// only this average looks different then.
    #[inline(always)]
    pub fn make_odd(&mut self, matters: impl Fn(i16) -> bool) {
        if self.sum.is_multiple_of(2) && (self.places != 0 || matters(self.values[0][0])) {
            self.values[7][7] ^= 1;
        }
    }

    pub fn samples(&self) -> Samples {
        // Often there is nothing but an average.
        if self.places == 0 && self.values[7][7] == 0 {
            return Samples::Flat((self.values[0][0] + 4) >> 3);
        }
        Samples::Lines(if self.sum >= LOUD {
            invert_loud(&self.values)
        } else if self.places & 0b100_100 == 0 {
            invert_low(&self.values)
        } else {
            invert(&self.values)
        })
    }
}

impl Samples {
    /// Put the samples of a block where they belong, or add them to those that are there.
    #[inline(always)]
    pub fn put(&self, to: &mut [u8], stride: usize, add: bool) {
        let lines = (0..8).map(|line| line * stride);
        match (self, add) {
            (Samples::Flat(value), false) => {
                let value = (*value).clamp(0, 255) as u8;
                for from in lines {
                    if let Some(line) = line(to, from) {
                        *line = [value; 8];
                    }
                }
            }
            (Samples::Flat(value), true) => {
                for from in lines {
                    for sample in line(to, from).into_iter().flatten() {
                        *sample = (i16::from(*sample) + value).clamp(0, 255) as u8;
                    }
                }
            }
            (Samples::Lines(samples), false) => {
                for (from, samples) in lines.zip(samples) {
                    for (sample, value) in line(to, from).into_iter().flatten().zip(samples) {
                        *sample = (*value).clamp(0, 255) as u8;
                    }
                }
            }
            (Samples::Lines(samples), true) => {
                for (from, samples) in lines.zip(samples) {
                    for (sample, value) in line(to, from).into_iter().flatten().zip(samples) {
                        *sample = (i16::from(*sample) + value).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }
}

#[inline(always)]
fn line(to: &mut [u8], from: usize) -> Option<&mut [u8; 8]> {
    to.get_mut(from..).and_then(|to| to.first_chunk_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_that_is_too_loud_for_the_fast_transform_takes_the_other_one() {
        for size in [500, 511, 512, 1000, 2047] {
            let mut block = Block::EMPTY;
            // All of one line, which make its first sample together.
            for at in 0..8 {
                block.set(8 * at, size);
            }
            let Samples::Lines(samples) = block.samples() else {
                panic!("the samples are not all the same");
            };
            assert_eq!(samples, invert_loud(&block.values), "{size}");
        }
    }
}
