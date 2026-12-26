//! The frequencies of a block: clauses 7.4.1 to 7.4.4.

use super::header::difference;
use super::tables::{COLUMNS_FIRST, Event, Events, ROWS_FIRST, Tables, ZIGZAG};
use crate::{Error, bits::Source, block::Block};

/// The average of a block that has none.
const MIDDLE: i32 = 1024;

/// What a block without another picture leaves for the ones next to it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Edge {
    /// The average of the block.
    average: i16,
    /// Its first row and its first column, without the average.
    row: [i16; 7],
    column: [i16; 7],
}

/// The blocks next to one: to its left, above that and above itself. Each comes with the
/// coarseness of its macroblock.
pub(super) type Near = [Option<(Edge, i32)>; 3];

/// How to read the blocks of a macroblock.
#[derive(Clone, Copy)]
pub(super) struct Manner<'a> {
    /// How coarse all frequencies are.
    pub scale: i32,
    /// How coarse each of them is, without and with another picture.
    pub matrices: Option<&'a [[u8; 64]; 2]>,
    /// Whether every block stores its frequencies by columns.
    pub columns: bool,
    /// Whether averages have codes of their own.
    pub averages: bool,
    /// Whether the first row or column builds on the block next to it.
    pub edges: bool,
}

/// Divide and round to the nearest number, halves away from zero.
fn divide(value: i32, by: i32) -> i32 {
    (value.abs() + by / 2) / by * value.signum()
}

/// What a value can be.
fn limited(value: i32) -> i32 {
    value.clamp(-2048, 2047)
}

/// Keep a frequency to what it can be. Decoders do so in different ways, so a stream should
/// not depend on it.
fn checked(bits: &impl Source, value: i32) -> Result<i32, Error> {
    let limited = limited(value);
    if bits.is_strict() && value != limited {
        return Err(Error::Damaged);
    }
    Ok(limited)
}

impl Manner<'_> {
    /// What one step of an average is worth.
    fn step(&self, color: bool) -> i32 {
        match (color, self.scale) {
            (_, ..5) => 8,
            (false, 5..9) => 2 * self.scale,
            (false, 9..25) => self.scale + 8,
            (false, _) => 2 * self.scale - 16,
            (true, 5..25) => (self.scale + 13) / 2,
            (true, _) => self.scale - 6,
        }
    }

    /// A block that needs no other picture. `coded` says whether there is more than an
    /// average.
    pub fn intra(
        &self,
        bits: &mut impl Source,
        tables: &Tables,
        near: Near,
        color: bool,
        coded: bool,
    ) -> Result<(Block, Edge), Error> {
        let step = self.step(color);
        let average = |at: usize| near[at].map_or(MIDDLE, |(edge, _)| edge.average.into());
        let [left, corner, above] = [0, 1, 2].map(average);
        // The one that changed less on the way here is a better guess.
        let from_above = (left - corner).abs() < (corner - above).abs();
        let guess = divide(if from_above { above } else { left }, step);

        let fits = |value: i32| (0..=2047).contains(&((guess + value) * step));
        let mut first = 0;
        if self.averages {
            let codes = &tables.averages[usize::from(color)];
            let length = bits.symbol(codes, |_| true)?.into();
            let value = bits.valid(length, |value| fits(difference(value, length)))?;
            first = difference(value, length);
            if length > 8 {
                bits.one()?;
            }
        }
        let order = match (self.columns, self.edges, from_above) {
            (true, ..) | (_, true, false) => &COLUMNS_FIRST,
            (_, true, true) => &ROWS_FIRST,
            _ => &ZIGZAG,
        };
        let mut block = Block::EMPTY;
        // The first row and column are not complete before the neighbor is added.
        let mut row = [0; 8];
        let mut column = [0; 8];
        if coded {
            let from = usize::from(self.averages);
            frequencies(bits, &tables.intra, order, from, |bits, at, level| {
                if at < 8 {
                    row[at] = level;
                } else if at % 8 == 0 {
                    column[at / 8 % 8] = level;
                } else {
                    block.set(down(at), checked(bits, self.weigh(at, level, true))?);
                }
                Ok(())
            })?;
        }
        first += row[0] + guess;

        // The first row or column of the neighbor, as this block would count it.
        let side = near[if from_above { 2 } else { 0 }].filter(|_| self.edges);
        if let Some((edge, scale)) = side {
            let (values, line) = match from_above {
                true => (edge.row, &mut row),
                false => (edge.column, &mut column),
            };
            for (place, value) in line[1..].iter_mut().zip(values) {
                *place += divide(i32::from(value) * scale, self.scale);
            }
        }
        let average = limited(first * step);
        if bits.is_strict() && first * step != average.max(0) {
            return Err(Error::Damaged);
        }
        let mut edge = Edge {
            average: average as i16,
            ..Edge::default()
        };
        block.set(0, average);
        for (line, kept, stride) in [(&row, &mut edge.row, 1), (&column, &mut edge.column, 8)] {
            for (i, value) in line.iter().enumerate().skip(1) {
                if *value != 0 {
                    let value = checked(bits, *value)?;
                    kept[i - 1] = value as i16;
                    let at = i * stride;
                    block.set(down(at), checked(bits, self.weigh(at, value, true))?);
                }
            }
        }
        if self.matrices.is_some() {
            block.make_odd(matters);
        }
        Ok((block, edge))
    }

    /// What a block adds to another picture.
    pub fn inter(&self, bits: &mut impl Source, tables: &Tables) -> Result<Block, Error> {
        let mut block = Block::EMPTY;
        let order = if self.columns {
            &COLUMNS_FIRST
        } else {
            &ZIGZAG
        };
        frequencies(bits, &tables.inter, order, 0, |bits, at, level| {
            block.set(down(at), checked(bits, self.weigh(at, level, false))?);
            Ok(())
        })?;
        if self.matrices.is_some() {
            block.make_odd(matters);
        }
        Ok(block)
    }

    /// Turn steps, but not zero, into a frequency.
    #[inline]
    fn weigh(&self, at: usize, steps: i32, intra: bool) -> i32 {
        let (scale, sign) = (self.scale, steps.signum());
        match self.matrices {
            None => sign * (scale * (2 * steps.abs() + 1) - (1 - scale % 2)),
            Some(matrices) => {
                let weight = i32::from(matrices[usize::from(!intra)][at % 64]);
                let twice = 2 * steps + if intra { 0 } else { sign };
                twice * weight * scale / 16
            }
        }
    }
}

/// Whether a one in the last place matters for a block that has only an average. For the
/// others it can, because the transform rounds twice.
fn matters(average: i16) -> bool {
    average & 7 != 0
}

/// A place that counts row by row, as it counts down the columns.
fn down(at: usize) -> u8 {
    (at % 8 * 8 + at / 8 % 8) as u8
}

/// Read frequencies in a given order, starting with one of them. `put` gets the place of
/// each and how many steps it has.
#[inline]
fn frequencies<S: Source>(
    bits: &mut S,
    events: &Events,
    order: &[u8; 64],
    first: usize,
    mut put: impl FnMut(&S, usize, i32) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut at = first;
    loop {
        // One that is not the last needs room for another.
        let fits = |last: bool, run: u32| at + run as usize + usize::from(!last) < 64;
        let (event, flag) = bits.symbol_and_flag(&events.codes, |event| {
            event.level == 0 || fits(event.last, event.run.into())
        })?;
        let (last, run, level) = if event.level > 0 {
            (event.last, event.run.into(), signed(event.level, flag))
        } else {
            escaped(bits, flag, events, fits)?
        };
        at += run as usize;
        put(bits, order[at % 64].into(), level)?;
        at += 1;
        if last {
            return Ok(());
        }
    }
}

fn signed(level: u8, negative: bool) -> i32 {
    let level = i32::from(level);
    if negative { -level } else { level }
}

/// An event that has no code of its own. `other` is the first bit behind the code that says
/// so.
#[inline(never)]
fn escaped(
    bits: &mut impl Source,
    other: bool,
    events: &Events,
    fits: impl Fn(bool, u32) -> bool,
) -> Result<(bool, u32, i32), Error> {
    let far = |event: Event| events.runs[usize::from(event.last)][usize::from(event.level)] + 1;
    let (event, run, level) = if !other {
        // It has a code, but for less than its level.
        let event = bits.symbol(&events.codes, |event| {
            event.level > 0 && fits(event.last, event.run.into())
        })?;
        let known = events.levels[usize::from(event.last)][usize::from(event.run)];
        (event, event.run, event.level + known)
    } else if !bits.flag()? {
        // It has a code, but for less zeros.
        let event = bits.symbol(&events.codes, |event| {
            event.level > 0 && fits(event.last, (event.run + far(event)).into())
        })?;
        (event, event.run + far(event), event.level)
    } else {
        let last = bits.flag()?;
        let run = bits.valid(6, |run| fits(last, run))?;
        bits.one()?;
        let level = bits.valid(12, |level| level % 2048 != 0)? as i32;
        bits.one()?;
        return Ok((last, run, level << 20 >> 20));
    };
    Ok((event.last, run.into(), signed(level, bits.flag()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{block::Samples, transform::invert_low};

    #[test]
    fn a_one_that_does_not_matter_changes_no_sample() {
        for average in (-2048..2048).filter(|average| !matters(*average)) {
            let mut block = Block::EMPTY;
            block.set(0, average.into());
            block.make_odd(matters);
            let Samples::Flat(value) = block.samples() else {
                panic!("the samples are all the same");
            };
            block.values[7][7] = 1;
            assert_eq!(invert_low(&block.values), [[value; 8]; 8], "{average}");
        }
    }
}
