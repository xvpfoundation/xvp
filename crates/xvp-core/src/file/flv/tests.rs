//! Whole files, made up in memory.

use super::notes::tests::{note, number, numbers, object, text};
use super::*;
use crate::file::{self, File, Host, Part, Track, window::READ};

/// The header of the file and the size of the tag before the first one.
const HEAD: &[u8] = b"FLV\x01\x05\0\0\0\x09\0\0\0\0";
/// Written by x264 for pictures of 320x180.
const AVCC: &[u8] = b"\x01\x64\0\x0c\xff\xe1\0\x1a\x67\x64\0\x0c\xac\xd9\x41\x41\x9f\x9f\x01\x10\0\0\x03\0\x10\0\0\x03\x03\x20\xf1\x42\x99\x60\x01\0\x04\x68\xef\x8f\xcb\xfd\xf8\xf8\0";
/// Another one with the same size.
const OTHER: &[u8] =
    b"\x01\x64\0\x0c\xff\xe1\0\x04\x67\x64\0\x07\x01\0\x03\x68\xef\x07\xfd\xf8\xf8\0";
/// AAC in stereo at 48 kHz, and the same at 44.1 kHz.
const AAC: &[u8] = &[0x11, 0x90];
const SLOWER: &[u8] = &[0x12, 0x10];

const PICTURE: u8 = 9;
const SOUND: u8 = 8;

/// A tag with its size behind it.
fn tag(kind: u8, time: u32, body: &[u8]) -> Vec<u8> {
    let [_, x, y, z] = (body.len() as u32).to_be_bytes();
    let [high, a, b, c] = time.to_be_bytes();
    let head = [kind, x, y, z, a, b, c, high, 0, 0, 0];
    [&head[..], body, &(body.len() as u32 + 11).to_be_bytes()].concat()
}

/// A file, and the samples in it.
#[derive(Clone)]
struct Film {
    bytes: Vec<u8>,
    pictures: Vec<Sample>,
    sound: Vec<Sample>,
}

impl Film {
    fn new() -> Self {
        Self {
            bytes: HEAD.to_vec(),
            pictures: Vec::new(),
            sound: Vec::new(),
        }
    }

    fn add(&mut self, kind: u8, time: u32, body: &[u8]) {
        self.bytes.extend(tag(kind, time, body));
    }

    /// The configurations of H.264 and AAC.
    fn configure(&mut self, time: u32, avc: &[u8], aac: &[u8]) {
        self.add(PICTURE, time, &[&[0x17, 0, 0, 0, 0], avc].concat());
        self.add(SOUND, time, &[&[0xaf, 0], aac].concat());
    }

    fn sample(&self, head: u64, size: usize, time: i64, key: bool) -> Sample {
        Sample {
            offset: self.bytes.len() as u64 + 11 + head,
            size: size as u32,
            time,
            duration: 0,
            key,
            more: false,
        }
    }

    /// A picture that is shown 80 ms after it is decoded, if it is independent, and 40 ms
    /// if not.
    fn picture(&mut self, time: u32, key: bool, size: usize) {
        let (kind, later) = if key { (0x17, 80) } else { (0x27, 40) };
        let shown = i64::from(time) + i64::from(later);
        let sample = self.sample(5, size, shown * MILLI, key);
        self.pictures.push(sample);
        let data = vec![time as u8; size];
        self.add(
            PICTURE,
            time,
            &[&[kind, 1, 0, 0, later as u8][..], &data].concat(),
        );
    }

    /// A packet of AAC with its number, which begins at a whole millisecond by the file.
    fn packet(&mut self, start: u32, number: u64, size: usize) {
        let time = |number: u64| (number * 1024 * 1_000_000_000 / 48_000) as i64;
        let from = i64::from(start) * MILLI + time(number);
        let mut sample = self.sample(2, size, from, true);
        sample.duration = (time(number + 1) - time(number)) as u64;
        self.sound.push(sample);
        let stamp = start + ((number * 1024 + 24) / 48) as u32;
        self.add(
            SOUND,
            stamp,
            &[&[0xaf, 1][..], &vec![number as u8; size]].concat(),
        );
    }

    /// Put notes in front of everything else.
    fn noted(mut self, fields: &[(&str, Vec<u8>)]) -> Self {
        let notes = tag(18, 0, &note(fields));
        let size = notes.len() as u64;
        self.bytes.splice(HEAD.len()..HEAD.len(), notes);
        for sample in self.pictures.iter_mut().chain(&mut self.sound) {
            sample.offset += size;
        }
        self
    }

    /// The same with an index. Its times are in seconds, and `change` can falsify it.
    fn indexed(self, change: impl Fn(&mut [f64], &mut [f64])) -> Self {
        let keys: Vec<_> = self.pictures.iter().filter(|sample| sample.key).collect();
        let mut times: Vec<_> = keys
            .iter()
            .map(|key| key.time as f64 / 1e9 - 0.08)
            .collect();
        // As many numbers take as many bytes, whatever they are.
        let fields = |times: &[f64], places: &[f64]| {
            let lists = [
                ("filepositions", numbers(places)),
                ("times", numbers(times)),
            ];
            [("keyframes", object(&lists))]
        };
        let own = tag(18, 0, &note(&fields(&times, &times))).len() as f64;
        let place = |key: &&Sample| key.offset as f64 - 16. + own;
        let mut places: Vec<_> = keys.iter().map(place).collect();
        change(&mut times, &mut places);
        self.noted(&fields(&times, &places))
    }

    /// Notes that state the length, and that nothing was cut off.
    fn stated(self, seconds: f64) -> Self {
        let fields = |size: usize| {
            [
                ("duration", number(seconds)),
                ("filesize", number(size as f64)),
            ]
        };
        let own = tag(18, 0, &note(&fields(0))).len();
        let size = self.bytes.len() + own;
        self.noted(&fields(size))
    }
}

/// What a film is like.
#[derive(Clone, Copy)]
struct Shape {
    seconds: u32,
    /// The stamp of the first tag, in milliseconds.
    start: u32,
    /// How many pictures make a group.
    group: u32,
    /// How long the picture with a number is.
    size: fn(u32) -> usize,
    /// How many milliseconds earlier than the pictures the sound comes.
    lead: u32,
}

const SHAPE: Shape = Shape {
    seconds: 12,
    start: 0,
    group: 50,
    size: |number| if number % 50 == 0 { 900 } else { 120 },
    lead: 0,
};

/// 25 pictures a second, with their sound between them.
fn film(shape: Shape) -> Film {
    let mut film = Film::new();
    film.configure(shape.start, AVCC, AAC);
    append(&mut film, shape, shape.start);
    film
}

/// The same without a configuration, from a stamp on.
fn append(film: &mut Film, shape: Shape, start: u32) {
    let (mut picture, mut packet) = (0, 0);
    loop {
        let (seen, heard) = (picture * 40, (packet * 1024 / 48) as u32);
        if seen >= shape.seconds * 1000 && heard >= shape.seconds * 1000 {
            break;
        }
        if heard < (seen + shape.lead).min(shape.seconds * 1000) {
            film.packet(start, packet, 60 + packet as usize % 30);
            packet += 1;
        } else {
            let key = picture % shape.group == 0;
            film.picture(start + seen, key, (shape.size)(picture));
            picture += 1;
        }
    }
}

fn open(bytes: &[u8]) -> File {
    file::open_only(bytes).expect("a file that the reader understands")
}

/// Open a file, and tell where the reads were.
fn opened(bytes: &[u8]) -> (File, Vec<Part>) {
    let mut opening = file::Opening::new(bytes.len() as u64);
    opening.alone();
    opening.equipped();
    let mut reads = Vec::new();
    let mut step = opening.start();
    loop {
        match step {
            Step::Read { offset, count } => {
                reads.push(Part {
                    offset,
                    size: count,
                });
                step = opening.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(file) => return (file.unwrap(), reads),
        }
    }
}

/// Up to so many samples of a track from a second on, and where the reads were.
fn some(
    file: &File,
    bytes: &[u8],
    track: usize,
    seconds: f64,
    most: usize,
) -> (Vec<Sample>, Vec<Part>) {
    go_on(file, &mut file.seek(track, seconds).unwrap(), bytes, most)
}

/// The same from where a cursor is.
fn go_on(
    file: &File,
    cursor: &mut file::Cursor,
    bytes: &[u8],
    most: usize,
) -> (Vec<Sample>, Vec<Part>) {
    let (mut found, mut reads) = (Vec::new(), Vec::new());
    while found.len() < most {
        match file.next(cursor) {
            Step::Read { offset, count } => {
                reads.push(Part {
                    offset,
                    size: count,
                });
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(Some(sample)) => found.push(sample),
            Step::Done(None) => break,
        }
    }
    (found, reads)
}

fn read(file: &File, bytes: &[u8], track: usize, seconds: f64) -> Vec<Sample> {
    some(file, bytes, track, seconds, usize::MAX).0
}

/// Seek to a moment and compare with what should be there.
fn check_seek(film: &Film, file: &File, seconds: f64) {
    check_pictures(film, file, seconds);
    check_sound(film, file, seconds);
}

/// Pictures begin with the last independent one.
fn check_pictures(film: &Film, file: &File, seconds: f64) {
    let goal = (seconds * 1e9).round() as i64;
    let first = |sample: &&Sample| sample.key && sample.time <= goal;
    let first = film
        .pictures
        .iter()
        .rfind(first)
        .unwrap_or(&film.pictures[0]);
    let from = film
        .pictures
        .iter()
        .position(|sample| sample == first)
        .unwrap();
    let pictures = read(file, &film.bytes, 0, seconds);
    assert_eq!(pictures.first(), Some(first), "at {seconds}");
    assert!(pictures == film.pictures[from..], "at {seconds}");
}

/// Sound begins 100 ms before the moment.
fn check_sound(film: &Film, file: &File, seconds: f64) {
    let goal = (seconds * 1e9).round() as i64;
    let sound = read(file, &film.bytes, 1, seconds);
    let from = film.sound.len() - sound.len();
    let end = |sample: &Sample| sample.time + sample.duration as i64;
    // The first time after a seek is a rounded one.
    let from_goal = goal - 100 * MILLI;
    if let Some(first) = film.sound.get(from) {
        assert!(
            end(first) > from_goal - MILLI,
            "at {seconds}: {first:?} {:?}",
            sound[0]
        );
    }
    assert!(
        from == 0 || end(&film.sound[from - 1]) < from_goal + MILLI,
        "at {seconds}"
    );
    for (sample, expected) in sound.iter().zip(&film.sound[from..]) {
        assert_eq!(
            (sample.offset, sample.size),
            (expected.offset, expected.size)
        );
        assert!(
            sample.time.abs_diff(expected.time) < MILLI as u64,
            "at {seconds}"
        );
    }
}

#[test]
fn a_film_is_described_by_its_first_tags() {
    let film = film(SHAPE).noted(&[
        ("framerate", number(25.)),
        ("title", text("A film")),
        ("encoder", text("Lavf63.1.100")),
    ]);
    let (file, reads) = opened(&film.bytes);
    assert_eq!(reads.len(), 1);
    assert_eq!(file.format(), "flv");
    let about = file.about();
    assert_eq!(about.tags.text, [("title", "A film".to_owned())]);
    // The sound begins 80 ms before the first picture is shown. The last one is shown 40
    // ms after it is decoded, and stays as long.
    assert_eq!((about.origin, about.duration), (0., 12.04));
    let [pictures, sound] = &about.tracks[..] else {
        panic!("two tracks");
    };
    assert_eq!((pictures.kind, pictures.codec), (Kind::Video, "h264"));
    assert_eq!((pictures.width, pictures.height), (320, 180));
    assert_eq!((pictures.rate, pictures.aspect), (25., (1, 1)));
    assert_eq!((pictures.profile, pictures.level), (100, 12));
    assert_eq!(
        (pictures.scale, pictures.rounding()),
        (1_000_000_000, 1000.)
    );
    assert_eq!(pictures.config, AVCC);
    assert_eq!((sound.kind, sound.codec), (Kind::Audio, "aac"));
    assert_eq!((sound.sample_rate, sound.channels), (48_000, 2));
    assert_eq!((sound.config.as_slice(), sound.rounding()), (AAC, 1000.));
}

#[test]
fn only_a_host_with_its_own_decoders_and_no_other_reader_gets_one() {
    let film = film(SHAPE);
    for (alone, equipped, nearby) in [
        (false, false, false),
        (true, false, true),
        (false, true, true),
        (true, true, false),
        (true, true, true),
    ] {
        let mut opening = file::Opening::new(film.bytes.len() as u64);
        opening.host = Host {
            nearby,
            alone,
            equipped,
            ..Host::default()
        };
        let file = file::finish(opening, &film.bytes);
        assert_eq!(file.is_some(), alone && equipped);
    }
    assert!(!file::is_known_alone(&film.bytes) && file::is_live(&film.bytes));
}

#[test]
fn the_header_tells_where_the_tags_begin() {
    assert!(is(HEAD));
    let mut far = b"FLV\x01\x05\0\0\x01\0".to_vec();
    far.resize(0x100, 7);
    far.extend([0; 4]);
    far.extend(&film(SHAPE).bytes[HEAD.len()..]);
    assert_eq!(open(&far).about().tracks.len(), 2);
    for wrong in [
        &b"FLV\x01\x05\0\0\0\x08"[..],
        b"FLV\x05\x05\0\0\0\x09",
        b"FLV\x01\x05\x01\0\0\x09",
        b"FLV\x01",
    ] {
        assert!(!is(wrong), "{wrong:?}");
    }
}

#[test]
fn packets_come_in_order_with_their_exact_times() {
    let film = film(SHAPE);
    let file = open(&film.bytes);
    assert!(read(&file, &film.bytes, 0, 0.) == film.pictures);
    let sound = read(&file, &film.bytes, 1, 0.);
    assert!(sound == film.sound);
    for pair in sound.windows(2) {
        // Rounded to a millisecond, there would be a seam between them.
        let end = pair[0].time + pair[0].duration as i64;
        assert_eq!(end, pair[1].time);
    }
}

#[test]
fn a_cursor_reads_every_byte_once_and_in_order() {
    let film = film(SHAPE);
    let file = open(&film.bytes);
    for track in [0, 1] {
        let (_, reads) = some(&file, &film.bytes, track, 0., usize::MAX);
        for pair in reads.windows(2) {
            assert!(pair[0].offset + pair[0].size as u64 <= pair[1].offset);
        }
    }
}

#[test]
fn a_seek_begins_with_the_right_sample_with_and_without_an_index() {
    let plain = film(Shape {
        seconds: 40,
        ..SHAPE
    });
    let indexed = plain.clone().indexed(|_, _| {});
    // Without a place for every independent picture.
    let sparse = plain.clone().indexed(|times, places| {
        for at in 1..times.len() {
            (times[at], places[at]) = (times[at - at % 3], places[at - at % 3]);
        }
    });
    for film in [plain, indexed, sparse] {
        let file = open(&film.bytes);
        for step in 0..60 {
            check_seek(&film, &file, f64::from(step) * 0.69);
        }
        // Behind the end, and at the times of pictures.
        check_seek(&film, &file, 100.);
        for picture in &film.pictures[47..53] {
            check_seek(&film, &file, picture.time as f64 / 1e9);
        }
    }
}

/// Ten minutes of pictures that are long where much happens.
const LONG: Shape = Shape {
    seconds: 600,
    group: 100,
    size: |number| {
        let busy = if number / 25 % 97 < 30 { 3 } else { 1 };
        busy * if number % 100 == 0 { 5000 } else { 400 }
    },
    ..SHAPE
};

#[test]
fn a_seek_takes_few_reads() {
    let film = film(LONG).stated(600.);
    let (file, reads) = opened(&film.bytes);
    assert_eq!(reads.len(), 1);
    assert_eq!(file.about().duration, 600.);
    let all = film.bytes.len() as u64;
    for seconds in [31.3, 111., 222.2, 333.3, 444.4, 555.5, 599.] {
        check_seek(&film, &file, seconds);
        let (_, reads) = some(&file, &film.bytes, 0, seconds, 1);
        // A look for the place, and then the way from there to the moment.
        let looks = reads.iter().filter(|read| read.size > PEEK).count();
        assert!(looks <= 3, "{looks} looks for {seconds}");
        let bytes: usize = reads.iter().map(|read| read.size).sum();
        assert!(bytes < 500_000, "{bytes} of {all} for {seconds}");
        // The sound needs nothing else.
        let sound = some(&file, &film.bytes, 1, seconds, 1).1;
        assert!(sound.iter().zip(&reads).all(|(a, b)| a == b), "{seconds}");
    }
    let indexed = film.indexed(|_, _| {});
    let file = open(&indexed.bytes);
    for seconds in [31.3, 111., 222.2, 333.3, 444.4, 555.5, 599.] {
        let (found, reads) = some(&file, &indexed.bytes, 0, seconds, 1);
        assert_eq!(reads.len(), 1);
        assert_eq!(reads[0].offset + 16, found[0].offset);
    }
}

#[test]
fn sound_for_an_independent_picture_lies_right_before_it() {
    let film = film(LONG).indexed(|_, _| {});
    let file = open(&film.bytes);
    let keys = film.pictures.iter().filter(|picture| picture.key).skip(1);
    for key in keys.step_by(7) {
        let seconds = key.time as f64 / 1e9;
        check_seek(&film, &file, seconds);
        let (_, reads) = some(&file, &film.bytes, 1, seconds, 1);
        let looks = reads.iter().filter(|read| read.size > PEEK).count();
        assert!(looks <= 1, "{looks} looks for {seconds}");
        let from = key.offset.saturating_sub(160 * 1024);
        assert!(reads.iter().all(|read| read.offset > from), "{seconds}");
        // Whoever asks for the picture first needs two requests.
        assert!(reads[0].offset < key.offset - 16, "{seconds}");
    }
}

#[test]
fn a_pause_in_the_film_does_not_make_later_seeks_longer() {
    // A minute without a picture, and then the film goes on.
    let mut film = Film::new();
    film.configure(0, AVCC, AAC);
    for number in 0..5000_u32 {
        let time = number * 40 + if number < 2000 { 0 } else { 60_000 };
        film.picture(time, number % 50 == 0, 800);
    }
    let bytes = |file: &File, seconds: f64| -> usize {
        check_pictures(&film, file, seconds);
        let reads = some(file, &film.bytes, 0, seconds, 1).1;
        reads.iter().map(|read| read.size).sum()
    };
    let expected = bytes(&open(&film.bytes), 200.);
    let file = open(&film.bytes);
    for seconds in [79., 100., 139., 141.] {
        bytes(&file, seconds);
    }
    assert!(bytes(&file, 200.) <= expected + PEEK);
}

#[test]
fn an_index_that_is_wrong_costs_one_look() {
    /// What is done to the times and to the places.
    type Change = fn(&mut [f64], &mut [f64]);
    let changes: [Change; 4] = [
        |_, places| places.iter_mut().for_each(|place| *place += 5.),
        |times, _| times.iter_mut().for_each(|time| *time *= 1.5),
        // Places of an older version of the file.
        |_, places| places.iter_mut().for_each(|place| *place -= 90.),
        |times, places| {
            // Only the end is wrong.
            for at in times.len() / 2..times.len() {
                places[at] = places[at - 1] + 3.;
            }
        },
    ];
    let film = film(Shape {
        seconds: 30,
        ..SHAPE
    });
    for change in changes {
        let film = film.clone().indexed(change);
        let file = open(&film.bytes);
        for seconds in [0., 3.3, 12.1, 21., 29.9] {
            check_seek(&film, &file, seconds);
            // Here the sound finds out for itself.
            check_sound(&film, &open(&film.bytes), seconds);
        }
        assert!(is_lost(&file));
    }
}

#[test]
fn sound_notices_that_an_index_is_wrong_too() {
    let film = film(Shape {
        seconds: 30,
        ..SHAPE
    });
    let film = film.indexed(|_, places| places.iter_mut().for_each(|place| *place += 5.));
    // Right behind a place in the index, and later than that.
    for seconds in [12.1, 12.9] {
        let file = open(&film.bytes);
        check_sound(&film, &file, seconds);
        assert!(is_lost(&file), "{seconds}");
    }
}

#[test]
fn an_index_that_is_a_little_off_is_good_enough() {
    let film = film(Shape {
        seconds: 40,
        ..SHAPE
    });
    for off in [-0.9, -0.2, 0.2, 0.9] {
        let film = film.clone().indexed(|times, _| {
            times[1..].iter_mut().for_each(|time| *time += off);
        });
        for step in 0..60 {
            let file = open(&film.bytes);
            check_sound(&film, &file, f64::from(step) * 0.69);
            check_pictures(&film, &file, f64::from(step) * 0.69);
            assert!(!is_lost(&file));
        }
    }
}

/// Whether a cursor found the index to be wrong.
fn is_lost(file: &File) -> bool {
    let file::Format::Flv(flv) = &file.format else {
        panic!("another format");
    };
    flv.learned().lost
}

#[test]
fn an_index_can_count_from_the_first_picture() {
    let shape = Shape {
        seconds: 40,
        start: 3_600_000,
        ..SHAPE
    };
    let film = film(shape).indexed(|times, _| times.iter_mut().for_each(|time| *time -= 3600.));
    let file = open(&film.bytes);
    assert_eq!(file.about().origin, 3600.);
    for seconds in [3600., 3611.1, 3622., 3639.] {
        check_seek(&film, &file, seconds);
        let (_, reads) = some(&file, &film.bytes, 0, seconds, 1);
        assert_eq!(reads.len(), 1);
    }
}

#[test]
fn a_film_ends_with_its_last_tag_whatever_the_notes_say() {
    let film = film(LONG);
    let size = film.bytes.len();
    let duration = |film: &Film| {
        let (file, reads) = opened(&film.bytes);
        (file.about().duration, reads.len())
    };
    // The last picture is shown 40 ms after it is decoded, and lasts as long.
    let end = (600.04, 2);
    assert_eq!(duration(&film), end);
    // A length without a word about the size, and one for another size.
    let fields = |seconds: f64| [("duration", number(seconds))];
    assert_eq!(duration(&film.clone().noted(&fields(77.))), end);
    let sized = |size: usize| {
        [
            ("duration", number(900.)),
            ("filesize", number(size as f64)),
        ]
    };
    assert_eq!(duration(&film.clone().noted(&sized(size))), end);
    // One that the first tags make impossible.
    for wrong in [5., 60_000.] {
        assert_eq!(duration(&film.clone().stated(wrong)), end);
    }
    assert_eq!(duration(&film.stated(601.)), (601., 1));
}

#[test]
fn nobody_waits_for_the_end_if_the_server_cannot_seek() {
    let film = film(LONG);
    let mut opening = file::Opening::new(film.bytes.len() as u64);
    opening.equipped();
    opening.alone();
    opening.in_order();
    let Step::Done(Some(file)) = opening.provide(&film.bytes[..READ]) else {
        panic!("a file that opens with one read");
    };
    // The first tags tell about how long it is, and that is good enough for every seek.
    let duration = file.about().duration;
    assert!((300. ..900.).contains(&duration), "{duration}");
    assert!(read(&file, &film.bytes, 0, 0.) == film.pictures);
    for seconds in [31.3, 222.2, 444.4, 599.] {
        check_seek(&film, &file, seconds);
    }
}

#[test]
fn the_end_is_found_behind_a_long_tag_and_in_a_file_that_was_cut_off() {
    let mut film = film(LONG);
    let duration = |bytes: &[u8]| {
        let (file, reads) = opened(bytes);
        assert!(
            reads[1..].iter().all(|read| read.offset > 1_000_000),
            "{reads:?} {}",
            bytes.len()
        );
        ((file.about().duration * 1e3).round(), reads.len())
    };
    // The end, and then the place that the size behind the tag names.
    let mut long = film.clone();
    long.picture(600_000, false, 300_000);
    assert_eq!(duration(&long.bytes), (600_080., 3));
    // Cut off within the last tag, everything before it counts.
    film.picture(600_000, false, 100_000);
    let cut = film.bytes.len() - 5000;
    let (length, reads) = duration(&film.bytes[..cut]);
    assert_eq!(length, 600_040.);
    assert!(reads <= 6, "{reads}");
    // The same with something else behind the tags.
    let tail = [&film.bytes[..], &[0x55; 90_000]].concat();
    let (length, reads) = duration(&tail);
    assert_eq!(length, 600_080.);
    assert!(reads <= 6, "{reads}");
    // Too much of that, so that the first tags have to tell.
    let tail = [&film.bytes[..], &[0x55; 3_000_000]].concat();
    let (length, reads) = duration(&tail);
    assert!((300_000. ..900_000.).contains(&length), "{length}");
    assert!(reads <= 10, "{reads}");
}

#[test]
fn a_clock_can_start_anywhere_and_run_over() {
    for start in [
        1,
        40_000,
        100_000_000,
        u32::MAX - 30_000,
        u32::MAX - 4_000_000,
    ] {
        let shape = Shape {
            seconds: 0,
            start,
            ..SHAPE
        };
        let mut film = film(shape);
        let begin = if start > u32::MAX - 60_000 {
            i64::from(start) - (1 << 32)
        } else {
            i64::from(start)
        };
        for number in 0..2000_u32 {
            let time = begin + i64::from(number) * 40;
            let key = number % 50 == 0;
            film.picture(start.wrapping_add(number * 40), key, 100);
            let picture = film.pictures.last_mut().unwrap();
            picture.time = (time + if key { 80 } else { 40 }) * MILLI;
        }
        let file = open(&film.bytes);
        let about = file.about();
        let expected = (begin + 80) as f64 / 1e3;
        assert!((about.origin - expected).abs() < 1e-6, "{start}");
        assert!(
            (about.duration - 79.96).abs() < 1e-6,
            "{start} {}",
            about.duration
        );
        assert!(read(&file, &film.bytes, 0, about.origin) == film.pictures);
        for seconds in [10., 33.3, 79.] {
            let found = some(&file, &film.bytes, 0, about.origin + seconds, 1).0;
            let goal = ((about.origin + seconds) * 1e9) as i64;
            let expected = film.pictures.iter().rfind(|p| p.key && p.time <= goal);
            assert_eq!(found.first(), expected, "{start}");
        }
    }
}

/// Two recordings in one file, the second with its own clock and configuration.
fn joined(avc: &[u8], aac: &[u8]) -> Film {
    let mut film = film(SHAPE);
    let (pictures, sound) = (film.pictures.len(), film.sound.len());
    film.configure(0, avc, aac);
    append(&mut film, SHAPE, 0);
    // The last picture of the first one is decoded at 11.96 s, and the sound ends later.
    let end = 11_989 + 40;
    for sample in film.pictures[pictures..]
        .iter_mut()
        .chain(&mut film.sound[sound..])
    {
        sample.time += end * MILLI;
    }
    film
}

#[test]
fn a_second_recording_goes_on_where_the_first_one_ends() {
    let film = joined(AVCC, AAC);
    let file = open(&film.bytes);
    let pictures = read(&file, &film.bytes, 0, 0.);
    assert!(pictures == film.pictures);
    // Its sound does not hurry to join that of the first.
    let sound = read(&file, &film.bytes, 1, 0.);
    assert_eq!(sound.len(), film.sound.len());
    for (sample, expected) in sound.iter().zip(&film.sound) {
        assert!(sample.time.abs_diff(expected.time) < MILLI as u64);
    }
    // Now the file is known, and a seek finds every place.
    for seconds in [1., 11.9, 12.2, 13., 20., 23.9, 3.] {
        let goal = (seconds * 1e9) as i64;
        let expected = film.pictures.iter().rfind(|p| p.key && p.time <= goal);
        let expected = expected.or(film.pictures.first());
        let found = some(&file, &film.bytes, 0, seconds, 1).0;
        assert_eq!(found.first(), expected, "{seconds}");
    }
}

#[test]
fn what_was_measured_without_a_new_start_is_forgotten() {
    let shape = Shape {
        seconds: 60,
        size: |number| if number % 50 == 0 { 3000 } else { 500 },
        ..SHAPE
    };
    // Three recordings, and an index of the second one with the times of its own clock.
    let mut film = film(shape);
    let mut parts = [0; 2];
    for part in &mut parts {
        *part = film.pictures.len();
        append(&mut film, shape, 0);
    }
    let all = film.clone().pictures;
    film.pictures.drain(parts[1]..);
    film.pictures.drain(..parts[0]);
    let mut film = film.indexed(|_, _| {});
    let ahead = film.pictures[0].offset - all[parts[0]].offset;
    film.pictures = all;
    let second = film.pictures[parts[0]].offset + ahead;
    // The other one that comes from the start can be anywhere by then.
    for passed in [0, parts[0] / 2, parts[0] + 9] {
        let file = open(&film.bytes);
        let mut early = file.seek(0, 0.).unwrap();
        let mut pictures = Vec::new();
        // A cursor that begins in the middle learns when the third one starts, but by a
        // clock that is not that of the film.
        let mut late = file.seek(0, 30.).unwrap();
        assert!(go_on(&file, &mut late, &film.bytes, 1).0[0].offset > second);
        pictures.extend(go_on(&file, &mut early, &film.bytes, passed).0);
        go_on(&file, &mut late, &film.bytes, usize::MAX);
        // Whoever comes from the start knows better.
        pictures.extend(go_on(&file, &mut early, &film.bytes, usize::MAX).0);
        assert_eq!(pictures.len(), film.pictures.len());
        let keys = pictures.iter().filter(|picture| picture.key);
        assert!(keys.is_sorted_by_key(|key| key.time), "after {passed}");
        let end = pictures.last().unwrap().time / (1000 * MILLI);
        assert!((179..=181).contains(&end), "{end} after {passed}");
        // And so does everyone who comes later.
        let found = read(&file, &film.bytes, 0, 150.);
        assert!((740..=800).contains(&found.len()), "after {passed}");
        assert!(pictures.ends_with(&found), "after {passed}");
    }
}

#[test]
fn a_seek_right_before_a_new_start_goes_on_behind_it() {
    // The second recording can begin with either.
    for (seconds, sound) in [(60, true), (60, false), (20, true), (20, false)] {
        let shape = Shape {
            seconds,
            size: |number| if number % 50 == 0 { 3000 } else { 500 },
            ..SHAPE
        };
        // An independent picture is the last tag of the first one.
        let mut film = film(shape);
        film.picture(seconds * 1000, true, 3000);
        let count = film.pictures.len();
        let mut film = film.indexed(|_, _| {});
        if !sound {
            film.picture(0, false, 50);
        }
        film.packet(0, 0, 50);
        append(&mut film, shape, 20);
        let place = film.pictures[count - 1].offset;
        let (known, new) = (open(&film.bytes), open(&film.bytes));
        read(&known, &film.bytes, 0, 0.);
        for (file, is_known) in [(known, true), (new, false)] {
            if !is_known && sound && seconds < 30 {
                // Sound can be this far behind its pictures, so nobody can tell yet.
                continue;
            }
            let found = read(&file, &film.bytes, 0, f64::from(seconds) + 0.09);
            assert_eq!(found[0].offset, place);
            assert_eq!(found.len(), film.pictures.len() - count + 1);
            let keys = found.iter().filter(|picture| picture.key);
            assert!(keys.is_sorted_by_key(|key| key.time), "{seconds} {sound}");
            let end = found.last().unwrap().time / (1000 * MILLI);
            assert!(end.abs_diff(2 * i64::from(seconds)) <= 1, "{end}");
        }
    }
}

/// Every packet of pictures with the parts in front of it.
fn packets(samples: &[Sample], bytes: &[u8]) -> Vec<Vec<u8>> {
    let whole = samples.chunk_by(|sample, _| sample.more);
    let data = |sample: &Sample| bytes[sample.offset as usize..][..sample.size as usize].to_vec();
    whole
        .map(|parts| parts.iter().flat_map(data).collect())
        .collect()
}

#[test]
fn a_new_configuration_comes_in_front_of_the_next_independent_picture() {
    let film = joined(OTHER, AAC);
    let file = open(&film.bytes);
    let headers = b"\0\0\0\x04\x67\x64\0\x07\0\0\0\x03\x68\xef\x07";
    let samples = read(&file, &film.bytes, 0, 0.);
    let count = film.pictures.len();
    assert_eq!(samples.len(), count + 4);
    let found = packets(&samples, &film.bytes);
    assert_eq!(found.len(), count);
    for (number, packet) in found.iter().enumerate() {
        assert_eq!(packet.starts_with(headers), number == count / 2, "{number}");
    }
    // All parts have the time and the key of the picture.
    let parts = samples.iter().filter(|sample| sample.more);
    let picture = &film.pictures[count / 2];
    assert!(
        parts
            .clone()
            .all(|part| part.key && part.time == picture.time)
    );
    assert_eq!(parts.count(), 4);
    // Behind that, the first picture after a seek needs it too, and before that none.
    for (seconds, new) in [(12.2, true), (20., true), (3., false)] {
        let samples = read(&file, &film.bytes, 0, seconds);
        let first = &packets(&samples, &film.bytes)[0];
        assert_eq!(first.starts_with(headers), new, "{seconds}");
    }
}

#[test]
fn a_configuration_that_comes_again_changes_nothing() {
    let film = joined(AVCC, &[0x11, 0x90, 0x56, 0xe5, 0]);
    let file = open(&film.bytes);
    assert!(read(&file, &film.bytes, 0, 0.) == film.pictures);
    assert_eq!(read(&file, &film.bytes, 1, 0.).len(), film.sound.len());
}

#[test]
fn sound_that_the_decoder_cannot_go_on_with_is_left_out() {
    let mut film = joined(AVCC, SLOWER);
    let count = film.sound.len();
    film.configure(12_000, AVCC, AAC);
    append(
        &mut film,
        Shape {
            seconds: 1,
            ..SHAPE
        },
        12_000,
    );
    let file = open(&film.bytes);
    let sound = read(&file, &film.bytes, 1, 0.);
    let first = film.sound[..count / 2].iter();
    let expected: Vec<_> = first
        .chain(&film.sound[count..])
        .map(|s| s.offset)
        .collect();
    assert_eq!(sound.iter().map(|s| s.offset).collect::<Vec<_>>(), expected);
    // Pictures with another size of their units are just as strange.
    let mut short = AVCC.to_vec();
    short[4] = 0xfd;
    let film = joined(&short, AAC);
    let file = open(&film.bytes);
    let pictures = read(&file, &film.bytes, 0, 0.);
    assert!(pictures == film.pictures[..film.pictures.len() / 2]);
}

#[test]
fn damage_costs_only_the_tags_that_it_hit() {
    let film = film(SHAPE);
    let hit = film.pictures[130].offset as usize;
    for (from, noise) in [
        (hit - 16, &[0; 40][..]),
        (hit - 12, &[0xff; 200]),
        (hit - 3, &[9; 30]),
        (hit - 15, &[0xff; 3]),
        (hit + 100, b"\x09\0\0\x20\0\0\0\0\0\0\0\x17\x01"),
    ] {
        let mut bytes = film.bytes.clone();
        bytes[from..from + noise.len()].copy_from_slice(noise);
        let file = open(&bytes);
        let left = read(&file, &bytes, 0, 0.);
        assert!(left.len() + 2 >= film.pictures.len(), "{}", left.len());
        assert_eq!(left.last(), film.pictures.last());
        assert_eq!(some(&file, &bytes, 0, 9., 1).0[0], film.pictures[200]);
        let sound = read(&file, &bytes, 1, 0.);
        assert!(sound.len() + 3 >= film.sound.len(), "{}", sound.len());
        assert_eq!(
            sound.last().unwrap().offset,
            film.sound.last().unwrap().offset
        );
    }
}

#[test]
fn a_file_that_was_cut_off_plays_until_there() {
    let film = film(SHAPE);
    for end in [20_000, 20_050, 30_001, film.bytes.len() - 1] {
        let bytes = &film.bytes[..end];
        let file = open(bytes);
        let whole = |sample: &&Sample| sample.offset + u64::from(sample.size) <= end as u64;
        let expected: Vec<_> = film.pictures.iter().filter(whole).copied().collect();
        assert!(read(&file, bytes, 0, 0.) == expected);
        let last = expected.last().unwrap().time as f64 / 1e9;
        let end = file.about().duration;
        assert!((last..last + 0.1).contains(&end), "{end} for {last}");
    }
}

#[test]
fn locked_and_unknown_files_are_declined() {
    let film = film(SHAPE);
    let locked = |kind: u8, body: &[u8]| [&film.bytes[..], &tag(kind | 0x20, 100, body)].concat();
    assert!(file::open_only(&locked(PICTURE, &[0x27, 1, 0, 0, 0, 9])).is_none());
    assert!(file::open_only(&locked(SOUND, &[0xaf, 1, 9])).is_none());
    // Pictures of a codec that nobody knows, or without what describes them.
    for body in [
        &[0x18, 1, 2, 3][..],
        &[0x19, 1, 2, 3],
        &[0x1d, 1, 0, 0, 0, 3],
        b"\x91vvc1abc",
        &[0x17, 1, 0, 0, 0, 3],
        &[0x12, 1, 2, 3],
        b"\x91vp09abc",
    ] {
        let sound = tag(SOUND, 0, &[&[0x2f][..], &tone()].concat());
        let bytes = [HEAD, &tag(PICTURE, 0, body), &sound].concat();
        assert!(file::open_only(&bytes).is_none(), "{body:?}");
    }
    // Nothing to play at all.
    for bytes in [
        HEAD.to_vec(),
        [HEAD, &tag(18, 0, &note(&[]))].concat(),
        [HEAD, &[0; 500]].concat(),
    ] {
        assert!(file::open_only(&bytes).is_none());
    }
}

#[test]
fn sound_that_nobody_knows_is_listed_without_a_name() {
    let mut film = Film::new();
    film.configure(0, AVCC, &[]);
    for number in 0..50 {
        film.picture(number * 40, number == 0, 100);
        film.add(SOUND, number * 40, b"\x91xyzwabc");
    }
    let file = open(&film.bytes);
    let [pictures, sound] = &file.about().tracks[..] else {
        panic!("two tracks");
    };
    assert_eq!(
        (pictures.codec, sound.codec, sound.kind),
        ("h264", "", Kind::Audio)
    );
    assert!(file.seek(1, 0.).is_none());
    assert!(read(&file, &film.bytes, 0, 0.) == film.pictures);
}

#[test]
fn tags_without_a_picture_or_sound_change_nothing() {
    let plain = film(SHAPE);
    let mut film = Film::new();
    film.configure(0, AVCC, AAC);
    let nothing: [(u8, &[u8]); 9] = [
        (PICTURE, &[]),
        (SOUND, &[]),
        (PICTURE, &[0x17, 2, 0, 0, 0]),
        (PICTURE, &[0x17, 1, 0, 0, 0]),
        (PICTURE, &[0x57, 0]),
        (SOUND, &[0xaf, 1]),
        (SOUND, &[0xaf]),
        (18, &[2, 0, 1, b'x']),
        (15, &[0; 20]),
    ];
    for (kind, body) in nothing {
        film.add(kind, 0, body);
    }
    append(&mut film, SHAPE, 0);
    for (kind, body) in nothing {
        film.add(kind, 12_000, body);
    }
    let file = open(&film.bytes);
    assert!(read(&file, &film.bytes, 0, 0.) == film.pictures);
    assert!(read(&file, &film.bytes, 1, 0.) == film.sound);
    assert_eq!(file.about().duration, open(&plain.bytes).about().duration);
}

#[test]
fn a_film_begins_with_its_first_independent_picture() {
    let mut film = Film::new();
    film.configure(0, AVCC, AAC);
    for number in 0..100 {
        film.picture(number * 40, number % 30 == 10, 100);
    }
    let file = open(&film.bytes);
    assert_eq!(file.about().origin, 0.48);
    let first = &film.pictures[10..];
    assert!(read(&file, &film.bytes, 0, 0.) == first);
    assert!(read(&file, &film.bytes, 0, 0.6) == first);
    // Without any, a decoder may make something of the rest.
    let mut film = Film::new();
    film.configure(0, AVCC, AAC);
    for number in 0..100 {
        film.picture(number * 40, false, 100);
    }
    film.packet(0, 0, 50);
    let file = open(&film.bytes);
    assert!(read(&file, &film.bytes, 0, 2.) == film.pictures);
}

#[test]
fn a_single_independent_picture_is_found_from_everywhere() {
    let film = film(Shape {
        seconds: 100,
        group: u32::MAX,
        size: |_| 1000,
        ..SHAPE
    });
    let file = open(&film.bytes);
    for seconds in [0.2, 50., 99.] {
        let (found, reads) = some(&file, &film.bytes, 0, seconds, 1);
        assert_eq!(found[0], film.pictures[0]);
        // Everything up to there, and little of it twice.
        let bytes: usize = reads.iter().map(|read| read.size).sum();
        let needed = (seconds * 25_000.) as usize;
        assert!(bytes < needed + 700_000, "{bytes} for {needed}");
    }
}

#[test]
fn sound_that_comes_long_before_its_pictures_is_found() {
    // The first tags show how long.
    let film = film(Shape {
        seconds: 60,
        lead: 1500,
        ..SHAPE
    });
    for film in [film.clone(), film.indexed(|_, _| {})] {
        let file = open(&film.bytes);
        for seconds in [0., 4.1, 20.3, 44.4, 59.] {
            check_seek(&film, &file, seconds);
        }
    }
    // They do not show it.
    let mut film = super::tests::film(Shape {
        seconds: 4,
        ..SHAPE
    });
    let count = film.sound.len() as u64;
    let mut packet = count;
    for number in 100..1500 {
        while packet * 1024 / 48 < u64::from(number) * 40 + 900 {
            film.packet(0, packet, 70);
            packet += 1;
        }
        film.picture(number * 40, number % 50 == 0, 200);
    }
    for film in [film.clone(), film.indexed(|_, _| {})] {
        let file = open(&film.bytes);
        for seconds in [8.5, 20.3, 44.4] {
            check_seek(&film, &file, seconds);
        }
    }
}

#[test]
fn a_pause_in_the_sound_does_no_harm() {
    let mut film = Film::new();
    film.configure(0, AVCC, AAC);
    let mut packet = 0;
    for number in 0..2000_u32 {
        film.picture(number * 40, number % 50 == 0, 150);
        while packet * 1024 / 48 < u64::from(number) * 40 {
            // Nothing to hear between the seconds 20 and 50.
            if !(937..2344).contains(&packet) {
                film.packet(0, packet, 70);
            }
            packet += 1;
        }
    }
    let file = open(&film.bytes);
    for seconds in [10., 30., 49.9, 60.] {
        let (sound, reads) = some(&file, &film.bytes, 1, seconds, 1);
        let time = sound[0].time as f64 / 1e9;
        let expected = if (20. ..50.).contains(&seconds) {
            50.
        } else {
            seconds - 0.1
        };
        assert!((time - expected).abs() < 0.05, "{time} for {seconds}");
        assert!(reads.len() < 60, "{}", reads.len());
    }
}

/// A frame of MP3 in mono: 32 kbit/s at 48 kHz, so 96 bytes for 24 ms.
fn tone() -> Vec<u8> {
    let mut frame = vec![0; 96];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x14, 0xc0]);
    frame
}

#[test]
fn a_tag_with_several_frames_becomes_several_packets() {
    let mut film = Film::new();
    for number in 0..20 {
        film.add(
            SOUND,
            number * 72,
            &[&[0x2e][..], &tone().repeat(3)].concat(),
        );
    }
    let file = open(&film.bytes);
    let about = file.about();
    assert_eq!((about.origin, about.duration), (0., 1.44));
    let sound = read(&file, &film.bytes, 0, 0.);
    assert_eq!(sound.len(), 60);
    for (number, sample) in sound.iter().enumerate() {
        let time = number as i64 * 24 * MILLI;
        assert_eq!(
            (sample.time, sample.duration, sample.size),
            (time, 24_000_000, 96)
        );
        let data = &film.bytes[sample.offset as usize..];
        assert!(data.starts_with(&[0xff, 0xfb]));
    }
    // A seek can begin within a tag.
    let from = read(&file, &film.bytes, 0, 0.7)[0].time;
    assert_eq!(from, 600 * MILLI);
}

#[test]
fn what_a_decoder_of_opus_throws_away_lies_before_the_start() {
    let head = b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\0\0\0";
    let mut film = Film::new();
    film.add(SOUND, 0, &[&b"\x90Opus"[..], head].concat());
    for number in 0..100 {
        film.add(SOUND, number * 20, b"\x91Opus\xfcabcdef");
    }
    let file = open(&film.bytes);
    let about = file.about();
    let sound = &about.tracks[0];
    assert_eq!(
        (sound.codec, sound.channels, sound.sample_rate),
        ("opus", 2, 48_000)
    );
    assert_eq!(sound.config, head);
    // 312 samples.
    assert_eq!(about.origin, 0.0065);
    assert!((about.duration - 1.9935).abs() < 1e-9);
    let first = read(&file, &film.bytes, 0, 0.)[0];
    assert_eq!((first.time, first.duration, first.size), (0, 20_000_000, 7));
}

#[test]
fn tracks_of_the_same_kind_are_told_apart_by_their_number() {
    let mut film = Film::new();
    film.configure(0, AVCC, AAC);
    let other = |packet: u8, track: u8, data: &[u8]| {
        [&[0x95, packet], &b"mp4a"[..], &[track], data].concat()
    };
    film.add(SOUND, 0, &other(0, 1, SLOWER));
    for number in 0..100 {
        film.picture(number * 40, number % 25 == 0, 100);
        film.packet(0, number.into(), 60);
        film.add(SOUND, number * 40, &other(1, 1, &[number as u8; 33]));
    }
    let file = open(&film.bytes);
    let tracks: Vec<_> = file
        .about()
        .tracks
        .iter()
        .map(|t| (t.codec, t.sample_rate, t.enabled))
        .collect();
    assert_eq!(
        tracks,
        [
            ("h264", 0, true),
            ("aac", 48_000, true),
            ("aac", 44_100, false)
        ]
    );
    assert_eq!(read(&file, &film.bytes, 1, 0.).len(), 100);
    let other = read(&file, &film.bytes, 2, 0.);
    assert_eq!(other.len(), 100);
    assert!(other.iter().all(|sample| sample.size == 33));
}

/// A film of a second with one codec, by the tag with its configuration and that of a
/// packet.
fn single(kind: u8, config: &[u8], packet: &[u8], notes: &[(&str, Vec<u8>)]) -> Track {
    let mut film = Film::new();
    if !config.is_empty() {
        film.add(kind, 0, config);
    }
    for number in 0..25 {
        film.add(kind, number * 40, packet);
    }
    let film = film.noted(notes);
    let file = open(&film.bytes);
    assert_eq!(read(&file, &film.bytes, 0, 0.).len(), 25);
    file.about().tracks[0].clone()
}

#[test]
fn sound_is_described_as_in_other_formats() {
    let info = |head: &[u8]| {
        let mut info = vec![0; 34];
        info[10..14].copy_from_slice(&[0x0b, 0xb8, 0x02, 0xf0]);
        [head, &info].concat()
    };
    let flac = info(&[]);
    let packet = b"\x91fLaC\xff\xf8\xc9\x18\0abc";
    let dolby = [
        &b"\x91ac-3"[..],
        &[0x0b, 0x77, 1, 1, 0, 0x40, 0x43, 0xe1],
        &[0; 120],
    ]
    .concat();
    let more = [
        &b"\x91ec-3"[..],
        &[0x0b, 0x77, 0, 15, 0x34, 0x87, 0, 0],
        &[0; 24],
    ]
    .concat();
    let tone = tone();
    /// The configuration and a packet, and what a track has to say of them: the codec, the
    /// rate, the channels and the configuration for a decoder.
    type Check<'a> = (&'a [u8], Vec<u8>, &'a str, u32, u32, &'a [u8]);
    let checks: [Check; 20] = [
        (
            &[0xaf, 0, 0x11, 0x90],
            vec![0xaf, 1, 5],
            "aac",
            48_000,
            2,
            AAC,
        ),
        (
            b"\x90mp4a\x11\x90",
            b"\x91mp4a\x05".to_vec(),
            "aac",
            48_000,
            2,
            AAC,
        ),
        // The first byte is wrong about the rate and the channels.
        (&[], [&[0x2f][..], &tone].concat(), "mp3", 48_000, 1, &[]),
        (&[], [&[0xe2][..], &tone].concat(), "mp3", 48_000, 1, &[]),
        (
            &[],
            [&b"\x91.mp3"[..], &tone].concat(),
            "mp3",
            48_000,
            1,
            &[],
        ),
        (&[], dolby, "ac3", 48_000, 2, &[]),
        (b"\x90ec-3", more, "eac3", 48_000, 2, &[]),
        (
            &info(b"\x90fLaC"),
            packet.to_vec(),
            "flac",
            48_000,
            2,
            &flac,
        ),
        (
            &info(b"\x90fLaC\x80\0\0\x22"),
            packet.to_vec(),
            "flac",
            48_000,
            2,
            &flac,
        ),
        (
            &info(b"\x90fLaCfLaC\x80\0\0\x22"),
            packet.to_vec(),
            "flac",
            48_000,
            2,
            &flac,
        ),
        (&[], vec![0x3f; 20], "pcm_s16le", 44_100, 2, &[]),
        (&[], vec![0x0a; 20], "pcm_s16le", 22_050, 1, &[]),
        (&[], vec![0x05; 20], "pcm_u8", 11_025, 2, &[]),
        (&[], vec![0x72; 20], "pcm_alaw", 8_000, 1, &[]),
        (&[], vec![0x83; 20], "pcm_mulaw", 8_000, 2, &[]),
        (&[], vec![0x52; 65], "nellymoser", 8_000, 1, &[]),
        (&[], vec![0x42; 65], "nellymoser", 16_000, 1, &[]),
        (&[], vec![0x6a; 65], "nellymoser", 22_050, 1, &[]),
        (&[], vec![0xb2; 40], "speex", 16_000, 1, &[]),
        (&[], vec![0x1a; 40], "adpcm_swf", 22_050, 1, &[]),
    ];
    for (config, packet, codec, rate, channels, expected) in checks {
        let track = single(SOUND, config, &packet, &[]);
        assert_eq!((track.kind, track.codec), (Kind::Audio, codec));
        assert_eq!(
            (track.sample_rate, track.channels),
            (rate, channels),
            "{codec}"
        );
        assert_eq!(track.config, expected, "{codec}");
    }
    // FFmpeg writes this number for the other order of the bytes.
    let notes = [("encoder", text("Lavf63.16.100"))];
    assert_eq!(single(SOUND, &[], &[0x0f; 21], &notes).codec, "pcm_s16be");
    assert_eq!(single(SOUND, &[], &[0x3f; 21], &notes).codec, "pcm_s16le");
}

#[test]
fn pictures_are_described_as_in_other_formats() {
    const HVCC: &[u8] = b"\x01\x01\x60\0\0\0\x90\0\0\0\0\0\x1e\xf0\0\xfc\xfd\xf8\xf8\0\0\x0f\x02\xa0\0\x01\0\x18\x40\x01\x0c\x01\xff\xff\x01\x60\0\0\x03\0\x90\0\0\x03\0\0\x03\0\x1e\x95\x98\x09\xa1\0\x01\0\x29\x42\x01\x01\x01\x60\0\0\x03\0\x90\0\0\x03\0\0\x03\0\x1e\xa0\x10\x20\x49\x65\x95\x9a\x49\x32\xbc\x05\xa0\x20\0\0\x03\0\x20\0\0\x03\x03\x01";
    const AV1C: &[u8] = b"\x81\0\x0c\0\x0a\x0b\x02\0\0\x05\x21\xe7\xf6\x60\x17\xc0\x02";
    // A picture of VP9 with 320x180.
    const VP9: &[u8] = b"\x82\x49\x83\x42\0\x13\xf0\x0b\x30\0";
    const VPCC: &[u8] = b"\x01\0\0\0\0\x0b\x82\x02\x02\x02\0\0";
    let with = |head: &[u8], body: &[u8]| [head, body].concat();
    let sorenson = [0x12, 0, 0, 0x84, 0x02, 0x80, 9, 9];
    let vp6 = [0x14, 0x84, 0, 0x36, 20, 40, 20, 40, 1, 1];
    let vp6a = [0x15, 0x84, 0, 0, 9, 0, 0x36, 20, 40, 20, 40, 1, 1];
    let screen = [0x13, 0x31, 0x40, 0x30, 0xb4, 0];
    let screen2 = [0x16, 0x31, 0x40, 0x30, 0xb4, 0];
    let vp8 = b"\x91vp08\x10\x02\0\x9d\x01\x2a\x40\x01\xb4\0\0";
    /// The configuration and a picture, and what a track has to say of them: the codec, the
    /// size and the configuration for a decoder.
    type Check<'a> = (Vec<u8>, Vec<u8>, &'a str, (u32, u32), &'a [u8]);
    let checks: [Check; 13] = [
        (
            with(&[0x17, 0, 0, 0, 0], AVCC),
            vec![0x17, 1, 0, 0, 0, 9],
            "h264",
            (320, 180),
            AVCC,
        ),
        (
            with(b"\x90avc1", AVCC),
            b"\x91avc1\0\0\0\x09".to_vec(),
            "h264",
            (320, 180),
            AVCC,
        ),
        (
            with(&[0x1c, 0, 0, 0, 0], HVCC),
            vec![0x1c, 1, 0, 0, 0, 9],
            "hevc",
            (128, 72),
            HVCC,
        ),
        (
            with(b"\x90hvc1", HVCC),
            b"\x93hvc1\x09".to_vec(),
            "hevc",
            (128, 72),
            HVCC,
        ),
        (
            with(b"\x90av01", AV1C),
            b"\x91av01\x12\0\x09".to_vec(),
            "av1",
            (320, 180),
            AV1C,
        ),
        (
            with(b"\x90vp09", VPCC),
            with(b"\x91vp09", VP9),
            "vp9",
            (320, 180),
            &[],
        ),
        (Vec::new(), with(b"\x91vp09", VP9), "vp9", (320, 180), &[]),
        (Vec::new(), vp8.to_vec(), "vp8", (320, 180), &[]),
        (Vec::new(), sorenson.to_vec(), "flv1", (320, 240), &[]),
        (Vec::new(), vp6.to_vec(), "vp6f", (632, 316), &[0x84]),
        (Vec::new(), vp6a.to_vec(), "vp6a", (632, 316), &[0x84]),
        (Vec::new(), screen.to_vec(), "flashsv", (320, 180), &[]),
        (Vec::new(), screen2.to_vec(), "flashsv2", (320, 180), &[]),
    ];
    for (config, packet, codec, size, expected) in checks {
        let track = single(PICTURE, &config, &packet, &[]);
        assert_eq!((track.kind, track.codec), (Kind::Video, codec));
        assert_eq!((track.width, track.height), size, "{codec}");
        assert_eq!(
            (track.config.as_slice(), track.rate),
            (expected, 25.),
            "{codec}"
        );
        if codec == "vp9" {
            assert_eq!(track.records, [(*b"vpcC", VPCC.to_vec())]);
        }
    }
    // A screen that shows more than usual comes with the pictures of the enhanced form.
    let config = [
        ("colorPrimaries", number(9.)),
        ("transferCharacteristics", number(16.)),
        ("matrixCoefficients", number(9.)),
    ];
    let light = [("maxCLL", number(1000.)), ("maxFall", number(400.))];
    let colors = [("colorConfig", object(&config)), ("hdrCll", object(&light))];
    let mut film = Film::new();
    film.add(PICTURE, 0, &with(b"\x90hvc1", HVCC));
    let note = [text("colorInfo"), object(&colors)].concat();
    film.add(PICTURE, 0, &with(b"\xd4hvc1", &note));
    for number in 0..10 {
        film.add(PICTURE, number * 40, b"\x93hvc1\x09");
    }
    let file = open(&film.bytes);
    let track = &file.about().tracks[0];
    assert_eq!(track.color, Some([9, 16, 9, 0]));
    assert_eq!(track.records, [(*b"clli", vec![3, 0xe8, 1, 0x90])]);
    assert_eq!(read(&file, &film.bytes, 0, 0.).len(), 10);
    // The size in the notes counts if the pictures do not tell.
    let notes = [("width", number(640.)), ("height", number(360.))];
    let plain = [0x12, 0, 0, 0x84, 3, 0x80, 0, 0, 0];
    let track = single(PICTURE, &[], &plain, &notes);
    assert_eq!((track.width, track.height), (640, 360));
}

#[test]
fn the_rate_is_that_of_the_notes_if_the_pictures_agree() {
    let rate = |step: fn(u32) -> u32, stated: f64| {
        let mut film = Film::new();
        film.configure(0, AVCC, AAC);
        for number in 0..60 {
            film.picture(step(number), number == 0, 100);
        }
        let film = film.noted(&[("framerate", number(stated))]);
        open(&film.bytes).about().tracks[0].rate
    };
    let ntsc = 24_000. / 1001.;
    let step = |number: u32| (f64::from(number) * 1001. / 24.).round() as u32;
    assert_eq!(rate(step, ntsc), ntsc);
    assert!((rate(step, 1000.) - ntsc).abs() < 0.01);
    assert!((rate(|number| number * 100, 25.) - 10.).abs() < 0.01);
}

#[test]
fn a_kind_that_the_notes_announce_is_waited_for() {
    // The sound begins after two seconds of long pictures.
    let mut film = Film::new();
    film.configure(0, AVCC, &[]);
    for number in 0..200_u64 {
        film.picture(number as u32 * 40, number % 50 == 0, 9000);
        if number == 50 {
            film.add(SOUND, 2000, &[&[0xaf, 0], AAC].concat());
        }
        if number >= 50 {
            film.packet(2000, number - 50, 60);
        }
    }
    let kinds = |film: &Film| {
        let (file, reads) = opened(&film.bytes);
        let tracks = file.about().tracks.iter().map(|track| track.codec);
        (tracks.collect::<Vec<_>>(), reads.len())
    };
    // The header says that there is sound. One read more has it, and one has the end.
    assert_eq!(kinds(&film), (vec!["h264", "aac"], 3));
    let silent = film.clone().noted(&[("hasAudio", vec![1, 0])]);
    assert_eq!(kinds(&silent), (vec!["h264"], 2));
}

/// Pictures for twenty seconds, with sound from the twelfth on. The first read ends long
/// before that.
fn late(configure: impl Fn(&mut Film), sound: impl Fn(&mut Film, u32)) -> Film {
    let mut film = Film::new();
    configure(&mut film);
    let mut packet = 0;
    for number in 0..500 {
        film.picture(number * 40, number % 50 == 0, 2_000);
        while number >= 300 && packet * 24 < (number - 299) * 40 {
            sound(&mut film, packet);
            packet += 1;
        }
    }
    film
}

#[test]
fn sound_can_begin_long_after_the_pictures() {
    // Most programs put its configuration at the start.
    let film = late(
        |film| film.configure(0, AVCC, AAC),
        |film, packet| film.packet(12_000, packet.into(), 60),
    );
    let file = open(&film.bytes);
    assert!(read(&file, &film.bytes, 0, 0.) == film.pictures);
    for seconds in [0., 5., 11.9, 12.] {
        assert!(read(&file, &film.bytes, 1, seconds) == film.sound);
    }
    for seconds in [12.5, 15., 19.9] {
        check_seek(&film, &file, seconds);
    }
}

#[test]
fn sound_without_a_configuration_is_waited_for_if_the_notes_name_it() {
    let film = late(
        |film| film.configure(0, AVCC, &[]),
        |film, packet| {
            film.add(
                SOUND,
                12_000 + packet * 24,
                &[&[0x2e][..], &tone()].concat(),
            )
        },
    );
    let film = film.noted(&[("audiocodecid", number(2.))]);
    let file = open(&film.bytes);
    assert_eq!(file.about().tracks[1].codec, "mp3");
    let sound = read(&file, &film.bytes, 1, 0.);
    assert_eq!((sound.len(), sound[0].time), (334, 12_000 * MILLI));
    // One that never comes only keeps everybody waiting for so long.
    let mut silent = Film::new();
    silent.configure(0, AVCC, &[]);
    for number in 0..5_000 {
        silent.picture(number * 40, number % 50 == 0, 1_000);
    }
    let silent = silent.noted(&[("audiocodecid", number(2.))]);
    let (file, reads) = opened(&silent.bytes);
    assert_eq!(file.about().tracks.len(), 1);
    let start: usize = reads.iter().map(|read| read.size).sum();
    assert!(start < 1_200_000, "{start}");
}

#[test]
fn damaged_files_never_panic_or_run_away() {
    let shape = Shape {
        seconds: 3,
        group: 20,
        size: |_| 30,
        ..SHAPE
    };
    let mut film = film(shape);
    film.configure(0, OTHER, AAC);
    append(
        &mut film,
        Shape {
            seconds: 1,
            ..shape
        },
        0,
    );
    let good = film.indexed(|_, _| {}).stated(4.).bytes;
    let exercise = |bytes: &[u8]| {
        let Some(file) = file::open_only(bytes) else {
            return;
        };
        let about = file.about();
        assert!(about.duration.is_finite() && about.origin.is_finite());
        for index in 0..about.tracks.len() {
            for seconds in [0., 3.1] {
                let Some(mut cursor) = file.seek(index, seconds) else {
                    continue;
                };
                let mut steps = 0;
                loop {
                    steps += 1;
                    assert!(steps < 5000);
                    match file.next(&mut cursor) {
                        Step::Read { offset, count } => {
                            cursor.provide(&bytes[offset as usize..][..count]);
                        }
                        Step::Done(Some(sample)) => {
                            let end = sample.offset + u64::from(sample.size);
                            assert!(end <= bytes.len() as u64);
                        }
                        Step::Done(None) => break,
                    }
                }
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
