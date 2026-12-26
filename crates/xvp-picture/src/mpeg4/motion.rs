//! Where a macroblock takes its samples from: clauses 7.6.3 to 7.6.9.

use super::tables::Tables;
use crate::{Error, bits::Source};
use std::ops::{Add, Sub};

/// A distance in halves or quarters of a sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Vector {
    pub x: i32,
    pub y: i32,
}

impl Vector {
    /// Do the same to both numbers.
    pub fn map(self, change: impl Fn(i32) -> i32) -> Self {
        Self {
            x: change(self.x),
            y: change(self.y),
        }
    }
}

impl Add for Vector {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

impl Sub for Vector {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            x: self.x - other.x,
            y: self.y - other.y,
        }
    }
}

/// How a macroblock of another picture is moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Motion {
    /// As a whole.
    Whole(Vector),
    /// Each block of 8 by 8 by itself.
    Four([Vector; 4]),
    /// The lines of each field by themselves, and whether they come from the lower field.
    Fields([(Vector, bool); 2]),
    /// With the background.
    Warp,
}

/// What a macroblock leaves for others: the ones next to it, and the one at the same
/// place in a picture before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Trace {
    /// The vector of each block of 8 by 8. Zero without another picture.
    pub vectors: [Vector; 4],
    /// The vectors of the two fields, if it has them.
    pub fields: Option<[(Vector, bool); 2]>,
    /// It is a copy of the same place, and nothing else was said about it.
    pub skipped: bool,
}

impl Trace {
    pub fn new(motion: Motion) -> Self {
        let (vectors, fields) = match motion {
            Motion::Whole(vector) => ([vector; 4], None),
            Motion::Four(vectors) => (vectors, None),
            Motion::Fields(fields) => {
                // Both together, in lines of the whole picture.
                let sum = fields[0].0 + fields[1].0;
                let vector = Vector {
                    x: halve(sum.x),
                    y: sum.y,
                };
                ([vector; 4], Some(fields))
            }
            Motion::Warp => ([Vector::default(); 4], None),
        };
        Self {
            vectors,
            fields,
            skipped: false,
        }
    }
}

/// Half of a distance. What lies between two steps goes to the half in the middle.
pub(super) fn halve(value: i32) -> i32 {
    value >> 1 | value & 1
}

/// The vectors in a picture as far as it is decoded.
pub(super) struct Traces<'a> {
    pub all: &'a [Trace],
    /// Macroblocks in a row.
    pub across: usize,
    /// The first one of this part of the picture. Nothing before it counts.
    pub first: usize,
}

impl Traces<'_> {
    /// The vector that a block most likely has, given the ones next to it. `own` are the
    /// blocks of the same macroblock that are known.
    pub fn guess(&self, at: usize, block: usize, own: &[Vector; 4]) -> Vector {
        let (column, across) = (at % self.across, self.across);
        let near = |is: bool, back: usize, block: usize| {
            let place = at
                .checked_sub(back)
                .filter(|&place| is && place >= self.first);
            place.map(|place| self.all[place].vectors[block])
        };
        let left = |block| near(column > 0, 1, block);
        let above = |block| near(true, across, block);
        let right = || near(column + 1 < across, across - 1, 2);
        let candidates = match block {
            0 => [left(1), above(2), right()],
            1 => [Some(own[0]), above(3), right()],
            2 => [left(3), Some(own[0]), Some(own[1])],
            _ => [Some(own[2]), Some(own[0]), Some(own[1])],
        };
        let mut known = candidates.iter().flatten();
        match (known.next(), known.next()) {
            (None, _) => Vector::default(),
            (Some(&only), None) => only,
            _ => {
                let [a, b, c] = candidates.map(Option::unwrap_or_default);
                Vector {
                    x: median(a.x, b.x, c.x),
                    y: median(a.y, b.y, c.y),
                }
            }
        }
    }
}

fn median(a: i32, b: i32, c: i32) -> i32 {
    a.max(b).min(a.min(b).max(c))
}

/// Read by how much a vector differs from the guess. `reach` says how far it can go.
pub(super) fn vector(
    bits: &mut impl Source,
    tables: &Tables,
    guess: Vector,
    reach: u32,
) -> Result<Vector, Error> {
    let mut one = |guess: i32| {
        let steps = i32::from(bits.symbol(&tables.distance, |_| true)?);
        if steps == 0 {
            return Ok(guess);
        }
        let negative = bits.flag()?;
        let rest = bits.take(reach - 1)? as i32;
        let distance = ((steps - 1) << (reach - 1)) + rest + 1;
        let value = guess + if negative { -distance } else { distance };
        // The far end follows the near one.
        let half = 16 << reach;
        Ok((value + half).rem_euclid(2 * half) - half)
    };
    Ok(Vector {
        x: one(guess.x)?,
        y: one(guess.y)?,
    })
}

/// When a picture between two others is shown: how long after the first one, and how long
/// the second one is after that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Between {
    pub since: i64,
    pub whole: i64,
    /// The same in fields, two for every picture.
    pub fields: (i64, i64),
    pub top_first: bool,
}

/// The vectors of a macroblock that moves like the one at the same place in the picture
/// after it, up to a small difference.
pub(super) fn direct(trace: &Trace, delta: Vector, time: Between) -> [Motion; 2] {
    let split = |vector: Vector, since: i64, whole: i64| {
        let part = |value: i32, time: i64| (i64::from(value) * time / whole) as i32;
        let before = vector.map(|value| part(value, since)) + delta;
        let after = |delta: i32, before: i32, value: i32| match delta {
            0 => part(value, since - whole),
            _ => before - value,
        };
        let after = Vector {
            x: after(delta.x, before.x, vector.x),
            y: after(delta.y, before.y, vector.y),
        };
        (before, after)
    };
    let Some(fields) = trace.fields else {
        let whole = |vector| split(vector, time.since, time.whole);
        let first = trace.vectors[0];
        let both = if trace.vectors == [first; 4] {
            [whole(first); 4]
        } else {
            trace.vectors.map(whole)
        };
        return [
            Motion::Four(both.map(|(before, _)| before)),
            Motion::Four(both.map(|(_, after)| after)),
        ];
    };
    let mut both = [(Vector::default(), Vector::default()); 2];
    for (field, ((vector, lower), both)) in fields.iter().zip(&mut both).enumerate() {
        // How much later this field is than the one it comes from.
        let later = field as i64 - i64::from(*lower);
        let later = if time.top_first { later } else { -later };
        let (since, whole) = time.fields;
        *both = split(*vector, since + later, (whole + later).max(1));
    }
    let [upper, lower] = both;
    [
        Motion::Fields([(upper.0, fields[0].1), (lower.0, fields[1].1)]),
        Motion::Fields([(upper.1, false), (lower.1, true)]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Vector {
        Vector { x, y }
    }

    #[test]
    fn a_guess_is_the_middle_of_what_is_known() {
        let mut all = vec![Trace::default(); 6];
        for (i, trace) in all.iter_mut().enumerate() {
            trace.vectors = std::array::from_fn(|block| at(10 * i as i32, block as i32));
        }
        let own = [at(1, 1), at(2, 2), at(3, 3), at(4, 4)];
        let guess = |first, place, block| {
            let traces = Traces {
                all: &all,
                across: 3,
                first,
            };
            traces.guess(place, block, &own)
        };
        // Nothing, one and two of the three.
        assert_eq!(guess(0, 0, 0), at(0, 0));
        assert_eq!(guess(0, 1, 0), at(0, 1));
        assert_eq!(guess(0, 3, 0), at(0, 2));
        assert_eq!(guess(0, 4, 0), at(20, 2));
        assert_eq!(guess(0, 5, 0), at(20, 1));
        assert_eq!(guess(0, 4, 3), at(2, 2));
        // A part of the picture that began one before.
        assert_eq!(guess(3, 4, 0), at(30, 1));
        assert_eq!(guess(2, 4, 0), at(20, 1));
        assert_eq!(guess(4, 4, 1), at(1, 1));
    }

    #[test]
    fn a_picture_in_the_middle_moves_half_as_far() {
        let time = Between {
            since: 1,
            whole: 2,
            ..Between::default()
        };
        let trace = Trace::new(Motion::Whole(at(9, -9)));
        let [before, after] = direct(&trace, at(0, 0), time);
        assert_eq!(before, Motion::Four([at(4, -4); 4]));
        assert_eq!(after, Motion::Four([at(-4, 4); 4]));
        let [before, after] = direct(&trace, at(1, 0), time);
        assert_eq!(before, Motion::Four([at(5, -4); 4]));
        assert_eq!(after, Motion::Four([at(-4, 4); 4]));
    }
}
