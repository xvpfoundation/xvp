//! ID3, which stands in front of the sound or in a part of its own: versions 2.2, 2.3 and 2.4.
//!
//! Such a tag is a row of entries, each with a name and a length. A cover can make it very
//! large. So this looks at one entry after the other, and at no more of a picture than where
//! it begins.

use super::Chapter;
use super::labels::{Labels, plain, until_zero};
use super::window::{Need, Window};
use crate::transmux::id3_size;
use std::borrow::Cow;

/// As much as it takes to know a tag, and how much of its head there is.
pub const HEAD: usize = 14;
/// As much of a text as counts, in the widest letters.
const MAX_TEXT: usize = 8 * 1024;
/// As much as can stand in front of a picture, which is its type and its name.
const MAX_NAME: usize = 1024;
const MAX_CHAPTERS: usize = 1000;
/// More entries than any tag has.
const MAX_ENTRIES: usize = 2 * MAX_CHAPTERS;
/// How much to read of a tag that has to be put together first.
const MAX_SPLIT: usize = 64 * 1024;

/// The first text of an entry. Its first byte tells how it is written.
fn text(data: &[u8]) -> Option<Cow<'_, str>> {
    let (little, data) = match data.split_first()? {
        (0, data) => return Some(plain(until_zero(data))),
        (3, data) => return Some(String::from_utf8_lossy(until_zero(data))),
        (1, [0xfe, 0xff, data @ ..]) | (2, data) => (false, data),
        (1, [0xff, 0xfe, data @ ..] | data) => (true, data),
        _ => return None,
    };
    let units = data.as_chunks().0.iter().map(|&unit| match little {
        true => u16::from_le_bytes(unit),
        false => u16::from_be_bytes(unit),
    });
    let letters = char::decode_utf16(units.take_while(|&unit| unit != 0));
    let letters = letters.map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER));
    Some(letters.collect())
}

/// A genre without its number in an old list, which can stand in front of it or alone.
fn genre(text: &str) -> &str {
    let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let listed = text.strip_prefix('(').and_then(|rest| rest.split_once(')'));
    let name = listed.filter(|(number, _)| is_number(number));
    let name = name.map_or(text, |(_, name)| name);
    if is_number(name) { "" } else { name }
}

/// A number of four bytes with seven bits in each.
fn seven(bytes: [u8; 4]) -> Option<u32> {
    let sum = |sum, &byte| sum << 7 | u32::from(byte);
    let fits = bytes.iter().all(|byte| byte & 0x80 == 0);
    fits.then(|| bytes.iter().fold(0, sum))
}

/// Bytes without the zero behind each 255 that keeps players from taking them for sound.
fn joined(data: &[u8]) -> Vec<u8> {
    let mut before = 0;
    let kept = data.iter().filter(|&&byte| {
        let before = std::mem::replace(&mut before, byte);
        byte != 0 || before != 255
    });
    kept.copied().collect()
}

/// What an entry is good for.
enum Use {
    Text(&'static str),
    Picture,
    Chapter,
}

impl Use {
    /// By the names since version 2.3, and those before that.
    fn new(name: &[u8]) -> Option<Self> {
        Some(Self::Text(match name {
            b"TIT2" | b"TT2" => "title",
            b"TPE1" | b"TP1" => "artist",
            b"TALB" | b"TAL" => "album",
            b"TPE2" | b"TP2" => "album_artist",
            b"TCOM" | b"TCM" => "composer",
            b"TCON" | b"TCO" => "genre",
            b"TDRC" | b"TYER" | b"TYE" => "date",
            b"TRCK" | b"TRK" => "track",
            b"TPOS" | b"TPA" => "disc",
            b"TCOP" | b"TCR" => "copyright",
            b"APIC" | b"PIC" => return Some(Self::Picture),
            b"CHAP" => return Some(Self::Chapter),
            _ => return None,
        }))
    }

    /// How much of it to look at.
    fn most(&self) -> usize {
        match self {
            Self::Picture => MAX_NAME,
            Self::Text(_) | Self::Chapter => MAX_TEXT,
        }
    }
}

/// The head of an entry.
struct Entry<'a> {
    name: &'a [u8],
    /// How long the head is, and what follows on it.
    head: usize,
    size: u32,
    /// How much of that only helps to read the rest.
    skip: usize,
    /// Whether nobody here can read it, because it is packed or locked.
    closed: bool,
    /// Whether a zero stands behind each 255.
    split: bool,
}

/// Whether an entry can have this name.
fn is_name(name: &[u8]) -> bool {
    let fits = |byte: &u8| byte.is_ascii_uppercase() || byte.is_ascii_digit();
    !name.is_empty() && name.iter().all(fits)
}

impl<'a> Entry<'a> {
    fn read(version: u8, data: &'a [u8]) -> Option<Self> {
        let length = if version == 2 { 3 } else { 4 };
        let name = data.get(..length).filter(|name| is_name(name))?;
        if version == 2 {
            let &[_, _, _, a, b, c] = data.first_chunk()?;
            return Some(Self {
                name,
                head: 6,
                size: u32::from_be_bytes([0, a, b, c]),
                skip: 0,
                closed: false,
                split: false,
            });
        }
        let &[_, _, _, _, a, b, c, d, _, flags] = data.first_chunk()?;
        let size = u32::from_be_bytes([a, b, c, d]);
        // Some programs count as the version before did. Then nothing follows where the
        // number should lead.
        let leads = |size: u32| {
            let next = data.get(10_usize.saturating_add(size as usize)..);
            let next = next.and_then(|next| next.get(..4));
            next.is_none_or(|next| next.starts_with(&[0]) || is_name(next))
        };
        let size = match seven([a, b, c, d]) {
            Some(seven) if version > 3 && (leads(seven) || !leads(size)) => seven,
            _ => size,
        };
        // Its group and its real length can come first.
        let has = |bit| flags & bit != 0;
        let (closed, group, length, split) = match version {
            3 => (has(0xc0), has(0x20), false, false),
            _ => (has(0x0c), has(0x40), has(1), has(2)),
        };
        Some(Self {
            name,
            head: 10,
            size,
            skip: usize::from(group) + if length { 4 } else { 0 },
            closed,
            split,
        })
    }
}

/// Where a picture begins in its entry, and whether it shows the front.
fn picture(version: u8, data: &[u8]) -> Option<(usize, bool)> {
    let (&coding, rest) = data.split_first()?;
    // Its type has three letters in the oldest version, and ends with a zero later.
    let kind = match version {
        2 => 4,
        _ => 2 + until_zero(rest).len(),
    };
    let front = *data.get(kind)? == 3;
    let name = data.get(kind + 1..)?;
    let name = if matches!(coding, 1 | 2) {
        let mut units = name.as_chunks::<2>().0.iter();
        2 * units.position(|unit| *unit == [0, 0])? + 2
    } else {
        until_zero(name).len() + 1
    };
    Some((kind + 1 + name, front))
}

/// A chapter, which has entries of its own. Its end is where the next one begins.
fn chapter(version: u8, data: &[u8]) -> Option<Chapter> {
    let rest = data.get(until_zero(data).len() + 1..)?;
    // Where it begins and ends, in milliseconds and in bytes.
    let (places, mut rest) = rest.split_first_chunk::<16>()?;
    let start = f64::from(u32::from_be_bytes(*places.first_chunk()?)) / 1000.;
    let mut title = String::new();
    while let Some(entry) = Entry::read(version, rest) {
        let body = rest.get(entry.head..).unwrap_or_default();
        // The rest can be a picture, and not all of it is here.
        let Some((body, next)) = body.split_at_checked(entry.size as usize) else {
            break;
        };
        if entry.name == b"TIT2" {
            title = text(body).unwrap_or_default().into_owned();
            break;
        }
        rest = next;
    }
    let end = start;
    Some(Chapter { start, end, title })
}

/// A tag on the way through its entries.
#[derive(Clone, Copy, Debug)]
pub struct Id3 {
    version: u8,
    /// Whether a zero stands behind each 255.
    split: bool,
    /// Where the next entry begins.
    pub at: u64,
    /// Where the tag ends, with everything that belongs to it.
    pub end: u64,
    /// How many more entries to look at.
    left: usize,
}

impl Id3 {
    /// The tag with this head, which lies at a place in the file.
    pub fn new(data: &[u8], at: u64) -> Option<Self> {
        let size = id3_size(data)? as u64;
        let &[_, _, _, version, _, flags] = data.first_chunk()?;
        let more = data.get(10..14).and_then(<[u8]>::first_chunk);
        let more = more.copied().unwrap_or_default();
        // There can be more head behind the head.
        let skip = match version {
            _ if flags & 0x40 == 0 => 10,
            3 => 14 + u64::from(u32::from_be_bytes(more)),
            4 => 10 + u64::from(seven(more).unwrap_or_default()),
            // The whole tag is packed, in a way that nobody ever wrote down.
            _ => size,
        };
        Some(Self {
            version,
            split: flags & 0x80 != 0,
            at: at.saturating_add(skip),
            end: at.saturating_add(size),
            left: MAX_ENTRIES,
        })
    }

    /// Read all of it, with as many reads as that takes.
    pub fn whole(&mut self, window: &Window, labels: &mut Labels) -> Result<(), Need> {
        self.end = self.end.min(window.size());
        if self.split && self.version < 4 {
            window.view(self.at, MAX_SPLIT)?;
        }
        while let Some(more) = self.read(window.here(self.at), labels) {
            window.view(self.at, more)?;
        }
        Ok(())
    }

    /// Read what is here, which begins where the next entry does. If that is not all, it
    /// returns how much it takes to go on.
    pub fn read(&mut self, data: &[u8], labels: &mut Labels) -> Option<usize> {
        let left = usize::try_from(self.end.saturating_sub(self.at)).unwrap_or(usize::MAX);
        let data = data.get(..left).unwrap_or(data);
        if self.split && self.version < 4 {
            // All numbers count the bytes without those zeros, so no place is known.
            let data = joined(data);
            let mut whole = Self {
                split: false,
                at: 0,
                end: data.len() as u64,
                ..*self
            };
            whole.entries(&data, false, labels);
            return None;
        }
        self.entries(data, true, labels)
    }

    /// Read entries, from the file itself or from a copy.
    fn entries(&mut self, data: &[u8], itself: bool, labels: &mut Labels) -> Option<usize> {
        let from = self.at;
        while self.left > 0 {
            let at = usize::try_from(self.at - from).unwrap_or(usize::MAX);
            let rest = data.get(at..).unwrap_or_default();
            let Some(entry) = Entry::read(self.version, rest) else {
                // Zeros fill up the end.
                let goes_on = rest.len() < 10 && self.at.saturating_add(10) < self.end;
                return goes_on.then_some(10);
            };
            let body = self.at.saturating_add(entry.head as u64);
            let end = body.checked_add(entry.size.into());
            let end = end.filter(|&end| end <= self.end)?;
            self.at = end;
            self.left -= 1;
            let Some(kind) = Use::new(entry.name).filter(|_| !entry.closed) else {
                continue;
            };
            let count = entry.head + (entry.size as usize).min(kind.most());
            let Some(content) = rest.get(entry.head + entry.skip..count) else {
                if rest.len() < count {
                    (self.at, self.left) = (body - entry.head as u64, self.left + 1);
                    return Some(count);
                }
                continue;
            };
            let split = self.split || entry.split;
            let content = if split {
                joined(content).into()
            } else {
                Cow::Borrowed(content)
            };
            match kind {
                Use::Text(field) => {
                    let text = text(&content).unwrap_or_default();
                    let text = if field == "genre" {
                        genre(&text)
                    } else {
                        &text
                    };
                    labels.tags.push(Some(field), text.trim().as_bytes());
                }
                // One with zeros in between is no picture as it lies in the file.
                Use::Picture if itself && !split => {
                    if let Some((at, front)) = picture(self.version, &content) {
                        let data = content.get(at..).unwrap_or_default();
                        let place = body + (entry.skip + at) as u64;
                        labels.show(data, place, end, front);
                    }
                }
                Use::Chapter if labels.chapters.len() < MAX_CHAPTERS => {
                    labels.chapters.extend(chapter(self.version, &content));
                }
                _ => {}
            }
        }
        None
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::file::Part;

    /// A number of four bytes with seven bits in each.
    pub fn sevens(number: usize) -> [u8; 4] {
        [21, 14, 7, 0].map(|shift| (number >> shift & 0x7f) as u8)
    }

    /// An entry as its version counts.
    pub fn entry(version: u8, name: &str, body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u32).to_be_bytes();
        let size = match version {
            2 => size[1..].to_vec(),
            3 => [&size[..], &[0, 0]].concat(),
            _ => [&sevens(body.len())[..], &[0, 0]].concat(),
        };
        [name.as_bytes(), &size, body].concat()
    }

    /// A tag of these entries.
    pub fn tag(version: u8, flags: u8, entries: &[Vec<u8>]) -> Vec<u8> {
        let entries = entries.concat();
        let head = [b'I', b'D', b'3', version, 0, flags];
        [&head[..], &sevens(entries.len()), &entries].concat()
    }

    /// The start of a picture, and enough to fill this size.
    pub fn jpeg(size: usize) -> Vec<u8> {
        let mut picture = b"\xff\xd8\xff\xe0\0\x10JFIF\0".to_vec();
        picture.resize(size, 9);
        picture
    }

    /// Read a tag that is all here and lies at a place in the file.
    fn labels(tag: &[u8], at: u64) -> Labels {
        let (mut labels, mut id3) = (Labels::default(), Id3::new(tag, at).unwrap());
        assert_eq!(id3.end, at + tag.len() as u64);
        let entries = &tag[(id3.at - at) as usize..];
        assert_eq!(id3.read(entries, &mut labels), None);
        labels
    }

    fn texts(tag: &[u8]) -> Vec<(&'static str, String)> {
        labels(tag, 0).tags.text
    }

    /// Read a tag at this place of a file with small reads, and count them.
    fn follow(at: usize, bytes: &[u8]) -> (Labels, usize) {
        let mut window = Window::new(bytes.len() as u64, 64);
        let mut id3 = Id3::new(&bytes[at..], at as u64).unwrap();
        let (mut labels, mut reads) = (Labels::default(), 0);
        while let Err(need) = id3.whole(&window, &mut labels) {
            let from = need.offset as usize;
            window.fill(need, &bytes[from..from + need.count]);
            reads += 1;
            assert!(reads < 5_000, "a tag without an end");
        }
        assert!(id3.end <= bytes.len() as u64);
        (labels, reads)
    }

    #[test]
    fn every_version_has_its_own_names_and_sizes() {
        let names = |version| match version {
            2 => [
                "TT2", "TP1", "TAL", "TP2", "TCM", "TYE", "TRK", "TPA", "TCR",
            ],
            _ => [
                "TIT2", "TPE1", "TALB", "TPE2", "TCOM", "TYER", "TRCK", "TPOS", "TCOP",
            ],
        };
        let values = [
            ("title", "Ode"),
            ("artist", "Ada"),
            ("album", "Early"),
            ("album_artist", "All"),
            ("composer", "Bach"),
            ("date", "1999"),
            ("track", "3/12"),
            ("disc", "1/2"),
            ("copyright", "Nobody"),
        ]
        .map(|(field, value)| (field, value.to_owned()));
        for version in [2, 3, 4] {
            let text = |(name, (_, value)): (&str, &(_, String))| {
                entry(version, name, &[b"\0", value.as_bytes()].concat())
            };
            let mut entries: Vec<_> = names(version).into_iter().zip(&values).map(text).collect();
            // What nobody asks for, and the zeros that leave room for more.
            let private = if version == 2 { "UFI" } else { "PRIV" };
            entries.insert(2, entry(version, private, &[7; 200]));
            entries.push(vec![0; 300]);
            assert_eq!(texts(&tag(version, 0, &entries)), values, "2.{version}");
        }
        // A newer name of the same thing.
        let newer = tag(4, 0, &[entry(4, "TDRC", b"\x032024-05-01")]);
        assert_eq!(texts(&newer), [("date", "2024-05-01".to_owned())]);
    }

    #[test]
    fn text_can_be_written_in_four_ways() {
        let wide = |text: &str, bytes: fn(u16) -> [u8; 2]| -> Vec<u8> {
            text.encode_utf16().flat_map(bytes).collect()
        };
        for body in [
            b"\0Caf\xe9".to_vec(),
            // Many programs say the first and write the last.
            "\0Café".as_bytes().to_vec(),
            [b"\x01\xff\xfe", &wide("Café\0more", u16::to_le_bytes)[..]].concat(),
            [b"\x01\xfe\xff", &wide("Café", u16::to_be_bytes)[..]].concat(),
            // Without a word about the order of its bytes.
            [b"\x01", &wide("Café", u16::to_le_bytes)[..]].concat(),
            [b"\x02", &wide("Café\0", u16::to_be_bytes)[..]].concat(),
            "\x03Café\0more".as_bytes().to_vec(),
        ] {
            let title = tag(4, 0, &[entry(4, "TIT2", &body)]);
            assert_eq!(texts(&title), [("title", "Café".to_owned())], "{body:?}");
        }
        for body in [&b""[..], b"\0", b"\x07Name", b"\x01\xff\xfe"] {
            assert_eq!(texts(&tag(4, 0, &[entry(4, "TIT2", body)])), []);
        }
    }

    #[test]
    fn a_genre_is_its_name_and_not_its_number() {
        for (written, meant) in [
            ("Jazz", Some("Jazz")),
            ("(17)Rock", Some("Rock")),
            ("(17)", None),
            ("17", None),
            ("(Live) Jazz", Some("(Live) Jazz")),
        ] {
            let body = [b"\0", written.as_bytes()].concat();
            let meant = meant.map(|name| ("genre", name.to_owned()));
            let found = texts(&tag(3, 0, &[entry(3, "TCON", &body)]));
            assert_eq!(found, meant.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_program_can_count_as_the_version_before() {
        // 300 is another number with seven bits in each byte.
        let long = "x".repeat(299);
        let body = [b"\0", long.as_bytes()].concat();
        let title = entry(3, "TIT2", &body);
        let artist = entry(3, "TPE1", b"\0Ada");
        let expected = [("title", long.clone()), ("artist", "Ada".to_owned())];
        assert_eq!(texts(&tag(4, 0, &[title, artist])), expected);
        let title = entry(4, "TIT2", &body);
        let artist = entry(4, "TPE1", b"\0Ada");
        assert_eq!(texts(&tag(4, 0, &[title, artist])), expected);
    }

    #[test]
    fn a_tag_can_have_more_head_and_a_foot() {
        let title = [entry(3, "TIT2", b"\0Ode"), vec![0; 12]];
        let name = [("title", "Ode".to_owned())];
        // Six bytes that count without themselves, or with themselves.
        let more = |size: &[u8]| [size, &[0; 6]].concat();
        let old = [&[more(&[0, 0, 0, 6])], &title[..]].concat();
        assert_eq!(texts(&tag(3, 0x40, &old)), name);
        let new = [&[more(&[0, 0, 0, 10])], &title[..]].concat();
        assert_eq!(texts(&tag(4, 0x40, &new)), name);
        let foot = [tag(4, 0x10, &title), vec![0; 10]].concat();
        assert_eq!(texts(&foot), name);
        // The oldest version uses this for a tag that is packed.
        let packed = tag(2, 0x40, &[entry(2, "TT2", b"\0Ode")]);
        assert_eq!(texts(&packed), []);
    }

    #[test]
    fn zeros_that_keep_players_from_mistakes_are_left_out() {
        let letters = [b"\x01\xff\xfe", &[b'A', 0, 0xff, 0, b'B', 0][..]].concat();
        let apart = |bytes: &[u8]| {
            let each = bytes.iter().map(|&byte| match byte {
                255 => vec![255, 0],
                other => vec![other],
            });
            each.collect::<Vec<_>>().concat()
        };
        let name = [("title", "AÿB".to_owned()), ("artist", "Ada".to_owned())];
        let entries = |version| {
            let title = entry(version, "TIT2", &letters);
            let artist = entry(version, "TPE1", b"\0Ada");
            [title, entry(version, "APIC", &[1; 40]), artist]
        };
        // Up to version 2.3, that goes for the tag as a whole, with its numbers.
        let whole = tag(3, 0x80, &[apart(&entries(3).concat())]);
        assert_eq!(texts(&whole), name);
        // Since then, it goes for each entry.
        let mut title = entry(4, "TIT2", &apart(&letters));
        let artist = entry(4, "TPE1", b"\0Ada");
        assert_eq!(texts(&tag(4, 0x80, &[title.clone(), artist.clone()])), name);
        title[9] = 2;
        assert_eq!(texts(&tag(4, 0, &[title, artist])), name);
        // A picture in there does not lie in the file as it should be.
        let picture = [b"\0image/jpeg\0\x03\0", &jpeg(300)[..]].concat();
        let picture = tag(3, 0x80, &[apart(&entry(3, "APIC", &picture))]);
        assert_eq!(labels(&picture, 0).cover(), None);
    }

    #[test]
    fn an_entry_can_have_a_group_or_a_lock() {
        let marked = |version, flags, body: &[u8]| {
            let mut entry = entry(version, "TIT2", body);
            entry[9] = flags;
            texts(&tag(version, 0, &[entry]))
        };
        let name = [("title", "Ode".to_owned())];
        assert_eq!(marked(3, 0x20, b"g\0Ode"), name);
        assert_eq!(marked(4, 0x40, b"g\0Ode"), name);
        assert_eq!(marked(4, 0x01, b"\0\0\0\x04\0Ode"), name);
        assert_eq!(marked(4, 0x41, b"g\0\0\0\x04\0Ode"), name);
        for (version, flags) in [(3, 0x80), (3, 0x40), (4, 0x08), (4, 0x04)] {
            assert_eq!(marked(version, flags, b"\0Ode"), []);
        }
    }

    #[test]
    fn the_front_is_the_best_picture() {
        let picture = |kind: u8, size: usize| {
            [b"\0image/jpeg\0", &[kind][..], b"Name\0", &jpeg(size)].concat()
        };
        let (back, front) = (picture(4, 300), picture(3, 400));
        let place = |tag: &[u8], picture: &[u8]| {
            let found = tag.windows(picture.len()).position(|part| part == picture);
            found.unwrap() as u64
        };
        let cover = |tag: &[u8]| labels(tag, 1000).cover();
        for entries in [[&back, &front], [&front, &back]] {
            let both = tag(3, 0, &entries.map(|body| entry(3, "APIC", body)));
            let offset = 1000 + place(&both, &front) + front.len() as u64 - 400;
            assert_eq!(cover(&both), Some(Part { offset, size: 400 }));
        }
        let only = tag(4, 0, &[entry(4, "APIC", &back)]);
        assert_eq!(cover(&only).unwrap().size, 300);
        // The oldest version has three letters for the type. This name has wide letters.
        let old = [b"\x01JPG\x03\xff\xfeN\0\0\0", &jpeg(200)[..]].concat();
        let old = tag(2, 0, &[entry(2, "PIC", &old)]);
        let offset = 1000 + old.len() as u64 - 200;
        assert_eq!(cover(&old), Some(Part { offset, size: 200 }));
        // An address is no picture, and one of many megabytes takes too long.
        let address = b"\0-->\0\x03\0https://example.org/a.jpg";
        assert_eq!(cover(&tag(3, 0, &[entry(3, "APIC", address)])), None);
        let huge = tag(3, 0, &[entry(3, "APIC", &picture(3, 2 << 20 | 1))]);
        assert_eq!(cover(&huge), None);
    }

    #[test]
    fn chapters_have_entries_of_their_own() {
        let chapter = |name: &str, start: u32, rest: &[Vec<u8>]| {
            let places = [start, start + 10, u32::MAX, u32::MAX].map(u32::to_be_bytes);
            let body = [name.as_bytes(), b"\0", &places.concat(), &rest.concat()].concat();
            entry(4, "CHAP", &body)
        };
        let title = |text: &str| entry(4, "TIT2", &[b"\x03", text.as_bytes()].concat());
        let entries = [
            entry(4, "CTOC", b"toc\0\x03\x02a\0b\0"),
            chapter("a", 0, &[title("One")]),
            chapter("b", 61_500, &[entry(4, "TIT3", b"\0Sub"), title("Two")]),
            // A picture that is longer than what is looked at.
            chapter("c", 90_000, &[entry(4, "APIC", &[5; 9000]), title("Three")]),
            entry(4, "CHAP", b"short\0\0\0"),
        ];
        let found = labels(&tag(4, 0, &entries), 0).chapters;
        let found: Vec<_> = found.iter().map(|c| (c.start, &*c.title)).collect();
        assert_eq!(found, [(0., "One"), (61.5, "Two"), (90., "")]);
    }

    #[test]
    fn a_tag_that_is_not_all_here_says_how_much_it_takes() {
        let title = entry(3, "TIT2", &[&b"\0"[..], &[b'x'; 50]].concat());
        let entries = [entry(3, "PRIV", &[1; 5000]), title];
        let tag = tag(3, 0, &entries);
        let mut labels = Labels::default();
        let mut id3 = Id3::new(&tag, 0).unwrap();
        // The long entry can end wherever it wants. Nobody needs it.
        assert_eq!(id3.read(&tag[10..500], &mut labels), Some(10));
        assert_eq!(id3.at, 10 + 5010);
        assert_eq!(id3.read(&tag[5020..5040], &mut labels), Some(61));
        assert_eq!(id3.at, 5020);
        assert_eq!(id3.read(&tag[5020..], &mut labels), None);
        assert!(labels.is_named());
        // A reader that wants all of it does without the inside of a large picture.
        let picture = [b"\0image/jpeg\0\x03\0", &jpeg(300_000)[..]].concat();
        let entries = [entry(3, "APIC", &picture), entry(3, "TIT2", b"\0Ode")];
        let bytes = [
            vec![7; 500],
            super::tests::tag(3, 0, &entries),
            vec![7; 500],
        ]
        .concat();
        let (labels, reads) = follow(500, &bytes);
        assert_eq!(labels.cover().unwrap().size, 300_000);
        assert!(labels.is_named() && reads <= 4, "{reads}");
        // If there are zeros in all of it, it has to be put together first.
        let entries = [entry(3, "PRIV", &[1; 5000]), entry(3, "TIT2", b"\0Ode")];
        assert!(
            follow(0, &super::tests::tag(3, 0x80, &entries))
                .0
                .is_named()
        );
        // Nobody follows entries for ever.
        let mut entries = vec![entry(3, "PRIV", b""); MAX_ENTRIES - 1];
        entries.push(entry(3, "TIT2", b"\0Ode"));
        assert!(follow(0, &super::tests::tag(3, 0, &entries)).0.is_named());
        entries.insert(0, entry(3, "PRIV", b""));
        assert!(!follow(0, &super::tests::tag(3, 0, &entries)).0.is_named());
        // An entry that ends behind its tag is damaged, and nothing after it counts.
        let mut long = entry(3, "TIT2", b"\0Ode");
        long[7] = 200;
        assert_eq!(texts(&super::tests::tag(3, 0, &[long])), []);
    }

    #[test]
    fn a_tag_can_lie_at_the_end_of_all_numbers() {
        // As in a file whose server is wrong about its length.
        let at = u64::MAX - 60;
        let mut bytes = tag(4, 0, &[entry(4, "TIT2", b"\0Ode")]);
        bytes[6..10].fill(0x7f);
        bytes.extend(b"TPE1\x7f\x7f\x7f\x7f\0\0");
        bytes.resize(60, 0);
        let mut window = Window::new(u64::MAX, 60);
        let mut id3 = Id3::new(&bytes, at).unwrap();
        assert_eq!(id3.end, u64::MAX);
        let mut labels = Labels::default();
        while let Err(need) = id3.whole(&window, &mut labels) {
            window.fill(need, &bytes[(need.offset - at) as usize..][..need.count]);
        }
        assert_eq!(labels.tags.text, [("title", "Ode".to_owned())]);
    }

    #[test]
    fn a_damaged_tag_does_no_harm() {
        let picture = [b"\0image/jpeg\0\x03\0", &jpeg(30)[..]].concat();
        for (version, flags) in [(3, 0), (3, 0x80), (3, 0x40), (4, 0), (4, 0xc0)] {
            let good = [
                entry(version, "TIT2", b"\x01\xff\xfeA\0B\0"),
                entry(version, "APIC", &picture),
                entry(version, "TCON", b"\0(17)Rock"),
            ];
            let good = tag(version, flags, &good);
            let check = |bad: &[u8]| {
                if Id3::new(bad, 0).is_some() {
                    let cover = follow(0, bad).0.cover();
                    let end = cover.map_or(0, |cover| cover.offset as usize + cover.size);
                    assert!(end <= bad.len());
                }
            };
            for at in 0..good.len() {
                check(&good[..at]);
                for value in [0, 1, 0x7f, 0xff] {
                    let mut bad = good.clone();
                    bad[at] = value;
                    check(&bad);
                }
            }
        }
    }
}
