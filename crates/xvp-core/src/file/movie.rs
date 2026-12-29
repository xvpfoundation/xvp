//! Ordinary MP4 and QuickTime files.
//!
//! A few small reads find the movie header, which says where every sample lies.
//! Its tables stay in the form the file stores them in, so a two-hour film costs
//! the size of its header and nothing per sample.
//!
//! A fragmented file lists its samples in many places. A short one is read as if they were
//! in its header, see `fragments`, and a long one from place to place, see `pieces`.
//!
//! This covers complete files with common codecs and a plain timeline. It declines
//! edits that cut and join, and encrypted tracks.

mod fragments;
pub(super) mod pieces;
mod tables;
mod tags;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_equipped;
#[cfg(test)]
pub(crate) mod tests_fragments;
mod track;

use super::{
    About, Chapter, File, Format, Host, Kind, Part, Sample, Track, window::READ as WINDOW,
};
use crate::order::{rank, sort_by_key};
use fragments::Fragments;
pub(crate) use fragments::{Run, Share, Usual, decode_time};
use std::iter;
use std::ops::Range;
pub(super) use tables::Cursor;
use tags::Labels;
use track::Strip;
pub(crate) use track::{Streamed, clock, original};

/// Upper bound for one movie header. A two-hour film needs about 6 MiB.
pub const MAX_HEADER: usize = 32 * 1024 * 1024;

/// How many reads to spend on the fragments if they do not tell their times. That is one for
/// each unless they are small. Each can take a request to a server, and the first picture
/// waits for all.
const FRAGMENTS: u64 = 64;
/// The same if the only alternative is not to play the file.
const PATIENT: u64 = 256;
/// The same for a file on this device: three hours in fragments of two seconds.
const NEARBY: u64 = 6000;
/// The list of samples in a fragment is this long at most, or it takes a second read.
const LIST: usize = 4096;

/// The most that a box has in front of its contents.
const HEAD: usize = 16;

/// Whether a file starts like a movie, and enough of it is here to look at its first box.
pub(super) fn is(bytes: &[u8]) -> bool {
    let name = bytes.get(4..8).filter(|_| bytes.len() >= HEAD);
    matches!(name, Some(b"ftyp" | b"moov" | b"mdat" | b"wide"))
}

/// When the media precedes the index, a range reader can ask for the next
/// box while the file reader starts. Never search inside the media.
pub fn after_media(mut prefix: &[u8], size: u64) -> Option<u64> {
    let mut at = 0;
    for _ in 0..8 {
        let (name, _, length) = extent(prefix, size - at)?;
        at += length;
        match name {
            b"mdat" => return (size - at >= 8).then_some(at),
            b"ftyp" | b"wide" | b"free" | b"skip" => {
                prefix = prefix.get(usize::try_from(length).ok()?..)?;
            }
            _ => return None,
        }
    }
    None
}

/// What the search needs next.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Supply these bytes, which lie within the file.
    Read {
        /// Absolute position.
        offset: u64,
        /// Number of bytes.
        count: usize,
    },
    /// The complete contents of the movie header, and where they lie.
    Header {
        /// All of them.
        bytes: Vec<u8>,
        /// Absolute position.
        offset: u64,
    },
    /// The same for a file with so many fragments that nobody should wait for all of them.
    Pieces {
        /// The contents of the movie header.
        header: Vec<u8>,
        /// Absolute position.
        offset: u64,
        /// What was read behind it.
        here: Vec<u8>,
    },
    /// Not a file this module reads.
    Declined,
}

/// Search for the movie header of one file.
pub(super) struct Scan {
    size: u64,
    at: u64,
    boxes: u32,
    named: bool,
    header: Vec<u8>,
    missing: usize,
    /// Length of the name and size in front of what is being collected.
    start: u64,
    fragmented: Option<Fragmented>,
    /// How many reads it may still spend on the fragments.
    left: u64,
    /// Whether to read them all, however many there are.
    lists: bool,
}

/// A movie header whose samples are still to be found.
struct Fragmented {
    header: Vec<u8>,
    offset: u64,
    fragments: Fragments,
    /// Length of all lists that were read.
    read: usize,
    /// How many fragments that were, and where the first one begins.
    visited: u64,
    first: u64,
}

impl Fragmented {
    /// How far one fragment is from the next, once that is known.
    fn usual(&self, start: u64) -> Option<u64> {
        (start - self.first).checked_div(self.visited)
    }

    /// Whether so many reads seem to be enough for the rest of the file. Asking for all
    /// of it only to find out would delay whoever reads it then.
    fn leaves(&self, left: u64, start: u64, size: u64) -> bool {
        let step = self.usual(start).map(|usual| usual.max(WINDOW as u64));
        // They get longer where more happens in the picture.
        step.is_none_or(|step| (2 * step).saturating_mul(left) >= size - start)
    }
}

impl Scan {
    /// Start with the length of the file in bytes.
    pub fn new(size: u64) -> Self {
        Self {
            size,
            at: 0,
            boxes: 0,
            named: false,
            header: Vec::new(),
            missing: 0,
            start: 0,
            fragmented: None,
            left: FRAGMENTS,
            lists: false,
        }
    }

    /// See [`Opening::nearby`](super::Opening::nearby).
    pub fn nearby(&mut self) {
        self.left = NEARBY;
    }

    /// See [`Opening::alone`](super::Opening::alone).
    pub fn alone(&mut self) {
        self.left = self.left.max(PATIENT);
    }

    /// The fragments do not tell when they begin. Only all of them together do.
    pub fn list_all(&mut self) {
        self.lists = true;
    }

    /// See [`Opening::enough`](super::Opening::enough). The search for fragments counts its
    /// reads, so it wants all of each.
    pub fn enough(&self, bytes: &[u8]) -> bool {
        let least = if self.missing > 0 { 1 } else { HEAD };
        self.fragmented.is_none() && bytes.len() >= least
    }

    /// See [`Opening::ahead`](super::Opening::ahead).
    pub fn ahead(&self) -> u64 {
        self.missing as u64
    }

    /// The first request, which every format shares.
    #[cfg(test)]
    fn start(&self) -> Step {
        self.read(WINDOW)
    }

    // The header is here, and the rest is too long for one read.
    fn hand_over(&mut self, here: &[u8]) -> Option<Step> {
        let is_long = !self.lists && self.size - self.at > WINDOW as u64;
        let found = self
            .fragmented
            .take_if(|found| is_long && found.visited == 0)?;
        Some(Step::Pieces {
            header: found.header,
            offset: found.offset,
            here: here.to_vec(),
        })
    }

    // Look at the box that begins here.
    fn look(&mut self) -> Step {
        let Some(found) = &self.fragmented else {
            return self.read(WINDOW);
        };
        // One read finds several small ones.
        let small = found
            .usual(self.at)
            .is_some_and(|usual| usual < WINDOW as u64);
        match self.read(if small { WINDOW } else { LIST }) {
            Step::Declined => self.finish(),
            _ if self.left == 0 => Step::Declined,
            step => {
                self.left -= 1;
                step
            }
        }
    }

    // Every fragment is here.
    fn finish(&mut self) -> Step {
        let Some(found) = self.fragmented.take() else {
            return Step::Declined;
        };
        let mut bytes = found.header;
        found.fragments.write(&mut bytes);
        Step::Header {
            bytes,
            offset: found.offset,
        }
    }

    fn read(&self, count: usize) -> Step {
        match self.size.checked_sub(self.at) {
            Some(rest) if rest >= 8 => Step::Read {
                offset: self.at,
                count: usize::try_from(rest).unwrap_or(count).min(count),
            },
            _ => Step::Declined,
        }
    }

    /// Continue with the bytes that the last step asked for.
    pub fn provide(&mut self, mut data: &[u8]) -> Step {
        if self.missing > 0 {
            let step = self.collect(data).or_else(|| self.hand_over(&[]));
            return step.unwrap_or_else(|| self.look());
        }
        loop {
            // Every window starts at a box and holds its complete header, so a
            // second read could not make sense of this one either.
            let Some((name, start, length)) = extent(data, self.size - self.at) else {
                // A recording that was cut off ends in the middle of a fragment.
                let malformed = word(data, 0).is_none_or(|length| (2..8).contains(&length));
                return match data.get(4..8) {
                    Some(b"moof" | b"mdat") if !malformed => self.finish(),
                    _ => Step::Declined,
                };
            };
            self.boxes += 1;
            if self.boxes > 64 && self.fragmented.is_none() {
                return Step::Declined;
            }
            match (name, &mut self.fragmented) {
                (b"moov", None) | (b"moof", Some(_)) => {
                    let body = length - start as u64;
                    if body > MAX_HEADER as u64 {
                        return Step::Declined;
                    }
                    self.missing = body as usize;
                    self.start = start as u64;
                    self.at += self.start;
                    if self.header.try_reserve_exact(self.missing).is_err() {
                        return Step::Declined;
                    }
                    let ready = data.len().min(start + self.missing);
                    if let Some(step) = self.collect(&data[start..ready]) {
                        return step;
                    }
                    // What comes next can be here already.
                    data = &data[ready..];
                    if let Some(step) = self.hand_over(data) {
                        return step;
                    }
                    if data.len() < 16 {
                        return self.look();
                    }
                    continue;
                }
                (b"ftyp" | b"mdat" | b"free" | b"skip" | b"wide" | b"pnot" | b"uuid", _) => {
                    self.named = true;
                }
                // A second header changes the tracks.
                (b"moov", Some(_)) => return Step::Declined,
                (_, Some(_)) => {}
                // Fragments without a header are of no use. Any other name in
                // front means that this is a different kind of file.
                _ if !self.named || name.starts_with(b"moo") || name == b"sidx" => {
                    return Step::Declined;
                }
                _ => {}
            }
            self.at += length;
            match usize::try_from(length).ok().and_then(|n| data.get(n..)) {
                Some(rest) if rest.len() >= 16 => data = rest,
                _ => return self.look(),
            }
        }
    }

    // Take the next part of the movie header or of a fragment. None once the search
    // goes on behind it.
    fn collect(&mut self, part: &[u8]) -> Option<Step> {
        if part.len() > self.missing {
            return Some(Step::Declined);
        }
        self.header.extend_from_slice(part);
        self.missing -= part.len();
        self.at += part.len() as u64;
        if self.missing == 0 {
            let bytes = std::mem::take(&mut self.header);
            let offset = self.at - bytes.len() as u64;
            let Some(found) = &mut self.fragmented else {
                let Some(fragments) = Fragments::new(&bytes, self.size) else {
                    return Some(Step::Header { bytes, offset });
                };
                self.fragmented = Some(Fragmented {
                    read: bytes.len(),
                    header: bytes,
                    offset,
                    fragments,
                    visited: 0,
                    first: 0,
                });
                return None;
            };
            found.read += bytes.len();
            let start = offset - self.start;
            if found.visited == 0 {
                found.first = start;
            }
            if !found.leaves(self.left, start, self.size)
                || found.read > MAX_HEADER
                || found.fragments.add(&bytes, start).is_none()
            {
                return Some(Step::Declined);
            }
            found.visited += 1;
            return None;
        }
        Some(Step::Read {
            offset: self.at,
            count: self.missing.min(WINDOW),
        })
    }
}

// Name, header length and total length of the box in front. `rest` is what
// the file still holds from here.
fn extent(data: &[u8], rest: u64) -> Option<(&[u8; 4], usize, u64)> {
    let name = data.get(4..8)?.first_chunk()?;
    let (start, length) = match u32::from_be_bytes(*data.first_chunk()?) {
        0 => (8, rest),
        1 => (16, u64::from_be_bytes(*data.get(8..)?.first_chunk()?)),
        n => (8, n.into()),
    };
    (length >= start as u64 && length <= rest).then_some((name, start, length))
}

/// A movie. Its tracks are in the order of the file.
pub(super) struct Movie {
    header: Vec<u8>,
    size: u64,
    strips: Vec<Strip>,
}

impl Movie {
    /// Index the contents of a `moov` box that lies at `offset` in a file of `size`
    /// bytes. None declines the file. A `host` that is alone gets what is readable.
    pub fn open(header: Vec<u8>, offset: u64, size: u64, host: Host) -> Option<File> {
        Self::open_until(header, offset, size, host, 0.)
    }

    // The same for a film that ends at this second or later. The header of one with fragments
    // only has the first samples.
    fn open_until(header: Vec<u8>, offset: u64, size: u64, host: Host, least: f64) -> Option<File> {
        let Host {
            alone, equipped, ..
        } = host;
        let mut scale = 0;
        let mut strips: Vec<Strip> = Vec::new();
        let mut chapters = Vec::new();
        let mut labels = Labels::default();
        // Only the search for fragments puts tables here.
        let mut listed = Boxes(&header)
            .filter(|(name, _)| *name == b"stbl")
            .map(|(_, body)| body)
            .peekable();
        let fragmented = listed.peek().is_some();
        let film = |strip: &Strip| strip.known && strip.about.kind == Kind::Video;
        let mut hidden = false;
        for (name, body) in Boxes(&header) {
            match name {
                b"mvhd" => scale = track::clock(body)?.0,
                b"trak" => {
                    if scale == 0 || strips.len() == 64 {
                        return None;
                    }
                    let at = |part: &[u8]| place(&header, part);
                    let strip = Strip::read(body, scale, listed.next(), equipped, at)
                        .or_else(|| Strip::unknown(body).filter(|_| alone));
                    let mut strip = strip?;
                    // The first pictures are the ones that play. Small ones in front of
                    // the film would keep it from doing so.
                    if !strip.known && strip.about.kind == Kind::Video && !strips.iter().any(film) {
                        strip.about = Track::new(Kind::Other, strip.about.scale);
                        hidden = true;
                    }
                    strips.push(strip);
                }
                // Fragments and samples outside of them, compressed or protected.
                b"mvex" if !fragmented => return None,
                b"cmov" | b"pssh" => return None,
                b"udta" => {
                    if let Some(list) = child(body, b"chpl") {
                        chapters = named(list)?;
                    }
                    labels.read(body, &header);
                }
                _ => {}
            }
        }
        for (name, body) in Boxes(&header) {
            let meta = match name {
                b"meta" => Some(body),
                b"udta" => child(body, b"meta"),
                _ => None,
            };
            labels.read_long(meta.unwrap_or_default());
        }
        // To hear a film without seeing it is not what anybody wants.
        if !Boxes(&header).complete() || (hidden && !strips.iter().any(film)) {
            return None;
        }
        // Beside a film, single pictures are its cover or those of its chapters.
        let single = |strip: &Strip| strip.known && strip.about.codec == "mjpeg";
        if strips.iter().any(|strip| film(strip) && !single(strip)) {
            for strip in strips.iter_mut().filter(|strip| single(strip)) {
                strip.about = Track::new(Kind::Other, strip.about.scale);
            }
        }
        // A text track can name the chapters as well. Its samples lie all over
        // the file, so rely on the list in the header, or do without.
        for i in 0..strips.len() {
            let id = strips[i].chapters;
            let Some(names) = strips.iter_mut().find(|strip| id > 0 && strip.id == id) else {
                continue;
            };
            let listed = !chapters.is_empty() || alone;
            if !listed || !matches!(names.about.kind, Kind::Text | Kind::Other) {
                return None;
            }
            names.about.kind = Kind::Other;
        }
        let mut movie = Self {
            header,
            size,
            strips,
        };
        let (start, end) = movie.span()?;
        let end = end.max(least);
        for i in 0..chapters.len() {
            let next = chapters.get(i + 1).map_or(end, |next: &Chapter| next.start);
            chapters[i].end = next;
        }
        chapters.retain(|chapter| chapter.end > chapter.start);
        let Labels { tags, cover } = labels;
        let about = About {
            tracks: movie
                .strips
                .iter()
                .map(|strip| strip.about.clone())
                .collect(),
            chapters,
            tags,
            cover: (!cover.is_empty()).then(|| Part {
                offset: offset + cover.start as u64,
                size: cover.len(),
            }),
            picture: None,
            fonts: Vec::new(),
            duration: end - start,
            origin: start,
        };
        Some(File {
            about,
            format: Format::Movie(movie),
        })
    }

    // The presentation spans every sound and picture track, in seconds. Text can
    // begin slightly earlier and then counts as well.
    fn span(&mut self) -> Option<(f64, f64)> {
        let (mut start, mut text, mut end) = (f64::INFINITY, f64::INFINITY, 0_f64);
        for strip in &mut self.strips {
            let kind = strip.about.kind;
            let sound = matches!(kind, Kind::Video | Kind::Audio);
            if kind == Kind::Other || strip.tables.count == 0 {
                // An empty sound or picture track has nothing to play.
                if sound && strip.known {
                    return None;
                }
                continue;
            }
            // A file cut short plays as far as it goes, which takes care.
            if !strip.tables.within(&self.header, self.size) {
                return None;
            }
            let (first, last) = strip.span(&self.header)?;
            strip.end = last;
            let (first, last) = (strip.about.seconds(first), strip.about.seconds(last));
            if sound {
                start = start.min(first);
                end = end.max(last);
            } else {
                text = text.min(first);
            }
        }
        if start > text && start - text < 1. {
            start = text;
        }
        (start.is_finite() && end > start).then_some((start, end))
    }

    /// See [`File::seek`].
    pub fn cursor(&self, track: &Track, index: usize, seconds: f64) -> Option<Cursor> {
        let strip = self.strips.get(index)?;
        let seek = || Cursor::seek(strip, &self.header, seconds);
        (track.kind != Kind::Other && strip.tables.count > 0).then(seek)
    }

    pub fn seek_picture(&self, index: usize, cursor: Cursor, seconds: f64) -> Option<i64> {
        let strip = self.strips.get(index)?;
        cursor.seek_picture(strip, &self.header, seconds)
    }

    /// See [`File::end`](super::File::end).
    pub fn end(&self, about: &About) -> Option<u64> {
        let tracks = about.tracks.iter().enumerate();
        let plays = tracks.filter(|(_, track)| matches!(track.kind, Kind::Video | Kind::Audio));
        let samples = plays.flat_map(|(index, track)| {
            let mut cursor = self.cursor(track, index, about.origin + about.duration);
            iter::from_fn(move || self.next(index, cursor.as_mut()?))
        });
        samples
            .map(|sample| sample.offset + u64::from(sample.size))
            .max()
    }

    /// The next sample in decoding order. None at the end of the track.
    pub fn next(&self, index: usize, cursor: &mut Cursor) -> Option<Sample> {
        cursor
            .next(self.strips.get(index)?, &self.header)
            .filter(|sample| sample.offset + u64::from(sample.size) <= self.size)
    }
}

// The list of chapters that Nero introduced. The caller finds their ends.
fn named(list: &[u8]) -> Option<Vec<Chapter>> {
    let mut rest = list.get(if *list.first()? == 0 { 4 } else { 8 }..)?;
    let count = rest.split_off_first()?;
    let mut chapters = Vec::with_capacity((*count).into());
    for _ in 0..*count {
        let start = u64::from_be_bytes(*rest.split_off(..8)?.first_chunk()?);
        let length = usize::from(*rest.split_off_first()?);
        chapters.push(Chapter {
            start: start as f64 / 1e7,
            end: 0.,
            title: String::from_utf8_lossy(rest.split_off(..length)?).into_owned(),
        });
    }
    sort_by_key(&mut chapters, |chapter| rank(chapter.start));
    Some(chapters)
}

// Where a part of the header lies in it. A table that the file leaves out is
// empty and lies nowhere.
pub(crate) fn place(header: &[u8], part: &[u8]) -> Range<usize> {
    let at = part.as_ptr().addr().wrapping_sub(header.as_ptr().addr());
    match at.checked_add(part.len()) {
        Some(end) if !part.is_empty() && end <= header.len() => at..end,
        _ => 0..0,
    }
}

/// Walk sibling boxes. Stops at the first malformed one.
pub(crate) struct Boxes<'a>(pub &'a [u8]);

impl Boxes<'_> {
    /// Whether the walk covers everything but a short terminator.
    pub(crate) fn complete(mut self) -> bool {
        while self.next().is_some() {}
        self.0.len() < 8
    }
}

impl<'a> Iterator for Boxes<'a> {
    type Item = (&'a [u8; 4], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let (name, start, length) = extent(self.0, self.0.len() as u64)?;
        let (this, rest) = self.0.split_at_checked(length as usize)?;
        self.0 = rest;
        Some((name, &this[start..]))
    }
}

pub(crate) fn child<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    Boxes(data).find(|(n, _)| *n == name).map(|(_, body)| body)
}

pub(crate) fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

pub(crate) fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}
