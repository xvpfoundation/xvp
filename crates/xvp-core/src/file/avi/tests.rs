use super::*;
use crate::file::{self, File};

const MPEG4: [u8; 4] = *b"XVID";
const H264: [u8; 4] = *b"H264";

fn word(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut all = [&name[..], &word(body.len() as u32), body].concat();
    all.resize(all.len().next_multiple_of(2), 0);
    all
}

fn list(name: &[u8; 4], kind: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
    chunk(name, &[&kind[..], &parts.concat()].concat())
}

/// How a stream counts: the length of a unit in ticks, ticks per second, units before
/// the first one, and bytes in a unit.
type Count = (u32, u32, u32, u32);

fn stream(kind: &[u8; 4], count: Count, format: &[u8], rest: &[u8]) -> Vec<u8> {
    let (step, scale, start, unit) = count;
    let mut head = [0; 56];
    head[..4].copy_from_slice(kind);
    for (at, value) in [(20, step), (24, scale), (28, start), (44, unit)] {
        head[at..at + 4].copy_from_slice(&word(value));
    }
    let parts = [chunk(b"strh", &head), chunk(b"strf", format), rest.to_vec()];
    list(b"LIST", b"strl", &parts)
}

fn picture(codec: [u8; 4], extra: &[u8]) -> Vec<u8> {
    let mut format = [&word(40)[..], &word(64), &word(48), &word(0), &codec].concat();
    format.resize(40, 0);
    format.extend(extra);
    format
}

/// Pictures, 25 of them a second.
fn film(codec: [u8; 4]) -> Vec<u8> {
    stream(b"vids", (1, 25, 0, 0), &picture(codec, &[]), &[])
}

fn wave(tag: u16, rate: u32, channels: u16, block: u16, bits: u16) -> Vec<u8> {
    let half = |value: u16| value.to_le_bytes();
    let speed = word(rate * u32::from(block));
    [
        &half(tag)[..],
        &half(channels),
        &word(rate),
        &speed,
        &half(block),
        &half(bits),
        &half(0),
    ]
    .concat()
}

/// The number of a stream, the end of a name, data, and whether decoding can start.
type Item<'a> = (u8, &'a [u8; 2], &'a [u8], bool);

fn name(stream: u8, end: [u8; 2]) -> [u8; 4] {
    [b'0', b'0' + stream, end[0], end[1]]
}

/// The list of media and its old index, with places from the list or from `base`.
fn media(items: &[Item], base: u32) -> Vec<u8> {
    let (mut body, mut index) = (Vec::new(), Vec::new());
    for &(stream, end, data, key) in items {
        let name = name(stream, *end);
        let at = base + 4 + body.len() as u32;
        let size = word(data.len() as u32);
        index.extend([name, word(if key { 16 } else { 0 }), word(at), size].concat());
        body.extend(chunk(&name, data));
    }
    let movi = list(b"LIST", b"movi", &[body]);
    [movi, chunk(b"idx1", &index)].concat()
}

fn whole(streams: &[Vec<u8>], rest: &[u8]) -> Vec<u8> {
    let head = list(
        b"LIST",
        b"hdrl",
        &[chunk(b"avih", &[0; 56]), streams.concat()],
    );
    list(b"RIFF", b"AVI ", &[head, rest.to_vec()])
}

fn build(streams: &[Vec<u8>], items: &[Item]) -> Vec<u8> {
    whole(streams, &media(items, 0))
}

fn open(bytes: &[u8]) -> File {
    file::open(bytes).expect("a file that a reader understands")
}

fn read(file: &File, bytes: &[u8], track: usize, seconds: f64) -> Vec<Sample> {
    file::samples(file, bytes, track, seconds)
}

/// Whole packets with their times, put together from all parts.
fn packets(samples: &[Sample], bytes: &[u8]) -> Vec<(i64, Vec<u8>)> {
    let mut all: Vec<(i64, Vec<u8>)> = Vec::new();
    let mut more = false;
    for sample in samples {
        let data = &bytes[sample.offset as usize..][..sample.size as usize];
        match all.last_mut() {
            Some((time, last)) if more => {
                assert_eq!(*time, sample.time);
                last.extend(data);
            }
            _ => all.push((sample.time, data.to_vec())),
        }
        more = sample.more;
    }
    assert!(!more, "a frame without its end");
    all
}

/// Bits from pairs of a value and a length, and then ones up to a whole byte.
fn bits(fields: &[(u32, usize)]) -> Vec<u8> {
    let each = fields
        .iter()
        .flat_map(|&(value, count)| (0..count).rev().map(move |bit| value >> bit & 1));
    let mut all: Vec<_> = each.collect();
    all.resize(all.len().next_multiple_of(8), 1);
    all.chunks(8)
        .map(|byte| byte.iter().fold(0, |all, &bit| all << 1 | bit as u8))
        .collect()
}

/// A number in the code that H.264 calls ue(v).
fn golomb(value: u32) -> (u32, usize) {
    (value + 1, 2 * (value + 1).ilog2() as usize + 1)
}

fn unit(kind: u8, body: &[u8]) -> Vec<u8> {
    [&[0, 0, 1, kind][..], body].concat()
}

/// Headers of H.264 in Main profile that say how many pictures wait for others.
fn headers(held: Option<u32>) -> Vec<u8> {
    headers_with(held, 4)
}

/// The same for pictures whose number has this many bits.
fn headers_with(held: Option<u32>, bits_of_number: u32) -> Vec<u8> {
    let mut fields = vec![(77, 8), (0, 8), (30, 8)];
    fields.extend([0, 0, 0, bits_of_number - 4, 2].map(golomb));
    fields.push((0, 1));
    fields.extend([golomb(3), golomb(2), (0b110, 3)]);
    fields.push((held.is_some().into(), 1));
    if let Some(held) = held {
        fields.extend([(0, 8), (1, 1), (1, 1)]);
        fields.extend([0, 0, 0, 0, held, 2].map(golomb));
    }
    [unit(0x67, &bits(&fields)), unit(0x68, &[0xce, 0x38, 0x80])].concat()
}

/// A picture of H.264 with the lower part of its number.
fn slice(kind: u8, number: u32) -> Vec<u8> {
    slice_with(kind, number, 4)
}

fn slice_with(kind: u8, number: u32, bits_of_number: usize) -> Vec<u8> {
    let mut fields = vec![golomb(0), golomb(0), golomb(0), (1, 4)];
    if kind & 31 == 5 {
        fields.push(golomb(0));
    }
    fields.push((number, bits_of_number));
    unit(kind, &[bits(&fields), vec![0xff; 40]].concat())
}

/// Headers of MPEG-4 video at 64x48 with this shape of its samples.
fn layer(aspect: u32) -> Vec<u8> {
    let shape = [(0, 1), (1, 8), (0, 1), (aspect, 4), (0, 1), (0, 2), (1, 1)];
    let clock = [(25, 16), (1, 1), (0, 1), (1, 1)];
    let size = [(64, 13), (1, 1), (48, 13), (1, 1)];
    unit(0x20, &bits(&[&shape[..], &clock, &size].concat()))
}

/// A picture of MPEG-4: 0 on its own, 1 from one before, 2 from both sides, 3 from one
/// that moved as a whole.
fn plane(kind: u8) -> Vec<u8> {
    unit(0xb6, &[kind << 6 | 0x15, 7, 7, 7])
}

/// A frame of MP3 in mono: 32 kbit/s at 48 kHz, so 96 bytes for 24 ms.
fn tone(fill: u8) -> Vec<u8> {
    let mut frame = vec![fill; 96];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x14, 0xc0]);
    frame
}

/// The header of a stream of such frames that counts its bytes.
fn tones() -> Vec<u8> {
    stream(b"auds", (1, 4000, 0, 1), &wave(0x55, 48_000, 1, 1, 0), &[])
}

#[test]
fn the_place_of_a_picture_is_its_time() {
    let first = [layer(1), plane(0)].concat();
    let late = stream(b"vids", (1001, 24_000, 3, 0), &picture(MPEG4, &[]), &[]);
    let file = build(
        &[late],
        &[
            (0, b"dc", &first, true),
            (0, b"dc", &plane(1), false),
            (0, b"dc", &[], false),
            (0, b"dc", &[], false),
            (0, b"db", &plane(1), false),
            (0, b"dc", &[], false),
        ],
    );
    let known = open(&file);
    let about = known.about();
    assert_eq!(known.format(), "avi");
    assert_eq!(
        (about.tracks[0].codec, about.tracks[0].scale),
        ("mpeg4", 24_000)
    );
    assert_eq!(about.origin, 3003. / 24_000.);
    assert!((about.duration - 6006. / 24_000.).abs() < 1e-9);
    let samples = read(&known, &file, 0, 0.);
    let times: Vec<_> = samples
        .iter()
        .map(|s| (s.time, s.duration, s.key))
        .collect();
    // Empty chunks are no pictures, but they take their time.
    assert_eq!(
        times,
        [(3003, 1001, true), (4004, 3003, false), (7007, 2002, false)]
    );
    assert_eq!(packets(&samples, &file)[0].1, first);
}

#[test]
fn a_seek_to_a_rounded_time_finds_its_picture() {
    let first = [layer(1), plane(0)].concat();
    let picture = plane(1);
    let item = |i| -> Item {
        let key = i % 4 == 0;
        (0, b"dc", if key { &first } else { &picture }, key)
    };
    let items: Vec<Item> = (0..12).map(item).collect();
    let head = stream(b"vids", (1, 24, 0, 0), &self::picture(MPEG4, &[]), &[]);
    let file = build(&[head], &items);
    let known = open(&file);
    // The picture begins after 1/6 of a second.
    for (seconds, start) in [(0.166_667, 4), (0.166_666_2, 4), (0.166_665_7, 0)] {
        assert_eq!(read(&known, &file, 0, seconds)[0].time, start, "{seconds}");
    }
}

#[test]
fn places_in_the_old_index_count_from_the_media_or_from_the_file() {
    let first = [layer(1), plane(0)].concat();
    let items: [Item; 3] = [
        (0, b"dc", &first, true),
        (1, b"wb", &tone(1), true),
        (0, b"dc", &plane(1), false),
    ];
    let streams = [film(MPEG4), tones()];
    let near = build(&streams, &items);
    let base = near.windows(4).position(|name| name == b"movi").unwrap();
    let far = whole(&streams, &media(&items, base as u32));
    assert_ne!(near, far);
    for file in [&near, &far] {
        let known = open(file);
        let samples = read(&known, file, 0, 0.);
        assert_eq!(packets(&samples, file)[1], (1, plane(1)));
        // The index follows the last picture.
        let index = file.windows(4).position(|name| name == b"idx1").unwrap();
        assert_eq!(known.end().unwrap().next_multiple_of(2), index as u64);
    }
    // Neither of them.
    let wrong = whole(&streams, &media(&items, 2));
    assert!(file::open(&wrong).is_none());
}

/// Pictures with a sound whose bytes are cut into pieces of this length.
fn cut(sound: &[u8], pieces: usize) -> Vec<u8> {
    let first = [layer(1), plane(0)].concat();
    let mut items: Vec<Item> = vec![(0, b"dc", &first, true)];
    for piece in sound.chunks(pieces) {
        items.push((1, b"wb", piece, false));
        items.push((0, b"dc", &[], false));
        items.push((1, b"wb", &[], false));
    }
    build(&[film(MPEG4), tones()], &items)
}

#[test]
fn sound_that_is_cut_anywhere_comes_in_whole_frames() {
    let frames: Vec<_> = (0..50).map(tone).collect();
    for pieces in [1, 3, 95, 96, 97, 1000, 10_000] {
        let file = cut(&frames.concat(), pieces);
        let known = open(&file);
        let track = &known.about().tracks[1];
        assert_eq!(
            (track.codec, track.sample_rate, track.channels),
            ("mp3", 48_000, 1)
        );
        let samples = read(&known, &file, 1, 0.);
        assert!(
            samples
                .iter()
                .all(|sample| sample.duration == 96 && sample.key)
        );
        let found = packets(&samples, &file);
        let expected: Vec<_> = (0..50).map(|i| (i * 96, tone(i as u8))).collect();
        assert_eq!(found, expected, "pieces of {pieces}");
        // The same frames have the same times wherever reading begins, and it begins a
        // little early.
        let later = packets(&read(&known, &file, 1, 0.6), &file);
        assert_eq!(later, expected[21..], "pieces of {pieces}");
        assert_eq!(read(&known, &file, 1, 100.), []);
    }
}

/// Frames of MP3 at 128 kbit/s and 44.1 kHz. That would be 417.96 bytes, so most of them
/// are 418 bytes long and a few 417.
fn uneven(count: u64) -> Vec<Vec<u8>> {
    let end = |frame: u64| frame * 144 * 128_000 / 44_100;
    let frame = |i: u64| {
        let size = (end(i + 1) - end(i)) as usize;
        let mut frame = vec![i as u8; size];
        let long = if size == 418 { 0x92 } else { 0x90 };
        frame[..4].copy_from_slice(&[0xff, 0xfb, long, 0xc0]);
        frame
    };
    (0..count).map(frame).collect()
}

#[test]
fn frames_of_sound_follow_each_other_without_a_gap() {
    let sound = uneven(1000).concat();
    let first = [layer(1), plane(0)].concat();
    // How many units a second the header states, and how many bytes each one has. A speed
    // that is wrong by half a percent is off by 130 ms after 26 s.
    for (speed, unit, breaks) in [
        (16_000, 1, 0),
        (4000, 4, 0),
        (100, 160, 0),
        (16_080, 1, 3),
        (15_920, 1, 3),
    ] {
        let format = wave(0x55, 44_100, 1, unit, 0);
        let head = stream(b"auds", (1, speed, 0, unit.into()), &format, &[]);
        let mut items: Vec<Item> = vec![(0, b"dc", &first, true)];
        items.extend(sound.chunks(1000).map(|piece| (1, b"wb", piece, true)));
        let file = build(&[film(MPEG4), head], &items);
        let known = open(&file);
        let track = &known.about().tracks[1];
        let tick = 1.001 / f64::from(track.scale);
        assert!(tick < 0.001);
        let all = packets(&read(&known, &file, 1, 0.), &file);
        assert_eq!(all.len(), 1000);
        let length = 1152. / 44_100.;
        let (mut from, mut row, mut bytes, mut found) = (0., 0., 0, 0);
        for (time, data) in &all {
            let time = track.seconds(*time);
            if (time - from - row * length).abs() > tick {
                (from, row) = (time, 0.);
                found += 1;
            }
            let stated = f64::from(bytes) / f64::from(speed * u32::from(unit));
            assert!((time - stated).abs() < 0.041, "{time} for {stated}");
            row += 1.;
            bytes += data.len() as u32;
        }
        assert_eq!(found, breaks, "{speed} times {unit}");
    }
}

#[test]
fn what_only_looks_like_a_frame_is_none() {
    let mut frames: Vec<_> = (0..12).map(tone).collect();
    // The start of a frame within every other one, where nothing follows it.
    for frame in frames.iter_mut().step_by(2) {
        frame[50..54].copy_from_slice(&[0xff, 0xfb, 0x14, 0xc0]);
    }
    let sound = frames.concat();
    let file = cut(&sound, 41);
    let known = open(&file);
    let all = packets(&read(&known, &file, 1, 0.), &file);
    assert_eq!(all.len(), 12);
    // Begin within a frame: 0.15 s are 600 bytes, and 0.1 s less are 200.
    let later = packets(&read(&known, &file, 1, 0.15), &file);
    assert_eq!(later, all[3..]);
}

#[test]
fn damaged_sound_costs_only_its_own_frames() {
    let frames: Vec<_> = (0..10).map(tone).collect();
    let mut sound = frames.concat();
    sound[96 * 4] = 0;
    // The rest of a frame that is missing its end is no frame.
    sound.truncate(sound.len() - 10);
    let file = cut(&sound, 100);
    let known = open(&file);
    let found = packets(&read(&known, &file, 1, 0.), &file);
    let times: Vec<_> = found.iter().map(|&(time, _)| time / 96).collect();
    // The one before it has no follower, but another frame led to it.
    assert_eq!(times, [0, 1, 2, 3, 5, 6, 7, 8]);
}

#[test]
fn a_chunk_of_sound_without_a_length_is_a_frame() {
    let first = [layer(1), plane(0)].concat();
    let sound = |step, scale| {
        let format = wave(0x55, 48_000, 1, 1152, 0);
        stream(b"auds", (step, scale, 0, 0), &format, &[])
    };
    let mut long = vec![9; 144];
    long[..4].copy_from_slice(&[0xff, 0xfb, 0x24, 0xc0]);
    let items: [Item; 5] = [
        (1, b"wb", &[], true),
        (0, b"dc", &first, true),
        (1, b"wb", &tone(1), true),
        (1, b"wb", &long, true),
        (1, b"wb", &tone(2), true),
    ];
    let file = build(&[film(MPEG4), sound(1152, 48_000)], &items);
    let known = open(&file);
    // An empty one before the sound delays it.
    let samples = read(&known, &file, 1, 0.);
    let times: Vec<_> = samples.iter().map(|s| (s.time, s.size)).collect();
    assert_eq!(times, [(1152, 96), (2304, 144), (3456, 96)]);
    // A frame that does not last as long as the header says.
    let file = build(&[film(MPEG4), sound(1, 25)], &items);
    assert!(file::open(&file).is_none());
    // Two frames at once.
    let two = [tone(1), tone(2)].concat();
    let items = [items[1], (1, b"wb", &two, true)];
    let file = build(&[film(MPEG4), sound(1152, 48_000)], &items);
    assert!(file::open(&file).is_none());
}

#[test]
fn a_sound_at_another_speed_than_the_header_says_is_declined() {
    let first = [layer(1), plane(0)].concat();
    let sound = (0..9).flat_map(tone).collect::<Vec<_>>();
    for (speed, right) in [(4000, true), (4040, true), (4200, false), (2000, false)] {
        let head = stream(b"auds", (1, speed, 0, 1), &wave(0x55, 48_000, 1, 1, 0), &[]);
        let items = [(0, b"dc", &first[..], true), (1, b"wb", &sound, true)];
        let file = build(&[film(MPEG4), head], &items);
        assert_eq!(file::open(&file).is_some(), right, "{speed}");
    }
}

#[test]
fn channels_that_belong_to_another_frame_come_with_it() {
    // Enhanced AC-3 at 48 kHz with six blocks: 64 bytes, and 32 for more channels.
    let frame = |kind: u8, size: u8, fill: u8| {
        let mut frame = vec![fill; size.into()];
        frame[..6].copy_from_slice(&[0x0b, 0x77, kind << 6, size / 2 - 1, 0x3f, 0x80]);
        frame
    };
    let pair = |fill| [frame(0, 64, fill), frame(1, 32, fill)].concat();
    let sound: Vec<_> = (0..9).flat_map(pair).collect();
    let head = stream(
        b"auds",
        (1, 3000, 0, 1),
        &wave(0x2000, 48_000, 6, 1, 0),
        &[],
    );
    let first = [layer(1), plane(0)].concat();
    let mut items: Vec<Item> = vec![(0, b"dc", &first, true)];
    items.extend(sound.chunks(77).map(|piece| (1, b"wb", piece, true)));
    let file = build(&[film(MPEG4), head], &items);
    let known = open(&file);
    let track = &known.about().tracks[1];
    assert_eq!((track.codec, track.channels), ("eac3", 6));
    let found = packets(&read(&known, &file, 1, 0.), &file);
    let expected: Vec<_> = (0..9).map(|i| (i64::from(i) * 96, pair(i))).collect();
    assert_eq!(found, expected);
}

#[test]
fn aac_comes_without_the_head_that_a_file_repeats() {
    let frame = |size: u16, fill: u8| {
        let mut frame = vec![fill; size.into()];
        // Low complexity, 48 kHz, two channels, no checksum.
        let [high, low] = (size << 5 | 0x1f).to_be_bytes();
        frame[..7].copy_from_slice(&[0xff, 0xf1, 0x4c, 0x80, high, low, 0xfc]);
        frame
    };
    let format = wave(0x1600, 48_000, 2, 1024, 0);
    let head = stream(b"auds", (1024, 48_000, 0, 0), &format, &[]);
    let (one, two) = (frame(60, 1), frame(90, 2));
    let items: [Item; 2] = [(0, b"wb", &one, true), (0, b"wb", &two, true)];
    let file = build(&[head], &items);
    let known = open(&file);
    let track = &known.about().tracks[0];
    assert_eq!((track.codec, track.profile), ("aac", 1));
    assert_eq!(track.config, [0x11, 0x90]);
    let samples = read(&known, &file, 0, 0.);
    let expected = [(0, one[7..].to_vec()), (1024, two[7..].to_vec())];
    assert_eq!(packets(&samples, &file), expected);
    // Bare frames need a configuration from the header.
    let bare = |extra: &[u8]| {
        let mut format = wave(0xff, 24_000, 2, 1024, 0);
        format.extend(extra);
        stream(b"auds", (1024, 24_000, 0, 0), &format, &[])
    };
    assert!(file::open(&build(&[bare(&[])], &items)).is_none());
    // Some writers leave the heads on although the tag says that there are none.
    let head = {
        let mut format = wave(0xff, 48_000, 2, 1024, 0);
        format.extend([0x11, 0x90]);
        stream(b"auds", (1024, 48_000, 0, 0), &format, &[])
    };
    let file = build(&[head], &items);
    let known = open(&file);
    assert_eq!(known.about().tracks[0].config, [0x11, 0x90]);
    assert_eq!(packets(&read(&known, &file, 0, 0.), &file), expected);
    // The upper band doubles the rate, but not the number of frames.
    let items: [Item; 1] = [(0, b"wb", &one[7..], true)];
    let file = build(&[bare(&[0x2b, 0x11, 0x88, 0])], &items);
    assert_eq!(open(&file).about().tracks[0].sample_rate, 48_000);
}

#[test]
fn plain_sound_comes_in_packets_of_a_usual_length() {
    let sound: Vec<_> = (0..20_000_u32).map(|i| (i * 7 / 3) as u8).collect();
    let head = |unit| {
        let format = wave(1, 8000, 2, 4, 16);
        stream(b"auds", (1, 8000, 0, unit), &format, &[])
    };
    let items: [Item; 2] = [
        (0, b"wb", &sound[..9000], true),
        (0, b"wb", &sound[9000..], true),
    ];
    // Some writers do not say how long a sample is.
    for unit in [4, 0] {
        let file = build(&[head(unit)], &items);
        let known = open(&file);
        assert_eq!(known.about().duration, 5000. / 8000.);
        let track = &known.about().tracks[0];
        assert_eq!((track.codec, track.channels), ("pcm_s16le", 2));
        // The clock counts bytes, and the file whole samples.
        assert_eq!((track.scale, track.grain), (32_000, 4));
        let samples = read(&known, &file, 0, 0.);
        let found = packets(&samples, &file);
        let sizes: Vec<_> = found
            .iter()
            .map(|(time, data)| (*time, data.len()))
            .collect();
        let expected = [
            (0, 4096),
            (4096, 4096),
            (8192, 808),
            (9000, 4096),
            (13_096, 4096),
            (17_192, 2808),
        ];
        assert_eq!(sizes, expected);
        assert_eq!(found.concat_bytes(), sound);
        // 0.4 s are 3200 samples, and 0.1 s less are 2400. A cut within a sample would
        // be noise.
        let later = read(&known, &file, 0, 0.4)[0];
        assert_eq!((later.time, later.size), (9000, 4096));
    }
    assert!(file::open(&build(&[head(3)], &items)).is_none());
    // A chunk that ends within a sample would make noise of all that follow.
    let half = [(0, b"wb", &sound[..9001], true), items[1]];
    assert!(file::open(&build(&[head(4)], &half)).is_none());
}

#[test]
fn adpcm_comes_in_the_blocks_that_a_decoder_wants() {
    let sound: Vec<_> = (0..5 * 512_u32).map(|i| (i * 7 / 3) as u8).collect();
    let items: [Item; 2] = [
        (0, b"wb", &sound[..1536], true),
        (0, b"wb", &sound[1536..], true),
    ];
    for (tag, name, count) in [(0x11, "adpcm_ima_wav", 505), (2, "adpcm_ms", 500)] {
        let head = |step, scale, unit| {
            let mut format = wave(tag, 22_050, 2, 512, 4);
            format[16] = 2;
            format.extend([0xf9, 1, 7, 7]);
            stream(b"auds", (step, scale, 0, unit), &format, &[])
        };
        // The clock counts blocks or bytes, and some writers do not say which.
        for (scale, unit) in [(22_050, 512), (22_050, 0), (22_050 * 512, 1)] {
            let bytes = build(&[head(count, scale, unit)], &items);
            assert!(file::open(&bytes).is_none());
            let known = file::open_equipped(&bytes).unwrap();
            let track = &known.about().tracks[0];
            assert_eq!((track.codec, &track.config[..]), (name, &[0xf9, 1][..]));
            let found = packets(&read(&known, &bytes, 0, 0.), &bytes);
            assert_eq!(found.len(), 5);
            for (number, (time, data)) in found.iter().enumerate() {
                let samples = *time as f64 / f64::from(track.scale) * 22_050.;
                assert_eq!(samples.round() as usize, number * count as usize);
                assert_eq!(data[..], sound[number * 512..][..512]);
            }
            // 0.15 s are 3307 samples, and 0.1 s less are 1102: in the third block.
            let later = read(&known, &bytes, 0, 0.15);
            assert_eq!((later.len(), later[0].size), (3, 512));
        }
        // Blocks that last longer than the clock says, and more channels than anybody packs.
        assert!(file::open_equipped(&build(&[head(1000, 22_050, 512)], &items)).is_none());
        let mut wide = head(count, 22_050, 512);
        let at = wide.windows(4).position(|name| name == b"strf").unwrap() + 10;
        wide[at] = 3;
        assert!(file::open_equipped(&build(&[wide], &items)).is_none());
    }
}

trait Bytes {
    fn concat_bytes(&self) -> Vec<u8>;
}

impl Bytes for Vec<(i64, Vec<u8>)> {
    fn concat_bytes(&self) -> Vec<u8> {
        self.iter().flat_map(|(_, data)| data.clone()).collect()
    }
}

#[test]
fn a_long_name_stands_for_the_old_tag_of_a_sound() {
    let long = |end: &[u8]| {
        let mut format = wave(0xfffe, 8000, 2, 8, 32);
        format.extend([32, 0, 3, 0, 0, 0]);
        format.extend(end);
        stream(b"auds", (1, 8000, 0, 8), &format, &[])
    };
    let mut name = b"\x03\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71".to_vec();
    let data = [0; 800];
    let items: [Item; 1] = [(0, b"wb", &data, true)];
    let file = build(&[long(&name)], &items);
    assert_eq!(open(&file).about().tracks[0].codec, "pcm_f32le");
    name[8] = 0;
    assert!(file::open(&build(&[long(&name)], &items)).is_none());
}

/// A group of six pictures that are shown in another order, and their numbers.
fn group(held: Option<u32>) -> Vec<Vec<u8>> {
    let mut first = headers(held);
    first.extend(slice(0x65, 0));
    vec![
        first,
        slice(0x41, 8),
        slice(0x41, 4),
        slice(0x01, 2),
        slice(0x01, 6),
        slice(0x41, 10),
    ]
}

fn reordered(held: Option<u32>, gap: bool) -> Vec<u8> {
    let pictures = [group(held), group(held), group(held)].concat();
    let mut items: Vec<Item> = Vec::new();
    for (i, picture) in pictures.iter().enumerate() {
        items.push((0, b"dc", picture, i % 6 == 0));
        if gap && i == 7 {
            items.push((0, b"dc", &[], false));
        }
    }
    build(&[film(H264)], &items)
}

#[test]
fn h264_pictures_have_the_times_at_which_they_are_shown() {
    let file = reordered(Some(2), false);
    let known = open(&file);
    let about = known.about();
    let track = &about.tracks[0];
    assert_eq!((track.width, track.height, track.profile), (64, 48, 77));
    assert!((about.origin - 0.08).abs() < 1e-9 && (about.duration - 0.72).abs() < 1e-9);
    let times = |seconds| -> Vec<i64> {
        let samples = read(&known, &file, 0, seconds);
        samples.iter().map(|sample| sample.time).collect()
    };
    // The first one is due when the third one comes. Every group begins anew.
    let one = [2, 6, 4, 3, 5, 7];
    let next = |by| one.map(|time| time + by);
    assert_eq!(times(0.), [one, next(6), next(12)].concat());
    // The one that starts the second group is shown at 8.
    assert_eq!(times(7. / 25.), times(0.));
    assert_eq!(times(8. / 25.), [next(6), next(12)].concat());
    assert_eq!(times(99.), next(12));
    // With an empty chunk after the eighth one, everything later comes later.
    let file = reordered(Some(2), true);
    let samples = read(&open(&file), &file, 0, 0.);
    let times: Vec<_> = samples.iter().map(|sample| sample.time).collect();
    assert_eq!(times[..8], [2, 6, 4, 3, 5, 7, 9, 13]);
}

#[test]
fn h264_numbers_start_over_within_a_group() {
    let mut pictures = vec![[headers(Some(2)), slice(0x65, 0)].concat()];
    // The number of each picture in full. Files only have its last four bits, which
    // count from the last picture that others need.
    let others = [6, 4, 2, 12, 10, 8, 18, 16, 14, 24, 22, 20, 30, 28, 26];
    for number in others {
        let kind = if number % 6 == 0 { 0x41 } else { 0x01 };
        pictures.push(slice(kind, number % 16));
    }
    let items = pictures.iter().enumerate();
    let items: Vec<Item> = items
        .map(|(i, data)| (0, b"dc", &data[..], i == 0))
        .collect();
    let file = build(&[film(H264)], &items);
    let samples = read(&open(&file), &file, 0, 0.);
    let times: Vec<_> = samples.iter().map(|sample| sample.time).collect();
    let expected = [0]
        .iter()
        .chain(&others)
        .map(|number| i64::from(number / 2 + 2));
    assert!(expected.eq(times.iter().copied()), "{times:?}");
}

#[test]
fn h264_that_was_joined_from_two_films_follows_the_headers_of_each() {
    // The second film has longer numbers and holds one more picture back.
    let mut pictures = vec![[headers(Some(1)), slice(0x65, 0)].concat()];
    pictures.extend([slice(0x41, 4), slice(0x01, 2), slice(0x41, 6)]);
    pictures.push([headers_with(Some(2), 7), slice_with(0x65, 0, 7)].concat());
    for (kind, number) in [(0x41, 8), (0x41, 4), (0x01, 2), (0x01, 6), (0x41, 10)] {
        pictures.push(slice_with(kind, number, 7));
    }
    let items = pictures.iter().enumerate();
    let items: Vec<Item> = items
        .map(|(i, data)| (0, b"dc", &data[..], i == 0 || i == 4))
        .collect();
    let file = build(&[film(H264)], &items);
    let known = open(&file);
    let times = |seconds| -> Vec<i64> {
        let samples = read(&known, &file, 0, seconds);
        samples.iter().map(|sample| sample.time).collect()
    };
    // The second film begins two places after its start. The last picture of the first
    // one stays a little longer.
    assert_eq!(times(0.), [1, 3, 2, 5, 6, 10, 8, 7, 9, 11]);
    assert_eq!(times(5. / 25.), times(0.));
    assert_eq!(times(6. / 25.), [6, 10, 8, 7, 9, 11]);
}

#[test]
fn h264_can_have_lengths_and_a_clock_that_is_finer_than_its_pictures() {
    // As FFmpeg copies it from an MP4 file: a record in the header, a length before
    // each part, and empty chunks between the pictures.
    let group = group(Some(2));
    let parts = |data: &[u8]| -> Vec<Vec<u8>> { order::units(data).map(<[u8]>::to_vec).collect() };
    let first = parts(&group[0]);
    let mut record = vec![1, 77, 0, 30, 0xfe, 0xe1, 0, first[0].len() as u8];
    record.extend(&first[0]);
    record.extend([&[1, 0, first[1].len() as u8][..], &first[1]].concat());
    let sized = |unit: &[u8]| [&[0, 0, unit.len() as u8], unit].concat();
    let mut pictures = vec![sized(&first[2])];
    pictures.extend(group[1..].iter().map(|picture| sized(&parts(picture)[0])));
    let mut items: Vec<Item> = Vec::new();
    for i in 0..12 {
        items.push((0, b"dc", &pictures[i % 6], i % 6 == 0));
        items.extend([(0, b"dc", &[][..], false); 3]);
    }
    let head = stream(b"vids", (1, 100, 0, 0), &picture(*b"avc1", &record), &[]);
    let file = build(&[head], &items);
    let known = open(&file);
    let about = known.about();
    assert_eq!(
        (about.tracks[0].rate, &about.tracks[0].config),
        (25., &record)
    );
    assert_eq!((about.origin, (about.duration * 100.).round()), (0.08, 48.));
    // The index has all sizes. Every picture is there twice.
    let bytes: usize = pictures.iter().map(Vec::len).sum();
    let speed = (bytes * 2 * 8) as f64 / 0.48;
    assert_eq!(about.tracks[0].bitrate, speed.round() as u32);
    let times = |seconds| -> Vec<i64> {
        let samples = read(&known, &file, 0, seconds);
        samples.iter().map(|sample| sample.time).collect()
    };
    assert_eq!(times(0.), [8, 24, 16, 12, 20, 28, 32, 48, 40, 36, 44, 52]);
    assert_eq!(times(0.32), [32, 48, 40, 36, 44, 52]);
}

#[test]
fn h264_without_a_way_to_know_the_times_is_declined() {
    assert!(file::open(&reordered(None, false)).is_none());
    // Nothing waits, so nothing has to be known.
    let file = reordered(Some(0), false);
    let samples = read(&open(&file), &file, 0, 0.);
    assert!(samples.iter().map(|sample| sample.time).eq(0..18));
    // Headers only at the start leave nowhere to go to in a long film.
    let first = group(Some(2));
    let bare = slice(0x65, 0);
    for (count, right) in [(7, true), (8, false)] {
        let mut items: Vec<Item> = vec![(0, b"dc", &first[0], true)];
        items.resize(1 + count, (0, b"dc", &bare, true));
        let file = build(&[film(H264)], &items);
        assert_eq!(file::open(&file).is_some(), right, "{count}");
    }
    // The headers alone do not make a start.
    let late = [headers(Some(2)), slice(0x41, 0)].concat();
    let items: [Item; 2] = [(0, b"dc", &late, true), (0, b"dc", &first[0], true)];
    assert!(file::open(&build(&[film(H264)], &items)).is_none());
    // Lengths in front of each part instead of start codes.
    let items: [Item; 1] = [(0, b"dc", &[0, 0, 0, 3, 0x65, 1, 2], true)];
    assert!(file::open(&build(&[film(H264)], &items)).is_none());
}

#[test]
fn a_picture_that_only_claims_to_be_a_start_is_none() {
    let mut pictures = group(Some(1));
    pictures.extend([slice(0x41, 12), slice(0x41, 14)]);
    pictures.extend(group(Some(1)));
    let mut items: Vec<Item> = Vec::new();
    for (i, picture) in pictures.iter().enumerate() {
        items.push((0, b"dc", picture, matches!(i, 0 | 6 | 8)));
    }
    let file = build(&[film(H264)], &items);
    let known = open(&file);
    // The seventh picture needs others, whatever the index says.
    assert_eq!(read(&known, &file, 0, 7. / 25.).len(), 14);
    assert_eq!(read(&known, &file, 0, 9. / 25.).len(), 6);
}

#[test]
fn mpeg4_needs_the_picture_before_those_between() {
    let first = [layer(1), plane(0)].concat();
    let (own, next, between) = (plane(0), plane(1), plane(2));
    let kinds = [
        &first, &next, &between, &own, &between, &between, &next, &own, &next,
    ];
    let mut items: Vec<Item> = Vec::new();
    for (i, picture) in kinds.iter().enumerate() {
        items.push((0, b"dc", picture, matches!(i, 0 | 3 | 7)));
    }
    let file = build(&[film(MPEG4)], &items);
    let known = open(&file);
    let start = |place: usize| read(&known, &file, 0, place as f64 / 25.)[0].time;
    // Until 4 there is a picture on the screen that needs the ones before 3.
    assert_eq!(
        [0, 2, 3, 4, 5, 6, 7, 8, 100].map(start),
        [0, 0, 0, 0, 3, 3, 7, 7, 7]
    );
    // The times are those of decoding.
    let samples = read(&known, &file, 0, 0.);
    assert!(samples.iter().map(|sample| sample.time).eq(0..9));
}

#[test]
fn mpeg4_does_not_start_with_a_picture_that_needs_others() {
    let first = [layer(1), plane(0)].concat();
    let (own, next, between, warped) = (plane(0), plane(1), plane(2), plane(3));
    // Some writers call every picture a start.
    let kinds = [&first, &next, &between, &own, &next, &warped];
    let items: Vec<Item> = kinds.iter().map(|p| (0, b"dc", &p[..], true)).collect();
    let file = build(&[film(MPEG4)], &items);
    let known = open(&file);
    let start = |place: usize| read(&known, &file, 0, place as f64 / 25.)[0].time;
    assert_eq!([0, 1, 2, 3, 4, 5].map(start), [0, 0, 0, 3, 3, 3]);
}

#[test]
fn mpeg4_headers_come_from_the_file_or_from_the_first_picture() {
    let pictures = [layer(4), plane(0)].concat();
    let track = |head: &[u8], first: &[u8], rest: &[u8]| {
        let head = stream(b"vids", (1, 25, 0, 0), &picture(*b"DiVx", head), rest);
        let file = file::open(&build(&[head], &[(0, b"dc", first, true)]))?;
        let track = &file.about().tracks[0];
        Some((track.config.clone(), track.aspect))
    };
    assert_eq!(track(&[], &pictures, &[]), Some((layer(4), (16, 11))));
    assert_eq!(track(&layer(2), &plane(0), &[]), Some((layer(2), (12, 11))));
    assert_eq!(track(&[], &plane(0), &[]), None);
    // The file can state a shape that the pictures do not know of.
    let mut wide = [0; 36];
    wide[20..24].copy_from_slice(&[9, 0, 16, 0]);
    wide[24..28].copy_from_slice(&word(64));
    wide[28..32].copy_from_slice(&word(48));
    let wide = chunk(b"vprp", &wide);
    let plain = [layer(1), plane(0)].concat();
    assert_eq!(track(&[], &plain, &wide), Some((layer(1), (4, 3))));
    assert_eq!(track(&[], &pictures, &wide), Some((layer(4), (16, 11))));
}

/// The head of a list of OpenDML, which is not above others.
fn lower(stream: &[u8; 4], rows: &[(u32, u32)], base: u64) -> Vec<u8> {
    let mut body = [&[2, 0, 0, 1][..], &word(rows.len() as u32), stream].concat();
    body.extend(base.to_le_bytes());
    body.extend([0; 4]);
    for &(at, size) in rows {
        body.extend([word(at), word(size)].concat());
    }
    body
}

/// Two gigabytes in small: each part has a picture and its own list.
fn segments(lists: bool, old: bool) -> Vec<u8> {
    let first = [layer(1), plane(0)].concat();
    let second = plane(1);
    let head = |places: [u64; 2]| {
        let mut body = [&[4, 0, 0, 0][..], &word(2), b"00dc", &[0; 12]].concat();
        for place in places {
            body.extend([&place.to_le_bytes()[..], &word(40), &word(1)].concat());
        }
        body.extend([0; 32]);
        let name = if lists { b"indx" } else { b"JUNK" };
        stream(
            b"vids",
            (1, 25, 0, 0),
            &picture(MPEG4, &[]),
            &chunk(name, &body),
        )
    };
    let length = whole(&[head([0; 2])], &[]).len();
    let mut file = Vec::new();
    let mut places = [0; 2];
    // The second time every place is known.
    for _ in 0..2 {
        let part = |start: usize, data: &[u8], size: u32| {
            // The data begin after the names of the list and of the chunk.
            let own = lower(b"00dc", &[(0, size)], start as u64 + 20);
            list(
                b"LIST",
                b"movi",
                &[chunk(b"00dc", data), chunk(b"ix00", &own)],
            )
        };
        let media = part(length, &first, first.len() as u32);
        let row = [*b"00dc", word(16), word(4), word(first.len() as u32)].concat();
        let index = if old {
            chunk(b"idx1", &row)
        } else {
            Vec::new()
        };
        file = whole(&[head(places)], &[media.clone(), index].concat());
        places[0] = (length + 12 + 8 + first.len().next_multiple_of(2)) as u64;
        let start = file.len() + 12;
        places[1] = (start + 12 + 8 + second.len()) as u64;
        let more = part(start, &second, second.len() as u32 | 1 << 31);
        file.extend(list(b"RIFF", b"AVIX", &[more]));
    }
    file
}

#[test]
fn a_file_beyond_a_gigabyte_has_an_index_for_each_part() {
    for old in [true, false] {
        let file = segments(true, old);
        let known = open(&file);
        let samples = read(&known, &file, 0, 0.);
        let found: Vec<_> = samples.iter().map(|s| (s.time, s.key)).collect();
        assert_eq!(found, [(0, true), (1, false)]);
        assert_eq!(packets(&samples, &file)[1].1, plane(1));
    }
    // The old index does not know the second part.
    assert!(file::open(&segments(false, true)).is_none());
}

#[test]
fn a_short_file_can_have_the_new_index_in_its_header() {
    let first = [layer(1), plane(0)].concat();
    let size = first.len() as u32;
    let build = |base| {
        let index = chunk(b"indx", &lower(b"00dc", &[(0, size)], base));
        let head = stream(b"vids", (1, 25, 0, 0), &picture(MPEG4, &[]), &index);
        whole(&[head], &list(b"LIST", b"movi", &[chunk(b"00dc", &first)]))
    };
    let base = build(0).len() - first.len().next_multiple_of(2);
    let file = build(base as u64);
    assert_eq!(
        packets(&read(&open(&file), &file, 0, 0.), &file),
        [(0, first.clone())]
    );
    // One that points elsewhere is not believed.
    assert!(file::open(&build(base as u64 + 2)).is_none());
}

#[test]
fn tags_and_names_come_from_the_file() {
    let first = [layer(1), plane(0)].concat();
    let named = chunk(b"strn", b"Main camera\0");
    let head = stream(b"vids", (1, 25, 0, 0), &picture(MPEG4, &[]), &named);
    let info = list(
        b"LIST",
        b"INFO",
        &[
            chunk(b"INAM", b"A film\0"),
            chunk(b"ISFT", b"Some program\0"),
            chunk(b"IART", b"Somebody"),
            chunk(b"IGNR", b"\0"),
        ],
    );
    let rest = [info, media(&[(0, b"dc", &first, true)], 0)].concat();
    let known = open(&whole(&[head], &rest));
    let tags = &known.about().tags.text;
    let expected = [("title", "A film"), ("artist", "Somebody")];
    assert!(
        tags.iter()
            .map(|(name, text)| (*name, &**text))
            .eq(expected)
    );
    assert_eq!(known.about().tracks[0].title, "Main camera");
}

#[test]
fn a_list_too_short_for_its_kind_is_passed_over() {
    let first = [layer(1), plane(0)].concat();
    let rest = media(&[(0, b"dc", &first, true)], 0);
    // What follows the empty list looks like its kind.
    for kind in [*b"INFO", *b"hdrl", *b"movi"] {
        let empty = [&b"LIST\0\0\0\0"[..], &kind, &[0; 4]].concat();
        let file = whole(&[film(MPEG4)], &[empty, rest.clone()].concat());
        assert!(file::open(&file).is_some(), "{kind:?}");
    }
}

#[test]
fn what_this_reader_does_not_know_is_declined_as_a_whole() {
    let first = [layer(1), plane(0)].concat();
    let items: [Item; 1] = [(0, b"dc", &first, true)];
    let good = build(&[film(MPEG4)], &items);
    assert!(file::open(&good).is_some());
    let text = stream(b"txts", (1, 25, 0, 0), &[0; 16], &[]);
    let both: [Item; 2] = [items[0], (1, b"tx", b"words", true)];
    let half: [Item; 1] = [(0, b"dc", &first, false)];
    let stray: [Item; 2] = [items[0], (3, b"dc", &first, true)];
    let clock = |step, scale| stream(b"vids", (step, scale, 0, 0), &picture(MPEG4, &[]), &[]);
    for (what, file) in [
        ("another codec", build(&[film(*b"MJPG")], &items)),
        ("another kind of stream", build(&[film(MPEG4), text], &both)),
        (
            "a stream without data",
            build(&[film(MPEG4), tones()], &items),
        ),
        ("a chunk of no stream", build(&[film(MPEG4)], &stray)),
        ("no picture to start from", build(&[film(MPEG4)], &half)),
        ("no time", build(&[clock(0, 25)], &items)),
        ("no rate", build(&[clock(1, 0)], &items)),
        ("no streams", build(&[], &items)),
        (
            "no index",
            whole(
                &[film(MPEG4)],
                &list(b"LIST", b"movi", &[chunk(b"00dc", &first)]),
            ),
        ),
        ("no media", whole(&[film(MPEG4)], &[])),
        ("a cut", good[..good.len() - 1].to_vec()),
    ] {
        assert!(file::open(&file).is_none(), "{what}");
    }
}

#[test]
fn an_index_has_to_agree_with_the_chunks_of_each_stream() {
    let first = [layer(1), plane(0)].concat();
    let items: [Item; 4] = [
        (0, b"dc", &first, true),
        (1, b"wb", &tone(1), true),
        (0, b"dc", &plane(1), false),
        (1, b"wb", &tone(2), true),
    ];
    let good = build(&[film(MPEG4), tones()], &items);
    assert!(file::open(&good).is_some());
    let end = good.len();
    // Each row has a name, flags, a place and a size. Only one of them is wrong, and
    // the first row of the file, which tells where places count from, never is.
    for (what, at) in [
        ("the last sound is elsewhere", end - 8),
        ("the last sound is longer", end - 4),
        ("the last picture is elsewhere", end - 24),
        ("the first sound is elsewhere", end - 40),
        ("the first sound is longer", end - 36),
    ] {
        let mut wrong = good.clone();
        wrong[at] ^= 2;
        assert!(file::open(&wrong).is_none(), "{what}");
    }
    // A chunk of the same size at the same place that belongs to another stream.
    let mut wrong = good.clone();
    let tail = 8 + 16 * items.len();
    let last = end - tail - tone(2).len() - tone(2).len() % 2 - 8;
    assert_eq!(&wrong[last..last + 4], b"01wb");
    wrong[last + 1] = b'0';
    assert!(file::open(&wrong).is_none());
}

#[test]
fn motion_jpeg_is_for_the_decoder_of_a_device() {
    // 64 by 48, as the file says, or only half of the lines.
    let shot = |lines: u8, end: u8| {
        let head = [
            255, 0xd8, 255, 0xc0, 0, 11, 8, 0, lines, 0, 64, 1, 1, 0x11, 0,
        ];
        [&head[..], &[255, 0xda, 0, 2, end]].concat()
    };
    let film = || film(*b"MJPG");
    let (first, second) = (shot(48, 1), shot(48, 2));
    let items: [Item; 2] = [(0, b"dc", &first, true), (0, b"dc", &second, false)];
    let bytes = build(&[film()], &items);
    assert!(file::open(&bytes).is_none());
    let found = file::open_equipped(&bytes).unwrap();
    let track = &found.about().tracks[0];
    assert_eq!((track.codec, &track.config[..]), ("mjpeg", &first[2..15]));
    let samples = read(&found, &bytes, 0, 0.);
    let expected = [(0, first.clone()), (1, second.clone())];
    assert_eq!(packets(&samples, &bytes), expected);
    assert_eq!(samples[1].duration, 1);

    // The header of the stream can have settings, or tables that all pictures share.
    for more in [
        &[44, 0, 0, 0, 24, 0, 0, 0][..],
        &[255, 0xd8, 255, 0xc4, 0, 3, 7],
    ] {
        let film = stream(b"vids", (1, 25, 0, 0), &picture(*b"MJPG", more), &[]);
        let found = file::open_equipped(&build(&[film], &items)).unwrap();
        assert_eq!(found.about().tracks[0].config, first[2..15]);
    }

    // An old camera stores every second line first, and the rest behind that. Only our own
    // decoder puts them together, so another player is better if there is one.
    let bytes_of = |shot: &[u8]| build(&[film()], &[(0, b"dc", shot, true)]);
    let halves = bytes_of(&shot(24, 1));
    assert!(file::open_equipped(&halves).is_none());
    let found = file::open_only(&halves).unwrap();
    let track = &found.about().tracks[0];
    assert_eq!((track.codec, track.height), ("mjpeg", 48));

    for damaged in [vec![255; 40], Vec::new(), first[..9].to_vec()] {
        let bytes = bytes_of(&damaged);
        assert!(file::open_equipped(&bytes).is_none() && file::open_only(&bytes).is_none());
    }
    for at in 0..bytes.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut bad = bytes.clone();
            bad[at] = value;
            // Nobody asks for bytes outside of the file.
            file::open_equipped(&bad);
        }
    }
}

#[test]
fn vp9_tells_its_depth_in_the_first_picture() {
    let record = |frame: &[u8]| {
        let bytes = build(&[film(*b"VP90")], &[(0, b"dc", frame, true)]);
        let file = file::open(&bytes)?;
        let track = &file.about().tracks[0];
        let (name, record) = track.records.first()?;
        assert_eq!(name, b"vpcC");
        Some((track.profile, record[4], record[6] >> 4))
    };
    // A key picture of the profile for more than eight bits, with ten and with twelve.
    let deep = |more| [0x92, 0x49, 0x83, 0x42, more, 0];
    assert_eq!(record(&deep(0)), Some((2, 2, 10)));
    assert_eq!(record(&deep(0x80)), Some((2, 2, 12)));
    assert_eq!(record(&[0x82, 0x49, 0x83, 0x42, 0, 0]), Some((0, 0, 8)));
    // It ends before that.
    assert_eq!(record(&[0x82]), Some((0, 0, 8)));
    assert_eq!(record(&[0x12, 0x49]), None);
}
