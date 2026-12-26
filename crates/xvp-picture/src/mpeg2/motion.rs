//! Vectors, and what each builds on: clause 7.6.3.

use super::tables::Tables;
use crate::{Error, bits::Source};

/// How far something moves, in halves of a sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Vector {
    pub x: i32,
    pub y: i32,
}

impl Vector {
    /// The same way in colors of half the size: clause 7.6.3.7.
    pub fn halved(self, tall: bool) -> Self {
        Self {
            x: self.x / 2,
            y: if tall { self.y } else { self.y / 2 },
        }
    }
}

/// One number of a vector, given a guess and how far it can reach.
pub(super) fn number(
    bits: &mut impl Source,
    tables: &Tables,
    guess: i32,
    reach: u32,
) -> Result<i32, Error> {
    let steps = i32::from(bits.symbol(&tables.motion, |_| true)?);
    let fine = reach.clamp(1, 9) - 1;
    let mut far = steps;
    if fine > 0 && steps != 0 {
        far = ((steps.abs() - 1) << fine) + bits.take(fine)? as i32 + 1;
        far *= steps.signum();
    }
    // One that goes too far comes back from the other side.
    let half = 16 << fine;
    Ok(((guess + far + half) & (2 * half - 1)) - half)
}

/// Whether a number is within what can be reached. It has to hold for those that others build
/// on as well.
pub(super) fn reaches(number: i32, reach: u32) -> bool {
    let half = 16 << (reach.clamp(1, 9) - 1);
    (-half..half).contains(&number)
}

/// A vector for each field comes from a single one if the two are close together: clause
/// 7.6.3.6. This is the one to the field that has the other lines.
pub(super) fn other(vector: Vector, nudge: Vector, fields: i32, lower: bool) -> Vector {
    let part = |value: i32| (value * fields + i32::from(value > 0)) >> 1;
    // Its lines are half a line higher or lower.
    let lines = if lower { 1 } else { -1 };
    Vector {
        x: part(vector.x) + nudge.x,
        y: part(vector.y) + lines + nudge.y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::Bits;

    #[test]
    fn a_vector_that_goes_too_far_comes_back_from_the_other_side() {
        let tables = Tables::default();
        // One step to the right.
        let step = |guess, reach, data: &[u8]| number(&mut Bits::new(data), &tables, guess, reach);
        assert_eq!(step(0, 1, &[0b0100_0000]), Ok(1));
        assert_eq!(step(15, 1, &[0b0100_0000]), Ok(-16));
        assert_eq!(step(-16, 1, &[0b0110_0000]), Ok(15));
        assert_eq!(step(-15, 1, &[0b0110_0000]), Ok(-16));
        // What a frame leaves for a field, and the other way around, can be twice as far.
        assert_eq!(step(30, 1, &[0b1000_0000]), Ok(-2));
        assert_eq!(step(-32, 1, &[0b1000_0000]), Ok(0));
    }

    #[test]
    fn a_vector_that_reaches_further_has_more_bits() {
        let tables = Tables::default();
        // Two steps to the left, and the third of four places between them and the next.
        let read = |data: &[u8]| number(&mut Bits::new(data), &tables, 0, 3);
        assert_eq!(read(&[0b0011_1000]), Ok(-7));
        assert_eq!(read(&[0b0010_1000]), Ok(7));
        assert_eq!(read(&[0b0010_0000]), Ok(5));
        assert_eq!(read(&[0b1000_0000]), Ok(0));
        assert_eq!(read(&[0]), Err(Error::Damaged));
    }

    #[test]
    fn the_way_to_the_other_field_rounds_away_from_zero() {
        let still = Vector::default();
        let of = |x, y, fields, lower| {
            let Vector { x, y } = other(Vector { x, y }, still, fields, lower);
            (x, y)
        };
        assert_eq!(of(3, -3, 1, false), (2, -3));
        assert_eq!(of(3, -3, 1, true), (2, -1));
        assert_eq!(of(3, -3, 3, false), (5, -6));
        assert_eq!(of(-4, 4, 3, true), (-6, 7));
        let nudged = other(still, Vector { x: 1, y: -1 }, 1, true);
        assert_eq!(nudged, Vector { x: 1, y: 0 });
    }

    #[test]
    fn colors_move_half_as_far_and_never_further() {
        let halved = |x, y, tall| Vector { x, y }.halved(tall);
        assert_eq!(halved(3, -3, false), Vector { x: 1, y: -1 });
        assert_eq!(halved(-5, 4, false), Vector { x: -2, y: 2 });
        assert_eq!(halved(-5, -3, true), Vector { x: -2, y: -3 });
    }
}
