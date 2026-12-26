//! Convert encoded dimensions into square-pixel display geometry. Rotation
//! is applied after aspect correction so portrait media keeps its proportions.

use crate::media::valid_picture;

/// How a coded picture gets upright: flipped left to right if it is `mirrored`, and then
/// turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orientation {
    /// Number of clockwise quarter turns, from 0 to 3.
    pub turns: u8,
    /// Whether left and right change places before the turn.
    pub mirrored: bool,
}

impl Orientation {
    /// From a counterclockwise turn in degrees. Only quarter turns count.
    pub fn new(rotation: i32, mirrored: bool) -> Self {
        let turns = if rotation % 90 == 0 {
            (-(rotation / 90)).rem_euclid(4) as u8
        } else {
            0
        };
        Self { turns, mirrored }
    }

    /// From the four numbers `a`, `b`, `c` and `d` of a display matrix, as a movie header
    /// has them: a point goes to `x * a + y * c` and `x * b + y * d`, where `y` counts
    /// down. How much larger or smaller that makes the picture does not count, as in other
    /// players. None if it does more than quarter turns and mirroring.
    pub fn of_matrix(matrix: [i32; 4]) -> Option<Self> {
        let turn = |signs: [i32; 4]| match signs {
            [1, 0, 0, 1] => Some(0),
            [0, 1, -1, 0] => Some(1),
            [-1, 0, 0, -1] => Some(2),
            [0, -1, 1, 0] => Some(3),
            _ => None,
        };
        let [a, b, c, d] = matrix.map(i32::signum);
        let plain = turn([a, b, c, d]).map(|turns| (turns, false));
        // Without the flip before it, the rest is a turn.
        let flipped = || turn([-a, -b, c, d]).map(|turns| (turns, true));
        let (turns, mirrored) = plain.or_else(flipped)?;
        Some(Self { turns, mirrored })
    }

    /// What is left of this if `last`, with which it ends, does not count.
    pub fn without(self, last: Self) -> Self {
        let turns = (4 + self.turns - last.turns) % 4;
        Self {
            // Seen in a mirror, a turn goes the other way.
            turns: if last.mirrored {
                (4 - turns) % 4
            } else {
                turns
            },
            mirrored: self.mirrored != last.mirrored,
        }
    }

    /// Whether the coded picture is upright as it is.
    pub fn is_upright(self) -> bool {
        self == Self::default()
    }

    /// Counterclockwise turn in degrees, from -270 to 0.
    pub fn rotation(self) -> i32 {
        -90 * i32::from(self.turns)
    }

    /// Two numbers that go with the width and the height, such as a size or the shape of a
    /// pixel, once the picture is upright.
    pub fn turned<T>(self, (width, height): (T, T)) -> (T, T) {
        if self.turns % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Where a place goes that is so far to the right of the middle, and so far below it.
    pub fn moved(self, (x, y): (f64, f64)) -> (f64, f64) {
        let x = if self.mirrored { -x } else { x };
        match self.turns {
            1 => (-y, x),
            2 => (-x, -y),
            3 => (y, -x),
            _ => (x, y),
        }
    }

    /// The number of clockwise turns for a host that turns first and flips left to right
    /// after that.
    pub fn turns_before_flip(self) -> u8 {
        if self.mirrored {
            (4 - self.turns) % 4
        } else {
            self.turns
        }
    }
}

/// Pixel dimensions before and after the container's display transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    /// Width to draw before rotating, in square pixels.
    pub width: u32,
    /// Height to draw before rotating, in square pixels.
    pub height: u32,
    /// Number of clockwise 90 degree turns.
    pub turns: u8,
}

impl Display {
    /// Normalize a counterclockwise container rotation and sample aspect ratio.
    /// Unknown or unreasonable aspect ratios fall back to square pixels. Only
    /// exact quarter turns (within rounding error) are supported.
    pub fn new(
        width: u32,
        height: u32,
        rotation: f64,
        numerator: i32,
        denominator: i32,
    ) -> Option<Self> {
        if !valid_picture(width, height) {
            return None;
        }
        let scaled = if numerator > 0 && denominator > 0 {
            let divisor = denominator as u64;
            let pixels = (u64::from(width) * numerator as u64 + divisor / 2) / divisor;
            u32::try_from(pixels)
                .ok()
                .filter(|&w| w <= 8192 && valid_picture(w, height))
        } else {
            None
        };
        let angle = -rotation.round();
        let turns = if angle.is_finite() && angle.abs() <= 360. && angle % 90. == 0. {
            (angle as i32 / 90).rem_euclid(4) as u8
        } else {
            0
        };
        Some(Self {
            width: scaled.unwrap_or(width),
            height,
            turns,
        })
    }

    /// Final dimensions of the output surface.
    pub fn surface(self) -> (u32, u32) {
        if self.turns % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// Affine transform in canvas order. Translation moves the rotated
    /// rectangle back into the positive quadrant with no clipping.
    pub fn transform(self) -> [i32; 6] {
        let w = self.width as i32;
        let h = self.height as i32;
        match self.turns {
            1 => [0, 1, -1, 0, h, 0],
            2 => [-1, 0, 0, -1, w, h],
            3 => [0, -1, 1, 0, 0, w],
            _ => [1, 0, 0, 1, 0, 0],
        }
    }
}

/// Centered layer transform in canvas order. Mirroring and translation
/// use display axes after clockwise rotation. The last two coefficients
/// are fractions of the viewport dimensions, independent of pixel scale.
/// The host transposes layout bounds for odd turns before transforming.
pub fn viewport(turns: i32, mirror: bool, zoom: f64, x: f64, y: f64) -> Option<[f64; 6]> {
    if !(1.0..=8.0).contains(&zoom) || !(-1.0..=1.0).contains(&x) || !(-1.0..=1.0).contains(&y) {
        return None;
    }
    let display = Display {
        width: 1,
        height: 1,
        turns: turns.rem_euclid(4) as u8,
    };
    let [a, b, c, d, _, _] = display.transform().map(f64::from);
    let horizontal = if mirror { -zoom } else { zoom };
    let travel = (zoom - 1.) * 0.5;
    Some([
        a * horizontal,
        b * zoom,
        c * horizontal,
        d * zoom,
        x * travel,
        y * travel,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    // Where a picture with one letter in each corner has them once it is upright.
    fn corners(orientation: Orientation) -> String {
        let mut rows = [['a', 'b'], ['c', 'd']];
        if orientation.mirrored {
            rows.iter_mut().for_each(|row| row.reverse());
        }
        for _ in 0..orientation.turns {
            let [[a, b], [c, d]] = rows;
            rows = [[c, a], [d, b]];
        }
        rows.as_flattened().iter().collect()
    }

    #[test]
    fn a_matrix_tells_the_turn_and_the_flip() {
        const ONE: i32 = 1 << 16;
        for (matrix, shown, rotation, mirrored) in [
            ([ONE, 0, 0, ONE], "abcd", 0, false),
            ([0, ONE, -ONE, 0], "cadb", -90, false),
            ([-ONE, 0, 0, -ONE], "dcba", -180, false),
            ([0, -ONE, ONE, 0], "bdac", -270, false),
            // Left and right, and top and bottom.
            ([-ONE, 0, 0, ONE], "badc", 0, true),
            ([ONE, 0, 0, -ONE], "cdab", -180, true),
            // Along both diagonals.
            ([0, ONE, ONE, 0], "acbd", -270, true),
            ([0, -ONE, -ONE, 0], "dbca", -90, true),
        ] {
            let orientation = Orientation::of_matrix(matrix).unwrap();
            assert_eq!(corners(orientation), shown, "{matrix:?}");
            assert_eq!(orientation.rotation(), rotation);
            assert_eq!(orientation.mirrored, mirrored);
            assert_eq!(Orientation::new(rotation, mirrored), orientation);
            assert_eq!(Orientation::new(rotation + 360, mirrored), orientation);
            let upright = shown == "abcd";
            assert_eq!(orientation.is_upright(), upright);
            // Each letter goes where the matrix says.
            let [a, b, c, d] = matrix.map(|number| number >> 16);
            for (letter, x, y) in [('a', -1, -1), ('b', 1, -1), ('c', -1, 1), ('d', 1, 1)] {
                let (across, down) = (x * a + y * c, x * b + y * d);
                let place = (across + 1) / 2 + (down + 1);
                assert_eq!(shown.chars().nth(place as usize), Some(letter));
                let moved = orientation.moved((x.into(), y.into()));
                assert_eq!(moved, (across.into(), down.into()));
            }
            // Only the directions count.
            for change in [|n| n * 2, |n| n / 3, |n: i32| n - n.signum()] {
                let same = Orientation::of_matrix(matrix.map(change));
                assert_eq!(same, Some(orientation));
            }
            let odd = rotation % 180 != 0;
            assert_eq!(
                orientation.turned((3, 2)),
                if odd { (2, 3) } else { (3, 2) }
            );
        }
        for other in [
            [0; 4],
            [ONE, ONE, -ONE, ONE],
            [ONE, 1, 0, ONE],
            [ONE, 0, 0, 0],
            [i32::MIN; 4],
        ] {
            assert_eq!(Orientation::of_matrix(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_last_part_of_a_turn_can_be_left_out() {
        let all = [0, 1, 2, 3].map(|turns| [false, true].map(|m| (turns, m)));
        let all = all.as_flattened().iter();
        let all = all.map(|&(turns, mirrored)| Orientation { turns, mirrored });
        for (first, last) in all.clone().flat_map(|a| all.clone().map(move |b| (a, b))) {
            // Where two places go, one after the other.
            let [x, y] = [(1., 0.), (0., 1.)].map(|place| last.moved(first.moved(place)));
            let matrix = [x.0, x.1, y.0, y.1].map(|n| n as i32);
            let both = Orientation::of_matrix(matrix).unwrap();
            assert_eq!(both.without(last), first, "{first:?} {last:?}");
        }
    }

    #[test]
    fn a_flip_can_come_after_the_turn_as_well() {
        for turns in 0..4 {
            for mirrored in [false, true] {
                let wanted = Orientation { turns, mirrored };
                let first = Orientation {
                    turns: wanted.turns_before_flip(),
                    mirrored: false,
                };
                let mut rows: Vec<_> = corners(first).chars().collect();
                if mirrored {
                    rows.swap(0, 1);
                    rows.swap(2, 3);
                }
                assert_eq!(rows.iter().collect::<String>(), corners(wanted));
            }
        }
    }

    #[test]
    fn pan_never_exposes_space_beyond_the_scaled_viewport() {
        for turns in -4..=4 {
            for mirror in [true, false] {
                for zoom in [1., 1.25, 2., 8.] {
                    for x in [-1., 0., 1.] {
                        for y in [-1., 0., 1.] {
                            let [a, b, c, d, tx, ty] = viewport(turns, mirror, zoom, x, y).unwrap();
                            assert_eq!(
                                a * d - b * c,
                                if mirror { -zoom * zoom } else { zoom * zoom }
                            );
                            assert!(tx.abs() + 0.5 <= zoom / 2. && ty.abs() + 0.5 <= zoom / 2.);
                        }
                    }
                }
            }
        }
        assert_eq!(
            viewport(-1, true, 2., 1., -1.),
            Some([0., -2., -2., 0., 0.5, -0.5])
        );
        for bad in [f64::NAN, f64::INFINITY, -1.1, 8.1] {
            assert!(viewport(0, false, bad, 0., 0.).is_none());
            assert!(viewport(0, false, 1., bad, 0.).is_none());
            assert!(viewport(0, false, 1., 0., bad).is_none());
        }
    }

    #[test]
    fn corner_coordinates_stay_on_the_surface() {
        for angle in [-180, -90, 0, 90, 180, 270] {
            let display = Display::new(480, 270, angle as f64, 4, 3).unwrap();
            assert_eq!(display.width, 640);
            let (width, height) = display.surface();
            let [a, b, c, d, e, f] = display.transform();
            for x in [0, 640] {
                for y in [0, 270] {
                    let u = a * x + c * y + e;
                    let v = b * x + d * y + f;
                    assert!(u == 0 || u == width as i32);
                    assert!(v == 0 || v == height as i32);
                }
            }
        }
        let portrait = Display::new(480, 270, 89.999, 4, 3).unwrap();
        assert_eq!(portrait.surface(), (270, 640));
        assert_eq!(portrait.turns, 3);
    }

    #[test]
    fn malformed_ratios_cannot_inflate_the_canvas() {
        for ratio in [(0, 1), (4, 0), (i32::MAX, 1), (1, i32::MAX)] {
            let display = Display::new(1280, 720, f64::NAN, ratio.0, ratio.1).unwrap();
            assert_eq!(display.surface(), (1280, 720));
        }
    }
}
