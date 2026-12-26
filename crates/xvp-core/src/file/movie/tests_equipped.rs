//! What only a host with the decoders of a device gets.

use super::tests::{Sketch, aac, atom, audio, avc, esds, sound, turned, video, words};
use super::*;
use crate::file::{self, ALONE, Step};

const EQUIPPED: Host = Host {
    alone: false,
    equipped: true,
    ..ALONE
};

fn header(tracks: &[Vec<u8>]) -> Vec<u8> {
    let mvhd = atom(b"mvhd", &[&words(&[0, 0, 0, 1000, 0])]);
    [&mvhd, &tracks.concat()[..]].concat()
}

fn open(tracks: &[Vec<u8>]) -> Option<File> {
    Movie::open(header(tracks), 0, u64::MAX, EQUIPPED)
}

/// Only the reader of a device takes this.
fn alone_there(tracks: &[Vec<u8>]) -> Option<File> {
    let usual = Movie::open(header(tracks), 0, u64::MAX, Host::default());
    assert!(usual.is_none(), "a browser cannot play it");
    open(tracks)
}

fn about(entry: Vec<u8>, base: Sketch) -> Option<Track> {
    let file = alone_there(&[Sketch { entry, ..base }.build()])?;
    Some(file.about().tracks[0].clone())
}

/// Plain sound that counts every moment. `runs` has moments and how long each lasts,
/// `chunks` has the first chunk and how many moments are in each from there on.
struct Plain<'a> {
    entry: Vec<u8>,
    scale: u32,
    /// The size of a sample as the file states it.
    size: u32,
    runs: &'a [[u32; 2]],
    chunks: &'a [[u32; 2]],
    places: Vec<u64>,
}

impl Plain<'_> {
    fn build(&self) -> Vec<u8> {
        let count = self.runs.iter().fold(0, |sum, run| sum + run[0]);
        let rows =
            |rows: &[u8], width: usize| [&words(&[0, (rows.len() / width) as u32]), rows].concat();
        let chunks: Vec<_> = self.chunks.iter().map(|&[a, b]| [a, b, 1]).collect();
        let places: Vec<_> = self.places.iter().flat_map(|at| at.to_be_bytes()).collect();
        let tables = [
            atom(b"stsd", &[&words(&[0, 1]), &self.entry]),
            atom(b"stts", &[&rows(&words(self.runs.as_flattened()), 8)]),
            atom(b"stsc", &[&rows(&words(chunks.as_flattened()), 12)]),
            atom(b"co64", &[&rows(&places, 8)]),
            atom(b"stsz", &[&words(&[0, self.size, count])]),
        ];
        let mut tkhd = words(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        tkhd.extend(words(&[1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30, 0, 0]));
        let mdhd = words(&[0, 0, 0, self.scale, 0, 0x55c4 << 16]);
        let hdlr = [&words(&[0, 0]), &b"soun"[..], &[0; 13]].concat();
        let mdia = [
            atom(b"mdhd", &[&mdhd]),
            atom(b"hdlr", &[&hdlr]),
            atom(b"minf", &[&atom(b"stbl", &[&tables.concat()])]),
        ];
        atom(
            b"trak",
            &[&atom(b"tkhd", &[&tkhd]), &atom(b"mdia", &[&mdia.concat()])],
        )
    }
}

/// The first version of a description, for 16 bits at 48 kHz.
fn sixteen(name: &[u8; 4], channels: u16, boxes: &[u8]) -> Vec<u8> {
    let mut entry = sound(name, channels, 48_000, boxes);
    entry[8 + 19] = 16;
    entry
}

/// Two channels of such sound, in chunks of any length.
fn stereo<'a>(runs: &'a [[u32; 2]], chunks: &'a [[u32; 2]], count: u64) -> Plain<'a> {
    Plain {
        entry: sixteen(b"sowt", 2, &[]),
        scale: 48_000,
        size: 4,
        runs,
        chunks,
        places: (0..count).map(|i| 1_000_000 * (i + 1)).collect(),
    }
}

/// All packets, after making sure that a seek finds the same ones.
fn packets(file: &File) -> Vec<Sample> {
    let all = file::samples(file, &[], 0, f64::MIN);
    let scale = f64::from(file.about().tracks[0].scale);
    for (i, sample) in all.iter().enumerate() {
        // Sound starts a tenth of a second early, for decoders that need that.
        for ticks in [0.5, sample.duration as f64 - 0.5] {
            let seconds = (sample.time as f64 + ticks) / scale + 0.1;
            let found = file::samples(file, &[], 0, seconds);
            assert_eq!(found, all[i..], "from {seconds}");
        }
    }
    all
}

#[test]
fn plain_sound_comes_in_packets_with_exact_places_and_times() {
    // A second, two of a second and a half, one moment, and a tenth.
    let chunks = [[1, 48_000], [2, 72_000], [4, 1], [5, 4_800]];
    let track = stereo(&[[196_801, 1]], &chunks, 5);
    let all = packets(&alone_there(&[track.build()]).unwrap());
    let (mut time, mut chunk, mut at) = (0, 0, 0);
    let lengths = [48_000, 72_000, 72_000, 1, 4_800];
    for sample in &all {
        assert_eq!(sample.time, time);
        assert_eq!(sample.offset, track.places[chunk] + at);
        assert_eq!(u64::from(sample.size), 4 * sample.duration);
        assert!(sample.key && !sample.more);
        assert!(lengths[chunk] == 1 || (960..=4_800).contains(&sample.duration));
        time += sample.duration as i64;
        at += u64::from(sample.size);
        if at == 4 * lengths[chunk] {
            (chunk, at) = (chunk + 1, 0);
        }
    }
    assert_eq!((time, chunk), (196_801, 5));
    assert_eq!(all.len(), 20 + 30 + 30 + 1 + 2);
}

#[test]
fn plain_sound_can_pause_between_two_moments() {
    // The last moment before the pause lasts half a second.
    let runs = [[9_999, 1], [1, 24_000], [30_000, 1]];
    let file = open(&[stereo(&runs, &[[1, 40_000]], 1).build()]).unwrap();
    let all = packets(&file);
    let pause = all.iter().position(|sample| sample.duration == 24_000);
    let [pause, next] = all[pause.unwrap()..][..2] else {
        panic!("sound goes on after the pause");
    };
    assert_eq!((pause.time, pause.size), (9_999, 4));
    assert_eq!((next.time, next.offset), (33_999, pause.offset + 4));
    let sizes = all.iter().map(|sample| u64::from(sample.size));
    assert_eq!(sizes.sum::<u64>(), 160_000);
}

#[test]
fn ten_hours_of_plain_sound_are_as_quick_as_a_minute() {
    // This would take forever if anything looked at each of the two billion moments.
    let hours = 10 * 3600;
    let runs = [[48_000 * hours, 1]];
    let track = Plain {
        entry: sound(b"in24", 8, 48_000, &[]),
        size: 24,
        places: (0..u64::from(hours)).map(|i| i * 1_200_000).collect(),
        ..stereo(&runs, &[[1, 48_000]], 0)
    };
    let file = open(&[track.build()]).unwrap();
    assert_eq!(file.about().duration, f64::from(hours));
    for seconds in [0, 1, 18_000, hours - 1] {
        let mut cursor = file.seek(0, f64::from(seconds) + 0.1).unwrap();
        for i in 0..20 {
            let Step::Done(Some(sample)) = file.next(&mut cursor) else {
                panic!("all of it is in the header");
            };
            let second = u64::from(seconds);
            assert_eq!(sample.time as u64, second * 48_000 + i * 2_400);
            assert_eq!(sample.offset, second * 1_200_000 + i * 57_600);
            assert_eq!((sample.size, sample.duration), (57_600, 2_400));
        }
    }
    let end = file::samples(&file, &[], 0, f64::MAX);
    assert_eq!(end.len(), 1);
}

#[test]
fn a_file_can_already_have_packets_of_plain_sound() {
    // Blocks of 1024 moments, as some cameras write them.
    let track = Sketch {
        durations: &[1024; 6],
        chunks: &[3, 3],
        ..audio(sixteen(b"twos", 2, &[]))
    };
    let file = alone_there(&[track.build()]).unwrap();
    let samples = file::samples(&file, &[], 0, 0.);
    let sizes: Vec<_> = samples.iter().map(|sample| sample.size).collect();
    assert_eq!(sizes, [10, 11, 12, 13, 14, 15]);
    // The same with a size for all of them.
    let runs = [[60, 1024]];
    let track = Plain {
        size: 4096,
        ..stereo(&runs, &[[1, 30]], 2)
    };
    let all = packets(&open(&[track.build()]).unwrap());
    assert_eq!((all[0].size, all[0].duration), (8192, 2048));
    assert_eq!(all.len(), 30);
}

/// The third version of a description, where `bits` have `flags` and make `size` bytes.
fn linear(channels: u32, bits: u32, flags: u32, size: u32) -> Vec<u8> {
    let mut entry = vec![0; 64];
    entry[8..28].copy_from_slice(&[
        0, 2, 0, 0, 0, 0, 0, 0, 0, 3, 0, 16, 255, 254, 0, 0, 0, 1, 0, 0,
    ]);
    entry[28..32].copy_from_slice(&72_u32.to_be_bytes());
    entry[32..40].copy_from_slice(&96_000_f64.to_be_bytes());
    entry[40..].copy_from_slice(&words(&[channels, 0x7f00_0000, bits, flags, size, 1]));
    atom(b"lpcm", &[&entry])
}

/// The second version, which wraps what is about the codec.
fn wrapped(name: &[u8; 4], bits: u16, inner: &[u8]) -> Vec<u8> {
    let mut entry = vec![0; 44];
    entry[9] = 1;
    entry[17] = 2;
    entry[18..20].copy_from_slice(&bits.to_be_bytes());
    entry[24..26].copy_from_slice(&48_000_u16.to_be_bytes());
    atom(name, &[&entry, &atom(b"wave", &[inner])])
}

#[test]
fn every_name_of_plain_sound_is_known() {
    // Samples that count one moment, with the size that the description leads to.
    let read = |entry: Vec<u8>, scale, size| {
        let runs = [[48_000, 1]];
        let track = Plain {
            entry,
            scale,
            size,
            ..stereo(&runs, &[[1, 48_000]], 1)
        };
        let file = alone_there(&[track.build()])?;
        let track = &file.about().tracks[0];
        Some((track.codec, track.sample_rate, track.channels))
    };
    let little = atom(b"enda", &[&[0, 1]]);
    let big = atom(b"enda", &[&[0, 0]]);
    for (name, bits, inner, codec, size) in [
        (b"sowt", 16, &[][..], "pcm_s16le", 4),
        (b"twos", 16, &[], "pcm_s16be", 4),
        (b"twos", 8, &[], "pcm_s8", 2),
        (b"raw ", 8, &[], "pcm_u8", 2),
        (b"NONE", 16, &[], "pcm_s16be", 4),
        (b"in24", 16, &little, "pcm_s24le", 6),
        (b"in24", 24, &big, "pcm_s24be", 6),
        (b"in32", 16, &[], "pcm_s32be", 8),
        (b"in32", 32, &little, "pcm_s32le", 8),
        (b"fl32", 16, &little, "pcm_f32le", 8),
        (b"fl32", 32, &[], "pcm_f32be", 8),
        (b"fl64", 64, &little, "pcm_f64le", 16),
        (b"fl64", 16, &big, "pcm_f64be", 16),
        (b"ulaw", 16, &[], "pcm_mulaw", 2),
        (b"alaw", 16, &[], "pcm_alaw", 2),
    ] {
        let expected = Some((codec, 48_000, 2));
        let entry = wrapped(name, bits, inner);
        assert_eq!(read(entry.clone(), 48_000, size), expected, "{codec}");
        // Old files state the size of a single byte, whatever it is.
        assert_eq!(read(entry, 48_000, 1), expected, "{codec}");
    }
    for (bits, flags, size, codec) in [
        (16, 0b1100, 4, "pcm_s16le"),
        (16, 0b1110, 4, "pcm_s16be"),
        (24, 0b1100, 6, "pcm_s24le"),
        // The number is at the upper end of a larger one.
        (24, 0b1_0100, 8, "pcm_s32le"),
        (32, 0b1001, 8, "pcm_f32le"),
        (64, 0b1011, 16, "pcm_f64be"),
        (8, 0b1000, 2, "pcm_u8"),
        (8, 0b1100, 2, "pcm_s8"),
    ] {
        let entry = linear(2, bits, flags, size);
        let expected = Some((codec, 96_000, 2));
        assert_eq!(read(entry, 96_000, size), expected, "{flags:b}");
    }
    let config = |flags, bits| atom(b"pcmC", &[&[0, 0, 0, 0, flags, bits]]);
    for (name, flags, bits, codec) in [
        (b"ipcm", 1, 16, "pcm_s16le"),
        (b"ipcm", 0, 24, "pcm_s24be"),
        (b"fpcm", 1, 32, "pcm_f32le"),
        (b"fpcm", 0, 64, "pcm_f64be"),
    ] {
        let entry = sound(name, 2, 48_000, &config(flags, bits));
        let size = u32::from(bits) / 4;
        assert_eq!(read(entry, 48_000, size), Some((codec, 48_000, 2)));
    }
    // A rate that does not fit into its field is in the clock, or in a box.
    let entry = sound(b"ipcm", 2, 0, &config(1, 16));
    let high = Some(("pcm_s16le", 192_000, 2));
    assert_eq!(read(entry, 192_000, 4), high);
    let rate = atom(b"srat", &[&words(&[0, 192_000])]);
    let mut entry = sound(b"ipcm", 2, 48_000, &[config(1, 16), rate].concat());
    entry[8 + 9] = 1;
    assert_eq!(read(entry, 192_000, 4), high);
}

#[test]
fn the_speakers_of_plain_sound_come_with_the_track() {
    let layout = atom(b"chan", &[&words(&[0, 121 << 16 | 6, 0, 0])]);
    let places = atom(b"chnl", &[&[0, 0, 0, 0, 1, 6, 0, 0, 0, 0, 0, 0, 0, 0]]);
    for (name, extra) in [(b"chan", layout), (b"chnl", places)] {
        let runs = [[100, 1]];
        let track = Plain {
            entry: sixteen(b"twos", 6, &extra),
            size: 12,
            ..stereo(&runs, &[[1, 100]], 1)
        };
        let file = open(&[track.build()]).unwrap();
        let expected = [(*name, extra[8..].to_vec())];
        assert_eq!(file.about().tracks[0].records, expected);
    }
}

#[test]
fn plain_sound_that_contradicts_itself_is_declined() {
    let runs = [[48_000, 1]];
    let good = || stereo(&runs, &[[1, 48_000]], 1);
    let opens = |track: Plain| open(&[track.build()]).is_some();
    assert!(opens(good()));
    for size in [2, 3, 5, 7, u32::MAX, 1 << 31] {
        assert!(!opens(Plain { size, ..good() }), "{size}");
    }
    // Not the rate of its clock.
    for scale in [600, 44_100, 96_000, 1 << 30] {
        assert!(!opens(Plain { scale, ..good() }), "{scale}");
    }
    let with = |entry| opens(Plain { entry, ..good() });
    for channels in [0, 65, 65_535] {
        assert!(!with(sixteen(b"sowt", channels, &[])));
        assert!(!with(linear(channels.into(), 16, 0b1100, 4)));
    }
    assert!(!with(linear(u32::MAX, 16, 0b1100, 4)));
    for (bits, flags, size) in [
        (0, 0b1100, 4),
        // Another number of bits than bytes, at the lower end.
        (20, 0b0100, 6),
        // One channel after the other.
        (16, 0b10_1100, 2),
        (16, 0b1000, 4),
        (16, 0b1100, 0),
        (16, 0b1100, u32::MAX),
        (128, 0b1001, 32),
    ] {
        assert!(!with(linear(2, bits, flags, size)), "{bits} {flags:b}");
    }
    for rate in [0., -1., f64::NAN, f64::INFINITY, 1e300] {
        let mut entry = linear(2, 16, 0b1100, 4);
        entry[8 + 32..][..8].copy_from_slice(&rate.to_be_bytes());
        assert!(!with(entry), "{rate}");
    }
    for size in [0, 7, u32::MAX] {
        let mut entry = linear(2, 16, 0b1100, 4);
        entry[8 + 28..][..4].copy_from_slice(&size.to_be_bytes());
        assert!(!with(entry) || size == 0, "{size}");
    }
    // Nothing says what the numbers are.
    assert!(!with(sixteen(b"ipcm", 2, &[])));
    assert!(!with(sound(b"sowt", 2, 48_000, &[])));
    // Billions of samples with a size of their own.
    let mut track = good().build();
    let sizes = track.windows(4).position(|name| name == b"stsz").unwrap() + 8;
    track[sizes..sizes + 8].copy_from_slice(&words(&[0, u32::MAX]));
    assert!(open(&[track]).is_none());
}

#[test]
fn a_number_can_stand_for_a_language() {
    // The builder writes English, as letters.
    let numbered = |number: u16| {
        let mut track = video().build();
        let at = track.windows(4).position(|part| part == b"mdhd").unwrap() + 24;
        assert_eq!(track[at..at + 2], [0x15, 0xc7]);
        track[at..at + 2].copy_from_slice(&number.to_be_bytes());
        track
    };
    for (number, name) in [
        (1, "fra"),
        (12, "ara"),
        (33, "zho"),
        (46, "bel"),
        (47, ""),
        (0x3ff, ""),
    ] {
        let file = alone_there(&[numbered(number)]).unwrap();
        assert_eq!(file.about().tracks[0].language, name, "{number}");
    }
    for (number, name) in [(0, "eng"), (0x7fff, ""), (0x55c4, "und")] {
        let file = open(&[numbered(number)]).unwrap();
        assert_eq!(file.about().tracks[0].language, name, "{number}");
    }
}

#[test]
fn every_picture_of_prores_is_a_place_to_start() {
    for name in [b"apco", b"apcs", b"apcn", b"apch", b"ap4h", b"ap4x"] {
        let mut entry = vec![0; 78];
        entry[24..28].copy_from_slice(&[7, 128, 4, 56]);
        let colors = atom(b"colr", &[b"nclc\0\x01\0\x01\0\x01"]);
        // The file only lists the first one.
        let track = Sketch {
            entry: atom(name, &[&entry, &colors]),
            offsets: &[],
            edits: &[],
            keys: Some(&[1]),
            ..video()
        };
        let file = alone_there(&[track.build()]).unwrap();
        let track = &file.about().tracks[0];
        assert_eq!((track.codec, &track.config[..]), ("prores", &name[..]));
        assert_eq!((track.width, track.height), (1920, 1080));
        assert_eq!(track.color, Some([1, 1, 1, 0]));
        let samples = file::samples(&file, &[], 0, 0.);
        assert_eq!(samples.len(), 6);
        assert!(samples.iter().all(|sample| sample.key));
        assert_eq!(file::samples(&file, &[], 0, 0.17)[0].time, 160);
    }
}

/// The entry of a picture with another name and more boxes.
fn renamed(name: &[u8; 4], config: &[u8]) -> Vec<u8> {
    let entry = &avc(640, 480)[8..86];
    atom(name, &[entry, config])
}

/// The record of HEVC without any parameters.
fn hevc() -> Vec<u8> {
    let mut config = [0; 23];
    (config[0], config[1], config[12], config[21]) = (1, 2, 93, 0xf);
    atom(b"hvcC", &[&config])
}

#[test]
fn other_names_of_known_pictures_are_for_a_device() {
    let track = |entry| about(entry, video());
    let config = &avc(640, 480)[86..];
    let found = track(renamed(b"avc3", config)).unwrap();
    assert_eq!((found.codec, found.profile), ("h264", 100));
    // A browser plays this one, with its parameters inside the pictures.
    let plain = Sketch {
        entry: renamed(b"hev1", &hevc()),
        ..video()
    };
    let host = Host::default();
    let file = Movie::open(header(&[plain.build()]), 0, 10_000, host).unwrap();
    assert_eq!(file.about().tracks[0].codec, "hevc");

    for name in [b"dvh1", b"dvhe"] {
        let read = |record: Option<[u8; 5]>| {
            let record = record.map_or(Vec::new(), |record| atom(b"dvcC", &[&record, &[0; 19]]));
            track(renamed(name, &[hevc(), record].concat()))
        };
        // Colors of its own: whoever plays it has to know.
        let five = read(Some([1, 0, 5 << 1, 0x2d, 0x00])).unwrap();
        assert!(five.dolby);
        assert_eq!(five.codec, "hevc");
        assert_eq!(five.records[0].0, *b"dvcC");
        // Ordinary HDR beneath.
        let eight = read(Some([1, 0, 8 << 1, 0x2d, 0x10])).unwrap();
        assert!(!eight.dolby);
        // Nobody knows how these are to be shown.
        assert!(read(Some([1, 0, 8 << 1, 0x2d, 0x00])).is_none());
        assert!(read(None).is_none());
    }
}

#[test]
fn mpeg4_can_stand_for_motion_jpeg() {
    let entry = renamed(b"mp4v", &esds(0x6c, &[]));
    assert_eq!(about(entry, video()).unwrap().codec, "mjpeg");
    let older = renamed(b"mp4v", &esds(0x61, &[]));
    assert!(about(older, video()).is_none());
}

#[test]
fn films_from_old_phones_are_for_a_device() {
    // Who made it, a version, the level, and the profile.
    let about_it = atom(b"d263", &[b"FFMP\0\x0a\0"]);
    for name in [b"s263", b"h263", b"H263"] {
        let entry = renamed(name, &about_it);
        let track = Sketch { entry, ..video() }.build();
        let file = alone_there(std::slice::from_ref(&track)).unwrap();
        let about = &file.about().tracks[0];
        assert_eq!((about.kind, about.codec), (Kind::Video, "h263"));
        assert_eq!((about.width, about.height), (640, 480));
        assert!(about.config.is_empty());
        // No browser has a decoder.
        assert!(Movie::open(header(&[track]), 0, 10_000, Host::default()).is_none());
    }
}

#[test]
fn single_pictures_play_only_if_there_is_no_film() {
    let single = |id| {
        let entry = renamed(b"jpeg", &[]);
        Sketch {
            id,
            entry,
            ..video()
        }
        .build()
    };
    let kinds = |tracks: &[Vec<u8>]| {
        let tracks = alone_there(tracks).unwrap().about().tracks.clone();
        let kinds = tracks.iter().map(|track| (track.kind, track.codec));
        kinds.collect::<Vec<_>>()
    };
    assert_eq!(kinds(&[single(1)]), [(Kind::Video, "mjpeg")]);
    let both = [(Kind::Video, "h264"), (Kind::Other, "")];
    assert_eq!(kinds(&[video().build(), single(3)]), both);
}

#[test]
fn sound_with_more_than_six_channels_is_for_a_device() {
    // Two pairs behind the usual one, in a further substream.
    let record = atom(b"dec3", &[&[0x18, 0, 0x20, 0x0f, 2, 2]]);
    let track = about(sound(b"ec-3", 2, 48_000, &record), audio(Vec::new())).unwrap();
    assert_eq!((track.codec, track.channels), ("eac3", 8));
    // Several programs at once.
    let record = atom(b"dec3", &[&[0x18, 1, 0x20, 0x0f, 2, 2, 0x20, 0x0f, 0]]);
    assert!(about(sound(b"ec-3", 2, 48_000, &record), audio(Vec::new())).is_none());

    // Layouts with a number, and two that are spelled out.
    let wide = [0x11, 0x80, 4, 0xcc, 5, 0, 1, 8, 0xc8, 0, 0];
    let seven = [0x11, 0x80, 4, 0xc8, 9, 0, 1, 8, 0x84, 0, 0];
    for (config, channels) in [
        (&[0x11, 0xd8, 0][..], 7),
        (&[0x11, 0xe0], 8),
        (&[0x11, 0xf0], 8),
        (&wide, 8),
        (&seven, 7),
    ] {
        let track = about(aac(config), audio(Vec::new())).unwrap();
        let shape = (
            track.codec,
            track.channels,
            track.sample_rate,
            track.profile,
        );
        assert_eq!(shape, ("aac", channels, 48_000, 1), "{config:x?}");
        assert_eq!(track.config, config);
    }
    // One that is cut short, and one without any channels.
    for config in [&wide[..5], &[0x11, 0x80, 0, 0, 0, 0, 0, 0]] {
        assert!(about(aac(config), audio(Vec::new())).is_none());
    }
}

#[test]
fn quicktime_has_names_for_the_older_layers_of_mpeg_sound() {
    for (name, codec) in [(b".mp1", "mp1"), (b".mp2", "mp2")] {
        let track = about(sound(name, 2, 48_000, &[]), audio(Vec::new())).unwrap();
        let shape = (track.codec, track.channels, track.sample_rate);
        assert_eq!(shape, (codec, 2, 48_000));
    }
}

#[test]
fn damage_to_what_only_devices_play_never_runs_away() {
    let runs = [[4_000, 1], [96_000, 1]];
    let plain = Plain {
        entry: linear(2, 16, 0b1100, 4),
        scale: 96_000,
        ..stereo(&runs, &[[1, 30_000], [3, 40_000]], 3)
    };
    let mut pictures = renamed(
        b"dvh1",
        &[hevc(), atom(b"dvcC", &[&[1, 0, 10, 0, 0]])].concat(),
    );
    pictures.extend([0; 4]);
    let film = Sketch {
        entry: renamed(b"ap4h", &[]),
        ..video()
    };
    let dolby = Sketch {
        entry: pictures,
        ..video()
    };
    let further = atom(b"dec3", &[&[0x18, 0, 0x20, 0x0f, 2, 2]]);
    let more = audio(sound(b"ec-3", 2, 48_000, &further));
    let good = header(&[plain.build(), film.build(), more.build(), dolby.build()]);
    let both = Host {
        equipped: true,
        ..ALONE
    };
    assert!(Movie::open(good.clone(), 0, u64::MAX, both).is_some());
    let exercise = |data: Vec<u8>| {
        let Some(movie) = Movie::open(data, 0, u64::MAX, both) else {
            return;
        };
        for index in 0..movie.about().tracks.len() {
            for seconds in [0., 0.5, 1e300, f64::NAN] {
                let Some(mut cursor) = movie.seek(index, seconds) else {
                    continue;
                };
                // A few are enough, since billions of moments are fine.
                for _ in 0..50 {
                    if !matches!(movie.next(&mut cursor), Step::Done(Some(_))) {
                        break;
                    }
                }
            }
        }
    };
    for end in 0..good.len() {
        exercise(good[..end].to_vec());
    }
    for at in 0..good.len() {
        for value in [0, 1, 0x7f, 0x80, 0xff, good[at] ^ 1] {
            let mut bad = good.clone();
            bad[at] = value;
            exercise(bad);
        }
    }
}

#[test]
fn a_film_from_a_front_camera_can_be_a_mirror_image() {
    for (numbers, rotation) in [
        ([-1, 0, 0, 1], 0),
        ([1, 0, 0, -1], -180),
        ([0, 1, 1, 0], 90),
        ([0, -1, -1, 0], -90),
    ] {
        let film = alone_there(&[turned(video().build(), numbers)]).unwrap();
        let track = &film.about().tracks[0];
        assert_eq!((track.rotation, track.mirrored), (rotation, true));
    }
    assert!(alone_there(&[turned(video().build(), [1, 1, -1, 1])]).is_none());
}
