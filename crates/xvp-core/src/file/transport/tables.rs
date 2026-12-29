//! The tables of a transport stream: which programs it has, and which streams each of them.
//! Clause 2.4.4 of ISO/IEC 13818-1, and ETSI EN 300 468 for the descriptors of broadcasts.

use crate::file::{
    Kind, Track,
    avi::frames::Kind as Frames,
    multiplex::{
        Form, SCALE, Stream, pictures::Coding, signs::Kind as Signs, sound::Kind as Sound,
    },
};
use crate::transmux::Table;

/// More streams than any program has.
const MAX_STREAMS: usize = 64;
/// More programs than anybody sends at once.
const MAX_PROGRAMS: usize = 256;

/// A stream and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The number that its packets have.
    pub pid: u16,
    /// Set if another stream has the same number. Then the headers tell them apart.
    pub part: Option<bool>,
    pub stream: Stream,
}

/// A program, which a receiver calls a channel.
#[derive(Clone, Debug)]
pub struct Program {
    pub number: u16,
    /// The number of the packets with its table.
    pid: u16,
    table: Table,
    /// The table as it came last.
    section: Vec<u8>,
    /// Its streams, once the table came.
    pub entries: Option<Vec<Entry>>,
}

/// Everything that the tables said so far.
#[derive(Clone, Debug)]
pub struct Tables {
    list: Table,
    section: Vec<u8>,
    pub programs: Vec<Program>,
}

impl Tables {
    pub fn new() -> Self {
        Self {
            list: Table::new(0),
            section: Vec::new(),
            programs: Vec::new(),
        }
    }

    /// Whether packets with this number have a table.
    pub fn has(&self, pid: u16) -> bool {
        pid == 0 || self.programs.iter().any(|program| program.pid == pid)
    }

    /// Take in a packet with a table. The result is whether that changed anything.
    pub fn push(&mut self, pid: u16, data: &[u8], begins: bool) -> bool {
        let mut changed = false;
        if pid == 0 {
            for section in self.list.push(data, begins) {
                if section != self.section {
                    changed |= self.list(&section);
                    self.section = section;
                }
            }
            return changed;
        }
        for program in &mut self.programs {
            if program.pid == pid {
                for section in program.table.push(data, begins) {
                    changed |= program.map(section);
                }
            }
        }
        changed
    }

    // The list of all programs.
    fn list(&mut self, section: &[u8]) -> bool {
        let mut found = Vec::new();
        let (rows, _) = section.get(8..).unwrap_or_default().as_chunks::<4>();
        for &[a, b, high, low] in rows {
            let (number, pid) = (
                u16::from_be_bytes([a, b]),
                u16::from_be_bytes([high & 31, low]),
            );
            // The first number stands for the network.
            if number > 0 && pid > 0 {
                found.push((number, pid));
            }
        }
        // One list can have several parts.
        let several = section.get(7).is_some_and(|&last| last > 0);
        let known = |program: &Program| found.contains(&(program.number, program.pid));
        let before = self.programs.len();
        self.programs.retain(|program| several || known(program));
        let mut changed = self.programs.len() != before;
        for (number, pid) in found {
            let known = |program: &Program| (program.number, program.pid) == (number, pid);
            if self.programs.iter().any(known) || self.programs.len() >= MAX_PROGRAMS {
                continue;
            }
            self.programs.retain(|program| program.number != number);
            self.programs.push(Program {
                number,
                pid,
                table: Table::new(2),
                section: Vec::new(),
                entries: None,
            });
            changed = true;
        }
        changed
    }
}

impl Program {
    // The list of its streams. Some programs share the packets with their tables.
    fn map(&mut self, section: Vec<u8>) -> bool {
        let is_own = section.get(3..5) == Some(&self.number.to_be_bytes());
        if !is_own || section == self.section {
            return false;
        }
        self.section = section;
        let entries = entries(&self.section);
        let changed = entries != self.entries;
        self.entries = entries.or(self.entries.take());
        changed
    }

    /// Whether it has pictures or sound whose packets are among these.
    pub fn has(&self, kind: Kind, among: impl Fn(u16) -> bool) -> bool {
        let mut entries = self.entries.iter().flatten();
        entries.any(|entry| entry.stream.track.kind == kind && among(entry.pid))
    }
}

fn entries(section: &[u8]) -> Option<Vec<Entry>> {
    let size = |high: u8, low: u8| usize::from(high & 15) << 8 | usize::from(low);
    let &[high, low] = section.get(10..12)?.first_chunk()?;
    let (about, mut rest) = section.get(12..)?.split_at_checked(size(high, low))?;
    let disc = is_from(about, &[b"HDMV", b"HDPR"]);
    let breaks = is_from(about, &[b"CUEI"]);
    let mut entries = Vec::new();
    while let [kind, a, b, high, low, tail @ ..] = rest {
        let (about, tail) = tail.split_at_checked(size(*high, *low))?;
        rest = tail;
        let pid = u16::from_be_bytes([a & 31, *b]);
        let known = |entry: &Entry| entry.pid == pid;
        if entries.len() >= MAX_STREAMS || entries.iter().any(known) {
            continue;
        }
        // Tables that announce breaks share a number with DTS. Nobody should wait for sound
        // that never comes.
        let kind = if breaks && *kind == 0x86 { 5 } else { *kind };
        let stream = stream(kind, about, disc);
        // Discs hide sound for older decoders in it.
        let pair = stream.track.codec == "truehd";
        let part = pair.then_some(false);
        entries.push(Entry { pid, part, stream });
        if pair {
            let mut stream = self::stream(0x81, about, true);
            stream.track.title.clear();
            entries.push(Entry {
                pid,
                part: Some(true),
                stream,
            });
        }
    }
    Some(entries)
}

/// The descriptors in a list, each with its number.
fn descriptors(mut list: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (&[tag, size], rest) = list.split_first_chunk()?;
        let (body, rest) = rest.split_at_checked(size.into())?;
        list = rest;
        Some((tag, body))
    })
}

/// Whether one of these defined some of the content.
fn is_from(about: &[u8], names: &[&[u8; 4]]) -> bool {
    let has = |body: &[u8]| names.iter().any(|name| body.starts_with(&name[..]));
    descriptors(about).any(|(tag, body)| tag == 5 && has(body))
}

const MPEG: Option<Form> = Some(Form::Sound(Sound::Usual(Frames::Mpeg)));
const DOLBY: Option<Form> = Some(Form::Sound(Sound::Usual(Frames::Dolby)));
const ADTS: Option<Form> = Some(Form::Sound(Sound::Usual(Frames::Aac)));
const DTS: Option<Form> = Some(Form::Sound(Sound::Dts));
const MPEG_VIDEO: Option<Form> = Some(Form::Pictures(Coding::Mpeg));
const AVC: Option<Form> = Some(Form::Pictures(Coding::Avc));
const HEVC: Option<Form> = Some(Form::Pictures(Coding::Hevc));
const SIGNS: Option<Form> = Some(Form::Signs(Signs::Single));

// What a stream holds, by its number and by its descriptors. Discs have numbers of their own
// from 0x80 on, and other files use some of these too.
fn stream(kind: u8, about: &[u8], disc: bool) -> Stream {
    use Kind::{Audio, Other, Text, Video};
    let (kind, codec, form) = match (kind, disc) {
        // Cable networks in America call it 0x80.
        (0x01 | 0x02, _) | (0x80, false) => (Video, "mpeg2video", MPEG_VIDEO),
        (0x03 | 0x04, _) => (Audio, "mp2", MPEG),
        (0x0f | 0x1c, _) => (Audio, "aac", ADTS),
        (0x10, _) => (Video, "mpeg4", None),
        (0x11, _) => (Audio, "aac", Some(Form::Sound(Sound::Latm))),
        (0x1b, _) => (Video, "h264", AVC),
        (0x21, _) => (Video, "jpeg2000", None),
        (0x24, _) => (Video, "hevc", HEVC),
        (0x33, _) => (Video, "vvc", None),
        (0x42, _) => (Video, "cavs", None),
        (0xd1, _) => (Video, "dirac", None),
        (0xd2, _) => (Video, "avs2", None),
        (0xd4, _) => (Video, "avs3", None),
        (0xea, _) => (Video, "vc1", None),
        (0x80, true) => (Audio, "pcm_bluray", Some(Form::Sound(Sound::Bluray))),
        (0x81, _) => (Audio, "ac3", DOLBY),
        (0x84 | 0xa1, true) | (0x87, _) => (Audio, "eac3", DOLBY),
        (0x82 | 0x85 | 0x86 | 0x88 | 0x8a, _) | (0xa2, true) => (Audio, "dts", DTS),
        (0x83, _) => (Audio, "truehd", None),
        (0x90, true) => (Text, "hdmv_pgs_subtitle", SIGNS),
        (0x92, true) => (Text, "hdmv_text_subtitle", None),
        // Private data. Its descriptors say what it is.
        (0x06 | 0x80.., _) => private(about),
        _ => (Other, "", None),
    };
    let mut track = Track::new(kind, SCALE);
    track.codec = codec;
    for (tag, body) in descriptors(about) {
        label(&mut track, tag, body);
    }
    Stream { track, form }
}

// EN 300 468 §6.2.43: take a subtitle page, not an index or listings.
fn subtitle_page(body: &[u8]) -> Option<&[u8; 5]> {
    body.as_chunks::<5>()
        .0
        .iter()
        .find(|page| matches!(page[3] >> 3, 2 | 5))
}

fn private(about: &[u8]) -> (Kind, &'static str, Option<Form>) {
    use Kind::{Audio, Other, Text, Video};
    let known = descriptors(about).find_map(|(tag, body)| {
        Some(match (tag, body) {
            (0x05, [b'A', b'C', b'-', b'3', ..]) | (0x6a, _) => (Audio, "ac3", DOLBY),
            (0x05, [b'E', b'A', b'C', b'3', ..]) | (0x7a, _) => (Audio, "eac3", DOLBY),
            (0x05, [b'D', b'T', b'S', _, ..]) | (0x7b, _) => (Audio, "dts", DTS),
            (0x05, [b'H', b'E', b'V', b'C', ..]) => (Video, "hevc", HEVC),
            (0x05, [b'V', b'C', b'-', b'1', ..]) => (Video, "vc1", None),
            (0x05, [b'A', b'V', b'0', b'1', ..]) => (Video, "av1", None),
            (0x05, [b'O', b'p', b'u', b's', ..]) => (Audio, "opus", None),
            (0x05, [b'B', b'S', b'S', b'D', ..]) => (Audio, "s302m", None),
            (0x7c, _) => (Audio, "aac", ADTS),
            // The second byte says which one of the newer descriptors it is.
            (0x7f, [0x0e | 0x21, ..]) => (Audio, "dts", DTS),
            (0x7f, [0x15, ..]) => (Audio, "ac4", None),
            (0x56, body) if subtitle_page(body).is_some() => (Text, "dvb_teletext", SIGNS),
            (0x56, _) => (Text, "dvb_teletext", None),
            (0x59, _) => (Text, "dvb_subtitle", SIGNS),
            _ => return None,
        })
    });
    known.unwrap_or((Other, "", None))
}

// Take what a descriptor says about the track besides its codec.
fn label(track: &mut Track, tag: u8, body: &[u8]) {
    let mut language = None;
    match (tag, body) {
        (0x0a, &[a, b, c, kind, ..]) => {
            language = Some([a, b, c]);
            track.description = kind == 3;
        }
        (0x59, &[a, b, c, _, ref pages @ ..]) => {
            language = Some([a, b, c]);
            // The numbers of the page with these subtitles, and of one that several share.
            track.config = pages.iter().take(4).copied().collect();
        }
        (0x56, &[a, b, c, ..]) => {
            if let Some(page) = subtitle_page(body) {
                language = Some([page[0], page[1], page[2]]);
                track.hearing_impaired = page[3] >> 3 == 5;
                track.config = vec![page[3] & 7, page[4]];
            } else {
                language = Some([a, b, c]);
            }
        }
        // Sound that comes with other sound: what it is for, and its language.
        (0x7f, &[0x06, kind, ref rest @ ..]) => {
            track.description |= kind >> 2 & 31 == 1;
            language = rest.first_chunk().filter(|_| kind & 1 == 1).copied();
        }
        (0xb0, _) => {
            let _ = dolby(track, body);
        }
        _ => {}
    }
    let letters = |name: &[u8; 3]| name.iter().all(u8::is_ascii_alphabetic);
    if let Some(name) = language.filter(letters)
        && track.language.is_empty()
    {
        track.language = name.iter().map(|&letter| char::from(letter)).collect();
        track.language.make_ascii_lowercase();
    }
}

// Dolby Vision states here what MP4 has in a box.
fn dolby(track: &mut Track, body: &[u8]) -> Option<()> {
    let &[major, minor, high, low, ref rest @ ..] = body else {
        return None;
    };
    // Without a picture for others, the number of the stream with that one comes first.
    let place = if low & 1 == 1 { 0 } else { 2 };
    let mut record = vec![major, minor, high, low, rest.get(place)? & 0xf0];
    record.resize(24, 0);
    let name = if high >> 1 > 7 { *b"dvvC" } else { *b"dvcC" };
    track.record(name, &record);
    track.describe_dolby(&record)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A table with the sum at its end that vouches for it, and what says where it begins.
    pub fn sealed(section: &[u8]) -> Vec<u8> {
        let sum = section.iter().fold(u32::MAX, |sum, &byte| {
            let step = |sum: u32, _| (sum << 1) ^ ((sum >> 31) * 0x04c1_1db7);
            (0..8).fold(sum ^ u32::from(byte) << 24, step)
        });
        [&[0], section, &sum.to_be_bytes()].concat()
    }

    fn section(kind: u8, number: u16, body: &[u8]) -> Vec<u8> {
        let [high, low] = (body.len() as u16 + 9).to_be_bytes();
        let [a, b] = number.to_be_bytes();
        sealed(&[&[kind, 0xb0 | high, low, a, b, 0xc1, 0, 0], body].concat())
    }

    /// The list of all programs: the number of each, and that of the packets with its map.
    pub fn list(programs: &[(u16, u16)]) -> Vec<u8> {
        let rows = programs.iter().flat_map(|(number, pid)| {
            let ([a, b], [c, d]) = (number.to_be_bytes(), pid.to_be_bytes());
            [a, b, c | 0xe0, d]
        });
        section(0, 1, &rows.collect::<Vec<_>>())
    }

    /// The map of a program: the kind of each stream, its number and its descriptors.
    pub fn map(number: u16, about: &[u8], streams: &[(u8, u16, &[u8])]) -> Vec<u8> {
        let mut body = vec![0xe1, 0, 0xf0, about.len() as u8];
        body.extend(about);
        for (kind, pid, about) in streams {
            let [a, b] = pid.to_be_bytes();
            body.extend([*kind, a | 0xe0, b, 0xf0, about.len() as u8]);
            body.extend(*about);
        }
        section(2, number, &body)
    }

    /// Hand a table over in packets of the usual size.
    fn push(tables: &mut Tables, pid: u16, table: &[u8]) -> bool {
        let parts = table.chunks(184).enumerate();
        parts.fold(false, |changed, (index, part)| {
            tables.push(pid, part, index == 0) | changed
        })
    }

    fn tables(streams: &[(u8, u16, &[u8])]) -> Tables {
        let mut tables = Tables::new();
        assert!(push(&mut tables, 0, &list(&[(1, 80)])));
        assert!(push(&mut tables, 80, &map(1, &[], streams)));
        tables
    }

    /// What a map with a single stream says about it.
    fn single(kind: u8, disc: bool, about: &[u8]) -> Stream {
        let program: &[u8] = if disc { b"\x05\x04HDMV" } else { b"" };
        let map = map(1, program, &[(kind, 100, about)]);
        // Without the pointer and the sum.
        let entries = entries(&map[1..map.len() - 4]).unwrap();
        entries[0].stream.clone()
    }

    fn about(stream: &Stream) -> (Kind, &'static str, bool) {
        (stream.track.kind, stream.track.codec, stream.form.is_some())
    }

    #[test]
    fn a_map_names_the_streams_and_their_languages() {
        let streams: &[(u8, u16, &[u8])] = &[
            (0x1b, 256, &[]),
            (0x0f, 257, b"\x0a\x04ENG\0"),
            (0x04, 258, b"\x0a\x04fra\x03"),
        ];
        let tables = tables(streams);
        assert!(tables.has(0) && tables.has(80) && !tables.has(256));
        let entries = tables.programs[0].entries.as_ref().unwrap();
        let track = |index: usize| {
            let track = &entries[index].stream.track;
            (
                entries[index].pid,
                track.codec,
                &*track.language,
                track.description,
            )
        };
        assert_eq!(track(0), (256, "h264", "", false));
        assert_eq!(track(1), (257, "aac", "eng", false));
        assert_eq!(track(2), (258, "mp2", "fra", true));
        let program = &tables.programs[0];
        assert!(program.has(Kind::Video, |pid| pid == 256));
        assert!(!program.has(Kind::Video, |pid| pid == 257));
    }

    #[test]
    fn a_map_can_be_longer_than_a_packet() {
        let streams: Vec<(u8, u16, &[u8])> = (0..60)
            .map(|index| (0x0f, 300 + index, &b"\x0a\x04eng\0"[..]))
            .collect();
        let table = map(1, &[], &streams);
        assert!(table.len() > 3 * 184);
        let tables = tables(&streams);
        assert_eq!(tables.programs[0].entries.as_ref().unwrap().len(), 60);
        // Without its second packet it is none.
        let mut torn = Tables::new();
        push(&mut torn, 0, &list(&[(1, 80)]));
        torn.push(80, &table[..184], true);
        assert!(!torn.push(80, &table[368..], false));
        assert!(torn.programs[0].entries.is_none());
    }

    #[test]
    fn a_map_has_each_number_once_and_not_too_many() {
        let count = |streams: &[(u8, u16, &[u8])]| {
            let tables = tables(streams);
            tables.programs[0].entries.as_ref().unwrap().len()
        };
        assert_eq!(count(&[(0x1b, 256, &[]), (0x0f, 256, &[])]), 1);
        let many: Vec<_> = (0..200).map(|index| (0x0f, 300 + index, &[][..])).collect();
        assert_eq!(count(&many), MAX_STREAMS);
    }

    #[test]
    fn a_damaged_table_changes_nothing() {
        let good = map(1, &[], &[(0x1b, 256, &[])]);
        for at in 1..good.len() {
            let mut tables = tables(&[(0x24, 300, &[])]);
            let mut bad = good.clone();
            bad[at] ^= 4;
            assert!(!push(&mut tables, 80, &bad), "{at}");
            assert_eq!(tables.programs[0].entries.as_ref().unwrap()[0].pid, 300);
        }
    }

    #[test]
    fn a_map_that_makes_no_sense_changes_nothing() {
        let mut tables = tables(&[(0x24, 300, &[])]);
        // Its descriptors are longer than all of it.
        push(
            &mut tables,
            80,
            &section(2, 1, &[0xe1, 0, 0xf0, 9, 0x1b, 0xe1, 0]),
        );
        assert_eq!(tables.programs[0].entries.as_ref().unwrap()[0].pid, 300);
    }

    #[test]
    fn the_list_of_programs_can_have_two_parts() {
        let part = |index: u8, row: [u8; 4]| {
            sealed(&[&[0, 0xb0, 13, 0, 1, 0xc1, index, 1][..], &row].concat())
        };
        let (one, two) = (part(0, [0, 1, 0xe0, 80]), part(1, [0, 2, 0xe0, 81]));
        let mut tables = Tables::new();
        assert!(push(&mut tables, 0, &one) && push(&mut tables, 0, &two));
        assert!(tables.has(80) && tables.has(81));
        // They come over and over again.
        assert!(!push(&mut tables, 0, &one) && !push(&mut tables, 0, &two));
    }

    #[test]
    fn nobody_follows_more_programs_than_anybody_sends() {
        let mut tables = Tables::new();
        for index in 0..4_u8 {
            let row = |row: u16| {
                let [a, b] = (250 * u16::from(index) + row + 1).to_be_bytes();
                [a, b, 0xe1, row as u8]
            };
            let rows: Vec<u8> = (0..250).flat_map(row).collect();
            let [high, low] = (rows.len() as u16 + 9).to_be_bytes();
            let head = [0, 0xb0 | high, low, 0, 1, 0xc1, index, 3];
            push(&mut tables, 0, &sealed(&[&head[..], &rows].concat()));
        }
        assert_eq!(tables.programs.len(), MAX_PROGRAMS);
    }

    #[test]
    fn only_a_new_map_counts_as_a_change() {
        let mut tables = tables(&[(0x1b, 256, &[])]);
        assert!(!push(&mut tables, 0, &list(&[(1, 80)])));
        assert!(!push(&mut tables, 80, &map(1, &[], &[(0x1b, 256, &[])])));
        assert!(push(&mut tables, 80, &map(1, &[], &[(0x1b, 257, &[])])));
        // Another program takes its place, and its map is still to come.
        assert!(push(&mut tables, 0, &list(&[(2, 81)])));
        assert!(!tables.has(80) && tables.has(81));
        assert!(tables.programs[0].entries.is_none());
    }

    #[test]
    fn programs_can_share_the_packets_with_their_maps() {
        let mut tables = Tables::new();
        // The first number stands for the network.
        push(&mut tables, 0, &list(&[(0, 16), (1, 80), (2, 80)]));
        assert!(!tables.has(16));
        push(&mut tables, 80, &map(2, &[], &[(0x02, 256, &[])]));
        push(&mut tables, 80, &map(1, &[], &[(0x1b, 512, &[])]));
        let pid = |index: usize| tables.programs[index].entries.as_ref().unwrap()[0].pid;
        assert_eq!([pid(0), pid(1)], [512, 256]);
    }

    #[test]
    fn private_data_says_with_its_descriptors_what_it_is() {
        use Kind::{Audio, Other, Text, Video};
        let known: &[(&[u8], Kind, &str, bool)] = &[
            (b"\x6a\x01\0", Audio, "ac3", true),
            (b"\x05\x04AC-3", Audio, "ac3", true),
            (b"\x52\x01\x05\x7a\x01\0", Audio, "eac3", true),
            (b"\x05\x04EAC3", Audio, "eac3", true),
            (b"\x7b\x05\0\0\0\0\0", Audio, "dts", true),
            (b"\x05\x04DTS2", Audio, "dts", true),
            (b"\x7c\x02\x51\0", Audio, "aac", true),
            (b"\x05\x04HEVC", Video, "hevc", true),
            (b"\x05\x04AV01", Video, "av1", false),
            (b"\x05\x04Opus\x7f\x02\x80\x02", Audio, "opus", false),
            (b"\x7f\x01\x15", Audio, "ac4", false),
            (b"\x56\x05deu\x11\x88", Text, "dvb_teletext", true),
            (b"\x56\x05deu\x09\0", Text, "dvb_teletext", false),
            (b"\x59\x08swe\x10\0\x01\0\x01", Text, "dvb_subtitle", true),
            (b"\x52\x01\x05", Other, "", false),
            (b"\x6a\x09\0", Other, "", false),
        ];
        for &(descriptors, kind, codec, readable) in known {
            let stream = single(0x06, false, descriptors);
            assert_eq!(about(&stream), (kind, codec, readable), "{descriptors:?}");
        }
        let track = single(0x06, false, b"\x56\x0aeng\x09\0deu\x28\x88").track;
        assert_eq!(
            (&*track.language, &track.config[..]),
            ("deu", &[0, 0x88][..])
        );
        assert!(track.hearing_impaired);
        let track = single(0x06, false, b"\x59\x08swe\x10\0\x01\0\x02").track;
        assert_eq!(
            (&*track.language, &track.config[..]),
            ("swe", &[0, 1, 0, 2][..])
        );
    }

    #[test]
    fn a_number_can_mean_something_else_on_a_disc() {
        use Kind::{Audio, Other, Text, Video};
        for (number, broadcast, disc) in [
            (
                0x80,
                (Video, "mpeg2video", true),
                (Audio, "pcm_bluray", true),
            ),
            (0x81, (Audio, "ac3", true), (Audio, "ac3", true)),
            (0x84, (Other, "", false), (Audio, "eac3", true)),
            // Some writers mark every file as if it came from a disc.
            (0x87, (Audio, "eac3", true), (Audio, "eac3", true)),
            (0x86, (Audio, "dts", true), (Audio, "dts", true)),
            (0xa2, (Other, "", false), (Audio, "dts", true)),
            (0x90, (Other, "", false), (Text, "hdmv_pgs_subtitle", true)),
        ] {
            assert_eq!(about(&single(number, false, &[])), broadcast, "{number:x}");
            assert_eq!(about(&single(number, true, &[])), disc, "{number:x}");
        }
    }

    #[test]
    fn what_announces_breaks_is_no_sound() {
        let kinds = |about: &[u8]| {
            let table = map(1, about, &[(0x1b, 256, &[]), (0x86, 500, &[])]);
            let entries = entries(&table[1..table.len() - 4]).unwrap();
            entries[1].stream.track.kind
        };
        assert_eq!(kinds(b""), Kind::Audio);
        assert_eq!(kinds(b"\x05\x04CUEI"), Kind::Other);
        // It need not be the first one with a name.
        assert_eq!(kinds(b"\x05\x04GA94\x05\x04CUEI"), Kind::Other);
        assert_eq!(kinds(b"\x05\x04HDMV"), Kind::Audio);
    }

    #[test]
    fn a_disc_hides_sound_for_older_decoders_in_a_stream() {
        let table = map(1, b"\x05\x04HDMV", &[(0x83, 4352, &[]), (0x90, 4608, &[])]);
        let entries = entries(&table[1..table.len() - 4]).unwrap();
        let found = entries.iter().map(|entry| {
            let (_, codec, readable) = about(&entry.stream);
            (entry.pid, entry.part, codec, readable)
        });
        let expected = [
            (4352, Some(false), "truehd", false),
            (4352, Some(true), "ac3", true),
            (4608, None, "hdmv_pgs_subtitle", true),
        ];
        assert!(found.eq(expected));
    }

    #[test]
    fn sound_that_comes_with_other_sound_says_what_it_is_for() {
        // For those who cannot see, and with its language.
        let stream = single(0x0f, false, b"\x7f\x05\x06\x05nor");
        assert!(stream.track.description);
        assert_eq!(stream.track.language, "nor");
        let stream = single(0x0f, false, b"\x7f\x02\x06\0");
        assert!(!stream.track.description && stream.track.language.is_empty());
        // Whatever this is, it is no language.
        assert_eq!(single(0x0f, false, b"\x0a\x04\0\0\0\0").track.language, "");
    }

    #[test]
    fn dolby_vision_has_its_record_in_a_descriptor() {
        // Profile 5 at level 6, which nobody else can show.
        let stream = single(0x24, false, b"\xb0\x05\x01\0\x0a\x35\x10");
        assert!(stream.track.dolby);
        let (name, record) = &stream.track.records[0];
        assert_eq!((name, record.len()), (b"dvcC", 24));
        assert_eq!(record[..5], [1, 0, 10, 0x35, 0x10]);
        // This one refers to the stream with a picture for everybody.
        let stream = single(
            0x06,
            false,
            b"\x05\x04HEVC\xb0\x07\x01\0\x0e\x32\x20\x1f\x60",
        );
        assert_eq!(stream.track.records[0].1[4], 0x60);
        assert!(!stream.track.dolby);
        assert!(
            single(0x24, false, b"\xb0\x02\x01\0")
                .track
                .records
                .is_empty()
        );
    }
}
