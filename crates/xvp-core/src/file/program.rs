//! MPEG program stream, clause 2.5 of ISO/IEC 13818-1, and before it ISO/IEC 11172-1: what
//! discs and older cameras store.
//!
//! The file is a row of packs. Each has a time and then a few packets, and a packet has a
//! piece of one stream, usually two kilobytes of it. Hardly any file has a table of the
//! streams. The number of a stream says whether it is pictures or sound, and the rest shows
//! in what it holds. On a DVD, one number stands for all sound that is not MPEG, and the
//! first byte of a packet says which stream it is.

#[cfg(test)]
mod tests;

use super::avi::frames::Kind as Frames;
use super::multiplex::pes::{self, Reading};
use super::multiplex::pictures::Coding;
use super::multiplex::plain::Samples;
use super::multiplex::signs::Kind as Signs;
use super::multiplex::sound::Kind as Sound;
use super::multiplex::timeline::{SECOND, Timeline};
use super::multiplex::{Form, Found, Piece, SCALE, Stream};
use super::window::{Need, Window};
use super::{Kind, Track};
use crate::order::sort_by_key;
use crate::transmux::{AvcLayout, after_start_code};

/// The longest piece of something else at the start of a file.
const MAX_GARBAGE: usize = 64 * 1024;
/// As much as it takes to know the start of a pack: its own header with everything that can
/// fill it up, and the start of what follows.
const PACK: usize = 14 + 7 + 4;
/// How much to look through at once behind damage, so that it takes one small read.
const SEARCH: usize = 64 * 1024 - PACK;
/// What a video CD has between its packs. More than that is damage.
const BETWEEN: u64 = 1024;
/// More streams than any file has.
const MAX_STREAMS: usize = 64;
/// How long to wait for another stream, once there are pictures and sound. Each has a packet at
/// least twice in a second.
const NEXT: i64 = SECOND / 2;
/// The same if there is only one of the two. A decoder collects pictures long before it shows
/// them, so those of a second or two can come before the first sound.
const OTHER: i64 = 3 * SECOND;

/// A disc that only a key opens has more scrambled packets than one in so many. Fewer are
/// damage.
const LOCKED: u64 = 16;

/// The number for everything that is neither MPEG pictures nor MPEG sound.
const PRIVATE: u8 = 0xbd;
/// The one that newer codecs share.
const EXTENDED: u8 = 0xfd;

/// How long the header of a pack is that begins here.
fn pack(bytes: &[u8]) -> Option<usize> {
    let &[0, 0, 1, 0xba, first, ref rest @ ..] = bytes else {
        return None;
    };
    match first >> 4 {
        // MPEG-1 has no room to fill up.
        2 | 3 => Some(12),
        4..8 => Some(14 + usize::from(rest.get(8)? & 7)),
        _ => None,
    }
}

/// Find the first pack in some bytes, which something else follows that makes sense.
fn find(bytes: &[u8]) -> Option<usize> {
    let mut from = 0;
    loop {
        let start = from + after_start_code(bytes.get(from..)?)? - 3;
        let rest = bytes.get(start..)?;
        let next = pack(rest).and_then(|size| rest.get(size..size + 4));
        if matches!(next, Some([0, 0, 1, 0xb9..=0xff])) {
            return Some(start);
        }
        from = start + 3;
    }
}

/// A stream, and the numbers that its packets have.
#[derive(Clone, Debug)]
struct Entry {
    id: u8,
    part: Option<u8>,
    stream: Stream,
    /// The first time that it states since the last new stream came, and the last one.
    times: Option<(u64, u64)>,
    /// Whether something was missing since its last packet.
    torn: bool,
}

/// Goes through the packets of a file.
#[derive(Clone, Debug)]
pub struct Walk {
    /// Where the next packet begins.
    at: u64,
    /// Whether that is only a guess.
    lost: bool,
    /// See [`hole`](Self::hole).
    hole: Option<u64>,
    entries: Vec<Entry>,
    /// Whether the private stream has nothing but frames of sound.
    bare: bool,
    /// Whether no other stream counts any more.
    settled: bool,
    /// Whether there are pictures that do not say yet how to read them. A recording can begin
    /// long before the next header.
    unknown: bool,
    /// The kinds of streams, if the file says that.
    map: Vec<(u8, u8)>,
    /// How many packets with pictures and sound there were, and how many of them only a key
    /// opens.
    count: u64,
    locked: u64,
}

impl Walk {
    /// Start with the first bytes of a file. None if it is no program stream.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let reach = bytes.len().min(MAX_GARBAGE);
        Some(Self {
            at: find(bytes.get(..reach)?)? as u64,
            lost: false,
            hole: None,
            entries: Vec::new(),
            bare: false,
            settled: false,
            unknown: false,
            map: Vec::new(),
            count: 0,
            locked: 0,
        })
    }

    /// How far it got in the file.
    pub fn at(&self) -> u64 {
        self.at
    }

    /// Where a hole in the file begins, if it is in one. A pack can be longer than any look
    /// for the next one, so only a stretch with nothing but the same byte counts.
    pub fn hole(&self) -> Option<u64> {
        self.hole
    }

    /// The streams that it met. They keep their numbers from [`settle`](Self::settle) on.
    pub fn streams(&self) -> impl Iterator<Item = &Stream> {
        self.entries.iter().map(|entry| &entry.stream)
    }

    /// Whether some of the file is only for those who have a key.
    pub fn is_scrambled(&self) -> bool {
        self.locked * LOCKED > self.count
    }

    /// Go on at another place in the file.
    pub fn jump(&mut self, at: u64) {
        (self.at, self.lost, self.hole) = (at, true, None);
        for entry in &mut self.entries {
            entry.torn = false;
        }
    }

    /// Take the streams so far as all that there are, if there is no other for a while. `hurry`
    /// says not to wait for that.
    pub fn settle(&mut self, hurry: bool) -> bool {
        let readable = self.entries.iter().filter(|it| it.stream.form.is_some());
        let mut kinds = readable.map(|it| it.stream.track.kind);
        let Some(first) = kinds.next() else {
            return false;
        };
        let wait = if kinds.any(|kind| kind != first) {
            NEXT
        } else {
            OTHER
        };
        // The clocks of two streams say nothing about each other.
        let times = self.entries.iter().filter_map(|entry| entry.times);
        let mut passed = times.map(|(first, last)| Timeline::distance(first, last));
        let long = passed.any(|passed| passed >= wait) && !self.unknown;
        if !(long || hurry) {
            return false;
        }
        self.settled = true;
        sort_by_key(&mut self.entries, |entry| {
            let kind = match entry.stream.track.kind {
                Kind::Video => 0,
                Kind::Audio => 1,
                Kind::Text | Kind::Other => 2,
            };
            let part = entry.part.map_or(0, |part| u64::from(part) + 1);
            kind << 32 | u64::from(entry.id) << 16 | part
        });
        true
    }

    /// Look at the next packet.
    pub fn next<'a>(&mut self, window: &'a Window) -> Result<Found<'a>, Need> {
        let bytes = window.view(self.at, PACK)?;
        if bytes.len() < 4 {
            return Ok(Found::End);
        }
        let size = match *bytes {
            _ if self.lost => None,
            [0, 0, 1, 0xba, ..] => pack(bytes),
            [0, 0, 1, 0xbb..=0xff, high, low, ..] => {
                let size = usize::from(u16::from_be_bytes([high, low]));
                (size > 0).then_some(6 + size)
            }
            _ => None,
        };
        let Some(size) = size else {
            return self.search(window);
        };
        let bytes = window.view(self.at, size)?;
        let at = self.at;
        self.at += size as u64;
        Ok(match bytes.get(3) {
            Some(0xbc) => {
                self.read_map(bytes);
                Found::Nothing
            }
            Some(&id @ (PRIVATE | 0xc0..=0xef | EXTENDED)) => self
                .packet(id, bytes, at)
                .map_or(Found::Nothing, Found::Piece),
            _ => Found::Nothing,
        })
    }

    // Find the next pack.
    fn search<'a>(&mut self, window: &'a Window) -> Result<Found<'a>, Need> {
        let bytes = window.view(self.at, SEARCH + PACK)?;
        let start = find(bytes);
        let skipped = start.unwrap_or(SEARCH) as u64;
        let first = bytes.first();
        let hollow = start.is_none() && bytes.iter().all(|byte| Some(byte) == first);
        let hole = self.hole.unwrap_or(self.at);
        self.hole = hollow.then_some(hole);
        self.at += skipped;
        self.lost = start.is_none();
        if skipped > BETWEEN {
            for entry in &mut self.entries {
                entry.torn = true;
            }
        }
        Ok(if start.is_none() && bytes.len() < SEARCH + PACK {
            Found::End
        } else {
            Found::Nothing
        })
    }

    // Clause 2.5.4 of ISO/IEC 13818-1.
    fn read_map(&mut self, bytes: &[u8]) {
        let size = |high: u8, low: u8| usize::from(u16::from_be_bytes([high, low]));
        let mut read = || {
            let &[high, low] = bytes.get(8..10)?.first_chunk()?;
            let rest = bytes.get(10 + size(high, low)..)?;
            let (&[high, low], rest) = rest.split_first_chunk()?;
            let mut rest = rest.get(..size(high, low))?;
            self.map.clear();
            while let Some((&[kind, id, high, low], tail)) = rest.split_first_chunk() {
                self.map.push((id, kind));
                rest = tail.get(size(high, low)..)?;
            }
            Some(())
        };
        let _ = read();
    }

    fn packet<'a>(&mut self, id: u8, bytes: &'a [u8], at: u64) -> Option<Piece<'a>> {
        let Reading::Whole(head) = pes::read(bytes, true) else {
            return None;
        };
        self.count += 1;
        if head.scrambled {
            self.locked += 1;
            let own = self.entries.iter_mut().filter(|entry| entry.id == id);
            own.for_each(|entry| entry.torn = true);
            return None;
        }
        let data = bytes.get(head.size..)?;
        // Recorders for broadcasts leave out what a DVD has in front of the sound. Then what
        // came before is a frame without its start.
        if id == PRIVATE && !self.settled && !self.bare && data.starts_with(&[0x0b, 0x77]) {
            self.bare = true;
            self.entries.retain(|entry| entry.id != PRIVATE);
        }
        let (part, skip) = match (id, data) {
            (PRIVATE, _) if self.bare => (Some(0x80), 0),
            (PRIVATE, &[part, ..]) => {
                let skip = match part {
                    // How many frames begin in the packet, and where the first one does.
                    0x80..=0x9f | 0xc0..=0xcf => 4,
                    0xa0..=0xaf => Samples::FRONT,
                    _ => 1,
                };
                (Some(part), skip)
            }
            (EXTENDED, _) => (head.part, 0),
            _ => (None, 0),
        };
        let (front, mut data) = data.split_at_checked(skip)?;
        let start = bytes.len() - data.len();
        let known = |entry: &Entry| (entry.id, entry.part) == (id, part);
        let stream = match self.entries.iter().position(known) {
            Some(stream) => stream,
            None if self.settled || self.entries.len() >= MAX_STREAMS => return None,
            None => {
                let stream = self.stream(id, part, front, data);
                if let 0xe0..=0xef = id {
                    self.unknown = stream.is_none();
                }
                let stream = stream?;
                for entry in &mut self.entries {
                    entry.times = None;
                }
                self.entries.push(Entry {
                    id,
                    part,
                    stream,
                    times: None,
                    torn: false,
                });
                self.entries.len() - 1
            }
        };
        let entry = self.entries.get_mut(stream)?;
        let mut stamp = head.stamp;
        if let Some(raw) = stamp.decode.or(stamp.present) {
            entry.times = Some((entry.times.map_or(raw, |(first, _)| first), raw));
        }
        if let Some(Form::Sound(Sound::Dvd(samples))) = entry.stream.form {
            if Samples::read(front) != Some(samples) {
                return None;
            }
            data = samples.whole(data);
            let early = samples.early(front).cast_signed();
            let present = stamp.present.map(u64::cast_signed);
            stamp.present =
                present.map(|time| (time - early).rem_euclid(Timeline::LAP).cast_unsigned());
        }
        Some(Piece {
            stream,
            at: at + start as u64,
            data,
            stamp: Some(stamp),
            rest: Some(data.len()),
            packet: None,
            run: None,
            torn: std::mem::take(&mut entry.torn),
        })
    }

    // What a stream holds. None if its first packets do not show that.
    fn stream(&self, id: u8, part: Option<u8>, front: &[u8], data: &[u8]) -> Option<Stream> {
        use Kind::{Audio, Text, Video};
        let sound = |frames| Some(Form::Sound(Sound::Usual(frames)));
        let stated = self.map.iter().find(|(known, _)| *known == id);
        let stated = stated.map(|&(_, kind)| kind);
        let (kind, codec, form) = match (id, part) {
            (0xe0..=0xef, _) => {
                let coding = coding(stated, data)?;
                let codec = match coding {
                    Coding::Avc => "h264",
                    Coding::Hevc => "hevc",
                    Coding::Mpeg => "mpeg2video",
                };
                (Video, codec, Some(Form::Pictures(coding)))
            }
            (0xc0..=0xdf, _) => {
                let kinds = [
                    ("mp2", Sound::Usual(Frames::Mpeg)),
                    ("aac", Sound::Usual(Frames::Aac)),
                    ("aac", Sound::Latm),
                ];
                let (codec, kind) = kinds.into_iter().find(|(_, kind)| kind.fits(data))?;
                (Audio, codec, Some(Form::Sound(kind)))
            }
            (PRIVATE, Some(0x20..=0x3f)) => (Text, "dvd_subtitle", Some(Form::Signs(Signs::Dvd))),
            (PRIVATE, Some(0x80..=0x87 | 0xc0..=0xcf)) => (Audio, "ac3", sound(Frames::Dolby)),
            (PRIVATE, Some(0x88..=0x8f)) => (Audio, "dts", Some(Form::Sound(Sound::Dts))),
            (PRIVATE, Some(0xa0..=0xaf)) => match Samples::read(front) {
                Some(samples) => (Audio, "pcm_s16be", Some(Form::Sound(Sound::Dvd(samples)))),
                None => (Audio, "pcm_dvd", None),
            },
            (PRIVATE, Some(0xb0..=0xbf)) => (Audio, "truehd", None),
            (EXTENDED, Some(0x55..=0x5f)) => (Video, "vc1", None),
            _ => return None,
        };
        let mut track = Track::new(kind, SCALE);
        track.codec = codec;
        Some(Stream { track, form })
    }
}

// How the pictures of a stream are coded, by the table of the file or by the first header
// among them.
fn coding(stated: Option<u8>, data: &[u8]) -> Option<Coding> {
    match stated {
        Some(0x1b) => return Some(Coding::Avc),
        Some(0x24) => return Some(Coding::Hevc),
        _ => {}
    }
    let mut rest = data;
    while let Some(start) = after_start_code(rest) {
        rest = rest.get(start..)?;
        match *rest {
            [0xb3, ..] => return Some(Coding::Mpeg),
            [0x40 | 0x42, 1, ..] => return Some(Coding::Hevc),
            // A slice of MPEG-2 can have the same number, but not such a header behind it.
            [
                first,
                66 | 77 | 88 | 100 | 110 | 122 | 244,
                flags,
                9..=62,
                ..,
            ] if first & 0x9f == 7 && flags & 3 == 0 && AvcLayout::of(rest).is_some() => {
                return Some(Coding::Avc);
            }
            _ => {}
        }
    }
    None
}
