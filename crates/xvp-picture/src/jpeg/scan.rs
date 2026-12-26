//! Decoding a scan, unit by unit: ITU-T T.81, clauses E.2, F.2 and G.2.

use super::bits::Source;
use super::codes::{Codes, REST, signed};
use super::header::Scan;
use super::tables::ZIGZAG;
use crate::Error;
use std::ops::Range;

/// The frequencies of a block. The [tables](ZIGZAG) say which is where.
pub(super) type Block = [i16; 64];

/// Whether a block has nothing but an average.
pub(super) fn is_flat(block: &Block) -> bool {
    block.iter().skip(1).fold(0, |all, value| all | value) == 0
}

/// What goes from one unit to the next, until a restart.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct State {
    /// The last average of each component.
    averages: [i32; 4],
    /// So many blocks have nothing in this scan, or nothing new.
    empty: u32,
}

/// How large a frequency of a made-up picture can be, and the sum of all in a block. No picture
/// needs more, and other decoders calculate with 16 bits.
const LARGEST: i32 = 1023;
const SUM: i32 = 4000;

/// Go through all units of a scan. `each` decodes one or more, and is told which one is next and
/// how many are left until the next restart. The result are the units that are not in the data.
pub(super) fn run<S: Source>(
    bits: &mut S,
    total: usize,
    interval: usize,
    mut each: impl FnMut(&mut S, &mut State, usize, usize) -> Result<usize, Error>,
) -> Vec<Range<usize>> {
    let mut missing = Vec::new();
    let (mut at, mut number) = (0, 0);
    loop {
        let end = match interval {
            0 => total,
            _ => total.min(at + interval),
        };
        let mut state = State::default();
        while at < end {
            match each(bits, &mut state, at, end - at) {
                Ok(done) => at += done,
                Err(_) => {
                    missing.push(at..end);
                    at = end;
                }
            }
        }
        if at >= total {
            return missing;
        }
        let Some(lost) = bits.restart(number) else {
            missing.push(at..total);
            return missing;
        };
        if lost > 0 {
            let next = total.min(at + lost * interval);
            missing.push(at..next);
            at = next;
        }
        number += lost + 1;
    }
}

/// The average of a block, which counts from the one before it.
#[inline(always)]
fn average<S: Source>(
    bits: &mut S,
    codes: &Codes,
    last: &mut i32,
    worth: i32,
) -> Result<i32, Error> {
    let before = *last;
    let difference = bits.difference(codes, |difference| {
        ((before + difference) * worth).abs() <= LARGEST
    })?;
    *last = before.wrapping_add(difference);
    Ok(last.wrapping_mul(worth))
}

/// A whole block, with frequencies that are so coarse. Says which one is the last that is not
/// zero.
#[inline(always)]
pub(super) fn whole<S: Source>(
    bits: &mut S,
    state: &mut State,
    turn: usize,
    codes: [&Codes; 2],
    steps: &[u16; 64],
    block: &mut Block,
) -> Result<usize, Error> {
    let last = &mut state.averages[turn % 4];
    block[0] = average(bits, codes[0], last, steps[0].into())? as i16;
    let mut at = 1;
    let mut sum = 0;
    while at < 64 {
        let step = bits.step(codes[1], |step| {
            let place = at + step.zeros as usize;
            let worth = |place: usize| (step.value * i32::from(steps[place])).abs();
            let fits = |worth| worth <= LARGEST && worth + sum <= SUM;
            // Zeros alone only come before something else.
            let last = 63 - usize::from(step.value == 0);
            step.zeros == REST || place <= last && fits(worth(place))
        })?;
        at += step.zeros as usize;
        let value = step.value * i32::from(steps[at % 64]);
        if S::IS_MADE_UP {
            sum += value.abs();
        }
        // At the end of a block this writes one more zero.
        block[usize::from(ZIGZAG[at % 64]) % 64] = value as i16;
        at += 1;
    }
    const REST_PLACES: usize = REST as usize;
    if !bits.is_within() || (65..REST_PLACES).contains(&at) {
        return Err(Error::Damaged);
    }
    Ok(if at == 64 { 63 } else { at - REST_PLACES - 2 })
}

/// A scan that makes a picture better: clause G.1.
pub(super) struct Better<'a> {
    pub scan: &'a Scan,
    /// The codes of each component of the scan, for averages and for the rest.
    pub codes: &'a [[&'a Codes; 2]],
    /// How coarse a frequency is at most. Only a made-up picture has to know.
    pub coarsest: i32,
}

impl Better<'_> {
    /// How much the lowest bit is worth that this scan brings.
    fn worth(&self) -> i32 {
        1 << self.scan.after
    }

    /// The average of a block: clause G.1.2.1.
    pub fn average<S: Source>(
        &self,
        bits: &mut S,
        state: &mut State,
        turn: usize,
        block: &mut Block,
    ) -> Result<(), Error> {
        let worth = self.worth();
        if self.scan.before.is_none() {
            let last = &mut state.averages[turn % 4];
            let codes = self.codes.get(turn).ok_or(Error::Damaged)?[0];
            average(bits, codes, last, worth * self.coarsest)?;
            block[0] = last.wrapping_mul(worth) as i16;
        } else if bits.take(1, |_| true)? == 1 {
            block[0] |= worth as i16;
        }
        if bits.is_within() {
            Ok(())
        } else {
            Err(Error::Damaged)
        }
    }

    /// The frequencies of a block in the band of the scan. `left` blocks follow until the next
    /// restart, with this one. Says for how many of them that was all.
    pub fn band<S: Source>(
        &self,
        bits: &mut S,
        state: &mut State,
        block: &mut Block,
        left: usize,
    ) -> Result<usize, Error> {
        let codes = self.codes.first().ok_or(Error::Damaged)?[1];
        let done = if self.scan.before.is_none() {
            self.first(bits, state, codes, block, left)?;
            // Nobody has to look at blocks without anything.
            let done = std::mem::take(&mut state.empty).max(1) as usize;
            done.min(left)
        } else {
            self.again(bits, state, codes, block, left)?;
            1
        };
        if bits.is_within() {
            Ok(done)
        } else {
            Err(Error::Damaged)
        }
    }

    /// The sum of all frequencies but the average.
    fn sum(&self, block: &Block) -> i32 {
        let all = block.iter().skip(1).map(|value| i32::from(*value).abs());
        all.sum::<i32>() * self.coarsest
    }

    /// How many blocks end here, this one included. The code says how many bits that number has.
    fn ends<S: Source>(bits: &mut S, size: u32, left: usize) -> Result<u32, Error> {
        let more = bits.take(size, |more| ((1 << size) + more) as usize <= left)?;
        Ok((1 << size) + more)
    }

    /// The higher bits of the frequencies: clause G.1.2.2.
    fn first<S: Source>(
        &self,
        bits: &mut S,
        state: &mut State,
        codes: &Codes,
        block: &mut Block,
        left: usize,
    ) -> Result<(), Error> {
        let [mut at, end] = self.scan.band;
        let worth = self.worth();
        // The next scans can double it.
        let mut sum = if S::IS_MADE_UP { self.sum(block) } else { 0 };
        let fits = |value: i32, sum: i32| {
            let value = value.abs() * worth * self.coarsest;
            value <= LARGEST / 2 && value + sum <= SUM / 2
        };
        while at <= end {
            let symbol = bits.symbol(codes, |symbol| {
                let (zeros, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
                match (zeros, size) {
                    (..15, 0) => 1 << zeros <= left,
                    // Zeros alone only come before something else.
                    (_, 0) => at + zeros < end,
                    _ => at + zeros <= end && fits(1 << (size - 1), sum),
                }
            })?;
            let (zeros, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
            if size == 0 && zeros < 15 {
                state.empty = Self::ends(bits, zeros as u32, left)?;
                return Ok(());
            }
            at += zeros;
            if at > end {
                return Err(Error::Damaged);
            }
            if size > 0 {
                let value = bits.take(size, |bits| fits(signed(bits, size), sum))?;
                let value = signed(value, size).wrapping_mul(worth);
                block[usize::from(ZIGZAG[at % 64]) % 64] = value as i16;
                if S::IS_MADE_UP {
                    sum = self.sum(block);
                }
            }
            at += 1;
        }
        Ok(())
    }

    /// One more bit of each frequency, and those that begin with it: clause G.1.2.3.
    fn again<S: Source>(
        &self,
        bits: &mut S,
        state: &mut State,
        codes: &Codes,
        block: &mut Block,
        left: usize,
    ) -> Result<(), Error> {
        let [mut at, end] = self.scan.band;
        let worth = self.worth() as i16;
        while state.empty == 0 && at <= end {
            let more = self.coarsest * self.worth();
            let is_full = S::IS_MADE_UP && (more > LARGEST / 2 || self.sum(block) + more > SUM / 2);
            let rest = ZIGZAG[at % 64..=end % 64].iter();
            let zeros = rest.filter(|place| block[usize::from(**place) % 64] == 0);
            let symbol = bits.symbol(codes, |symbol| match (symbol >> 4, symbol & 15) {
                (size @ ..15, 0) => 1 << size <= left,
                (_, 1) if is_full => false,
                (_, 0) => zeros.clone().count() > 16,
                (skipped, 1) => usize::from(skipped) < zeros.clone().count(),
                _ => false,
            })?;
            let value = match (symbol >> 4, symbol & 15) {
                (size @ ..15, 0) => {
                    state.empty = Self::ends(bits, size.into(), left)?;
                    break;
                }
                (_, 0) => 0,
                (_, 1) if bits.take(1, |_| true)? == 1 => worth,
                (_, 1) => -worth,
                _ => return Err(Error::Damaged),
            };
            // Go past so many that still are zero, to the place of the new one. The others on
            // the way get their next bit.
            let mut zeros = symbol >> 4;
            loop {
                if at > end {
                    return Err(Error::Damaged);
                }
                let place = &mut block[usize::from(ZIGZAG[at % 64]) % 64];
                at += 1;
                if *place != 0 {
                    correct(bits, place, worth)?;
                } else if zeros == 0 {
                    *place = value;
                    break;
                } else {
                    zeros -= 1;
                }
            }
        }
        if state.empty > 0 {
            // Most of these blocks have nothing that could get a bit.
            let rest = if is_flat(block) {
                &[]
            } else {
                &ZIGZAG[at % 64..=end % 64]
            };
            for place in rest {
                let place = &mut block[usize::from(*place) % 64];
                if *place != 0 {
                    correct(bits, place, worth)?;
                }
            }
            state.empty -= 1;
        }
        Ok(())
    }
}

/// The next bit of a frequency that is not zero any more.
#[inline]
fn correct<S: Source>(bits: &mut S, value: &mut i16, worth: i16) -> Result<(), Error> {
    if bits.take(1, |_| true)? == 1 {
        *value = value.saturating_add(worth * value.signum());
    }
    Ok(())
}
