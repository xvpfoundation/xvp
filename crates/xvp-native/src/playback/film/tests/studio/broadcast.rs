//! Makes recordings of broadcasts out of films: a transport stream as a receiver stores it,
//! and a program stream as a disc has it.

use super::{Kind, SCALE, Shot, Strip, avcc, held};
use std::collections::{HashMap, VecDeque};

/// Ticks per second of the clock of both.
const CLOCK: i64 = 90_000;
/// What the clock says before anything is shown.
const START: i64 = 126_000;
/// Sound is in the file this much before it is heard.
const EARLY: i64 = CLOCK / 5;
/// Blocks of sound that share one header.
const BLOCKS: usize = 6;
/// The most bytes that a program stream has in one place.
const PIECE: usize = 2_000;

/// A picture or a few blocks of sound, with a header in front.
struct Parcel {
    track: usize,
    key: bool,
    present: i64,
    decode: i64,
    bytes: Vec<u8>,
}

impl Parcel {
    fn is_picture(&self) -> bool {
        self.track == 0
    }

    /// The header in front of some of its bytes, or of as many as there are. Only the first
    /// one has the times.
    fn head(&self, size: Option<usize>, first: bool) -> Vec<u8> {
        let (stream, times) = if self.is_picture() {
            let times = [stamp(3, self.present), stamp(1, self.decode)];
            (0xe0, times.concat())
        } else {
            (0xbf + self.track as u8, stamp(2, self.present).to_vec())
        };
        let times = if first { &times[..] } else { &[] };
        let size = size.map_or(0, |size| size + 3 + times.len());
        let [high, low] = (size as u16).to_be_bytes();
        let flags = [0, 0x80, 0xc0][times.len() / 5];
        let head = [0, 0, 1, stream, high, low, 0x80, flags, times.len() as u8];
        [&head, times].concat()
    }
}

fn stamp(mark: u8, at: i64) -> [u8; 5] {
    let part = |shift: i64| (at >> shift) as u8;
    [
        mark << 4 | (part(30) & 7) << 1 | 1,
        part(22),
        part(14) | 1,
        part(7),
        part(0) << 1 | 1,
    ]
}

/// Other bytes for every shot that look like nothing else in the file.
fn spread(bytes: &[u8]) -> Vec<u8> {
    let half = &bytes[..bytes.len().div_ceil(2)];
    let halves = half.iter().flat_map(|byte| [byte >> 4, byte & 15]);
    halves.map(|half| half | 0x40).collect()
}

/// A film as decoders get it from a recording. Every picture has a mark in front, and key
/// pictures have the headers.
fn coded(film: &[Strip]) -> Vec<Strip> {
    const MARK: [u8; 4] = [0, 0, 0, 1];
    let strips = film.iter().filter(|strip| strip.kind != Kind::Text);
    let strip = |strip: &Strip| {
        let config = avcc(Some(held(&strip.shots)));
        let (sequence, picture) = config[8..].split_at(usize::from(config[7]));
        let headers = [&MARK, sequence, &MARK, &picture[3..]].concat();
        let shots = strip.shots.iter().map(|shot| {
            let body = spread(&shot.bytes);
            let kind: &[u8] = if shot.key {
                &[0x65, 0x88]
            } else {
                &[0x41, 0x9a]
            };
            let headers = if shot.key { &headers[..] } else { &[] };
            let bytes = match strip.kind {
                Kind::Picture => {
                    let slice = [&MARK[..], kind, &[0x80, 0x0f], &body].concat();
                    [&MARK, &[9, 0xf0][..], headers, &slice].concat()
                }
                _ => body,
            };
            Shot {
                bytes,
                ..shot.clone()
            }
        });
        Strip {
            shots: shots.collect(),
            ..strip.clone()
        }
    };
    strips.map(strip).collect()
}

/// Everything in the order of the file. Sound has one channel instead of two from a shot on.
fn parcels(film: &[Strip], single: i64) -> Vec<Parcel> {
    let ticks = |at: i64| at * CLOCK / SCALE;
    let mut decode: Vec<_> = film[0].shots.iter().map(|shot| shot.at).collect();
    decode.sort_unstable();
    let pairs = film[0].shots.iter().zip(decode);
    let shift = pairs.clone().map(|(shot, decode)| decode - shot.at).max();
    let start = START + ticks(shift.unwrap());
    let pictures = pairs.map(|(shot, decode)| Parcel {
        track: 0,
        key: shot.key,
        present: start + ticks(shot.at),
        decode: START + ticks(decode),
        bytes: shot.bytes.clone(),
    });
    let mut parcels: Vec<_> = pictures.collect();
    for (track, strip) in film.iter().enumerate().skip(1) {
        parcels.extend(strip.shots.chunks(BLOCKS).map(|blocks| {
            let present = start + ticks(blocks[0].at);
            let block = |shot: &Shot| block(&shot.bytes, if shot.at < single { 2 } else { 1 });
            Parcel {
                track,
                key: true,
                present,
                decode: present - EARLY,
                bytes: blocks.iter().flat_map(block).collect(),
            }
        }));
    }
    parcels.sort_by_key(|parcel| parcel.decode);
    parcels
}

/// A block of AAC with a header of its own.
fn block(bytes: &[u8], channels: u8) -> Vec<u8> {
    let size = bytes.len() + 7;
    let (high, middle) = (channels << 6 | (size >> 11) as u8, (size >> 3) as u8);
    let head = [
        0xff,
        0xf1,
        0x4c,
        high,
        middle,
        (size << 5) as u8 | 0x1f,
        0xfc,
    ];
    [&head, bytes].concat()
}

/// Makes packets of a transport stream.
#[derive(Default)]
struct Packets {
    counts: HashMap<u16, u8>,
}

impl Packets {
    fn cut(&mut self, id: u16, bytes: &[u8]) -> Vec<[u8; 188]> {
        let count = self.counts.entry(id).or_default();
        let packet = |(number, part): (usize, &[u8])| {
            let mut packet = [0xff; 188];
            let first = if number == 0 { 0x40 } else { 0 };
            let [high, low] = id.to_be_bytes();
            packet[..4].copy_from_slice(&[0x47, first | high, low, 0x10 | *count]);
            *count = (*count + 1) & 15;
            let start = 188 - part.len();
            if start > 4 {
                packet[3] |= 0x20;
                packet[4] = start as u8 - 5;
            }
            if start > 5 {
                packet[5] = 0;
            }
            packet[start..].copy_from_slice(part);
            packet
        };
        bytes.chunks(184).enumerate().map(packet).collect()
    }

    fn table(&mut self, id: u16, body: &[u8]) -> Vec<[u8; 188]> {
        let sum = |sum: u32, byte: &u8| {
            let step = |sum: u32, _| (sum << 1) ^ ((sum >> 31) * 0x04c1_1db7);
            (0..8).fold(sum ^ u32::from(*byte) << 24, step)
        };
        let sum = body.iter().fold(u32::MAX, sum).to_be_bytes();
        let mut table = [&[0], body, &sum].concat();
        table.resize(184, 0xff);
        self.cut(id, &table)
    }

    /// Which streams there are, and in which language.
    fn tables(&mut self, film: &[Strip]) -> Vec<[u8; 188]> {
        let mut streams = vec![0x1b, 0xe1, 0, 0xf0, 0];
        for (strip, id) in film.iter().skip(1).zip(1..) {
            streams.extend([0x0f, 0xe1, id, 0xf0, 6, 0x0a, 4]);
            streams.extend(strip.language.as_bytes());
            streams.push(0);
        }
        let size = 13 + streams.len() as u8;
        let head = [2, 0xb0, size, 0, 1, 0xc1, 0, 0, 0xe1, 0, 0xf0, 0];
        let programs = [0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe0, 0x50];
        let mut tables = self.table(0, &programs);
        tables.extend(self.table(0x50, &[&head[..], &streams].concat()));
        tables
    }
}

/// A film as a transport stream with so many bytes from one packet to the next, and what the
/// outputs get of it. Packets of sound lie in the middle of the pictures.
pub fn transport(film: &[Strip], step: usize) -> (Vec<u8>, Vec<Strip>) {
    recording(film, step, i64::MAX)
}

/// The same with sound that has one channel instead of two from a shot on.
pub fn turning(film: &[Strip], single: i64) -> (Vec<u8>, Vec<Strip>) {
    recording(film, 188, single)
}

fn recording(film: &[Strip], step: usize, single: i64) -> (Vec<u8>, Vec<Strip>) {
    let film = coded(film);
    let mut out = Packets::default();
    let mut all = Vec::new();
    let mut late = VecDeque::new();
    for parcel in parcels(&film, single) {
        let id = 0x100 + parcel.track as u16;
        if !parcel.is_picture() {
            let size = Some(parcel.bytes.len());
            let bytes = [parcel.head(size, true), parcel.bytes].concat();
            late.extend(out.cut(id, &bytes));
            continue;
        }
        all.extend(late.drain(..late.len().saturating_sub(3)));
        if parcel.key {
            all.extend(out.tables(&film));
        }
        let bytes = [parcel.head(None, true), parcel.bytes].concat();
        for packets in out.cut(id, &bytes).chunks(5) {
            all.extend(packets);
            all.extend(late.pop_front());
        }
    }
    all.extend(late);
    let front: &[u8] = if step == 192 { &[0; 4] } else { &[] };
    let bytes = all.iter().flat_map(|packet| {
        let behind = vec![0; step - packet.len() - front.len()];
        [front, packet, &behind].concat()
    });
    (bytes.collect(), film)
}

/// The same as a program stream, where a picture has many parts.
pub fn program(film: &[Strip]) -> (Vec<u8>, Vec<Strip>) {
    const PACK: [u8; 14] = [0, 0, 1, 0xba, 0x44, 0, 4, 0, 4, 1, 1, 0x89, 0xc3, 0xf8];
    let film = coded(film);
    let mut out = Vec::new();
    for parcel in parcels(&film, i64::MAX) {
        for (number, part) in parcel.bytes.chunks(PIECE).enumerate() {
            let head = parcel.head(Some(part.len()), number == 0);
            out.extend([&PACK[..], &head, part].concat());
        }
    }
    out.extend([0, 0, 1, 0xb9]);
    (out, film)
}
