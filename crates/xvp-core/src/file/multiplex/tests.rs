//! What the tests of both kinds of files share: something to store, and a way to read it.

use crate::file::{self, File, Opening, Sample, Step, Track};

/// Headers by x264: High at 320x180, 25 pictures a second.
pub const SPS: &[u8] =
    b"\x67\x64\0\x0c\xac\xd9\x41\x41\x9f\x9f\x01\x10\0\0\x03\0\x10\0\0\x03\x03\x20\xf1\x42\x99\x60";
pub const PPS: &[u8] = b"\x68\xef\x8f\xcb";

/// Ticks from one picture to the next.
pub const FRAME: i64 = 3600;
/// Ticks that a frame of AAC lasts at 48 kHz.
pub const BLOCK: i64 = 1920;

/// A picture or a frame of sound, as a decoder gets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub time: i64,
    pub duration: u64,
    pub key: bool,
    pub bytes: Vec<u8>,
}

/// A picture of H.264 with so many bytes, which differ from picture to picture. One that a
/// decoder can start with has the headers.
pub fn avc(number: u8, key: bool, size: usize) -> Vec<u8> {
    let mut picture = vec![0, 0, 0, 1, 9, 0xf0];
    let headers = if key { &[SPS, PPS][..] } else { &[] };
    let slice: &[u8] = if key {
        &[0x65, 0x88, 0x84, 0]
    } else {
        &[0x41, 0x9a, 0x24, 0x6c]
    };
    for unit in headers.iter().chain([&slice]) {
        picture.extend([0, 0, 0, 1]);
        picture.extend(*unit);
    }
    picture.resize(size.max(picture.len() + 1), number | 0x80);
    picture
}

/// The same of MPEG-2 at 720x576, by its kind and its turn within the group. Pictures of the
/// first kind have the headers and begin a group.
pub fn mpeg2(kind: u8, turn: u16, size: usize) -> Vec<u8> {
    let mut picture = Vec::new();
    if kind == 1 {
        picture.extend(b"\0\0\x01\xb3\x2d\x02\x40\x23\xff\xff\xe0\x18");
        picture.extend(b"\0\0\x01\xb5\x14\x8a\0\x01\0\0");
        picture.extend(b"\0\0\x01\xb8\0\x08\0\0");
    }
    let [high, low] = (turn << 6 | u16::from(kind) << 3).to_be_bytes();
    picture.extend([0, 0, 1, 0, high, low, 0xff, 0xf8]);
    picture.extend([0, 0, 1, 0xb5, 0x8f, 0xff, 0xf3, 0x80, 0x80]);
    picture.extend([0, 0, 1, 1]);
    picture.resize(size.max(picture.len() + 1), turn as u8 | 0x80);
    picture
}

/// Bits from pairs of a value and a length, and then ones up to a whole byte.
pub fn bits(fields: &[(u32, u32)]) -> Vec<u8> {
    let each = |&(value, count): &(u32, u32)| (0..count).rev().map(move |bit| value >> bit & 1);
    let mut all: Vec<_> = fields.iter().flat_map(each).collect();
    all.resize(all.len().next_multiple_of(8), 1);
    let bytes = all
        .chunks(8)
        .map(|byte| byte.iter().fold(0, |all, &bit| all << 1 | bit as u8));
    bytes.collect()
}

/// A number in the code that H.264 calls ue(v).
pub fn golomb(value: u32) -> (u32, u32) {
    (value + 1, 2 * (value + 1).ilog2() + 1)
}

/// A frame of AAC in stereo at 48 kHz with so many bytes, behind its head of seven.
pub fn aac(number: u8, size: usize) -> Vec<u8> {
    let whole = size + 7;
    let head = [
        0xff,
        0xf1,
        0x4c,
        0x80 | (whole >> 11) as u8,
        (whole >> 3) as u8,
        (whole << 5) as u8 | 0x1f,
        0xfc,
    ];
    [&head[..], &vec![number & 0x7f; size]].concat()
}

/// A frame of MPEG audio, layer II, in stereo at 48 kHz. It lasts 2160 ticks.
pub fn mp2(number: u8) -> Vec<u8> {
    let mut frame = vec![0xff, 0xfd, 0xa4, 0];
    frame.resize(576, number & 0x7f);
    frame
}

/// A frame of AC-3 in mono at 48 kHz. It lasts 2880 ticks.
pub fn ac3(number: u8) -> Vec<u8> {
    let mut frame = b"\x0b\x77\x5a\x5a\0\x40\x2f".to_vec();
    frame.resize(128, number & 0x7f | 1);
    frame
}

/// Samples in stereo at 48 kHz behind the header of a Blu-ray disc. They last 450 ticks.
pub fn pcm(number: u8) -> Vec<u8> {
    let mut frame = b"\x03\xc0\x31\x40".to_vec();
    frame.resize(964, number & 0x7f);
    frame
}

pub fn open(bytes: &[u8]) -> File {
    file::open_alone(bytes).expect("a file that the reader understands")
}

/// The same, and how many bytes each read had until it was open.
pub fn opening(bytes: &[u8]) -> (File, Vec<usize>) {
    opening_as(|_| (), bytes)
}

/// The same for a host that has more to say.
pub fn opening_as(host: fn(&mut Opening), bytes: &[u8]) -> (File, Vec<usize>) {
    let mut opening = Opening::new(bytes.len() as u64);
    opening.alone();
    opening.equipped();
    host(&mut opening);
    let mut reads = Vec::new();
    let mut step = opening.start();
    loop {
        match step {
            Step::Read { offset, count } => {
                reads.push(count);
                step = opening.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(file) => return (file.unwrap(), reads),
        }
    }
}

/// Everything that a decoder gets from a moment on.
pub fn read(file: &File, bytes: &[u8], track: usize, seconds: f64) -> Vec<Shown> {
    let packing = &file.about().tracks[track].packing;
    let samples = file::samples(file, bytes, track, seconds);
    let part = |sample: &Sample| &bytes[sample.offset as usize..][..sample.size as usize];
    let whole = |parts: &[Sample]| {
        let last = parts.last().unwrap();
        assert!(!last.more, "a packet without its end");
        assert!(parts.iter().all(|sample| sample.size > 0));
        let times = |sample: &Sample| (sample.time, sample.duration, sample.key);
        assert!(parts.iter().all(|sample| times(sample) == times(last)));
        let unpacked = packing.unpack(parts.iter().map(part));
        Shown {
            time: last.time,
            duration: last.duration,
            key: last.key,
            bytes: unpacked.unwrap_or_else(|| parts.iter().flat_map(part).copied().collect()),
        }
    };
    let packets = samples.chunk_by(|sample, _| sample.more);
    packets.map(whole).collect()
}

/// The place behind the last byte that somebody reads to get all of a track.
pub fn reach(file: &File, bytes: &[u8], track: usize) -> usize {
    let mut cursor = file.seek(track, 0.).unwrap();
    let mut reach = 0;
    loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => {
                reach = reach.max(offset as usize + count);
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(Some(_)) => {}
            Step::Done(None) => return reach,
        }
    }
}

/// When a track needs something else than before, from a moment on, and what that is.
pub fn changes(file: &File, bytes: &[u8], track: usize, seconds: f64) -> Vec<(i64, Track)> {
    let mut cursor = file.seek(track, seconds).unwrap();
    let mut changes = Vec::new();
    loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => {
                assert!(cursor.changed().is_none());
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(Some(sample)) => {
                changes.extend(cursor.changed().map(|track| (sample.time, track.clone())));
            }
            Step::Done(None) => return changes,
        }
    }
}

/// The first packet from a moment on, and how many bytes each read had until it came.
pub fn begin(
    file: &File,
    bytes: &[u8],
    track: usize,
    seconds: f64,
) -> (Option<Sample>, Vec<usize>) {
    let mut cursor = file.seek(track, seconds).unwrap();
    let mut reads = Vec::new();
    loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => {
                reads.push(count);
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(sample) => return (sample, reads),
        }
    }
}

/// The times of what came.
pub fn times(shown: &[Shown]) -> Vec<i64> {
    shown.iter().map(|packet| packet.time).collect()
}
