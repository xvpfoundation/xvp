//! Whole files in memory.

use super::READ;
use super::codec::Nature;
use super::codec::tests::{ALL, headers, opus_head};
use super::comment::tests::block;
use super::page::tests::{each, page, seal};
use crate::base64;
use crate::file::{self, File, Format, Opening, Sample, Step};
use std::ops::Range;

/// The flags of a page: its first packet goes on from the page before, it is the first
/// one of its stream, or the last one.
const GOES_ON: u8 = 1;
const FIRST: u8 = 2;
pub const LAST: u8 = 4;

/// Samples that lie in front of the sound of Opus.
pub const SKIP: i64 = 312;

/// A packet, the position that its stream reaches with it, and what a reader should say
/// about it, in ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    bytes: Vec<u8>,
    granule: i64,
    time: i64,
    lasts: i64,
    key: bool,
}

/// What is in a stream: its headers and its packets.
type Stream = (Nature, Vec<Vec<u8>>, Vec<Packet>);

/// So many packets of a codec, as large as `size` says.
pub fn song(nature: Nature, count: usize, size: impl Fn(usize) -> usize) -> Vec<Packet> {
    let (mut packets, mut at) = (Vec::new(), 0);
    let (mut before, mut key) = (256, 0);
    for number in 0..count {
        let mut bytes = vec![number as u8; size(number).max(8)];
        // Every packet has other bytes behind those that a reader looks at.
        bytes[5..8].copy_from_slice(&(number as u32).to_be_bytes()[1..]);
        let (start, lasts) = match nature {
            Nature::Opus => {
                bytes[0] = 0xfc;
                (at - SKIP, 960)
            }
            Nature::Vorbis => {
                // Blocks of 256 and of 2048 samples, in groups.
                let long = number / 3 % 2 == 1;
                bytes[0] = u8::from(long) << 1;
                let block = if long { 2048 } else { 256 };
                let lasts = (std::mem::replace(&mut before, block) + block) / 4;
                // The first one gives nothing yet.
                at -= if number == 0 { lasts } else { 0 };
                (at, lasts)
            }
            Nature::Flac => {
                bytes[..4].copy_from_slice(&[0xff, 0xf8, 0xc8, 0x18]);
                bytes[4] &= 0x7f;
                (at, 4096)
            }
            Nature::Speex => (at, 320),
            Nature::Theora => {
                let is_key = number % 12 == 0;
                key = if is_key { number as i64 } else { key };
                bytes[0] = if is_key { 0x10 } else { 0x50 };
                (at, 1)
            }
            _ => panic!("no codec of this reader"),
        };
        at += lasts;
        packets.push(Packet {
            bytes,
            granule: match nature {
                Nature::Theora => (key + 1) << 6 | (at - 1 - key),
                _ => at,
            },
            time: start,
            lasts,
            key: nature != Nature::Theora || number % 12 == 0,
        });
    }
    packets
}

/// Writes pages one after the other.
struct Writer {
    serial: u32,
    number: u32,
}

impl Writer {
    fn new(serial: u32) -> Self {
        Self { serial, number: 0 }
    }

    /// The next page. The last packet goes on if it is `open`.
    fn page(&mut self, flags: u8, granule: i64, packets: &[&[u8]], open: bool) -> Vec<u8> {
        self.number += 1;
        page(
            flags,
            granule,
            (self.serial, self.number - 1),
            packets,
            open,
        )
    }

    fn headers(&mut self, headers: &[Vec<u8>]) -> Vec<u8> {
        let first = self.page(FIRST, 0, &[&headers[0]], false);
        let rest: Vec<_> = headers[1..].iter().map(Vec::as_slice).collect();
        [first, self.page(0, 0, &rest, false)].concat()
    }

    /// A packet on as many pages as it takes.
    fn long(&mut self, packet: &Packet) -> Vec<u8> {
        let (mut rest, mut all, mut flags) = (&packet.bytes[..], Vec::new(), 0);
        while rest.len() >= 255 * 255 {
            all.extend(self.page(flags, -1, &[&rest[..255 * 255]], true));
            (rest, flags) = (&rest[255 * 255..], GOES_ON);
        }
        all.extend(self.page(flags, packet.granule, &[rest], false));
        all
    }
}

/// The pages of a stream: two with its headers, and then so many packets on each.
pub fn pages(serial: u32, headers: &[Vec<u8>], packets: &[Packet], each: usize) -> Vec<Vec<u8>> {
    let rest: Vec<_> = headers[1..].iter().map(Vec::as_slice).collect();
    let mut pages = vec![
        page(FIRST, 0, (serial, 0), &[&headers[0]], false),
        page(0, 0, (serial, 1), &rest, false),
    ];
    let count = packets.len().div_ceil(each);
    for (number, some) in (0..count).zip(packets.chunks(each)) {
        let flags = if number + 1 == count { LAST } else { 0 };
        let granule = some.last().map_or(-1, |packet| packet.granule);
        let bodies: Vec<_> = some.iter().map(|packet| &packet.bytes[..]).collect();
        pages.push(page(
            flags,
            granule,
            (serial, number as u32 + 2),
            &bodies,
            false,
        ));
    }
    pages
}

/// A file with one stream.
pub fn record(nature: Nature, packets: &[Packet], each: usize) -> Vec<u8> {
    pages(7, &headers(nature, &[]), packets, each).concat()
}

/// A stream on pages with so many segments, wherever the packets end. The headers have
/// pages of their own.
pub fn fill(nature: Nature, packets: &[Packet], segments: usize) -> Vec<u8> {
    let mut writer = Writer::new(7);
    let mut bytes = writer.headers(&headers(nature, &[]));
    let all: Vec<_> = packets
        .iter()
        .enumerate()
        .flat_map(|(number, packet)| {
            let count = packet.bytes.len() / 255 + 1;
            (0..count).map(move |part| (number, part, part + 1 == count))
        })
        .collect();
    let mut parts = all.chunks(segments).peekable();
    while let Some(some) = parts.next() {
        let mut bodies: Vec<&[u8]> = Vec::new();
        for group in some.chunk_by(|one, other| one.0 == other.0) {
            let (number, first, _) = group[0];
            let whole = &packets[number].bytes[first * 255..];
            bodies.push(&whole[..whole.len().min(group.len() * 255)]);
        }
        let ended = some.iter().rev().find(|part| part.2);
        let granule = ended.map_or(-1, |part| packets[part.0].granule);
        let flags = if some[0].1 > 0 { GOES_ON } else { 0 };
        let flags = flags | if parts.peek().is_none() { LAST } else { 0 };
        let open = some.last().is_some_and(|last| !last.2);
        bytes.extend(writer.page(flags, granule, &bodies, open));
    }
    bytes
}

/// Several streams at the same time. First come the first pages of all, then the other
/// headers, and then the media in the order of the time.
fn mix(streams: &[Stream], each: usize) -> Vec<u8> {
    let (mut first, mut rest, mut media) = (Vec::new(), Vec::new(), Vec::new());
    for (serial, (nature, headers, packets)) in (1..).zip(streams) {
        let mut pages = pages(serial, headers, packets, each).into_iter();
        first.extend(pages.next());
        rest.extend(pages.next());
        for (some, page) in packets.chunks(each).zip(pages) {
            media.push((
                some.last()
                    .map(|p| (p.time + p.lasts) as f64 / scale(*nature)),
                page,
            ));
        }
    }
    media.sort_by(|one, other| one.0.partial_cmp(&other.0).unwrap());
    let media = media.into_iter().map(|(_, page)| page);
    first
        .into_iter()
        .chain(rest)
        .chain(media)
        .collect::<Vec<_>>()
        .concat()
}

fn plain(nature: Nature, count: usize, size: usize) -> Stream {
    let size = |number: usize| size / 2 + number * 71 % size;
    (nature, headers(nature, &[]), song(nature, count, size))
}

/// A first page with this packet, and another one of the same stream.
fn strange(serial: u32, packet: &[u8]) -> [Vec<u8>; 2] {
    [
        page(FIRST, 0, (serial, 0), &[packet], false),
        page(LAST, 500, (serial, 1), &[&[0x33; 90]], false),
    ]
}

/// Several streams one after the other, and what a reader should say about all of them.
fn chain(links: &[Stream], each: usize) -> (Vec<u8>, Vec<Packet>) {
    let (mut bytes, mut all, mut from) = (Vec::new(), Vec::new(), 0);
    for (serial, (nature, headers, packets)) in (1..).zip(links) {
        bytes.extend(pages(serial, headers, packets, each).concat());
        let mut later = told(packets);
        if *nature == Nature::Vorbis && serial > 1 {
            // The first packet gives no sound, and takes a sample from the second one.
            if let [first, second, ..] = &mut later[..] {
                (first.time, first.lasts) = (second.time, 1);
                (second.time, second.lasts) = (second.time + 1, second.lasts - 1);
            } else {
                later.clear();
            }
        }
        all.extend(later.into_iter().map(|packet| Packet {
            time: packet.time + from,
            ..packet
        }));
        from += packets.last().map_or(0, |last| last.time + last.lasts);
    }
    (bytes, all)
}

/// Move the numbers of all streams.
fn renumber(file: &mut [u8], by: u32) {
    let mut at = 0;
    while at < file.len() {
        let count = usize::from(file[at + 26]);
        let body: usize = file[at + 27..][..count]
            .iter()
            .map(|&lace| usize::from(lace))
            .sum();
        let page = &mut file[at..][..27 + count + body];
        let serial = u32::from_le_bytes(page[14..18].try_into().unwrap());
        page[14..18].copy_from_slice(&(serial + by).to_le_bytes());
        seal(page);
        at += page.len();
    }
}

pub fn opening(size: u64) -> Opening {
    let mut opening = Opening::new(size);
    opening.alone();
    opening.equipped();
    opening
}

fn try_open(bytes: &[u8]) -> Option<File> {
    file::open_only(bytes)
}

pub fn open(bytes: &[u8]) -> File {
    try_open(bytes).expect("a file that this reader understands")
}

/// Let its cursors see so little at once that they have to search in a short file as well.
fn narrow(mut file: File, amount: u64) -> File {
    if let Format::Ogg(ogg) = &mut file.format {
        ogg.amount = amount;
    }
    file
}

/// Whole packets, put together from all parts.
fn whole(samples: &[Sample], bytes: &[u8]) -> Vec<Packet> {
    let mut all: Vec<Packet> = Vec::new();
    let mut more = false;
    for sample in samples {
        let data = &bytes[sample.offset as usize..][..sample.size as usize];
        let packet = Packet {
            bytes: data.to_vec(),
            granule: 0,
            time: sample.time,
            lasts: sample.duration as i64,
            key: sample.key,
        };
        match all.last_mut().filter(|_| more) {
            Some(last) => {
                last.bytes.extend(data);
                let same = (last.time, last.lasts, last.key);
                assert_eq!(same, (packet.time, packet.lasts, packet.key));
            }
            None => all.push(packet),
        }
        more = sample.more;
    }
    assert!(!more, "a packet without its end");
    all
}

/// What a track has from a moment on.
fn read(file: &File, bytes: &[u8], track: usize, seconds: f64) -> Vec<Packet> {
    whole(&file::samples(file, bytes, track, seconds), bytes)
}

/// The same without the positions, which a reader does not tell.
fn told(packets: &[Packet]) -> Vec<Packet> {
    let told = packets.iter().cloned();
    let told = told.map(|packet| Packet {
        granule: 0,
        ..packet
    });
    told.collect()
}

fn scale(nature: Nature) -> f64 {
    match nature {
        Nature::Speex => 16_000.,
        Nature::Theora => 25.,
        _ => 48_000.,
    }
}

/// Where the last packet ends, in seconds.
pub fn end(nature: Nature, packets: &[Packet]) -> f64 {
    let last = packets.last().map_or(0, |last| last.time + last.lasts);
    last as f64 / scale(nature)
}

/// What a seek should give: some sound for the decoder to settle, or the last picture that
/// needs no other one.
fn from(nature: Nature, packets: &[Packet], seconds: f64) -> &[Packet] {
    let first = if nature == Nature::Theora {
        let time = (seconds.max(0.) * scale(nature) + 1e-6) as i64;
        packets.iter().rposition(|p| p.key && p.time <= time)
    } else {
        let time = ((seconds - 0.1) * scale(nature)).floor() as i64;
        packets
            .iter()
            .position(|p| time <= 0 || p.time + p.lasts > time)
    };
    &packets[first.unwrap_or(packets.len())..]
}

/// The packets that a decoder still gets if some are missing. In Vorbis the length of a
/// packet depends on the one before it.
fn without(nature: Nature, packets: &[Packet], lost: Range<usize>) -> Vec<Packet> {
    let mut left = told(packets);
    left.drain(lost.clone());
    if nature == Nature::Vorbis
        && let Some(next) = left.get_mut(lost.start)
    {
        let block = |packet: &Packet| if packet.bytes[0] & 2 != 0 { 2048 } else { 256 };
        let end = next.time + next.lasts;
        let before = lost
            .start
            .checked_sub(1)
            .map(|before| block(&packets[before]));
        next.lasts = (before.unwrap_or(256) + block(next)) / 4;
        next.time = end - next.lasts;
    }
    left
}

#[test]
fn only_a_host_that_is_alone_and_has_decoders_gets_a_file() {
    let bytes = record(Nature::Opus, &song(Nature::Opus, 50, |_| 100), 10);
    for (alone, equipped) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut opening = Opening::new(bytes.len() as u64);
        if alone {
            opening.alone();
        }
        if equipped {
            opening.equipped();
        }
        let format = file::finish(opening, &bytes).map(|file| file.format());
        assert_eq!(format, (alone && equipped).then_some("ogg"));
    }
    assert!(
        !file::is_known_alone(&bytes) && file::is_live(&bytes),
        "it can be a station that never ends"
    );
}

#[test]
fn every_packet_has_its_time() {
    for nature in ALL {
        let packets = song(nature, 100, |number| number * 37 % 700);
        for each in [1, 7, 50, 100] {
            let bytes = record(nature, &packets, each);
            let file = open(&bytes);
            let about = file.about();
            assert_eq!((about.origin, about.tracks.len()), (0., 1));
            assert_eq!(about.duration, end(nature, &packets), "{nature:?}");
            let (_, track) = nature.read(&headers(nature, &[])).unwrap();
            assert_eq!(about.tracks[0].config, track.config);
            assert_eq!(read(&file, &bytes, 0, 0.), told(&packets), "{nature:?}");
        }
    }
}

#[test]
fn the_end_of_a_stream_cuts_its_last_packet() {
    for nature in [Nature::Vorbis, Nature::Opus, Nature::Flac, Nature::Speex] {
        let mut packets = song(nature, 40, |_| 100);
        let last = &mut packets[39];
        (last.granule, last.lasts) = (last.granule - 50, last.lasts - 50);
        for each in [1, 8, 40] {
            let bytes = record(nature, &packets, each);
            let file = open(&bytes);
            assert_eq!(file.about().duration, end(nature, &packets));
            assert_eq!(read(&file, &bytes, 0, 0.), told(&packets), "{nature:?}");
        }
    }
}

#[test]
fn a_long_packet_comes_in_parts() {
    for nature in [Nature::Flac, Nature::Theora] {
        let packets = song(nature, 24, |number| {
            [100, 200_000, 65_025, 254, 255][number % 5]
        });
        let mut writer = Writer::new(7);
        let mut bytes = writer.headers(&headers(nature, &[]));
        for packet in &packets {
            bytes.extend(writer.long(packet));
        }
        let file = open(&bytes);
        let samples = file::samples(&file, &bytes, 0, 0.);
        assert!(samples.len() > packets.len() + 10);
        assert!(samples.iter().all(|sample| sample.size <= 255 * 255));
        assert_eq!(whole(&samples, &bytes), told(&packets));
        // A search can begin within such a packet.
        for step in 0..12 {
            let at = end(nature, &packets) * f64::from(step) / 12.;
            let expected = told(from(nature, &packets, at));
            assert!(read(&file, &bytes, 0, at) == expected, "{nature:?} at {at}");
        }
    }
}

#[test]
fn packets_can_cross_pages_anywhere() {
    for nature in ALL {
        let packets = song(nature, 150, |number| {
            [90, 700, 255, 1300, 509, 510][number * 7 % 6]
        });
        for segments in [1, 2, 3, 5, 8, 255] {
            let bytes = fill(nature, &packets, segments);
            let files = [open(&bytes), narrow(open(&bytes), 2_000)];
            for file in &files {
                let all = read(file, &bytes, 0, 0.);
                assert_eq!(all, told(&packets), "{nature:?} {segments}");
                for step in 0..15 {
                    let at = end(nature, &packets) * f64::from(step) / 15. + 0.001;
                    let expected = told(from(nature, &packets, at));
                    let found = read(file, &bytes, 0, at);
                    assert!(found == expected, "{nature:?} {segments} at {at}");
                }
            }
        }
    }
}

#[test]
fn the_media_can_begin_behind_the_headers_on_their_page() {
    for nature in ALL {
        let packets = song(nature, 30, |_| 100);
        let headers = headers(nature, &[]);
        let mut writer = Writer::new(7);
        let mut bytes = writer.page(FIRST, 0, &[&headers[0]], false);
        let both = headers[1..].iter().map(Vec::as_slice);
        let both: Vec<_> = both
            .chain(packets[..5].iter().map(|p| &p.bytes[..]))
            .collect();
        bytes.extend(writer.page(0, packets[4].granule, &both, false));
        let rest: Vec<_> = packets[5..].iter().map(|p| &p.bytes[..]).collect();
        bytes.extend(writer.page(LAST, packets[29].granule, &rest, false));
        let file = open(&bytes);
        assert_eq!(read(&file, &bytes, 0, 0.), told(&packets), "{nature:?}");
    }
}

#[test]
fn a_seek_gives_the_rest_of_the_whole() {
    for nature in ALL {
        // Loud and quiet parts, so that the bytes tell little about the time.
        let packets = song(nature, 3_000, |number| match number / 350 % 3 {
            0 => 10,
            1 => 900,
            _ => 90 + number * 31 % 200,
        });
        let bytes = record(nature, &packets, 23);
        let end = end(nature, &packets);
        // A look can also be shorter than a page.
        for file in [open(&bytes), narrow(open(&bytes), 3_000)] {
            for step in -1..=25 {
                let at = end * f64::from(step) / 23. + 0.003;
                let expected = told(from(nature, &packets, at));
                // Behind the end there is still the last picture, and no sound.
                assert_eq!(
                    expected.is_empty(),
                    at > end + 0.1 && nature != Nature::Theora
                );
                assert!(read(&file, &bytes, 0, at) == expected, "{nature:?} at {at}");
            }
        }
    }
}

#[test]
fn an_empty_packet_shows_the_picture_before_it_for_longer() {
    let mut packets = song(Nature::Theora, 60, |_| 100);
    for number in [1, 2, 5, 13, 14, 15, 25, 26, 27, 28, 29, 30, 59] {
        packets[number].bytes.clear();
    }
    let mut left: Vec<Packet> = Vec::new();
    for packet in told(&packets) {
        match left.last_mut().filter(|_| packet.bytes.is_empty()) {
            Some(before) => before.lasts += 1,
            None => left.push(packet),
        }
    }
    for each in [1, 7, 60] {
        let bytes = record(Nature::Theora, &packets, each);
        let file = open(&bytes);
        assert_eq!(read(&file, &bytes, 0, 0.), left);
        for picture in 0..60 {
            let at = f64::from(picture) / 25. + 0.001;
            let expected = from(Nature::Theora, &left, at);
            assert_eq!(read(&file, &bytes, 0, at), expected, "{picture}");
        }
    }
}

#[test]
fn nothing_is_shown_before_the_first_independent_picture() {
    let packets = song(Nature::Theora, 60, |_| 100);
    let all = pages(7, &headers(Nature::Theora, &[]), &packets, 5);
    // It begins with the last two pictures of a group.
    let bytes = [all[..2].concat(), all[4..].concat()].concat();
    let file = open(&bytes);
    assert_eq!(file.about().origin, 0.4);
    for (at, first) in [
        (0., 12),
        (0.4, 12),
        (0.45, 12),
        (0.5, 12),
        (0.95, 12),
        (0.97, 24),
    ] {
        assert_eq!(read(&file, &bytes, 0, at), told(&packets[first..]), "{at}");
    }
}

#[test]
fn a_stream_from_a_broadcast_begins_where_it_was_cut() {
    for nature in ALL {
        let packets = song(nature, 200, |_| 100);
        let all = pages(7, &headers(nature, &[]), &packets, 12);
        // The headers, and then the pages after some that were left out.
        let bytes = [all[..2].concat(), all[6..].concat()].concat();
        let file = open(&bytes);
        let about = file.about();
        let mut expected = without(nature, &packets, 0..48);
        if nature == Nature::Theora {
            // Nothing can be seen before the next independent picture.
            assert!(packets[48].key);
        }
        let first = expected[0].clone();
        let skip = match nature {
            // It settles the decoder.
            Nature::Opus => SKIP,
            // It gives nothing without the one before it.
            Nature::Vorbis => first.lasts,
            _ => 0,
        };
        let origin = (first.time + skip) as f64 / scale(nature);
        assert!((about.origin - origin).abs() < 1e-9, "{nature:?}");
        assert!(origin > 0. && about.origin + about.duration <= end(nature, &packets) + 1e-9);
        assert!(about.origin + about.duration >= end(nature, &packets) - 1e-9);
        assert_eq!(read(&file, &bytes, 0, 0.), expected, "{nature:?}");
        let at = origin + 0.5 * about.duration;
        expected.retain(|packet| from(nature, &packets, at)[0].time <= packet.time);
        assert_eq!(read(&file, &bytes, 0, at), expected, "{nature:?}");
    }
}

#[test]
fn a_file_that_was_cut_off_ends_with_its_last_page() {
    for nature in ALL {
        let packets = song(nature, 100, |_| 120);
        let all = pages(7, &headers(nature, &[]), &packets, 10);
        let bytes = all.concat();
        let last = all.last().unwrap().len();
        for missing in [1, last - 1, last, last + 1] {
            let bytes = &bytes[..bytes.len() - missing];
            let left = if missing > last { 80 } else { 90 };
            let file = open(bytes);
            assert_eq!(file.about().duration, end(nature, &packets[..left]));
            assert_eq!(read(&file, bytes, 0, 0.), told(&packets[..left]));
        }
    }
}

#[test]
fn notes_behind_the_last_page_do_not_hide_it() {
    let packets = song(Nature::Opus, 2000, |_| 100);
    let bytes = record(Nature::Opus, &packets, 50);
    for size in [1, 128, 60_000, 70_000, 900_000] {
        let bytes = [&bytes[..], &vec![b'O'; size]].concat();
        let file = open(&bytes);
        assert_eq!(file.about().duration, end(Nature::Opus, &packets), "{size}");
        assert_eq!(read(&file, &bytes, 0, 0.), told(&packets), "{size}");
    }
    // Behind so many the length cannot be known for little.
    let bytes = [&bytes[..], &vec![b'O'; 2_000_000]].concat();
    assert!(try_open(&bytes).is_none());
}

#[test]
fn what_lies_between_pages_does_not_matter() {
    let packets = song(Nature::Opus, 60, |number| 100 + number);
    let all = pages(7, &headers(Nature::Opus, &[]), &packets, 10);
    let garbage = [&b"OggS\0 OggS OggS\0"[..], &[0xff; 5000], b"Ogg"].concat();
    let (first, rest) = all.split_first().unwrap();
    let bytes = [&first[..], &garbage, &rest.join(&garbage[..])].concat();
    let file = open(&bytes);
    for seconds in [0., 0.7] {
        let expected = told(from(Nature::Opus, &packets, seconds));
        assert_eq!(read(&file, &bytes, 0, seconds), expected);
    }
}

#[test]
fn a_lost_page_costs_only_what_was_on_it() {
    for nature in ALL {
        let packets = song(nature, 60, |number| 100 + number);
        let all = pages(7, &headers(nature, &[]), &packets, 10);
        let expected = without(nature, &packets, 20..30);
        let (before, rest) = all.split_at(4);
        let [page, after @ ..] = rest else {
            panic!("the fifth page");
        };
        let mut damaged = page.clone();
        damaged[300] ^= 4;
        for instead in [&[][..], &damaged, &page[..page.len() - 1], &page[9..]] {
            let bytes = [&before.concat()[..], instead, &after.concat()].concat();
            let file = open(&bytes);
            assert_eq!(file.about().duration, end(nature, &packets));
            assert_eq!(read(&file, &bytes, 0, 0.), expected, "{nature:?}");
        }
    }
}

#[test]
fn a_seek_goes_further_back_if_the_picture_that_it_needs_is_lost() {
    let packets = song(Nature::Theora, 600, |_| 300);
    // Every twelfth picture needs no other one, and every third page begins with one.
    let whole = pages(7, &headers(Nature::Theora, &[]), &packets, 4);
    let lost = |groups: &[usize]| {
        let (mut pages, mut left) = (whole.clone(), told(&packets));
        for group in groups.iter().rev() {
            pages.remove(2 + 3 * group);
            left.drain(12 * group..12 * group + 4);
        }
        (pages.concat(), left)
    };
    for groups in [&[20][..], &[20, 21, 22], &[49], &[1], &[47, 48, 49]] {
        let (bytes, left) = lost(groups);
        let last = 12 * groups[groups.len() - 1];
        for file in [open(&bytes), narrow(open(&bytes), 2_000)] {
            for number in [last - 1, last, last + 5, last + 11, last + 12] {
                let at = number as f64 / 25.;
                let expected = from(Nature::Theora, &left, at);
                assert_eq!(read(&file, &bytes, 0, at), expected, "{groups:?} {number}");
            }
        }
    }
    // It does not go back forever. Then it starts with the next one.
    let (bytes, left) = lost(&[20, 21, 22, 23, 24, 25, 26, 27]);
    for file in [open(&bytes), narrow(open(&bytes), 2_000)] {
        let expected = from(Nature::Theora, &left, 28. * 12. / 25.);
        assert_eq!(read(&file, &bytes, 0, 27.5 * 12. / 25.), expected);
    }
}

#[test]
fn a_packet_on_a_lost_page_is_lost_as_a_whole() {
    let packets = song(Nature::Flac, 5, |_| 160_000);
    let mut writer = Writer::new(7);
    let head = writer.headers(&headers(Nature::Flac, &[]));
    // Each packet lies on three pages.
    let bodies: Vec<_> = packets.iter().map(|packet| writer.long(packet)).collect();
    let page = 27 + 255 + 255 * 255;
    for lost in 0..3 {
        let mut third = bodies[2].clone();
        third.drain(lost * page..third.len().min((lost + 1) * page));
        let parts = [
            &head, &bodies[0], &bodies[1], &third, &bodies[3], &bodies[4],
        ];
        let bytes = parts.map(Vec::as_slice).concat();
        let file = open(&bytes);
        let expected = without(Nature::Flac, &packets, 2..3);
        assert_eq!(read(&file, &bytes, 0, 0.), expected);
    }
}

#[test]
fn headers_that_are_damaged_or_missing_are_refused() {
    for nature in ALL {
        let packets = song(nature, 50, |_| 100);
        let all = pages(7, &headers(nature, &[]), &packets, 10);
        assert!(try_open(&all.concat()).is_some());
        // Without the comments, the other pages cannot be told from headers.
        let bytes = [&all[..1], &all[2..]].concat().concat();
        assert!(try_open(&bytes).is_none(), "{nature:?}");
        assert!(
            try_open(&all[1..].concat()).is_none(),
            "it begins within a stream"
        );
        assert!(
            try_open(&all[..2].concat()).is_none(),
            "it has only headers"
        );
        assert!(try_open(&all[..1].concat()).is_none());
        let twice = [&all[..1], &all[..]].concat().concat();
        assert!(try_open(&twice).is_none(), "two streams with one number");
    }
    assert!(try_open(b"OggS\0").is_none());
    assert!(try_open(&[&b"OggS\0"[..], &[0; 5000]].concat()).is_none());
}

#[test]
fn a_film_has_several_streams() {
    let streams = [
        plain(Nature::Theora, 200, 3_000),
        plain(Nature::Vorbis, 700, 300),
        plain(Nature::Opus, 400, 200),
        plain(Nature::Flac, 60, 4_000),
        plain(Nature::Speex, 300, 60),
    ];
    let bytes = mix(&streams, 5);
    let file = open(&bytes);
    let about = file.about();
    let codecs: Vec<_> = about.tracks.iter().map(|track| track.codec).collect();
    assert_eq!(codecs, ["theora", "vorbis", "opus", "flac", "speex"]);
    let ends = streams
        .iter()
        .map(|(nature, _, packets)| end(*nature, packets));
    assert_eq!(about.duration, ends.fold(0., f64::max));
    for (index, (nature, _, packets)) in streams.iter().enumerate() {
        assert_eq!(read(&file, &bytes, index, 0.), told(packets));
        for step in 0..20 {
            let at = 0.41 * f64::from(step);
            let expected = told(from(*nature, packets, at));
            assert!(
                read(&file, &bytes, index, at) == expected,
                "{nature:?} at {at}"
            );
        }
    }
}

#[test]
fn a_stream_can_begin_long_after_the_others() {
    // It takes some megabytes of pictures to get to the first sound.
    let pictures = plain(Nature::Theora, 400, 14_000);
    for nature in ALL.into_iter().filter(|&nature| nature != Nature::Theora) {
        let (_, headers, mut packets) = plain(nature, 100, 200);
        let by = (13. * scale(nature)) as i64;
        for packet in &mut packets {
            (packet.time, packet.granule) = (packet.time + by, packet.granule + by);
        }
        let film = [pictures.clone(), (nature, headers, packets)];
        let bytes = mix(&film, 2);
        let file = open(&bytes);
        let about = file.about();
        let ends = film
            .iter()
            .map(|(nature, _, packets)| end(*nature, packets));
        let whole = (0., ends.fold(0., f64::max));
        assert_eq!((about.origin, about.duration), whole, "{nature:?}");
        assert_eq!(about.tracks.len(), 2, "{nature:?}");
        assert!(read(&file, &bytes, 0, 9.) == told(from(Nature::Theora, &film[0].2, 9.)));
        for at in [0., 6., 9., 12.9, 13.2, 14.1] {
            let expected = told(from(nature, &film[1].2, at));
            assert!(read(&file, &bytes, 1, at) == expected, "{nature:?} at {at}");
        }
    }
}

#[test]
fn a_stream_can_be_nowhere_but_in_the_middle() {
    // Neither the first megabyte nor the last one has any of it.
    let pictures = plain(Nature::Theora, 250, 14_000);
    for nature in ALL.into_iter().filter(|&nature| nature != Nature::Theora) {
        let (_, headers, mut packets) = plain(nature, 30, 200);
        let by = (5. * scale(nature)) as i64;
        for packet in &mut packets {
            (packet.time, packet.granule) = (packet.time + by, packet.granule + by);
        }
        let film = [pictures.clone(), (nature, headers, packets)];
        let bytes = mix(&film, 2);
        let file = open(&bytes);
        assert_eq!(file.about().tracks.len(), 2, "{nature:?}");
        assert_eq!(file.about().duration, 10., "{nature:?}");
        for at in [0., 2., 4.99, 5.1] {
            let expected = told(from(nature, &film[1].2, at));
            assert!(read(&file, &bytes, 1, at) == expected, "{nature:?} at {at}");
        }
        assert_eq!(read(&file, &bytes, 1, 8.), [], "{nature:?}");
    }
}

#[test]
fn a_stream_with_nothing_in_it_is_left_out() {
    for nature in ALL {
        let nothing = plain(nature, 0, 90);
        let film = [
            nothing.clone(),
            plain(Nature::Theora, 50, 900),
            plain(Nature::Opus, 90, 100),
        ];
        let bytes = mix(&film, 5);
        let file = open(&bytes);
        let codecs = file.about().tracks.iter().map(|track| track.codec);
        assert_eq!(codecs.collect::<Vec<_>>(), ["theora", "opus"], "{nature:?}");
        for (index, (_, _, packets)) in film[1..].iter().enumerate() {
            assert_eq!(read(&file, &bytes, index, 0.), told(packets), "{nature:?}");
        }
    }
}

#[test]
fn a_chain_can_begin_with_a_link_without_any_sound() {
    for nature in ALL {
        let nothing = plain(nature, 0, 90);
        // The end of a long one is not near its beginning.
        for (songs, size) in [(1, 90), (3, 90), (1, 14_000), (2, 14_000)] {
            let song = plain(nature, 200, size);
            let links = [vec![nothing.clone()], vec![song; songs]].concat();
            let (bytes, all) = chain(&links, 3);
            let file = open(&bytes);
            assert_eq!(file.about().tracks.len(), 1, "{nature:?}");
            assert_eq!(file.about().duration, end(nature, &all), "{nature:?}");
            assert_eq!(read(&file, &bytes, 0, 0.).len(), all.len(), "{nature:?}");
        }
    }
}

#[test]
fn a_crowd_of_streams_does_not_keep_the_opening_busy() {
    let film = [
        plain(Nature::Theora, 50, 900),
        plain(Nature::Opus, 100, 100),
    ];
    let mut bytes = mix(&film, 5);
    // Each of these pages is of another stream. The last one belongs to the film again, so
    // the end of the other track has to be behind them.
    for serial in 100..36_000 {
        bytes.extend(page(0, 1, (serial, 0), &[b""], false));
    }
    bytes.extend(page(LAST, 96_000, (2, 22), &[&[0xfc, 1]], false));
    // Other programs can need the processor as well, so one of a few tries has to be quick.
    let is_quick = |_| {
        let begin = std::time::Instant::now();
        open(&bytes);
        begin.elapsed().as_secs() < 1
    };
    assert!((0..5).any(is_quick));
    let file = open(&bytes);
    assert_eq!(file.about().duration, 2.);
    for (index, (_, _, packets)) in film.iter().enumerate() {
        assert_eq!(read(&file, &bytes, index, 0.), told(packets));
    }
}

#[test]
fn a_track_can_have_a_language() {
    let mut film = [
        plain(Nature::Theora, 50, 900),
        plain(Nature::Vorbis, 100, 100),
        plain(Nature::Vorbis, 100, 100),
    ];
    film[1].1 = headers(Nature::Vorbis, &[("LANGUAGE", b"pt-BR")]);
    film[2].1 = headers(Nature::Vorbis, &[("LANGUAGE", b"none of this")]);
    let file = open(&mix(&film, 5));
    let languages = file.about().tracks.iter().map(|track| &*track.language);
    assert_eq!(languages.collect::<Vec<_>>(), ["", "pt-BR", ""]);
}

#[test]
fn a_cover_can_lie_on_many_pages() {
    let image = [b"\xff\xd8\xff\xe0", &[0x5a; 300_000][..]].concat();
    let picture = block(3, &image);
    let cover = base64::encode(&picture);
    let comments: [(&str, &[u8]); 5] = [
        ("TITLE", b"Night"),
        ("METADATA_BLOCK_PICTURE", cover.as_bytes()),
        ("ARTIST", b"Ada"),
        ("CHAPTER001", b"00:00:00.500"),
        ("CHAPTER001NAME", b"Later"),
    ];
    for nature in ALL {
        let packets = song(nature, 100, |_| 100);
        let mut all = headers(nature, &comments);
        if nature == Nature::Flac {
            // A block of its own is the usual place for it.
            let size = (picture.len() as u32 | 0x0600_0000).to_be_bytes();
            all = headers(
                nature,
                &[comments[0], comments[2], comments[3], comments[4]],
            );
            all[0][8] = 2;
            all.insert(1, [&size[..], &picture].concat());
        }
        let mut writer = Writer::new(7);
        let mut bytes = writer.page(FIRST, 0, &[&all[0]], false);
        for header in &all[1..] {
            bytes.extend(writer.long(&Packet {
                bytes: header.clone(),
                granule: 0,
                time: 0,
                lasts: 0,
                key: true,
            }));
        }
        for packet in &packets {
            bytes.extend(writer.long(packet));
        }
        let file = open(&bytes);
        let about = file.about();
        let text = [("title", "Night".to_owned()), ("artist", "Ada".to_owned())];
        assert_eq!(about.tags.text, text);
        assert!(about.picture.as_ref() == Some(&image), "{nature:?}");
        assert!(about.cover.is_none(), "it is no part of the file");
        let chapters = about.chapters.iter();
        let chapters: Vec<_> = chapters.map(|c| (&*c.title, c.start, c.end)).collect();
        assert_eq!(chapters, [("Later", 0.5, end(nature, &packets))]);
        assert!(about.tracks[0].config.len() < 1_000);
        assert_eq!(read(&file, &bytes, 0, 0.), told(&packets));
    }
}

#[test]
fn streams_without_sound_or_pictures_are_passed_over() {
    let packets = song(Nature::Opus, 100, |_| 100);
    let mut all = pages(7, &headers(Nature::Opus, &[]), &packets, 10);
    for (serial, name) in (20..).zip([
        &b"fishead\0\x03\0\0\0"[..],
        b"\x80kate\0\0\0",
        b"CMML\0",
        b"",
    ]) {
        let [first, other] = strange(serial, name);
        all.insert(0, first);
        all.insert(8, other);
    }
    let bytes = all.concat();
    let file = open(&bytes);
    assert_eq!(file.about().tracks.len(), 1);
    assert_eq!(read(&file, &bytes, 0, 0.), told(&packets));
    // There is nothing to play without the others.
    assert!(try_open(&strange(1, b"fishead\0\x03\0\0\0").concat()).is_none());
}

#[test]
fn sound_in_an_unknown_codec_is_listed_and_unknown_pictures_are_not() {
    let packets = song(Nature::Opus, 100, |_| 100);
    let all = pages(7, &headers(Nature::Opus, &[]), &packets, 10);
    let with = |name: &[u8]| {
        let [first, other] = strange(1, name);
        [&first[..], &all[0], &other, &all[1..].concat()].concat()
    };
    for name in [
        &b"CELT    "[..],
        b"PCM     ",
        b"\x01audio\0\0\0",
        b"fLaC\0\0\0\x22",
    ] {
        let bytes = with(name);
        let file = open(&bytes);
        let codecs: Vec<_> = file
            .about()
            .tracks
            .iter()
            .map(|track| track.codec)
            .collect();
        assert_eq!(codecs, ["", "opus"]);
        assert!(file.seek(0, 0.).is_none(), "nobody could decode it");
        assert_eq!(read(&file, &bytes, 1, 0.), told(&packets));
        // On its own there is nothing to play in it.
        assert!(try_open(&strange(1, name).concat()).is_none());
    }
    for name in [
        &b"BBCD\0\0\0\0\x0d"[..],
        b"OVP80\x01\x01\0",
        b"\x01video\0\0\0",
    ] {
        assert!(try_open(&with(name)).is_none());
    }
}

#[test]
fn each_link_of_a_chain_begins_when_the_one_before_it_ends() {
    for nature in ALL {
        for (each, sizes) in [(3, 40), (20, 700), (20, 3)] {
            let links = [300, 1, 450, 7, 40].map(|count| plain(nature, count, sizes));
            let (bytes, all) = chain(&links, each);
            let file = open(&bytes);
            let about = file.about();
            assert_eq!((about.tracks.len(), about.origin), (1, 0.));
            assert_eq!(about.duration, end(nature, &all), "{nature:?}");
            assert_eq!(read(&file, &bytes, 0, 0.), all, "{nature:?}");
        }
    }
}

#[test]
fn a_link_without_any_sound_is_passed_over() {
    for nature in ALL {
        for counts in [&[90, 0, 40][..], &[90, 0, 0, 40], &[90, 40, 0], &[90, 0]] {
            let links: Vec<_> = counts.iter().map(|&n| plain(nature, n, 90)).collect();
            let (bytes, all) = chain(&links, 7);
            let file = open(&bytes);
            assert_eq!(file.about().duration, end(nature, &all), "{nature:?}");
            assert_eq!(read(&file, &bytes, 0, 0.), all, "{nature:?} {counts:?}");
        }
        // Some writers end each stream with a page that has nothing on it.
        let (_, headers, packets) = plain(nature, 40, 90);
        let nothing = [
            pages(8, &headers, &[], 7).concat(),
            page(LAST, 0, (8, 2), &[], false),
        ];
        let song = |serial: u32| pages(serial, &headers, &packets, 7).concat();
        let file = [song(7), nothing.concat(), song(9)].concat();
        assert_eq!(read(&open(&file), &file, 0, 0.).len(), 80, "{nature:?}");
    }
}

#[test]
fn a_seek_finds_its_link() {
    for nature in ALL {
        let links = [900, 300, 1200].map(|count| plain(nature, count, 200));
        let (bytes, all) = chain(&links, 20);
        let file = open(&bytes);
        let (mut first, mut begin) = (0, 0.);
        for (_, _, packets) in &links {
            let lasts = end(nature, packets);
            for step in 0..15 {
                let at = lasts * f64::from(step) / 15. + 0.002;
                let within = from(nature, packets, at);
                // Nothing of the link before it helps its decoder.
                let expected = &all[first + packets.len() - within.len()..];
                assert_eq!(
                    read(&file, &bytes, 0, begin + at),
                    expected,
                    "{nature:?} {at}"
                );
            }
            first += packets.len();
            begin += lasts;
        }
    }
}

/// The time of each sample from a moment on that begins another recording.
fn borders(file: &File, bytes: &[u8], seconds: f64) -> Vec<i64> {
    let mut cursor = file.seek(0, seconds).unwrap();
    let mut found = Vec::new();
    loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => cursor.provide(part(bytes, offset, count)),
            Step::Done(Some(sample)) if cursor.begins() => found.push(sample.time),
            Step::Done(Some(_)) => {}
            Step::Done(None) => return found,
        }
    }
}

#[test]
fn a_decoder_starts_anew_with_each_link() {
    for nature in ALL {
        // The last picture of a link waits for a repetition of it.
        let links = [90, 30, 60].map(|count| plain(nature, count, 200));
        let (bytes, all) = chain(&links, 7);
        let file = open(&bytes);
        let firsts = [all[90].time, all[120].time];
        assert_eq!(borders(&file, &bytes, 0.), firsts, "{nature:?}");
        // It is the same for whoever begins right there, and not for those behind it.
        let second = end(nature, &links[0].2) + 0.001;
        assert_eq!(borders(&file, &bytes, second), firsts);
        let within = second + 0.7 * end(nature, &links[1].2);
        assert_eq!(borders(&file, &bytes, within), firsts[1..]);
    }
}

#[test]
fn a_chain_plays_without_the_links_that_its_decoder_cannot_play() {
    let opus = plain(Nature::Opus, 100, 100);
    let other = plain(Nature::Vorbis, 100, 100);
    let mut mono = opus.clone();
    mono.1[0] = opus_head(1, 312);
    let check = |bytes: &[u8], count: usize| {
        let file = open(bytes);
        let (_, all) = chain(&vec![opus.clone(); count], 10);
        assert_eq!(file.about().duration, end(Nature::Opus, &all));
        assert_eq!(read(&file, bytes, 0, 0.), all);
        let last = all.len() - 40;
        let seconds = all[last].time as f64 / scale(Nature::Opus);
        let rest = read(&file, bytes, 0, seconds + 0.1);
        assert_eq!(rest, all[all.len() - rest.len()..]);
        assert!((40..50).contains(&rest.len()), "{}", rest.len());
    };
    let of = |links: &[&Stream]| {
        let links: Vec<_> = links.iter().map(|&link| link.clone()).collect();
        chain(&links, 10).0
    };
    check(&of(&[&opus, &opus]), 2);
    check(&of(&[&opus, &other]), 1);
    check(&of(&[&opus, &mono, &other]), 1);
    check(&of(&[&opus, &opus, &mono, &opus]), 3);
    check(&of(&[&opus, &mono, &opus, &other, &mono, &opus]), 3);
    // One that this reader does not know, or that lost its headers and more.
    let single = of(&[&opus]);
    let late = pages(9, &opus.1, &opus.2, 10);
    let more = pages(10, &opus.1, &opus.2, 10).concat();
    let hole = [&[0; 100_000][..], &late[6..].concat()].concat();
    let all = [
        strange(9, b"CELT    ").concat(),
        late[1..].concat(),
        late[2..].concat(),
        hole,
    ];
    check(&[&single[..], &late.concat()].concat(), 2);
    for damaged in all {
        check(&[&single[..], &damaged].concat(), 1);
        check(&[&single[..], &damaged, &more].concat(), 2);
    }
}

#[test]
fn a_film_in_a_chain_is_not_played() {
    let opus = plain(Nature::Opus, 100, 100);
    let (single, all) = chain(std::slice::from_ref(&opus), 10);
    let film = mix(&[plain(Nature::Theora, 50, 900), opus.clone()], 5);
    let film_of = |serial: u32| {
        let mut film = film.clone();
        renumber(&mut film, serial);
        film
    };
    assert!(try_open(&film_of(40)).is_some());
    assert!(try_open(&[&film_of(40)[..], &single].concat()).is_none());
    assert!(try_open(&[film_of(40), film_of(50)].concat()).is_none());
    // A song before it plays alone.
    let bytes = [&single[..], &film_of(40)].concat();
    assert_eq!(read(&open(&bytes), &bytes, 0, 0.), all);
}

#[test]
fn a_stream_ends_where_another_one_takes_its_number() {
    let packets = song(Nature::Opus, 100, |_| 100);
    let bytes = record(Nature::Opus, &packets, 10);
    let twice = [&bytes[..], &bytes].concat();
    let file = open(&twice);
    assert_eq!(read(&file, &twice, 0, 0.), told(&packets));
}

/// The bytes that a reader asks for. It never wants nothing, or something behind the end.
fn part(bytes: &[u8], offset: u64, count: usize) -> &[u8] {
    assert!((1..=READ).contains(&count) && offset + count as u64 <= bytes.len() as u64);
    &bytes[offset as usize..][..count]
}

/// Read a file as a host does, and look for anything that a reader must never do.
fn exercise(bytes: &[u8]) {
    let mut opening = opening(bytes.len() as u64);
    let (mut step, mut reads) = (opening.start(), 0);
    let file = loop {
        match step {
            Step::Read { offset, count } => step = opening.provide(part(bytes, offset, count)),
            Step::Done(file) => break file,
        }
        reads += 1;
        assert!(reads < 300, "opening never ends");
    };
    let Some(file) = file else {
        return;
    };
    let about = file.about();
    assert!(about.duration > 0. && about.duration.is_finite() && about.origin.is_finite());
    follow(&file, bytes, &[0., 1e9]);
    // A look sees a few pages, or less than one.
    let file = narrow(file, 500);
    follow(&file, bytes, &[0.7]);
    follow(&narrow(file, 90), bytes, &[0.3]);
}

/// Read every track from these moments on.
fn follow(file: &File, bytes: &[u8], moments: &[f64]) {
    for (index, track) in file.about().tracks.iter().enumerate() {
        for &seconds in moments {
            let Some(mut cursor) = file.seek(index, seconds) else {
                continue;
            };
            let (mut found, mut reads) = (0, 0);
            while found < 1000 {
                match file.next(&mut cursor) {
                    Step::Read { offset, count } => {
                        cursor.provide(part(bytes, offset, count));
                        reads += 1;
                        let most = 100 + bytes.len() / 10;
                        assert!(reads < most, "a cursor never finds the next sample");
                    }
                    Step::Done(None) => break,
                    Step::Done(Some(sample)) => {
                        part(bytes, sample.offset, sample.size as usize);
                        assert!(sample.duration > 0 && track.seconds(sample.time).is_finite());
                        found += 1;
                    }
                }
            }
        }
    }
}

/// Small files of every kind.
fn samples() -> Vec<Vec<u8>> {
    let short = |nature, count| {
        let (_, headers, packets) = plain(nature, count, 30);
        (nature, headers, packets)
    };
    let film = [short(Nature::Theora, 40), short(Nature::Vorbis, 80)];
    let links = [
        short(Nature::Opus, 40),
        short(Nature::Opus, 5),
        short(Nature::Opus, 30),
    ];
    let mut all = vec![mix(&film, 6), chain(&links, 6).0];
    for nature in [Nature::Vorbis, Nature::Flac, Nature::Speex] {
        all.push(record(nature, &short(nature, 40).2, 7));
    }
    all
}

/// Where each page begins.
fn places(file: &[u8]) -> Vec<usize> {
    let mut places = Vec::new();
    each(file, |page| places.push(page.at as usize));
    places
}

/// Correct the checksum of the page at the start. False if there is none.
fn resealed(bytes: &mut [u8]) -> bool {
    let laces = bytes
        .get(26)
        .and_then(|&count| bytes.get(27..27 + usize::from(count)));
    let size = laces.map(|laces| {
        let body: usize = laces.iter().map(|&lace| usize::from(lace)).sum();
        27 + laces.len() + body
    });
    let page = size.and_then(|size| bytes.get_mut(..size));
    page.map(seal).is_some()
}

#[test]
fn damaged_files_never_panic_or_run_away() {
    for good in samples() {
        exercise(&good);
        let places = places(&good);
        for end in (0..good.len()).step_by(29) {
            exercise(&good[..end]);
        }
        for at in 0..good.len() {
            let page = places[places.partition_point(|place| *place <= at) - 1];
            // The start of a page says the most.
            if at - page > 60 && at % 9 > 0 {
                continue;
            }
            for value in [0, 0xff, good[at] ^ 0x10] {
                let mut bad = good.clone();
                bad[at] = value;
                if at % 7 == 0 {
                    exercise(&bad);
                }
                // Whoever wrote such a page would give it the right checksum.
                if resealed(&mut bad[page..]) {
                    exercise(&bad);
                }
            }
        }
    }
}

#[test]
fn pages_in_any_order_never_panic_or_run_away() {
    let mut random = 7_u64;
    let mut below = |limit: usize| {
        // The numbers of a linear generator are good enough here.
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963);
        (random >> 33) as usize % limit
    };
    for good in samples() {
        let places = places(&good);
        let ends = places.iter().copied().skip(1).chain([good.len()]);
        let pages: Vec<_> = places.iter().copied().zip(ends).collect();
        for _ in 0..1500 {
            let mut order: Vec<_> = pages.clone();
            // The headers stay where they are most of the time.
            let first = if below(4) == 0 { 0 } else { 4 };
            for _ in 0..1 + below(6) {
                let any = |below: &mut dyn FnMut(usize) -> usize, count| first + below(count);
                let count = order.len() - first;
                let (one, other) = (any(&mut below, count), any(&mut below, count));
                match below(3) {
                    0 => order.swap(one, other),
                    1 => order.insert(one, order[other]),
                    _ if count > 1 => drop(order.remove(one)),
                    _ => {}
                }
            }
            let mut bad = Vec::new();
            for (place, (from, to)) in order.into_iter().enumerate() {
                let mut page = good[from..to].to_vec();
                match below(if place < first { 1000 } else { 12 }) {
                    // Another position, flag, stream or number.
                    0 => page[6 + below(8)] = below(256) as u8,
                    1 => page[5] ^= 1 << below(3),
                    2 => page[14] ^= 1 << below(3),
                    3 => page[18] ^= 1 << below(3),
                    _ => {}
                }
                seal(&mut page);
                bad.extend(page);
            }
            exercise(&bad);
        }
    }
}
