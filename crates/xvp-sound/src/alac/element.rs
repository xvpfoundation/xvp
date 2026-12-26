//! One or two channels of a packet.

use super::{
    codes::{self, Codes},
    cookie::Info,
    predict,
};
use crate::{Error, bits::Source};

/// What comes in front of the samples.
#[derive(Clone, Copy)]
pub(super) struct Element {
    /// How many samples each channel has.
    pub samples: u32,
    /// How many low bits of each sample are kept apart from everything else.
    pub low: u32,
    /// Whether the samples follow as they are.
    pub is_plain: bool,
    /// How many bits a sample has in what is guessed.
    pub depth: u32,
}

/// How the samples of a channel are guessed.
#[derive(Clone, Copy)]
pub(super) struct Guess {
    /// If this is not zero, the differences themselves are guessed as well.
    pub twice: u32,
    /// The sum of all products loses so many bits.
    pub shift: u32,
    /// How fast the code for differences learns, in quarters.
    pub factor: u32,
    weights: [i16; predict::REPEAT],
    order: usize,
}

impl Element {
    /// Read it. All elements of a packet have the same number of samples.
    pub fn read(
        bits: &mut impl Codes,
        info: &Info,
        samples: Option<u32>,
        channels: u32,
    ) -> Result<Self, Error> {
        // Which one of its kind this is, and some bits that nobody has used so far.
        bits.take(4)?;
        bits.valid(12, |unused| unused == 0)?;
        let is_short = bits.flag()?;
        let low = 8 * bits.valid(2, |bytes| bytes < 3 && 8 * bytes < info.depth)?;
        let is_plain = bits.flag()?;
        let fits = |count: u32| {
            let same = samples.is_none_or(|samples| samples == count);
            same && (1..=info.samples).contains(&count)
        };
        let count = if is_short {
            let high = samples.unwrap_or(info.samples) >> 16;
            let high = bits.valid(16, |value| value <= high)? << 16;
            high | bits.valid(16, |value| fits(high | value))?
        } else {
            info.samples
        };
        // A difference of two channels has one more bit.
        let depth = info.depth - low + channels - 1;
        let can_pack = depth <= 32 && info.limit > 0;
        if !fits(count) || !is_plain && !can_pack || bits.is_strict() && is_plain && low > 0 {
            return Err(Error::Damaged);
        }
        Ok(Self {
            samples: count,
            low,
            is_plain,
            depth,
        })
    }

    /// Read the samples.
    pub fn decode(
        &self,
        bits: &mut impl Codes,
        info: &Info,
        low: &mut Vec<u16>,
        out: &mut [Vec<i32>],
    ) -> Result<(), Error> {
        bits.begin(self, info, out.len())?;
        let samples = self.samples as usize;
        for channel in &mut *out {
            channel.resize(samples, 0);
        }
        if self.is_plain {
            for at in 0..samples {
                for channel in &mut *out {
                    *channel.get_mut(at).ok_or(Error::Damaged)? = bits.sample(info.depth)?;
                }
            }
            return Ok(());
        }
        let (shift, weight) = bits.mix()?;
        let mut guesses = [None, None];
        for guess in guesses.iter_mut().take(out.len()) {
            *guess = Some(bits.guess()?);
        }
        low.clear();
        if self.low > 0 {
            for _ in 0..samples * out.len() {
                low.push(bits.low(self.low)?);
            }
        }
        for (at, (channel, guess)) in out.iter_mut().zip(guesses.iter().flatten()).enumerate() {
            bits.aim(at, guess, self.depth)?;
            codes::differences(bits, info, guess.factor, self.depth, channel)?;
            if guess.twice > 0 {
                predict::undo(&[0; predict::REPEAT], 0, self.depth, channel);
            }
            predict::undo(guess.weights(), guess.shift, self.depth, channel);
        }
        if let [first, second] = &mut *out {
            join(first, second, shift, weight);
        }
        if self.low > 0 {
            let count = out.len();
            for (at, channel) in out.iter_mut().enumerate() {
                let low = low.iter().skip(at).step_by(count);
                for (sample, low) in channel.iter_mut().zip(low) {
                    *sample = *sample << self.low | i32::from(*low);
                }
            }
        }
        Ok(())
    }
}

impl Guess {
    pub fn read(bits: &mut impl Source) -> Result<Self, Error> {
        let (twice, shift) = (bits.take(4)?, bits.take(4)?);
        let factor = bits.take(3)?;
        let order = bits.take(5)? as usize;
        let mut weights = [0; predict::REPEAT];
        for weight in weights.iter_mut().take(order) {
            *weight = bits.signed(16)? as i16;
        }
        Ok(Self {
            twice,
            shift,
            factor,
            weights,
            order,
        })
    }

    /// The one of the newest sample comes first.
    pub fn weights(&self) -> &[i16] {
        self.weights.get(..self.order).unwrap_or_default()
    }
}

/// Turn a mix of two channels and their difference into the left and the right one. Without
/// a weight they were never mixed.
fn join(first: &mut [i32], second: &mut [i32], shift: u32, weight: i32) {
    if weight == 0 {
        return;
    }
    for (a, b) in first.iter_mut().zip(second) {
        let part = b.wrapping_mul(weight) >> shift;
        let left = a.wrapping_add(*b).wrapping_sub(part);
        (*a, *b) = (left, left.wrapping_sub(*b));
    }
}
