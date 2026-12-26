//! MPEG-1 and MPEG-2 video: ISO/IEC 11172-2 and 13818-2.
//!
//! Many files state a time only now and then, and leave the others to a model of the
//! decoder: it shows a picture that others need when it decodes the next one of that kind,
//! and all others at once. How long each lasts stands in the pictures. So they say all that
//! it takes.

use crate::file::track::ratio;
use crate::transmux::{Place, Seen};

/// The names of the units, which are the bytes behind 00 00 01.
const PICTURE: u8 = 0;
const SLICES: std::ops::RangeInclusive<u8> = 1..=0xaf;
const NOTES: u8 = 0xb2;
const SEQUENCE: u8 = 0xb3;
const EXTENSION: u8 = 0xb5;
const END: u8 = 0xb7;
const GROUP: u8 = 0xb8;

/// So many parts of a tick are enough to count every usual rate without an error.
pub const PARTS: i64 = 8;

/// What the headers say about all pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sequence {
    pub width: u32,
    pub height: u32,
    /// The shape of one sample.
    pub aspect: (u32, u32),
    /// Pictures in a number of seconds.
    pub rate: (u32, u32),
    /// Whether it is MPEG-2.
    pub newer: bool,
    /// Whether all pictures have all of their lines at once.
    progressive: bool,
    /// Whether every picture is shown as soon as it is decoded.
    at_once: bool,
    /// H.273 primaries, transfer and matrix, if they are stated.
    pub color: Option<[u16; 3]>,
    /// The number for the shape, which means something else in MPEG-2.
    shape: u8,
}

/// What a picture says about its place in time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    /// Whether it is shown as soon as it is decoded, since no other picture needs it.
    pub free: bool,
    /// How long it is shown, in parts of a tick.
    pub lasts: i64,
}

/// A picture that is not over yet.
#[derive(Clone, Copy, Debug, Default)]
struct Picture {
    /// The number of its turn within the group.
    number: u16,
    /// 1 if it needs no other picture, 2 if it needs one before, 3 if it needs two.
    kind: u8,
    /// How often half of its lines are shown.
    halves: u8,
    /// Whether it has half of its lines, and a picture of its own has the others.
    half: bool,
    /// Whether that one came as well.
    joined: bool,
}

impl Picture {
    /// Whether a picture with these fields has the other half of its lines.
    fn waits_for(&self, fields: &[u8]) -> bool {
        self.half && !self.joined && self.number == turn(fields)
    }
}

/// Follows the units of a stream.
#[derive(Default)]
pub struct Mpeg {
    /// The headers of the sequence, as they are in the stream.
    config: Vec<u8>,
    /// Whether the last unit belongs to them, and which kinds of extensions came. Each counts
    /// once.
    heading: bool,
    extensions: u16,
    sequence: Option<Sequence>,
    picture: Option<Picture>,
    /// Whether the pictures between the last one that a decoder can start with and the next
    /// one that others need are complete without what came before.
    closed: bool,
    /// Whether they are still to come.
    leading: bool,
    /// What the group says about that, up to its first picture.
    group: bool,
}

impl Mpeg {
    /// How much of a unit it takes to know it.
    pub fn wanted(first: u8) -> usize {
        match first {
            PICTURE => 5,
            // Two tables of 64 numbers can follow.
            SEQUENCE => 9 + 128,
            EXTENSION => 16,
            GROUP => 5,
            _ => 1,
        }
    }

    /// Where a unit can lie in the data of a picture.
    pub fn place(&self, unit: &[u8]) -> Place {
        match unit {
            [PICTURE, rest @ ..] => match self.picture {
                Some(picture) if picture.waits_for(rest) => Place::Further,
                _ => Place::First,
            },
            [SEQUENCE | GROUP, ..] => Place::Front,
            [first, ..] if SLICES.contains(first) => Place::Further,
            _ => Place::Anywhere,
        }
    }

    /// Whether all pictures end here, with this unit.
    pub fn is_end(unit: &[u8]) -> bool {
        unit.first() == Some(&END)
    }

    /// Whether the times of a packet belong to the picture that begins with this unit.
    pub fn is_picture(unit: &[u8]) -> bool {
        unit.first() == Some(&PICTURE)
    }

    /// Take in the next unit.
    pub fn add(&mut self, unit: &[u8]) {
        let heading = std::mem::take(&mut self.heading);
        match *unit {
            [SEQUENCE, ref fields @ ..] => {
                self.config.clear();
                self.extensions = 0;
                self.sequence = sequence(fields);
                self.keep(unit);
            }
            [NOTES, ..] => self.heading = heading,
            [EXTENSION, ref fields @ ..] if matches!(fields, [0x80..=0x8f, ..]) => {
                self.extend_picture(fields);
            }
            [EXTENSION, first, ..] if heading => {
                self.heading = true;
                let kind = 1 << (first >> 4);
                if self.extensions & kind == 0 {
                    self.extensions |= kind;
                    if let Some(sequence) = &mut self.sequence {
                        extend(sequence, &unit[1..]);
                    }
                    self.keep(unit);
                }
            }
            [GROUP, ref fields @ ..] => {
                self.group = fields.get(3).is_some_and(|byte| byte & 0x40 != 0);
            }
            [PICTURE, ref fields @ ..] => match &mut self.picture {
                // The second half of the lines.
                Some(picture) if picture.waits_for(fields) => picture.joined = true,
                picture => {
                    *picture = Some(Picture {
                        number: turn(fields),
                        kind: fields.get(1).map_or(0, |byte| byte >> 3 & 7),
                        halves: 2,
                        half: false,
                        joined: false,
                    });
                }
            },
            _ => {}
        }
    }

    fn keep(&mut self, unit: &[u8]) {
        self.heading = true;
        self.config.extend([0, 0, 1]);
        self.config.extend(unit);
    }

    // The picture coding extension of MPEG-2.
    fn extend_picture(&mut self, fields: &[u8]) {
        let (Some(picture), Some(sequence)) = (&mut self.picture, &self.sequence) else {
            return;
        };
        let &[_, _, structure, first, whole, ..] = fields else {
            return;
        };
        if structure & 3 != 3 {
            picture.half = true;
            picture.halves = if picture.joined { 2 } else { 1 };
            return;
        }
        let again = first & 2 != 0;
        let top = first & 0x80 != 0;
        picture.halves = match (sequence.progressive, again) {
            (_, false) => 2,
            (true, true) if top => 6,
            (true, true) => 4,
            (false, true) if whole & 0x80 != 0 => 3,
            (false, true) => 2,
        };
    }

    /// What the units since the last call make up.
    pub fn picture(&mut self) -> (Seen, Turn) {
        let Some(picture) = self.picture.take() else {
            return Default::default();
        };
        let key = picture.kind == 1;
        let free = picture.kind == 3;
        if key {
            (self.leading, self.closed) = (true, self.group);
        } else if !free {
            self.leading = false;
        }
        self.group = false;
        let half = self.sequence.map_or(0, |sequence| sequence.half());
        let lasts = half * i64::from(picture.halves);
        let seen = Seen {
            key,
            needs: free && self.leading && !self.closed,
            duration: u32::try_from(lasts / PARTS).ok(),
            ..Seen::default()
        };
        let free = free || self.sequence.is_some_and(|sequence| sequence.at_once);
        (seen, Turn { free, lasts })
    }

    /// What the last headers say, and the headers themselves.
    pub fn describe(&self) -> Option<(Sequence, &[u8])> {
        Some((self.sequence?, &self.config))
    }

    /// Remember headers from another place of the stream.
    pub fn learn(&mut self, unit: &[u8]) {
        if matches!(unit.first(), Some(&(SEQUENCE | EXTENSION | NOTES))) {
            self.add(unit);
        }
    }
}

impl Sequence {
    /// How long half of the lines of a picture are shown, in parts of a tick.
    fn half(&self) -> i64 {
        let (pictures, seconds) = self.rate;
        90_000 * PARTS / 2 * i64::from(seconds) / i64::from(pictures.max(1))
    }
}

fn turn(fields: &[u8]) -> u16 {
    match fields {
        [high, low, ..] => u16::from_be_bytes([*high, *low]) >> 6,
        _ => u16::MAX,
    }
}

// Clause 2.4.2.3 of ISO/IEC 11172-2.
fn sequence(fields: &[u8]) -> Option<Sequence> {
    const RATES: [(u32, u32); 8] = [
        (24_000, 1001),
        (24, 1),
        (25, 1),
        (30_000, 1001),
        (30, 1),
        (50, 1),
        (60_000, 1001),
        (60, 1),
    ];
    let &[a, b, c, d, ..] = fields else {
        return None;
    };
    let width = u32::from(a) << 4 | u32::from(b >> 4);
    let height = u32::from(b & 15) << 8 | u32::from(c);
    let rate = *RATES.get(usize::from(d & 15).checked_sub(1)?)?;
    (width > 0 && height > 0).then_some(Sequence {
        width,
        height,
        aspect: old_aspect(d >> 4),
        rate,
        newer: false,
        progressive: true,
        at_once: false,
        color: None,
        shape: d >> 4,
    })
}

// How high a sample is for its width, in ten thousandths.
fn old_aspect(number: u8) -> (u32, u32) {
    const HEIGHTS: [u32; 14] = [
        10_000, 6_735, 7_031, 7_615, 8_055, 8_437, 8_935, 9_157, 9_815, 10_255, 10_695, 10_950,
        11_575, 12_015,
    ];
    let height = usize::from(number).checked_sub(1);
    let height = height.and_then(|index| HEIGHTS.get(index));
    height.map_or((1, 1), |&height| ratio(10_000, height))
}

// Clauses 6.2.2.3 and 6.2.2.4 of ISO/IEC 13818-2.
fn extend(sequence: &mut Sequence, fields: &[u8]) {
    match *fields {
        [a, b, c, _, _, e, ..] if a >> 4 == 1 => {
            sequence.newer = true;
            sequence.progressive = b & 8 != 0;
            sequence.width |= (u32::from(b & 1) << 1 | u32::from(c >> 7)) << 12;
            sequence.height |= u32::from(c >> 5 & 3) << 12;
            sequence.at_once = e & 0x80 != 0;
            let (more, less) = (u32::from(e >> 5 & 3) + 1, u32::from(e & 31) + 1);
            let (pictures, seconds) = sequence.rate;
            sequence.rate = (pictures * more, seconds * less);
            sequence.aspect = new_aspect(sequence, (0, 0));
        }
        [a, ref rest @ ..] if a >> 4 == 2 => {
            let size = match (a & 1, rest) {
                (1, &[primaries, transfer, matrix, ref size @ ..]) => {
                    sequence.color = Some([primaries, transfer, matrix].map(u16::from));
                    size
                }
                (0, size) => size,
                _ => return,
            };
            if let &[a, b, c, d, ..] = size {
                let bits = u32::from_be_bytes([a, b, c, d]);
                let shown = (bits >> 18, bits >> 3 & 0x3fff);
                sequence.aspect = new_aspect(sequence, shown);
            }
        }
        _ => {}
    }
}

// MPEG-2 states the shape of the whole picture. By the standard that is the part to show, but
// most writers mean what they coded. So the part only counts if it leads to a usual shape,
// as in FFmpeg.
fn new_aspect(sequence: &Sequence, (width, height): (u32, u32)) -> (u32, u32) {
    let shape = match sequence.shape {
        2 => (4, 3),
        3 => (16, 9),
        4 => (221, 100),
        _ => return (1, 1),
    };
    let sample = |(width, height)| ratio(shape.0 * height, shape.1 * width);
    let (across, down) = sample((width, height));
    let whole = u64::from(across) * u64::from(sequence.width);
    let high = u64::from(down) * u64::from(sequence.height);
    let usual = 3 * whole == 4 * high || 9 * whole == 16 * high;
    if width > 0 && height > 0 && usual {
        (across, down)
    } else {
        sample((sequence.width, sequence.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by FFmpeg: 720x576 in 4:3, 25 pictures a second.
    const OLD: &[u8] = b"\xb3\x2d\x02\x40\x23\xff\xff\xe0\x18";
    const NEW: &[u8] = b"\xb5\x14\x8a\0\x01\0\0";
    const SHOWN: &[u8] = b"\xb5\x2b\x02\x02\x05\x0b\x42\x12\0";

    fn picture(number: u16, kind: u8) -> [u8; 5] {
        let [a, b] = (number << 6 | u16::from(kind) << 3).to_be_bytes();
        [PICTURE, a, b, 0xff, 0xf8]
    }

    fn coding(structure: u8, first: u8, whole: u8) -> [u8; 6] {
        [EXTENSION, 0x8f, 0xff, 0xf0 | structure, first, whole]
    }

    fn mpeg(units: &[&[u8]]) -> Mpeg {
        let mut mpeg = Mpeg::default();
        units.iter().for_each(|unit| mpeg.add(unit));
        mpeg
    }

    #[test]
    fn the_headers_say_what_the_pictures_look_like() {
        let mpeg = mpeg(&[OLD, NEW, SHOWN]);
        let (sequence, config) = mpeg.describe().unwrap();
        assert_eq!((sequence.width, sequence.height), (720, 576));
        assert_eq!(sequence.rate, (25, 1));
        assert_eq!(sequence.aspect, (16, 15));
        assert_eq!(sequence.color, Some([2, 2, 5]));
        assert!(sequence.newer && !sequence.at_once);
        let expected = [b"\0\0\x01", OLD, b"\0\0\x01", NEW, b"\0\0\x01", SHOWN].concat();
        assert_eq!(config, expected);
    }

    #[test]
    fn the_part_to_show_counts_if_it_has_a_usual_shape() {
        // An old television shows the middle of a wide picture.
        let shown = |width: u32, height: u32| {
            let size = width << 18 | 1 << 17 | height << 3;
            let part = [&[EXTENSION, 0x2a][..], &size.to_be_bytes()].concat();
            mpeg(&[OLD, NEW, &part]).describe().unwrap().0.aspect
        };
        assert_eq!(shown(540, 576), (64, 45));
        // Here it is a mistake of the writer, and in the next one there is none.
        assert_eq!(shown(720, 480), (16, 15));
        assert_eq!(shown(0, 0), (16, 15));
    }

    #[test]
    fn a_picture_can_be_as_large_as_the_numbers_allow() {
        let mut old = OLD.to_vec();
        old[1..5].copy_from_slice(&[0xff, 0xff, 0xff, 0x43]);
        let mut new = NEW.to_vec();
        (new[2], new[3]) = (new[2] | 1, 0xe0);
        // Both numbers of the part to show are odd, so nothing cancels out.
        let size = 16_381_u32 << 18 | 1 << 17 | 16_383 << 3;
        let part = [&[EXTENSION, 0x2a][..], &size.to_be_bytes()].concat();
        let sequence = mpeg(&[&old, &new, &part]).describe().unwrap().0;
        assert_eq!((sequence.width, sequence.height), (16_383, 16_383));
        assert_eq!(sequence.aspect, (221, 100));
    }

    #[test]
    fn each_kind_of_extension_counts_once() {
        // Four times as many pictures as the header says, every 32 seconds.
        let mut slow = NEW.to_vec();
        slow[6] = 0x7f;
        let units = [&[OLD][..], &[&slow[..]; 20], &[SHOWN; 20]].concat();
        let mpeg = mpeg(&units);
        let (sequence, config) = mpeg.describe().unwrap();
        assert_eq!(sequence.rate, (100, 32));
        assert_eq!(config.len(), OLD.len() + NEW.len() + SHOWN.len() + 9);
        // Notes of the writer can lie in between.
        let mpeg = self::mpeg(&[OLD, NEW, &[NOTES, 1, 2], SHOWN]);
        assert_eq!(mpeg.describe().unwrap().0.color, Some([2, 2, 5]));
    }

    #[test]
    fn a_stream_can_say_that_no_picture_waits() {
        let mut quick = NEW.to_vec();
        quick[6] |= 0x80;
        for (header, free) in [(NEW, false), (&quick[..], true)] {
            let mut mpeg = mpeg(&[OLD, header, &picture(3, 2)]);
            assert_eq!(mpeg.picture().1.free, free);
        }
    }

    #[test]
    fn mpeg1_states_the_shape_of_a_sample() {
        let mut header = OLD.to_vec();
        header[4] = 0x83;
        let sequence = mpeg(&[&header]).describe().unwrap().0;
        assert!(!sequence.newer);
        let (width, height) = sequence.aspect;
        assert!((f64::from(width) / f64::from(height) - 12. / 11.).abs() < 0.002);
    }

    #[test]
    fn a_header_that_makes_no_sense_is_none() {
        for (at, value) in [(1, 0), (4, 0x20), (4, 0x29)] {
            let mut header = OLD.to_vec();
            header[at] = value;
            if at == 1 {
                header[2] = 0;
            }
            assert!(mpeg(&[&header]).describe().is_none(), "{at} {value}");
        }
        for size in 1..OLD.len().min(5) {
            assert!(mpeg(&[&OLD[..size]]).describe().is_none(), "{size}");
        }
    }

    #[test]
    fn pictures_that_are_shown_before_a_start_need_what_came_before() {
        let mut mpeg = mpeg(&[OLD, NEW]);
        let mut next = |units: &[&[u8]]| {
            units.iter().for_each(|unit| mpeg.add(unit));
            let (seen, turn) = mpeg.picture();
            (seen.key, seen.needs, turn.free)
        };
        assert_eq!(next(&[&picture(2, 1)]), (true, false, false));
        assert_eq!(next(&[&picture(0, 3)]), (false, true, true));
        assert_eq!(next(&[&picture(5, 2)]), (false, false, false));
        assert_eq!(next(&[&picture(3, 3)]), (false, false, true));
        // The next group says that it is complete.
        assert_eq!(
            next(&[&[GROUP, 0, 8, 0, 0x40], &picture(1, 1)]),
            (true, false, false)
        );
        assert_eq!(next(&[&picture(0, 3)]), (false, false, true));
    }

    #[test]
    fn a_picture_can_be_shown_for_longer() {
        let lasts = |sequence: &[u8], first, whole| {
            let mut mpeg = mpeg(&[OLD, sequence]);
            mpeg.add(&picture(0, 1));
            mpeg.add(&coding(3, first, whole));
            mpeg.picture().1.lasts / PARTS
        };
        // Pictures in halves repeat one of these.
        let mut halves = NEW.to_vec();
        halves[2] &= !8;
        assert_eq!(lasts(&halves, 0x80, 0), 3600);
        assert_eq!(lasts(&halves, 0x82, 0x80), 5400);
        // Without the flag for whole pictures, nothing is repeated.
        assert_eq!(lasts(&halves, 0x82, 0), 3600);
        // Others repeat all of it, once or twice.
        let whole = [(0x80, 3600), (2, 7200), (0x82, 10_800)];
        for (first, ticks) in whole {
            assert_eq!(lasts(NEW, first, 0x80), ticks, "{first}");
        }
    }

    #[test]
    fn two_halves_are_one_picture() {
        let mut mpeg = mpeg(&[OLD, NEW]);
        let first = picture(7, 1);
        assert_eq!(mpeg.place(&first), Place::First);
        mpeg.add(&first);
        mpeg.add(&coding(1, 0, 0));
        let second = picture(7, 2);
        assert_eq!(mpeg.place(&second), Place::Further);
        // One with another number is no half of it.
        assert_eq!(mpeg.place(&picture(8, 2)), Place::First);
        mpeg.add(&second);
        mpeg.add(&coding(2, 0, 0));
        assert_eq!(mpeg.place(&picture(7, 2)), Place::First);
        let (seen, turn) = mpeg.picture();
        assert!(seen.key);
        assert_eq!(turn.lasts / PARTS, 3600);
    }
}
