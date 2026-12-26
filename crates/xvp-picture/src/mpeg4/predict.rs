//! Taking samples from another picture: clauses 7.6.2 and 7.6.10.

use super::motion::{Motion, Vector, halve};
use super::warp::Warp;
use crate::rows::{Row, Target, take};
use crate::{Picture, Plane};
use std::ops::Add;

/// Lines of a plane: all of them, or every other one.
#[derive(Clone, Copy)]
pub(super) struct View<'a> {
    samples: &'a [u8],
    width: i32,
    height: i32,
    /// The first line, and how many lines further the next one is.
    first: i32,
    step: i32,
}

impl<'a> View<'a> {
    pub fn new(plane: &'a Plane) -> Self {
        Self {
            samples: &plane.samples,
            width: plane.stride as i32,
            height: (plane.samples.len() / plane.stride) as i32,
            first: 0,
            step: 1,
        }
    }

    /// The upper field, with the first line, or the lower one.
    fn field(self, lower: bool) -> Self {
        Self {
            first: lower.into(),
            step: 2,
            ..self
        }
    }

    /// The sample at a place. The ones at the edge go on outside of the picture. That is
    /// the edge of the whole picture for a field too, as encoders have it.
    fn at(&self, x: i32, y: i32) -> u8 {
        let y = (y * self.step + self.first).clamp(0, self.height - 1);
        self.samples[(y * self.width + x.clamp(0, self.width - 1)) as usize]
    }

    /// Whether a place and the ones to its right and below are inside of the picture.
    pub fn holds(&self, [x, y]: [i64; 2]) -> bool {
        x >= 0 && y >= 0 && x + 1 < self.width.into() && y + 1 < self.height.into()
    }

    /// The sample at a place, the next one, and both below them. `inside` says that the
    /// picture holds them all.
    #[inline(always)]
    pub fn four(&self, [x, y]: [i64; 2], inside: bool) -> [u8; 4] {
        if inside {
            let (width, at) = (self.width as usize, y as usize * self.width as usize);
            let lines = self.samples.get(at + x as usize..).unwrap_or_default();
            if let (Some([a, b, ..]), Some([c, d, ..])) =
                (lines.get(..2), lines.get(width..width + 2))
            {
                return [*a, *b, *c, *d];
            }
        }
        // Far outside, every sample is the one at the edge.
        let [x, y] = [x, y].map(|value| value.clamp(-1 << 20, 1 << 20) as i32);
        [
            self.at(x, y),
            self.at(x + 1, y),
            self.at(x, y + 1),
            self.at(x + 1, y + 1),
        ]
    }

    /// So many samples from a place on, and how far apart their lines are. They are copied
    /// if some are outside of the picture.
    fn part<'b>(
        &self,
        at: Vector,
        width: usize,
        height: usize,
        room: &'b mut Room,
    ) -> (&'b [u8], usize)
    where
        'a: 'b,
    {
        let (right, below) = (at.x + width as i32, at.y + height as i32);
        let line = |y: i32| y * self.step + self.first;
        if at.x >= 0 && at.y >= 0 && right <= self.width && line(below - 1) < self.height {
            let from = (line(at.y) * self.width + at.x) as usize;
            let stride = (self.step * self.width) as usize;
            return (&self.samples[from..], stride);
        }
        for (y, line) in (at.y..below).zip(room.chunks_exact_mut(width)) {
            for (x, sample) in (at.x..).zip(line) {
                *sample = self.at(x, y);
            }
        }
        (room, width)
    }
}

/// Room for the samples of a macroblock and those next to them.
pub(super) type Room = [u8; 17 * 17];

impl<'a> Target<'a> {
    fn new(plane: &'a mut Plane, x: i32, y: i32, mix: bool) -> Self {
        let stride = plane.stride;
        Self {
            samples: &mut plane.samples[y as usize * stride + x as usize..],
            stride,
            width: 8,
            height: 8,
            mix,
        }
    }

    /// Twice as wide and high.
    fn double(self) -> Self {
        Self {
            width: 2 * self.width,
            height: 2 * self.height,
            ..self
        }
    }

    /// Only every other line, from the first or the second one on.
    fn field(self, lower: bool) -> Self {
        Self {
            samples: &mut self.samples[usize::from(lower) * self.stride..],
            stride: 2 * self.stride,
            height: self.height / 2,
            ..self
        }
    }

    /// Fill it with eight samples at a time, given their column and line.
    pub fn fill(self, take: impl Fn(usize, usize) -> u64) {
        for (y, line) in self
            .samples
            .chunks_mut(self.stride)
            .take(self.height)
            .enumerate()
        {
            for (x, to) in line[..self.width]
                .as_chunks_mut::<8>()
                .0
                .iter_mut()
                .enumerate()
            {
                let new = take(8 * x, y);
                let new = if self.mix {
                    new.middle::<false>(u64::load(to, 0))
                } else {
                    new
                };
                new.store(to);
            }
        }
    }
}

/// Take a block whose place counts halves of a sample.
fn halves(view: View, place: Vector, down: bool, to: Target, room: &mut Room) {
    let (right, below) = (place.x & 1 == 1, place.y & 1 == 1);
    let (width, height) = (
        to.width + usize::from(right),
        to.height + usize::from(below),
    );
    let (from, step) = view.part(place.map(|value| value >> 1), width, height, room);
    if down {
        take::<true>(from, step, (right, below), to);
    } else {
        take::<false>(from, step, (right, below), to);
    }
}

/// The place of a sample in a block that is one sample longer than `size`. The block is
/// reflected at its ends.
fn reflect(at: i32, size: usize) -> usize {
    let size = size as i32;
    let at = if at < 0 { -1 - at } else { at };
    (if at > size { 2 * size + 1 - at } else { at }) as usize
}

/// The samples at so many quarters behind the fourth of eight neighbors.
#[inline(always)]
fn behind<R: Row, const DOWN: bool>(near: [R; 8], quarters: i32) -> R {
    match quarters {
        0 => near[3],
        1 => R::halfway::<DOWN>(near).middle::<DOWN>(near[3]),
        2 => R::halfway::<DOWN>(near),
        _ => R::halfway::<DOWN>(near).middle::<DOWN>(near[4]),
    }
}

/// Take a block whose place counts quarters of a sample.
fn quarters(view: View, place: Vector, down: bool, to: Target, room: &mut Room) {
    if (place.x | place.y) & 3 == 0 {
        return halves(view, place.map(|value| value >> 1), down, to, room);
    }
    let take = match (to.width, down) {
        (16, false) => filtered::<[u8; 16], false>,
        (16, true) => filtered::<[u8; 16], true>,
        (_, false) => filtered::<u64, false>,
        (_, true) => filtered::<u64, true>,
    };
    take(view, place, to, room);
}

/// The same for a block that is one row wide and not at a whole sample.
#[inline(never)]
fn filtered<R: Row, const DOWN: bool>(view: View, place: Vector, to: Target, room: &mut Room) {
    let (width, height) = (size_of::<R>(), to.height);
    let (from, step) = view.part(place.map(|value| value >> 2), width + 1, height + 1, room);
    let mut rows = [R::load(&[], 0); 17];
    for (row, line) in rows.iter_mut().zip(from.chunks(step)).take(height + 1) {
        if place.x & 3 == 0 {
            *row = R::load(line, 0);
            continue;
        }
        // Three more on each side.
        let mut long = [0; 3 + 17 + 3];
        long[3..][..width + 1].copy_from_slice(&line[..width + 1]);
        for i in 0..3 {
            long[2 - i] = line[i];
            long[width + 4 + i] = line[width - i];
        }
        *row = behind::<_, DOWN>(std::array::from_fn(|i| R::load(&long, i)), place.x & 3);
    }
    for (y, line) in to.samples.chunks_mut(to.stride).take(height).enumerate() {
        let near = |i: usize| rows[reflect(y as i32 + i as i32 - 3, height) % 17];
        let new = behind::<_, DOWN>(std::array::from_fn(near), place.y & 3);
        let new = if to.mix {
            new.middle::<false>(R::load(line, 0))
        } else {
            new
        };
        new.store(line);
    }
}

/// How to take samples.
#[derive(Clone, Copy)]
pub(super) struct Manner<'a> {
    /// Whether vectors count quarters of a sample.
    pub quarters: bool,
    /// Whether halves round down.
    pub down: bool,
    /// Whether to mix the samples with those that are there.
    pub mix: bool,
    pub warp: Option<&'a Warp>,
}

impl Manner<'_> {
    /// Copy the samples of a macroblock from another picture, given its column and row.
    pub fn take(
        &self,
        from: &Picture,
        [column, row]: [i32; 2],
        motion: Motion,
        to: &mut Picture,
        room: &mut Room,
    ) {
        let Self { down, mix, .. } = *self;
        let [luma, chroma @ ..] = &from.planes;
        let (luma, chroma) = (View::new(luma), chroma.each_ref().map(View::new));
        let [to_luma, to_chroma @ ..] = &mut to.planes;
        let unit = if self.quarters { 4 } else { 2 };
        let fine = if self.quarters { quarters } else { halves };
        let place = |vector: Vector, x: i32, y: i32| Vector {
            x: x * unit + vector.x,
            y: y * unit + vector.y,
        };
        let (x, y) = (16 * column, 16 * row);
        // Colors have half the size, so half as many steps lead to the same place.
        let color = |vector: Vector| {
            let halves = if self.quarters {
                vector.map(|value| value / 2)
            } else {
                vector
            };
            halves.map(halve)
        };
        let colors = match motion {
            Motion::Whole(vector) => {
                let target = Target::new(to_luma, x, y, mix).double();
                fine(luma, place(vector, x, y), down, target, room);
                color(vector)
            }
            Motion::Four(vectors) if self.is_whole(vectors) => {
                return self.take(from, [column, row], Motion::Whole(vectors[0]), to, room);
            }
            Motion::Four(vectors) => {
                for (block, vector) in (0..).zip(vectors) {
                    let (x, y) = (x + 8 * (block % 2), y + 8 * (block / 2));
                    let target = Target::new(to_luma, x, y, mix);
                    fine(luma, place(vector, x, y), down, target, room);
                }
                self.mean(vectors)
            }
            Motion::Fields(fields) => {
                for (own, (vector, lower)) in [false, true].into_iter().zip(fields) {
                    let target = Target::new(to_luma, x, y, mix).double().field(own);
                    let at = place(vector, x, y / 2);
                    fine(luma.field(lower), at, down, target, room);
                    let at = Vector { x, y: y / 2 } + color(vector);
                    for (plane, to) in chroma.iter().zip(&mut *to_chroma) {
                        let target = Target::new(to, x / 2, y / 2, mix).field(own);
                        halves(plane.field(lower), at, down, target, room);
                    }
                }
                return;
            }
            Motion::Warp => {
                if let Some(warp) = self.warp {
                    warp.luma(luma, [x, y], down, Target::new(to_luma, x, y, mix).double());
                    for (plane, to) in chroma.into_iter().zip(to_chroma) {
                        let (x, y) = (x / 2, y / 2);
                        warp.chroma(plane, [x, y], down, Target::new(to, x, y, mix));
                    }
                }
                return;
            }
        };
        for (plane, to) in chroma.into_iter().zip(to_chroma) {
            let target = Target::new(to, x / 2, y / 2, mix);
            halves(plane, Vector { x, y } + colors, down, target, room);
        }
    }

    /// Whether four blocks move as one. With a part of a sample in quarters they do not,
    /// because each block is reflected at its own ends.
    fn is_whole(&self, vectors: [Vector; 4]) -> bool {
        let first = vectors[0];
        vectors == [first; 4] && (!self.quarters || (first.x | first.y) & 3 == 0)
    }

    /// How far the colors move if each block of brightness has a vector of its own.
    fn mean(&self, vectors: [Vector; 4]) -> Vector {
        let shrink = if self.quarters { 2 } else { 1 };
        let halves = vectors.map(|vector| vector.map(|value| value / shrink));
        let sum = halves.into_iter().fold(Vector::default(), Vector::add);
        // An eighth of the sum, where most of what lies between goes to the half.
        sum.map(|sum| {
            let rest = match sum.abs() % 16 {
                0..3 => 0,
                3..14 => 1,
                _ => 2,
            };
            (sum.abs() / 16 * 2 + rest) * sum.signum()
        })
    }

    /// Whether every block begins within the part to show, or in line with it. Decoders do
    /// not agree on what is beyond, see `Parts::odd`.
    pub fn stays(&self, picture: &Picture, column: i32, row: i32, motion: Motion) -> bool {
        let (width, height) = (picture.width as i32, picture.height as i32);
        // Without hidden samples it makes no difference.
        let inside =
            |[x, y]: [i32; 2]| (x < width || width % 16 == 0) && (y < height || height % 16 == 0);
        let moved = |x: i32, y: i32, vector: Vector, unit: i32| {
            [x + vector.x.div_euclid(unit), y + vector.y.div_euclid(unit)]
        };
        match motion {
            Motion::Four(vectors) => {
                let unit = if self.quarters { 4 } else { 2 };
                let mut blocks = (0..).zip(vectors);
                let all = blocks.all(|(block, vector)| {
                    let (x, y) = (16 * column + 8 * (block % 2), 16 * row + 8 * (block / 2));
                    inside(moved(x, y, vector, unit))
                });
                let color = moved(8 * column, 8 * row, self.mean(vectors), 2);
                all && inside(color.map(|value| 2 * value))
            }
            Motion::Warp => {
                let begins = self.warp.and_then(|warp| warp.begins(column, row));
                begins.is_none_or(|(luma, chroma)| {
                    inside(luma) && inside(chroma.map(|value| 2 * value))
                })
            }
            _ => true,
        }
    }
}
