use super::*;
use crate::file::multiplex::pes::tests::{packet, time};
use crate::file::multiplex::tests::{
    FRAME, PPS, SPS, Shown, ac3, avc, begin, mp2, mpeg2, open, opening, reach, read, times,
};
use crate::file::{self, File, Opening, Packing};

/// When the first picture is decoded.
const START: i64 = 45_000;
/// The kinds of the pictures in a group, and their turns. One that others need is shown
/// after the two behind it, which nobody needs.
const GROUP: [(u8, u16); 12] = [
    (1, 2),
    (3, 0),
    (3, 1),
    (2, 5),
    (3, 3),
    (3, 4),
    (2, 8),
    (3, 6),
    (3, 7),
    (2, 11),
    (3, 9),
    (3, 10),
];
const TURN: i64 = GROUP.len() as i64 * FRAME;
/// Bytes of a stream in one packet.
const ROOM: usize = 700;

const END: [u8; 4] = [0, 0, 1, 0xb9];

/// The start of a pack, filled up by one byte.
fn pack() -> Vec<u8> {
    b"\0\0\x01\xba\x44\0\x04\0\x04\x01\x01\x89\xc3\xf9\xff".to_vec()
}

/// The same as MPEG-1 has it.
fn old_pack() -> Vec<u8> {
    b"\0\0\x01\xba\x21\0\x01\0\x01\x80\x1b\x91".to_vec()
}

/// A packet in the form of MPEG-1.
fn old_packet(id: u8, present: Option<u64>, decode: Option<u64>, data: &[u8]) -> Vec<u8> {
    let mut fields = vec![0xff, 0x60, 0x20];
    match (present, decode) {
        (Some(present), Some(decode)) => {
            fields.extend([time(3, present), time(1, decode)].concat());
        }
        (Some(present), None) => fields.extend(time(2, present)),
        _ => fields.push(0x0f),
    }
    let [high, low] = ((fields.len() + data.len()) as u16).to_be_bytes();
    [&[0, 0, 1, id, high, low], &fields[..], data].concat()
}

/// Something else that a decoder does not need: how large its buffers are, and what fills up
/// the rest of a sector.
fn other(id: u8) -> Vec<u8> {
    [&[0, 0, 1, id, 0, 12][..], &[0xff; 12]].concat()
}

/// Makes a packet of its number, its times and its bytes.
type Packets = fn(u8, Option<u64>, Option<u64>, &[u8]) -> Vec<u8>;

/// How a disc differs from the usual one.
#[derive(Clone, Copy)]
struct Way {
    /// How the sound is numbered, and what stands in front of it in each packet.
    sound: (u8, &'static [u8]),
    /// Makes a frame of the sound, and says how long it lasts.
    frame: (fn(u8) -> Vec<u8>, i64),
    /// Makes a picture by its kind, its turn and its size.
    picture: fn(u8, u16, usize) -> Vec<u8>,
    pack: fn() -> Vec<u8>,
    packet: Packets,
}

const USUAL: Way = Way {
    sound: (PRIVATE, &[0x80, 1, 0, 1]),
    frame: (ac3, 2880),
    picture: mpeg2,
    pack,
    packet,
};

/// The packs of a disc, and what a decoder gets of its streams.
#[derive(Clone, Default)]
struct Disc {
    packs: Vec<Vec<u8>>,
    pictures: Vec<Shown>,
    sound: Vec<Shown>,
}

/// So many groups of pictures. Only the first one of a group states its times.
fn record(way: &Way, groups: i64, start: i64) -> Disc {
    let mut made = Disc::default();
    let clock = |time: i64| Some(time as u64);
    let store = |packets: &[Vec<u8>]| [&(way.pack)()[..], &packets.concat()].concat();
    let (mut heard, mut number) = (start + FRAME, 0_u8);
    for group in 0..groups {
        let begin = start + group * TURN;
        let mut stream = Vec::new();
        for (index, &(kind, turn)) in GROUP.iter().enumerate() {
            let size = if kind == 1 { 3000 } else { 400 + 10 * index };
            let bytes = (way.picture)(kind, turn, size);
            stream.extend(&bytes);
            made.pictures.push(Shown {
                time: begin + (i64::from(turn) + 1) * FRAME,
                duration: FRAME as u64,
                key: kind == 1,
                bytes,
            });
        }
        let mut packs = Vec::new();
        for (index, part) in stream.chunks(ROOM).enumerate() {
            let first = index == 0;
            let present = clock(begin + 3 * FRAME).filter(|_| first);
            let decode = clock(begin).filter(|_| first);
            packs.push(store(&[(way.packet)(0xe0, present, decode, part)]));
        }
        // The frames of the sound begin wherever they like.
        let mut stream = Vec::new();
        while heard < begin + TURN + FRAME {
            let bytes = (way.frame.0)(number);
            stream.push((heard, bytes.clone()));
            made.sound.push(Shown {
                time: heard,
                duration: way.frame.1 as u64,
                key: true,
                bytes,
            });
            heard += way.frame.1;
            number = number.wrapping_add(1);
        }
        let bytes = stream
            .iter()
            .flat_map(|(_, bytes)| bytes)
            .copied()
            .collect::<Vec<_>>();
        let size = stream[0].1.len();
        for (index, part) in bytes.chunks(ROOM).enumerate() {
            let first = stream.get((index * ROOM).div_ceil(size));
            let time = first.and_then(|(time, _)| clock(*time));
            let data = [way.sound.1, part].concat();
            let packet = (way.packet)(way.sound.0, time, None, &data);
            packs.insert((2 * index + 1).min(packs.len()), store(&[packet]));
        }
        made.packs.extend(packs);
    }
    made
}

fn contents(bytes: &[u8]) -> (File, Vec<Shown>, Vec<Shown>) {
    let file = open(bytes);
    let [pictures, sound] = [0, 1].map(|track| read(&file, bytes, track, 0.));
    (file, pictures, sound)
}

fn assert_same(found: &[Shown], expected: &[Shown]) {
    assert_eq!(times(found), times(expected));
    for (index, (one, other)) in found.iter().zip(expected).enumerate() {
        assert_eq!(one, other, "packet {index}");
    }
}

fn codecs(file: &File) -> Vec<&'static str> {
    file.about()
        .tracks
        .iter()
        .map(|track| track.codec)
        .collect()
}

#[test]
fn a_disc_comes_apart_into_its_streams() {
    let made = record(&USUAL, 6, START);
    let bytes = [&made.packs.concat()[..], &END].concat();
    let (file, pictures, sound) = contents(&bytes);
    assert_eq!(file.format(), "mpeg");
    let about = file.about();
    let [picture, tone] = &about.tracks[..] else {
        panic!("{} tracks", about.tracks.len());
    };
    assert_eq!((picture.kind, picture.codec), (Kind::Video, "mpeg2video"));
    assert_eq!(
        (picture.width, picture.height, picture.rate),
        (720, 576, 25.)
    );
    assert_eq!((picture.aspect, picture.scale), ((16, 15), SCALE));
    let config = b"\0\0\x01\xb3\x2d\x02\x40\x23\xff\xff\xe0\x18\0\0\x01\xb5\x14\x8a\0\x01\0\0";
    assert_eq!(picture.config, config);
    assert_eq!((tone.kind, tone.codec), (Kind::Audio, "ac3"));
    assert_eq!((tone.sample_rate, tone.channels), (48_000, 1));
    assert_eq!([&picture.packing, &tone.packing], [&Packing::Plain; 2]);
    // The first two pictures need some that are not here, and the sound begins with the
    // first of them.
    assert_eq!(about.origin, (START + FRAME) as f64 / 90_000.);
    let end = made.sound.last().unwrap().time + 2880;
    assert_eq!(about.duration, (end - START - FRAME) as f64 / 90_000.);
    // Hardly any picture says when it is shown.
    assert_same(
        &pictures,
        &[&made.pictures[..1], &made.pictures[3..]].concat(),
    );
    assert_same(&sound, &made.sound);
}

#[test]
fn only_a_host_without_another_reader_gets_one() {
    let bytes = record(&USUAL, 2, START).packs.concat();
    let hosts: [fn(&mut Opening); 3] = [|_| (), Opening::alone, Opening::equipped];
    for tell in hosts {
        let mut opening = Opening::new(bytes.len() as u64);
        tell(&mut opening);
        assert!(file::finish(opening, &bytes).is_none());
    }
    assert!(!file::is_known(&bytes));
}

#[test]
fn recorders_and_older_discs_have_other_sound() {
    // Nothing in front of the frames, or MPEG sound with a number of its own.
    let ways = [
        (
            Way {
                sound: (PRIVATE, &[]),
                ..USUAL
            },
            "ac3",
        ),
        (
            Way {
                sound: (0xc0, &[]),
                frame: (mp2, 2160),
                ..USUAL
            },
            "mp2",
        ),
    ];
    for (way, codec) in ways {
        let mut made = record(&way, 4, START);
        let (file, _, sound) = contents(&made.packs.concat());
        assert_eq!(codecs(&file), ["mpeg2video", codec]);
        assert_same(&sound, &made.sound);
        // The first packet begins in the middle of a frame, like all others but one.
        made.packs.remove(1);
        let (file, _, sound) = contents(&made.packs.concat());
        assert_eq!(codecs(&file), ["mpeg2video", codec]);
        assert_same(&sound, &made.sound[made.sound.len() - sound.len()..]);
        assert!(sound.len() + 6 >= made.sound.len());
    }
}

#[test]
fn plain_sound_of_a_dvd_is_ready_to_play() {
    // Each sample of the two channels has the number of its moment.
    let moments = 0..48_000 * 3 / 2_u32;
    let samples: Vec<u8> = moments.flat_map(u32::to_be_bytes).collect();
    let time = |moment: usize| START + (moment as i64 * 90_000 + 24_000) / 48_000;
    let mut made = record(&USUAL, 3, START);
    let share = samples.len() / 700 / made.packs.len() + 1;
    let mut packets = samples.chunks(700).enumerate().map(|(index, part)| {
        let first = index * 175;
        // The time is that of the next unit of 80, and the header says how far it is.
        let unit = first.next_multiple_of(80);
        let [high, low] = (4 + 4 * (unit - first) as u16).to_be_bytes();
        let data = [&[0xa1, 7, high, low, 0, 1, 0x80], part].concat();
        packet(PRIVATE, Some(time(unit) as u64), None, &data)
    });
    for pack in &mut made.packs {
        pack.extend(packets.by_ref().take(share).flatten());
    }
    // This one has other samples, which would be noise.
    let strange = [&[0xa1, 7, 0, 4, 0, 0x11, 0x80][..], &[7; 80]].concat();
    made.packs[9].extend(packet(PRIVATE, None, None, &strange));
    let bytes = made.packs.concat();
    let file = open(&bytes);
    assert_eq!(codecs(&file), ["mpeg2video", "ac3", "pcm_s16be"]);
    let track = &file.about().tracks[2];
    assert_eq!((track.sample_rate, track.channels), (48_000, 2));
    for seconds in [0., 1.] {
        let blocks = read(&file, &bytes, 2, seconds);
        let heard: Vec<u8> = blocks
            .iter()
            .flat_map(|block| &block.bytes)
            .copied()
            .collect();
        assert!(samples.ends_with(&heard));
        let mut moment = (samples.len() - heard.len()) / 4;
        let goal = START.max((seconds * 90_000.) as i64);
        assert!((0..10_000).contains(&(goal - time(moment))), "{moment}");
        for block in &blocks {
            assert_eq!(block.time, time(moment));
            moment += block.bytes.len() / 4;
        }
    }
}

#[test]
fn a_video_cd_has_the_older_form() {
    // Without the extensions of MPEG-2.
    let picture = |kind: u8, turn: u16, size: usize| {
        let mut picture = Vec::new();
        if kind == 1 {
            picture.extend(b"\0\0\x01\xb3\x16\x01\x20\x83\xff\xff\xe0\x18");
            picture.extend(b"\0\0\x01\xb8\0\x08\0\0");
        }
        let [high, low] = (turn << 6 | u16::from(kind) << 3).to_be_bytes();
        picture.extend([0, 0, 1, 0, high, low, 0xff, 0xf8, 0, 0, 1, 1]);
        picture.resize(size, turn as u8 | 0x80);
        picture
    };
    let way = Way {
        sound: (0xc0, &[]),
        frame: (mp2, 2160),
        picture,
        pack: old_pack,
        packet: old_packet,
    };
    let made = record(&way, 6, START);
    let sizes = [&other(0xbb)[..], &other(0xbe)].concat();
    let mut packs = made.packs.clone();
    packs[0].splice(12..12, sizes);
    // Raw sectors have some bytes of their own in between.
    let raw = packs
        .iter()
        .flat_map(|pack| [&[0; 12][..], &[0xff; 12], pack, &[1; 280]]);
    let raw: Vec<u8> = raw.flatten().copied().collect();
    for bytes in [packs.concat(), raw] {
        let (file, pictures, sound) = contents(&bytes);
        assert_eq!(codecs(&file), ["mpeg1video", "mp2"]);
        let track = &file.about().tracks[0];
        assert_eq!((track.width, track.height), (352, 288));
        assert_same(
            &pictures,
            &[&made.pictures[..1], &made.pictures[3..]].concat(),
        );
        assert_same(&sound, &made.sound);
    }
}

#[test]
fn a_seek_begins_with_the_key_picture_before_the_moment() {
    let made = record(&USUAL, 25, START);
    let bytes = made.packs.concat();
    let file = open(&bytes);
    for step in 0..60 {
        let time = START + 3 * FRAME + step * TURN * 24 / 60;
        let seconds = time as f64 / 90_000.;
        let first = made
            .pictures
            .iter()
            .rposition(|it| it.key && it.time <= time)
            .unwrap();
        // The two behind it need the group before.
        let expected = [&made.pictures[first..=first], &made.pictures[first + 3..]].concat();
        assert_same(&read(&file, &bytes, 0, seconds), &expected);
        let sound = read(&file, &bytes, 1, seconds);
        assert_same(&sound, &made.sound[made.sound.len() - sound.len()..]);
        let early = time - sound[0].time;
        assert!(
            (time - START - FRAME).min(9000) <= early && early < 9000 + 2880,
            "{early}"
        );
        assert!(begin(&file, &bytes, 0, seconds).1.len() <= 4);
    }
}

#[test]
fn every_byte_is_read_once() {
    let bytes = record(&USUAL, 40, START).packs.concat();
    let file = open(&bytes);
    for track in 0..2 {
        let mut cursor = file.seek(track, 0.).unwrap();
        let mut at = 0;
        loop {
            match file.next(&mut cursor) {
                file::Step::Read { offset, count } => {
                    assert_eq!(offset, at);
                    at += count as u64;
                    cursor.provide(&bytes[offset as usize..][..count]);
                }
                file::Step::Done(Some(_)) => {}
                file::Step::Done(None) => break,
            }
        }
        assert_eq!(at, bytes.len() as u64);
    }
}

#[test]
fn films_that_somebody_joined_play_one_after_the_other() {
    let (one, two) = (record(&USUAL, 12, 9_000_000), record(&USUAL, 12, START));
    let bytes = [&one.packs.concat()[..], &END, &two.packs.concat(), &END].concat();
    let (file, pictures, sound) = contents(&bytes);
    // Two pictures of the second film need some of a group that is not here. Nobody can know
    // that, so they are shown like all others.
    assert_eq!(pictures.len(), 2 * one.pictures.len() - 2);
    assert!(sound.len() >= 2 * one.sound.len() - 2);
    let mut all = times(&pictures);
    all.sort_unstable();
    assert!(all.windows(2).all(|pair| pair[1] - pair[0] <= 2 * FRAME));
    let length = 24. * TURN as f64 / 90_000.;
    assert!(
        (file.about().duration - length).abs() < 0.2,
        "{}",
        file.about().duration
    );
}

#[test]
fn something_else_can_stand_in_front() {
    let made = record(&USUAL, 3, START);
    let first = &made.packs[0];
    for size in [1, 2048, 60_000] {
        // It has starts of packs in it, but nothing that makes sense behind them.
        let mut garbage = vec![9; size];
        for start in garbage.chunks_mut(100).filter(|part| part.len() == 100) {
            start[..20].copy_from_slice(&[&first[..15], &[0; 5]].concat());
        }
        let bytes = [garbage, made.packs.concat()].concat();
        let (_, pictures, sound) = contents(&bytes);
        assert_eq!(pictures.len(), made.pictures.len() - 2);
        assert_same(&sound, &made.sound);
    }
    let bytes = [vec![9; MAX_GARBAGE], made.packs.concat()].concat();
    assert!(file::open_alone(&bytes).is_none());
}

#[test]
fn a_hole_costs_no_more_than_what_it_took() {
    let made = record(&USUAL, 6, START);
    let whole = made.packs.concat();
    let at = made.packs[..30].concat().len();
    let bytes = [&whole[..at + 400], &whole[at + 3000..]].concat();
    let (_, pictures, sound) = contents(&bytes);
    let expected = |all: &[Shown], found: &[Shown], lost: usize| {
        let kept = found.iter().filter(|one| all.contains(one)).count();
        assert!(
            found.len() + lost >= all.len() && kept + lost + 1 >= all.len(),
            "{kept}"
        );
    };
    expected(&made.pictures[3..], &pictures[1..], 6);
    expected(&made.sound, &sound, 12);
    // Sectors that nobody can read are zeros. No frame has something from both sides of them.
    for from in 30..40 {
        let packs = made.packs.iter().enumerate().map(|(index, pack)| {
            let lost = (from..from + 5).contains(&index);
            if lost {
                vec![0; pack.len()]
            } else {
                pack.clone()
            }
        });
        let (_, _, sound) = contents(&packs.collect::<Vec<_>>().concat());
        assert!(sound.iter().all(|frame| made.sound.contains(frame)));
        assert!(sound.len() + 20 >= made.sound.len());
    }
    // Bytes that somebody put in between cost nothing that a pack has.
    let bytes = [&whole[..at], &[7; 5000], &whole[at..]].concat();
    let (_, pictures, sound) = contents(&bytes);
    assert_eq!(
        (pictures.len() + 2, sound.len()),
        (made.pictures.len(), made.sound.len())
    );
}

#[test]
fn a_pack_can_hold_all_of_a_large_picture() {
    // Some cameras store them like that. So most places in the file are far from any pack.
    let (mut bytes, mut pictures) = (Vec::new(), Vec::new());
    for number in 0..240_i64 {
        let (kind, size) = match number {
            239 => (2, 400_000),
            _ if number % 12 == 0 => (1, 200_000),
            _ => (2, 70_000),
        };
        let picture = mpeg2(kind, (number % 12) as u16, size);
        let time = START + number * FRAME;
        bytes.extend(pack());
        for (index, part) in picture.chunks(60_000).enumerate() {
            let time = (index == 0).then_some(time as u64);
            bytes.extend(packet(0xe0, time, None, part));
        }
        pictures.push(Shown {
            time,
            duration: FRAME as u64,
            key: kind == 1,
            bytes: picture,
        });
    }
    bytes.extend(END);
    let (file, reads) = opening(&bytes);
    // Four megabytes without sound show that there is none.
    assert!(reads.len() < 16 + 5, "{reads:?}");
    assert_eq!(file.about().duration, 240. * FRAME as f64 / 90_000.);
    assert_same(&read(&file, &bytes, 0, 0.), &pictures);
    for (number, picture) in pictures.iter().enumerate().skip(75) {
        let (first, reads) = begin(&file, &bytes, 0, picture.time as f64 / 90_000.);
        assert_eq!(first.unwrap().time, pictures[number / 12 * 12].time);
        // There are two megabytes in every second.
        assert!(reads.len() < 20, "{number}: {reads:?}");
    }
}

#[test]
fn the_empty_rest_of_a_file_is_not_read() {
    let made = record(&USUAL, 100, START);
    let whole = made.packs.concat();
    let length = open(&whole).about().duration;
    let bytes = [&whole[..], &vec![0; 20 << 20]].concat();
    let (file, reads) = opening(&bytes);
    assert_eq!(file.about().duration, length);
    let size: usize = reads.iter().sum();
    assert!(reads.len() < 22 && size < 2_000_000, "{reads:?}");
    let last = read(&file, &bytes, 0, file.about().origin + length);
    assert_eq!(last.last(), made.pictures.last());
    for track in 0..2 {
        assert!(reach(&file, &bytes, track) < whole.len() + 300_000);
    }
}

#[test]
fn a_disc_that_only_a_key_opens_is_declined() {
    let mut made = record(&USUAL, 2, START);
    for pack in &mut made.packs {
        if pack[18] == 0xe0 {
            pack[21] |= 0x10;
        }
    }
    assert!(file::open_alone(&made.packs.concat()).is_none());
}

#[test]
fn a_single_scrambled_packet_is_damage() {
    let mut made = record(&USUAL, 12, START);
    for id in [0xe0, USUAL.sound.0] {
        let mut own = made.packs.iter_mut().filter(|pack| pack[18] == id);
        own.nth(8).unwrap()[21] |= 0x10;
    }
    let (_, pictures, sound) = contents(&made.packs.concat());
    let whole = |found: &[Shown], all: &[Shown]| {
        let is_whole = |one: &&Shown| all.iter().any(|it| it.bytes == one.bytes);
        found.iter().filter(is_whole).count()
    };
    // No picture and no frame goes on behind it.
    assert!(whole(&pictures, &made.pictures) + 1 >= pictures.len());
    assert_eq!(whole(&sound, &made.sound), sound.len());
    assert!(pictures.len() + GROUP.len() > made.pictures.len());
    assert!((made.sound.len() - 5..made.sound.len()).contains(&sound.len()));
}

#[test]
fn a_table_or_the_first_header_tells_newer_pictures() {
    // A picture of H.264 every time, and nothing behind it.
    let stream = |first: &[u8]| {
        let mut bytes = Vec::new();
        for number in 0..30 {
            let time = Some((START + number * FRAME) as u64);
            let picture = avc(number as u8, number % 10 == 0, 500);
            let front = if number == 0 { first } else { &[] };
            bytes.extend([&pack()[..], front, &packet(0xe0, time, None, &picture)].concat());
        }
        bytes
    };
    // The kind of the stream, its number, and no descriptors.
    let table = b"\0\0\x01\xbc\0\x0e\xe0\xff\0\0\0\x04\x1b\xe0\0\0\0\0\0\0";
    let config = [&[0, 0, 0, 1], SPS, &[0, 0, 0, 1], PPS].concat();
    for bytes in [stream(table), stream(&[])] {
        let file = open(&bytes);
        let track = &file.about().tracks[0];
        assert_eq!((track.codec, track.width, track.height), ("h264", 320, 180));
        assert_eq!((&track.config, &track.packing), (&config, &Packing::Plain));
        let pictures = read(&file, &bytes, 0, 0.);
        assert_eq!(
            times(&pictures),
            (0..30).map(|it| START + it * FRAME).collect::<Vec<_>>()
        );
    }
    // A header with bits that nobody knows yet does not say what it is, but the table does.
    let odd = |mut bytes: Vec<u8>| {
        for at in 0..bytes.len() - 3 {
            if bytes[at..].starts_with(&SPS[..3]) {
                bytes[at + 2] = 3;
            }
        }
        bytes
    };
    assert_eq!(codecs(&open(&odd(stream(table)))), ["h264"]);
    assert!(file::open_alone(&odd(stream(&[]))).is_none());
    // This one says that it is something else, and then its first bytes do not count.
    let mut wrong = table.to_vec();
    wrong[12] = 0x24;
    assert!(file::open_alone(&stream(&wrong)).is_none());
}

#[test]
fn streams_that_nobody_here_reads_are_named() {
    let mut made = record(&USUAL, 3, START);
    for (part, count) in [(0x20, 1), (0xa1, 6), (0x8a, 1), (0xb2, 1)] {
        // Read as samples, these would have 24 bits.
        let data = [&[part][..], &[0x81; 40]].concat();
        for _ in 0..count {
            let packet = packet(PRIVATE, Some(START as u64), None, &data);
            made.packs.insert(8, [pack(), packet].concat());
        }
    }
    let bytes = made.packs.concat();
    let file = open(&bytes);
    // The one that should be DTS has no frame.
    let all = ["mpeg2video", "ac3", "pcm_dvd", "truehd", "dvd_subtitle"];
    let found = codecs(&file);
    assert!(all.iter().all(|codec| found.contains(codec)), "{found:?}");
    for (index, codec) in found.iter().enumerate() {
        let known = matches!(*codec, "mpeg2video" | "ac3" | "dvd_subtitle");
        assert_eq!(file.seek(index, 0.).is_some(), known, "{codec}");
    }
    let sound = found.iter().position(|codec| *codec == "ac3").unwrap();
    assert_same(&read(&file, &bytes, sound, 0.), &made.sound);
}

#[test]
fn a_disc_has_its_subtitles_in_pieces() {
    let mut made = record(&USUAL, 20, START);
    let mut signs = Vec::new();
    // The first one tells that they are there. Later ones can be far apart.
    for (number, group, size) in [(1, 0, 40), (2, 3, 2_500), (3, 4, 1_399), (4, 17, 5_000)] {
        let time = START + group * TURN + 2 * FRAME;
        let mut bytes = (size as u16).to_be_bytes().to_vec();
        bytes.resize(size, number);
        let parts = bytes.chunks(ROOM).enumerate().map(|(index, part)| {
            let time = (index == 0).then_some(time as u64);
            let data = [&[0x21][..], part].concat();
            [pack(), packet(PRIVATE, time, None, &data)].concat()
        });
        let at = made.packs.len() * group as usize / 20 + 1;
        // Other packets lie between them.
        for (index, part) in parts.enumerate() {
            made.packs.insert(at + 2 * index, part);
        }
        signs.push(Shown {
            time,
            duration: 0,
            key: true,
            bytes,
        });
    }
    let bytes = made.packs.concat();
    let file = open(&bytes);
    assert_eq!(codecs(&file), ["mpeg2video", "ac3", "dvd_subtitle"]);
    assert_eq!(file.about().tracks[2].kind, Kind::Text);
    assert_same(&read(&file, &bytes, 2, 0.), &signs);
    // The first two pictures need some that are not here.
    let pictures = read(&file, &bytes, 0, 0.);
    assert_same(&pictures[1..], &made.pictures[3..]);
    assert_same(&read(&file, &bytes, 1, 0.), &made.sound);
}

/// The packs with pictures, and all others.
fn apart(made: &Disc) -> [Vec<Vec<u8>>; 2] {
    let (pictures, others) = made
        .packs
        .iter()
        .cloned()
        .partition(|pack| pack[18] == 0xe0);
    [pictures, others]
}

#[test]
fn pictures_can_come_long_before_the_sound_of_the_same_moment() {
    // A decoder collects them. The fewer bytes a second of them has, the earlier they come.
    let made = record(&USUAL, 10, START);
    let [pictures, sound] = apart(&made);
    for groups in [1, 2, 4] {
        // The next group states its time soon after the first sound.
        let ahead = groups * pictures.len() / 10 - 1;
        let mut packs = pictures[..ahead].to_vec();
        for (index, sound) in sound.iter().enumerate() {
            packs.push(sound.clone());
            packs.extend(pictures.get(ahead + index).cloned());
            // Another language begins two packets later.
            if index > 1 {
                let mut other = sound.clone();
                let front = 24 + usize::from(sound[23]);
                other[front] = 0x81;
                packs.push(other);
            }
        }
        packs.extend(pictures.iter().skip(ahead + sound.len()).cloned());
        let bytes = packs.concat();
        let (file, shown, heard) = contents(&bytes);
        assert_eq!(codecs(&file), ["mpeg2video", "ac3", "ac3"], "{groups}");
        assert_eq!(shown.len(), made.pictures.len() - 2);
        assert_same(&heard, &made.sound);
        let other = read(&file, &bytes, 2, 0.);
        assert_same(&other, &heard[(2 * ROOM).div_ceil(ac3(0).len())..]);
    }
}

#[test]
fn a_recording_can_begin_long_before_the_first_header_of_its_pictures() {
    let made = record(&USUAL, 12, START);
    let (mut count, lost) = (0, 9);
    let mut packs = made.packs.clone();
    packs.retain(|pack| {
        let is_first = pack.windows(4).any(|bytes| bytes == b"\0\0\x01\xb3");
        count += usize::from(is_first);
        !is_first || count > lost
    });
    let (file, pictures, sound) = contents(&packs.concat());
    assert_eq!(codecs(&file), ["mpeg2video", "ac3"]);
    let rest = &made.pictures[lost * GROUP.len()..];
    assert_same(&pictures, &[&rest[..1], &rest[3..]].concat());
    assert_same(&sound, &made.sound);
}

#[test]
fn a_silent_film_does_not_wait_for_its_sound_for_long() {
    // Nearly four megabits in every second.
    let way = Way {
        picture: |kind, turn, size| mpeg2(kind, turn, 45 * size),
        ..USUAL
    };
    let [pictures, _] = apart(&record(&way, 40, START));
    let bytes = [pictures.concat(), END.to_vec()].concat();
    let (file, reads) = opening(&bytes);
    assert_eq!(codecs(&file), ["mpeg2video"]);
    let size: usize = reads.iter().sum();
    assert!(size < 3_500_000, "{reads:?}");
}

#[test]
fn a_stream_that_begins_late_does_not_count() {
    let mut made = record(&USUAL, 3, START);
    // Its times have nothing to do with the film.
    for number in 0..10 {
        let frames = [mp2(number), mp2(number + 1)].concat();
        let packet = packet(0xc0, Some(u64::from(number) * 900_000), None, &frames);
        made.packs.push([pack(), packet].concat());
    }
    let bytes = made.packs.concat();
    let mut walk = Walk::new(&bytes).unwrap();
    let mut window = Window::new(bytes.len() as u64, bytes.len());
    let need = window.view(0, bytes.len()).unwrap_err();
    window.fill(need, &bytes);
    while !walk.settle(false) {
        walk.next(&window).unwrap();
    }
    assert_eq!(walk.streams().count(), 2);
    loop {
        match walk.next(&window).unwrap() {
            Found::Piece(piece) => assert!(piece.stream < 2),
            Found::Nothing => {}
            Found::End => break,
        }
    }
    let (_, pictures, sound) = contents(&bytes);
    assert_eq!(pictures.len(), made.pictures.len() - 2);
    assert_same(&sound, &made.sound);
}

#[test]
fn a_disc_can_end_anywhere() {
    let made = record(&USUAL, 4, START);
    let whole = made.packs.concat();
    for end in (whole.len() / 2..whole.len()).step_by(377) {
        let bytes = &whole[..end];
        let (file, pictures, sound) = contents(bytes);
        let expected = [&made.pictures[..1], &made.pictures[3..]].concat();
        let (_, rest) = pictures.split_last().unwrap();
        for (one, other) in rest.iter().zip(&expected) {
            assert_eq!((one.key, &one.bytes), (other.key, &other.bytes));
        }
        assert_same(&sound, &made.sound[..sound.len()]);
        assert!(file.about().duration > 0.);
    }
}

#[test]
fn what_makes_no_film_is_declined() {
    // Packs without packets, packets without pictures, and something that only begins so.
    let empty = pack().repeat(100);
    let filled = [pack(), other(0xbe), other(0xbf)].concat().repeat(100);
    let strange = [pack(), packet(0xe0, Some(0), None, &[7; 200])]
        .concat()
        .repeat(100);
    for bytes in [empty, filled, strange, END.repeat(100), pack()] {
        assert!(file::open_alone(&bytes).is_none());
    }
}
