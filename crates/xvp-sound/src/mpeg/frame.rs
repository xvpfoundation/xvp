//! What a frame holds behind its header: clauses 2.4.1.5 and 2.4.1.6, and what the numbers
//! mean: clauses 2.4.2.5, 2.4.2.6 and 2.4.3.
//!
//! First comes how many bits each band has, then how loud it is, and then its values. The
//! first part tells how long the others are, so a frame that gives away more than it has is
//! known to be damaged before any of it is heard.

use super::{
    filter::BANDS,
    header::Header,
    tables::{Row, SCALES, rows},
};
use crate::{Error, bits::Source};
use std::{iter, ops::Range};

/// Twelve values of each band, for which one scale factor counts.
pub type Part = [[f32; 12]; BANDS];

/// The parts of both channels. Layer I has only the first one.
pub type Values = [[Part; 3]; 2];

/// Values that stand next to each other in a frame, twelve times: one of a band in layer I,
/// and three in layer II.
#[derive(Clone, Copy, Debug, Default)]
pub struct Line {
    pub band: usize,
    /// The channels that have them. Both can have the same.
    first: usize,
    last: usize,
    /// How many different values there are.
    pub steps: u32,
    /// Which parts have a scale factor of their own: a number of two bits.
    pub choices: [u32; 2],
    /// What the values of each channel and part are multiplied with.
    factors: [[f32; 3]; 2],
}

impl Line {
    fn channels(&self) -> Range<usize> {
        self.first..self.last + 1
    }

    /// Three values as one number: clause 2.4.3.3.4. The first one is in the lowest place.
    #[inline(always)]
    fn group<const STEPS: u32>(bits: &mut impl Source) -> Result<[u32; 3], Error> {
        let all = STEPS.pow(3);
        let code = bits.valid(width(all - 1), |code| code < all)?;
        Ok([code % STEPS, code / STEPS % STEPS, code / (STEPS * STEPS)])
    }

    /// One value. The number with all bits set is not used, so that nothing looks like the
    /// start of a frame. If it occurs anyway, it is only a bit louder than the loudest.
    #[inline(always)]
    fn single(&self, bits: &mut impl Source) -> Result<u32, Error> {
        let fair = !bits.is_strict();
        bits.valid(width(self.steps), |code| fair || code < self.steps)
    }

    #[inline(always)]
    fn three(&self, bits: &mut impl Source) -> Result<[u32; 3], Error> {
        match self.steps {
            3 => Self::group::<3>(bits),
            5 => Self::group::<5>(bits),
            9 => Self::group::<9>(bits),
            _ => Ok([self.single(bits)?, self.single(bits)?, self.single(bits)?]),
        }
    }

    /// What a number stands for, before the scale factor: the steps lie evenly around zero.
    /// That is the same as the formula in clause 2.4.3.3.4 with the constants of Table B.4,
    /// but for a division by the number of steps, which the factor has already.
    #[inline(always)]
    fn value(&self, code: u32) -> f32 {
        (2 * code as i32 - (self.steps as i32 - 1)) as f32
    }
}

/// How many bits it takes to store a number.
const fn width(number: u32) -> u32 {
    number.ilog2() + 1
}

/// How many bits all values of a line take.
fn size(simple: bool, steps: u32) -> usize {
    let bits = match steps {
        _ if simple => width(steps),
        3 | 5 | 9 => width(steps.pow(3) - 1),
        _ => 3 * width(steps),
    };
    12 * bits as usize
}

/// Everything but the values.
pub struct Frame {
    simple: bool,
    lines: [Line; 2 * BANDS],
    count: usize,
    /// How many bits behind the header a checksum protects.
    pub protected: usize,
    /// How many bits there are behind the header.
    pub size: usize,
}

impl Frame {
    /// Read the frame up to its values. `room` is how many bits it has.
    pub fn read(header: &Header, bits: &mut impl Source, room: usize) -> Result<Self, Error> {
        let simple = header.simple;
        let bands = || {
            let bands = rows(header)
                .iter()
                .flat_map(|row| iter::repeat_n(row, row.bands));
            bands.enumerate()
        };
        // From the bound on, both channels have the same values.
        let owners = |band| {
            if band < header.bound {
                header.channels()
            } else {
                1
            }
        };
        let widths = bands().map(|(band, row)| owners(band) * row.width as usize);
        let mut frame = Self {
            simple,
            lines: [Line::default(); 2 * BANDS],
            count: 0,
            protected: widths.sum(),
            size: room,
        };
        let mut left = room.checked_sub(frame.protected).ok_or(Error::Damaged)?;
        for (band, row) in bands() {
            for owner in 0..owners(band) {
                let (first, last) = if band < header.bound {
                    (owner, owner)
                } else {
                    (0, 1)
                };
                let line = Line {
                    band,
                    first,
                    last,
                    ..Line::default()
                };
                let steps = steps(simple, line, row, bits, &mut left)?;
                if steps > 0 {
                    frame.lines[frame.count] = Line { steps, ..line };
                    frame.count += 1;
                }
            }
        }
        if !simple {
            for line in &mut frame.lines[..frame.count] {
                for channel in line.channels() {
                    // How many scale factors follow after the first one.
                    let more = |code: u32| [2, 1, 0, 1][code as usize & 3];
                    let code = bits.valid(2, |code| 6 * more(code) <= left)?;
                    left -= 6 * more(code);
                    line.choices[channel] = code;
                    frame.protected += 2;
                }
            }
        }
        for line in &mut frame.lines[..frame.count] {
            for channel in line.channels() {
                let a = scale(bits)?;
                let scales = match line.choices[channel] {
                    _ if simple => [a; 3],
                    0 => [a, scale(bits)?, scale(bits)?],
                    1 => [a, a, scale(bits)?],
                    2 => [a; 3],
                    _ => {
                        let b = scale(bits)?;
                        [a, b, b]
                    }
                };
                line.factors[channel] = scales.map(|scale| scale / line.steps as f32);
            }
        }
        frame.size -= left;
        Ok(frame)
    }

    /// The bands that have a sound.
    pub fn lines(&self) -> &[Line] {
        &self.lines[..self.count]
    }

    /// Read the values of all bands that have some.
    pub fn values(&self, bits: &mut impl Source, out: &mut Values) -> Result<(), Error> {
        for round in 0..12 {
            for line in self.lines() {
                if self.simple {
                    let value = line.value(line.single(bits)?);
                    for channel in line.channels() {
                        out[channel][0][line.band][round] = value * line.factors[channel][0];
                    }
                } else {
                    let (part, at) = (round / 4, round % 4 * 3);
                    let values = line.three(bits)?.map(|code| line.value(code));
                    for channel in line.channels() {
                        let factor = line.factors[channel][part];
                        let out = &mut out[channel][part][line.band][at..at + 3];
                        for (out, value) in out.iter_mut().zip(values) {
                            *out = value * factor;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// How many steps the values of a line have, or none if it has no sound. What they take is
/// subtracted from what is left of the frame.
fn steps(
    simple: bool,
    line: Line,
    row: &Row,
    bits: &mut impl Source,
    left: &mut usize,
) -> Result<u32, Error> {
    // Every channel has at least one scale factor, and in layer II says how many.
    let least = line.channels().len() * if simple { 6 } else { 8 };
    let cost = |code: u32| match row.steps[code as usize & 15] {
        0 if code == 0 => Some(0),
        0 => None,
        steps => Some(size(simple, steps) + least),
    };
    let code = bits.valid(row.width, |code| {
        cost(code).is_some_and(|cost| cost <= *left)
    })?;
    *left -= cost(code).unwrap_or(0);
    Ok(row.steps[code as usize & 15])
}

/// How loud a part is. The last number is not used, but some write it for silence.
fn scale(bits: &mut impl Source) -> Result<f32, Error> {
    let fair = !bits.is_strict();
    let code = bits.valid(6, |code| fair || code < 63)?;
    Ok(SCALES[code as usize & 63])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::Bits;

    /// The standard turns the highest bit of a number around and takes it as a fraction. Then
    /// come two constants for each number of steps: Table B.4.
    #[test]
    fn a_number_stands_for_what_the_table_says() {
        for (steps, bits, factor, shift) in [
            (3, 2, 1.333_333_333_33, 0.5),
            (5, 3, 1.6, 0.5),
            (7, 3, 1.142_857_142_86, 0.25),
            (9, 4, 1.777_777_777_77, 0.5),
            (15, 4, 1.066_666_666_66, 0.125),
            (31, 5, 1.032_258_064_52, 0.0625),
            (1023, 10, 1.000_977_517_11, 0.001_953_125),
            (65535, 16, 1.000_015_259_02, 0.000_030_517_58),
        ] {
            let line = Line {
                steps,
                ..Line::default()
            };
            for code in 0..steps {
                let half = f64::from(1 << (bits - 1));
                let wanted = factor * ((f64::from(code) - half) / half + shift);
                let found = f64::from(line.value(code)) / f64::from(steps);
                assert!((found - wanted).abs() < 1e-9, "{code} of {steps}");
            }
        }
    }

    #[test]
    fn the_first_of_three_values_is_in_the_lowest_place() {
        // 5 is 2 + 3 * 1, and 25 more is 5 * 5 * 1. Neither has as much as the last code.
        assert_eq!(Line::group::<3>(&mut Bits::new(&[5 << 3])), Ok([2, 1, 0]));
        assert_eq!(Line::group::<5>(&mut Bits::new(&[29 << 1])), Ok([4, 0, 1]));
        let nine = (8 + 9 * 7 + 81 * 6_u16) << 6;
        let nine = nine.to_be_bytes();
        assert_eq!(Line::group::<9>(&mut Bits::new(&nine)), Ok([8, 7, 6]));
        // There are only 27, 125 and 729 of them.
        let wrong = Bits::new(&[27 << 3]);
        assert_eq!(Line::group::<3>(&mut { wrong }), Err(Error::Damaged));
        let wrong = Bits::new(&[125 << 1]);
        assert_eq!(Line::group::<5>(&mut { wrong }), Err(Error::Damaged));
    }

    #[test]
    fn a_number_with_all_bits_set_is_a_bit_louder_than_the_loudest() {
        let line = Line {
            steps: 7,
            ..Line::default()
        };
        let code = line.single(&mut Bits::new(&[0xff])).unwrap();
        assert_eq!(line.value(code) / 7., 8. / 7.);
    }

    /// Table B.5, for frames without any sound. What both sides share is there only once.
    #[test]
    fn a_checksum_protects_every_number_of_the_allocation() {
        for (header, protected) in [
            // Layer I with two channels, one, and bounds of 4 and 16 bands.
            ([0xff, 0xff, 0xc4, 0x00], 256),
            ([0xff, 0xff, 0xc4, 0xc0], 128),
            ([0xff, 0xff, 0xc4, 0x40], 144),
            ([0xff, 0xff, 0xc4, 0x70], 192),
            // The same for layer II.
            ([0xff, 0xfd, 0xa4, 0x00], 176),
            ([0xff, 0xfd, 0xa4, 0xc0], 88),
            ([0xff, 0xfd, 0xa4, 0x40], 104),
            ([0xff, 0xfd, 0xa4, 0x70], 147),
        ] {
            let header = Header::read(&mut Bits::new(&header)).unwrap();
            let frame = Frame::read(&header, &mut Bits::new(&[0; 32]), 256).unwrap();
            assert_eq!(frame.protected, protected, "{header:?}");
        }
    }

    /// A frame of layer II with one channel and a sound in its lowest band.
    fn scales(choice: u32, numbers: &[u32]) -> [f32; 3] {
        let bits = [(4, 1), (4, 0), (4, 0)].into_iter();
        let quiet = [(4, 0); 8].into_iter().chain([(3, 0); 12]);
        let bits = bits.chain(quiet).chain([(2, 0); 4]).chain([(2, choice)]);
        let bits = bits.chain(numbers.iter().map(|&number| (6, number)));
        let bits = bits.flat_map(|(count, value)| (0..count).rev().map(move |at| value >> at & 1));
        let bits: Vec<u32> = bits.chain([0; 200]).collect();
        let bytes = bits
            .chunks(8)
            .map(|bits| bits.iter().fold(0, |byte, bit| byte << 1 | *bit as u8));
        let bytes: Vec<u8> = bytes.collect();
        // 64 kbit/s and 48 kHz.
        let header = Header::read(&mut Bits::new(&[0xff, 0xfd, 0x44, 0xc0])).unwrap();
        let frame = Frame::read(&header, &mut Bits::new(&bytes), 8 * bytes.len()).unwrap();
        assert_eq!(frame.lines().len(), 1);
        assert_eq!(frame.protected, 88 + 2);
        assert_eq!(frame.size, 88 + 2 + 6 * numbers.len() + 12 * 5);
        // They are thirds of an octave, and the factor has the three steps, too.
        frame.lines()[0].factors[0].map(|factor| 3. * (1. - (factor * 3.).log2()))
    }

    #[test]
    fn parts_share_scale_factors_as_the_frame_says() {
        let near = |found: [f32; 3], wanted: [f32; 3]| {
            let close = |(a, b): (f32, f32)| (a - b).abs() < 1e-3;
            assert!(iter::zip(found, wanted).all(close), "{found:?} {wanted:?}");
        };
        near(scales(0, &[3, 9, 27]), [3., 9., 27.]);
        near(scales(1, &[3, 9]), [3., 3., 9.]);
        near(scales(2, &[3]), [3., 3., 3.]);
        near(scales(3, &[3, 9]), [3., 9., 9.]);
        // Not in the standard, but in files.
        near(scales(2, &[63]), [63., 63., 63.]);
    }
}
