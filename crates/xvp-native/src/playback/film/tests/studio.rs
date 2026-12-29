//! Makes films of any shape as MP4, Matroska and FLV, and recordings of broadcasts out of
//! them. Every sample has other bytes.

mod broadcast;

pub use broadcast::{program, transport, turning};

use crate::playback::testing::Dice;
use std::collections::BTreeSet;
use xvp_core::time::{Time, Timescale};

/// Ticks per second of all tracks.
pub const SCALE: i64 = 48_000;
/// Ticks of a picture and of a block of sound.
pub const FRAME: i64 = 2_000;
pub const BLOCK: i64 = 1_024;
/// Ticks of a packet of plain sound, and bytes of each tick.
const PART: i64 = 2_400;
const MOMENT: i64 = 4;
/// Pictures from one key picture to the next one, which is a second.
const GROUP: usize = 24;

/// A picture, a block of sound or a subtitle.
#[derive(Clone, Debug)]
pub struct Shot {
    /// When to present it, and how long it lasts, in ticks.
    pub at: i64,
    pub lasts: i64,
    pub key: bool,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Sound,
    /// Sound without a codec. An MP4 file counts each tick of it.
    Plain,
    Text,
    Line21,
}

#[derive(Clone, Debug)]
pub struct Strip {
    pub kind: Kind,
    pub language: &'static str,
    /// In decoding order.
    pub shots: Vec<Shot>,
}

/// How to put the tracks into a file.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    /// Whether the index comes first.
    pub front: bool,
    /// Ticks of one track before the next one has its turn. Zero puts one track behind
    /// the other.
    pub turn: i64,
}

pub fn time(ticks: i64) -> Time {
    Timescale::new(SCALE as u32).unwrap().time(ticks)
}

/// Bytes that no other sample has.
pub fn filling(mark: u8, number: usize, size: usize) -> Vec<u8> {
    let seed = u32::from(mark) << 24 | number as u32;
    let mut bytes = vec![mark; size.max(1)];
    for (part, bytes) in (0u32..).zip(bytes.chunks_mut(256)) {
        let word = (seed ^ part.wrapping_mul(0x9e37_79b9)).to_be_bytes();
        let count = bytes.len().min(4);
        bytes[..count].copy_from_slice(&word[..count]);
    }
    bytes
}

/// Pictures for so many seconds, with a key picture in every second. `size` tells how
/// large each is. With `depth`, two pictures of three refer to one that comes later.
pub fn pictures(seconds: i64, depth: bool, size: impl Fn(usize) -> usize) -> Strip {
    let count = (seconds * SCALE / FRAME) as usize;
    let place = |n: usize| match n % GROUP {
        0 | 22 | 23 => n,
        _ if !depth => n,
        number if number % 3 == 1 => n + 2,
        _ => n - 1,
    };
    let shots = (0..count).map(|number| Shot {
        at: place(number) as i64 * FRAME,
        lasts: FRAME,
        key: number % GROUP == 0,
        bytes: filling(1, number, size(number)),
    });
    Strip {
        kind: Kind::Picture,
        language: "und",
        shots: shots.collect(),
    }
}

pub fn sound(seconds: i64, mark: u8, language: &'static str, size: usize) -> Strip {
    let blocks = 0..(seconds * SCALE + BLOCK - 1) / BLOCK;
    let shots = blocks.map(|number| Shot {
        at: number * BLOCK,
        lasts: BLOCK,
        key: true,
        bytes: filling(mark, number as usize, size),
    });
    Strip {
        kind: Kind::Sound,
        language,
        shots: shots.collect(),
    }
}

/// Plain sound in the packets that the reader makes of it.
pub fn plain(seconds: i64, mark: u8) -> Strip {
    let shots = (0..seconds * SCALE / PART).map(|number| Shot {
        at: number * PART,
        lasts: PART,
        key: true,
        bytes: filling(mark, number as usize, (PART * MOMENT) as usize),
    });
    Strip {
        kind: Kind::Plain,
        language: "und",
        shots: shots.collect(),
    }
}

/// The numbers of the pictures of a film in decoding order, and whether each is a key
/// picture. A group has up to `most` pictures. Up to `leading` of them are shown before
/// its key picture, and up to `between` refer to one that comes later, in layers.
fn order_of(dice: &mut Dice, count: usize, most: u64, leading: u64, between: u64) -> Vec<Place> {
    let mut order = Vec::with_capacity(count);
    let layers = |order: &mut Vec<Place>, from: usize, until: usize| {
        let mut open = vec![(from, until)];
        while let Some((from, until)) = open.pop() {
            if from < until {
                let middle = from.midpoint(until);
                order.push((middle, false));
                open.extend([(middle + 1, until), (from, middle)]);
            }
        }
    };
    while order.len() < count {
        let start = order.len();
        let leads = if start > 0 { dice.roll(leading + 1) } else { 0 };
        let key = (start + leads as usize).min(count - 1);
        order.push((key, true));
        layers(&mut order, start, key);
        let end = (key + 1 + dice.roll(most) as usize).min(count);
        while order.len() < end {
            let next = order.len();
            let later = (next + dice.roll(between + 1) as usize).min(end - 1);
            order.push((later, false));
            layers(&mut order, next, later);
        }
    }
    order
}

/// The number of a picture, and whether it is a key picture.
type Place = (usize, bool);

/// A film of so many seconds with groups, rates, lengths and holes of any kind. It has
/// pictures, two languages and a subtitle.
pub fn oddity(dice: &mut Dice, seconds: i64) -> Vec<Strip> {
    let mut pick = |choices: &[i64]| choices[dice.roll(choices.len() as u64) as usize];
    let end = seconds * SCALE;
    let frame = pick(&[800, 1_920, 2_000, 2_000, 4_000, 24_000]);
    let varies = pick(&[0, 0, 0, frame / 2]);
    let (most, leading) = (pick(&[1, 12, 48, 300, 9_999]), pick(&[0, 0, 2, 3]));
    let between = pick(&[0, 2, 3, 7]);
    let block = pick(&[480, 1_024, 1_024, 2_048, 4_096]);
    // The timeline of a film begins with whatever comes first.
    let late = [[0, 0], [0, 1_100], [0, 40_000], [1_500, 0], [30_000, 0]]
        [pick(&[0, 0, 0, 1, 2, 3, 4]) as usize];
    let early = [pick(&[0, 0, 0, 90_000]), pick(&[0, 0, 0, 1_000, 100_000])];
    let hole = pick(&[0, 0, 0, 0, 3_000, 30_000, 170_000]);
    let holes = [0, 1].map(|_| {
        (
            pick(&[4, 9]) * SCALE,
            if pick(&[0, 1]) == 0 { hole } else { 0 },
        )
    });
    let (key, size) = (pick(&[200, 20_000, 120_000]), pick(&[100, 4_000, 9_000]));

    let mut times = vec![late[0]];
    while times[times.len() - 1] < end - early[0] {
        let more = if varies > 0 {
            dice.roll(varies as u64) as i64
        } else {
            0
        };
        let next = times[times.len() - 1] + frame + more;
        let (at, length) = holes[0];
        let steps = times[times.len() - 1] < at && next >= at;
        times.push(if steps { next + length } else { next });
    }
    let order = order_of(
        dice,
        times.len() - 1,
        most as u64,
        leading as u64,
        between as u64,
    );
    let shots = order
        .into_iter()
        .enumerate()
        .map(|(number, (place, is_key))| Shot {
            at: times[place],
            // Nothing follows on the last one before a hole.
            lasts: (times[place + 1] - times[place]).min(frame + varies),
            key: is_key,
            bytes: filling(1, number, if is_key { key } else { size } as usize),
        });
    let pictures = Strip {
        kind: Kind::Picture,
        language: "und",
        shots: shots.collect(),
    };
    let sound = |mark: u8, language| {
        let mut at = late[1];
        let mut shots = Vec::new();
        while at < end - early[1] {
            let number = shots.len();
            shots.push(Shot {
                at,
                lasts: block,
                key: true,
                bytes: filling(mark, number, 200),
            });
            let (from, length) = holes[1];
            let steps = at < from && at + block >= from;
            at += if steps { block + length } else { block };
        }
        Strip {
            kind: Kind::Sound,
            language,
            shots,
        }
    };
    let lines = [(1_000, 5_000, "One"), (12_000, 13_000, "Two")];
    vec![
        pictures,
        sound(2, "eng"),
        sound(3, "fra"),
        texts(&lines, "eng"),
    ]
}

/// Where a track has nothing for longer than an output plays on.
pub fn holes(strip: &Strip) -> Vec<(Time, Time)> {
    let mut shots: Vec<_> = strip
        .shots
        .iter()
        .map(|shot| (shot.at, shot.at + shot.lasts))
        .collect();
    shots.sort_unstable();
    let ends = std::iter::once(0).chain(shots.iter().map(|shot| shot.1));
    let gaps = ends
        .zip(&shots)
        .filter(|(end, next)| next.0 - end > SCALE / 20);
    gaps.map(|(end, next)| (time(end), time(next.0))).collect()
}

/// Subtitles, each with its start and its end in milliseconds.
pub fn texts(lines: &[(i64, i64, &str)], language: &'static str) -> Strip {
    let shots = lines.iter().map(|(from, until, text)| Shot {
        at: from * SCALE / 1000,
        lasts: (until - from) * SCALE / 1000,
        key: true,
        bytes: text.as_bytes().to_vec(),
    });
    Strip {
        kind: Kind::Text,
        language,
        shots: shots.collect(),
    }
}

pub(super) fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    [&(body.len() as u32 + 8).to_be_bytes(), &name[..], &body].concat()
}

fn words(words: impl IntoIterator<Item = u32>) -> Vec<u8> {
    words.into_iter().flat_map(u32::to_be_bytes).collect()
}

/// A table with its version in front.
fn table(name: &[u8; 4], rows: impl IntoIterator<Item = u32>) -> Vec<u8> {
    atom(name, &[&words([0]), &words(rows)])
}

/// How many pictures at most come before one and are presented after it.
fn held(shots: &[Shot]) -> u32 {
    let waits = |(at, shot): (usize, &Shot)| {
        let before = shots[..at].iter().rev().take(16);
        before.filter(|before| before.at > shot.at).count() as u32
    };
    shots.iter().enumerate().map(waits).max().unwrap_or(0)
}

/// The description of a track of H.264 in Main profile. It can say how many pictures wait
/// for others.
fn avcc(held: Option<u32>) -> Vec<u8> {
    let mut bits = String::new();
    let mut put = |value: u32, count: usize| bits += &format!("{value:0count$b}");
    let golomb = |value: u32| (value + 1, 2 * (value + 1).ilog2() as usize + 1);
    // Numbers of four bits, two references, and 640x368 in whole pictures.
    let size = [0, 0, 0, 0, 2].map(golomb);
    let shape = [(0, 1), golomb(39), golomb(22), (0b110, 3)];
    let screen = [(u32::from(held.is_some()), 1)];
    for (value, count) in size.into_iter().chain(shape).chain(screen) {
        put(value, count);
    }
    if let Some(held) = held {
        // Nothing about the screen, and then the limits of the stream.
        put(0b11, 10);
        for (value, count) in [0, 0, 0, 0, held, held.max(2)].map(golomb) {
            put(value, count);
        }
    }
    put(1, 1);
    let bytes = bits.as_bytes().chunks(8);
    let byte = |bits: &[u8]| (0..8).fold(0, |all, at| all << 1 | bits.get(at).map_or(0, |b| b & 1));
    let mut header = vec![0x67, 77, 0, 30];
    header.extend(bytes.map(byte));
    let start = [1, 77, 0, 30, 255, 225, 0, header.len() as u8];
    [&start[..], &header, &[1, 0, 4, 0x68, 0xce, 0x38, 0x80]].concat()
}

/// What such a description has for a decoder, as units in front of a picture.
pub fn headers(strip: &Strip) -> Vec<u8> {
    let record = avcc(Some(held(&strip.shots)));
    let (first, second) = record[6..].split_at(2 + usize::from(record[7]));
    // Their sizes have two bytes there, and those of units have four.
    [&[0, 0], first, &[0, 0], &second[1..]].concat()
}

fn entry(kind: Kind) -> Vec<u8> {
    match kind {
        Kind::Picture => {
            let mut entry = vec![0; 78];
            entry[7] = 1;
            entry[24..28].copy_from_slice(&[2, 128, 1, 104]);
            atom(b"avc1", &[&entry, &atom(b"avcC", &[&avcc(None)])])
        }
        Kind::Sound => {
            let mut entry = vec![0; 28];
            entry[7] = 1;
            entry[17] = 2;
            entry[24..28].copy_from_slice(&((SCALE as u32) << 16).to_be_bytes());
            let decoder = [&[4, 17, 0x40][..], &[0; 12], &[5, 2, 0x11, 0x90]].concat();
            let stream = [&[3, 3 + decoder.len() as u8, 0, 1, 0][..], &decoder].concat();
            atom(b"mp4a", &[&entry, &atom(b"esds", &[&[0; 4], &stream])])
        }
        Kind::Plain => {
            let mut entry = vec![0; 28];
            (entry[7], entry[17], entry[19]) = (1, 2, 16);
            entry[24..28].copy_from_slice(&((SCALE as u32) << 16).to_be_bytes());
            atom(b"sowt", &[&entry])
        }
        Kind::Line21 => atom(b"c608", &[&[0, 0, 0, 0, 0, 0, 0, 1]]),
        Kind::Text => {
            let mut entry = vec![0; 38];
            entry[7] = 1;
            atom(b"tx3g", &[&entry])
        }
    }
}

/// A track with the places of its chunks: position and number of samples.
struct Track {
    strip: Strip,
    chunks: Vec<(u64, u32)>,
}

/// The track as MP4 has it. Subtitles tell their length, and empty ones fill the time
/// between them.
fn fill(strip: &Strip) -> Strip {
    let mut strip = strip.clone();
    if strip.kind != Kind::Text {
        return strip;
    }
    let mut end = 0;
    for shot in std::mem::take(&mut strip.shots) {
        if shot.at > end {
            strip.shots.push(Shot {
                at: end,
                lasts: shot.at - end,
                key: true,
                bytes: vec![0, 0],
            });
        }
        end = shot.at + shot.lasts;
        let size = shot.bytes.len() as u16;
        let bytes = [&size.to_be_bytes()[..], &shot.bytes].concat();
        strip.shots.push(Shot { bytes, ..shot });
    }
    strip
}

fn trak(id: u32, track: &Track) -> Vec<u8> {
    let Strip {
        kind,
        language,
        shots,
    } = &track.strip;
    let handler = match kind {
        Kind::Picture => b"vide",
        Kind::Sound | Kind::Plain => b"soun",
        Kind::Text => b"sbtl",
        Kind::Line21 => b"clcp",
    };
    // Pictures are decoded at the times of the presentation, in order. All of them are
    // presented a little later, so that none is late.
    let mut decode: Vec<_> = shots.iter().map(|shot| shot.at).collect();
    decode.sort_unstable();
    let pairs = shots.iter().zip(&decode);
    let shift = pairs.clone().map(|(shot, decode)| decode - shot.at);
    let shift = shift.max().unwrap_or(0);
    let count = shots.len() as u32;
    let last = shots.iter().max_by_key(|shot| shot.at);
    let last = last.map_or(0, |shot| shot.lasts);
    let steps = decode.windows(2).map(|pair| pair[1] - pair[0]);
    let steps = steps.chain([last]).flat_map(|step| [1, step as u32]);
    let delays = pairs.flat_map(|(shot, decode)| [1, (shot.at + shift - decode) as u32]);
    let mut tables = atom(b"stsd", &[&words([0, 1]), &entry(*kind)]);
    let plain = *kind == Kind::Plain;
    // How often the file counts each packet.
    let each = if plain { PART as u32 } else { 1 };
    if plain {
        tables.extend(table(b"stts", [1, count * each, 1]));
        tables.extend(table(b"stsz", [MOMENT as u32, count * each]));
    } else {
        tables.extend(table(b"stts", [count].into_iter().chain(steps)));
        tables.extend(table(b"ctts", [count].into_iter().chain(delays)));
        let sizes = shots.iter().map(|shot| shot.bytes.len() as u32);
        tables.extend(table(b"stsz", [0, count].into_iter().chain(sizes)));
    }
    let number = [track.chunks.len() as u32];
    let chunks = track.chunks.iter().enumerate();
    let chunks = chunks.flat_map(|(at, (_, count))| [at as u32 + 1, *count * each, 1]);
    tables.extend(table(b"stsc", number.into_iter().chain(chunks)));
    let places = track.chunks.iter();
    let places = places.flat_map(|(place, _)| [(place >> 32) as u32, *place as u32]);
    tables.extend(table(b"co64", number.into_iter().chain(places)));
    let keys = shots.iter().enumerate().filter(|(_, shot)| shot.key);
    let keys: Vec<_> = keys.map(|(at, _)| at as u32 + 1).collect();
    tables.extend(table(b"stss", [keys.len() as u32].into_iter().chain(keys)));
    let letters = language.bytes();
    let letters = letters.fold(0, |all, byte| all << 5 | u32::from(byte - 0x60));
    // A track that begins later has nothing until then.
    let start = decode.first().copied().unwrap_or(0);
    let total = decode.last().map_or(0, |at| at + last - start);
    let [late, millis] = [start, total].map(|ticks| (ticks * 1000 / SCALE) as u32);
    let matrix = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];
    let shape = words(matrix.into_iter().chain([640 << 16, 360 << 16]));
    let tkhd = words([7, 0, 0, id, 0, late + millis, 0, 0, 0, 0]);
    let tkhd = atom(b"tkhd", &[&tkhd, &shape]);
    let edits = [late, u32::MAX, 0x1_0000, millis, shift as u32, 0x1_0000];
    let edits = &edits[if late == 0 { 3 } else { 0 }..];
    let count = edits.len() as u32 / 3;
    let elst = table(b"elst", [count].into_iter().chain(edits.iter().copied()));
    let sizes = [0, 0, 0, SCALE as u32, total as u32, letters << 16];
    let mdhd = atom(b"mdhd", &[&words(sizes)]);
    let hdlr = atom(b"hdlr", &[&[0; 8], handler, &[0; 13]]);
    let minf = atom(b"minf", &[&atom(b"stbl", &[&tables])]);
    let mdia = atom(b"mdia", &[&mdhd, &hdlr, &minf]);
    atom(b"trak", &[&tkhd, &atom(b"edts", &[&elst]), &mdia])
}

/// The samples in the order of the file: the track and the number.
fn order(strips: &[Strip], turn: i64) -> Vec<Vec<(usize, usize)>> {
    type Turn = (i64, usize, Vec<(usize, usize)>);
    let mut turns: Vec<Turn> = Vec::new();
    for (track, strip) in strips.iter().enumerate() {
        let mut latest = 0;
        for (number, shot) in strip.shots.iter().enumerate() {
            latest = latest.max(shot.at);
            let place = if turn == 0 { 0 } else { latest / turn };
            match turns.last_mut() {
                Some(last) if (last.0, last.1) == (place, track) => last.2.push((track, number)),
                _ => turns.push((place, track, vec![(track, number)])),
            }
        }
    }
    turns.sort_by_key(|turn| (turn.0, turn.1));
    turns.into_iter().map(|turn| turn.2).collect()
}

/// A film as MP4. More of the header, such as `udta`, can come with it.
pub fn movie(strips: &[Strip], cut: Cut, extra: &[u8]) -> Vec<u8> {
    let strips: Vec<_> = strips.iter().map(fill).collect();
    let order = order(&strips, cut.turn);
    let size = |(track, number): &(usize, usize)| strips[*track].shots[*number].bytes.len() as u64;
    let header = |start: u64| {
        let tracks = strips.iter().cloned();
        let tracks = tracks.map(|strip| Track {
            strip,
            chunks: Vec::new(),
        });
        let mut tracks: Vec<_> = tracks.collect();
        let mut at = start;
        for turn in &order {
            tracks[turn[0].0].chunks.push((at, turn.len() as u32));
            at += turn.iter().map(size).sum::<u64>();
        }
        let millis = strips.iter().flat_map(|strip| &strip.shots);
        let millis = millis.map(|shot| (shot.at + shot.lasts) * 1000 / SCALE);
        let millis = millis.max().unwrap_or(0) as u32;
        let mut parts = atom(b"mvhd", &[&words([0, 0, 0, 1000, millis]), &[0; 80]]);
        for (at, track) in tracks.iter().enumerate() {
            parts.extend(trak(at as u32 + 1, track));
        }
        parts.extend(extra);
        atom(b"moov", &[&parts])
    };
    let ftyp = atom(b"ftyp", &[b"isom\0\0\0\0"]);
    let mut start = ftyp.len() as u64 + 16;
    if cut.front {
        start += header(0).len() as u64;
    }
    let moov = header(start);
    let mut mdat = [&words([1])[..], b"mdat", &[0; 8]].concat();
    for (track, number) in order.iter().flatten() {
        mdat.extend_from_slice(&strips[*track].shots[*number].bytes);
    }
    let size = mdat.len() as u64;
    mdat[8..16].copy_from_slice(&size.to_be_bytes());
    if cut.front {
        [ftyp, moov, mdat].concat()
    } else {
        [ftyp, mdat, moov].concat()
    }
}

/// The same in fragments of one second, with or without an index in front of them.
pub fn fragments(strips: &[Strip], index: bool) -> Vec<u8> {
    let mut parts = atom(b"mvhd", &[&words([0, 0, 0, 1000, 0]), &[0; 80]]);
    let mut extends = Vec::new();
    for (strip, id) in strips.iter().zip(1..) {
        let strip = Strip {
            shots: Vec::new(),
            ..strip.clone()
        };
        let chunks = Vec::new();
        parts.extend(trak(id, &Track { strip, chunks }));
        extends.extend(atom(b"trex", &[&words([0, id, 1, 0, 0, 0])]));
    }
    parts.extend(atom(b"mvex", &[&extends]));
    // The decoding times are those of the presentation, in order.
    let decode = strips.iter().map(|strip| {
        let mut times: Vec<_> = strip.shots.iter().map(|shot| shot.at).collect();
        times.sort_unstable();
        times
    });
    let decode: Vec<_> = decode.collect();
    let ends = strips.iter().flat_map(|strip| &strip.shots);
    let end = ends.map(|shot| shot.at / SCALE + 1).max().unwrap_or(0);
    let all = (0..end).map(|second| {
        // Which samples each track has here, and where their bytes begin behind the list.
        let stretch = |track: usize| {
            let shots = &decode[track];
            let before = |time: i64| shots.partition_point(|at| *at < time * SCALE);
            before(second)..before(second + 1)
        };
        let list = |data: usize| {
            let mut place = data;
            let tracks = strips.iter().enumerate().map(|(track, strip)| {
                let shots = &strip.shots[stretch(track)];
                let times = &decode[track][stretch(track)];
                let mut run = vec![0x100_0f01, shots.len() as u32, place as u32];
                // How long each one lasts is in the terms of decoding as well.
                let next = decode[track][stretch(track).end..].first();
                let end = shots.last().map(|shot| shot.at + shot.lasts);
                let next = next.copied().or(end);
                let nexts = times.iter().skip(1).copied().chain(next);
                for ((shot, time), next) in shots.iter().zip(times).zip(nexts) {
                    let flags = if shot.key { 0x200_0000 } else { 0x101_0000 };
                    let size = shot.bytes.len();
                    let late = (shot.at - time) as u32;
                    run.extend([(next - time) as u32, size as u32, flags, late]);
                    place += size;
                }
                let first = times.first().copied().unwrap_or(second * SCALE);
                let head = atom(b"tfhd", &[&words([0x2_0000, track as u32 + 1])]);
                let time = atom(b"tfdt", &[&words([0, first as u32])]);
                atom(b"traf", &[&head, &time, &atom(b"trun", &[&words(run)])])
            });
            let tracks: Vec<_> = tracks.collect();
            atom(b"moof", &[&atom(b"mfhd", &[&[0; 8]]), &tracks.concat()])
        };
        let list = list(list(0).len() + 8);
        let shots = strips.iter().enumerate();
        let shots = shots.flat_map(|(track, strip)| &strip.shots[stretch(track)]);
        let media: Vec<_> = shots.flat_map(|shot| shot.bytes.iter().copied()).collect();
        [list, atom(b"mdat", &[&media])].concat()
    });
    let all: Vec<_> = all.collect();
    // One index for each track. The first one has the others behind it.
    let sidx = |track: usize, skip: usize| {
        let rows = all.iter().zip(0..).flat_map(|(one, second)| {
            let shots = strips[track].shots.iter();
            let until = shots.map(|shot| shot.at + shot.lasts).max().unwrap_or(0);
            let last = second + 1 == end;
            let lasts = if last { until - second * SCALE } else { SCALE };
            [one.len() as u32, lasts as u32, 0x9000_0000]
        });
        let head = [
            track as u32 + 1,
            SCALE as u32,
            0,
            skip as u32,
            all.len() as u32,
        ];
        table(b"sidx", head.into_iter().chain(rows))
    };
    let length = sidx(0, 0).len();
    let tracks = (0..strips.len()).filter(|_| index);
    let front: Vec<_> = tracks
        .flat_map(|track| sidx(track, (strips.len() - 1 - track) * length))
        .collect();
    let ftyp = atom(b"ftyp", &[b"iso6\0\0\0\0"]);
    [ftyp, atom(b"moov", &[&parts]), front, all.concat()].concat()
}

/// What a movie says about itself: a title, chapters with their start in seconds, and a
/// cover.
pub fn label(title: &str, chapters: &[(u64, &str)], cover: &[u8]) -> Vec<u8> {
    let item = |name: &[u8; 4], kind: u32, value: &[u8]| {
        atom(name, &[&atom(b"data", &[&words([kind, 0]), value])])
    };
    let mut list = item(b"\xa9nam", 1, title.as_bytes());
    list.extend(item(b"covr", 13, cover));
    let meta = atom(b"meta", &[&[0; 4], &atom(b"ilst", &[&list])]);
    let chapters = chapters.iter().map(|(start, name)| {
        let start = (start * 10_000_000).to_be_bytes();
        [&start[..], &[name.len() as u8], name.as_bytes()].concat()
    });
    let mut names = vec![0, 0, 0, 0, chapters.len() as u8];
    names.extend(chapters.flatten());
    atom(b"udta", &[&meta, &atom(b"chpl", &[&names])])
}

pub fn element(id: u32, body: &[u8]) -> Vec<u8> {
    let id = id.to_be_bytes();
    let skip = id.iter().take_while(|byte| **byte == 0).count();
    let size = (body.len() as u64 | 1 << 56).to_be_bytes();
    [&id[skip..], &size, body].concat()
}

pub fn number(id: u32, value: u64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

/// What a Matroska or an FLV file has besides the film.
#[derive(Clone, Copy, Debug)]
pub struct Shelfmark {
    /// Whether there is an index. Matroska has it at the end.
    pub index: bool,
    /// Whether the header says how long the film is.
    pub length: bool,
    /// Whether the header says how long a picture lasts.
    pub lasting: bool,
    /// Whether it says how many pictures wait for others.
    pub order: bool,
}

/// A film as Matroska, with a cluster for each second.
pub fn matroska(strips: &[Strip], mark: Shelfmark) -> Vec<u8> {
    matroska_with(strips, mark, &element(0x86, b"S_TEXT/UTF8"))
}

/// The same with more elements behind the media. The table of contents names them.
pub fn matroska_and(strips: &[Strip], mark: Shelfmark, rest: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let texts = element(0x86, b"S_TEXT/UTF8");
    matroska_from(strips, mark, &texts, rest)
}

/// The same with subtitles of another kind, which this describes.
pub fn matroska_with(strips: &[Strip], mark: Shelfmark, texts: &[u8]) -> Vec<u8> {
    matroska_from(strips, mark, texts, &[])
}

fn matroska_from(
    strips: &[Strip],
    mark: Shelfmark,
    texts: &[u8],
    rest: &[(u32, Vec<u8>)],
) -> Vec<u8> {
    let millis = |ticks: i64| (ticks * 1000 + SCALE / 2) / SCALE;
    let head = element(0x1a45_dfa3, &element(0x4282, b"matroska"));
    let entries = strips.iter().enumerate().map(|(at, strip)| {
        let mut entry = number(0xd7, at as u64 + 1);
        entry.extend(number(0x73c5, at as u64 + 1));
        entry.extend(element(0x22_b59c, strip.language.as_bytes()));
        match strip.kind {
            Kind::Picture => {
                entry.extend(number(0x83, 1));
                entry.extend(element(0x86, b"V_MPEG4/ISO/AVC"));
                let held = mark.order.then(|| held(&strip.shots));
                entry.extend(element(0x63a2, &avcc(held)));
                // There is one length for all of them or none.
                let lasts: BTreeSet<_> = strip.shots.iter().map(|shot| shot.lasts).collect();
                if let Some(lasts) = lasts.first().filter(|_| mark.lasting && lasts.len() == 1) {
                    let lasting = *lasts as u64 * 1_000_000_000 / SCALE as u64;
                    entry.extend(number(0x23_e383, lasting));
                }
                let size = [number(0xb0, 640), number(0xba, 360)].concat();
                entry.extend(element(0xe0, &size));
            }
            Kind::Sound => {
                entry.extend(number(0x83, 2));
                entry.extend(element(0x86, b"A_AAC"));
                entry.extend(element(0x63a2, &[0x11, 0x90]));
                let block = strip.shots.first().map_or(BLOCK, |shot| shot.lasts);
                if block != BLOCK {
                    let lasting = block as u64 * 1_000_000_000 / SCALE as u64;
                    entry.extend(number(0x23_e383, lasting));
                }
                let rate = element(0xb5, &(SCALE as f64).to_be_bytes());
                entry.extend(element(0xe1, &[rate, number(0x9f, 2)].concat()));
            }
            Kind::Plain => {
                entry.extend(number(0x83, 2));
                entry.extend(element(0x86, b"A_PCM/INT/LIT"));
                let rate = element(0xb5, &(SCALE as f64).to_be_bytes());
                let shape = [rate, number(0x9f, 2), number(0x6264, 16)].concat();
                entry.extend(element(0xe1, &shape));
            }
            Kind::Line21 => panic!("QuickTime only"),
            Kind::Text => {
                entry.extend(number(0x83, 0x11));
                entry.extend(texts);
            }
        }
        element(0xae, &entry)
    });
    let tracks = element(0x1654_ae6b, &entries.collect::<Vec<_>>().concat());
    let end = strips.iter().flat_map(|strip| &strip.shots);
    let end = end.map(|shot| shot.at + shot.lasts).max().unwrap_or(0);
    let mut info = number(0x2a_d7b1, 1_000_000);
    if mark.length {
        info.extend(element(0x4489, &(millis(end) as f64).to_be_bytes()));
    }
    let info = element(0x1549_a966, &info);
    let seconds = strips.iter().flat_map(|strip| &strip.shots);
    let seconds: BTreeSet<_> = seconds.map(|shot| shot.at / SCALE * 1000).collect();
    let mut clusters: Vec<_> = seconds.into_iter().map(|at| (at, Vec::new())).collect();
    // The blocks of a cluster are in the order of time, as muxers have them.
    let mut blocks: Vec<(usize, i64, Vec<u8>)> = Vec::new();
    for (track, strip) in strips.iter().enumerate() {
        let mut place = 0;
        let mut latest = 0;
        for shot in &strip.shots {
            latest = latest.max(shot.at);
            let at = millis(shot.at);
            // A group of pictures stays together, unless its times do not fit.
            if shot.key || at > clusters[place].0 + 30_000 {
                let begun = |(start, _): &(i64, Vec<u8>)| *start <= at;
                place = clusters.iter().rposition(begun).unwrap_or(0);
            }
            let relative = (at - clusters[place].0) as i16;
            let [high, low] = relative.to_be_bytes();
            let flags = if shot.key { 0x80 } else { 0 };
            let id = 0x80 | (track as u8 + 1);
            let block = if strip.kind == Kind::Text {
                let block = [&[id, high, low, 0][..], &shot.bytes].concat();
                let lasts = number(0x9b, millis(shot.lasts) as u64);
                element(0xa0, &[element(0xa1, &block), lasts].concat())
            } else {
                element(0xa3, &[&[id, high, low, flags][..], &shot.bytes].concat())
            };
            blocks.push((place, latest, block));
        }
    }
    blocks.sort_by_key(|(place, at, _)| (*place, *at));
    for (place, _, block) in blocks {
        clusters[place].1.extend(block);
    }
    let seek = |id: u32, at: u64| {
        let id = element(0x53ab, &id.to_be_bytes());
        element(0x4dbb, &[id, number(0x53ac, at)].concat())
    };
    let heads = |end: u64| {
        let mut at = end;
        let mut list = Vec::new();
        for (id, element) in rest {
            list.extend(seek(*id, at));
            at += element.len() as u64;
        }
        if mark.index {
            list.extend(seek(0x1c53_bb6b, at));
        }
        element(0x114d_9b74, &list)
    };
    let mut body = [heads(0), info, tracks].concat();
    let mut cues = Vec::new();
    for (start, blocks) in &clusters {
        let place = [number(0xf7, 1), number(0xf1, body.len() as u64)].concat();
        let point = [number(0xb3, *start as u64), element(0xb7, &place)].concat();
        cues.extend(element(0xbb, &point));
        let cluster = [&number(0xe7, *start as u64)[..], blocks].concat();
        body.extend(element(0x1f43_b675, &cluster));
    }
    let front = heads(body.len() as u64);
    body[..front.len()].copy_from_slice(&front);
    for (_, element) in rest {
        body.extend(element);
    }
    if mark.index {
        body.extend(element(0x1c53_bb6b, &cues));
    }
    [head, element(0x1853_8067, &body)].concat()
}

/// A film as FLV, with its tags in the order of decoding. It can have pictures and one
/// sound with a codec.
pub fn flv(strips: &[Strip], mark: Shelfmark) -> Vec<u8> {
    let millis = |ticks: i64| (ticks * 1000 + SCALE / 2) / SCALE;
    let tag = |kind: u8, at: i64, head: &[u8], body: &[u8]| {
        let size = (head.len() + body.len()) as u32;
        let [high, time @ ..] = (at as u32).to_be_bytes();
        let start = [&[kind], &size.to_be_bytes()[1..], &time, &[high, 0, 0, 0]].concat();
        [&start, head, body, &(size + 11).to_be_bytes()].concat()
    };
    // Pictures are decoded at the times of the presentation, in order. Everything is
    // presented a little later, so that none is late.
    let sorted = |strip: &Strip| {
        let mut times: Vec<_> = strip.shots.iter().map(|shot| shot.at).collect();
        times.sort_unstable();
        times
    };
    let waits = strips.iter().flat_map(|strip| {
        let pairs = strip.shots.iter().zip(sorted(strip));
        pairs.map(|(shot, decode)| decode - shot.at)
    });
    let shift = waits.max().unwrap_or(0);
    let (mut start, mut tags) = (Vec::new(), Vec::new());
    for strip in strips {
        let is_picture = strip.kind == Kind::Picture;
        start.extend(match strip.kind {
            Kind::Picture => {
                let held = mark.order.then(|| held(&strip.shots));
                tag(9, 0, &[0x17, 0, 0, 0, 0], &avcc(held))
            }
            Kind::Sound => tag(8, 0, &[0xaf, 0], &[0x11, 0x90]),
            _ => panic!("FLV has no {:?}", strip.kind),
        });
        for (shot, decode) in strip.shots.iter().zip(sorted(strip)) {
            let shown = millis(shot.at + shift);
            tags.push(if is_picture {
                let at = millis(decode);
                let frame = if shot.key { 0x17 } else { 0x27 };
                let [_, later @ ..] = ((shown - at) as u32).to_be_bytes();
                let head = [&[frame, 1], &later[..]].concat();
                (at, shot.key, tag(9, at, &head, &shot.bytes))
            } else {
                (shown, false, tag(8, shown, &[0xaf, 1], &shot.bytes))
            });
        }
    }
    tags.sort_by_key(|(at, ..)| *at);
    let end = strips.iter().flat_map(|strip| &strip.shots);
    let end = end.map(|shot| shot.at + shot.lasts + shift).max();
    let name = |name: &str| [&(name.len() as u16).to_be_bytes(), name.as_bytes()].concat();
    let value = |value: f64| [&[0][..], &value.to_be_bytes()].concat();
    let notes = |keys: &[(i64, usize)], size: usize| {
        let mut notes = [&[2][..], &name("onMetaData"), &[8, 0, 0, 0, 0]].concat();
        let mut add = |field, number| notes.extend([name(field), value(number)].concat());
        if mark.length {
            add("duration", end.unwrap_or(0) as f64 / SCALE as f64);
            add("filesize", size as f64);
        }
        if mark.lasting {
            add("framerate", SCALE as f64 / FRAME as f64);
        }
        if mark.index {
            notes.extend([name("keyframes"), vec![3]].concat());
            let times: Vec<_> = keys.iter().map(|key| key.0 as f64 / 1000.).collect();
            let places: Vec<_> = keys.iter().map(|key| key.1 as f64).collect();
            for (field, list) in [("filepositions", places), ("times", times)] {
                let count = (list.len() as u32).to_be_bytes();
                let list: Vec<_> = list.into_iter().flat_map(value).collect();
                notes.extend([name(field), vec![10], count.to_vec(), list].concat());
            }
            notes.extend([0, 0, 9]);
        }
        tag(18, 0, &notes, &[0, 0, 9])
    };
    let keys: Vec<_> = tags
        .iter()
        .filter(|tag| tag.1)
        .map(|tag| (tag.0, 0))
        .collect();
    let mut place = 13 + notes(&keys, 0).len() + start.len();
    let mut keys = Vec::new();
    for (at, is_key, tag) in &tags {
        if *is_key {
            keys.push((*at, place));
        }
        place += tag.len();
    }
    let kinds = strips
        .iter()
        .map(|strip| if strip.kind == Kind::Picture { 1 } else { 4 });
    let head = [b'F', b'L', b'V', 1, kinds.sum(), 0, 0, 0, 9, 0, 0, 0, 0];
    let tags: Vec<_> = tags.into_iter().flat_map(|tag| tag.2).collect();
    [&head[..], &notes(&keys, place), &start, &tags].concat()
}
