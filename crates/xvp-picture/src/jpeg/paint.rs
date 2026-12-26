//! From the components of a picture to its planes.
//!
//! A [`Picture`] has its colors at half the size in both directions. Many cameras store more of
//! them, some less, and those have to change. A color belongs to the middle of the samples that
//! share it, in a stream as well as in a picture, so the middle of two is the right one.

use super::header::Frame;
use crate::{Picture, Plane};
use std::ops::Range;

/// How the samples of a component lie over those of a plane, in one direction. Both numbers
/// count samples of the brightness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Way {
    from: usize,
    to: usize,
}

/// How the samples of a component lie over those of its plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fit([Way; 2]);

impl Way {
    /// The first and the last of the samples that a sample of the plane covers. There are never
    /// more than two, and often it is the same one.
    fn pair(self, at: usize, count: usize) -> [usize; 2] {
        let pair = [self.to * at, self.to * at + self.to - 1];
        pair.map(|place| (place / self.from).min(count.saturating_sub(1)))
    }
}

impl Fit {
    /// For one component of a picture. The first is the brightness.
    pub fn new(frame: &Frame, part: usize) -> Self {
        let (most, often) = (frame.most(), frame.parts[part].often);
        Self([0, 1].map(|way| Way {
            from: most[way] / often[way],
            to: 1 + usize::from(part > 0),
        }))
    }

    /// Whether every sample is where the plane has it.
    pub fn is_same(self) -> bool {
        self.0.iter().all(|way| way.from == way.to)
    }

    /// How many samples of brightness a block covers, across and down.
    pub fn block(self) -> [usize; 2] {
        self.0.map(|way| 8 * way.from)
    }

    /// Make a plane of a component that has so many samples across and down.
    pub fn apply(self, from: &Plane, [width, height]: [usize; 2], to: &mut Plane) {
        let [across, down] = self.0;
        let line = |at: usize| {
            let line = from.samples.get(at * from.stride..);
            line.and_then(|line| line.get(..width)).unwrap_or_default()
        };
        let lines = (height * down.from).div_ceil(down.to);
        for (at, to) in to
            .samples
            .chunks_mut(to.stride.max(1))
            .enumerate()
            .take(lines)
        {
            let [above, below] = down.pair(at, height).map(line);
            let pairs = above
                .iter()
                .zip(below)
                .map(|(a, b)| u16::from(*a) + u16::from(*b));
            if across.from == across.to {
                for (to, sum) in to.iter_mut().zip(pairs) {
                    *to = ((sum + 1) >> 1) as u8;
                }
            } else if across.from < across.to {
                let (above, last_above) = above.as_chunks::<2>();
                let (below, last_below) = below.as_chunks::<2>();
                for (to, (above, below)) in to.iter_mut().zip(above.iter().zip(below)) {
                    let [a, b, c, d] = [above[0], above[1], below[0], below[1]].map(u16::from);
                    *to = ((a + b + c + d + 2) >> 2) as u8;
                }
                // The last one of an odd number has no other next to it.
                if let (Some(to), [a], [b]) = (to.get_mut(above.len()), last_above, last_below) {
                    *to = ((u16::from(*a) + u16::from(*b) + 1) >> 1) as u8;
                }
            } else {
                let count = (width * across.from).div_ceil(across.to);
                for (at, to) in to.iter_mut().enumerate().take(count) {
                    let sample =
                        |line: &[u8], at: usize| u16::from(line.get(at).copied().unwrap_or(0));
                    let sums = across
                        .pair(at, width)
                        .map(|at| sample(above, at) + sample(below, at));
                    *to = ((sums[0] + sums[1] + 2) >> 2) as u8;
                }
            }
        }
    }
}

/// Make a picture of red, green and blue, which all have its size. The numbers are those of
/// JFIF, with 16 bits behind the point.
pub(super) fn mix(parts: &[Plane; 3], picture: &mut Picture) {
    let (width, height) = (picture.width, picture.height);
    let pixel = |x: usize, y: usize| {
        let (x, y) = (x.min(width - 1), y.min(height - 1));
        parts.each_ref().map(|part| {
            let sample = part.samples.get(y * part.stride + x);
            i32::from(sample.copied().unwrap_or_default())
        })
    };
    let [bright, blue, red] = &mut picture.planes;
    for (y, line) in bright
        .samples
        .chunks_mut(bright.stride.max(1))
        .enumerate()
        .take(height)
    {
        for (x, sample) in line.iter_mut().enumerate().take(width) {
            let [r, g, b] = pixel(x, y);
            *sample = ((19_595 * r + 38_470 * g + 7_471 * b + (1 << 15)) >> 16) as u8;
        }
    }
    let colors = blue.samples.chunks_mut(blue.stride.max(1));
    let colors = colors.zip(red.samples.chunks_mut(red.stride.max(1)));
    for (y, (blue, red)) in colors.enumerate().take(height.div_ceil(2)) {
        for (x, (blue, red)) in blue.iter_mut().zip(red).enumerate().take(width.div_ceil(2)) {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)];
            let four = four.map(|(right, down)| pixel(2 * x + right, 2 * y + down));
            let [r, g, b] = [0, 1, 2].map(|part| four.iter().map(|all| all[part]).sum::<i32>());
            let sample = |sum: i32| ((sum + (257 << 17)) >> 18).clamp(0, 255) as u8;
            *blue = sample(-11_059 * r - 21_709 * g + 32_768 * b);
            *red = sample(32_768 * r - 27_439 * g - 5_329 * b);
        }
    }
}

/// Part of a picture that is not in the data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hole {
    /// The planes that miss something.
    pub planes: [bool; 3],
    /// How many samples of brightness a unit covers, across and down.
    pub unit: [usize; 2],
    /// How many units there are in a line.
    pub across: usize,
    pub units: Range<usize>,
}

/// Fill a hole with what the last picture has there, or with gray.
pub(super) fn conceal(picture: &mut Picture, last: Option<&Picture>, hole: &Hole) {
    let size = (picture.width, picture.height);
    let last = last.filter(|last| (last.width, last.height) == size);
    let Range { start, end } = hole.units;
    for row in start / hole.across..end.div_ceil(hole.across) {
        // Those that are missing in this line of units.
        let first = row * hole.across;
        let units = [start.max(first), end.min(first + hole.across)].map(|unit| unit - first);
        for (index, plane) in picture.planes.iter_mut().enumerate() {
            if !hole.planes[index] {
                continue;
            }
            let shrink = 1 + usize::from(index > 0);
            let [width, height] = hole.unit.map(|side| side / shrink);
            let [from, to] = units.map(|unit| (unit * width).min(plane.stride));
            for line in row * height..(row + 1) * height {
                let range = line * plane.stride + from..line * plane.stride + to;
                let Some(to) = plane.samples.get_mut(range.clone()) else {
                    break;
                };
                match last.and_then(|last| last.planes[index].samples.get(range)) {
                    Some(old) => to.copy_from_slice(old),
                    None => to.fill(128),
                }
            }
        }
    }
}

/// Turn a picture upside down, into one that has room for it.
pub(super) fn flip(old: &Picture, mut picture: Picture) -> Picture {
    for (index, (from, to)) in old.planes.iter().zip(&mut picture.planes).enumerate() {
        let lines = old.height.div_ceil(1 + index.min(1));
        let from = from.samples.chunks(from.stride.max(1)).take(lines).rev();
        for (to, from) in to.samples.chunks_mut(to.stride.max(1)).zip(from) {
            to.copy_from_slice(from);
        }
    }
    picture
}

/// Weave two fields into one picture, which has room for them. The lines of the first one begin
/// at the top.
pub(super) fn weave(fields: [&Picture; 2], mut picture: Picture) -> Picture {
    for (index, plane) in picture.planes.iter_mut().enumerate() {
        let fields = fields.map(|field| &field.planes[index]);
        let lines = plane.samples.chunks_mut(plane.stride.max(1));
        for (at, to) in lines.enumerate() {
            let field = fields[at % 2];
            let from = field
                .samples
                .get(at / 2 * field.stride..)
                .unwrap_or_default();
            for (to, from) in to.iter_mut().zip(from) {
                *to = *from;
            }
        }
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::super::header::Part;
    use super::*;

    fn frame(width: usize, height: usize, often: [[usize; 2]; 3]) -> Frame {
        let part = |often| Part {
            name: 0,
            often,
            steps: 0,
        };
        Frame {
            width,
            height,
            progressive: false,
            parts: often.map(part).to_vec(),
        }
    }

    /// A component of these lines in the form of a plane of a picture.
    fn fitted(size: [usize; 2], often: [[usize; 2]; 3], part: usize, lines: &[&[u8]]) -> Vec<u8> {
        let frame = frame(size[0], size[1], often);
        assert_eq!(
            frame.size(&frame.parts[part]),
            [lines[0].len(), lines.len()]
        );
        // Behind each line and all of them are samples that only fill up the last unit.
        let mut from = Plane {
            samples: Vec::new(),
            stride: 16,
        };
        for line in lines {
            from.samples.extend(*line);
            from.samples
                .resize(from.samples.len().next_multiple_of(16), 99);
        }
        from.samples.resize(16 * 16, 99);
        let mut picture = Picture::new(size[0], size[1]);
        let to = &mut picture.planes[part];
        Fit::new(&frame, part).apply(&from, [lines[0].len(), lines.len()], to);
        let shrink = 1 + part.min(1);
        let [across, down] = size.map(|side| side.div_ceil(shrink));
        let lines = to.samples.chunks(to.stride).take(down);
        lines.flat_map(|line| line[..across].to_vec()).collect()
    }

    #[test]
    fn colors_are_the_middle_of_the_samples_that_they_cover() {
        let (one, two) = ([1, 1], [2, 2]);
        let lines: [&[u8]; 3] = [&[10, 20, 31], &[30, 40, 50], &[61, 70, 80]];
        // As many colors as samples. The last ones have nothing next to them.
        assert_eq!(fitted([3, 3], [one; 3], 1, &lines), [25, 41, 66, 80]);
        // Half as many across, and half as many down.
        assert_eq!(
            fitted([5, 3], [[2, 1], one, one], 2, &lines),
            [20, 30, 41, 61, 70, 80]
        );
        assert_eq!(
            fitted([3, 5], [[1, 2], one, one], 1, &lines),
            [15, 31, 35, 50, 66, 80]
        );
        // As many as a picture has.
        assert_eq!(
            fitted([5, 5], [two, one, one], 1, &lines)[..4],
            [10, 20, 31, 30]
        );
        // A quarter: each counts twice.
        let four = [[4, 1], one, one];
        assert_eq!(
            fitted([12, 3], four, 1, &lines)[..6],
            [20, 20, 30, 30, 41, 41]
        );
        assert_eq!(
            fitted([12, 12], [[4, 4], one, one], 1, &lines)[..6],
            [10, 10, 20, 20, 31, 31]
        );
        // A third: some lie between two.
        assert_eq!(
            fitted([9, 3], [[3, 1], one, one], 1, &lines)[..5],
            [20, 25, 30, 41, 41]
        );
    }

    #[test]
    fn brightness_with_less_samples_than_colors_is_repeated() {
        let lines: [&[u8]; 2] = [&[10, 20], &[30, 40]];
        let often = [[1, 1], [2, 2], [2, 2]];
        let all = [10, 10, 20, 20, 10, 10, 20, 20, 30, 30, 40, 40];
        assert_eq!(fitted([4, 3], often, 0, &lines), all);
        assert!(Fit::new(&frame(4, 3, [[2, 2], [1, 1], [1, 1]]), 0).is_same());
        assert!(!Fit::new(&frame(4, 3, often), 0).is_same());
        assert!(!Fit::new(&frame(4, 3, often), 1).is_same());
    }

    /// A picture whose samples say where they are.
    fn places(width: usize, height: usize, first: u8) -> Picture {
        let mut picture = Picture::new(width, height);
        for (plane, all) in picture.planes.iter_mut().enumerate() {
            for (at, sample) in all.samples.iter_mut().enumerate() {
                let (x, y) = (at % all.stride, at / all.stride);
                *sample = first + (100 * plane + 10 * (y % 10) + x % 10) as u8 % 100;
            }
        }
        picture
    }

    #[test]
    fn a_hole_shows_the_last_picture_or_gray() {
        let old = places(32, 32, 0);
        // The last unit of the first line, and the first one of the second.
        let hole = Hole {
            planes: [true, false, true],
            unit: [16, 16],
            across: 2,
            units: 1..3,
        };
        for (last, is_old) in [
            (Some(&old), true),
            (None, false),
            (Some(&places(16, 32, 0)), false),
        ] {
            let new = places(32, 32, 100);
            let mut picture = new.clone();
            conceal(&mut picture, last, &hole);
            for (index, plane) in picture.planes.iter().enumerate() {
                let side = 16 >> index.min(1);
                for (at, sample) in plane.samples.iter().enumerate() {
                    let (x, y) = (at % plane.stride / side, at / plane.stride / side);
                    let is_hole = index != 1 && x + y == 1;
                    let expected = match (is_hole, is_old) {
                        (true, true) => old.planes[index].samples[at],
                        (true, false) => 128,
                        _ => new.planes[index].samples[at],
                    };
                    assert_eq!(*sample, expected, "{index} {at}");
                }
            }
        }
    }

    #[test]
    fn a_picture_can_be_turned_upside_down() {
        // The last color belongs to a single line, and goes to the top.
        let from = places(20, 19, 0);
        let picture = flip(&from, Picture::new(20, 19));
        for (index, (from, to)) in from.planes.iter().zip(&picture.planes).enumerate() {
            let lines = [19, 10][index.min(1)];
            for y in 0..lines {
                let line = |plane: &Plane, y: usize| {
                    plane.samples[y * plane.stride..][..plane.stride].to_vec()
                };
                assert_eq!(line(to, y), line(from, lines - 1 - y), "{index} {y}");
            }
        }
    }

    #[test]
    fn fields_have_every_other_line() {
        let fields = [places(20, 9, 0), places(20, 9, 100)];
        let picture = weave([&fields[0], &fields[1]], Picture::new(20, 18));
        for (index, plane) in picture.planes.iter().enumerate() {
            for (y, line) in plane
                .samples
                .chunks(plane.stride)
                .enumerate()
                .take(18 >> index.min(1))
            {
                let from = &fields[y % 2].planes[index];
                assert_eq!(
                    line,
                    &from.samples[y / 2 * from.stride..][..line.len()],
                    "{index} {y}"
                );
            }
        }
    }

    #[test]
    fn four_samples_of_red_green_and_blue_share_a_color() {
        // Red, green, blue and white, and black alone in the last column.
        let lines = [
            [[255, 0, 0], [0, 255, 0], [0; 3]],
            [[0, 0, 255], [255; 3], [0; 3]],
        ];
        let parts = [0, 1, 2].map(|part| Plane {
            samples: lines
                .as_flattened()
                .iter()
                .map(|pixel| pixel[part])
                .collect(),
            stride: 3,
        });
        let mut picture = Picture::new(3, 2);
        mix(&parts, &mut picture);
        assert_eq!(
            picture.packed(),
            [76, 150, 0, 29, 255, 0, 128, 128, 128, 128]
        );
    }
}
