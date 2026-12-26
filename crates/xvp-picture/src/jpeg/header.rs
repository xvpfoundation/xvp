//! Markers and the segments behind them: ITU-T T.81, Annex B.

use super::codes::{Codes, Use};
use super::tables::Tables;
use crate::Error;

/// The most samples of brightness that a picture can have. A few bytes of a damaged packet
/// could otherwise ask for 100 MB for each picture. Films with 7680 by 4320 exist.
const MOST: usize = 8192 * 4352;

/// A marker and the bytes that belong to it.
pub(super) struct Segment<'a> {
    pub name: u8,
    /// Without the length. Empty if that makes no sense.
    pub body: &'a [u8],
    /// Behind it.
    pub end: usize,
}

/// The place and the name of the next marker. Bytes that make no sense can come before it.
pub(super) fn marker(data: &[u8], from: usize) -> Option<(usize, u8)> {
    let mut at = from;
    loop {
        at += data.get(at..)?.iter().position(|byte| *byte == 0xff)?;
        match data.get(at + 1)? {
            0 => at += 2,
            0xff => at += 1,
            name => return Some((at, *name)),
        }
    }
}

/// Whether a marker can come after a scan: the end, another scan, tables, notes, or the next
/// picture.
pub(super) fn can_follow(name: u8) -> bool {
    matches!(name, 0xc4 | 0xd8..=0xdd | 0xe0..=0xef | 0xfe)
}

/// The next segment.
pub(super) fn segment(data: &[u8], from: usize) -> Option<Segment<'_>> {
    let (at, name) = marker(data, from)?;
    let rest = &data[at + 2..];
    // Those without a length: nothing at all, restarts, and the two ends of a picture.
    let is_alone = matches!(name, 0x01 | 0xd0..=0xd9);
    let length = rest.first_chunk().map(|two| u16::from_be_bytes(*two));
    let body = length.and_then(|length| rest.get(2..length.into()));
    let body = body.filter(|_| !is_alone);
    Some(Segment {
        name,
        end: at + 2 + body.map_or(0, |body| body.len() + 2),
        body: body.unwrap_or_default(),
    })
}

/// A component of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub name: u8,
    /// How often it occurs in a unit, across and down.
    pub often: [usize; 2],
    /// The table that says how coarse it is.
    pub steps: usize,
}

/// What a picture says about itself: clause B.2.2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Frame {
    pub width: usize,
    /// Zero if it comes after the first scan.
    pub height: usize,
    /// Whether every scan makes the picture better.
    pub progressive: bool,
    pub parts: Vec<Part>,
}

fn big(bytes: [u8; 2]) -> usize {
    u16::from_be_bytes(bytes).into()
}

/// An error unless this decoder knows it.
fn supported(is_known: bool) -> Result<(), Error> {
    is_known.then_some(()).ok_or(Error::Unsupported)
}

/// An error unless the format has it.
fn valid(is_right: bool) -> Result<(), Error> {
    is_right.then_some(()).ok_or(Error::Damaged)
}

impl Frame {
    /// Whether a marker begins a picture, whichever way that is coded. An older kind of picture
    /// has the same names, and two that lie between them are something else.
    pub fn is_here(name: u8) -> bool {
        matches!(name, 0xc0..=0xcf | 0xde | 0xf7) && !matches!(name, 0xc4 | 0xc8 | 0xcc)
    }

    pub fn read(name: u8, body: &[u8]) -> Result<Self, Error> {
        // Without the arithmetic code, without a loss, and in layers are other names.
        supported(matches!(name, 0xc0..=0xc2))?;
        let &[bits, h, eight, w, idth, count, ref parts @ ..] = body else {
            return Err(Error::Damaged);
        };
        let (height, width) = (big([h, eight]), big([w, idth]));
        valid(width > 0 && count > 0)?;
        supported(bits == 8 && matches!(count, 1 | 3))?;
        let parts = parts.as_chunks::<3>().0.iter().take(count.into());
        let mut parts: Vec<_> = parts
            .map(|&[name, often, steps]| Part {
                name,
                often: [often >> 4, often & 15].map(usize::from),
                steps: (steps & 3).into(),
            })
            .collect();
        valid(parts.len() == usize::from(count))?;
        valid(
            parts
                .iter()
                .all(|part| part.often.iter().all(|often| matches!(often, 1..5))),
        )?;
        if let [part] = &mut parts[..] {
            // It only counts in comparison to others.
            part.often = [1, 1];
        }
        let frame = Self {
            width,
            height,
            progressive: name == 0xc2,
            parts,
        };
        let most = frame.most();
        let is_whole = |part: &Part| (0..2).all(|way| most[way].is_multiple_of(part.often[way]));
        supported(frame.parts.iter().all(is_whole))?;
        Ok(frame)
    }

    /// The next picture that says something about itself, and the place behind that. If the
    /// height comes later, this finds it.
    pub fn find(data: &[u8], from: usize) -> Result<Option<(Self, usize)>, Error> {
        let mut at = from;
        while let Some(found) = segment(data, at) {
            at = found.end;
            if Self::is_here(found.name) {
                let mut frame = Self::read(found.name, found.body)?;
                frame.complete(data, at)?;
                return Ok(Some((frame, at)));
            }
        }
        Ok(None)
    }

    /// Find the height behind the first scan, if it is not known yet.
    pub fn complete(&mut self, data: &[u8], from: usize) -> Result<(), Error> {
        if self.height == 0 {
            self.height = late_height(data, from).ok_or(Error::Damaged)?;
        }
        supported(self.width * self.height <= MOST)
    }

    /// How many blocks there are, those included that only fill up the last units.
    pub fn blocks(&self) -> usize {
        let [across, down] = self.units();
        let often = self.parts.iter().map(|part| part.often[0] * part.often[1]);
        across * down * often.sum::<usize>()
    }

    /// How often the finest component occurs in a unit, across and down.
    pub fn most(&self) -> [usize; 2] {
        [0, 1].map(|way| {
            let often = self.parts.iter().map(|part| part.often[way]);
            often.max().unwrap_or(1)
        })
    }

    /// How many units there are across and down: clause A.2.
    pub fn units(&self) -> [usize; 2] {
        let most = self.most();
        [
            self.width.div_ceil(8 * most[0]),
            self.height.div_ceil(8 * most[1]),
        ]
    }

    /// The samples of a component, across and down.
    pub fn size(&self, part: &Part) -> [usize; 2] {
        let most = self.most();
        [
            self.width.div_ceil(most[0] / part.often[0]),
            self.height.div_ceil(most[1] / part.often[1]),
        ]
    }

    /// Whether two pictures can be the two fields of one.
    pub fn is_like(&self, other: &Self) -> bool {
        let often = |frame: &Self| -> Vec<_> { frame.parts.iter().map(|p| p.often).collect() };
        (self.width, self.height) == (other.width, other.height) && often(self) == often(other)
    }
}

/// One component of a scan, by its place in the picture, and its tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Turn {
    pub part: usize,
    pub averages: usize,
    pub rest: usize,
}

/// What a scan says about itself: clause B.2.3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Scan {
    pub turns: Vec<Turn>,
    /// The first and the last frequency that it has.
    pub band: [usize; 2],
    /// How many of the lowest bits are still missing, if another scan brought the higher ones.
    pub before: Option<u32>,
    /// How many of the lowest bits are missing after it.
    pub after: u32,
}

impl Scan {
    pub fn read(body: &[u8], frame: &Frame) -> Result<Self, Error> {
        let (&count, rest) = body.split_first().ok_or(Error::Damaged)?;
        let count = usize::from(count);
        let (turns, _) = rest.as_chunks::<2>();
        valid((1..=frame.parts.len()).contains(&count) && turns.len() >= count)?;
        // Those that have all of them have them in the same order. Some cameras give the same
        // name to all.
        let place = |at: usize, name: u8| {
            let mut names = frame.parts.iter().map(|part| part.name);
            if count == frame.parts.len() {
                Some(at)
            } else {
                names.position(|own| own == name)
            }
        };
        let read = |(at, &[name, tables]): (usize, &[u8; 2])| {
            Some(Turn {
                part: place(at, name)?,
                averages: usize::from(tables >> 4),
                rest: usize::from(tables & 15),
            })
        };
        let read: Option<Vec<_>> = turns.iter().take(count).enumerate().map(read).collect();
        let mut scan = Self {
            turns: read.ok_or(Error::Damaged)?,
            band: [0, 63],
            before: None,
            after: 0,
        };
        valid(
            scan.turns
                .iter()
                .all(|turn| turn.averages < 4 && turn.rest < 4),
        )?;
        let twice =
            |(at, turn): (usize, &Turn)| scan.turns[..at].iter().any(|t| t.part == turn.part);
        valid(!scan.turns.iter().enumerate().any(twice))?;
        if frame.progressive {
            let &[from, to, bits, ..] = body.get(1 + 2 * count..).unwrap_or_default() else {
                return Err(Error::Damaged);
            };
            let [from, to] = [from, to].map(usize::from);
            let (high, low) = (u32::from(bits >> 4), u32::from(bits & 15));
            // Clause G.1.1.1: averages come alone, and everything else for one component.
            valid(if from == 0 { to == 0 } else { count == 1 })?;
            valid(from <= to && to < 64 && low <= 13)?;
            valid(high == 0 || high == low + 1)?;
            scan.band = [from, to];
            scan.before = (high > 0).then_some(high);
            scan.after = low;
        }
        Ok(scan)
    }
}

/// How coarse each frequency is: clause B.2.4.1. What comes before a mistake counts.
pub(super) fn read_steps(mut body: &[u8], tables: &mut Tables) -> Result<(), Error> {
    valid(!body.is_empty())?;
    while let Some((&kind, rest)) = body.split_first() {
        let table = tables.steps.get_mut(usize::from(kind & 15));
        let table = table.ok_or(Error::Damaged)?;
        body = match kind >> 4 {
            0 => {
                let (values, rest) = rest.split_first_chunk::<64>().ok_or(Error::Damaged)?;
                *table = values.map(u16::from);
                rest
            }
            1 => {
                let (values, rest) = rest.split_first_chunk::<128>().ok_or(Error::Damaged)?;
                let values = values.as_chunks::<2>().0;
                for (step, value) in table.iter_mut().zip(values) {
                    *step = u16::from_be_bytes(*value);
                }
                rest
            }
            _ => return Err(Error::Damaged),
        };
    }
    Ok(())
}

/// Codes: clause B.2.4.2. What comes before a mistake counts.
pub(super) fn read_codes(mut body: &[u8], tables: &mut Tables) -> Result<(), Error> {
    valid(!body.is_empty())?;
    while let Some((&kind, rest)) = body.split_first() {
        let (counts, rest) = rest.split_first_chunk::<16>().ok_or(Error::Damaged)?;
        let count = counts.iter().map(|count| usize::from(*count)).sum();
        let (symbols, rest) = rest.split_at_checked(count).ok_or(Error::Damaged)?;
        let (all, task) = match kind >> 4 {
            0 => (&mut tables.averages, Use::Averages),
            1 => (&mut tables.rest, Use::Rest),
            _ => return Err(Error::Damaged),
        };
        let codes = all.get_mut(usize::from(kind & 15)).ok_or(Error::Damaged)?;
        // Most cameras send the same ones with every picture.
        if !codes.is_from(counts, symbols) {
            *codes = Codes::new(counts, symbols, task).ok_or(Error::Damaged)?;
        }
        body = rest;
    }
    Ok(())
}

/// How many units lie between two restarts: clause B.2.4.4. Zero if there are none.
pub(super) fn read_interval(body: &[u8]) -> Result<usize, Error> {
    body.first_chunk()
        .map(|two| big(*two))
        .ok_or(Error::Damaged)
}

/// The height of a picture that did not know it when it began: clause B.2.5. It comes after the
/// first scan.
fn late_height(data: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        let found = segment(data, at)?;
        at = found.end;
        match found.name {
            0xdc => {
                let height = found.body.first_chunk().map(|two| big(*two));
                return height.filter(|height| *height > 0);
            }
            0xd8 | 0xd9 => return None,
            _ => {}
        }
    }
}

/// Which lines a picture has, if it is one of two fields: the note that AVI files put into it.
/// The odd ones are those that begin with the first.
pub(super) fn field(note: &[u8]) -> Option<usize> {
    match note {
        [b'A', b'V', b'I', b'1', 1, ..] => Some(0),
        [b'A', b'V', b'I', b'1', 2, ..] => Some(1),
        _ => None,
    }
}

/// Whether a comment names one of the old encoders for Windows that store a picture upside down,
/// as Windows has its bitmaps. No standard says so, but FFmpeg turns these around as well.
pub(super) fn is_flipped(comment: &[u8]) -> bool {
    comment.starts_with(b"Intel(R) JPEG Library, version 1")
        || comment.starts_with(b"Metasoft MJPEG Codec")
}

/// Whether the components are red, green and blue, if a note of Adobe says something about it.
pub(super) fn is_rgb(note: &[u8]) -> Option<bool> {
    let rest = note.strip_prefix(b"Adobe")?;
    rest.get(6).map(|kind| *kind == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The body of a picture with 16 by 24 samples and these components.
    fn body(parts: &[[u8; 3]]) -> Vec<u8> {
        [&[8, 0, 24, 0, 16, parts.len() as u8], parts.as_flattened()].concat()
    }

    fn frame(progressive: bool) -> Frame {
        let name = if progressive { 0xc2 } else { 0xc0 };
        Frame::read(name, &body(&[[1, 0x22, 0], [2, 0x11, 1], [3, 0x11, 1]])).unwrap()
    }

    #[test]
    fn a_marker_is_the_first_byte_that_is_not_filling() {
        assert_eq!(
            marker(&[1, 0xff, 0, 0xff, 0xff, 0xff, 0xd8, 9], 0),
            Some((5, 0xd8))
        );
        for none in [&[][..], &[0xff], &[0xff, 0xff], &[0xff, 0, 1]] {
            assert_eq!(marker(none, 0), None);
        }
        assert_eq!(marker(&[0xff, 0xd8], 5), None);
    }

    #[test]
    fn a_segment_ends_where_its_length_says() {
        let data = [0xff, 0xe0, 0, 4, 7, 8, 0xff, 0xd9, 0, 2];
        let note = segment(&data, 0).unwrap();
        assert_eq!((note.name, note.body, note.end), (0xe0, &[7, 8][..], 6));
        // This one has no length.
        let end = segment(&data, 6).unwrap();
        assert_eq!((end.name, end.body, end.end), (0xd9, &[][..], 8));
        // A length that makes no sense, or that goes too far.
        for length in [0, 1, 200] {
            let data = [0xff, 0xe0, 0, length, 7, 8];
            let note = segment(&data, 0).unwrap();
            assert_eq!((note.body, note.end), (&[][..], 2));
        }
    }

    #[test]
    fn a_picture_says_how_large_it_is_and_what_it_consists_of() {
        let frame = frame(false);
        assert_eq!(
            (frame.width, frame.height, frame.progressive),
            (16, 24, false)
        );
        assert_eq!(
            (frame.most(), frame.units(), frame.blocks()),
            ([2, 2], [1, 2], 12)
        );
        assert_eq!(
            frame
                .parts
                .iter()
                .map(|part| frame.size(part))
                .collect::<Vec<_>>(),
            [[16, 24], [8, 12], [8, 12]]
        );
        // A component alone has one block in a unit, whatever it says.
        let gray = Frame::read(0xc1, &body(&[[1, 0x42, 0]])).unwrap();
        assert_eq!((gray.most(), gray.units()), ([1, 1], [2, 3]));
    }

    #[test]
    fn a_picture_that_makes_no_sense_is_damaged() {
        let good = body(&[[1, 0x11, 0]]);
        assert!(Frame::read(0xc0, &good).is_ok());
        assert_eq!(Frame::read(0xc0, &good[..8]), Err(Error::Damaged));
        for (at, value) in [(4, 0), (5, 0), (7, 0x01), (7, 0x10), (7, 0x51), (7, 0x15)] {
            let mut bad = good.clone();
            bad[at] = value;
            assert_eq!(Frame::read(0xc0, &bad), Err(Error::Damaged), "{at} {value}");
        }
    }

    #[test]
    fn colors_need_a_whole_number_of_samples() {
        let read = |one, two| Frame::read(0xc0, &body(&[[1, one, 0], [2, two, 0], [3, 0x11, 0]]));
        for (one, two) in [(0x31, 0x11), (0x44, 0x22), (0x11, 0x42), (0x21, 0x12)] {
            assert!(read(one, two).is_ok());
        }
        for (one, two) in [(0x31, 0x21), (0x14, 0x13), (0x23, 0x12)] {
            assert_eq!(read(one, two), Err(Error::Unsupported));
        }
    }

    #[test]
    fn a_scan_names_components_and_their_tables() {
        let read = |body: &[u8]| Scan::read(body, &frame(false));
        let turn = |part, averages, rest| Turn {
            part,
            averages,
            rest,
        };
        let scan = read(&[2, 3, 0x12, 1, 0x30, 0, 63, 0]).unwrap();
        assert_eq!(scan.turns, [turn(2, 1, 2), turn(0, 3, 0)]);
        assert_eq!((scan.band, scan.before, scan.after), ([0, 63], None, 0));
        // All of them are in order, even if a camera gives the same name to each.
        let scan = read(&[3, 7, 0, 7, 0x11, 7, 0x11, 0, 63, 0]).unwrap();
        assert_eq!(scan.turns, [turn(0, 0, 0), turn(1, 1, 1), turn(2, 1, 1)]);
        // Nobody, somebody unknown, one twice, one too many, a table too many, and a cut one.
        for bad in [
            &[][..],
            &[0, 0, 63, 0],
            &[1, 9, 0, 0, 63, 0],
            &[2, 1, 0, 1, 0, 0, 63, 0],
            &[4, 1, 0, 2, 0, 3, 0, 4, 0, 0, 63, 0],
            &[1, 1, 0x40, 0, 63, 0],
            &[1, 1, 0x04, 0, 63, 0],
            &[2, 1, 0, 2],
        ] {
            assert_eq!(read(bad), Err(Error::Damaged), "{bad:?}");
        }
    }

    #[test]
    fn a_scan_that_makes_a_picture_better_has_one_band() {
        let read = |count: u8, band: [u8; 2], bits| {
            let turns = [1, 0, 2, 0, 3, 0];
            let all = [&[count], &turns[..2 * usize::from(count)], &band, &[bits]].concat();
            let scan = Scan::read(&all, &frame(true))?;
            Ok((scan.band, scan.before, scan.after))
        };
        assert_eq!(read(3, [0, 0], 0x02), Ok(([0, 0], None, 2)));
        assert_eq!(read(3, [0, 0], 0x21), Ok(([0, 0], Some(2), 1)));
        assert_eq!(read(1, [5, 63], 0x10), Ok(([5, 63], Some(1), 0)));
        for (count, band, bits) in [
            // Averages with something else, and something else for more than one.
            (1, [0, 5], 0),
            (2, [1, 5], 0),
            // Backwards, and too far.
            (1, [6, 5], 0),
            (1, [1, 64], 0),
            // Two bits at once, none, and too many.
            (1, [1, 5], 0x31),
            (1, [1, 5], 0x11),
            (1, [1, 5], 0x0e),
        ] {
            assert_eq!(
                read(count, band, bits),
                Err(Error::Damaged),
                "{band:?} {bits:x}"
            );
        }
        assert_eq!(Scan::read(&[1, 1, 0, 0], &frame(true)), Err(Error::Damaged));
    }

    #[test]
    fn a_segment_can_have_more_than_one_table() {
        let mut tables = Tables::default();
        let wide = [[2; 1], [1; 1]].concat().repeat(64);
        let body = [&[1][..], &[7; 64], &[0x13], &wide, &[2], &[9; 63]].concat();
        // The last one is cut. The others count.
        assert_eq!(read_steps(&body, &mut tables), Err(Error::Damaged));
        assert_eq!((tables.steps[1], tables.steps[3]), ([7; 64], [0x201; 64]));
        assert_eq!(tables.steps[2], Tables::default().steps[2]);
        for bad in [&[][..], &[4], &[0x20]] {
            assert_eq!(read_steps(bad, &mut tables), Err(Error::Damaged));
        }
    }

    #[test]
    fn codes_come_with_their_numbers() {
        let mut tables = Tables::default();
        let one = |kind, symbol| [&[kind, 1][..], &[0; 15], &[symbol]].concat();
        let body = [one(0x02, 5), one(0x13, 0x21), vec![0x10, 1]].concat();
        assert_eq!(read_codes(&body, &mut tables), Err(Error::Damaged));
        assert_eq!(tables.averages[2].list(), [(0, 1, 5)]);
        assert_eq!(tables.rest[3].list(), [(0, 1, 0x21)]);
        assert_eq!(tables.rest[0].list(), Tables::default().rest[0].list());
        for bad in [&[][..], &one(0x20, 0), &one(0x04, 0), &[0; 5]] {
            assert_eq!(read_codes(bad, &mut tables), Err(Error::Damaged));
        }
    }

    #[test]
    fn two_fields_have_the_same_size_and_the_same_components() {
        let one = frame(false);
        assert!(one.is_like(&frame(true)));
        assert!(!one.is_like(&Frame {
            width: 8,
            ..one.clone()
        }));
        assert!(!one.is_like(&Frame {
            height: 8,
            ..one.clone()
        }));
        assert!(!one.is_like(&Frame {
            parts: one.parts[..1].to_vec(),
            ..one.clone()
        }));
    }

    #[test]
    fn notes_tell_about_fields_and_colors() {
        assert_eq!(field(b"AVI1\x01"), Some(0));
        assert_eq!(field(b"AVI1\x02\0"), Some(1));
        assert_eq!(
            [&b"AVI1\0"[..], b"AVI1", b"JFIF\0\x01"].map(field),
            [None; 3]
        );
        assert_eq!(is_rgb(b"Adobe\0\x64\0\0\0\0\0"), Some(true));
        assert_eq!(is_rgb(b"Adobe\0\x64\0\0\0\0\x01"), Some(false));
        assert_eq!(
            [&b"Adobe\0\x64"[..], b"Adobe_Photoshop"].map(is_rgb)[0],
            None
        );
    }
}
