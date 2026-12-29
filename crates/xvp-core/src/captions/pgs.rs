//! The subtitles of Blu-ray discs, which go by the names PGS and SUP.
//!
//! A *display set* says what is on the screen from its moment on: which objects lie where,
//! in which colors, and the objects themselves, which are pictures packed as runs of one
//! color. Another set ends that, and often it is an empty one. Objects and colors stay until
//! the next *epoch* begins, so that a later set can fade an object out with nothing but new
//! colors.
//!
//! A packet of Matroska is a whole set. In a transport stream each part of a set comes in a
//! packet of its own, and the time of the first one counts.

use super::{
    picture::{Colors, Dots, Effort, Picture, Plane, color, is_standard},
    pictures::Screen,
};
use crate::time::Time;
use std::sync::Arc;

/// A disc has at most so many objects in an epoch, and two of them on the screen.
const OBJECTS: usize = 64;
const PARTS: usize = 8;
/// The most bytes that all objects can take before they are unpacked.
const BYTES: usize = 4 * 1024 * 1024;

/// An object as it is packed.
#[derive(Debug, PartialEq)]
struct Object {
    id: u16,
    width: u16,
    height: u16,
    data: Vec<u8>,
}

/// An object on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    object: u16,
    at: (u16, u16),
    /// Only this much of it: left, top, width and height.
    crop: Option<[u16; 4]>,
}

/// What a set wants, until all of it is here.
#[derive(Debug)]
struct Set {
    start: Time,
    end: Option<Time>,
    size: (u16, u16),
    palette: u8,
    parts: Vec<Part>,
}

/// See the [module](self).
#[derive(Default)]
pub struct Reader {
    film: Option<f64>,
    objects: Vec<Arc<Object>>,
    /// The object whose end is still to come, and how long it wants to be.
    coming: Option<(Object, usize)>,
    palettes: Vec<(u8, Arc<Colors>)>,
    set: Option<Set>,
    /// What the last set showed, for one that repeats it.
    last: Option<(Set, Vec<Arc<Picture>>)>,
    effort: Effort,
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..)?.first_chunk()?;
    Some(u16::from_be_bytes(*bytes))
}

impl Reader {
    /// Read subtitles for a film of this shape.
    pub fn new(film: Option<f64>) -> Self {
        Self {
            film,
            ..Self::default()
        }
    }

    /// Forget all that has come.
    pub fn restart(&mut self) {
        *self = Self::new(self.film);
    }

    /// Take the next packet, which counts from `start` on.
    pub fn read(&mut self, data: &[u8], start: Time, end: Option<Time>) -> Vec<Screen> {
        self.effort = Effort::default();
        let mut screens = Vec::new();
        let mut rest = data;
        let mut count = 0;
        while let [kind, high, low, tail @ ..] = rest {
            let size = u16::from_be_bytes([*high, *low]);
            let Some((body, next)) = tail.split_at_checked(size.into()) else {
                break;
            };
            (rest, count) = (next, count + 1);
            self.segment(*kind, body, start, end, |reader| {
                screens.extend(reader.finish())
            });
        }
        // A file can lack the mark at the end of a set.
        if count > 1 {
            screens.extend(self.finish());
        }
        screens
    }

    fn segment(
        &mut self,
        kind: u8,
        body: &[u8],
        start: Time,
        end: Option<Time>,
        finish: impl FnOnce(&mut Self),
    ) {
        match kind {
            0x14 => self.palette(body),
            0x15 => self.object(body).unwrap_or_default(),
            0x16 => {
                finish(self);
                self.set = self.begin(body, start, end);
            }
            0x80 => finish(self),
            // Windows only tell a disc player how to use its memory.
            _ => {}
        }
    }

    fn begin(&mut self, data: &[u8], start: Time, end: Option<Time>) -> Option<Set> {
        let size = (half(data, 0)?, half(data, 2)?);
        let &[state, update, palette, count] = data.get(7..)?.first_chunk()?;
        if state & 0xc0 == 0x80 {
            self.objects.clear();
            self.palettes.clear();
            self.last = None;
        }
        let mut parts = Vec::new();
        let mut rest = data.get(11..)?;
        for _ in 0..usize::from(count).min(PARTS) {
            let (object, x, y) = (half(rest, 0)?, half(rest, 4)?, half(rest, 6)?);
            let is_cut = rest[3] & 0x80 != 0;
            rest = &rest[8..];
            let mut crop = None;
            if is_cut {
                let sides = [
                    half(rest, 0)?,
                    half(rest, 2)?,
                    half(rest, 4)?,
                    half(rest, 6)?,
                ];
                rest = &rest[8..];
                crop = Some(sides);
            }
            let at = (x, y);
            parts.push(Part { object, at, crop });
        }
        // Only the colors are new.
        if parts.is_empty()
            && update & 0x80 != 0
            && let Some((last, _)) = &self.last
        {
            parts.clone_from(&last.parts);
        }
        Some(Set {
            start,
            end,
            size,
            palette,
            parts,
        })
    }

    fn palette(&mut self, data: &[u8]) {
        let [id, _, entries @ ..] = data else {
            return;
        };
        // The set comes before its colors.
        let is_hd = self.set.as_ref().is_none_or(|set| set.size.1 > 576);
        let known = self.palettes.iter().position(|(known, _)| known == id);
        let at = known.unwrap_or_else(|| {
            self.palettes.push((*id, Arc::new([[0; 4]; 256])));
            self.palettes.len() - 1
        });
        let colors = Arc::make_mut(&mut self.palettes[at].1);
        for [number, y, cr, cb, opacity] in entries.as_chunks::<5>().0 {
            let new = color(*y, *cb, *cr, *opacity, is_hd);
            let old = std::mem::replace(&mut colors[usize::from(*number)], new);
            if old != new {
                self.last = None;
            }
        }
    }

    fn object(&mut self, data: &[u8]) -> Option<()> {
        let id = half(data, 0)?;
        let place = *data.get(3)?;
        let mut data = data.get(4..)?;
        if place & 0x80 != 0 {
            let &[high, middle, low] = data.first_chunk()?;
            let (width, height) = (half(data, 3)?, half(data, 5)?);
            data = &data[7..];
            // The size of the picture is a part of that.
            let size = u32::from_be_bytes([0, high, middle, low]).saturating_sub(4);
            let object = Object {
                id,
                width,
                height,
                data: Vec::new(),
            };
            self.coming = Some((object, size as usize));
        }
        let (object, size) = self.coming.as_mut().filter(|(object, _)| object.id == id)?;
        let room = (*size).min(BYTES).saturating_sub(object.data.len());
        object.data.extend_from_slice(&data[..data.len().min(room)]);
        if place & 0x40 == 0 {
            return None;
        }
        let (object, _) = self.coming.take()?;
        if self.objects.iter().any(|old| **old == object) {
            // The set repeats it for those who have only come now.
            return Some(());
        }
        self.last = None;
        self.objects.retain(|old| old.id != id);
        let used: usize = self.objects.iter().map(|old| old.data.len()).sum();
        if self.objects.len() < OBJECTS && used + object.data.len() <= BYTES {
            self.objects.push(Arc::new(object));
        }
        Some(())
    }

    /// All of a set is here.
    fn finish(&mut self) -> Option<Screen> {
        let set = self.set.take()?;
        let (start, end) = (set.start, set.end);
        let same = |last: &Set| {
            (last.size, last.palette, &last.parts) == (set.size, set.palette, &set.parts)
        };
        let pictures = match &self.last {
            Some((last, pictures)) if same(last) => pictures.clone(),
            _ => self.draw(&set),
        };
        self.last = Some((set, pictures.clone()));
        Some(Screen {
            start,
            end,
            pictures,
        })
    }

    fn draw(&mut self, set: &Set) -> Vec<Arc<Picture>> {
        let mut palettes = self.palettes.iter();
        let Some((_, colors)) = palettes.find(|(id, _)| *id == set.palette) else {
            return Vec::new();
        };
        draw(
            set.size,
            &set.parts,
            &self.objects,
            colors,
            self.film,
            &mut self.effort,
        )
    }

    /// Keep only the compressed objects that this display set uses. A palette
    /// change or a fade shares the large objects with its neighbours.
    fn snapshot(&mut self) -> Option<Frame> {
        let set = self.set.take()?;
        let colors = self.palettes.iter().find(|(id, _)| *id == set.palette);
        let objects = self
            .objects
            .iter()
            .filter(|object| set.parts.iter().any(|part| part.object == object.id))
            .cloned()
            .collect();
        let frame = Frame {
            start: set.start,
            size: set.size,
            parts: set.parts.clone(),
            colors: colors.map(|(_, colors)| colors.clone()),
            objects,
        };
        self.last = Some((set, Vec::new()));
        Some(frame)
    }
}

fn draw(
    size: (u16, u16),
    parts: &[Part],
    objects: &[Arc<Object>],
    colors: &Colors,
    film: Option<f64>,
    effort: &mut Effort,
) -> Vec<Arc<Picture>> {
    let plane = Plane::new(size.0.into(), size.1.into(), film);
    let picture = |part: &Part| {
        let object = objects.iter().find(|object| object.id == part.object)?;
        let mut dots = unpack(object, effort)?;
        if let Some(crop) = part.crop {
            dots = cut(&dots, crop.map(usize::from), effort)?;
        }
        let at = (part.at.0.into(), part.at.1.into());
        Picture::new(&plane, at, &dots, colors)
    };
    plane.show(parts.iter().filter_map(picture).collect())
}

#[derive(Debug)]
struct Frame {
    start: Time,
    size: (u16, u16),
    parts: Vec<Part>,
    colors: Option<Arc<Colors>>,
    objects: Vec<Arc<Object>>,
}

impl Frame {
    fn pictures(&self, film: Option<f64>, effort: &mut Effort) -> Vec<Arc<Picture>> {
        let Some(colors) = &self.colors else {
            return Vec::new();
        };
        draw(self.size, &self.parts, &self.objects, colors, film, effort)
    }
}

/// A seekable Blu-ray subtitle file. Only the current screen is unpacked.
#[derive(Debug)]
pub struct Sup {
    film: Option<f64>,
    frames: Vec<Frame>,
    current: Option<usize>,
    pictures: Vec<Arc<Picture>>,
}

impl Sup {
    /// Maximum size of a complete file, before unpacking.
    pub const MAX_BYTES: usize = 32 << 20;

    /// Index complete display sets, including clears. Times are on the 90 kHz disc clock.
    pub fn parse(mut file: &[u8]) -> Option<Self> {
        if file.len() > Self::MAX_BYTES {
            return None;
        }
        let mut reader = Reader::new(None);
        let mut frames = Vec::new();
        let clock = crate::time::Timescale::new(90_000)?;
        while let Some(header) = file.strip_prefix(b"PG") {
            let Some((pts, rest)) = header.split_first_chunk() else {
                break;
            };
            let Some([kind, high, low, tail @ ..]) = rest.get(4..) else {
                break;
            };
            let size = usize::from(u16::from_be_bytes([*high, *low]));
            let Some((body, rest)) = tail.split_at_checked(size) else {
                break;
            };
            file = rest;
            let start = clock.time(u32::from_be_bytes(*pts));
            reader.segment(*kind, body, start, None, |reader| {
                frames.extend(reader.snapshot())
            });
            if frames.len() > super::MAX_CUES {
                return None;
            }
        }
        // Reject unreadable files without unpacking a whole movie on open.
        let mut effort = Effort::default();
        if !frames
            .iter()
            .any(|frame| !frame.pictures(None, &mut effort).is_empty())
        {
            return None;
        }
        crate::order::sort_by_key(&mut frames, |frame| crate::order::moment(frame.start));
        Some(Self {
            film: None,
            frames,
            current: None,
            pictures: Vec::new(),
        })
    }

    pub(super) fn next_screen(&mut self) -> Option<Screen> {
        let index = self.current.map_or(0, |index| index + 1);
        let frame = self.frames.get(index)?;
        self.current = Some(index);
        Some(Screen {
            start: frame.start,
            end: None,
            pictures: frame.pictures(self.film, &mut Effort::default()),
        })
    }

    /// The film has this width and height with square pixels. A disc has black bars that a
    /// file can lack, so the next update places the pictures anew.
    pub fn fit(&mut self, (width, height): (u32, u32)) {
        let known = height > 0 && !is_standard(width, height);
        let film = known.then(|| f64::from(width) / f64::from(height));
        if film != self.film {
            (self.film, self.current) = (film, None);
            self.pictures.clear();
        }
    }

    /// Select the screen at this time, in seconds. True if it changed.
    pub fn update(&mut self, time: f64) -> bool {
        let index = self
            .frames
            .partition_point(|frame| frame.start.as_seconds() <= time)
            .checked_sub(1);
        if index == self.current {
            return false;
        }
        self.current = index;
        self.pictures = index
            .map(|i| self.frames[i].pictures(self.film, &mut Effort::default()))
            .unwrap_or_default();
        super::pictures::limit(&mut self.pictures);
        true
    }

    /// The first screen or clear after a position, without decoding it.
    pub fn next_after(&self, time: Time) -> Option<Time> {
        let next = self.frames.partition_point(|frame| frame.start <= time);
        self.frames.get(next).map(|frame| frame.start)
    }

    /// Only the cues at this position. They share the pixels of the current screen.
    pub fn cues_at(&mut self, time: Time) -> Vec<super::Cue> {
        self.update(time.as_seconds());
        let Some(index) = self.current else {
            return Vec::new();
        };
        let start = self.frames[index].start.as_seconds();
        let end = self.next_change();
        self.pictures
            .iter()
            .map(|picture| super::pictures::cue(start, end, picture.clone()))
            .collect()
    }

    /// The next change in seconds, or infinity after the last.
    pub fn next_change(&self) -> f64 {
        let next = self.current.map_or(0, |index| index + 1);
        self.frames
            .get(next)
            .map_or(f64::INFINITY, |frame| frame.start.as_seconds())
    }

    /// Pictures in drawing order.
    pub fn pictures(&self) -> &[Arc<Picture>] {
        &self.pictures
    }
}

/// A part of a picture: left, top, width and height.
fn cut(dots: &Dots, [left, top, width, height]: [usize; 4], effort: &mut Effort) -> Option<Dots> {
    let width = width.min(dots.width.checked_sub(left)?);
    let height = height.min(dots.height.checked_sub(top)?);
    let mut part = Dots::new(width, height, 0, effort)?;
    let from = dots.all.chunks_exact(dots.width).skip(top);
    for (to, from) in part.all.chunks_exact_mut(width).zip(from) {
        to.copy_from_slice(&from[left..left + width]);
    }
    Some(part)
}

/// The pixels of an object. Those that its data lacks have the number 0.
fn unpack(object: &Object, effort: &mut Effort) -> Option<Dots> {
    let mut dots = Dots::new(object.width.into(), object.height.into(), 0, effort)?;
    let mut bytes = object.data.iter().map(|byte| usize::from(*byte));
    'lines: for line in dots.all.chunks_exact_mut(dots.width) {
        let mut rest = &mut line[..];
        loop {
            let Some(first) = bytes.next() else {
                break 'lines;
            };
            // A pixel by itself, or a run of them: how many, and in which color.
            let (count, dot) = if first > 0 {
                (1, first)
            } else {
                let Some(count) = bytes.next() else {
                    break 'lines;
                };
                if count == 0 {
                    break;
                }
                let mut more = || bytes.next().unwrap_or_default();
                match count >> 6 {
                    0 => (count, 0),
                    1 => ((count & 0x3f) << 8 | more(), 0),
                    2 => (count & 0x3f, more()),
                    _ => ((count & 0x3f) << 8 | more(), more()),
                }
            };
            let (run, tail) = rest.split_at_mut(count.min(rest.len()));
            run.fill(dot as u8);
            rest = tail;
        }
    }
    Some(dots)
}

/// Writes such subtitles, for tests.
#[cfg(test)]
pub mod studio {
    /// The state of a set.
    pub const EPOCH: u8 = 0x80;
    pub const AGAIN: u8 = 0x40;
    pub const NORMAL: u8 = 0;

    pub fn segment(kind: u8, body: &[u8]) -> Vec<u8> {
        [&[kind], &(body.len() as u16).to_be_bytes()[..], body].concat()
    }

    /// What lies where, on a plane of this size: objects and their corners.
    pub fn composition(size: (u16, u16), state: u8, parts: &[(u16, u16, u16)]) -> Vec<u8> {
        let mut body = [size.0.to_be_bytes(), size.1.to_be_bytes()].concat();
        body.extend([0x10, 0, 1, state, 0, 0, parts.len() as u8]);
        for (object, x, y) in parts {
            body.extend(object.to_be_bytes());
            body.extend([0, 0]);
            body.extend([x.to_be_bytes(), y.to_be_bytes()].concat());
        }
        segment(0x16, &body)
    }

    /// Colors with a number, a brightness and how opaque they are.
    pub fn palette(colors: &[(u8, u8, u8)]) -> Vec<u8> {
        let mut body = vec![0, 0];
        for (number, y, opacity) in colors {
            body.extend([*number, *y, 128, 128, *opacity]);
        }
        segment(0x14, &body)
    }

    /// An object in pieces of at most so many bytes.
    pub fn object(id: u16, width: usize, dots: &[u8], most: usize) -> Vec<u8> {
        let mut data = Vec::new();
        for line in dots.chunks(width) {
            for run in line.chunk_by(|a, b| a == b) {
                let (mut rest, dot) = (run.len(), run[0]);
                while rest > 0 {
                    let count = rest.min(0x3fff);
                    rest -= count;
                    let [high, low] = (count as u16).to_be_bytes();
                    match (count, dot) {
                        (1..64, 0) => data.extend([0, low]),
                        (_, 0) => data.extend([0, 0x40 | high, low]),
                        (1..3, _) => data.extend(std::iter::repeat_n(dot, count)),
                        (3..64, _) => data.extend([0, 0x80 | low, dot]),
                        _ => data.extend([0, 0xc0 | high, low, dot]),
                    }
                }
            }
            data.extend([0, 0]);
        }
        let mut head = (data.len() as u32 + 4).to_be_bytes()[1..].to_vec();
        head.extend((width as u16).to_be_bytes());
        head.extend(((dots.len() / width) as u16).to_be_bytes());
        let data = [head, data].concat();
        let last = data.len().div_ceil(most) - 1;
        let pieces = data.chunks(most).enumerate().map(|(number, piece)| {
            let first = if number == 0 { 0x80 } else { 0 };
            let last = if number == last { 0x40 } else { 0 };
            let [high, low] = id.to_be_bytes();
            segment(0x15, &[&[high, low, 0, first | last], piece].concat())
        });
        pieces.flatten().collect()
    }

    /// A box in white with a black edge, and nothing around it.
    pub fn sign(width: usize, height: usize) -> Vec<u8> {
        let dot = |x: usize, y: usize| match x.min(y).min(width - 1 - x).min(height - 1 - y) {
            0 => 0,
            1 => 1,
            _ => 2,
        };
        let all = (0..height).flat_map(|y| (0..width).map(move |x| dot(x, y)));
        all.collect()
    }

    pub const END: [u8; 3] = [0x80, 0, 0];

    /// One sign on a plane of 1920 by 1080.
    pub fn shown(width: usize, height: usize, at: (u16, u16)) -> Vec<u8> {
        [
            composition((1920, 1080), EPOCH, &[(0, at.0, at.1)]),
            palette(&[(1, 16, 255), (2, 235, 255)]),
            object(0, width, &sign(width, height), 0xf000),
            END.to_vec(),
        ]
        .concat()
    }

    /// Nothing any more.
    pub fn over() -> Vec<u8> {
        [composition((1920, 1080), NORMAL, &[]), END.to_vec()].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::{studio::*, *};

    const NOW: Time = Time::from_millis(5_000);

    fn read(reader: &mut Reader, data: &[u8]) -> Vec<Arc<Picture>> {
        let mut screens = reader.read(data, NOW, None);
        assert_eq!(screens.len(), 1);
        let screen = screens.remove(0);
        assert_eq!((screen.start, screen.end), (NOW, None));
        screen.pictures
    }

    #[test]
    fn a_set_shows_its_objects_and_the_next_one_ends_that() {
        let mut reader = Reader::new(None);
        let [picture] = &read(&mut reader, &shown(100, 40, (910, 960)))[..] else {
            panic!("one picture");
        };
        // The edge that nobody sees is gone.
        assert_eq!((picture.width, picture.height), (98, 38));
        let place = picture.place;
        assert_eq!(place.left, 911. / 1920.);
        assert_eq!(place.top, 961. / 1080.);
        assert_eq!(place.width, 98. / 1920.);
        let pixels = picture.pixels();
        assert_eq!(pixels[..4], [0, 0, 0, 255]);
        assert_eq!(pixels[4 * 99..][..4], [255; 4]);
        assert!(read(&mut reader, &over()).is_empty());
    }

    #[test]
    fn every_kind_of_run_comes_out_as_it_went_in() {
        // Runs of 1, 2, 3, 63, 64 and more pixels, in the first color and in others.
        let lengths = [1, 2, 3, 63, 64, 200, 1500];
        let line = |shift: usize| {
            let runs = lengths.iter().enumerate();
            let runs = runs.flat_map(move |(number, length)| {
                let dot = if (number + shift).is_multiple_of(2) {
                    0
                } else {
                    7 + number
                };
                std::iter::repeat_n(dot as u8, *length)
            });
            runs.collect::<Vec<_>>()
        };
        let dots = [line(0), line(1)].concat();
        let width = dots.len() / 2;
        for most in [20, 0xf000] {
            let mut reader = Reader::new(None);
            assert!(
                reader
                    .read(&object(3, width, &dots, most), NOW, None)
                    .is_empty()
            );
            let object = unpack(&reader.objects[0], &mut Effort::default());
            assert_eq!(object.unwrap().all, dots);
        }
    }

    #[test]
    fn a_fade_needs_nothing_but_new_colors() {
        let mut reader = Reader::new(None);
        let first = read(&mut reader, &shown(100, 40, (0, 0)));
        let part = [(0, 0, 0)];
        let fade = [
            composition((1920, 1080), NORMAL, &part),
            palette(&[(1, 16, 100), (2, 235, 100)]),
            END.to_vec(),
        ];
        let faded = read(&mut reader, &fade.concat());
        assert_eq!(faded[0].pixels()[4 * 99..][..4], [100; 4]);
        assert_eq!(faded[0].place, first[0].place);
        // A set can say that only its colors are new, and name no object.
        let mut only = composition((1920, 1080), NORMAL, &[]);
        only[3 + 8] = 0x80;
        let only = [only, palette(&[(2, 235, 50)]), END.to_vec()].concat();
        assert_eq!(read(&mut reader, &only)[0].pixels()[4 * 99..][..4], [50; 4]);
        // The next epoch knows nothing of that.
        let epoch = [composition((1920, 1080), EPOCH, &part), END.to_vec()].concat();
        assert!(read(&mut reader, &epoch).is_empty());
    }

    #[test]
    fn a_set_that_repeats_the_last_one_is_the_same_picture() {
        let mut reader = Reader::new(None);
        let first = read(&mut reader, &shown(100, 40, (0, 0)));
        let again = [
            composition((1920, 1080), AGAIN, &[(0, 0, 0)]),
            palette(&[(1, 16, 255), (2, 235, 255)]),
            object(0, 100, &sign(100, 40), 0xf000),
            END.to_vec(),
        ];
        let second = read(&mut reader, &again.concat());
        assert!(Arc::ptr_eq(&first[0], &second[0]));
        // Another object with the same number is another picture.
        let other = [
            composition((1920, 1080), AGAIN, &[(0, 0, 0)]),
            object(0, 100, &sign(100, 50), 0xf000),
            END.to_vec(),
        ];
        assert_eq!(read(&mut reader, &other.concat())[0].height, 48);
    }

    #[test]
    fn a_set_can_come_in_many_packets() {
        let mut reader = Reader::new(None);
        let later = Time::from_millis(4_990);
        let parts = [
            palette(&[(1, 16, 255), (2, 235, 255)]),
            object(0, 100, &sign(100, 40), 0xf000),
        ];
        let first = composition((1920, 1080), EPOCH, &[(0, 0, 0)]);
        assert!(reader.read(&first, NOW, None).is_empty());
        for part in parts {
            assert!(reader.read(&part, later, None).is_empty());
        }
        let screens = reader.read(&END, later, None);
        assert_eq!((screens[0].start, screens[0].pictures.len()), (NOW, 1));
        // Without a mark at the end.
        let set = shown(100, 40, (0, 0));
        assert_eq!(read(&mut reader, &set[..set.len() - 3]).len(), 1);
    }

    #[test]
    fn a_part_of_an_object_can_be_shown_in_its_place() {
        let mut set = composition((1920, 1080), EPOCH, &[(0, 100, 200)]);
        // Left, top, width and height of what is left of it.
        set.extend([0, 10, 0, 5, 0, 20, 0, 6]);
        set[3 + 11 + 3] = 0x80;
        set[2] += 8;
        let rest = [
            palette(&[(1, 16, 255), (2, 235, 255)]),
            object(0, 100, &sign(100, 40), 0xf000),
        ];
        let set = [set, rest.concat(), END.to_vec()].concat();
        let picture = &read(&mut Reader::new(None), &set)[0];
        assert_eq!((picture.width, picture.height), (20, 6));
        assert_eq!(picture.place.left, 100. / 1920.);
        assert_eq!(picture.place.top, 200. / 1080.);
    }

    #[test]
    fn a_few_bytes_cannot_ask_for_endless_work() {
        let mut reader = Reader::new(None);
        // An object without data, all of whose pixels are seen, many times.
        let mut set = [
            composition((2048, 2048), EPOCH, &[(0, 0, 0); 8]),
            palette(&[(0, 235, 255)]),
            segment(0x15, &[0, 0, 0, 0xc0, 0, 0, 4, 8, 0, 8, 0]),
            END.to_vec(),
        ];
        assert!(read(&mut reader, &set.concat()).len() < 5);
        // The next packet is as good as any other.
        set[0] = composition((2048, 2048), NORMAL, &[(0, 0, 0)]);
        assert_eq!(read(&mut reader, &set.concat()).len(), 1);
    }

    #[test]
    fn data_that_makes_no_sense_shows_nothing() {
        let set = shown(100, 40, (0, 0));
        for end in 0..set.len() {
            let mut reader = Reader::new(None);
            let screens = reader.read(&set[..end], NOW, None);
            let pictures = screens.iter().flat_map(|screen| &screen.pictures);
            assert!(pictures.count() <= 1);
        }
        // An object that never ends, and more of them than there can be.
        let mut reader = Reader::new(None);
        for _ in 0..200 {
            let long = [
                &[0, 1, 0, 0x80, 255, 255, 255, 9, 0, 9, 0],
                &[1; 50_000][..],
            ];
            reader.read(&segment(0x15, &long.concat()), NOW, None);
            reader.read(
                &segment(0x15, &[&[0, 1, 0, 0], &[1; 60_000][..]].concat()),
                NOW,
                None,
            );
        }
        assert!(reader.coming.as_ref().unwrap().0.data.len() <= BYTES);
        for id in 0..1000 {
            reader.read(&object(id, 9, &[1; 9], 100), NOW, None);
        }
        assert_eq!(reader.objects.len(), OBJECTS);
    }
}
