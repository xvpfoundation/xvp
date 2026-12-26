//! How Android takes the pictures that this library paints itself.
//!
//! The best way is as they are: one plane after the other, with the brightness first, then
//! the red and the blue difference. That is its format `YV12`. But some devices do not say
//! how long the lines are then, and those get pixels.

use xvp_core::display::Orientation;
use xvp_picture::Picture;

/// How the bytes of a canvas are meant, by the number that Android has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Format {
    /// Three planes. Two pixels share their color in each direction.
    Planes = 0x3231_5659,
    /// Red, green, blue and an unused byte.
    Pixels = 1,
}

/// Where a picture is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Canvas {
    pub format: Format,
    /// The pixels from one line to the next, or the samples of brightness.
    pub stride: usize,
    pub lines: usize,
    /// The device has not said how long the lines are.
    pub is_guess: bool,
}

/// The size of the canvas for a picture. Both sides are even, because of the colors.
pub fn size(picture: &Picture) -> (usize, usize) {
    let even = |side: usize| side.next_multiple_of(2);
    (even(picture.width), even(picture.height))
}

/// What the colors of a picture mean: the primaries, the transfer, the matrix, and whether
/// the samples use their full range. Zero stands for what nobody says.
pub type Colors = Option<[u16; 4]>;

impl Canvas {
    /// A canvas that is so wide. No stride can be shorter than the one that the format
    /// demands, so if the device does not say it, this is at least never too long.
    pub fn new(format: Format, width: usize, stride: usize, lines: usize) -> Self {
        let is_guess = stride < width;
        let stride = if is_guess {
            width.next_multiple_of(16)
        } else {
            stride
        };
        Self {
            format,
            stride,
            lines,
            is_guess,
        }
    }

    /// The bytes from one line of a color to the next.
    fn half(self) -> usize {
        (self.stride / 2).next_multiple_of(16)
    }

    /// How many bytes it has.
    pub fn len(self) -> usize {
        match self.format {
            Format::Planes => self.stride * self.lines + self.half() * (self.lines / 2) * 2,
            Format::Pixels => self.stride * self.lines * 4,
        }
    }

    /// Paint a picture on these bytes.
    pub fn paint(self, picture: &Picture, colors: Colors, bytes: &mut [u8]) {
        match self.format {
            Format::Planes => self.copy(picture, bytes),
            Format::Pixels => self.mix(picture, colors, bytes),
        }
    }

    fn copy(self, picture: &Picture, bytes: &mut [u8]) {
        let (width, height) = size(picture);
        let end = bytes.len().min(self.stride * self.lines);
        let (bright, colors) = bytes.split_at_mut(end);
        let end = colors.len().min(self.half() * (self.lines / 2));
        let (red, blue) = colors.split_at_mut(end);
        let [y, u, v] = &picture.planes;
        for (plane, bytes, stride, shrink) in [
            (y, bright, self.stride, 1),
            (v, red, self.half(), 2),
            (u, blue, self.half(), 2),
        ] {
            let lines = bytes.chunks_mut(stride.max(1)).take(height / shrink);
            for (to, from) in lines.zip(plane.samples.chunks(plane.stride.max(1))) {
                let count = (width / shrink).min(to.len()).min(from.len());
                to[..count].copy_from_slice(&from[..count]);
            }
        }
    }

    fn mix(self, picture: &Picture, colors: Colors, bytes: &mut [u8]) {
        let (width, height) = size(picture);
        let mixer = Mixer::new(colors, picture.height);
        let [y, u, v] = &picture.planes;
        let bright = y.samples.chunks(y.stride.max(1));
        // Two lines have the same colors.
        let [blue, red] = [u, v].map(|plane| {
            let lines = plane.samples.chunks(plane.stride.max(1));
            lines.flat_map(|line| [line; 2])
        });
        let lines = bytes.chunks_mut((self.stride * 4).max(1)).take(height);
        for (((to, bright), blue), red) in lines.zip(bright).zip(blue).zip(red) {
            let (pixels, _) = to.as_chunks_mut();
            let (pairs, _) = pixels.as_chunks_mut();
            let (bright, _) = bright.as_chunks();
            let samples = bright.iter().zip(blue.iter().zip(red));
            for ([left, right], ([one, two], (blue, red))) in
                pairs.iter_mut().zip(samples).take(width / 2)
            {
                *left = mixer.pixel(*one, *blue, *red);
                *right = mixer.pixel(*two, *blue, *red);
            }
        }
    }
}

/// Makes pixels of samples. All numbers have 14 bits behind the point.
struct Mixer {
    /// The brightness that stands for black, and how much one step more is.
    black: i32,
    bright: i32,
    /// How much the differences count for red, green (twice) and blue.
    shares: [i32; 4],
}

impl Mixer {
    fn new(colors: Colors, lines: usize) -> Self {
        let [_, _, matrix, full] = colors.unwrap_or_default();
        let [red, blue] = match matrix {
            5 | 6 => [0.299, 0.114],
            9 | 10 => [0.2627, 0.0593],
            0 | 2 if lines < 720 => [0.299, 0.114],
            _ => [0.2126, 0.0722],
        };
        let (black, bright, color) = if full != 0 {
            (0, 1., 1.)
        } else {
            (16, 255. / 219., 255. / 224.)
        };
        let green = 1. - red - blue;
        let point = |share: f64| (share * f64::from(1 << 14)).round() as i32;
        Self {
            black,
            bright: point(bright),
            shares: [
                2. * (1. - red),
                -2. * (1. - blue) * blue / green,
                -2. * (1. - red) * red / green,
                2. * (1. - blue),
            ]
            .map(|share: f64| point(share * color)),
        }
    }

    fn pixel(&self, bright: u8, blue: u8, red: u8) -> [u8; 4] {
        let bright = (i32::from(bright) - self.black) * self.bright + (1 << 13);
        let (blue, red) = (i32::from(blue) - 128, i32::from(red) - 128);
        let [of_red, of_blue, minus_red, all_blue] = self.shares;
        let byte = |light: i32| (light >> 14).clamp(0, 255) as u8;
        [
            byte(bright + red * of_red),
            byte(bright + blue * of_blue + red * minus_red),
            byte(bright + blue * all_blue),
            255,
        ]
    }
}

/// What the colors of a canvas mean for a picture with so many lines, as a `DataSpace` of
/// Android. Pixels keep the curve of the film, so they look as if a decoder of the device had
/// made them.
pub fn space(format: Format, colors: Colors, lines: usize) -> i32 {
    const HD: i32 = 1;
    const TELEVISION: i32 = 2;
    const AMERICAN_TELEVISION: i32 = 4;
    const ULTRA_HD: i32 = 6;
    /// The curve of television, which all have that are not made for bright displays.
    const VIDEO: i32 = 3;
    const PQ: i32 = 7;
    const HLG: i32 = 8;
    let [_, transfer, matrix, full] = colors.unwrap_or_default();
    let standard = match matrix {
        5 => TELEVISION,
        6 => AMERICAN_TELEVISION,
        9 | 10 => ULTRA_HD,
        0 | 2 if lines <= 486 => AMERICAN_TELEVISION,
        // Before high definition, everybody used the ones of television.
        0 | 2 if lines < 720 => TELEVISION,
        _ => HD,
    };
    let curve = match transfer {
        16 if standard == ULTRA_HD => PQ,
        18 if standard == ULTRA_HD => HLG,
        _ => VIDEO,
    };
    let is_full = full != 0 || format == Format::Pixels;
    let range = if is_full { 1 } else { 2 };
    (standard << 16) | (curve << 22) | (range << 27)
}

/// Whether a display understands the planes of such a picture if nobody can tell it what they
/// mean, as before Android 9.
pub fn is_usual(colors: Colors, lines: usize) -> bool {
    let [_, _, matrix, full] = colors.unwrap_or_default();
    let is_television = matches!(matrix, 5 | 6) || (matches!(matrix, 0 | 2) && lines < 720);
    is_television && full == 0
}

/// How a window gets its pictures upright. It flips them first as well, and then turns them.
pub fn turn(orientation: Orientation) -> i32 {
    let turn = [0, 4, 3, 7][usize::from(orientation.turns % 4)];
    turn ^ i32::from(orientation.mirrored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xvp_picture::Plane;

    #[test]
    fn a_window_flips_a_picture_and_then_turns_it() {
        // By the numbers of Android: 1 swaps left and right, 2 swaps top and bottom, and 4
        // turns the result by a quarter.
        let turns = |mirrored| [0, 1, 2, 3].map(|turns| turn(Orientation { turns, mirrored }));
        assert_eq!(turns(false), [0, 4, 3, 7]);
        assert_eq!(turns(true), [1, 5, 2, 6]);
    }

    /// A picture whose samples say where they are.
    fn picture(width: usize, height: usize, stride: usize) -> Picture {
        let plane = |first: usize, shrink: usize| {
            let (stride, lines) = (stride / shrink, height.div_ceil(shrink));
            let samples = (0..stride * lines).map(|at| {
                let is_shown = at % stride < width.div_ceil(shrink);
                if is_shown { (first + at) as u8 } else { 0 }
            });
            Plane {
                stride,
                samples: samples.collect(),
            }
        };
        Picture {
            width,
            height,
            planes: [plane(1, 1), plane(101, 2), plane(201, 2)],
        }
    }

    /// A picture with one color.
    fn plain(samples: [u8; 3]) -> Picture {
        let plane = |sample, side: usize| Plane {
            stride: side,
            samples: vec![sample; side * side],
        };
        let [bright, blue, red] = samples;
        Picture {
            width: 4,
            height: 4,
            planes: [plane(bright, 4), plane(blue, 2), plane(red, 2)],
        }
    }

    #[test]
    fn the_planes_change_their_places() {
        let picture = picture(4, 2, 4);
        let canvas = Canvas::new(Format::Planes, 4, 16, 2);
        assert_eq!((size(&picture), canvas.len()), ((4, 2), 16 * 4));
        assert!(!canvas.is_guess);
        let mut bytes = vec![9; canvas.len()];
        canvas.paint(&picture, None, &mut bytes);
        let starts = [0, 16, 32, 48].map(|at| &bytes[at..at + 5]);
        assert_eq!(starts[0], [1, 2, 3, 4, 9]);
        assert_eq!(starts[1], [5, 6, 7, 8, 9]);
        assert_eq!(starts[2], [201, 202, 9, 9, 9]);
        assert_eq!(starts[3], [101, 102, 9, 9, 9]);
    }

    #[test]
    fn a_picture_with_odd_sides_loses_nothing() {
        let picture = picture(3, 3, 4);
        assert_eq!(size(&picture), (4, 4));
        let canvas = Canvas::new(Format::Planes, 4, 32, 4);
        let mut bytes = vec![9; canvas.len()];
        canvas.paint(&picture, None, &mut bytes);
        assert_eq!(bytes[64..68], [9, 10, 11, 0]);
        // The last line of the colors belongs to one line of the brightness only.
        assert_eq!(bytes[128 + 16..128 + 18], [203, 204]);
    }

    #[test]
    fn a_device_does_not_have_to_say_how_long_a_line_is() {
        let canvas = Canvas::new(Format::Planes, 322, 0, 180);
        assert!(canvas.is_guess);
        assert_eq!(canvas.stride, 336);
        assert_eq!(canvas.len(), 336 * 180 + 176 * 90 * 2);
    }

    #[test]
    fn a_canvas_that_is_too_small_gets_what_fits() {
        for format in [Format::Planes, Format::Pixels] {
            for (stride, lines) in [(0, 0), (2, 2), (16, 1), (1, 40), (7, 3)] {
                let canvas = Canvas {
                    format,
                    stride,
                    lines,
                    is_guess: false,
                };
                for less in 0..=canvas.len().min(20) {
                    let mut bytes = vec![0; canvas.len() - less];
                    canvas.paint(&picture(20, 20, 24), None, &mut bytes);
                }
            }
        }
    }

    #[test]
    fn samples_become_pixels() {
        let pixel = |samples, colors| {
            let canvas = Canvas::new(Format::Pixels, 4, 5, 4);
            let mut bytes = vec![7; canvas.len()];
            canvas.paint(&plain(samples), colors, &mut bytes);
            let (pixels, _) = bytes.as_chunks::<4>();
            assert!(pixels.chunks(5).all(|line| {
                let (line, rest) = line.split_at(4);
                rest == [[7; 4]] && line.iter().all(|pixel| *pixel == line[0])
            }));
            pixels[0]
        };
        assert_eq!(pixel([16, 128, 128], None), [0, 0, 0, 255]);
        assert_eq!(pixel([235, 128, 128], None), [255, 255, 255, 255]);
        assert_eq!(pixel([255, 128, 128], None), [255, 255, 255, 255]);
        // Red, as television and as high definition write it.
        let is_red = |[red, green, blue, _]: [u8; 4]| red >= 253 && green <= 2 && blue <= 2;
        assert!(is_red(pixel([81, 90, 240], None)));
        assert!(is_red(pixel([63, 102, 240], Some([1, 1, 1, 0]))));
        assert!(!is_red(pixel([63, 102, 240], None)));
        assert_eq!(
            pixel([100, 128, 128], Some([0, 0, 0, 1])),
            [100, 100, 100, 255]
        );
    }

    #[test]
    fn colors_have_a_name() {
        // The numbers of `ADataSpace` in the NDK.
        const BT709: i32 = 0x10c1_0000;
        const BT601_625: i32 = 0x10c2_0000;
        const BT601_525: i32 = 0x10c4_0000;
        const JFIF: i32 = 0x08c2_0000;
        let planes = |colors, lines| space(Format::Planes, colors, lines);
        assert_eq!(planes(None, 1080), BT709);
        assert_eq!(planes(None, 576), BT601_625);
        assert_eq!(planes(None, 480), BT601_525);
        assert_eq!(planes(Some([1, 1, 1, 0]), 480), BT709);
        assert_eq!(planes(Some([6, 6, 6, 0]), 1080), BT601_525);
        assert_eq!(planes(Some([5, 6, 5, 1]), 1080), JFIF);
        assert_eq!(space(Format::Pixels, None, 576), JFIF);
        // `ADATASPACE_BT2020_ITU_PQ` and `ADATASPACE_BT2020_ITU_HLG`.
        assert_eq!(planes(Some([9, 16, 9, 0]), 2160), 0x11c6_0000);
        assert_eq!(planes(Some([9, 18, 9, 0]), 2160), 0x1206_0000);
        assert_eq!(planes(Some([1, 16, 1, 0]), 1080), BT709);
        assert!(is_usual(None, 576) && is_usual(Some([1, 1, 6, 0]), 1080));
        assert!(!is_usual(None, 1080) && !is_usual(Some([1, 1, 1, 0]), 480));
        assert!(!is_usual(Some([5, 6, 5, 1]), 480));
    }
}
