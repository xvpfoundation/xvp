use super::*;
use crate::file::{self, ALONE};

pub(crate) fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let size = (body.len() as u32 + 8).to_be_bytes();
    [&size[..], name, &body].concat()
}

pub(crate) fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

#[test]
fn the_next_box_can_be_known_before_the_first_media_payload_arrives() {
    let mut prefix = atom(b"ftyp", &[b"isom"]);
    prefix.extend(atom(b"free", &[]));
    let before = prefix.len() as u64;
    let size = before + (1 << 33);
    prefix.extend(words(&[1]));
    prefix.extend(b"mdat");
    prefix.extend((1_u64 << 33).to_be_bytes());
    assert_eq!(after_media(&prefix, size + 8), Some(size));
    assert_eq!(after_media(&prefix, size), None);
    assert_eq!(after_media(&prefix, size - 1), None);
    assert_eq!(after_media(&prefix[..30], size + 8), None);
    let fast = [atom(b"moov", &[]), prefix].concat();
    assert_eq!(after_media(&fast, size + 16), None);
    assert_eq!(after_media(b"\0\0\0\0mdat", size), None);
}

// A list with a version, a count and the entries.
fn table(name: &[u8; 4], width: usize, values: &[u32]) -> Vec<u8> {
    let count = (values.len() / width) as u32;
    atom(name, &[&words(&[0, count]), &words(values)])
}

pub(crate) struct Sketch<'a> {
    pub(crate) id: u32,
    pub(crate) handler: &'a [u8; 4],
    pub(crate) scale: u32,
    pub(crate) entry: Vec<u8>,
    pub(crate) edits: &'a [(u32, i32)],
    pub(crate) durations: &'a [u32],
    pub(crate) offsets: &'a [i32],
    pub(crate) keys: Option<&'a [u32]>,
    // Samples in each chunk, and where the first chunk lies.
    pub(crate) chunks: &'a [u32],
    pub(crate) at: u32,
    pub(crate) chapters: u32,
}

/// Say in a built track how a viewer should see it: the four numbers of the matrix that
/// turn and mirror.
pub(crate) fn turned(mut track: Vec<u8>, numbers: [i32; 4]) -> Vec<u8> {
    let matrix = track.windows(4).position(|name| name == b"tkhd").unwrap() + 4 + 40;
    for (place, number) in [0, 1, 3, 4].into_iter().zip(numbers) {
        track[matrix + 4 * place..][..4].copy_from_slice(&(number << 16).to_be_bytes());
    }
    track
}

impl Sketch<'_> {
    // Sample number n is n + 10 bytes long. Chunks lie 1000 bytes apart.
    pub(crate) fn build(&self) -> Vec<u8> {
        let count = self.durations.len() as u32;
        let mut tkhd = words(&[1, 0, 0, self.id, 0, 0, 0, 0, 0, 0]);
        tkhd.extend(words(&[1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30]));
        tkhd.extend(words(&[0, 0]));
        let mut mdhd = words(&[0, 0, 0, self.scale, 0]);
        mdhd.extend([0x15, 0xc7, 0, 0]);
        let hdlr = [&words(&[0, 0]), &self.handler[..], &[0; 12], b"Main\0"].concat();
        let edits: Vec<_> = self
            .edits
            .iter()
            .flat_map(|&(length, start)| [length, start.cast_unsigned(), 1 << 16])
            .collect();
        let durations: Vec<_> = self.durations.iter().flat_map(|&d| [1, d]).collect();
        let offsets: Vec<_> = self
            .offsets
            .iter()
            .flat_map(|&o| [1, o.cast_unsigned()])
            .collect();
        let chunks: Vec<_> = self
            .chunks
            .iter()
            .zip(1..)
            .flat_map(|(&samples, i)| [i, samples, 1])
            .collect();
        let places: Vec<_> = (0..self.chunks.len() as u32)
            .map(|i| self.at + 1000 * i)
            .collect();
        let mut sizes = words(&[0, 0, count]);
        sizes.extend(words(&(10..10 + count).collect::<Vec<_>>()));
        let mut tables = vec![
            atom(b"stsd", &[&words(&[0, 1]), &self.entry]),
            table(b"stts", 2, &durations),
            table(b"stsc", 3, &chunks),
            table(b"stco", 1, &places),
            atom(b"stsz", &[&sizes]),
        ];
        if !offsets.is_empty() {
            tables.push(table(b"ctts", 2, &offsets));
        }
        if let Some(keys) = self.keys {
            tables.push(table(b"stss", 1, keys));
        }
        let mut parts = vec![atom(b"tkhd", &[&tkhd])];
        if !edits.is_empty() {
            parts.push(atom(b"edts", &[&table(b"elst", 3, &edits)]));
        }
        if self.chapters > 0 {
            parts.push(atom(
                b"tref",
                &[&atom(b"chap", &[&words(&[self.chapters])])],
            ));
        }
        parts.push(atom(
            b"mdia",
            &[
                &atom(b"mdhd", &[&mdhd]),
                &atom(b"hdlr", &[&hdlr]),
                &atom(b"minf", &[&atom(b"stbl", &[&tables.concat()])]),
            ],
        ));
        atom(b"trak", &[&parts.concat()])
    }
}

const SPS: &[u8] =
    b"\x67\x64\x00\x1e\xac\xd9\x40\xa0\x2f\xf9\x70\x11\x00\x00\x03\x00\x01\x00\x00\x03\x00\x3c\x0f\x16\x2d\x96";

pub(crate) fn avc(width: u16, height: u16) -> Vec<u8> {
    let mut entry = vec![0; 78];
    entry[24..26].copy_from_slice(&width.to_be_bytes());
    entry[26..28].copy_from_slice(&height.to_be_bytes());
    let mut config = vec![1, 100, 0, 30, 255, 225, 0, SPS.len() as u8];
    config.extend(SPS);
    atom(b"avc1", &[&entry, &atom(b"avcC", &[&config])])
}

pub(crate) fn sound(name: &[u8; 4], channels: u16, rate: u32, config: &[u8]) -> Vec<u8> {
    let mut entry = vec![0; 28];
    entry[16..18].copy_from_slice(&channels.to_be_bytes());
    entry[24..28].copy_from_slice(&(rate << 16).to_be_bytes());
    atom(name, &[&entry, config])
}

pub(crate) fn aac(config: &[u8]) -> Vec<u8> {
    sound(b"mp4a", 2, 44_100, &esds(0x40, config))
}

pub(super) fn esds(kind: u8, config: &[u8]) -> Vec<u8> {
    let specific = [&[5, config.len() as u8], config].concat();
    let decoder = [
        &[4, 13 + specific.len() as u8, kind][..],
        &[0; 12],
        &specific,
    ]
    .concat();
    // The same length in four bytes, as many writers store it.
    let stream = [
        &[3, 0x80, 0x80, 0x80, 3 + decoder.len() as u8, 0, 1, 0][..],
        &decoder,
    ]
    .concat();
    atom(b"esds", &[&[0; 4], &stream])
}

// Six pictures with two reordered groups, two to a chunk.
pub(crate) fn video<'a>() -> Sketch<'a> {
    Sketch {
        id: 1,
        handler: b"vide",
        scale: 1000,
        entry: avc(640, 480),
        edits: &[(240, 80)],
        durations: &[40; 6],
        offsets: &[80, 120, 40, 80, 120, 40],
        keys: Some(&[1, 4]),
        chunks: &[2, 2, 2],
        at: 5000,
        chapters: 0,
    }
}

pub(crate) fn audio<'a>(entry: Vec<u8>) -> Sketch<'a> {
    Sketch {
        id: 2,
        handler: b"soun",
        scale: 48_000,
        entry,
        edits: &[],
        durations: &[1024; 12],
        offsets: &[],
        keys: None,
        chunks: &[5, 5, 2],
        at: 5500,
        chapters: 0,
    }
}

fn header(tracks: &[Vec<u8>], rest: &[u8]) -> Vec<u8> {
    let mvhd = atom(b"mvhd", &[&words(&[0, 0, 0, 1000, 0])]);
    [&mvhd, &tracks.concat(), rest].concat()
}

fn open(tracks: &[Vec<u8>]) -> Option<File> {
    Movie::open(header(tracks, &[]), 0, 10_000, Host::default())
}

fn all(movie: &File, track: usize, seconds: f64) -> Vec<Sample> {
    // The header lists every sample, so there is nothing to read.
    file::samples(movie, &[], track, seconds)
}

#[test]
fn seek_picture_uses_composition_time_and_leaves_the_cursor_at_the_key() {
    let movie = open(&[video().build()]).unwrap();
    for (ms, expected, key) in [
        (0, 0, 0),
        (65, 40, 0),
        (80, 80, 0),
        (179, 160, 120),
        (230, 200, 120),
    ] {
        let time = f64::from(ms) / 1000.;
        let mut cursor = movie.seek(0, time).unwrap();
        assert_eq!(movie.seek_picture(&cursor, time), Some(expected));
        let file::Step::Done(Some(first)) = movie.next(&mut cursor) else {
            panic!("no key")
        };
        assert_eq!(first.time, key);
    }
    let repeated = Sketch {
        offsets: &[80; 6],
        durations: &[40, 0, 40, 40, 40, 40],
        ..video()
    };
    let movie = open(&[repeated.build()]).unwrap();
    let cursor = movie.seek(0, 0.06).unwrap();
    assert_eq!(movie.seek_picture(&cursor, 0.06), None);
}

#[test]
fn finds_a_header_in_front_behind_and_across_windows() {
    let ftyp = atom(b"ftyp", &[b"isom\0\0\0\0"]);
    let moov = atom(b"moov", &[&[7; 100]]);
    let front = [&ftyp[..], &moov, &[0; 50]].concat();
    let mut scan = Scan::new(front.len() as u64);
    let count = front.len();
    assert_eq!(scan.start(), Step::Read { offset: 0, count });
    assert_eq!(
        scan.provide(&front),
        Step::Header {
            bytes: vec![7; 100],
            offset: 24
        }
    );

    // The media lies in between and is never read.
    let mdat = [&words(&[1]), &b"mdat"[..], &(1_u64 << 33).to_be_bytes()].concat();
    let window = [&ftyp[..], &mdat, &vec![0; WINDOW - 16 - 16]].concat();
    let at = 16 + (1 << 33);
    let mut scan = Scan::new(at + moov.len() as u64);
    scan.start();
    let count = moov.len();
    assert_eq!(scan.provide(&window), Step::Read { offset: at, count });
    assert_eq!(
        scan.provide(&moov),
        Step::Header {
            bytes: vec![7; 100],
            offset: at + 8
        }
    );

    // A long header continues where the window ended.
    let moov = atom(b"moov", &[&vec![9; 2 * WINDOW]]);
    let file = [&ftyp[..], &moov].concat();
    let mut scan = Scan::new(file.len() as u64);
    scan.start();
    let mut step = scan.provide(&file[..WINDOW]);
    for (at, count) in [(WINDOW, WINDOW), (2 * WINDOW, 24)] {
        let offset = at as u64;
        assert_eq!(step, Step::Read { offset, count });
        step = scan.provide(&file[at..at + count]);
    }
    assert_eq!(
        step,
        Step::Header {
            bytes: vec![9; 2 * WINDOW],
            offset: 24
        }
    );
}

#[test]
fn a_header_is_found_while_the_reads_still_arrive() {
    let ftyp = atom(b"ftyp", &[b"isom\0\0\0\0"]);
    let moov = atom(b"moov", &[&header(&[video().build()], &[])]);
    let mdat = atom(b"mdat", &[&vec![1; 9_000]]);
    let front = [&ftyp[..], &moov, &mdat].concat();
    let behind = [&ftyp[..], &mdat, &moov].concat();
    for (file, last) in [(&front, 0), (&behind, 9_024)] {
        // Every read arrives in pieces of this many bytes.
        for piece in [1, 15, 16, 17, 100, 1_000, usize::MAX] {
            let mut opening = file::Opening::new(file.len() as u64);
            let mut step = opening.start();
            let mut longest = 0;
            let found = loop {
                let (offset, count) = match step {
                    file::Step::Read { offset, count } => (offset as usize, count),
                    file::Step::Done(found) => break found,
                };
                longest = longest.max(opening.ahead());
                let all = &file[offset..offset + count];
                let mut here = piece.min(count);
                while here < count && !opening.enough(&all[..here]) {
                    here = (here + piece).min(count);
                }
                step = opening.provide(&all[..here]);
            };
            let found = found.expect("a movie");
            assert_eq!(found.about().tracks[0].width, 640, "{piece} from {last}");
            // The whole header is announced once its length is known.
            assert!(piece > 100 || longest + 120 > moov.len() as u64);
        }
    }
    // Other formats get all that they ask for, once it is clear that they are one.
    let mut opening = file::Opening::new(5_000);
    assert!(opening.enough(&[0x1a, 0x45, 0xdf, 0xa3]));
    assert!(!opening.enough(&[0x1a, 0x45, 0xdf]));
    assert!(!opening.enough(&ftyp[..15]));
    let _ = opening.provide(&[0; 5_000]);
    assert!(!opening.enough(&[0; 5_000][..15]));
}

#[test]
fn declines_other_files_without_asking_twice() {
    let ftyp = atom(b"ftyp", &[b"isom\0\0\0\0"]);
    for tail in [
        &b""[..],
        // Too short for a box, then not a box, then a different format.
        b"\0\0\0\0\0\0\0\x01\x02\x03",
        b"\0\0\0\x05mdat\0\0\0\0",
        &atom(b"moof", &[&[0; 40]]),
        &atom(b"sidx", &[&[0; 40]]),
        b"\xff\xff\xff\xffmoov\0\0\0\0\0\0\0\0",
    ] {
        let file = [&ftyp, tail].concat();
        let mut scan = Scan::new(file.len() as u64);
        let mut step = scan.start();
        for _ in 0..4 {
            let Step::Read { offset, count } = step else {
                break;
            };
            step = scan.provide(&file[offset as usize..offset as usize + count]);
        }
        assert_eq!(step, Step::Declined, "{tail:?}");
    }
    assert_eq!(
        Scan::new(10).start(),
        Step::Read {
            offset: 0,
            count: 10
        }
    );
    assert_eq!(Scan::new(10).provide(&[0; 10]), Step::Declined);
    assert_eq!(Scan::new(0).start(), Step::Declined);
    assert_eq!(
        Scan::new(99).provide(b"RIFF\0\0\0\0WAVEfmt "),
        Step::Declined
    );
}

#[test]
fn walks_samples_in_decoding_order_across_chunks() {
    let movie = open(&[video().build(), audio(aac(&[0x12, 0x10])).build()]).unwrap();
    let samples = all(&movie, 0, 0.);
    let places: Vec<_> = samples.iter().map(|s| (s.offset, s.size)).collect();
    let expected = [
        (5000, 10),
        (5010, 11),
        (6000, 12),
        (6012, 13),
        (7000, 14),
        (7014, 15),
    ];
    assert_eq!(places, expected);
    let times: Vec<_> = samples.iter().map(|s| s.time).collect();
    assert_eq!(times, [0, 80, 40, 120, 200, 160]);
    let keys: Vec<_> = samples.iter().map(|s| s.key).collect();
    assert_eq!(keys, [true, false, false, true, false, false]);
    assert_eq!((movie.about().origin, movie.about().duration), (0., 0.256));

    let track = &movie.about().tracks[0];
    assert_eq!((track.kind, track.codec), (Kind::Video, "h264"));
    assert_eq!((track.width, track.height), (640, 480));
    assert_eq!((track.aspect, track.rotation), ((1, 1), 0));
    assert_eq!((track.rate, track.profile, track.level), (25., 100, 30));
    // Samples of 10 to 15 bytes in 0.24 seconds.
    assert_eq!(track.bitrate, 2500);
    assert_eq!((&*track.title, &*track.language), ("Main", "eng"));
    assert_eq!(track.config[8..], *SPS);

    let sounds = all(&movie, 1, 0.);
    assert_eq!(sounds.len(), 12);
    assert_eq!(sounds[4].offset, 5500 + 10 + 11 + 12 + 13);
    assert_eq!((sounds[5].offset, sounds[11].offset), (6500, 7520));
    assert!(sounds.iter().all(|s| s.key));

    // The last sound lies behind the last picture, and the file goes on behind both.
    assert_eq!(movie.end(), Some(7520 + 21));
    assert_eq!(open(&[video().build()]).unwrap().end(), Some(7014 + 15));
}

#[test]
fn reads_mpeg4_pictures_and_no_older_ones_under_their_name() {
    let clip = |kind| {
        let mut entry = vec![0; 78];
        entry[24..28].copy_from_slice(&[2, 128, 1, 224]);
        open(&[Sketch {
            entry: atom(b"mp4v", &[&entry, &esds(kind, &[0, 0, 1, 0xb0, 0xf1])]),
            ..video()
        }
        .build()])
    };
    let movie = clip(0x20).unwrap();
    let track = &movie.about().tracks[0];
    assert_eq!((track.kind, track.codec), (Kind::Video, "mpeg4"));
    assert_eq!((track.width, track.height), (640, 480));
    assert_eq!(track.config, [0, 0, 1, 0xb0, 0xf1]);
    assert_eq!(track.aspect, (0, 0));
    assert_eq!(all(&movie, 0, 0.).len(), 6);
    // MPEG-2, as cameras store it.
    assert!(clip(0x61).is_none());
}

#[test]
fn seeks_to_the_picture_that_decoding_needs() {
    let movie = open(&[video().build(), audio(aac(&[0x12, 0x10])).build()]).unwrap();
    let first = |track, seconds| all(&movie, track, seconds)[0];
    assert_eq!(first(0, -5.).offset, 5000);
    assert_eq!(first(0, 0.119).offset, 5000);
    // The second group starts here, and the seek lands inside a chunk.
    for seconds in [0.12, 0.16, 0.2, 99.] {
        assert_eq!(first(0, seconds), all(&movie, 0, 0.)[3]);
    }
    // Sound starts a few blocks early, which settles its decoder.
    assert_eq!(first(1, 0.2).time, 4 * 1024);
    assert_eq!(first(1, f64::NEG_INFINITY).time, 0);
}

#[test]
fn edits_delay_and_trim_a_track() {
    let late = Sketch {
        edits: &[(500, -1), (160, 120)],
        ..video()
    };
    let movie = open(&[late.build(), audio(aac(&[0x12, 0x10])).build()]).unwrap();
    // The picture before the cut only helps to decode the others.
    let times: Vec<_> = all(&movie, 0, 0.).iter().map(|s| s.time).collect();
    assert_eq!(times, [460, 540, 500, 580, 660, 620]);
    assert_eq!((movie.about().origin, movie.about().duration), (0., 0.66));

    let movie = open(&[late.build()]).unwrap();
    assert_eq!(movie.about().origin, 0.5);
    assert!((movie.about().duration - 0.16).abs() < 1e-9);

    for edits in [
        // Two scenes, a pause in the middle, and an unknown start.
        &[(100, 0), (100, 120)][..],
        &[(100, 0), (100, -1)],
        &[(100, -1)],
        &[(100, -2)],
    ] {
        let cut = Sketch { edits, ..video() };
        assert!(open(&[cut.build()]).is_none(), "{edits:?}");
    }
}

#[test]
fn sound_ends_where_the_edit_does() {
    let sound = |edits| Sketch {
        edits,
        ..audio(aac(&[0x12, 0x10]))
    };
    let samples = |edits| {
        let movie = open(&[sound(edits).build()]).unwrap();
        let samples = all(&movie, 0, 0.);
        let samples = samples.iter().map(|s| (s.time, s.duration));
        samples.collect::<Vec<_>>()
    };
    // The encoder needed a block before the first sound, and had to fill the last one.
    let filled = samples(&[(200, 1024)]);
    assert_eq!(filled[..2], [(-1024, 1024), (0, 1024)]);
    assert_eq!(filled.last(), Some(&(9216, 9600 - 9216)));
    // This one says 235 ms and means all that there is, which is a little more.
    assert_eq!(samples(&[(235, 1024)]).last(), Some(&(10240, 1024)));
    // Two blocks and a bit can prepare the decoder, too.
    assert_eq!(samples(&[(200, 2112)]).last(), Some(&(9152, 9600 - 9152)));
}

#[test]
fn negative_offsets_present_pictures_before_they_are_decoded() {
    let early = Sketch {
        edits: &[],
        offsets: &[0, 40, -40, 0, 40, -40],
        ..video()
    };
    let movie = open(&[early.build()]).unwrap();
    let times: Vec<_> = all(&movie, 0, 0.).iter().map(|s| s.time).collect();
    assert_eq!(times, [0, 80, 40, 120, 200, 160]);
    assert_eq!(all(&movie, 0, 0.13)[0].time, 120);
}

#[test]
fn describes_common_sound() {
    let read = |entry| {
        let movie = open(&[audio(entry).build()])?;
        let track = &movie.about().tracks[0];
        let shape = (track.codec, track.sample_rate, track.channels);
        Some((shape, track.config.clone()))
    };
    assert_eq!(
        read(aac(&[0x12, 0x10])),
        Some((("aac", 44_100, 2), vec![0x12, 0x10]))
    );
    // High efficiency, stated up front and then at the end.
    let explicit = read(aac(&[0x2b, 0x92, 0x08, 0])).unwrap();
    assert_eq!(explicit.0, ("aac", 44_100, 2));
    let hidden = read(aac(&[0x13, 0x90, 0x56, 0xe5, 0xa0])).unwrap();
    assert_eq!(hidden.0, ("aac", 44_100, 2));

    let opus = [
        0, 6, 1, 56, 0, 0, 0xbb, 0x80, 0, 0, 1, 4, 2, 0, 4, 1, 2, 3, 5,
    ];
    let (shape, config) = read(sound(b"Opus", 6, 48_000, &atom(b"dOps", &[&opus]))).unwrap();
    assert_eq!(shape, ("opus", 48_000, 6));
    let head = b"OpusHead\x01\x06\x38\x01\x80\xbb\0\0\0\0\x01\x04\x02\0\x04\x01\x02\x03\x05";
    assert_eq!(config, head);

    let mut info = [0; 34];
    info[10..14].copy_from_slice(&(48_000_u32 << 12 | 1 << 9 | 15 << 4).to_be_bytes());
    let flac = [&[0; 4][..], &[0x80, 0, 0, 34], &info].concat();
    let (shape, config) = read(sound(b"fLaC", 2, 0, &atom(b"dfLa", &[&flac]))).unwrap();
    assert_eq!((shape, config), (("flac", 48_000, 2), info.to_vec()));

    let ac3 = atom(b"dac3", &[&[0x10, 0x3d, 0xc0]]);
    assert_eq!(
        read(sound(b"ac-3", 2, 48_000, &ac3)).unwrap().0,
        ("ac3", 48_000, 6)
    );
    assert_eq!(read(sound(b"sowt", 2, 48_000, &[])), None);
}

#[test]
fn what_a_decoder_needs_comes_with_the_track() {
    let records = |track: Sketch<'_>| {
        let movie = open(&[track.build()])?;
        Some(movie.about().tracks[0].records.clone())
    };
    let plain = |name: &[u8; 4], body: &[u8]| Some(vec![(*name, body.to_vec())]);
    let mut cookie = [0; 28];
    cookie[13] = 2;
    cookie[24..].copy_from_slice(&48_000_u32.to_be_bytes());
    for (codec, name, body) in [
        (b"alac", b"alac", &cookie[..]),
        (b"ac-3", b"dac3", &[0x10, 0x3d, 0xc0]),
        (b"ec-3", b"dec3", &[0x18, 0, 0x20, 0x0f, 0]),
    ] {
        let entry = sound(codec, 2, 48_000, &atom(name, &[body]));
        assert_eq!(records(audio(entry)), plain(name, body));
        // QuickTime wraps it, and puts the layout of the speakers beside it.
        let mut wrapped = vec![0; 44];
        wrapped[8..10].copy_from_slice(&[0, 1]);
        wrapped[16..18].copy_from_slice(&[0, 2]);
        wrapped[24..26].copy_from_slice(&48_000_u16.to_be_bytes());
        let layout = atom(b"chan", &[&[7; 16]]);
        let entry = atom(
            codec,
            &[&wrapped, &layout, &atom(b"wave", &[&atom(name, &[body])])],
        );
        let expected = vec![(*b"chan", vec![7; 16]), (*name, body.to_vec())];
        assert_eq!(records(audio(entry)), Some(expected));
    }
    // More channels in a further substream, or two programs, are for another reader.
    for body in [[0x18, 0, 0x20, 0x0f, 2, 0x80], [0x18, 1, 0x20, 0x0f, 0, 0]] {
        let entry = sound(b"ec-3", 2, 48_000, &atom(b"dec3", &[&body]));
        assert_eq!(records(audio(entry)), None);
    }

    // Everything about a picture, however often it is there.
    let boxes = [
        atom(b"colr", &[b"nclx\0\x09\0\x10\0\x09\0"]),
        atom(b"mdcv", &[&[1; 24]]),
        atom(b"clli", &[&[2; 4]]),
        atom(b"pasp", &[&words(&[1, 1])]),
        atom(b"clap", &[&[0; 32]]),
    ];
    let with = |boxes: &[u8]| {
        let mut entry = avc(640, 480);
        entry.extend(boxes);
        let size = (entry.len() as u32).to_be_bytes();
        entry[..4].copy_from_slice(&size);
        Sketch { entry, ..video() }
    };
    let found = records(with(&boxes.concat())).unwrap();
    let names: Vec<_> = found.iter().map(|(name, _)| name).collect();
    assert_eq!(names, [b"colr", b"mdcv", b"clli", b"pasp", b"clap"]);
    assert_eq!(found[1].1, [1; 24]);
    let many = boxes[1].repeat(1000);
    assert!(records(with(&many)).unwrap().len() < 100);
    // The names of Dolby, and pictures with their configuration, are for another reader.
    for name in [b"avc3", b"dvh1", b"dvhe"] {
        let mut entry = avc(640, 480);
        entry[4..8].copy_from_slice(name);
        assert_eq!(records(Sketch { entry, ..video() }), None);
    }
}

#[test]
fn without_another_reader_the_rest_of_a_film_plays() {
    let captions = Sketch {
        id: 3,
        handler: b"sbtl",
        ..audio(sound(b"stpp", 0, 0, &[]))
    };
    let single = Sketch {
        durations: &[1; 12],
        ..audio(sound(b"sowt", 2, 48_000, &[]))
    };
    let tracks = [video().build(), single.build(), captions.build()];
    let open = |tracks: &[Vec<u8>], alone| {
        let host = Host {
            alone,
            ..Host::default()
        };
        Movie::open(header(tracks, &[]), 0, 10_000, host)
    };
    assert!(open(&tracks, false).is_none());
    let movie = open(&tracks, true).unwrap();
    let listed = movie.about().tracks.iter().map(|t| (t.kind, t.codec));
    assert_eq!(
        listed.collect::<Vec<_>>(),
        [
            (Kind::Video, "h264"),
            (Kind::Audio, "pcm"),
            (Kind::Text, "")
        ]
    );
    assert_eq!(movie.about().tracks[1].language, "eng");
    assert_eq!(all(&movie, 0, 0.).len(), 6);
    assert!((1..3).all(|track| movie.seek(track, 0.).is_none()));
    // The length is the one of the pictures.
    assert_eq!(movie.about().duration, 0.24);

    // Nothing is left to play, or nobody could play it.
    assert!(open(&tracks[1..], true).is_none());
    let picture = Sketch {
        entry: sound(b"apcn", 0, 0, &[]),
        ..video()
    };
    let heard = audio(aac(&[0x12, 0x10])).build();
    assert!(open(&[picture.build(), heard], true).is_none());
    let locked = audio(sound(b"enca", 2, 44_100, &[])).build();
    assert!(open(&[video().build(), locked], true).is_none());
}

#[test]
fn a_list_in_the_header_names_the_chapters() {
    let named = |name: &str, seconds: u64| {
        [
            &(seconds * 1_000_000).to_be_bytes()[..],
            &[name.len() as u8],
            name.as_bytes(),
        ]
        .concat()
    };
    let list = [&[0, 0, 0, 0, 2][..], &named("Ende", 1), &named("Anfang", 0)].concat();
    let udta = atom(b"udta", &[&atom(b"chpl", &[&list])]);
    let main = Sketch {
        chapters: 3,
        ..video()
    };
    let titles = Sketch {
        id: 3,
        handler: b"text",
        entry: atom(b"text", &[&[0; 20]]),
        edits: &[],
        offsets: &[],
        keys: None,
        ..video()
    };
    let tracks = [main.build(), titles.build()];
    let movie = Movie::open(header(&tracks, &udta), 0, 10_000, Host::default()).unwrap();
    let chapters: Vec<_> = movie
        .about()
        .chapters
        .iter()
        .map(|c| (&*c.title, c.start, c.end))
        .collect();
    assert_eq!(chapters, [("Anfang", 0., 0.1), ("Ende", 0.1, 0.24)]);
    // The titles are no subtitles, and only the list avoids reading them.
    assert_eq!(movie.about().tracks[1].kind, Kind::Other);
    assert!(open(&tracks).is_none());
    // A host without another reader plays the film without its chapters.
    let movie = Movie::open(header(&tracks, &[]), 0, 10_000, ALONE).unwrap();
    assert!(movie.about().chapters.is_empty());
    assert_eq!(movie.about().tracks[1].kind, Kind::Other);
    assert_eq!(all(&movie, 0, 0.).len(), 6);
}

#[test]
fn small_pictures_beside_the_film_do_not_keep_it_from_playing() {
    // Cameras and chapters put them into a track of their own.
    let small = |name| Sketch {
        id: 3,
        entry: sound(name, 0, 0, &[]),
        ..video()
    };
    let open = |tracks: &[Vec<u8>], alone| {
        let host = Host {
            alone,
            ..Host::default()
        };
        Movie::open(header(tracks, &[]), 0, 10_000, host)
    };
    let kinds = |tracks: &[Vec<u8>]| {
        let movie = open(tracks, true)?;
        assert_eq!(movie.about().duration, 0.24);
        let tracks = movie.about().tracks.iter();
        Some(tracks.map(|t| (t.kind, t.codec)).collect::<Vec<_>>())
    };
    let (film, other) = (video().build(), small(b"jpeg").build());
    assert!(open(&[film.clone(), other.clone()], false).is_none());
    let both = [(Kind::Video, "h264"), (Kind::Video, "mjpeg")];
    assert_eq!(kinds(&[film.clone(), other.clone()]), Some(both.into()));
    // The first picture track is the one that plays.
    let hidden = [(Kind::Other, ""), (Kind::Video, "h264")];
    assert_eq!(kinds(&[other.clone(), film.clone()]), Some(hidden.into()));
    assert_eq!(kinds(&[other]), None);
    assert_eq!(kinds(&[film, small(b"encv").build()]), None);
}

#[test]
fn reads_tags_and_cover_art_in_both_forms() {
    let item = |name: &[u8; 4], kind: u32, value: &[u8]| {
        atom(name, &[&atom(b"data", &[&words(&[kind, 0]), value])])
    };
    let list = [
        item(b"\xa9nam", 1, "Nächte".as_bytes()),
        item(b"trkn", 0, &[0, 0, 0, 3, 0, 12, 0, 0]),
        item(b"disk", 0, &[0, 0, 0, 1, 0, 0]),
        item(b"covr", 13, b"\xff\xd8\xff picture"),
        item(b"covr", 14, b"another"),
        item(b"\xa9xyz", 1, b"+52.5+13.4/"),
    ]
    .concat();
    let meta = atom(b"meta", &[&[0; 4], &atom(b"ilst", &[&list])]);
    let old = atom(b"\xa9ART", &[&[0, 3, 0x15, 0xc7], b"Ada"]);
    let udta = atom(b"udta", &[&meta, &old]);
    let header = header(&[video().build()], &udta);
    let movie = Movie::open(header.clone(), 500, 10_000, Host::default()).unwrap();
    let tags: Vec<_> = movie
        .about()
        .tags
        .text
        .iter()
        .map(|(k, v)| (*k, &**v))
        .collect();
    let expected = [
        ("title", "Nächte"),
        ("track", "3/12"),
        ("disc", "1"),
        ("artist", "Ada"),
    ];
    assert_eq!(tags, expected);
    let cover = movie.about().cover.unwrap();
    let from = cover.offset as usize - 500;
    assert_eq!(&header[from..][..cover.size], b"\xff\xd8\xff picture");
    assert_eq!(open(&[video().build()]).unwrap().about().cover, None);
}

#[test]
fn a_name_that_every_export_has_is_no_title() {
    let title = |name: &str| {
        // Apple's programs store the length in front.
        let name = [&[name.len() as u8], name.as_bytes()].concat();
        let hdlr = |name: &[u8]| atom(b"hdlr", &[&words(&[0, 0]), b"vide", &[0; 12], name]);
        let (old, new) = (hdlr(b"Main\0"), hdlr(&name));
        let mut track = video().build();
        let at = track.windows(old.len()).position(|w| w == old).unwrap();
        track.splice(at..at + old.len(), new.iter().copied());
        // The boxes around it are longer now.
        let more = (new.len() - old.len()) as u32;
        for around in [b"trak", b"mdia"] {
            let size = track.windows(4).position(|w| w == around).unwrap() - 4;
            let length = word(&track, size).unwrap() + more;
            track[size..size + 4].copy_from_slice(&length.to_be_bytes());
        }
        open(&[track]).unwrap().about().tracks[0].title.clone()
    };
    assert_eq!(title("Core Media Video"), "");
    assert_eq!(title("Core Media Audio"), "");
    assert_eq!(title("Core Media Lecture"), "Core Media Lecture");
}

#[test]
fn reads_the_tags_that_programs_of_apple_write() {
    let key = |space: &[u8; 4], name: &str| atom(space, &[name.as_bytes()]);
    let item = |number: u32, kind: u32, value: &str| {
        let data = atom(b"data", &[&words(&[kind, 0]), value.as_bytes()]);
        atom(&number.to_be_bytes(), &[&data])
    };
    let names = [
        "title",
        "artist",
        "album",
        "author",
        "creationdate",
        "copyright",
        "location.ISO6709",
    ];
    let mut keys = names.map(|name| key(b"mdta", &format!("com.apple.quicktime.{name}")));
    let title = item(1, 1, "My film");
    let list = [
        // None of these numbers has a name.
        item(0, 1, "zero"),
        item(9, 1, "nine"),
        item(u32::MAX, 1, "all"),
        // This is no text.
        item(1, 21, "1"),
        title.clone(),
        item(2, 1, "Ada"),
        item(3, 1, "Reels"),
        item(4, 1, "Joan"),
        item(5, 1, "2026-12-27T12:00:00+0100"),
        item(6, 1, "Mine"),
        item(7, 1, "+52.5+13.4/"),
    ]
    .concat();
    let hdlr = atom(b"hdlr", &[&[0; 25]]);
    let meta = |keys: &[u8], list: &[u8], version: &[u8]| {
        let keys = atom(b"keys", &[&words(&[0, 7]), keys]);
        atom(b"meta", &[version, &hdlr, &keys, &atom(b"ilst", &[list])])
    };
    let tags = |boxes: &[u8]| {
        let header = header(&[video().build()], boxes);
        let movie = Movie::open(header, 500, 10_000, Host::default()).unwrap();
        movie.about().tags.text.clone()
    };
    let expected = [
        ("title", "My film"),
        ("artist", "Ada"),
        ("album", "Reels"),
        ("author", "Joan"),
        ("date", "2026-12-27T12:00:00+0100"),
        ("copyright", "Mine"),
    ]
    .map(|(name, value)| (name, value.to_owned()));
    // Apple's programs put it beside the tracks, and FFmpeg into `udta`.
    let apple = meta(&keys.concat(), &list, &[]);
    assert_eq!(tags(&apple), expected);
    let ffmpeg = atom(b"udta", &[&meta(&keys.concat(), &list, &[0; 4])]);
    assert_eq!(tags(&ffmpeg), expected);
    // The short names count first, wherever they are.
    let old = atom(
        b"udta",
        &[&atom(b"\xa9nam", &[&[0, 3, 0x15, 0xc7], b"Old"])],
    );
    let both = tags(&[apple, old].concat());
    assert_eq!(both[0], ("title", "Old".to_owned()));
    assert_eq!(both[1..], expected[1..]);
    // Another kind of name.
    keys[0] = key(b"udta", "com.apple.quicktime.title");
    assert_eq!(tags(&meta(&keys.concat(), &title, &[])), []);
}

#[test]
fn tables_that_disagree_decline_the_file() {
    let broken = |change: &dyn Fn(&mut Sketch)| {
        let mut track = video();
        change(&mut track);
        open(&[track.build()]).is_none()
    };
    assert!(!broken(&|_| {}));
    assert!(broken(&|t| t.chunks = &[2, 2]));
    assert!(broken(&|t| t.chunks = &[2, 2, 3]));
    assert!(broken(&|t| t.chunks = &[2, 0, 4]));
    assert!(broken(&|t| t.offsets = &[80, 120]));
    assert!(broken(&|t| t.offsets = &[i32::MAX; 6]));
    assert!(broken(&|t| t.keys = Some(&[])));
    assert!(broken(&|t| t.at = 20_000));
    assert!(broken(&|t| t.entry = avc(0, 480)));

    // Billions of one-byte samples in a header of a few hundred bytes.
    let mut track = video().build();
    let find = |data: &[u8], name: &[u8; 4]| data.windows(4).position(|w| w == name).unwrap();
    let sizes = find(&track, b"stsz") + 8;
    track[sizes..sizes + 8].copy_from_slice(&words(&[1, u32::MAX]));
    assert!(open(&[track]).is_none());
}

#[test]
fn damaged_headers_never_panic_or_run_away() {
    let good = header(
        &[video().build(), audio(aac(&[0x12, 0x10])).build()],
        &atom(b"udta", &[&atom(b"chpl", &[&[0, 0, 0, 0, 0]])]),
    );
    let exercise = |data: Vec<u8>| {
        let Some(movie) = Movie::open(data, 0, 10_000, ALONE) else {
            return;
        };
        assert!(movie.end().is_none_or(|end| end <= 10_000));
        for i in 0..movie.about().tracks.len() {
            for seconds in [0., 0.15, 1e300, f64::NAN] {
                if movie.seek(i, seconds).is_some() {
                    assert!(all(&movie, i, seconds).len() <= 1 << 22);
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
fn a_film_from_a_phone_on_its_side_says_how_to_turn_it() {
    let turned = |numbers| open(&[turned(video().build(), numbers)]);
    for (numbers, rotation, turns) in [
        ([1, 0, 0, 1], 0, 0),
        ([0, 1, -1, 0], -90, 1),
        ([-1, 0, 0, -1], -180, 2),
        ([0, -1, 1, 0], 90, 3),
    ] {
        let movie = turned(numbers).unwrap();
        let track = &movie.about().tracks[0];
        assert_eq!((track.rotation, track.mirrored), (rotation, false));
        assert_eq!(track.orientation().turns, turns);
        // The file still states the size of what the decoder makes.
        assert_eq!((track.width, track.height), (640, 480));
    }
    // Other players pass over a scale.
    assert_eq!(
        turned([0, 2, -2, 0]).unwrap().about().tracks[0].rotation,
        -90
    );
    // A reader that cannot flip pictures leaves these to another one. Nobody shows the
    // last one as it is meant.
    for numbers in [[-1, 0, 0, 1], [0, 1, 1, 0], [1, 1, -1, 1]] {
        assert!(turned(numbers).is_none(), "{numbers:?}");
    }
}

#[test]
fn a_track_can_have_several_roles() {
    let role = |name: &[u8]| {
        atom(
            b"kind",
            &[&[0; 4], b"urn:mpeg:dash:role:2011\0", name, &[0]],
        )
    };
    let plain = audio(aac(&[0x12, 0x10])).build();
    let roles = atom(b"udta", &[&role(b"caption"), &role(b"commentary")]);
    let marked = atom(b"trak", &[&plain[8..], &roles]);
    for (trak, expected) in [(plain, false), (marked, true)] {
        let file = open(&[trak]).unwrap();
        let track = &file.about().tracks[0];
        assert_eq!(track.hearing_impaired, expected);
        assert_eq!(track.commentary, expected);
        assert!(!track.description && !track.forced);
    }
}
