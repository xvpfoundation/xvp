//! Whole files: what they are, how long they last, and what comes after a seek.

use super::head::Sound;
use super::tail::tests::{ape, old};
use crate::file::id3::tests::{entry, jpeg, tag};
use crate::file::{File, Opening, Sample, Step};

/// Bytes like those of sound. They are the same every time.
pub fn noise(count: usize, seed: u32) -> Vec<u8> {
    let next = |state: &mut u32| {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        Some((*state >> 24) as u8)
    };
    let mut state = seed.wrapping_mul(0x9e37_79b9);
    std::iter::from_fn(|| next(&mut state))
        .take(count)
        .collect()
}

/// A frame that begins like this. The rest is noise.
pub fn frame(head: &[u8]) -> Vec<u8> {
    let mut start = head.to_vec();
    start.resize(16, 0);
    let size = Sound::new(&start).unwrap().read(&start).unwrap().size;
    let next = |sum: u32, &byte: &u8| sum.wrapping_mul(31).wrapping_add(byte.into());
    let seed = head.iter().fold(size, next);
    let mut frame = noise(size as usize, seed);
    frame[..head.len()].copy_from_slice(head);
    frame
}

/// A frame of MP3 at 44.1 kHz by the number of its speed. 9 stands for 128 kbit/s.
pub fn mp3(speed: u8, padding: bool) -> Vec<u8> {
    frame(&[0xff, 0xfb, speed << 4 | u8::from(padding) << 1, 0x40])
}

/// Frames of 128 kbit/s. A frame would have 417.96 bytes, so most of them are longer.
pub fn steady(count: u64) -> Vec<Vec<u8>> {
    let end = |frames: u64| frames * 144 * 128_000 / 44_100;
    let frames = (0..count).map(|at| mp3(9, end(at + 1) - end(at) == 418));
    frames.collect()
}

/// Frames whose speed changes all the time, from 32 to 320 kbit/s.
pub fn uneven(count: usize) -> Vec<Vec<u8>> {
    let speeds = noise(count, 3);
    let near = |at: usize| (at / 50 * 7 % 10) as u8;
    let speed = |(at, byte): (usize, u8)| (1 + near(at) + byte % 5).min(14);
    let speeds = speeds.into_iter().enumerate().map(speed);
    speeds.map(|speed| mp3(speed, false)).collect()
}

/// AAC with the head of each frame: 44.1 kHz and two channels.
pub fn adts(unit: &[u8]) -> Vec<u8> {
    let size = unit.len() + 7;
    let mut frame = vec![0xff, 0xf1, 0x50, 0x80 | (size >> 11) as u8];
    frame.extend([(size >> 3) as u8, (size << 5) as u8 | 0x1f, 0xfc]);
    frame.extend(unit);
    frame
}

/// Enhanced AC-3 at 48 kHz with six blocks and 5.1 channels: what the frame is, the number
/// of its program and its length. One that adds to another has two channels for the back.
pub fn enhanced(kind: u8, program: u8, size: usize) -> Vec<u8> {
    let words = size / 2 - 1;
    let high = kind << 6 | program << 3 | (words >> 8) as u8;
    let mut frame = noise(size, size as u32);
    frame[..6].copy_from_slice(&[0x0b, 0x77, high, words as u8, 0x3f, 0x80]);
    if kind == 1 {
        frame[6..9].copy_from_slice(&[0x11, 0xa0, 0]);
    }
    frame
}

/// The silence that LAME writes down, and how many frames and bytes there are.
pub struct Listed {
    pub name: [u8; 4],
    pub silence: Option<(u32, u32)>,
    pub contents: bool,
    pub frames: Option<u32>,
    pub bytes: Option<u32>,
}

pub const LISTED: Listed = Listed {
    name: *b"Xing",
    silence: Some((576, 1000)),
    contents: true,
    frames: None,
    bytes: None,
};

impl Listed {
    /// A file with a table in its first frame.
    pub fn file(&self, frames: &[Vec<u8>]) -> Vec<u8> {
        let mut first = mp3(9, false);
        first[4..].fill(0);
        let mut ends = Vec::new();
        let mut size = first.len();
        for frame in frames {
            ends.push(size);
            size += frame.len();
        }
        let part = |percent: usize| (256 * ends[ends.len() * percent / 100] / size) as u8;
        let contents: Vec<u8> = (0..100).map(part).collect();
        let count = self.frames.unwrap_or(frames.len() as u32);
        let bytes = self.bytes.unwrap_or(size as u32);
        let flags = if self.contents { 7 } else { 3 };
        let mut table = [&self.name[..], &[0, 0, 0, flags]].concat();
        table.extend([count.to_be_bytes(), bytes.to_be_bytes()].concat());
        table.extend(contents.iter().filter(|_| self.contents));
        if let Some((front, back)) = self.silence {
            table.extend(b"LAME3.100");
            table.extend([0; 12]);
            table.extend(&(front << 12 | back).to_be_bytes()[1..]);
        }
        first[36..36 + table.len()].copy_from_slice(&table);
        [first, frames.concat()].concat()
    }
}

/// A file with a table by Fraunhofer, which has the place of every so many frames. The first
/// step can also lead across the frame with the table.
pub fn marked(frames: &[Vec<u8>], each: usize, own: bool) -> Vec<u8> {
    let mut first = mp3(14, false);
    first[4..].fill(0);
    let size = |part: &[Vec<u8>]| part.iter().map(Vec::len).sum::<usize>();
    let mut more = if own { first.len() } else { 0 };
    let steps = frames.chunks(each).map(|part| {
        let step = size(part) + std::mem::take(&mut more);
        u16::try_from(step).unwrap().to_be_bytes()
    });
    let steps: Vec<_> = steps.collect();
    let bytes = (first.len() + size(frames)) as u32;
    let halves = [steps.len() as u16, 1, 2, each as u16].map(u16::to_be_bytes);
    let table = [
        &b"VBRI\0\x01\0\0\0\x64"[..],
        &bytes.to_be_bytes(),
        &(frames.len() as u32).to_be_bytes(),
        &halves.concat(),
        &steps.concat(),
    ];
    let table = table.concat();
    first[36..36 + table.len()].copy_from_slice(&table);
    [first, frames.concat()].concat()
}

/// Someone who reads a file from memory and counts how often.
pub struct Reader<'a> {
    bytes: &'a [u8],
    pub reads: Vec<(u64, usize)>,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            reads: Vec::new(),
        }
    }

    fn load(&mut self, offset: u64, count: usize) -> &'a [u8] {
        assert!((1..=256 * 1024).contains(&count), "{count} bytes at once");
        self.reads.push((offset, count));
        &self.bytes[offset as usize..][..count]
    }

    pub fn open(&mut self, nearby: bool) -> Option<File> {
        self.open_as(|opening| {
            if nearby {
                opening.nearby();
            }
        })
    }

    /// The same for somebody who has more to say about the file.
    fn open_as(&mut self, tell: impl Fn(&mut Opening)) -> Option<File> {
        let mut opening = Opening::new(self.bytes.len() as u64);
        opening.alone();
        opening.equipped();
        tell(&mut opening);
        let mut step = opening.start();
        for _ in 0..200 {
            match step {
                Step::Read { offset, count } => step = opening.provide(self.load(offset, count)),
                Step::Done(file) => return file,
            }
        }
        panic!("the start never ends");
    }

    /// The samples from a moment on, but not more than this.
    pub fn play(&mut self, file: &File, seconds: f64, most: usize) -> Vec<Sample> {
        let mut cursor = file.seek(0, seconds).expect("a track with sound");
        let mut samples = Vec::new();
        let mut next = 0;
        while samples.len() < most {
            match file.next(&mut cursor) {
                Step::Read { offset, count } => {
                    // Nobody wants to load a byte twice, and so this has an end.
                    assert!(offset >= next, "{offset} again");
                    next = offset + count as u64;
                    cursor.provide(self.load(offset, count));
                }
                Step::Done(Some(sample)) => samples.push(sample),
                Step::Done(None) => break,
            }
        }
        samples
    }
}

pub fn open(bytes: &[u8]) -> Option<File> {
    Reader::new(bytes).open(false)
}

pub fn all(file: &File, bytes: &[u8]) -> Vec<Sample> {
    Reader::new(bytes).play(file, 0., usize::MAX)
}

/// When each sample is heard, how long it lasts and its bytes.
fn heard<'a>(samples: &[Sample], bytes: &'a [u8]) -> Vec<(i64, u64, &'a [u8])> {
    let data = |sample: &Sample| &bytes[sample.offset as usize..][..sample.size as usize];
    let each = samples
        .iter()
        .map(|sample| (sample.time, sample.duration, data(sample)));
    each.collect()
}

#[test]
fn the_number_of_a_frame_is_its_time() {
    let kinds: [(&[u8], _, _, _, _, _, usize); 13] = [
        (&[0xff, 0xff, 0xc4, 0x40], "mp3", "mp1", 48_000, 2, 384, 0),
        (&[0xff, 0xfd, 0xa4, 0xc0], "mp3", "mp2", 48_000, 1, 1152, 0),
        (&[0xff, 0xf5, 0x80, 0x40], "mp3", "mp2", 22_050, 2, 1152, 0),
        (&[0xff, 0xfb, 0x94, 0x40], "mp3", "mp3", 48_000, 2, 1152, 0),
        // With a check sum.
        (&[0xff, 0xfa, 0x94, 0x40], "mp3", "mp3", 48_000, 2, 1152, 0),
        (&[0xff, 0xf3, 0x88, 0xc0], "mp3", "mp3", 16_000, 1, 576, 0),
        (&[0xff, 0xe3, 0x88, 0xc0], "mp3", "mp3", 8_000, 1, 576, 0),
        (
            &[0x0b, 0x77, 0, 0, 20, 0x40, 0x40],
            "ac3",
            "ac3",
            48_000,
            2,
            1536,
            0,
        ),
        (
            &[0x0b, 0x77, 0, 200, 0x3f, 0x80],
            "eac3",
            "eac3",
            48_000,
            6,
            1536,
            0,
        ),
        // Two blocks.
        (
            &[0x0b, 0x77, 0, 200, 0x14, 0x80],
            "eac3",
            "eac3",
            48_000,
            2,
            512,
            0,
        ),
        (
            &[0xff, 0xf1, 0x50, 0x80, 32, 0x1f, 0xfc],
            "aac",
            "aac",
            44_100,
            2,
            1024,
            7,
        ),
        // With a check sum, and in the numbers of an older standard.
        (
            &[0xff, 0xf8, 0x50, 0x80, 32, 0x1f, 0xfc],
            "aac",
            "aac",
            44_100,
            2,
            1024,
            9,
        ),
        (
            &[0xff, 0xf1, 0x4d, 0x80, 32, 0x1f, 0xfc],
            "aac",
            "aac",
            48_000,
            6,
            1024,
            7,
        ),
    ];
    for (head, format, codec, rate, channels, samples, skip) in kinds {
        let one = frame(head);
        let bytes = one.repeat(30);
        let file = open(&bytes).unwrap();
        let [track] = &file.about().tracks[..] else {
            panic!("another number of tracks");
        };
        let known = (file.format(), track.codec, track.scale, track.channels);
        assert_eq!(known, (format, codec, rate, channels));
        assert_eq!((track.sample_rate, track.records.len()), (rate, 0));
        assert_eq!(track.config.is_empty(), codec != "aac");
        let length = 30. * samples as f64 / f64::from(rate);
        assert!((file.about().duration - length).abs() < 1e-9, "{codec}");
        assert_eq!(file.about().origin, 0.);
        let expected = (0..30).map(|at| (at * samples as i64, samples, &one[skip..]));
        let found = all(&file, &bytes);
        assert_eq!(
            heard(&found, &bytes),
            expected.collect::<Vec<_>>(),
            "{codec}"
        );
        assert!(found.iter().all(|sample| sample.key && !sample.more));
    }
}

#[test]
fn speech_has_a_name_and_frames_of_any_length() {
    // The numbers of the speeds, and how long their frames are.
    let narrow = [(0, 13), (7, 32), (8, 6), (15, 1), (3, 18)];
    let wide = [(0, 18), (8, 61), (9, 6), (14, 1), (15, 1)];
    for (name, codec, rate, kinds) in [
        (&b"#!AMR\n"[..], "amr_nb", 8_000, narrow),
        (b"#!AMR-WB\n", "amr_wb", 16_000, wide),
    ] {
        let frames = kinds.map(|(speed, size)| {
            let mut frame = noise(size, size as u32);
            frame[0] = speed << 3 | 4;
            frame
        });
        let bytes = [name, &frames.concat().repeat(40)].concat();
        let file = open(&bytes).unwrap();
        let track = &file.about().tracks[0];
        assert_eq!((file.format(), track.codec), ("amr", codec));
        assert_eq!(
            (track.scale, track.sample_rate, track.channels),
            (rate, rate, 1)
        );
        assert!((file.about().duration - 4.).abs() < 1e-9);
        let lasts = u64::from(rate) / 50;
        let expected = (0..200).map(|at| (at as i64 * lasts as i64, lasts, &frames[at % 5][..]));
        let found = all(&file, &bytes);
        assert_eq!(heard(&found, &bytes), expected.collect::<Vec<_>>());
    }
}

#[test]
fn aac_says_in_its_units_that_it_has_an_upper_band() {
    // A unit that ends with one, as in the tests of the conversion, and one without.
    let unit = [0x12, 0x34, 0x56, 0x78, 0x78, 0xf6, 0x6a, 0xf3, 0x78];
    for (unit, more, rate) in [
        (unit, &[0x56, 0xe5, 0xa0][..], 44_100),
        ([0x12; 9], &[], 22_050),
    ] {
        let mut head = adts(&unit);
        // The number of 22.05 kHz.
        head[2] = 0x5c;
        let bytes = head.repeat(20);
        let file = open(&bytes).unwrap();
        let track = &file.about().tracks[0];
        assert_eq!(track.config, [&[0x13, 0x90], more].concat());
        assert_eq!((track.sample_rate, track.channels), (rate, 2));
        // The clock is still that of the lower band.
        assert_eq!(track.scale, 22_050);
        assert_eq!(all(&file, &bytes)[1].time, 1024);
    }
}

#[test]
fn channels_that_belong_to_another_frame_come_with_it() {
    let pair = [enhanced(0, 0, 600), enhanced(1, 0, 400)].concat();
    let bytes = pair.repeat(20);
    let file = open(&bytes).unwrap();
    assert_eq!(file.about().tracks[0].channels, 8);
    let expected = (0..20).map(|at| (at * 1536, 1536, &pair[..]));
    let found = all(&file, &bytes);
    assert_eq!(heard(&found, &bytes), expected.collect::<Vec<_>>());
    // Another program in the same file is left out, with its channels.
    let other = [enhanced(0, 1, 500), enhanced(1, 0, 300)].concat();
    let bytes = [&pair[..], &other].concat().repeat(20);
    let file = open(&bytes).unwrap();
    let expected = (0..20).map(|at| (at * 1536, 1536, &pair[..]));
    let found = all(&file, &bytes);
    assert_eq!(heard(&found, &bytes), expected.collect::<Vec<_>>());
    // The same goes for channels that only a newer decoder knows.
    let old = frame(&[0x0b, 0x77, 0, 0, 20, 0x40, 0x40]);
    let bytes = [&old[..], &enhanced(1, 0, 300)].concat().repeat(20);
    let file = open(&bytes).unwrap();
    let channels = file.about().tracks[0].channels;
    assert_eq!((file.format(), channels), ("ac3", 2));
    let expected = (0..20).map(|at| (at * 1536, 1536, &old[..]));
    let found = all(&file, &bytes);
    assert_eq!(heard(&found, &bytes), expected.collect::<Vec<_>>());
}

#[test]
fn a_frame_with_a_table_is_no_sound() {
    let frames = uneven(400);
    let bytes = LISTED.file(&frames);
    let mut reader = Reader::new(&bytes);
    let file = reader.open(false).unwrap();
    // It is as long as the encoder says, without the silence that it added.
    let sound = 400 * 1152 - 576 - 1000;
    assert_eq!(file.about().duration, f64::from(sound) / 44_100.);
    assert_eq!(reader.reads.len(), 1);
    let found = all(&file, &bytes);
    // The decoder is late as well. What it puts out before zero is not heard.
    let times: Vec<_> = found.iter().map(|sample| sample.time).collect();
    let expected: Vec<_> = (0..400).map(|at| at * 1152 - 576 - 529).collect();
    assert_eq!(times, expected);
    assert_eq!(found[0].offset, 417);
    let lengths: Vec<_> = found.iter().map(|sample| sample.duration).collect();
    assert_eq!(lengths[..399], [1152; 399]);
    assert_eq!(lengths[399], 1152 - (1000 - 529));
    assert_eq!(times[399] + lengths[399] as i64, sound.into());
}

#[test]
fn silence_at_the_end_shows_however_long_the_frames_are() {
    // Those with silence are longer than one look, and something else can lie behind them.
    let frames = vec![mp3(14, false); 300];
    let listed = Listed {
        silence: Some((576, 4095)),
        ..LISTED
    };
    for behind in [0, 128, 9000] {
        let mut bytes = listed.file(&frames);
        bytes.extend(vec![0x55; behind]);
        let file = open(&bytes).unwrap();
        let found = all(&file, &bytes);
        let sum: u64 = found.iter().map(|sample| sample.duration).sum();
        assert_eq!(sum, 300 * 1152 - (4095 - 529), "{behind}");
        // Three frames have nothing but that.
        assert_eq!(found.len(), 297);
    }
    // Damaged frames count as well.
    let mut bytes = listed.file(&frames);
    let end = bytes.len();
    bytes[end - 1044..].fill(0);
    let found = all(&open(&bytes).unwrap(), &bytes);
    let sum: u64 = found.iter().map(|sample| sample.duration).sum();
    assert_eq!(sum, 300 * 1152 - (4095 - 529));
}

#[test]
fn silence_can_fill_more_than_the_last_frame() {
    let frames = steady(20);
    let lengths = |silence| {
        let table = Listed {
            silence: Some(silence),
            ..LISTED
        };
        let bytes = table.file(&frames);
        let file = open(&bytes).unwrap();
        let found = all(&file, &bytes);
        let end = found.last().map(|last| last.time + last.duration as i64);
        assert_eq!(end.unwrap() as f64 / 44_100., file.about().duration);
        (found[0].time, found.len(), found.last().unwrap().duration)
    };
    // What a decoder does not put out any more is no sound either.
    assert_eq!(lengths((576, 100)), (-1105, 20, 1152));
    assert_eq!(lengths((576, 529)), (-1105, 20, 1152));
    assert_eq!(lengths((0, 1680)), (-529, 20, 1));
    assert_eq!(lengths((1105, 1681)), (-1634, 19, 1152));
    assert_eq!(lengths((576, 1700)), (-1105, 19, 1133));
    assert_eq!(lengths((4095, 4095)), (-4624, 17, 1042));
    // More than all of the sound cannot be.
    let table = Listed {
        silence: Some((4000, 4000)),
        ..LISTED
    };
    let bytes = table.file(&frames[..5]);
    let file = open(&bytes).unwrap();
    assert_eq!(
        (all(&file, &bytes)[0].time, all(&file, &bytes).len()),
        (0, 5)
    );
}

#[test]
fn a_table_without_the_name_of_its_encoder_says_nothing_about_silence() {
    let frames = steady(20);
    let mut bytes = LISTED.file(&frames);
    let at = bytes.windows(4).position(|name| name == b"LAME").unwrap();
    bytes[at..at + 4].copy_from_slice(b"GOGO");
    let file = open(&bytes).unwrap();
    let found = all(&file, &bytes);
    assert_eq!((found[0].time, found.len()), (0, 20));
    assert!(found.iter().all(|sample| sample.duration == 1152));
}

#[test]
fn a_table_that_makes_no_sense_is_not_believed() {
    let frames = steady(900);
    let length = 900. * 1152. / 44_100.;
    for (count, bytes) in [(9, 7), (4_000_000_000, 376_000), (3, 4_000_000_000)] {
        let table = Listed {
            frames: Some(count),
            bytes: Some(bytes),
            ..LISTED
        };
        let bytes = table.file(&frames);
        let file = open(&bytes).unwrap();
        assert_eq!(file.about().duration, length, "{count}");
        assert_eq!(all(&file, &bytes).len(), 900);
    }
}

/// The texts of a file, and its cover.
fn labels<'a>(file: &File, bytes: &'a [u8]) -> (Vec<(&'static str, String)>, Option<&'a [u8]>) {
    let about = file.about();
    let cover = about
        .cover
        .map(|part| &bytes[part.offset as usize..][..part.size]);
    (about.tags.text.clone(), cover)
}

/// A text for a tag of version 2.3.
fn text(name: &str, text: &str) -> Vec<u8> {
    entry(3, name, &[b"\0", text.as_bytes()].concat())
}

/// A picture of the front for the same.
fn front(picture: &[u8]) -> Vec<u8> {
    entry(3, "APIC", &[b"\0image/jpeg\0\x03\0", picture].concat())
}

#[test]
fn a_title_and_a_cover_come_with_the_first_read() {
    let sound = LISTED.file(&uneven(600));
    let entries = [
        text("TIT2", "Ode"),
        text("TPE1", "Ada"),
        front(&jpeg(30_000)),
    ];
    let front = tag(3, 0, &entries);
    // Many programs also write the oldest tag behind it. Nobody needs that one any more.
    for behind in [Vec::new(), old("Od", "Ad", 1)] {
        let bytes = [&front[..], &sound, &behind].concat();
        let mut reader = Reader::new(&bytes);
        let file = reader.open(false).unwrap();
        assert_eq!(reader.reads.len(), 1);
        let names = vec![("title", "Ode".to_owned()), ("artist", "Ada".to_owned())];
        assert_eq!(labels(&file, &bytes), (names, Some(&jpeg(30_000)[..])));
        // The places in the table count from the frame that it lies in.
        let found = all(&file, &bytes);
        assert_eq!((found.len(), found[0].time), (600, -1105));
        assert_eq!(found[0].offset, front.len() as u64 + 417);
    }
}

#[test]
fn a_long_tag_takes_no_more_than_a_look_at_its_title() {
    let sound = LISTED.file(&uneven(600));
    let cover = jpeg(700_000);
    let title = text("TIT2", "Ode");
    let private = entry(3, "PRIV", &[1; 10_000]);
    for (entries, reads) in [
        (vec![title.clone(), front(&cover)], 2),
        // The title is behind the picture, and comes together with the sound.
        (vec![front(&cover), title.clone()], 2),
        (vec![front(&cover), title, private], 3),
    ] {
        let bytes = [tag(3, 0, &entries), sound.clone()].concat();
        let mut reader = Reader::new(&bytes);
        let file = reader.open(false).unwrap();
        assert_eq!(reader.reads.len(), reads, "{:?}", reader.reads);
        let small = reader.reads[1..].iter().all(|read| read.1 <= 64 * 1024);
        assert!(small, "{:?}", reader.reads);
        let names = vec![("title", "Ode".to_owned())];
        assert_eq!(labels(&file, &bytes), (names, Some(&cover[..])));
        assert_eq!(all(&file, &bytes).len(), 600);
    }
}

#[test]
fn nobody_waits_for_what_stands_behind_a_title_and_a_long_cover() {
    // The artist comes with the sound if nothing long is in between. On this device, a look
    // at it takes no time.
    let private = entry(3, "PRIV", &[1; 10_000]);
    for (more, nearby, reads, count) in [
        (None, false, 2, 2),
        (None, true, 2, 2),
        (Some(&private), false, 2, 1),
        (Some(&private), true, 3, 2),
    ] {
        let mut entries = vec![
            text("TIT2", "Ode"),
            front(&jpeg(700_000)),
            text("TPE1", "Ada"),
        ];
        entries.extend(more.cloned());
        let bytes = [tag(3, 0, &entries), LISTED.file(&uneven(600))].concat();
        let mut reader = Reader::new(&bytes);
        let file = reader.open(nearby).unwrap();
        assert_eq!(reader.reads.len(), reads, "{:?}", reader.reads);
        assert_eq!(file.about().tags.text.len(), count);
    }
}

#[test]
fn a_song_can_begin_before_all_of_the_first_read_is_here() {
    const FIRST: usize = 256 * 1024;
    let [title, artist] = [text("TIT2", "Ode"), text("TPE1", "Ada")];
    let small = tag(3, 0, &[title.clone(), front(&jpeg(90_000)), artist.clone()]);
    let private = entry(3, "PRIV", &[1; 60_000]);
    let private = tag(3, 0, &[title.clone(), private, artist]);
    let large = tag(3, 0, &[title, front(&jpeg(700_000))]);
    let behind = old("Ode", "Ada", 1);
    let table = LISTED.file(&uneven(2000));
    let short = [&steady(80).concat()[..], &behind].concat();
    // A frame with all the channels that others can add to it.
    let more = (0..8).map(|number| enhanced(1, number, 4096));
    let wide = [enhanced(0, 0, 4096), more.collect::<Vec<_>>().concat()].concat();
    // How many bytes that takes, and where to go on then.
    let songs = [
        (steady(2000).concat(), 32_768, None),
        (table.clone(), 32_768, None),
        // The title is only at the end, or could be there.
        ([&table[..], &behind].concat(), 32_768, Some(4096)),
        (short.clone(), short.len(), None),
        // A cover in the first read is worth the wait, and so is what stands behind it.
        ([&small[..], &table].concat(), small.len() + 32_768, None),
        ([&large[..], &table].concat(), 1_058, Some(table.len())),
        // What nobody needs arrives anyway.
        (
            [&private[..], &table].concat(),
            private.len() + 32_768,
            None,
        ),
        // It takes more to see where the first frame ends.
        (wide.repeat(8), wide.len() + 32, None),
        // The more of these is known, the better.
        (uneven(2000).concat(), FIRST, Some(4096)),
        (marked(&uneven(9000), 60, true), FIRST, None),
        ([&table[..], &table].concat(), FIRST, Some(4096)),
    ];
    for (bytes, count, left) in songs {
        let mut opening = Opening::new(bytes.len() as u64);
        opening.alone();
        assert!(!opening.enough(&bytes));
        opening.equipped();
        for less in [count / 4, count - 1] {
            assert!(!opening.enough(&bytes[..less]), "{less} of {count}");
        }
        let all_here = count == bytes.len().min(FIRST);
        assert!(all_here || opening.enough(&bytes[..count]), "{count}");
        match opening.provide(&bytes[..count]) {
            Step::Read { offset, .. } => assert_eq!(Some(bytes.len() - offset as usize), left),
            Step::Done(file) => {
                assert_eq!(left, None);
                let (file, whole) = (file.unwrap(), open(&bytes).unwrap());
                assert_eq!(labels(&file, &bytes), labels(&whole, &bytes));
                assert_eq!(file.about().duration, whole.about().duration);
                assert_eq!(all(&file, &bytes), all(&whole, &bytes));
            }
        }
    }
}

#[test]
fn nobody_waits_for_a_whole_file_to_learn_its_title() {
    let title = old("Ode", "Ada", 1);
    for sound in [steady(2000), uneven(2000)] {
        for sound in [sound.concat(), LISTED.file(&sound)] {
            let bytes = [&sound[..], &title].concat();
            let mut reader = Reader::new(&bytes);
            let file = reader.open_as(Opening::in_order).unwrap();
            assert_eq!(reader.reads.len(), 1);
            assert_eq!(all(&file, &bytes).len(), 2000);
            let length = 2000. * 1152. / 44_100.;
            assert!((file.about().duration - length).abs() < 0.1 * length);
        }
    }
    // Here it comes with the first read.
    let bytes = [steady(200).concat(), title].concat();
    let file = Reader::new(&bytes).open_as(Opening::in_order).unwrap();
    assert_eq!(labels(&file, &bytes).0[0].1, "Ode");
}

#[test]
fn tags_can_follow_on_each_other() {
    let sound = steady(700).concat();
    let foot = {
        let tag = tag(4, 0x10, &[entry(4, "TALB", b"\0Late"), vec![0; 99]]);
        let foot = [b"3DI", &tag[3..10]].concat();
        [tag, foot].concat()
    };
    let first = tag(3, 0, &[text("TIT2", "Ode")]);
    let second = tag(
        2,
        0,
        &[entry(2, "TT2", b"\0Other"), entry(2, "TP1", b"\0Ada")],
    );
    let bytes = [first, foot, second, sound].concat();
    let file = open(&bytes).unwrap();
    let names = [("title", "Ode"), ("album", "Late"), ("artist", "Ada")];
    let names = names.map(|(field, text)| (field, text.to_owned()));
    assert_eq!(labels(&file, &bytes), (names.to_vec(), None));
    assert_eq!(file.about().duration, 700. * 1152. / 44_100.);
    // Nobody writes that many, but a hostile file could.
    let many = [tag(3, 0, &[]).repeat(17), steady(700).concat()].concat();
    assert!(open(&many).is_none());
}

#[test]
fn the_sound_ends_where_the_last_tags_begin() {
    let items: [(&str, u8, &[u8]); 2] = [
        (
            "Title",
            0,
            b"A longer title than the oldest tag has room for",
        ),
        (
            "Cover Art (Front)",
            1,
            &[b"a.jpg\0", &jpeg(20_000)[..]].concat(),
        ),
    ];
    let ape = ape(&items, true);
    let short = old("A longer title than the oldest", "Ada", 3);
    let table = LISTED.file(&uneven(900));
    for (sound, length) in [
        (steady(900).concat(), 900 * 1152),
        (uneven(40).concat(), 40 * 1152),
        (table, 900 * 1152 - 1576),
        (steady(5).concat(), 5 * 1152),
    ] {
        // One read for each tag that does not fit into the one before.
        for (tags, reads) in [(vec![&short], 2), (vec![&ape], 3), (vec![&ape, &short], 3)] {
            let tags = tags.into_iter().flatten().copied().collect::<Vec<_>>();
            let bytes = [&sound[..], &tags].concat();
            let mut reader = Reader::new(&bytes);
            let file = reader.open(false).unwrap();
            assert!(reader.reads.len() <= reads, "{:?}", reader.reads);
            assert_eq!(file.about().duration, f64::from(length) / 44_100.);
            let (names, cover) = labels(&file, &bytes);
            let title = if tags.len() > 200 {
                items[0].2
            } else {
                &items[0].2[..30]
            };
            assert_eq!(names[0].1.as_bytes(), title);
            assert_eq!(cover.map(<[u8]>::len), (tags.len() > 200).then_some(20_000));
            let last = all(&file, &bytes).last().copied().unwrap();
            assert!(last.offset + u64::from(last.size) <= sound.len() as u64);
        }
    }
}

#[test]
fn chapters_end_where_the_next_one_begins() {
    let chapter = |start: u32, title: &str| {
        let places = [start, start, u32::MAX, u32::MAX].map(u32::to_be_bytes);
        entry(
            3,
            "CHAP",
            &[&b"c\0"[..], &places.concat(), &text("TIT2", title)].concat(),
        )
    };
    // The last one begins after the end.
    let chapters = [
        chapter(9000, "Two"),
        chapter(0, "One"),
        chapter(99_000, "Three"),
    ];
    let bytes = [tag(3, 0, &chapters), steady(700).concat()].concat();
    let file = open(&bytes).unwrap();
    let chapters = &file.about().chapters;
    let chapters: Vec<_> = chapters
        .iter()
        .map(|c| (&*c.title, c.start, c.end))
        .collect();
    assert_eq!(chapters, [("One", 0., 9.), ("Two", 9., 99.)]);
}

#[test]
fn only_a_host_with_decoders_and_no_other_reader_gets_these_files() {
    let speech = [&b"#!AMR\n"[..], &[0x3c; 32].repeat(50)].concat();
    for bytes in [steady(50).concat(), adts(&noise(300, 1)).repeat(50), speech] {
        let open = |tell: fn(&mut Opening)| {
            let mut opening = Opening::new(bytes.len() as u64);
            tell(&mut opening);
            crate::file::finish(opening, &bytes).is_some()
        };
        assert!(!open(|_| ()));
        assert!(!open(|opening| opening.alone()));
        assert!(!open(|opening| opening.equipped()));
        assert!(!open(|opening| opening.nearby()));
        assert!(open(|opening| {
            opening.alone();
            opening.equipped();
        }));
    }
}
