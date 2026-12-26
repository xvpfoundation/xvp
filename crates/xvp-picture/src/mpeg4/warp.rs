//! A background that moves as a whole, and can turn and grow: clause 7.8.

use super::header::{Head, Layer};
use super::motion::Vector;
use super::predict::View;
use crate::rows::Target;

/// Where each sample of the background was in the picture before.
#[derive(Clone, Debug)]
pub(super) struct Warp {
    /// Steps between two samples, as a power of two.
    fine: u32,
    luma: Plan,
    chroma: Plan,
}

/// A place that depends on the column and the row in the same way everywhere.
#[derive(Clone, Copy, Debug)]
struct Plan {
    /// The place for the first column and row, and how it changes with each. The numbers
    /// are so many times too big.
    start: [i64; 2],
    column: [i64; 2],
    row: [i64; 2],
    /// A power of two.
    size: i64,
}

impl Plan {
    /// The places of so many samples in a line. They round to the nearest step, halves
    /// upwards.
    #[inline(always)]
    fn along<const N: usize>(&self, x: i32, y: i32) -> [[i64; 2]; N] {
        let shift = self.size.trailing_zeros();
        let first = [0, 1].map(|i| {
            let place = self.column[i] * i64::from(x) + self.row[i] * i64::from(y);
            self.start[i] + place + self.size / 2
        });
        std::array::from_fn(|at| [0, 1].map(|i| (first[i] + self.column[i] * at as i64) >> shift))
    }
}

/// Divide and round to the nearest number, halves away from zero.
fn divide(value: i64, by: i64) -> i64 {
    (value.abs() + by / 2) / by * value.signum()
}

impl Warp {
    /// The background of a picture, if it has one.
    pub fn new(layer: &Layer, head: &Head) -> Option<Self> {
        let (points, exact) = layer.warps?;
        let fine = 1 + exact;
        let steps = 1_i64 << fine;
        let ratio = 16 / steps;
        let (width, height) = (layer.width as i64, layer.height as i64);
        let moved = head.corners.map(|corner| corner.map(i64::from));
        // Each corner differs from the first one.
        let corner = |i: usize, x: i64, y: i64| {
            let first = if i > 0 { moved[0] } else { [0; 2] };
            let shift = |axis: usize| moved[i][axis] + first[axis];
            [
                steps / 2 * (2 * x + shift(0)),
                steps / 2 * (2 * y + shift(1)),
            ]
        };
        let first = corner(0, 0, 0);
        let (wide, high) = (power(width), power(height));
        // Where a corner would be if the picture had a size that divides well.
        let stretched = |corner: [i64; 2], place: [i64; 2], at: [i64; 2], size: i64, full: i64| {
            [0, 1].map(|i| {
                let near = (size - full) * (ratio * first[i]);
                let far = full * (ratio * corner[i] - 16 * place[i]);
                16 * at[i] + divide(near + far, size)
            })
        };
        let right = stretched(corner(1, width, 0), [width, 0], [wide, 0], width, wide);
        let below = stretched(corner(2, 0, height), [0, height], [0, high], height, high);
        let along = [0, 1].map(|i| right[i] - ratio * first[i]);
        let down = [0, 1].map(|i| below[i] - ratio * first[i]);
        let (column, row, size) = match points {
            0 | 1 => ([steps, 0], [0, steps], 1),
            // It turns and grows, but keeps its shape.
            2 => (along, [-along[1], along[0]], wide * ratio),
            _ => (
                along.map(|value| value * high),
                down.map(|value| value * wide),
                wide * high * ratio,
            ),
        };
        let luma = Plan {
            start: first.map(|value| value * size),
            column,
            row,
            size,
        };
        let chroma = if points < 2 {
            Plan {
                start: first.map(|value| value >> 1 | value & 1),
                ..luma
            }
        } else {
            Plan {
                start: [0, 1].map(|i| column[i] + row[i] + 2 * size * first[i] - size / ratio * 16),
                column: column.map(|value| 4 * value),
                row: row.map(|value| 4 * value),
                size: 4 * size,
            }
        };
        Some(Self { fine, luma, chroma })
    }

    /// Take the brightness of a macroblock at a place.
    pub fn luma(&self, view: View, place: [i32; 2], down: bool, to: Target) {
        self.take(view, &self.luma, place, down, to);
    }

    /// Take one of its colors.
    pub fn chroma(&self, view: View, place: [i32; 2], down: bool, to: Target) {
        self.take(view, &self.chroma, place, down, to);
    }

    fn take(&self, view: View, plan: &Plan, [x, y]: [i32; 2], down: bool, to: Target) {
        let steps = 1 << self.fine;
        let round = steps * steps / 2 - i32::from(down);
        to.fill(|right, below| {
            let places = plan.along::<8>(x + right as i32, y + below as i32);
            let whole = places.map(|place| place.map(|value| value >> self.fine));
            // They lie on a line, so what holds both ends holds all.
            let inside = view.holds(whole[0]) && view.holds(whole[7]);
            u64::from_ne_bytes(std::array::from_fn(|i| {
                let [right, below] = places[i].map(|value| value as i32 & (steps - 1));
                let [a, b, c, d] = view.four(whole[i], inside).map(i32::from);
                let upper = (steps - right) * a + right * b;
                let lower = (steps - right) * c + right * d;
                let sum = (steps - below) * upper + below * lower + round;
                (sum >> (2 * self.fine)) as u8
            }))
        });
    }

    /// Where the brightness and the colors of a macroblock begin, if the background only
    /// moves to a side.
    pub fn begins(&self, column: i32, row: i32) -> Option<([i32; 2], [i32; 2])> {
        let same = [self.luma.size << self.fine, 0];
        let place = |plan: &Plan, size: i32| {
            let [place] = plan.along(size * column, size * row);
            place.map(|value| (value >> self.fine) as i32)
        };
        (self.luma.column == same).then(|| (place(&self.luma, 16), place(&self.chroma, 8)))
    }

    /// How far a macroblock moved on average, for the vectors next to it.
    pub fn average(&self, column: i32, row: i32, quarters: bool, reach: u32) -> Vector {
        let mut sum = [0; 2];
        for below in 0..16 {
            let (x, y) = (16 * column, 16 * row + below);
            for (right, place) in (0..).zip(self.luma.along::<16>(x, y)) {
                sum[0] += place[0] - (i64::from(x + right) << self.fine);
                sum[1] += place[1] - (i64::from(y) << self.fine);
            }
        }
        let limit = 16_i64 << reach;
        let shift = 8 + self.fine - if quarters { 2 } else { 1 };
        let mean = |sum: i64| {
            let mean = divide(sum, 1 << shift);
            mean.clamp(-limit, limit - 1) as i32
        };
        Vector {
            x: mean(sum[0]),
            y: mean(sum[1]),
        }
    }
}

/// The smallest power of two that is not below a size.
fn power(size: i64) -> i64 {
    size.max(1).unsigned_abs().next_power_of_two() as i64
}
