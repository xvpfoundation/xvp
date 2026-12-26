//! Small films that tests make up. Every sample says where it belongs, so that a test
//! can tell what an output shows.

use xvp_core::time::Time;

/// Pictures per second.
pub const RATE: i64 = 25;
/// Ticks of the clocks of the pictures and of the sound.
const TICKS: i64 = 90_000;
const HERTZ: i64 = 48_000;
/// Samples in a block of sound, and its bytes.
const BLOCK: i64 = 1024;
const SOUND: usize = 200;

/// Baseline, 640 pictures wide or not: nobody decodes this.
pub const SPS: [u8; 23] = [
    0x67, 0x42, 0xc0, 0x0a, 0xd9, 0x04, 0x26, 0xc0, 0x44, 0, 0, 3, 0, 4, 0, 0, 3, 0, 0x50, 0x3c,
    0x48, 0x99, 0x20,
];
pub const PPS: [u8; 4] = [0x68, 0xcb, 0x8c, 0xb2];

/// What to make.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// Bytes in a picture. None without pictures.
    pub pictures: Option<usize>,
    pub sound: bool,
    /// Whether the pictures carry captions: the second in which their segment begins, for
    /// one second.
    pub captions: bool,
    /// Tells one quality or language from another.
    pub mark: u8,
}

/// What a sample says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    pub mark: u8,
    /// Its time on the clock of the media.
    pub at: Time,
}

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// A box of MP4.
pub fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let size = body.len() as u32 + 8;
    join(&[&size.to_be_bytes(), name, &body])
}

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

/// A track with one or more descriptions of its samples. `media` has its length and the
/// tables of the samples, if they are in one file with it.
fn trak(
    id: u32,
    handler: &[u8; 4],
    scale: i64,
    entries: &[Vec<u8>],
    media: Option<(u32, Vec<u8>)>,
) -> Vec<u8> {
    let (length, tables) = media.unwrap_or_else(|| {
        let empty = |name, count: usize| atom(name, &[&vec![0; count]]);
        let tables = [
            empty(b"stts", 8),
            empty(b"stsc", 8),
            empty(b"stsz", 12),
            empty(b"stco", 8),
        ];
        (0, tables.concat())
    });
    let mut place = [0; 17];
    // The picture as it is: neither turned nor moved.
    (place[6], place[10], place[14]) = (1 << 16, 1 << 16, 1 << 30);
    let tkhd = atom(b"tkhd", &[&words(&[7, 0, 0, id]), &words(&place)]);
    let mdhd = [0, 0, 0, scale as u32, length, 0x55c4_0000];
    let mdhd = atom(b"mdhd", &[&words(&mdhd)]);
    let hdlr = atom(b"hdlr", &[&[0; 8], handler, &[0; 13]]);
    let count = entries.len() as u32;
    let stsd = atom(b"stsd", &[&words(&[0, count]), &entries.concat()]);
    let stbl = atom(b"stbl", &[&stsd, &tables]);
    let minf = atom(b"minf", &[&stbl]);
    atom(b"trak", &[&tkhd, &atom(b"mdia", &[&mdhd, &hdlr, &minf])])
}

/// How the pictures are coded, with a level that is higher by some.
fn config(higher: u8) -> Vec<u8> {
    let mut sps = SPS;
    sps[3] += higher;
    join(&[
        &[1],
        &sps[1..4],
        &[255, 225, 0, sps.len() as u8],
        &sps,
        &[1, 0, 4],
        &PPS,
    ])
}

fn avc(higher: u8) -> Vec<u8> {
    let mut entry = vec![0; 78];
    entry[7] = 1;
    entry[24..28].copy_from_slice(&[2, 128, 1, 104]);
    atom(b"avc1", &[&entry, &atom(b"avcC", &[&config(higher)])])
}

fn aac() -> Vec<u8> {
    let mut entry = vec![0; 28];
    entry[7] = 1;
    entry[17] = 2;
    entry[24..28].copy_from_slice(&((HERTZ as u32) << 16).to_be_bytes());
    let decoder = join(&[&[4, 17, 0x40], &[0; 12], &[5, 2, 0x11, 0x90]]);
    let stream = join(&[&[3, 3 + decoder.len() as u8, 0, 1, 0], &decoder]);
    let esds = atom(b"esds", &[&[0; 4], &stream]);
    atom(b"mp4a", &[&entry, &esds])
}

/// The setup for all segments of a shape.
pub fn setup(shape: Shape) -> Vec<u8> {
    setup_with(1, shape)
}

/// The same for pictures with several descriptions, each with a higher level.
pub fn setup_with(count: u8, shape: Shape) -> Vec<u8> {
    let mut parts = atom(b"mvhd", &[&words(&[0, 0, 0, 1000, 0]), &[0; 80]]);
    let mut extends = Vec::new();
    let mut add = |id, trak: Vec<u8>| {
        parts.extend(trak);
        extends.extend(atom(b"trex", &[&words(&[0, id, 1, 0, 0, 0])]));
    };
    if shape.pictures.is_some() {
        let entries: Vec<_> = (0..count).map(avc).collect();
        add(1, trak(1, b"vide", TICKS, &entries, None));
    }
    if shape.sound {
        add(2, trak(2, b"soun", HERTZ, &[aac()], None));
    }
    let moov = atom(b"moov", &[&parts, &atom(b"mvex", &[&extends])]);
    join(&[&atom(b"ftyp", &[b"iso6\0\0\0\0"]), &moov])
}

/// The same media or setup with pictures that need another decoder.
pub fn another(mut bytes: Vec<u8>) -> Vec<u8> {
    let at = bytes.windows(SPS.len()).position(|part| part == SPS);
    // The level.
    bytes[at.unwrap() + 3] = 0x0b;
    bytes
}

fn label(mark: u8, at: Time) -> Vec<u8> {
    join(&[&[mark], &at.units().to_be_bytes()])
}

/// Read what a sample says about itself.
pub fn read(sample: &[u8]) -> Label {
    // Behind the length and the header of a picture, which sound does not have.
    let mark = [0, 0, 0, 1];
    let sample = if sample.len() == SOUND {
        sample
    } else if sample.starts_with(&mark) {
        // A mark instead of the length, and the picture is the last unit of a few.
        let mut marks = sample[..64].windows(4);
        let last = marks.rposition(|bytes| bytes == mark).unwrap();
        &sample[last + 8..]
    } else {
        let size = 4 + usize::from(sample[3]);
        let captions = if sample[4] == 6 { size } else { 0 };
        &sample[captions + 8..]
    };
    // A transport stream cannot have some bytes, so they are spread out.
    let digits: Vec<_> = sample[..18].iter().map(|byte| byte & 15).collect();
    let bytes: Vec<_> = digits
        .as_chunks()
        .0
        .iter()
        .map(|[a, b]| a << 4 | b)
        .collect();
    let at = i64::from_be_bytes(bytes[1..9].try_into().unwrap());
    let millis = i128::from(at) * 1_000_000 / i128::from(Time::PER_SECOND);
    Label {
        mark: bytes[0],
        at: Time::from_micros(millis as i64),
    }
}

fn spread(label: &[u8]) -> Vec<u8> {
    let halves = label.iter().flat_map(|byte| [byte >> 4, byte & 15]);
    halves.map(|half| half | 0x40).collect()
}

/// The message with one pair of letters of the captions, and with all of the digital ones.
fn caption(second: i64, number: usize) -> Vec<u8> {
    let text = format!("{second:04}").into_bytes();
    let pair = match number {
        // What follows is on the screen at once.
        0 => [0x14, 0x29],
        1 => [text[0], text[1]],
        2 => [text[2], text[3]],
        25 => [0x14, 0x2c],
        _ => [0, 0],
    };
    let odd = |byte: u8| byte | ((byte.count_ones() + 1) as u8 & 1) << 7;
    let [a, b] = pair.map(odd);
    // Packets have numbers, and the first pair of each one says so.
    let packet = (second / 2 % 2) as u8 * 0x80;
    let digital = match number {
        // A window with text.
        0 => join(&[
            &[packet | 7, 0x2c, 0x98, 0x20, 0, 0, 1, 0x29, 0, b'D'],
            &text,
        ]),
        25 => vec![packet | 0x42, 0x22, 0x88, 1],
        _ => Vec::new(),
    };
    let mut pairs = vec![0xfc, a, b];
    for (at, pair) in digital.chunks(2).enumerate() {
        pairs.push(if at == 0 { 0xff } else { 0xfe });
        pairs.extend(pair);
    }
    let count = (pairs.len() / 3) as u8;
    let head = [0xb5, 0, 0x31, b'G', b'A', b'9', b'4', 3, 0x40 | count, 0xff];
    let size = head.len() + pairs.len() + 1;
    join(&[&[6, 4, size as u8], &head, &pairs, &[0xff, 0x80]])
}

struct Sample {
    /// In ticks of its track.
    at: i64,
    key: bool,
    /// Another unit in front of the picture.
    before: Option<Vec<u8>>,
    bytes: Vec<u8>,
}

fn time(ticks: i64, scale: i64) -> Time {
    Time::from_micros(ticks * 1_000_000 / scale)
}

/// The pictures that begin in a stretch, in milliseconds. The first one is a key picture
/// if it begins a segment.
fn pictures(shape: Shape, from: i64, until: i64, key: bool) -> Vec<Sample> {
    let Some(size) = shape.pictures else {
        return Vec::new();
    };
    let first = |at: i64| (at * RATE + 999).div_euclid(1000);
    let numbers = first(from)..first(until);
    let start = numbers.start;
    let picture = |number| {
        let at = number * TICKS / RATE;
        let key = key && number == start;
        let kind = if key { [0x65, 0x88] } else { [0x41, 0x9a] };
        let mut bytes = join(&[&kind, &[0x80, 0x0f]]);
        bytes.extend(spread(&label(shape.mark, time(at, TICKS))));
        bytes.resize(size, 0x55);
        let place = (number - start) as usize;
        let before = shape.captions.then(|| caption(from / 1000, place));
        Sample {
            at,
            key,
            before,
            bytes,
        }
    };
    numbers.map(picture).collect()
}

fn sound(shape: Shape, from: i64, until: i64) -> Vec<Sample> {
    let first = |at: i64| (at * HERTZ + 1000 * BLOCK - 1).div_euclid(1000 * BLOCK);
    let block = |number| {
        let at = number * BLOCK;
        let mut bytes = spread(&label(shape.mark, time(at, HERTZ)));
        bytes.resize(SOUND, 0x55);
        Sample {
            at,
            key: true,
            before: None,
            bytes,
        }
    };
    let numbers = first(from)..first(until);
    let blocks = numbers.filter(|_| shape.sound).map(block);
    blocks.collect()
}

/// A piece of streamed MP4 with everything that begins in a stretch of the clock of the
/// media, in milliseconds.
pub fn piece(shape: Shape, from: i64, until: i64, key: bool) -> Vec<u8> {
    piece_with(1, shape, from, until, key)
}

/// The same for pictures that a description with some number is for.
pub fn piece_with(number: u32, shape: Shape, from: i64, until: i64, key: bool) -> Vec<u8> {
    let tracks = [
        (1, TICKS / RATE, pictures(shape, from, until, key)),
        (2, BLOCK, sound(shape, from, until)),
    ];
    let fragment = |mut offset: usize| {
        let mut trafs = Vec::new();
        for (id, duration, samples) in &tracks {
            let Some(first) = samples.first() else {
                continue;
            };
            let prefix = if *id == 1 { 4 } else { 0 };
            let number = if *id == 1 { number } else { 1 };
            let tfhd = words(&[0x2_000a, *id, number, *duration as u32]);
            let tfhd = atom(b"tfhd", &[&tfhd]);
            let tfdt = atom(b"tfdt", &[&[1, 0, 0, 0], &first.at.to_be_bytes()]);
            let mut run = vec![0x601, samples.len() as u32, offset as u32];
            for sample in samples {
                let flags = if sample.key { 0x200_0000 } else { 0x101_0000 };
                let before = sample.before.as_ref().map_or(0, |unit| unit.len() + 4);
                let size = sample.bytes.len() + prefix + before;
                run.extend([size as u32, flags]);
                offset += size;
            }
            let trun = atom(b"trun", &[&words(&run)]);
            trafs.extend(atom(b"traf", &[&tfhd, &tfdt, &trun]));
        }
        atom(b"moof", &[&atom(b"mfhd", &[&words(&[0, 1])]), &trafs])
    };
    let size = fragment(0).len();
    let mut data = Vec::new();
    for (id, _, samples) in &tracks {
        for Sample { bytes, before, .. } in samples {
            if let Some(before) = before {
                data.extend((before.len() as u32).to_be_bytes());
                data.extend(before);
            }
            if *id == 1 {
                data.extend((bytes.len() as u32).to_be_bytes());
            }
            data.extend(bytes);
        }
    }
    join(&[&fragment(size + 8), &atom(b"mdat", &[&data])])
}

/// A whole film in one file, with a key picture every two seconds. Its index is in front
/// or, as cameras write it, at the end.
pub fn film(shape: Shape, length: i64, front: bool) -> Vec<u8> {
    const STEP: i64 = 2_000;
    let mut data = Vec::new();
    let mut chunks = [Vec::new(), Vec::new()];
    let mut sizes = [Vec::new(), Vec::new()];
    for from in (0..length).step_by(STEP as usize) {
        let until = (from + STEP).min(length);
        let all = [
            pictures(shape, from, until, true),
            sound(shape, from, until),
        ];
        for (track, samples) in all.into_iter().enumerate() {
            chunks[track].push((data.len(), samples.len()));
            for Sample { bytes, .. } in samples {
                let start = data.len();
                if track == 0 {
                    data.extend((bytes.len() as u32).to_be_bytes());
                }
                data.extend(bytes);
                sizes[track].push((data.len() - start) as u32);
            }
        }
    }
    let table = |name, rows: &[Vec<u32>]| {
        let count = [0, rows.len() as u32];
        atom(name, &[&words(&count), &words(&rows.concat())])
    };
    let index = |base: usize| {
        let mut parts = atom(
            b"mvhd",
            &[&words(&[0, 0, 0, 1000, length as u32]), &[0; 80]],
        );
        let tracks = [
            (1, b"vide", TICKS, avc(0), TICKS / RATE),
            (2, b"soun", HERTZ, aac(), BLOCK),
        ];
        for (track, (id, handler, scale, entry, step)) in tracks.into_iter().enumerate() {
            let (chunks, sizes) = (&chunks[track], &sizes[track]);
            let count = sizes.len() as u32;
            if count == 0 {
                continue;
            }
            let numbered = chunks.iter().zip(1..);
            let counts = numbered.map(|((_, count), number)| vec![number, *count as u32, 1]);
            let counts: Vec<_> = counts.collect();
            let places = chunks.iter().map(|(at, _)| vec![(base + at) as u32]);
            let places: Vec<_> = places.collect();
            let mut tables = [
                table(b"stts", &[vec![count, step as u32]]),
                table(b"stsc", &counts),
                atom(b"stsz", &[&words(&[0, 0, count]), &words(sizes)]),
                table(b"stco", &places),
            ]
            .concat();
            if id == 1 {
                let keys = (1..=count).step_by((RATE * STEP / 1000) as usize);
                let keys: Vec<_> = keys.map(|key| vec![key]).collect();
                tables.extend(table(b"stss", &keys));
            }
            let media = Some((count * step as u32, tables));
            parts.extend(trak(id, handler, scale, &[entry], media));
        }
        atom(b"moov", &[&parts])
    };
    let head = atom(b"ftyp", &[b"isom\0\0\0\0"]);
    let size = index(0).len();
    let media = atom(b"mdat", &[&data]);
    if front {
        join(&[&head, &index(head.len() + size + 8), &media])
    } else {
        join(&[&head, &media, &index(head.len() + 8)])
    }
}

/// The same film as FLV, which has no index at all.
pub fn flv(shape: Shape, length: i64) -> Vec<u8> {
    let mut tags = vec![
        (0, 9, join(&[&[0x17, 0, 0, 0, 0], &config(0)])),
        (0, 8, vec![0xaf, 0, 0x11, 0x90]),
    ];
    for from in (0..length).step_by(2_000) {
        let until = (from + 2_000).min(length);
        for Sample { at, key, bytes, .. } in pictures(shape, from, until, true) {
            let head = [if key { 0x17 } else { 0x27 }, 1, 0, 0, 0];
            let size = (bytes.len() as u32).to_be_bytes();
            tags.push((at * 1000 / TICKS, 9, join(&[&head, &size, &bytes])));
        }
        for Sample { at, bytes, .. } in sound(shape, from, until) {
            tags.push((at * 1000 / HERTZ, 8, join(&[&[0xaf, 1], &bytes])));
        }
    }
    tags.sort_by_key(|tag| tag.0);
    let mut out = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
    for (at, kind, bytes) in tags {
        let [high, time @ ..] = (at as u32).to_be_bytes();
        let size = bytes.len() as u32;
        out.push(kind);
        out.extend(join(&[&size.to_be_bytes()[1..], &time, &[high, 0, 0, 0]]));
        out.extend(join(&[&bytes, &(size + 11).to_be_bytes()]));
    }
    out
}

/// A sample for another kind of file: when it begins and how long it lasts, in ticks of the
/// sound, whether it is a key, and its bytes.
pub type Part = (i64, i64, bool, Vec<u8>);

/// The pictures and the sound of such a film.
pub fn samples(shape: Shape, length: i64) -> [Vec<Part>; 2] {
    let mut tracks = [Vec::new(), Vec::new()];
    for from in (0..length).step_by(2_000) {
        let until = (from + 2_000).min(length);
        for Sample { at, key, bytes, .. } in pictures(shape, from, until, true) {
            let size = (bytes.len() as u32).to_be_bytes();
            let bytes = join(&[&size, &bytes]);
            tracks[0].push((at * HERTZ / TICKS, HERTZ / RATE, key, bytes));
        }
        for Sample { at, bytes, .. } in sound(shape, from, until) {
            tracks[1].push((at, BLOCK, true, bytes));
        }
    }
    tracks
}

fn checksum(section: &[u8]) -> u32 {
    let step = |value: u32| (value << 1) ^ if value >> 31 != 0 { 0x04c1_1db7 } else { 0 };
    let turn = |value: u32, byte: &u8| (0..8).fold(value ^ u32::from(*byte) << 24, |v, _| step(v));
    section.iter().fold(u32::MAX, turn)
}

/// Writes a transport stream.
#[derive(Default)]
struct Packets {
    out: Vec<u8>,
    counts: std::collections::HashMap<u16, u8>,
}

impl Packets {
    fn put(&mut self, id: u16, mut bytes: &[u8]) {
        let mut first = 0x40;
        while !bytes.is_empty() {
            let count = self.counts.entry(id).or_default();
            let [high, low] = id.to_be_bytes();
            let filled = bytes.len() < 184;
            let control = if filled { 0x30 } else { 0x10 };
            self.out.extend([0x47, first | high, low, control | *count]);
            *count = (*count + 1) & 15;
            if filled {
                let size = 183 - bytes.len();
                self.out.push(size as u8);
                if size > 0 {
                    self.out.push(0);
                    self.out.resize(self.out.len() + size - 1, 0xff);
                }
            }
            let (now, rest) = bytes.split_at(bytes.len().min(184));
            self.out.extend(now);
            (bytes, first) = (rest, 0);
        }
    }

    fn table(&mut self, id: u16, body: &[u8]) {
        let mut table = body.to_vec();
        table.extend(checksum(body).to_be_bytes());
        table.insert(0, 0);
        table.resize(184, 0xff);
        self.put(id, &table);
    }

    fn picture(&mut self, shape: Shape, sample: Sample, headed: bool) {
        let mut unit = Vec::new();
        if sample.key && headed {
            unit.extend(headers(shape));
        }
        for part in sample.before.iter().chain([&sample.bytes]) {
            unit.extend(join(&[&[0, 0, 0, 1], part]));
        }
        self.sample(0x100, 0xe0, sample.at, &unit);
    }

    fn sample(&mut self, id: u16, stream: u8, at: i64, bytes: &[u8]) {
        let part = |shift: i64| (at >> shift) as u8;
        let time = [
            0x21 | (part(30) & 7) << 1,
            part(22),
            part(14) | 1,
            part(7),
            part(0) << 1 | 1,
        ];
        let size = if stream == 0xe0 {
            0
        } else {
            bytes.len() as u16 + 8
        };
        let [high, low] = size.to_be_bytes();
        let head = [0, 0, 1, stream, high, low, 0x80, 0x80, 5];
        self.put(id, &join(&[&head, &time, bytes]));
    }
}

/// What a segment of a transport stream leaves to those before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lacks {
    #[default]
    Nothing,
    /// How the pictures are coded.
    Headers,
    /// That, and which streams there are.
    Tables,
}

/// The header of all pictures, whose level tells whose it is.
fn sps(shape: Shape) -> [u8; 23] {
    let mut sps = SPS;
    sps[3] += shape.mark;
    sps
}

/// What stands in front of a key picture.
fn headers(shape: Shape) -> Vec<u8> {
    let start = [0, 0, 0, 1];
    join(&[&start, &sps(shape), &start, &PPS])
}

fn tables(shape: Shape, out: &mut Packets) {
    out.table(0, &[0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe0, 0x50]);
    let mut streams = Vec::new();
    if shape.pictures.is_some() {
        streams.extend([0x1b, 0xe1, 0, 0xf0, 0]);
    }
    if shape.sound {
        streams.extend([0x0f, 0xe1, 1, 0xf0, 0]);
    }
    let clock = if shape.pictures.is_some() { 0 } else { 1 };
    let head = [
        2,
        0xb0,
        13 + streams.len() as u8,
        0,
        1,
        0xc1,
        0,
        0,
        0xe1,
        clock,
        0xf0,
        0,
    ];
    out.table(0x50, &join(&[&head, &streams]));
}

/// The same as a transport stream.
pub fn transport(shape: Shape, from: i64, until: i64) -> Vec<u8> {
    transport_without(Lacks::Nothing, shape, from, until)
}

/// The same with something missing.
pub fn transport_without(lacks: Lacks, shape: Shape, from: i64, until: i64) -> Vec<u8> {
    let mut out = Packets::default();
    if lacks != Lacks::Tables {
        tables(shape, &mut out);
    }
    let mut sound = sound(shape, from, until).into_iter().peekable();
    for sample in pictures(shape, from, until, true) {
        // A sender mixes them by their times.
        while let Some(Sample { at, bytes, .. }) =
            sound.next_if(|sound| sound.at * TICKS / HERTZ < sample.at)
        {
            out.sample(0x101, 0xc0, at * TICKS / HERTZ, &frame(&bytes));
        }
        out.picture(shape, sample, lacks == Lacks::Nothing);
    }
    for Sample { at, bytes, .. } in sound {
        out.sample(0x101, 0xc0, at * TICKS / HERTZ, &frame(&bytes));
    }
    out.out
}

/// A stream with nothing but pictures, each of which lasts for so many ticks of the clock.
pub fn uneven(shape: Shape, lengths: &[i64]) -> Vec<u8> {
    let mut out = Packets::default();
    tables(shape, &mut out);
    let mut at = TICKS;
    let count = lengths.len() as i64;
    for (picture, length) in pictures(shape, 0, count * 1000 / RATE, true)
        .into_iter()
        .zip(lengths)
    {
        out.picture(shape, Sample { at, ..picture }, true);
        at += length;
    }
    out.out
}

/// What a transport stream says in front of all its segments.
pub fn opening(shape: Shape) -> Vec<u8> {
    let mut out = Packets::default();
    tables(shape, &mut out);
    out.sample(0x100, 0xe0, 0, &headers(shape));
    out.out
}

/// Segments that are cut out of one broadcast wherever a key picture begins, which can be
/// within a packet of sound. The times are where they begin and where the last one ends.
pub fn broadcast(shape: Shape, times: &[i64]) -> Vec<Vec<u8>> {
    const PACKET: usize = 188;
    let mut show = Packets::default();
    let blocks = sound(shape, times[0], times[times.len() - 1]);
    let mut groups = blocks.chunks(3).peekable();
    // The end of a packet of sound comes behind the next picture.
    let mut late = Vec::new();
    let mut segments = Vec::new();
    for part in times.windows(2) {
        tables(shape, &mut show);
        for sample in pictures(shape, part[0], part[1], true) {
            let end = (sample.at + TICKS / RATE) * HERTZ / TICKS;
            show.picture(shape, sample, true);
            show.out.append(&mut late);
            while let Some(group) = groups.next_if(|group| group[0].at < end) {
                show.out.append(&mut late);
                let bytes: Vec<_> = group.iter().flat_map(|s| frame(&s.bytes)).collect();
                show.sample(0x101, 0xc0, group[0].at * TICKS / HERTZ, &bytes);
                late = show.out.split_off(show.out.len() - 2 * PACKET);
            }
        }
        segments.push(std::mem::take(&mut show.out));
    }
    segments.last_mut().unwrap().append(&mut late);
    segments
}

/// A block of AAC with a header of its own.
fn frame(block: &[u8]) -> Vec<u8> {
    let size = block.len() + 7;
    let head = [
        0xff,
        0xf1,
        0x4c,
        0x80 | (size >> 11) as u8,
        (size >> 3) as u8,
        (size << 5) as u8 | 0x1f,
        0xfc,
    ];
    join(&[&head, block])
}

/// Sound without a container, behind a tag with its time.
pub fn bare(shape: Shape, from: i64, until: i64) -> Vec<u8> {
    let blocks = sound(shape, from, until);
    let ticks = (blocks[0].at * TICKS / HERTZ).to_be_bytes();
    let body = join(&[b"com.apple.streaming.transportStreamTimestamp\0", &ticks]);
    let size = body.len() as u8;
    let mut out = join(&[
        b"ID3\x04\0\0\0\0\0",
        &[size + 10],
        b"PRIV\0\0\0",
        &[size, 0, 0],
        &body,
    ]);
    blocks
        .iter()
        .for_each(|block| out.extend(frame(&block.bytes)));
    out
}

#[test]
fn the_films_of_the_tests_are_what_the_core_reads() {
    use xvp_core::{
        fragment::Header,
        transmux::{Accepts, Past, transport_stream_with},
    };
    let shape = Shape {
        pictures: Some(300),
        sound: true,
        captions: true,
        mark: 7,
    };
    let header = Header::read(&setup(shape)).unwrap();
    let bytes = piece(shape, 10_000, 12_000, true);
    let samples = header.samples(&bytes).unwrap();
    let film = transport(shape, 10_000, 12_000);
    let (converted, _) = transport_stream_with(&film, Accepts::ALL, &Past::default()).unwrap();
    let own = Header::read(&converted.bytes).unwrap();
    let others = own.samples(&converted.bytes).unwrap();
    for (header, samples, bytes) in [(&header, samples, &bytes), (&own, others, &converted.bytes)] {
        assert_eq!(header.tracks().len(), 2);
        assert_eq!(samples.iter().filter(|s| s.track == 0).count(), 50);
        assert_eq!(samples.iter().filter(|s| s.track == 1).count(), 94);
        for sample in samples {
            let label = read(&bytes[sample.offset..][..sample.size]);
            let near = label.at.is_near(sample.present, Time::from_millis(1));
            assert!(near && label.mark == 7, "{label:?} {sample:?}");
        }
    }
}
