//! One shared channel for the high frequencies of several: clauses 6.4 and E.2.5.
//!
//! Each channel that takes part gets the same values, but its own loudness per band.

use super::{
    bands::{Bands, Joins},
    values::{halved, scale},
};
use crate::{Error, bits::Source};
use std::ops::Range;

/// Which sub-bands belong to the band below them, unless a frame says otherwise:
/// Tables E.1.12 and E.1.13.
pub const USUAL: [Joins; 2] = [
    Joins::usual(0b11_1110_1101_0000_0000),
    Joins::usual(0b11_1011_1010_1010_0000_0000),
];

#[derive(Clone, Debug)]
pub struct Sharing {
    /// Whether it is the newer kind with finer steps of loudness.
    enhanced: bool,
    pub range: Range<usize>,
    pub bands: Bands,
    /// Whether the right channel can be the negative of the shared one.
    phased: bool,
}

/// Where a sub-band starts: Tables 6.24 and E.2.9.
const fn start_of(part: usize) -> usize {
    37 + 12 * part
}

const fn enhanced_start_of(part: usize) -> usize {
    if part < 4 {
        13 + 6 * part
    } else {
        start_of(part - 4)
    }
}

impl Sharing {
    #[cfg(any(test, feature = "lab"))]
    pub fn is_enhanced(&self) -> bool {
        self.enhanced
    }

    /// Read how the channels share. `ends` is the sub-band where the frequencies
    /// start that are copied instead. AC-3 always tells the bands.
    pub fn read(
        bits: &mut impl Source,
        block: usize,
        plain: bool,
        stereo: bool,
        ends: Option<usize>,
        joins: &mut Joins,
        negative: &u32,
    ) -> Result<Self, Error> {
        // FFmpeg goes on turning bands around after a block says that none is.
        let fair = !bits.is_strict() || plain || *negative == 0;
        let phased = stereo && bits.valid(1, |code| fair || code == 1)? == 1;
        let end = |code: u32| ends.map_or(code as usize + 3, |copy| copy - 1);
        let highest = end(15);
        let start = bits.valid(4, |code| (code as usize) < highest)? as usize;
        let end = match ends {
            Some(_) => highest,
            None => end(bits.valid(4, |code| end(code) > start)?),
        };
        joins.read(bits, block, plain, start + 1..end)?;
        Ok(Self {
            enhanced: false,
            range: start_of(start)..start_of(end),
            bands: Bands::new(start..end, start_of, *joins),
            phased,
        })
    }

    /// The same for the newer kind.
    pub fn read_enhanced(
        bits: &mut impl Source,
        block: usize,
        ends: Option<usize>,
        joins: &mut Joins,
    ) -> Result<Self, Error> {
        let first = |code: u32| match code as usize {
            code @ 0..3 => 2 * code,
            code @ 3..13 => code + 2,
            code => 2 * code - 10,
        };
        let end = |code: u32| ends.map_or(code as usize + 7, |copy| copy + 3);
        let highest = end(15);
        let start = first(bits.valid(4, |code| first(code) < highest)?);
        let end = match ends {
            Some(_) => highest,
            None => end(bits.valid(4, |code| end(code) > start)?),
        };
        joins.read(bits, block, false, (start + 1).max(9)..end)?;
        Ok(Self {
            enhanced: true,
            range: enhanced_start_of(start)..enhanced_start_of(end),
            bands: Bands::new(start..end, enhanced_start_of, *joins),
            phased: false,
        })
    }

    /// Read how loud each band is in the channels that take part. `scales` has None
    /// for the others, and an empty list for a channel that must tell.
    pub fn read_scales(
        &mut self,
        bits: &mut impl Source,
        plain: bool,
        mut scales: Vec<Option<&mut Vec<f32>>>,
        negative: &mut u32,
    ) -> Result<(), Error> {
        let count = self.bands.len();
        if self.enhanced {
            bits.skip(1)?;
        }
        let mut told = false;
        let mut first = true;
        for scales in scales.iter_mut().filter_map(Option::as_mut) {
            // Outside of AC-3 the first time goes without saying.
            let must = scales.len() != count;
            let fresh = !plain && scales.is_empty();
            let tells = fresh || bits.valid(1, |code| !must || code == 1)? == 1;
            let more = self.enhanced && !first && (fresh || bits.flag()?);
            if tells {
                told = true;
                scales.clear();
                let master = if self.enhanced {
                    0
                } else {
                    3 * bits.take(2)? as u8
                };
                for _ in 0..count {
                    scales.push(if self.enhanced {
                        fine_step(bits.take(5)?)
                    } else {
                        8. * scale(bits, 4, master)?
                    });
                }
            }
            if self.enhanced && !first {
                // Room for a description of phases that never came to be.
                bits.skip(if more { 9 * (count - 1) } else { 0 } + 1)?;
            }
            first = false;
        }
        if self.phased && told {
            *negative = 0;
            for band in 0..count {
                *negative |= bits.take(1)? << band;
            }
        }
        Ok(())
    }

    /// The bands and what a channel multiplies their values by.
    pub fn scaled<'a>(
        &'a self,
        channel: usize,
        scales: &'a [f32],
        negative: u32,
    ) -> impl Iterator<Item = (Range<usize>, f32)> + 'a {
        let negative = if channel == 1 && self.phased {
            negative
        } else {
            0
        };
        self.bands
            .iter()
            .zip(scales)
            .enumerate()
            .map(move |(at, (band, &scale))| {
                (
                    band,
                    if negative >> at & 1 == 1 {
                        -scale
                    } else {
                        scale
                    },
                )
            })
    }
}

/// A loudness in steps of 1.5 dB: Table E.2.10.
fn fine_step(code: u32) -> f32 {
    match code {
        0 => 1.,
        31 => 0.,
        code => [27., 23., 19., 16.][(code as usize - 1) % 4] / 32. * halved((code as u8 - 1) / 4),
    }
}
