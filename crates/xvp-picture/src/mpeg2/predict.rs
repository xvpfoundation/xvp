//! Taking samples from another picture: clauses 7.6.4 to 7.6.7.

use crate::Plane;

/// Lines of a plane: all of them, or every other one.
#[derive(Clone, Copy)]
pub(super) struct View<'a> {
    samples: &'a [u8],
    /// Samples from one line to the next.
    pub stride: usize,
    width: i32,
    height: i32,
}

/// Room for the samples of a macroblock and those next to them.
pub(super) type Room = [u8; ROOM * ROOM];
/// Samples from one line of a room to the next.
pub(super) const ROOM: usize = 17;

/// A place that counts halves of a sample, and how much to take there.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
}

impl Spot {
    /// Whether it is between two samples, across and down.
    pub fn between(self) -> (bool, bool) {
        (self.x & 1 == 1, self.y & 1 == 1)
    }

    /// The first sample, and how many are needed across and down.
    fn part(self) -> (i32, i32, usize, usize) {
        let (right, below) = self.between();
        let (width, height) = (
            self.width + usize::from(right),
            self.height + usize::from(below),
        );
        (self.x >> 1, self.y >> 1, width, height)
    }
}

impl<'a> View<'a> {
    /// So many lines of a plane, or those of its upper or lower field.
    pub fn new(plane: &'a Plane, lines: usize, lower: Option<bool>) -> Self {
        let first = if lower == Some(true) { plane.stride } else { 0 };
        let fields = if lower.is_some() { 2 } else { 1 };
        Self {
            samples: plane.samples.get(first..).unwrap_or_default(),
            stride: fields * plane.stride,
            width: plane.stride as i32,
            height: (lines / fields) as i32,
        }
    }

    /// Whether all samples that a spot needs are in the picture. Those of a good stream are.
    pub fn holds(&self, spot: Spot) -> bool {
        let (x, y, width, height) = spot.part();
        x >= 0 && y >= 0 && x + width as i32 <= self.width && y + height as i32 <= self.height
    }

    /// The samples from a spot on, if they are all in the picture.
    #[inline(always)]
    pub fn part(&self, spot: Spot) -> Option<&'a [u8]> {
        if !self.holds(spot) {
            return None;
        }
        let from = (spot.y >> 1) as usize * self.stride + (spot.x >> 1) as usize;
        self.samples.get(from..)
    }

    /// Copy the samples for a spot. Outside of the picture, those at its edge go on.
    #[inline(never)]
    pub fn copy(&self, spot: Spot, room: &mut Room) {
        let (x, y, width, height) = spot.part();
        for (y, to) in (y..).zip(room.as_chunks_mut::<ROOM>().0.iter_mut().take(height)) {
            let line = y.clamp(0, (self.height - 1).max(0)) as usize * self.stride;
            let line = self.samples.get(line..).unwrap_or_default();
            for (x, to) in (x..).zip(to.iter_mut().take(width)) {
                let x = x.clamp(0, (self.width - 1).max(0)) as usize;
                *to = line.get(x).copied().unwrap_or_default();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{Target, take};

    /// A plane of 24 by 32 samples that tell where they are.
    fn plane() -> Plane {
        let sample = |at: usize| (3 * (at % 24) + 7 * (at / 24)) as u8;
        Plane {
            stride: 24,
            samples: (0..24 * 32).map(sample).collect(),
        }
    }

    fn sample(plane: &Plane, x: i32, y: i32) -> u16 {
        let (x, y) = (x.clamp(0, 23) as usize, y as usize);
        plane.samples[y * plane.stride + x].into()
    }

    /// Take blocks from everywhere, and a little beyond.
    fn check(width: usize) {
        let plane = plane();
        for lower in [None, Some(false), Some(true)] {
            let (step, first) = match lower {
                None => (1, 0),
                Some(lower) => (2, i32::from(lower)),
            };
            let view = View::new(&plane, 32, lower);
            for (x, y) in (-5..20).flat_map(|x| (-5..60).map(move |y| (x, y))) {
                let spot = Spot {
                    x,
                    y,
                    width,
                    height: 4,
                };
                let mut made = vec![100; width * 4];
                let mix = (x + y) % 3 == 0;
                let target = Target {
                    samples: &mut made,
                    stride: width,
                    width,
                    height: 4,
                    mix,
                };
                let mut room = [0; _];
                match view.part(spot) {
                    Some(from) => take::<false>(from, view.stride, spot.between(), target),
                    None => {
                        view.copy(spot, &mut room);
                        take::<false>(&room, ROOM, spot.between(), target);
                    }
                }
                let last = 32 / step - 1;
                for (at, made) in made.into_iter().enumerate() {
                    let (right, down) = ((at % width) as i32, (at / width) as i32);
                    let (x, y) = (x + 2 * right, y + 2 * down);
                    let at = |x: i32, y: i32| sample(&plane, x, y.clamp(0, last) * step + first);
                    let (left, above) = (x >> 1, y >> 1);
                    let (right, below) = (left + (x & 1), above + (y & 1));
                    let upper = at(left, above) + at(right, above);
                    let mut expected = (upper + at(left, below) + at(right, below) + 2) >> 2;
                    if mix {
                        expected = (expected + 100 + 1) >> 1;
                    }
                    assert_eq!(u16::from(made), expected, "{lower:?} {x} {y}");
                }
            }
        }
    }

    #[test]
    fn blocks_are_the_middle_of_up_to_four_samples() {
        check(8);
        check(16);
    }
}
