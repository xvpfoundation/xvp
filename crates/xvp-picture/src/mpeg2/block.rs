//! The frequencies of a block: clauses 7.2 to 7.4.

use super::tables::{Event, Events, Tables};
use crate::{Error, bits::Bits, bits::Source, block::Block};

/// What the hot part of this decoder asks for besides single values.
pub(super) trait Reader: Source {
    /// How many zeros come before the next frequency of a block, and its level. None if
    /// there is no other one. `first` says that there has to be one, so that the shortest
    /// code can mean something else. `old` says how levels without a code are written.
    fn step(
        &mut self,
        codes: &Events,
        first: bool,
        old: bool,
        test: impl Fn(u32, i32) -> bool,
    ) -> Result<Option<(u32, i32)>, Error>;

    /// Whether a part of the picture ends here.
    fn ends(&mut self) -> bool;

    /// Whether to leave out what decoders may round in different ways. Only a made-up
    /// stream has that choice.
    fn is_even(&self) -> bool {
        false
    }
}

impl Reader for Bits<'_> {
    #[inline(always)]
    fn step(
        &mut self,
        codes: &Events,
        first: bool,
        old: bool,
        test: impl Fn(u32, i32) -> bool,
    ) -> Result<Option<(u32, i32)>, Error> {
        let ahead = self.ahead();
        // At the beginning, one bit stands for a one. The next one is its sign.
        if first && ahead >> 63 == 1 {
            self.skip(2);
            return Ok(Some((0, 1 - 2 * (ahead >> 62 & 1) as i32)));
        }
        let event = codes.find(ahead);
        let (run, level) = if event.level() > 0 {
            self.skip(event.length() + 1);
            // The sign turns all bits and adds one.
            let sign = (ahead >> (63 - event.length()) & 1) as i32;
            (event.run(), (event.level() as i32 ^ -sign) + sign)
        } else {
            match event.run() {
                Event::END => {
                    self.skip(event.length());
                    return Ok(None);
                }
                Event::ESCAPE => {
                    let (run, level, length) = plain(ahead, old)?;
                    self.skip(length);
                    (run, level)
                }
                _ => return Err(Error::Damaged),
            }
        };
        if test(run, level) {
            Ok(Some((run, level)))
        } else {
            Err(Error::Damaged)
        }
    }

    fn ends(&mut self) -> bool {
        self.ahead() >> (64 - 23) == 0
    }
}

/// A run and a level without a code, and how many bits they have together with the code that
/// says so: clause 7.2.2.3, and 2.4.3.7 of ISO/IEC 11172-2.
#[inline(never)]
fn plain(ahead: u64, old: bool) -> Result<(u32, i32, u32), Error> {
    let (run, rest) = ((ahead << 6 >> 58) as u32, ahead << 12);
    let (level, length) = if old {
        // Eight bits are enough for most. Two of their values say that eight more follow.
        let short = i32::from((rest >> 56) as u8 as i8);
        let more = (rest >> 48 & 0xff) as i32;
        match short {
            0 => (more, 16),
            -128 => (more - 256, 16),
            _ => (short, 8),
        }
    } else {
        ((rest as i64 >> 52) as i32, 12)
    };
    if level == 0 || level == -2048 {
        return Err(Error::Damaged);
    }
    Ok((run, level, 6 + 6 + length))
}

/// How coarse each frequency is, in the order in which a block stores them.
pub(super) type Weights = [[u8; 64]; 4];

/// How to read the blocks of a macroblock.
#[derive(Clone, Copy)]
pub(super) struct Manner<'a> {
    pub tables: &'a Tables,
    /// Whether it is MPEG-1.
    pub old: bool,
    /// Whether there are only averages.
    pub bare: bool,
    /// How many bits an average has more than eight.
    pub precision: u32,
    /// Whether blocks without another picture have codes of their own.
    pub other_codes: bool,
    /// The places in the order in which a block stores them.
    pub order: &'a [u8; 64],
    pub weights: &'a Weights,
    /// How coarse this macroblock is.
    pub scale: i32,
}

/// What so many bits stand for. A number that begins with a zero is negative.
fn difference(value: u32, length: u32) -> i32 {
    let negative = length > 0 && value >> (length - 1) == 0;
    value as i32 - if negative { (1 << length) - 1 } else { 0 }
}

/// Whether a block of one frequency has samples that every decoder rounds to the same.
fn is_even(value: i32) -> bool {
    value % 8 == 0 || value % 2 != 0
}

impl Manner<'_> {
    /// A block that needs no other picture. `average` is that of the last one, and becomes
    /// that of this one.
    pub fn intra(
        &self,
        bits: &mut impl Reader,
        color: bool,
        average: &mut i32,
    ) -> Result<Block, Error> {
        let (strict, even) = (bits.is_strict(), bits.is_even());
        let step = 8 >> self.precision;
        let last = *average;
        let fits = |change: i32| {
            let value = last + change;
            !strict
                || (0..256 << self.precision).contains(&value) && (!even || is_even(value * step))
        };
        let codes = &self.tables.averages[usize::from(color)];
        let length = bits.symbol(codes, |_| true)?.into();
        let value = bits.valid(length, |value| fits(difference(value, length)))?;
        *average = last + difference(value, length);
        let mut block = Block::EMPTY;
        block.set(0, (*average * step).clamp(-2048, 2047));
        if !self.bare {
            let events = &self.tables.events[usize::from(self.other_codes)];
            self.read(
                bits,
                &mut block,
                events,
                &self.weights[2 * usize::from(color)],
                1,
            )?;
        }
        Ok(block)
    }

    /// What is different from another picture.
    pub fn inter(&self, bits: &mut impl Reader, color: bool) -> Result<Block, Error> {
        let mut block = Block::EMPTY;
        let [events, _] = &self.tables.events;
        self.read(
            bits,
            &mut block,
            events,
            &self.weights[2 * usize::from(color) + 1],
            0,
        )?;
        Ok(block)
    }

    /// The frequencies from a place on. The first one is an average that is stored in
    /// another way if the block needs no other picture.
    #[inline(always)]
    fn read(
        &self,
        bits: &mut impl Reader,
        block: &mut Block,
        events: &Events,
        weights: &[u8; 64],
        from: usize,
    ) -> Result<(), Error> {
        let (strict, even) = (bits.is_strict(), bits.is_even());
        // Between two pictures, a level stands for the middle of what it can be.
        let half = i32::from(from == 0);
        // The value of a level without its sign: clause 7.4.2.
        let value = |at: usize, level: i32| {
            let step = i32::from(weights[at % 64]) * self.scale;
            let value = ((2 * level.abs() + half) * step) >> 5;
            // MPEG-1 has no even ones: clause 2.4.4.1 of ISO/IEC 11172-2.
            if self.old && value > 0 {
                (value - 1) | 1
            } else {
                value
            }
        };
        let mut at = from;
        loop {
            let step = bits.step(events, at == 0, self.old, |run, level| {
                let at = at + run as usize;
                let fits =
                    || value(at, level) < 2048 && (!even || at == 0 && is_even(value(at, level)));
                at < 64 && (!strict || fits())
            })?;
            let Some((run, level)) = step else { break };
            at += run as usize;
            let value = value(at, level);
            let value = if level < 0 {
                -value.min(2048)
            } else {
                value.min(2047)
            };
            block.set(self.order[at % 64], value);
            at += 1;
        }
        if !self.old {
            // Clause 7.4.4. For an average alone it only matters if that is exactly between two
            // numbers.
            block.make_odd(|average| average & 7 == 4);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tables::ZIGZAG;
    use super::*;

    /// What the only level of a block becomes, if everything is as coarse as it gets.
    fn loudest(level: u8) -> i16 {
        // The code before numbers, no zeros, the level, and the end of the block.
        let data = [0b0000_0100, level >> 4, level << 4 | 0xf, 0b1010_0000];
        let manner = Manner {
            tables: &Tables::default(),
            old: false,
            bare: false,
            precision: 0,
            other_codes: false,
            order: &ZIGZAG,
            weights: &[[255; 64]; 4],
            scale: 112,
        };
        let block = manner.inter(&mut Bits::new(&data), false);
        block.unwrap_or(Block::EMPTY).values[0][0]
    }

    #[test]
    fn no_frequency_has_more_than_twelve_bits() {
        assert_eq!(loudest(0x7f), 2047);
        assert_eq!(loudest(0x80), -2048);
    }
}
