//! A subtitle that is a picture: its pixels, and where it lies on the film.

use crate::file::Track;
use std::{fmt, sync::Arc};

/// The longest side of a picture.
const LONGEST: usize = 4096;
/// The most pixels of one, or of all that are there together. The screen of a disc or of a
/// broadcast has half of that.
pub(super) const MOST: usize = 2048 * 2048;
/// What has to stay free between the edge of the film and a subtitle that was moved there.
const MARGIN: f64 = 0.02;

/// Red, green, blue and how opaque it is. The first three are multiplied by the last one.
pub(super) type Color = [u8; 4];
/// A color for each number that a pixel can have.
pub(super) type Colors = [Color; 256];

/// A picture on the film, for as long as its cue lasts. It holds one byte for each pixel
/// and a list of colors, which takes a quarter of the memory of [`Self::pixels`].
#[derive(Clone)]
pub struct Picture {
    /// Pixels in a line.
    pub width: u32,
    /// Lines.
    pub height: u32,
    /// Where it lies. Its pixels need not be square.
    pub place: Place,
    png: Option<Arc<[u8]>>,
    dots: Arc<[u8]>,
    colors: Colors,
}

/// A part of the picture of the film, in fractions of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// From the left edge of the film.
    pub left: f64,
    /// From its upper edge.
    pub top: f64,
    /// Fraction of its width.
    pub width: f64,
    /// Fraction of its height.
    pub height: f64,
}

/// How many bytes a reader still touches for a packet. A few of them can ask for screens
/// without end, and playback would wait for them.
pub(super) struct Effort(usize);

impl Default for Effort {
    /// Enough for a large picture that fades in.
    fn default() -> Self {
        Self(4 * MOST)
    }
}

impl Effort {
    /// None if that is too much.
    pub fn spend(&mut self, bytes: usize) -> Option<()> {
        self.0 = self.0.checked_sub(bytes)?;
        Some(())
    }

    /// The same for a picture of so many pixels, which has a list of colors as well.
    pub fn draw(&mut self, pixels: usize) -> Option<()> {
        self.spend(pixels + size_of::<Colors>())
    }
}

/// Pixels that a reader has unpacked, each with the number of its color.
pub(super) struct Dots {
    pub width: usize,
    pub height: usize,
    pub all: Vec<u8>,
}

impl Dots {
    /// Room for a picture of this size. None if it is empty or absurd.
    pub fn new(width: usize, height: usize, dot: u8, effort: &mut Effort) -> Option<Self> {
        let sides = 1..=LONGEST;
        let fits = sides.contains(&width) && sides.contains(&height) && width * height <= MOST;
        if !fits {
            return None;
        }
        effort.draw(width * height)?;
        Some(Self {
            width,
            height,
            all: vec![dot; width * height],
        })
    }
}

impl Picture {
    /// Put a picture on a plane, with its upper left corner here. What nobody can see at
    /// its edges goes. None if that is everything. [`Plane::show`] comes next.
    pub(super) fn new(
        plane: &Plane,
        (x, y): (usize, usize),
        dots: &Dots,
        colors: &Colors,
    ) -> Option<Self> {
        let is_seen = |dot: &u8| colors[usize::from(*dot)][3] > 0;
        // Nothing is outside of the plane.
        let across = (plane.width + 2. * plane.left).round() as usize;
        let down = (plane.height + 2. * plane.top).round() as usize;
        let (width, height) = (across.saturating_sub(x), down.saturating_sub(y));
        let (mut left, mut right) = (dots.width, 0);
        let (mut top, mut bottom) = (dots.height, 0);
        for (number, line) in dots.all.chunks_exact(dots.width).take(height).enumerate() {
            let line = &line[..width.min(dots.width)];
            let Some(first) = line.iter().position(is_seen) else {
                continue;
            };
            let last = line.iter().rposition(is_seen).unwrap_or(first);
            (left, right) = (left.min(first), right.max(last + 1));
            (top, bottom) = (top.min(number), number + 1);
        }
        if left >= right {
            return None;
        }
        let lines = dots.all.chunks_exact(dots.width);
        let lines = lines.skip(top).take(bottom - top);
        let mut seen = Vec::with_capacity((right - left) * (bottom - top));
        lines.for_each(|line| seen.extend_from_slice(&line[left..right]));
        let (width, height) = (right - left, bottom - top);
        Some(Self {
            width: width as u32,
            height: height as u32,
            place: plane.place((x + left, y + top), (width, height)),
            png: None,
            dots: seen.into(),
            colors: *colors,
        })
    }

    /// Inspect compressed data before a platform decoder can allocate its canvas.
    pub(super) fn from_png(bytes: Vec<u8>, place: Place) -> Option<Self> {
        let mut data = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
        let mut image = false;
        let mut size = None;
        loop {
            let (length, rest) = data.split_first_chunk()?;
            let end = (u32::from_be_bytes(*length) as usize).checked_add(4)?;
            let (part, rest) = rest.split_at_checked(end)?;
            let (check, next) = rest.split_first_chunk()?;
            // PNG §5.5: CRC-32 covers the chunk type and payload.
            let mut crc = u32::MAX;
            for byte in part {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
                }
            }
            if !crc != u32::from_be_bytes(*check) {
                return None;
            }
            match &part[..4] {
                b"IHDR" if size.is_none() && part.len() == 17 => {
                    let width = u32::from_be_bytes(part[4..8].try_into().ok()?);
                    let height = u32::from_be_bytes(part[8..12].try_into().ok()?);
                    let sides = 1..=LONGEST as u32;
                    if !sides.contains(&width)
                        || !sides.contains(&height)
                        || width * height > MOST as u32
                    {
                        return None;
                    }
                    size = Some((width, height));
                }
                b"IHDR" | b"acTL" => return None,
                _ if size.is_none() => return None,
                b"pHYs" if part.len() != 13 || part[4..8] != part[8..12] => return None,
                b"IDAT" => image |= part.len() > 4,
                b"IEND" if part.len() == 4 && image && next.is_empty() => break,
                b"IEND" => return None,
                _ => {}
            }
            data = next;
        }
        let (width, height) = size?;
        Some(Self {
            width,
            height,
            place,
            png: Some(bytes.into()),
            dots: Arc::default(),
            colors: [[0; 4]; 256],
        })
    }

    /// The compressed PNG of an IMSC subtitle. The platform decodes it in place
    /// of using the indexed pixels of a disc or broadcast.
    pub fn png(&self) -> Option<&[u8]> {
        self.png.as_deref()
    }

    /// Its pixels from left to right and from top to bottom: red, green, blue and how opaque
    /// it is, in a byte each. The colors are multiplied by the last one.
    pub fn pixels(&self) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(4 * self.dots.len());
        for dot in self.dots.iter() {
            pixels.extend_from_slice(&self.colors[usize::from(*dot)]);
        }
        pixels
    }

    /// The same in less memory: the number of the color of each pixel.
    pub fn dots(&self) -> &[u8] {
        &self.dots
    }

    /// The colors for [`Self::dots`]: how opaque one is, then red, green and blue, which are
    /// not multiplied here.
    pub fn colors(&self) -> [u32; 256] {
        self.colors.map(|[red, green, blue, opaque]| {
            let whole = u32::from(opaque).max(1);
            let part = |color: u8| (u32::from(color) * 255 / whole).min(255) as u8;
            u32::from_be_bytes([opaque, part(red), part(green), part(blue)])
        })
    }

    /// How many bytes it takes in memory.
    pub fn size(&self) -> usize {
        size_of::<Self>() + self.dots.len() + self.png().map_or(0, <[u8]>::len)
    }
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        // Most of the time a cue is compared with itself.
        std::ptr::eq(self, other)
            || (self.width, self.height, self.place) == (other.width, other.height, other.place)
                && self.colors == other.colors
                && self.dots == other.dots
                && self.png == other.png
    }
}

impl fmt::Debug for Picture {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "{}x{} at {:?}", self.width, self.height, self.place)
    }
}

/// The area that the author of a subtitle had, and which part of it the film fills. They
/// are not the same if somebody has cut off the black bars of the film.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plane {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// How much wider than high the film is as a viewer sees it. None if nobody knows.
pub(super) fn shape(film: Option<&Track>) -> Option<f64> {
    let film = film.filter(|film| film.width > 0 && film.height > 0)?;
    let (across, down) = match film.aspect {
        (across, down) if across > 0 && down > 0 => (across, down),
        // The pixels of television need not be square.
        _ if is_standard(film.width, film.height) => return None,
        _ => (1, 1),
    };
    let width = f64::from(film.width) * f64::from(across);
    let height = f64::from(film.height) * f64::from(down);
    Some(if film.rotation % 180 == 0 {
        width / height
    } else {
        height / width
    })
}

/// Whether this is the size of television before HD.
pub(super) fn is_standard(width: u32, height: u32) -> bool {
    (640..=720).contains(&width) && matches!(height, 480 | 576)
}

impl Plane {
    /// An area of this many pixels, on a film of this shape.
    pub fn new(width: u32, height: u32, film: Option<f64>) -> Self {
        let (across, down) = (f64::from(width.max(1)), f64::from(height.max(1)));
        let whole = Self {
            left: 0.,
            top: 0.,
            width: across,
            height: down,
        };
        let Some(film) = film else {
            return whole;
        };
        let shape = if !is_standard(width, height) {
            across / down
        } else if film > 1.55 {
            16. / 9.
        } else {
            4. / 3.
        };
        // Sizes are rounded.
        let part = film / shape;
        if !(0.2..=5.).contains(&part) || (0.97..=1.03).contains(&part) {
            return whole;
        }
        let (width, height) = (across * part.min(1.), down / part.max(1.));
        Self {
            left: (across - width) / 2.,
            top: (down - height) / 2.,
            width,
            height,
        }
    }

    /// Where a picture lies on the film. That is outside of it for one on a black bar.
    fn place(&self, (x, y): (usize, usize), (width, height): (usize, usize)) -> Place {
        Place {
            left: (x as f64 - self.left) / self.width,
            top: (y as f64 - self.top) / self.height,
            width: width as f64 / self.width,
            height: height as f64 / self.height,
        }
    }

    /// The pictures of a screen, with those from a black bar on the film. What is in the same
    /// half of the screen moves together, because two lines of a text can be two pictures.
    pub fn show(&self, mut pictures: Vec<Picture>) -> Vec<Arc<Picture>> {
        for lower in [false, true] {
            let places = pictures.iter_mut().map(|picture| &mut picture.place);
            let is_here = |place: &&mut Place| (place.top + place.height / 2. > 0.5) == lower;
            let places = places.filter(is_here);
            let (across, down): (Vec<_>, Vec<_>) = places
                .map(|place| {
                    (
                        (&mut place.left, place.width),
                        (&mut place.top, place.height),
                    )
                })
                .unzip();
            move_in(self.left, across);
            move_in(self.top, down);
        }
        pictures.into_iter().map(Arc::new).collect()
    }
}

/// Move what lies on a black bar of this size onto the film, and the others as far as that,
/// but not out of the film. Each part has a place and a size.
fn move_in(bar: f64, mut parts: Vec<(&mut f64, f64)>) {
    // The others are too large to go anywhere.
    parts.retain(|(_, size)| bar > 0. && *size < 1. - 2. * MARGIN);
    let inside = |at: f64, size: f64| crate::order::within(at, MARGIN, 1. - MARGIN - size);
    let is_out = |at: f64, size: f64| at < 0. || at + size > 1.;
    let out = parts.iter().map(|(at, size)| (**at, *size));
    let ways = out.filter(|(at, size)| is_out(*at, *size));
    let ways = ways.map(|(at, size)| inside(at, size) - at);
    if let Some(way) = ways.max_by(|a, b| a.abs().total_cmp(&b.abs())) {
        for (at, size) in parts {
            *at = inside(*at + way, size);
        }
    }
}

/// A color of video, which has a brightness and two differences in color. HD has other
/// numbers for them than television before it.
pub(super) fn color(y: u8, cb: u8, cr: u8, opacity: u8, is_hd: bool) -> Color {
    let y = 1.164_4 * (f32::from(y) - 16.);
    let (cb, cr) = (f32::from(cb) - 128., f32::from(cr) - 128.);
    let [red, green, blue] = if is_hd {
        [1.792_7 * cr, -0.213_2 * cb - 0.532_9 * cr, 2.112_4 * cb]
    } else {
        [1.596 * cr, -0.391_8 * cb - 0.813 * cr, 2.017_2 * cb]
    };
    // A cast to a byte stops at both ends.
    let [red, green, blue] = [red, green, blue].map(|part| (y + part).round() as u8);
    multiplied([red, green, blue], opacity)
}

/// A color and its opacity, as the screen wants them.
pub(super) fn multiplied(color: [u8; 3], opacity: u8) -> Color {
    let part = |part: u8| ((u32::from(part) * u32::from(opacity) + 127) / 255) as u8;
    let [red, green, blue] = color.map(part);
    [red, green, blue, opacity]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::Kind;

    fn film(width: u32, height: u32, aspect: (u32, u32)) -> Option<f64> {
        let track = Track {
            width,
            height,
            aspect,
            ..Track::new(Kind::Video, 1)
        };
        shape(Some(&track))
    }

    /// Where white boxes go that are on the screen together: left, top, right and bottom, in
    /// thousandths of the film.
    fn shown<const N: usize>(plane: Plane, boxes: [[usize; 4]; N]) -> [[i32; 4]; N] {
        let boxes = boxes.map(|[x, y, width, height]| {
            let dots = Dots::new(width, height, 1, &mut Effort::default()).unwrap();
            Picture::new(&plane, (x, y), &dots, &[[255; 4]; 256]).unwrap()
        });
        let all = plane.show(boxes.into());
        std::array::from_fn(|at| {
            let place = all[at].place;
            let (right, bottom) = (place.left + place.width, place.top + place.height);
            [place.left, place.top, right, bottom].map(|part| (part * 1000.).round() as i32)
        })
    }

    #[test]
    fn png_subtitles_reject_every_truncation_and_single_bit_error() {
        let bytes = crate::base64::decode(super::super::ttml::RED.as_bytes()).unwrap();
        let place = Place {
            left: 0.,
            top: 0.,
            width: 1.,
            height: 1.,
        };
        assert!(Picture::from_png(bytes.clone(), place).is_some());
        for i in 0..bytes.len() {
            assert!(Picture::from_png(bytes[..i].to_vec(), place).is_none());
            for bit in 0..8 {
                let mut damaged = bytes.clone();
                damaged[i] ^= 1 << bit;
                assert!(Picture::from_png(damaged, place).is_none());
            }
        }
    }

    #[test]
    fn png_canvas_is_checked_before_platform_decoding() {
        let bytes = crate::base64::decode(super::super::ttml::RED.as_bytes()).unwrap();
        let place = Place {
            left: 0.,
            top: 0.,
            width: 1.,
            height: 1.,
        };
        let (header, data) = bytes.split_at(33);
        let inspect = |chunk: &[u8]| Picture::from_png([header, chunk, data].concat(), place);
        // Pixel aspect ratio must be square. These chunks include their CRC.
        assert!(inspect(b"\0\0\0\x09pHYs\0\0\0\x01\0\0\0\x01\0\x4f\x25\xc4\xd6").is_some());
        assert!(inspect(b"\0\0\0\x09pHYs\0\0\0\x02\0\0\0\x01\0\xc9\xb1\xb6\x78").is_none());
        assert!(inspect(b"\0\0\0\x08acTL\0\0\0\x02\0\0\0\0\xf3\x8d\x93\x70").is_none());
        assert!(inspect(&header[8..]).is_none());
        assert!(Picture::from_png([header, &data[data.len() - 12..]].concat(), place).is_none());
        for (width, height, crc) in [(4097u32, 1u32, 0xb1e30042u32), (4096, 1025, 0xaa6e4f6f)] {
            let mut large = bytes.clone();
            large[16..20].copy_from_slice(&width.to_be_bytes());
            large[20..24].copy_from_slice(&height.to_be_bytes());
            large[29..33].copy_from_slice(&crc.to_be_bytes());
            assert!(Picture::from_png(large, place).is_none());
        }
    }

    #[test]
    fn a_picture_lies_where_its_author_has_put_it() {
        // HD, and television with pixels that are not square.
        for (width, height, film) in [
            (1920, 1080, film(3840, 2160, (1, 1))),
            (1920, 1080, None),
            (720, 576, film(720, 576, (64, 45))),
            (720, 576, film(720, 576, (0, 0))),
            (720, 480, film(640, 480, (1, 1))),
            (720, 576, film(1920, 1080, (1, 1))),
        ] {
            let plane = Plane::new(width, height, film);
            let (x, y) = (width as usize / 4, height as usize / 2);
            let place = plane.place((x, y), (x, y / 2));
            let expected = Place {
                left: 0.25,
                top: 0.5,
                width: 0.25,
                height: 0.25,
            };
            assert_eq!(place, expected, "{width}x{height} {film:?}");
        }
    }

    #[test]
    fn a_film_without_its_black_bars_has_its_subtitles_inside() {
        let wide = Plane::new(1920, 1080, film(1920, 800, (1, 1)));
        let middle = [960, 540, 192, 80];
        assert_eq!(shown(wide, [middle]), [[500, 500, 600, 600]]);
        // These were below the film and above it.
        let (low, high) = ([960, 980, 192, 40], [960, 20, 192, 40]);
        assert_eq!(shown(wide, [low]), [[500, 930, 600, 980]]);
        assert_eq!(shown(wide, [high]), [[500, 20, 600, 70]]);
        // One is a line above the other, and only the lower one was outside.
        let above = [960, 900, 192, 40];
        let lines = [[500, 830, 600, 880], [500, 930, 600, 980]];
        assert_eq!(shown(wide, [above, low]), lines);
        // What is at the other end of the screen does not move with them.
        let both = [lines[1], [500, 20, 600, 70]];
        assert_eq!(shown(wide, [low, high]), both);
        // The whole screen has no room anywhere else, and a tall picture has only some.
        let screen = [0, 0, 1920, 1080];
        assert_eq!(shown(wide, [screen]), [[0, -175, 1000, 1175]]);
        assert_eq!(shown(wide, [screen, high])[1], [500, 20, 600, 70]);
        let tall = [[0, 20, 100, 895], lines[1]];
        assert_eq!(shown(wide, [[0, 200, 192, 700], low]), tall);
        // The same film with smaller pixels, and one from a DVD.
        let small = Plane::new(1280, 720, film(1280, 534, (1, 1)));
        assert!((small.top - 93.).abs() < 1e-9);
        let disc = Plane::new(720, 576, film(720, 432, (64, 45)));
        assert_eq!((disc.top, disc.height), (72., 432.));
        // Bars at the sides.
        let old = Plane::new(1920, 1080, film(1440, 1080, (1, 1)));
        assert_eq!((old.left, old.top, old.width), (240., 0., 1440.));
        assert_eq!(shown(old, [[0, 0, 144, 108]]), [[20, 0, 120, 100]]);
        // One on each side.
        let sides = [[0, 0, 144, 108], [1776, 0, 144, 108]];
        assert_eq!(shown(old, sides), [[20, 0, 120, 100], [880, 0, 980, 100]]);
        // The film stands on its side.
        let track = Track {
            rotation: -90,
            width: 1080,
            height: 1920,
            aspect: (1, 1),
            ..Track::new(Kind::Video, 1)
        };
        assert_eq!(shape(Some(&track)), Some(16. / 9.));
    }

    #[test]
    fn edges_that_nobody_sees_take_no_memory() {
        let effort = &mut Effort::default();
        let mut dots = Dots::new(100, 50, 0, effort).unwrap();
        for (x, y) in [(10, 20), (29, 24)] {
            dots.all[y * 100 + x] = 1;
        }
        let mut colors = [[0; 4]; 256];
        colors[1] = [255; 4];
        let plane = Plane::new(1000, 100, None);
        let picture = Picture::new(&plane, (100, 10), &dots, &colors).unwrap();
        assert_eq!((picture.width, picture.height), (20, 5));
        let place = picture.place;
        assert_eq!([place.left, place.top], [0.11, 0.3]);
        assert_eq!([place.width, place.height], [0.02, 0.05]);
        let pixels = picture.pixels();
        assert_eq!(pixels.len(), 400);
        assert_eq!(pixels.iter().filter(|part| **part == 255).count(), 8);
        assert_eq!((pixels[0], pixels[399]), (255, 255));
        colors[1] = [0; 4];
        assert!(Picture::new(&plane, (0, 0), &dots, &colors).is_none());
        for (width, height) in [(0, 9), (9, 0), (4097, 1), (4096, 4096), (usize::MAX, 9)] {
            assert!(Dots::new(width, height, 0, effort).is_none());
        }
        let large = |_| Dots::new(2048, 2048, 0, effort).is_some();
        assert_eq!([0; 5].map(large), [true, true, true, false, false]);
    }

    #[test]
    fn colors_of_video_become_those_of_a_screen() {
        assert_eq!(color(235, 128, 128, 255, true), [255; 4]);
        assert_eq!(color(16, 128, 128, 255, false), [0, 0, 0, 255]);
        assert_eq!(color(235, 128, 128, 128, true), [128; 4]);
        assert_eq!(color(255, 255, 255, 0, true), [0; 4]);
        // Pure red, by the numbers of HD and of the time before it.
        assert_eq!(color(63, 102, 240, 255, true), [255, 1, 0, 255]);
        assert_eq!(color(81, 90, 240, 255, false), [254, 0, 0, 255]);
    }
}
