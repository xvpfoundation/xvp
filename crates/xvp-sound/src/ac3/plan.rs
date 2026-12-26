//! What a frame of Enhanced AC-3 decides once for all of its blocks: clause E.1.2.3.

use super::{header::Header, tables::STRATEGIES};
use crate::{Error, bits::Source};

/// How often the frame says how fine its values are: Table E.1.8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fineness {
    /// Once, for all channels.
    Frame(i32, i32),
    /// In a block, for all channels.
    Block,
    /// In a block, for each channel.
    Channel,
}

/// A channel sends no exponents in a block, and those before it stay.
pub const REUSE: u8 = 0;

#[derive(Clone, Debug)]
pub struct Plan {
    pub fineness: Fineness,
    /// Which optional parts the blocks have.
    pub splits: bool,
    pub dithers: bool,
    pub models: bool,
    pub gains: bool,
    pub deltas: bool,
    pub filler: bool,
    /// Whether channels share their high frequencies, where that is new.
    pub coupled: [Option<bool>; 6],
    /// How each block sends exponents: for the shared channel, for the full ones and
    /// for the low one.
    pub shared: [u8; 6],
    pub full: [[u8; 6]; 5],
    pub low: [u8; 6],
    /// Which of them go through the second transform.
    pub shared_fine: bool,
    pub full_fine: [bool; 5],
    pub low_fine: bool,
    /// How much the edges of copied frequencies are softened.
    pub soften: [Option<u8>; 5],
}

impl Plan {
    pub fn read(bits: &mut impl Source, header: &Header) -> Result<Self, Error> {
        let (blocks, full) = (header.blocks, header.full());
        let (each, fine) = if blocks == 6 {
            (bits.flag()?, bits.flag()?)
        } else {
            (true, false)
        };
        let fineness = bits.valid(2, |code| code < 3)?;
        let repairs = bits.flag()?;
        let mut plan = Self {
            fineness: if fineness == 1 {
                Fineness::Block
            } else {
                Fineness::Channel
            },
            splits: bits.flag()?,
            dithers: bits.flag()?,
            models: bits.flag()?,
            gains: bits.flag()?,
            deltas: bits.flag()?,
            filler: bits.flag()?,
            coupled: [None; 6],
            shared: [REUSE; 6],
            full: [[REUSE; 6]; 5],
            low: [REUSE; 6],
            shared_fine: false,
            full_fine: [false; 5],
            low_fine: false,
            soften: [None; 5],
        };
        let softens = bits.flag()?;
        let mut coupled = [false; 6];
        if header.mode > 1 {
            for block in 0..blocks {
                if block == 0 || bits.flag()? {
                    plan.coupled[block] = Some(bits.flag()?);
                }
                coupled[block] = plan.coupled[block].unwrap_or_else(|| coupled[block - 1]);
            }
        }
        plan.strategies(bits, header, each, &coupled)?;
        if header.enhanced == Some(true) && (blocks == 6 || bits.flag()?) {
            bits.skip(5 * full)?;
        }
        if fine {
            // Only for a channel whose exponents stay the same for the whole frame.
            let once = |sent: &[u8; 6]| sent.iter().filter(|&&sent| sent != REUSE).count() == 1;
            let shares = (0..6)
                .filter(|&block| plan.coupled[block].is_some() || plan.shared[block] != REUSE);
            if coupled == [true; 6] && shares.count() == 1 {
                plan.shared_fine = bits.flag()?;
            }
            for channel in 0..full {
                if once(&plan.full[channel]) {
                    plan.full_fine[channel] = bits.flag()?;
                }
            }
            if header.low && once(&plan.low) {
                plan.low_fine = bits.flag()?;
            }
        }
        if fineness == 0 {
            plan.fineness = Fineness::Frame(bits.take(6)? as i32, bits.take(4)? as i32);
        }
        if repairs {
            // An offer to cover the noise before a loud sound. It is not taken: the
            // standard leaves it to the decoder.
            for _ in 0..full {
                if bits.flag()? {
                    bits.skip(18)?;
                }
            }
        }
        if softens {
            for soften in plan.soften.iter_mut().take(full) {
                *soften = bits.optional(5)?.map(|value| value as u8);
            }
        }
        if blocks > 1 && bits.flag()? {
            // Where each block starts.
            let words = header.size / 2;
            bits.skip((blocks - 1) * (4 + words.next_power_of_two().ilog2() as usize))?;
        }
        Ok(plan)
    }

    fn strategies(
        &mut self,
        bits: &mut impl Source,
        header: &Header,
        each: bool,
        coupled: &[bool; 6],
    ) -> Result<(), Error> {
        let full = header.full();
        // A channel has nothing to reuse in the first block.
        let first = |block: usize| move |code: u32| block > 0 || code != u32::from(REUSE);
        if each {
            for block in 0..header.blocks {
                if coupled[block] {
                    let fresh = block == 0 || !coupled[block - 1];
                    self.shared[block] =
                        bits.valid(2, |code| !fresh || code != u32::from(REUSE))? as u8;
                }
                for channel in &mut self.full[..full] {
                    channel[block] = bits.valid(2, first(block))? as u8;
                }
            }
        } else {
            if header.mode > 1 && coupled.contains(&true) {
                self.shared = STRATEGIES[bits.take(5)? as usize];
            }
            for channel in &mut self.full[..full] {
                *channel = STRATEGIES[bits.take(5)? as usize];
            }
        }
        if header.low {
            for block in 0..header.blocks {
                self.low[block] = bits.valid(1, first(block))? as u8;
            }
        }
        Ok(())
    }
}
