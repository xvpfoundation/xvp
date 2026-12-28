use super::*;
use crate::file::{self, File, Track};

/// An element. The longer kind of size has four bytes after its marker.
fn element(id: u32, body: &[u8]) -> Vec<u8> {
    let mut all = name(id);
    if body.len() < 127 {
        all.push(0x80 | body.len() as u8);
    } else {
        all.push(0x08);
        all.extend((body.len() as u32).to_be_bytes());
    }
    all.extend(body);
    all
}

fn name(id: u32) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    bytes[(id.leading_zeros() / 8) as usize..].to_vec()
}

fn endless(id: u32, body: &[u8]) -> Vec<u8> {
    [
        &name(id)[..],
        &[0x01, 255, 255, 255, 255, 255, 255, 255],
        body,
    ]
    .concat()
}

fn number(id: u32, value: u64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

fn real(id: u32, value: f64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

fn header() -> Vec<u8> {
    element(id::EBML, &element(id::DOC_TYPE, b"matroska"))
}

fn info(duration: Option<f64>) -> Vec<u8> {
    let length = duration.map(|time| real(id::DURATION, time));
    element(
        id::INFO,
        &[
            number(id::TIMESTAMP_SCALE, 1_000_000),
            length.unwrap_or_default(),
        ]
        .concat(),
    )
}

/// VP8 at 25 pictures a second, or without saying so.
fn video(rest: &[u8]) -> Vec<u8> {
    let shape = [number(id::PIXEL_WIDTH, 640), number(id::PIXEL_HEIGHT, 360)].concat();
    element(
        id::TRACK_ENTRY,
        &[
            number(id::TRACK_NUMBER, 1),
            number(id::TRACK_TYPE, 1),
            element(id::CODEC_ID, b"V_VP8"),
            element(id::VIDEO, &shape),
            rest.to_vec(),
        ]
        .concat(),
    )
}

fn audio(codec: &[u8], rest: &[u8]) -> Vec<u8> {
    let shape = [
        real(id::SAMPLING_FREQUENCY, 48_000.),
        number(id::CHANNELS, 2),
    ]
    .concat();
    element(
        id::TRACK_ENTRY,
        &[
            number(id::TRACK_NUMBER, 2),
            number(id::TRACK_TYPE, 2),
            element(id::CODEC_ID, codec),
            element(id::AUDIO, &shape),
            rest.to_vec(),
        ]
        .concat(),
    )
}

fn caption(codec: &[u8]) -> Vec<u8> {
    element(
        id::TRACK_ENTRY,
        &[
            number(id::TRACK_NUMBER, 3),
            number(id::TRACK_TYPE, 17),
            element(id::CODEC_ID, codec),
        ]
        .concat(),
    )
}

fn block(track: u8, time: i16, flags: u8, data: &[u8]) -> Vec<u8> {
    let [high, low] = time.to_be_bytes();
    [&[0x80 | track, high, low, flags], data].concat()
}

fn simple(track: u8, time: i16, key: bool, data: &[u8]) -> Vec<u8> {
    let flags = if key { 0x80 } else { 0 };
    element(id::SIMPLE_BLOCK, &block(track, time, flags, data))
}

fn cluster(time: u64, blocks: &[u8]) -> Vec<u8> {
    element(
        id::CLUSTER,
        &[&number(id::TIMESTAMP, time)[..], blocks].concat(),
    )
}

/// A film of so many seconds: a cluster for each, with a key picture in every other
/// one, sound every 20 ms and a caption that starts with every fifth second.
fn film(seconds: u64, picture: usize) -> (Vec<Vec<u8>>, Vec<u8>) {
    let tracks = [
        video(&number(id::DEFAULT_DURATION, 40_000_000)),
        audio(b"A_AC3", &number(id::DEFAULT_DURATION, 32_000_000)),
        caption(b"S_TEXT/UTF8"),
    ];
    let clusters = (0..seconds).map(|second| {
        let mut blocks = Vec::new();
        if second.is_multiple_of(5) {
            let text = element(id::BLOCK, &block(3, 0, 0, b"text"));
            let lasting = number(id::BLOCK_DURATION, 3000);
            blocks.extend(element(id::BLOCK_GROUP, &[text, lasting].concat()));
        }
        for i in 0..25 {
            let key = i == 0 && second.is_multiple_of(2);
            blocks.extend(simple(1, i * 40, key, &vec![0xaa; picture]));
            blocks.extend(simple(2, i * 40, true, &[1; 60]));
        }
        cluster(second * 1000, &blocks)
    });
    (clusters.collect(), element(id::TRACKS, &tracks.concat()))
}

enum Index {
    None,
    True,
    /// It points beside the clusters.
    False,
}

fn assemble(seconds: u64, picture: usize, index: Index) -> Vec<u8> {
    let (clusters, tracks) = film(seconds, picture);
    let info = info(Some(seconds as f64 * 1000.));
    // The table of contents has the same length whatever it says.
    let contents = |at: u64| {
        let seek = [
            element(id::SEEK_ID, &name(id::CUES)),
            number(id::SEEK_POSITION, at),
        ];
        element(id::SEEK_HEAD, &element(id::SEEK, &seek.concat()))
    };
    let front = contents(0).len() + info.len() + tracks.len();
    let mut at = front as u64;
    let mut points = Vec::new();
    for (second, cluster) in clusters.iter().enumerate() {
        if second.is_multiple_of(2) {
            let wrong = u64::from(matches!(index, Index::False)) * 7;
            let place = [
                number(id::CUE_TRACK, 1),
                number(id::CUE_CLUSTER_POSITION, at + wrong),
            ];
            let time = number(id::CUE_TIME, second as u64 * 1000);
            let place = element(id::CUE_TRACK_POSITIONS, &place.concat());
            points.extend(element(id::CUE_POINT, &[time, place].concat()));
        }
        at += cluster.len() as u64;
    }
    let cues = match index {
        Index::None => Vec::new(),
        _ => element(id::CUES, &points),
    };
    let body = [contents(at), info, tracks, clusters.concat(), cues].concat();
    [header(), element(id::SEGMENT, &body)].concat()
}

/// The samples of a track from a second on, and how much was read to find the first.
fn read(file: &File, bytes: &[u8], index: usize, seconds: f64) -> (Vec<Sample>, usize) {
    let mut cursor = file.seek(index, seconds).unwrap();
    let mut read = 0;
    let first = loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => {
                read += count;
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(sample) => break sample,
        }
    };
    let all = file::samples(file, bytes, index, seconds);
    assert_eq!(first, all.first().copied());
    (all, read)
}

const MS: i64 = 1_000_000;

#[test]
fn describes_a_film() {
    let bytes = assemble(12, 500, Index::True);
    let file = file::open(&bytes).unwrap();
    let about = file.about();
    assert_eq!((about.duration, about.origin), (12., 0.));
    let [video, audio, text] = &about.tracks[..] else {
        panic!("{:?}", about.tracks);
    };
    assert_eq!((video.codec, video.width, video.height), ("vp8", 640, 360));
    assert_eq!(
        (video.rate, video.grain, video.scale),
        (25., 1_000_000, 1_000_000_000)
    );
    assert_eq!(
        (audio.codec, audio.sample_rate, audio.channels),
        ("ac3", 48_000, 2)
    );
    assert_eq!((text.codec, &*text.language), ("subrip", "eng"));
}

#[test]
fn a_newer_language_tag_replaces_the_older_code() {
    let old = element(id::LANGUAGE, b"por");
    let new = element(id::LANGUAGE_TAG, b"pt-BR");
    let none = element(id::LANGUAGE_TAG, b"und");
    for (rest, language) in [
        (vec![], "eng"),
        (old.clone(), "por"),
        ([&old[..], &new].concat(), "pt-BR"),
        ([new, old.clone()].concat(), "pt-BR"),
        ([old, none].concat(), ""),
    ] {
        let entry = audio(b"A_AC3", &rest);
        let (_, body) = ebml::Elements(&entry).next().unwrap();
        let (_, track) = track::read(body, 1_000_000, file::ALONE).unwrap().unwrap();
        assert_eq!(track.language, language);
    }
}

#[test]
fn a_seek_begins_with_the_right_sample_with_and_without_an_index() {
    for (size, seconds) in [(500, 40), (30_000, 40)] {
        for index in [Index::True, Index::None, Index::False] {
            let bytes = assemble(seconds, size, index);
            let file = file::open(&bytes).unwrap();
            for target in [0., 0.5, 1.9, 1.999_999, 2., 2.04, 17.3, 38., 39.99] {
                let (pictures, _) = read(&file, &bytes, 0, target);
                let key = (target / 2.).floor() as i64 * 2000 * MS;
                assert_eq!((pictures[0].time, pictures[0].key), (key, true), "{target}");
                let rest = seconds as usize * 25 - (key / (40 * MS)) as usize;
                assert_eq!(pictures.len(), rest);
                assert!(pictures.iter().all(|sample| sample.size as usize == size));
                assert_eq!(bytes[pictures[3].offset as usize], 0xaa);

                let (sound, _) = read(&file, &bytes, 1, target);
                let lead = (target * 1000.) as i64 * MS - sound[0].time;
                let early = (100 * MS..=140 * MS).contains(&lead);
                assert!(early || sound[0].time == 0, "{lead}");

                let (texts, _) = read(&file, &bytes, 2, target);
                // One that began before and still shows, or the next one.
                let shown = (target / 5.).floor() * 5.;
                let shown = if target < shown + 3. {
                    shown
                } else {
                    shown + 5.
                };
                let first = texts.first().map(|text| (text.time, text.duration));
                let expected = (shown < seconds as f64)
                    .then_some((shown as i64 * 1000 * MS, 3000 * MS as u64));
                assert_eq!(first, expected, "{target}");
            }
            assert_eq!(read(&file, &bytes, 0, -5.).0[0].time, 0);
            assert_eq!(read(&file, &bytes, 0, f64::NAN).0[0].time, 0);
            // Behind the end the last pictures remain.
            assert_eq!(read(&file, &bytes, 0, 1e300).0[0].time, 38_000 * MS);
        }
    }
}

#[test]
fn a_host_can_do_without_captions_that_began_long_ago() {
    let bytes = assemble(40, 500, Index::True);
    let file = file::open(&bytes).unwrap();
    // One began at 15 seconds and lasts for three.
    for (lead, first) in [
        (10., 15),
        (f64::MAX, 15),
        (2., 15),
        (0.5, 20),
        (0., 20),
        (-1., 20),
        (f64::NAN, 20),
    ] {
        let mut cursor = file.seek(2, 17.5).unwrap();
        cursor.lead(lead);
        let sample = loop {
            match file.next(&mut cursor) {
                Step::Read { offset, count } => cursor.provide(&bytes[offset as usize..][..count]),
                Step::Done(sample) => break sample.unwrap(),
            }
        };
        assert_eq!(sample.time, first * 1000 * MS, "{lead}");
    }
}

#[test]
fn a_seek_reads_little() {
    let bytes = assemble(600, 8000, Index::None);
    let file = file::open(&bytes).unwrap();
    let (_, read) = read(&file, &bytes, 0, 433.);
    assert!(read < 3_000_000, "{read} of {}", bytes.len());
}

#[test]
fn every_kind_of_lace_gives_the_same_frames() {
    let sizes = [300_usize, 40, 255, 700];
    let data: Vec<u8> = (0..4_u8).flat_map(|i| vec![i; sizes[i as usize]]).collect();
    let xiph = [&[3][..], &[255, 45], &[40], &[255, 0], &data].concat();
    // The second size is 260 less than the first, and the third 215 more.
    let step = |by: i32| ((by + 8191) as u16 | 0x4000).to_be_bytes();
    let ebml = [&[3][..], &[0x41, 0x2c], &step(-260), &step(215), &data].concat();
    for (flags, lace) in [(0x02, xiph), (0x06, ebml)] {
        let blocks = element(id::SIMPLE_BLOCK, &block(2, 5, flags, &lace));
        let body = [
            info(Some(1000.)),
            element(id::TRACKS, &audio(b"A_AC3", &[])),
            cluster(100, &blocks),
        ];
        let bytes = [header(), element(id::SEGMENT, &body.concat())].concat();
        let file = file::open(&bytes).unwrap();
        let (frames, _) = read(&file, &bytes, 0, 0.);
        let found: Vec<_> = frames.iter().map(|frame| frame.size as usize).collect();
        assert_eq!(found, sizes, "{flags}");
        for (i, frame) in frames.iter().enumerate() {
            let data = &bytes[frame.offset as usize..][..frame.size as usize];
            assert!(data.iter().all(|&byte| byte as usize == i));
            // A frame of this codec lasts 32 ms.
            assert_eq!(frame.time, 105 * MS + i as i64 * 32 * MS);
        }
    }
    // Four of the same size, and one byte too many for that.
    let lace = |extra: usize| {
        let data = [&[3][..], &vec![9; 400 + extra]].concat();
        element(id::SIMPLE_BLOCK, &block(2, 0, 0x04, &data))
    };
    let body = [
        info(Some(1000.)),
        element(id::TRACKS, &audio(b"A_AC3", &[])),
        cluster(
            0,
            &[lace(0), lace(1), simple(2, 128, true, &[8; 50])].concat(),
        ),
    ];
    let bytes = [header(), element(id::SEGMENT, &body.concat())].concat();
    let file = file::open(&bytes).unwrap();
    let sizes: Vec<_> = read(&file, &bytes, 0, 0.)
        .0
        .iter()
        .map(|frame| frame.size)
        .collect();
    assert_eq!(sizes, [100, 100, 100, 100, 50]);
}

#[test]
fn a_recording_without_sizes_length_and_index_plays() {
    let clusters: Vec<_> = (0..30_u64)
        .map(|second| {
            let blocks: Vec<_> = (0..30)
                .flat_map(|i| simple(1, i * 33, i == 0, &[5; 900]))
                .collect();
            endless(
                id::CLUSTER,
                &[&number(id::TIMESTAMP, second * 1000)[..], &blocks].concat(),
            )
        })
        .collect();
    let body = [
        info(None),
        element(id::TRACKS, &video(&[])),
        clusters.concat(),
    ]
    .concat();
    let bytes = [header(), endless(id::SEGMENT, &body)].concat();
    let file = file::open(&bytes).unwrap();
    assert_eq!(file.about().duration, 29.957);
    assert!((file.about().tracks[0].rate - 30.).abs() < 1.);
    let (pictures, _) = read(&file, &bytes, 0, 12.5);
    assert_eq!((pictures[0].time, pictures.len()), (12_000 * MS, 18 * 30));
}

#[test]
fn the_length_of_a_recording_is_at_its_end() {
    // Clusters of 40 KB and of 3 MB, so that the last 1 MiB has many of them or none.
    for (seconds, size) in [(400, 1_000), (12, 75_000)] {
        let (mut clusters, tracks) = film(seconds, size);
        // The name of a cluster in a picture is none.
        let last = clusters.last_mut().unwrap();
        let place = last.len() - 200;
        last[place..place + 4].copy_from_slice(&name(id::CLUSTER));
        let body = [info(None), tracks, clusters.concat()].concat();
        let bytes = [header(), element(id::SEGMENT, &body)].concat();
        let mut opening = file::Opening::new(bytes.len() as u64);
        let mut step = opening.start();
        let mut reads = Vec::new();
        let file = loop {
            match step {
                Step::Read { offset, count } => {
                    reads.push(offset);
                    step = opening.provide(&bytes[offset as usize..][..count]);
                }
                Step::Done(file) => break file.unwrap(),
            }
        };
        assert_eq!(file.about().duration, seconds as f64);
        let far = |offset: &&u64| (300_000..bytes.len() as u64 - (6 << 20)).contains(*offset);
        assert_eq!(reads.iter().find(far), None);
    }
}

#[test]
fn slides_tell_their_rate_without_a_long_look() {
    let slide = |number: u64| cluster(number * 4000, &simple(1, 0, true, &[5; 100_000]));
    let slides: Vec<_> = (0..40).flat_map(slide).collect();
    let tracks = element(id::TRACKS, &video(&[]));
    let body = [info(Some(160_000.)), tracks, slides].concat();
    let bytes = [header(), element(id::SEGMENT, &body)].concat();
    let mut opening = file::Opening::new(bytes.len() as u64);
    let mut step = opening.start();
    let mut furthest = 0;
    let file = loop {
        match step {
            Step::Read { offset, count } => {
                furthest = furthest.max(offset);
                step = opening.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(file) => break file.unwrap(),
        }
    };
    assert!((file.about().tracks[0].rate - 0.25).abs() < 0.01);
    assert!(furthest < 300_000, "{furthest}");
}

#[test]
fn damage_costs_one_cluster() {
    let bytes = assemble(20, 700, Index::True);
    let whole = file::open(&bytes).unwrap();
    let all = read(&whole, &bytes, 0, 0.).0;
    let hit = all[25 * 7 + 10].offset as usize - 6;
    for noise in [
        &[0; 40][..],
        &[0xff; 40],
        b"\x1f\x43\xb6\x75\x1f\x43\xb6\x75\x1f\x43",
    ] {
        let mut bytes = bytes.clone();
        bytes[hit..hit + noise.len()].copy_from_slice(noise);
        let file = file::open(&bytes).unwrap();
        let left = read(&file, &bytes, 0, 0.).0;
        assert!(
            (all.len() - 25..all.len()).contains(&left.len()),
            "{}",
            left.len()
        );
        assert_eq!(left.last(), all.last());
        assert_eq!(read(&file, &bytes, 0, 11.).0[0].time, 10_000 * MS);
    }
}

#[test]
fn a_file_that_ends_too_early_plays_until_there() {
    let bytes = assemble(20, 700, Index::True);
    let bytes = &bytes[..bytes.len() / 2];
    let file = file::open(bytes).unwrap();
    let pictures = read(&file, bytes, 0, 0.).0;
    assert!((230..260).contains(&pictures.len()), "{}", pictures.len());
}

#[test]
fn groups_tell_the_length_and_what_depends_on_others() {
    let group = |time, refers: bool, duration: Option<u64>| {
        let refers = refers.then(|| number(id::REFERENCE_BLOCK, 40));
        let duration = duration.map(|time| number(id::BLOCK_DURATION, time));
        let block = element(id::BLOCK, &block(1, time, 0, &[3; 20]));
        let parts = [
            block,
            refers.unwrap_or_default(),
            duration.unwrap_or_default(),
        ];
        element(id::BLOCK_GROUP, &parts.concat())
    };
    let blocks = [
        group(0, false, None),
        group(40, true, Some(60)),
        group(100, false, Some(9)),
    ];
    let body = [
        info(Some(200.)),
        element(
            id::TRACKS,
            &video(&number(id::DEFAULT_DURATION, 40_000_000)),
        ),
        cluster(1000, &blocks.concat()),
    ];
    let bytes = [header(), element(id::SEGMENT, &body.concat())].concat();
    let file = file::open(&bytes).unwrap();
    assert_eq!(file.about().origin, 1.);
    let found: Vec<_> = read(&file, &bytes, 0, 1.).0;
    let found: Vec<_> = found
        .iter()
        .map(|s| (s.time / MS, s.duration / MS as u64, s.key))
        .collect();
    assert_eq!(
        found,
        [(1000, 40, true), (1040, 60, false), (1100, 9, true)]
    );
}

/// The reader and what it makes of a file with one track.
fn alone(track: u8, entry: &[u8]) -> Option<(File, Vec<u8>)> {
    with(track, entry, &[7; 30])
}

/// The same with this frame twice.
fn with(track: u8, entry: &[u8], frame: &[u8]) -> Option<(File, Vec<u8>)> {
    let bytes = film_of(track, entry, frame);
    file::open(&bytes).map(|file| (file, bytes))
}

fn film_of(track: u8, entry: &[u8], frame: &[u8]) -> Vec<u8> {
    let blocks = [0, 500].map(|time| simple(track, time, true, frame));
    let body = [
        info(Some(1000.)),
        element(id::TRACKS, entry),
        cluster(0, &blocks.concat()),
    ];
    [header(), element(id::SEGMENT, &body.concat())].concat()
}

#[test]
fn old_names_of_aac_tell_how_to_decode_it() {
    let read = |codec: &[u8]| {
        let (file, bytes) = alone(2, &audio(codec, &[]))?;
        let track = &file.about().tracks[0];
        assert_eq!((track.codec, track.channels), ("aac", 2));
        let last = file::samples(&file, &bytes, 0, 0.).pop().unwrap();
        Some((track.profile, track.sample_rate, last.duration / 1000))
    };
    // A frame has 1024 samples.
    assert_eq!(read(b"A_AAC/MPEG2/LC"), Some((1, 48_000, 21_333)));
    assert_eq!(read(b"A_AAC/MPEG4/MAIN"), Some((0, 48_000, 21_333)));
    // The upper band doubles the rate and the samples of a frame, which lasts as long.
    assert_eq!(read(b"A_AAC/MPEG4/LC/SBR"), Some((1, 96_000, 21_333)));
    assert_eq!(read(b"A_AAC/MPEG4/OTHER"), None);
}

#[test]
fn layouts_of_aac_that_only_newer_decoders_know_are_for_a_device() {
    for (config, channels) in [
        (&[0x11, 0xe0][..], 8),
        (&[0x11, 0x80, 4, 0xcc, 5, 0, 1, 8, 0xc8, 0, 0], 8),
    ] {
        let private = element(id::CODEC_PRIVATE, config);
        let entry = audio(b"A_AAC", &private);
        assert!(alone(2, &entry).is_none(), "a browser may not know it");
        let bytes = film_of(2, &entry, &[7; 30]);
        let file = file::open_equipped(&bytes).unwrap();
        let track = &file.about().tracks[0];
        let shape = (track.channels, track.sample_rate, track.profile);
        assert_eq!(shape, (channels, 48_000, 1));
    }
}

/// What the reader says about a track whose pictures have something special.
fn pictures<T>(more: Vec<u8>, tell: impl Fn(&Track) -> T) -> Option<T> {
    let shape = [
        number(id::PIXEL_WIDTH, 640),
        number(id::PIXEL_HEIGHT, 360),
        more,
    ];
    let entry = [
        number(id::TRACK_NUMBER, 1),
        number(id::TRACK_TYPE, 1),
        element(id::CODEC_ID, b"V_VP8"),
        element(id::VIDEO, &shape.concat()),
    ];
    let (file, _) = alone(1, &element(id::TRACK_ENTRY, &entry.concat()))?;
    Some(tell(&file.about().tracks[0]))
}

#[test]
fn a_full_range_counts_even_if_no_color_has_a_name() {
    let color = |parts: &[Vec<u8>]| {
        let colour = element(id::COLOUR, &parts.concat());
        pictures(colour, |track| track.color).unwrap()
    };
    assert_eq!(color(&[number(id::RANGE, 2)]), Some([2, 2, 2, 1]));
    assert_eq!(color(&[number(id::RANGE, 1)]), None);
    let matrix = number(id::MATRIX_COEFFICIENTS, 6);
    assert_eq!(color(&[matrix]), Some([2, 2, 6, 0]));
}

/// The description of a VP9 track, whose frames begin with these bits.
fn vp9(colour: &[Vec<u8>], private: &[u8], frame: &str) -> Vec<u8> {
    let frame: String = frame.split(' ').collect();
    let frame = u64::from_str_radix(&format!("{frame:0<64}"), 2).unwrap();
    let shape = [
        number(id::PIXEL_WIDTH, 640),
        number(id::PIXEL_HEIGHT, 360),
        element(id::COLOUR, &colour.concat()),
    ];
    let entry = [
        number(id::TRACK_NUMBER, 1),
        number(id::TRACK_TYPE, 1),
        element(id::CODEC_ID, b"V_VP9"),
        element(id::CODEC_PRIVATE, private),
        element(id::VIDEO, &shape.concat()),
    ];
    let entry = element(id::TRACK_ENTRY, &entry.concat());
    let (file, _) = with(1, &entry, &frame.to_be_bytes()).unwrap();
    let track = &file.about().tracks[0];
    let [(name, record)] = &*track.records else {
        panic!("{:?}", track.records);
    };
    assert_eq!((name, &record[..4]), (b"vpcC", &[1, 0, 0, 0][..]));
    assert_eq!(i32::from(record[4]), track.profile.min(3));
    assert!(track.config.is_empty());
    record[4..].to_vec()
}

#[test]
fn vp9_is_described_as_in_mp4() {
    // A mark, the profile with its lower bit first, a key picture, and a name.
    let sync = "0100 1001 1000 0011 0100 0010";
    let read = |head: &str, colors: &str| vp9(&[], &[], &format!("{head} {sync} {colors}"));
    // Two pictures a second need no more than this size does.
    assert_eq!(read("10 00 0 0 1 0", "001 0"), [0, 21, 0x82, 2, 2, 2, 0, 0]);
    // Colors for every pixel, for half of them, and red, green and blue.
    assert_eq!(read("10 10 0 0 1 0", "001 0 0 0 0")[2], 0x86);
    assert_eq!(read("10 10 0 0 1 0", "001 0 1 0 0")[2], 0x84);
    assert_eq!(read("10 10 0 0 1 0", "111 1 1 0 0")[2], 0x86);
    // Ten and twelve bits. The highest profile has another bit in front.
    assert_eq!(read("10 01 0 0 1 0", "0 101 0")[..3], [2, 21, 0xa2]);
    assert_eq!(read("10 01 0 0 1 0", "1 101 0")[..3], [2, 21, 0xc2]);
    assert_eq!(read("10 11 0 0 0 1 0", "1 101 0 1 0 0")[..3], [3, 21, 0xc4]);
    // A picture that is no key, and one without the name, say nothing about colors.
    assert_eq!(read("10 01 0 1 1 0", "1 101 0")[..3], [2, 21, 0xa2]);
    assert_eq!(vp9(&[], &[], "10 01 0 0 1 0")[..3], [2, 21, 0xa2]);
    assert_eq!(vp9(&[], &[], "")[..3], [0, 21, 0x82]);
}

#[test]
fn vp9_is_described_by_the_file_before_its_first_frame() {
    // Its features: a profile, a level, a depth and how coarse colors are.
    let features = [1, 1, 2, 2, 1, 31, 3, 1, 12, 4, 1, 0];
    assert_eq!(vp9(&[], &features, "")[..3], [2, 31, 0xc0]);
    // The same from the description of colors, which has their names as well.
    let part = |list: &[(u32, u64)]| {
        let parts: Vec<_> = list.iter().map(|&(id, value)| number(id, value)).collect();
        vp9(&parts, &[1, 1, 2], "")
    };
    let names = [
        (id::PRIMARIES, 9),
        (id::TRANSFER_CHARACTERISTICS, 16),
        (id::MATRIX_COEFFICIENTS, 9),
        (id::RANGE, 2),
        (id::BITS_PER_CHANNEL, 12),
    ];
    assert_eq!(part(&names), [2, 21, 0xc3, 9, 16, 9, 0, 0]);
    let coarse = |across, down| {
        let horizontal = (id::CHROMA_SUBSAMPLING_HORZ, across);
        [horizontal, (id::CHROMA_SUBSAMPLING_VERT, down)]
    };
    let between = [(id::CHROMA_SITING_HORZ, 1), (id::CHROMA_SITING_VERT, 2)];
    assert_eq!(part(&coarse(1, 1))[2], 0xa2);
    assert_eq!(part(&[coarse(1, 1), between].concat())[2], 0xa0);
    // The place is enough, because this profile has no finer colors.
    assert_eq!(part(&between)[2], 0xa0);
    assert_eq!(part(&coarse(1, 0))[2], 0xa4);
    assert_eq!(part(&coarse(0, 0))[2], 0xa6);
    // Numbers that mean nothing.
    assert_eq!(part(&[(id::BITS_PER_CHANNEL, 266)])[2], 0xa2);
    assert_eq!(vp9(&[], &[1, 1, 200, 3, 1, 9, 4, 1, 77], "")[2], 0xa6);
}

#[test]
fn a_level_of_vp9_allows_the_size_and_the_rate() {
    let level = |width, height, rate| {
        let mut track = Track::new(Kind::Video, 1);
        (track.width, track.height, track.rate) = (width, height, rate);
        track.record(*b"vpcC", &[0; 12]);
        track::level_vp9(&mut track);
        track.records[0].1[5]
    };
    assert_eq!(level(256, 144, 15.), 10);
    assert_eq!(level(1920, 1080, 30.), 40);
    assert_eq!(level(1920, 1080, 60.), 41);
    assert_eq!(level(3840, 2160, 60.), 51);
    assert_eq!(level(u32::MAX, u32::MAX, f64::MAX), 62);
}

#[test]
fn light_and_dolby_vision_are_described_as_in_mp4() {
    // Screens in the colors of P3, from 0.005 to 1000 candelas.
    let screen = |places: [f64; 8], lights: [f64; 2]| {
        let names = id::CHROMATICITIES.into_iter().chain(id::LUMINANCES);
        let values = places.into_iter().chain(lights);
        let parts: Vec<_> = names
            .zip(values)
            .map(|(id, value)| real(id, value))
            .collect();
        element(id::MASTERING_METADATA, &parts.concat())
    };
    let records = |parts: &[Vec<u8>]| {
        let colour = element(id::COLOUR, &parts.concat());
        pictures(colour, |track| track.records.clone()).unwrap()
    };
    let green_first = [0.265, 0.69, 0.15, 0.06, 0.68, 0.32, 0.3127, 0.329];
    let light = [number(id::MAX_CLL, 1000), number(id::MAX_FALL, 400)].concat();
    let found = records(&[screen(green_first, [1000., 0.005]), light]);
    let names: Vec<_> = found.iter().map(|(name, _)| name).collect();
    assert_eq!(names, [b"mdcv", b"clli"]);
    let [display, light] = [&found[0].1, &found[1].1];
    let numbers: Vec<_> = display[..16]
        .chunks(2)
        .map(|two| u16::from_be_bytes([two[0], two[1]]))
        .collect();
    let expected = [13250, 34500, 7500, 3000, 34000, 16000, 15635, 16450];
    assert_eq!(numbers, expected);
    assert_eq!(display[16..], [0, 0x98, 0x96, 0x80, 0, 0, 0, 50]);
    assert_eq!(light[..], [3, 0xe8, 1, 0x90]);
    // One number alone, too large a one, and screens that cannot be.
    assert_eq!(
        records(&[number(id::MAX_FALL, 7)]),
        [(*b"clli", vec![0, 0, 0, 7])]
    );
    assert_eq!(records(&[number(id::MAX_CLL, 1 << 40)])[0].1, [0; 4]);
    assert_eq!(records(&[number(id::MAX_CLL, 0)]), []);
    let half = element(id::MASTERING_METADATA, &real(id::LUMINANCES[0], 1000.));
    assert_eq!(records(&[half]), []);
    for (place, light) in [
        (-0.1, 1.),
        (1.1, 1.),
        (f64::NAN, 1.),
        (0.1, 1e9),
        (0.1, -1.),
    ] {
        assert_eq!(records(&[screen([place; 8], [light, 0.])]), []);
    }

    let dolby = |kind: &[u8; 4], record: &[u8]| {
        let mapping = [
            number(id::BLOCK_ADD_ID_TYPE, u32::from_be_bytes(*kind).into()),
            element(id::BLOCK_ADD_ID_EXTRA_DATA, record),
        ];
        let mapping = element(id::BLOCK_ADDITION_MAPPING, &mapping.concat());
        let (file, _) = alone(1, &video(&mapping))?;
        Some(file.about().tracks[0].records.clone())
    };
    let record = [1, 0, 16, 0x35, 0x10];
    assert_eq!(
        dolby(b"dvvC", &record),
        Some(vec![(*b"dvvC", record.to_vec())])
    );
    assert_eq!(
        dolby(b"dvcC", &record),
        Some(vec![(*b"dvcC", record.to_vec())])
    );
    assert_eq!(dolby(b"hvcE", &record), Some(vec![]));
    assert_eq!(dolby(b"dvcC", &[1]), None);
}

#[test]
fn apple_lossless_is_described_as_in_mp4() {
    let cookie = [9; 24];
    let entry = audio(b"A_ALAC", &element(id::CODEC_PRIVATE, &cookie));
    let (file, _) = alone(2, &entry).unwrap();
    let track = &file.about().tracks[0];
    assert_eq!(track.config, cookie);
    assert_eq!(track.records, [(*b"alac", [&[0; 4][..], &cookie].concat())]);
}

#[test]
fn flac_can_say_which_speakers_its_channels_are_for() {
    let tag = b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK=0x30";
    let mut comments = [&[0; 4][..], &1_u32.to_le_bytes()].concat();
    comments.extend((tag.len() as u32).to_le_bytes());
    comments.extend(tag);
    let info = [&b"fLaC\0\0\0\x22"[..], &[7; 34]].concat();
    let head = [0x84, 0, 0, comments.len() as u8];
    let private = [&info[..], &[1, 0, 0, 2, 9, 9], &head, &comments].concat();
    let layout = [0, 1 << 16, 0x30, 0].map(u32::to_be_bytes).concat();
    for (private, records) in [
        (&private[..], vec![(*b"chan", layout)]),
        // A block that is cut off says nothing.
        (&private[..private.len() - 1], Vec::new()),
        (&info, Vec::new()),
    ] {
        let entry = audio(b"A_FLAC", &element(id::CODEC_PRIVATE, private));
        let (file, _) = alone(2, &entry).unwrap();
        let track = &file.about().tracks[0];
        assert_eq!(
            (&track.config[..], &track.records),
            (&[7; 34][..], &records)
        );
    }
}

#[test]
fn adpcm_is_described_as_windows_does_it() {
    // A WAVEFORMATEX: the tag, how loud it can be, and two bytes for the decoder.
    let private = |tag: u8| {
        let mut private = [0; 20];
        (private[0], private[16]) = (tag, 2);
        private[18..].copy_from_slice(&[0xf9, 1]);
        element(id::CODEC_PRIVATE, &private)
    };
    for (tag, codec) in [(0x11, "adpcm_ima_wav"), (2, "adpcm_ms")] {
        let bytes = film_of(2, &audio(b"A_MS/ACM", &private(tag)), &[7; 30]);
        assert!(file::open(&bytes).is_none());
        let file = file::open_equipped(&bytes).unwrap();
        let track = &file.about().tracks[0];
        assert_eq!((track.codec, &track.config[..]), (codec, &[0xf9, 1][..]));
    }
}

#[test]
fn without_another_reader_a_film_plays_without_an_unknown_sound() {
    let film = |tracks: &[Vec<u8>], alone| {
        let body = [
            info(Some(1000.)),
            element(id::TRACKS, &tracks.concat()),
            cluster(0, &simple(1, 0, true, &[7; 30])),
        ];
        let bytes = [header(), element(id::SEGMENT, &body.concat())].concat();
        let mut opening = file::Opening::new(bytes.len() as u64);
        if alone {
            opening.alone();
        }
        let file = file::finish(opening, &bytes)?;
        let listed = file.about().tracks.iter().map(|t| (t.kind, t.codec));
        Some((
            listed.collect::<Vec<_>>(),
            file::samples(&file, &bytes, 0, 0.).len(),
        ))
    };
    // An AAC track without its configuration is as good as unknown.
    for codec in [&b"A_REAL/COOK"[..], b"A_AAC/MPEG4/OTHER"] {
        let tracks = [video(&[]), audio(codec, &[])];
        assert_eq!(film(&tracks, false), None);
        let listed = vec![(Kind::Video, "vp8"), (Kind::Audio, "")];
        assert_eq!(film(&tracks, true), Some((listed, 1)));
    }
}

#[test]
fn pictures_that_need_more_than_scaling_are_declined() {
    let shaped = |more| pictures(more, |track| track.width);
    assert_eq!(shaped(number(id::STEREO_MODE, 0)), Some(640));
    // One eye beside the other, cut edges, and a sphere.
    assert_eq!(shaped(number(id::STEREO_MODE, 1)), None);
    assert_eq!(shaped(number(id::PIXEL_CROPS[0], 8)), None);
    let sphere = element(id::PROJECTION, &number(id::PROJECTION_TYPE, 1));
    assert_eq!(shaped(sphere), None);
}

#[test]
fn a_flat_projection_turns_and_mirrors() {
    let posed = |yaw: f32, pitch: f32, roll: f32| {
        let pose = [
            element(id::PROJECTION_POSE_YAW, &yaw.to_be_bytes()),
            element(id::PROJECTION_POSE_PITCH, &pitch.to_be_bytes()),
            element(id::PROJECTION_POSE_ROLL, &roll.to_be_bytes()),
        ];
        let projection = element(id::PROJECTION, &pose.concat());
        pictures(projection, |track| (track.rotation, track.mirrored))
    };
    assert_eq!(posed(0., 0., 0.), Some((0, false)));
    assert_eq!(posed(0., 0., 90.), Some((90, false)));
    assert_eq!(posed(0., 0., -90.), Some((270, false)));
    assert_eq!(posed(0., 0., 180.), Some((180, false)));
    assert_eq!(posed(180., 0., 0.), Some((0, true)));
    assert_eq!(posed(-180., 0., -90.), Some((270, true)));
    // Where a viewer looks at first is not a mirror image.
    assert_eq!(posed(90., 0., 0.), Some((0, false)));
    assert_eq!(posed(180., 180., 0.), Some((0, false)));
    assert_eq!(posed(0., 0., 45.), None);
}

#[test]
fn compression_that_a_host_can_undo_is_described() {
    let encoding = |algorithm: u64, settings: &[u8], scope: u64, kind: u64| {
        let parts = [
            number(id::CONTENT_COMP_ALGO, algorithm),
            element(id::CONTENT_COMP_SETTINGS, settings),
        ];
        let all = [
            number(id::CONTENT_ENCODING_SCOPE, scope),
            number(id::CONTENT_ENCODING_TYPE, kind),
            element(id::CONTENT_COMPRESSION, &parts.concat()),
        ];
        element(
            id::CONTENT_ENCODINGS,
            &element(id::CONTENT_ENCODING, &all.concat()),
        )
    };
    let packing = |encodings: Vec<u8>| {
        let body = [
            info(Some(1000.)),
            element(id::TRACKS, &audio(b"A_AC3", &encodings)),
            cluster(0, &simple(2, 0, true, &[7; 30])),
        ];
        let bytes = [header(), element(id::SEGMENT, &body.concat())].concat();
        file::open(&bytes).map(|file| file.about().tracks[0].packing.clone())
    };
    use crate::file::Packing;
    assert_eq!(packing(Vec::new()), Some(Packing::Plain));
    assert_eq!(packing(encoding(0, &[], 1, 0)), Some(Packing::Zlib));
    let prefix = Packing::Prefix(vec![0x0b, 0x77]);
    assert_eq!(packing(encoding(3, &[0x0b, 0x77], 1, 0)), Some(prefix));
    // LZO, encryption and two at once.
    assert_eq!(packing(encoding(2, &[], 1, 0)), None);
    assert_eq!(packing(encoding(0, &[], 1, 1)), None);
}

#[test]
fn chapters_tags_cover_and_fonts_are_found_behind_the_media() {
    let chapter = |start: u64, hidden: u64, title: &[u8]| {
        let parts = [
            number(id::CHAPTER_TIME_START, start * 1_000_000_000),
            number(id::CHAPTER_FLAG_HIDDEN, hidden),
            element(id::CHAPTER_DISPLAY, &element(id::CHAP_STRING, title)),
        ];
        element(id::CHAPTER_ATOM, &parts.concat())
    };
    let edition = [
        chapter(4, 0, b"Second"),
        chapter(0, 0, b"First"),
        chapter(2, 1, b"No"),
    ];
    let chapters = element(id::CHAPTERS, &element(id::EDITION_ENTRY, &edition.concat()));
    let tag = |target: u64, name: &[u8], value: &[u8]| {
        let simple = [element(id::TAG_NAME, name), element(id::TAG_STRING, value)];
        let targets = element(id::TARGETS, &number(id::TARGET_PARTS[0], target));
        element(
            id::TAG,
            &[targets, element(id::SIMPLE_TAG, &simple.concat())].concat(),
        )
    };
    let tags = [
        tag(0, b"ARTIST", b"Ada"),
        tag(77, b"TITLE", b"Of a track"),
        tag(0, b"RECORDING_LOCATION", b"home"),
    ];
    let tags = element(id::TAGS, &tags.concat());
    let attached = |name: &[u8], kind: &[u8], data: &[u8]| {
        let parts = [
            element(id::FILE_NAME, name),
            element(id::FILE_MEDIA_TYPE, kind),
            element(id::FILE_DATA, data),
        ];
        element(id::ATTACHED_FILE, &parts.concat())
    };
    let attachments = [
        attached(b"notes.txt", b"text/plain", &vec![1; 100_000]),
        attached(b"Sans.TTF", b"application/octet-stream", &[2; 300]),
        attached(b"cover.jpg", b"image/jpeg", &[3; 70_000]),
        attached(b"back.jpg", b"image/jpeg", &[4; 500]),
    ];
    let attachments = element(id::ATTACHMENTS, &attachments.concat());

    let (clusters, tracks) = film(6, 2000);
    let front = [info(Some(6000.)), tracks].concat();
    let media = clusters.concat();
    let parts = [chapters, tags, attachments];
    let ids = [id::CHAPTERS, id::TAGS, id::ATTACHMENTS];
    let contents = |at: u64| {
        let mut at = at;
        let mut seeks = Vec::new();
        for (part, id) in parts.iter().zip(ids) {
            let seek = [
                element(id::SEEK_ID, &name(id)),
                number(id::SEEK_POSITION, at),
            ];
            seeks.extend(element(id::SEEK, &seek.concat()));
            at += part.len() as u64;
        }
        element(id::SEEK_HEAD, &seeks)
    };
    let before = contents(0).len() + front.len() + media.len();
    let body = [contents(before as u64), front, media, parts.concat()].concat();
    let bytes = [header(), element(id::SEGMENT, &body)].concat();
    let file = file::open(&bytes).unwrap();
    let about = file.about();
    let chapters: Vec<_> = about
        .chapters
        .iter()
        .map(|c| (&*c.title, c.start, c.end))
        .collect();
    assert_eq!(chapters, [("First", 0., 4.), ("Second", 4., 6.)]);
    assert_eq!(about.tags.text, [("artist", "Ada".to_owned())]);
    let data = |part: &file::Part| &bytes[part.offset as usize..][..part.size];
    assert_eq!(about.cover.as_ref().map(data), Some(&[3; 70_000][..]));
    let fonts: Vec<_> = about.fonts.iter().map(data).collect();
    assert_eq!(fonts, [&[2; 300][..]]);
}

#[test]
fn a_film_plays_before_the_rest_of_it_is_known() {
    for index in [Index::True, Index::False] {
        let bytes = assemble(60, 8000, index);
        let mut opening = file::Opening::new(bytes.len() as u64);
        let mut step = opening.start();
        let mut furthest = 0;
        // The first bytes are enough to go on.
        assert!(opening.enough(&bytes[..16]));
        let early = loop {
            match step {
                Step::Read { offset, count } => {
                    let count = if offset == 0 { 16 } else { count };
                    furthest = furthest.max(offset + count as u64);
                    step = opening.provide(&bytes[offset as usize..][..count]);
                }
                Step::Done(file) => break file.unwrap(),
            }
        };
        assert!(furthest < 64 * 1024, "{furthest}");
        assert!(opening.is_told());
        let Step::Read { offset, .. } = opening.later() else {
            panic!("nothing about the index");
        };
        assert!(offset > bytes.len() as u64 * 9 / 10, "{offset}");
        let later = file::open(&bytes).unwrap();
        for target in [0., 0.5, 17.3, 59.] {
            for index in 0..3 {
                let samples = file::samples(&later, &bytes, index, target);
                assert_eq!(file::samples(&early, &bytes, index, target), samples);
            }
        }
        // The start takes no more than what is shown, and a seek reads the index once.
        let (_, start) = read(&early, &bytes, 0, 0.);
        assert!(start <= 2 * PEEK, "{start}");
        let (_, next) = read(&early, &bytes, 0, 40.);
        let (_, known) = read(&later, &bytes, 0, 40.);
        assert_eq!(next, known);
    }
}

#[test]
fn a_way_back_to_the_start_ends_at_the_last_picture_to_begin_with() {
    // Nothing to begin with for a long time before the goal, so that it goes back to the start.
    let picture = |second: u64| cluster(second * 1000, &simple(1, 0, second <= 3, &[5; 60_000]));
    let clusters: Vec<_> = (0..100).flat_map(picture).collect();
    let tracks = element(id::TRACKS, &video(&[]));
    let body = [info(Some(100_000.)), tracks, clusters].concat();
    let bytes = [header(), element(id::SEGMENT, &body)].concat();
    let file = file::open(&bytes).unwrap();
    assert_eq!(read(&file, &bytes, 0, 9.5).0[0].time, 3_000 * MS);
}

#[test]
fn damaged_files_never_panic_or_run_away() {
    let good = assemble(4, 40, Index::True);
    let exercise = |bytes: &[u8]| {
        let Some(file) = file::open(bytes) else {
            return;
        };
        for index in 0..file.about().tracks.len() {
            for seconds in [0., 3.1] {
                assert!(file::samples(&file, bytes, index, seconds).len() <= bytes.len());
            }
        }
    };
    for end in (0..good.len()).step_by(7) {
        exercise(&good[..end]);
    }
    for at in 0..good.len().min(3000) {
        for value in [0, 0x7f, 0xff, good[at] ^ 0x10] {
            let mut bad = good.clone();
            bad[at] = value;
            exercise(&bad);
        }
    }
}

#[test]
fn tags_tell_the_bits_of_single_tracks() {
    let tag = |uid: u64, name: &[u8], value: &[u8]| {
        let simple = |name: &[u8], value: &[u8]| {
            let parts = [element(id::TAG_NAME, name), element(id::TAG_STRING, value)];
            element(id::SIMPLE_TAG, &parts.concat())
        };
        let targets = element(id::TARGETS, &number(id::TARGET_TRACK, uid));
        let other = simple(b"NUMBER_OF_FRAMES", b"5");
        element(id::TAG, &[targets, other, simple(name, value)].concat())
    };
    let rates = |tags: &[Vec<u8>]| {
        let tracks = [
            video(&number(id::TRACK_UID, 77)),
            audio(b"A_AC3", &number(id::TRACK_UID, 78)),
        ];
        let blocks = [simple(1, 0, true, &[7; 30]), simple(2, 0, true, &[7; 30])];
        let body = [
            info(Some(1000.)),
            element(id::TRACKS, &tracks.concat()),
            element(id::TAGS, &tags.concat()),
            cluster(0, &blocks.concat()),
        ];
        let bytes = [header(), element(id::SEGMENT, &body.concat())].concat();
        let file = file::open(&bytes).unwrap();
        let tracks = file.about().tracks.iter();
        tracks.map(|track| track.bitrate).collect::<Vec<_>>()
    };
    assert_eq!(rates(&[]), [0, 0]);
    let told = [
        tag(78, b"BPS-eng", b"640000"),
        tag(77, b"BPS", b"5000000"),
        tag(0, b"BPS", b"9"),
    ];
    assert_eq!(rates(&told), [5_000_000, 640_000]);
    assert_eq!(rates(&[tag(77, b"BPS", b"many")]), [0, 0]);
}

#[test]
fn an_ordered_edition_can_be_the_timeline_of_the_file() {
    let chapter = |start, end, extra: &[u8]| {
        let parts = [
            number(id::CHAPTER_TIME_START, start * 1_000_000_000u64),
            number(id::CHAPTER_TIME_END, end * 1_000_000_000u64),
            element(id::CHAPTER_DISPLAY, &element(id::CHAP_STRING, b"Scene")),
            extra.to_vec(),
        ];
        element(id::CHAPTER_ATOM, &parts.concat())
    };
    let read = |first, second| {
        let edition = [number(id::EDITION_FLAG_ORDERED, 1), first, second];
        let chapters = element(id::CHAPTERS, &element(id::EDITION_ENTRY, &edition.concat()));
        let (clusters, tracks) = film(4, 2000);
        let body = [info(Some(4000.)), tracks, chapters, clusters.concat()].concat();
        let bytes = [header(), element(id::SEGMENT, &body)].concat();
        file::open(&bytes).unwrap().about().chapters.clone()
    };
    let first = || chapter(0u64, 2u64, &[]);
    let second = || chapter(2u64, 4u64, &[]);
    let chapters = read(first(), second());
    assert_eq!(chapters.len(), 2);
    assert_eq!(
        (&*chapters[1].title, chapters[1].start, chapters[1].end),
        ("Scene", 2., 4.)
    );
    assert!(read(second(), first()).is_empty());
    assert!(read(first(), chapter(3, 4, &[])).is_empty());
    assert!(read(first(), chapter(1, 4, &[])).is_empty());
    assert!(read(chapter(1, 2, &[]), second()).is_empty());
    assert!(read(first(), chapter(2, 4, &element(0x6e67, &[9; 16]))).is_empty());
    assert!(read(first(), chapter(2, 4, &number(0x4598, 0))).is_empty());
}

#[test]
fn track_roles_are_independent() {
    for flags in 0..4 {
        let rest = [number(0x55ab, flags & 1), number(0x55af, flags >> 1)].concat();
        let entry = audio(b"A_AC3", &rest);
        let (_, body) = ebml::Elements(&entry).next().unwrap();
        let (_, track) = track::read(body, 1_000_000, file::ALONE).unwrap().unwrap();
        assert_eq!(track.hearing_impaired, flags & 1 != 0);
        assert_eq!(track.commentary, flags & 2 != 0);
        assert!(!track.description && !track.forced);
    }
}
