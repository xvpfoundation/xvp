//! Makes a small picture out of a decoded one, for the timeline of a player.
//!
//! Devices write the samples of a picture in many ways. This reads all of them the same way,
//! turns the picture upright and shrinks it.

use crate::wire::Shape;
use xvp_core::{
    display::Display,
    hdr::{Mapper, Transfer},
};

/// One pixel is the mean of no more than so many squared.
const TAPS: usize = 4;

/// Where the samples of one color are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Plane {
    /// The first byte of the first one.
    start: usize,
    /// So many bytes from one to the next, and from a line to the next.
    column: usize,
    row: usize,
    /// So many pixels have one together, from left to right and from top to bottom.
    share: [usize; 2],
}

/// How a picture lies in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The brightness, the blue and the red.
    planes: [Plane; 3],
    /// Each sample has two bytes, and its value is in the upper ten bits.
    is_wide: bool,
}

impl Layout {
    /// Read what the device says about it, which is a `MediaImage2`.
    pub fn read(image: &[u8]) -> Option<Self> {
        const COLORS: usize = 1;
        let (words, _) = image.as_chunks();
        let words = words.iter().map(|word| u32::from_ne_bytes(*word) as usize);
        let words: Vec<_> = words.collect();
        // First the kind, how many planes there are, the width, the height, the bits that
        // count and the bits that are there.
        let &[COLORS, 3, _, _, _, bits @ (8 | 16), ref planes @ ..] = &words[..] else {
            return None;
        };
        let (planes, _) = planes.as_chunks();
        let planes = planes
            .first_chunk()?
            .map(|[start, column, row, across, down]| {
                let share = [across, down].map(|share: usize| share.max(1));
                Plane {
                    start,
                    column,
                    row,
                    share,
                }
            });
        Some(Self {
            planes,
            is_wide: bits == 16,
        })
    }

    /// Find it by the number that Android has for a format, the bytes in a line and the lines
    /// of the brightness.
    pub fn named(format: i32, row: usize, lines: usize) -> Option<Self> {
        /// One color after the other.
        const PLANAR: i32 = 19;
        /// The brightness, and then blue and red in turns.
        const SEMI_PLANAR: i32 = 21;
        /// The same with ten bits.
        const DEEP: i32 = 54;
        let bright = |column| Plane {
            column,
            row,
            share: [1, 1],
            ..Plane::default()
        };
        let plane = |start, column, row| Plane {
            start,
            column,
            row,
            share: [2, 2],
        };
        let end = row * lines;
        let (size, blue, red) = match format {
            PLANAR => {
                let half = row.div_ceil(2);
                let red = end + half * lines.div_ceil(2);
                (1, plane(end, 1, half), plane(red, 1, half))
            }
            SEMI_PLANAR => (1, plane(end, 2, row), plane(end + 1, 2, row)),
            DEEP => (2, plane(end, 4, row), plane(end + 2, 4, row)),
            _ => return None,
        };
        Some(Self {
            planes: [bright(size), blue, red],
            is_wide: size == 2,
        })
    }

    /// The mean of some samples, with ten bits. None if one of them is not there.
    fn mean(&self, plane: usize, bytes: &[u8], columns: &[usize], lines: &[usize]) -> Option<u16> {
        let plane = &self.planes[plane];
        let mut sum = 0;
        for line in lines {
            let line = plane.start + plane.row * (line / plane.share[1]);
            for column in columns {
                let at = line + plane.column * (column / plane.share[0]);
                sum += if self.is_wide {
                    let sample = bytes.get(at..)?.first_chunk()?;
                    u32::from(u16::from_le_bytes(*sample) >> 6)
                } else {
                    u32::from(*bytes.get(at)?) << 2
                };
            }
        }
        let count = u32::try_from(columns.len() * lines.len()).ok()?;
        u16::try_from(sum.checked_div(count)?).ok()
    }
}

/// What the samples mean.
pub enum Colors {
    /// A picture for every display.
    Usual {
        /// How much red and blue there is in the brightness.
        weights: [f32; 2],
        /// The samples use all of their values.
        is_full: bool,
    },
    /// A picture with a high range of brightness, which has to lose some of that here.
    Bright(Box<Mapper>),
}

impl Colors {
    /// Read the numbers of a track with so many lines: the primaries, the transfer, the
    /// matrix, and whether the samples use their full range. Zero stands for what nobody
    /// says.
    pub fn new(color: Option<[u16; 4]>, lines: u32) -> Self {
        let [_, transfer, matrix, full] = color.unwrap_or_default();
        let bright = match transfer {
            16 => Some(Transfer::Pq),
            18 => Some(Transfer::Hlg),
            _ => None,
        };
        if let Some(transfer) = bright {
            return Self::Bright(Box::new(Mapper::new(transfer)));
        }
        let weights = match matrix {
            5 | 6 => [0.299, 0.114],
            9 | 10 => [0.2627, 0.0593],
            // Before high definition, everybody used the one of television.
            0 | 2 if lines < 720 => [0.299, 0.114],
            _ => [0.2126, 0.0722],
        };
        Self::Usual {
            weights,
            is_full: full != 0,
        }
    }

    fn pixel(&self, samples: [u16; 3]) -> [u8; 4] {
        let (weights, is_full) = match self {
            Self::Bright(mapper) => {
                let [bright, blue, red] = samples;
                return mapper.rgba(bright, blue, red);
            }
            Self::Usual { weights, is_full } => (weights, *is_full),
        };
        let [bright, blue, red] = samples.map(f32::from);
        let (bright, scale) = if is_full {
            (bright / 1020., 1020.)
        } else {
            ((bright - 64.) / 876., 896.)
        };
        let [blue, red] = [blue, red].map(|sample| (sample - 512.) / scale);
        let [of_red, of_blue] = *weights;
        let red = bright + red * 2. * (1. - of_red);
        let blue = bright + blue * 2. * (1. - of_blue);
        let green = (bright - of_red * red - of_blue * blue) / (1. - of_red - of_blue);
        let byte = |light: f32| (light.clamp(0., 1.) * 255.).round() as u8;
        [byte(red), byte(green), byte(blue), 255]
    }
}

/// A decoded picture.
pub struct Picture<'a> {
    /// Its samples.
    pub bytes: &'a [u8],
    /// Where they are.
    pub layout: Layout,
    /// What they mean.
    pub colors: Colors,
    /// The first column and the first line that are meant to be seen.
    pub corner: [usize; 2],
    /// So many columns and lines are.
    pub size: [u32; 2],
    /// How it stands upright with square pixels.
    pub display: Display,
    /// Whether left and right change places before that.
    pub mirrored: bool,
}

impl Picture<'_> {
    /// Make it so small that no side has more than so many pixels. The result has a red, a
    /// green, a blue and an empty byte for each. None if some bytes are missing.
    pub fn shrink(&self, most: u32) -> Option<(Shape, Vec<u8>)> {
        let (width, height) = self.display.surface();
        let scale = f64::from(most.max(1)) / f64::from(width.max(height));
        let side = |side| ((f64::from(side) * scale.min(1.)).round() as u32).max(1);
        let shape = Shape {
            width: side(width),
            height: side(height),
        };
        let [columns, lines] = self.size.map(|side| side as usize);
        let across = |from, back| taps(shape.width as usize, from, back);
        let down = |from, back| taps(shape.height as usize, from, back);
        let turns = self.display.turns;
        let is_upright = turns.is_multiple_of(2);
        // Where a pixel comes from: its column says one thing, and its line the other.
        let flip = self.mirrored;
        let (mut across, mut down) = match turns {
            0 => (across(columns, flip), down(lines, false)),
            1 => (across(lines, true), down(columns, flip)),
            2 => (across(columns, !flip), down(lines, true)),
            _ => (across(lines, false), down(columns, !flip)),
        };
        let [left, top] = self.corner;
        let (x, y) = if is_upright { (left, top) } else { (top, left) };
        across.0.iter_mut().for_each(|at| *at += x);
        down.0.iter_mut().for_each(|at| *at += y);
        let mut pixels = Vec::with_capacity(shape.width as usize * shape.height as usize * 4);
        for down in down.0.chunks(down.1) {
            for across in across.0.chunks(across.1) {
                let (columns, lines) = if is_upright {
                    (across, down)
                } else {
                    (down, across)
                };
                let mean = |plane| self.layout.mean(plane, self.bytes, columns, lines);
                let samples = [mean(0)?, mean(1)?, mean(2)?];
                pixels.extend(self.colors.pixel(samples));
            }
        }
        Some((shape, pixels))
    }
}

/// The places on a line of so many samples that each of so many pixels comes from, one after
/// the other, and how many each of them has. `back` begins at the end of the line.
fn taps(pixels: usize, samples: usize, back: bool) -> (Vec<usize>, usize) {
    let count = samples.div_ceil(pixels).clamp(1, TAPS);
    let all = pixels * count;
    let place = |at: usize| {
        let place = (2 * at + 1) * samples / (2 * all);
        if back { samples - 1 - place } else { place }
    };
    ((0..all).map(place).collect(), count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [81, 90, 240];
    const GREEN: [u8; 3] = [145, 54, 34];
    const BLUE: [u8; 3] = [41, 240, 110];
    const WHITE: [u8; 3] = [235, 128, 128];

    /// Red and green above, blue and white below, one color after the other.
    fn quarters(width: usize, height: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (plane, share) in [(0, 1), (1, 2), (2, 2)] {
            for y in 0..height / share {
                for x in 0..width / share {
                    let is_right = x * share >= width / 2;
                    let color = match (is_right, y * share >= height / 2) {
                        (false, false) => RED,
                        (true, false) => GREEN,
                        (false, true) => BLUE,
                        (true, true) => WHITE,
                    };
                    bytes.push(color[plane]);
                }
            }
        }
        bytes
    }

    fn picture(bytes: &[u8], layout: Layout, rotation: f64) -> Picture<'_> {
        Picture {
            bytes,
            layout,
            colors: Colors::new(None, 480),
            corner: [0, 0],
            size: [64, 32],
            display: Display::new(64, 32, rotation, 1, 1).unwrap(),
            mirrored: false,
        }
    }

    /// The names of the colors in the four corners, line after line.
    fn corners((shape, pixels): (Shape, Vec<u8>)) -> String {
        let (width, height) = (shape.width as usize, shape.height as usize);
        assert_eq!(pixels.len(), width * height * 4);
        let corners = [
            (0, 0),
            (width - 1, 0),
            (0, height - 1),
            (width - 1, height - 1),
        ];
        let names = corners.map(|(x, y)| {
            let at = (y * width + x) * 4;
            let [red, green, blue, 255] = pixels[at..at + 4] else {
                panic!("a hole");
            };
            match [red, green, blue].map(|light| light > 127) {
                [true, false, false] => 'r',
                [false, true, false] => 'g',
                [false, false, true] => 'b',
                [true, true, true] => 'w',
                _ => '?',
            }
        });
        names.into_iter().collect()
    }

    #[test]
    fn a_picture_becomes_small() {
        let bytes = quarters(64, 32);
        let layout = Layout::named(19, 64, 32).unwrap();
        let small = picture(&bytes, layout, 0.).shrink(16).unwrap();
        assert_eq!((small.0.width, small.0.height), (16, 8));
        // Pure colors stay what they are.
        let first = &small.1[..4];
        assert!(first[0] > 250 && first[1] < 5 && first[2] < 5, "{first:?}");
        assert_eq!(corners(small), "rgbw");
        // It never gets larger.
        let same = picture(&bytes, layout, 0.).shrink(4000).unwrap();
        assert_eq!((same.0.width, same.0.height), (64, 32));
        assert_eq!(corners(same), "rgbw");
        let least = picture(&bytes, layout, 0.).shrink(0).unwrap();
        assert_eq!((least.0.width, least.0.height), (1, 1));
    }

    #[test]
    fn a_picture_stands_upright() {
        let bytes = quarters(64, 32);
        let layout = Layout::named(19, 64, 32).unwrap();
        // Files count against the clock.
        for (rotation, expected) in [(-90., "brwg"), (180., "wbgr"), (90., "gwrb")] {
            let small = picture(&bytes, layout, rotation).shrink(16).unwrap();
            let is_upright = rotation == 180.;
            assert_eq!(small.0.width, if is_upright { 16 } else { 8 });
            assert_eq!(corners(small), expected, "{rotation}");
        }
        // Left and right change places first, and then it turns.
        for (rotation, expected) in [(0., "grwb"), (-90., "wgbr"), (180., "bwrg"), (90., "rbgw")] {
            let small = Picture {
                mirrored: true,
                ..picture(&bytes, layout, rotation)
            };
            let small = small.shrink(16).unwrap();
            assert_eq!(corners(small), expected, "{rotation}");
        }
        let wide = Picture {
            display: Display::new(64, 32, 0., 4, 3).unwrap(),
            ..picture(&bytes, layout, 0.)
        };
        let (shape, _) = wide.shrink(85).unwrap();
        assert_eq!((shape.width, shape.height), (85, 32));
    }

    #[test]
    fn devices_write_their_pictures_in_many_ways() {
        let planar = quarters(64, 32);
        let (bright, colors) = planar.split_at(64 * 32);
        let (blue, red) = colors.split_at(32 * 16);
        let pairs: Vec<_> = blue.iter().zip(red).flat_map(|(b, r)| [*b, *r]).collect();
        let semi = [bright, &pairs].concat();
        let layout = Layout::named(21, 64, 32).unwrap();
        assert_eq!(
            corners(picture(&semi, layout, 0.).shrink(16).unwrap()),
            "rgbw"
        );
        let deep: Vec<_> = semi.iter().flat_map(|byte| [0, *byte]).collect();
        let layout = Layout::named(54, 128, 32).unwrap();
        assert_eq!(
            corners(picture(&deep, layout, 0.).shrink(16).unwrap()),
            "rgbw"
        );
        // The device can say where everything is.
        let words = [
            1, 3, 64, 32, 8, 8, 0, 1, 64, 1, 1, 2049, 2, 64, 2, 2, 2048, 2, 64, 2, 2, 0, 0, 0, 0, 0,
        ];
        let said: Vec<_> = words.into_iter().flat_map(u32::to_ne_bytes).collect();
        let swapped: Vec<_> = blue.iter().zip(red).flat_map(|(b, r)| [*r, *b]).collect();
        let bytes = [bright, &swapped].concat();
        let layout = Layout::read(&said).unwrap();
        assert_eq!(
            corners(picture(&bytes, layout, 0.).shrink(16).unwrap()),
            "rgbw"
        );
        assert_eq!(Layout::read(&said[..80]), None);
        assert_eq!(Layout::named(0x7f00_0100, 64, 32), None);
    }

    #[test]
    fn only_what_is_meant_to_be_seen_is_there() {
        let bytes = quarters(64, 32);
        let layout = Layout::named(19, 64, 32).unwrap();
        let part = Picture {
            corner: [32, 0],
            size: [32, 16],
            display: Display::new(32, 16, 0., 1, 1).unwrap(),
            ..picture(&bytes, layout, 0.)
        };
        assert_eq!(corners(part.shrink(16).unwrap()), "gggg");
        // Some bytes are missing.
        assert_eq!(picture(&bytes[..3000], layout, 0.).shrink(16), None);
        assert_eq!(picture(&[], layout, 0.).shrink(16), None);
    }

    #[test]
    fn a_bright_picture_fits_on_every_display() {
        let bytes = quarters(64, 32);
        let layout = Layout::named(19, 64, 32).unwrap();
        for transfer in [16, 18] {
            let bright = Picture {
                colors: Colors::new(Some([9, transfer, 9, 0]), 2160),
                ..picture(&bytes, layout, 0.)
            };
            let (_, pixels) = bright.shrink(16).unwrap();
            let white = &pixels[pixels.len() - 4..];
            assert_eq!(white, [255; 4]);
        }
        let full = Colors::new(Some([1, 1, 1, 1]), 1080);
        assert_eq!(full.pixel([0, 512, 512]), [0, 0, 0, 255]);
        assert_eq!(full.pixel([1020, 512, 512]), [255; 4]);
        let usual = Colors::new(Some([1, 1, 1, 0]), 1080);
        assert_eq!(usual.pixel([64, 512, 512]), [0, 0, 0, 255]);
        assert_eq!(usual.pixel([940, 512, 512]), [255; 4]);
    }
}
