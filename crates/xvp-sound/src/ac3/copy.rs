//! High frequencies made from low ones: clause E.2.6.
//!
//! A channel can end early. The decoder then repeats its upper part above that end,
//! mixes in some noise, and gives each band the loudness of the original.

use super::{
    bands::{Bands, Joins},
    values::{Noise, scale},
};
use crate::{Error, bits::Source};
use std::ops::Range;

/// Where a sub-band starts: Table E.2.11.
const fn start_of(part: usize) -> usize {
    25 + 12 * part
}

/// Which sub-bands belong to the band below them, unless a frame says otherwise:
/// Table E.1.10.
pub const USUAL: Joins = Joins::usual(0b1_0101_0101_0000_0000);

/// What the copying of a frame looks like.
#[derive(Clone, Debug)]
pub struct Copying {
    /// Where the copied part starts.
    source: usize,
    /// The sub-bands to fill.
    parts: Range<usize>,
    bands: Bands,
}

/// What it looks like for one channel.
#[derive(Clone, Debug)]
pub struct Copied {
    /// How loud each band is, and how much of it is noise.
    bands: Vec<(f32, f32)>,
}

#[cfg(any(test, feature = "lab"))]
impl Copied {
    /// Whether it has no noise.
    pub fn is_exact(&self) -> bool {
        self.bands.iter().all(|&(_, share)| share == 0.)
    }
}

impl Copying {
    /// `joins` is what the blocks before said about the bands.
    pub fn read(bits: &mut impl Source, block: usize, joins: &mut Joins) -> Result<Self, Error> {
        let source = bits.take(2)?;
        let first = |code: u32| if code < 6 { code + 2 } else { 2 * code - 3 };
        let end = |code: u32| if code < 3 { code + 5 } else { 2 * code + 3 };
        let start = first(bits.valid(3, |code| first(code) > source)?);
        let end = end(bits.valid(3, |code| end(code) > start)?);
        let parts = start as usize..end as usize;
        joins.read(bits, block, false, parts.start + 1..parts.end)?;
        let bands = Bands::new(parts.clone(), start_of, *joins);
        Ok(Self {
            source: start_of(source as usize),
            parts,
            bands,
        })
    }

    /// Where the values that the frame stores end.
    pub fn start(&self) -> usize {
        start_of(self.parts.start)
    }

    /// The first sub-band to fill.
    pub fn first(&self) -> usize {
        self.parts.start
    }

    /// Whether what a channel said before fits these bands.
    pub fn fits(&self, channel: &Copied) -> bool {
        channel.bands.len() == self.bands.len()
    }

    /// Read how a channel fills its bands.
    pub fn read_channel(&self, bits: &mut impl Source) -> Result<Copied, Error> {
        let noise = bits.noise(5)? as f32 / 32.;
        let more = 3 * bits.take(2)? as u8;
        let end = start_of(self.parts.end) as f32;
        let mut bands = Vec::with_capacity(self.bands.len());
        for band in self.bands.iter() {
            let middle = band.start as f32 + band.len() as f32 / 2.;
            let share = (middle / end - noise).clamp(0., 1.);
            bands.push((32. * scale(bits, 2, more)?, share));
        }
        Ok(Copied { bands })
    }

    /// Fill the bands of a channel.
    pub fn fill(
        &self,
        channel: &Copied,
        soften: Option<u8>,
        noise: &mut Noise,
        values: &mut [f32; 256],
    ) {
        let end = self.start();
        let mut from = self.source;
        // The borders at which neighbors do not fit together.
        let mut borders = vec![end];
        for band in self.bands.iter() {
            if from + band.len() > end {
                from = self.source;
                if band.start != end {
                    borders.push(band.start);
                }
            }
            for at in band {
                if from == end {
                    from = self.source;
                }
                values[at] = values[from];
                from += 1;
            }
        }
        // The noise is as loud as the band before its borders are softened.
        let loud: Vec<f32> = self
            .bands
            .iter()
            .map(|band| {
                let len = band.len() as f32;
                (values[band].iter().map(|value| value * value).sum::<f32>() / len).sqrt()
            })
            .collect();
        if let Some(code) = soften {
            // Table E.2.12.
            let step = |depth: i32| (-(f32::from(code) + 1.) * depth as f32 / 15.).exp2();
            for border in borders {
                for (value, depth) in values[border - 2..].iter_mut().zip([1, 2, 3, 2, 1]) {
                    *value *= step(depth);
                }
            }
        }
        for ((band, &(scale, share)), loud) in self.bands.iter().zip(&channel.bands).zip(loud) {
            // Even noise between -1 and 1 has a power of a third.
            let noisy = loud * (share * 3.).sqrt() * scale;
            let clean = (1. - share).sqrt() * scale;
            for value in &mut values[band] {
                *value = *value * clean + noise.next() * noisy;
            }
        }
    }
}
