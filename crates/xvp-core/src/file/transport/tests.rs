use super::packet::tests::packet;
use super::tables::tests::{list, map};
use super::*;
use crate::file::multiplex::SCALE;
use crate::file::multiplex::pes::tests::packet as pes;
use crate::file::multiplex::tests::{
    BLOCK, FRAME, PPS, SPS, Shown, aac, ac3, avc, begin, bits, changes, golomb, mpeg2, open,
    opening, opening_as, pcm, reach, read, times,
};
use crate::file::{self, File, Opening, Packing};
use std::collections::BTreeMap;

type Raw = [u8; PACKET];

const MAPS: u16 = 80;
const PICTURES: u16 = 256;
const SOUND: u16 = 257;
/// When the first picture is decoded. It is shown one picture later.
const START: i64 = 126_000;
/// The turn of each picture of a group.
const GROUP: [i64; 12] = [0, 3, 1, 2, 6, 4, 5, 9, 7, 8, 11, 10];
/// How long a group lasts.
const TURN: i64 = GROUP.len() as i64 * FRAME;
const SECOND: f64 = SCALE as f64;

/// Cuts what it gets into packets, and counts those of each stream.
#[derive(Default)]
struct Sender(BTreeMap<u16, u8>);

impl Sender {
    fn send(&mut self, pid: u16, data: &[u8]) -> Vec<Raw> {
        let count = self.0.entry(pid).or_default();
        let parts = data.chunks(184).enumerate();
        let packets = parts.map(|(index, part)| {
            let packet = packet(pid, index == 0, *count, part);
            *count = (*count + 1) & 15;
            packet
        });
        packets.collect()
    }

    fn tables(&mut self, streams: &[(u8, u16, &[u8])]) -> Vec<Raw> {
        let mut packets = self.send(0, &list(&[(1, MAPS)]));
        packets.extend(self.send(MAPS, &map(1, &[], streams)));
        packets
    }
}

/// What the clock of a file shows. It has 33 bits.
fn clock(time: i64) -> Option<u64> {
    Some(time.rem_euclid(1 << 33) as u64)
}

/// The packets of a recording, and what a decoder gets of its streams.
#[derive(Clone, Default)]
struct Recording {
    packets: Vec<Raw>,
    pictures: Vec<Shown>,
    sound: Vec<Shown>,
}

/// How a recording differs from the usual one.
struct Way {
    /// The bytes of a picture that a decoder can start with, and of the others.
    sizes: (usize, usize),
    /// Makes the pictures: by their number, the turn and the size.
    picture: fn(i64, i64, usize) -> Vec<u8>,
    /// Changes a frame of sound that is heard at this time.
    frame: fn(i64, Vec<u8>) -> Vec<u8>,
    /// The numbers of the streams in a group.
    pids: fn(i64) -> (u16, u16),
    /// How long before the pictures of a moment its sound comes.
    lead: i64,
}

const USUAL: Way = Way {
    sizes: (3000, 500),
    picture: |number, turn, size| avc(number as u8, turn == 0, size),
    frame: |_, frame| frame,
    pids: |_| (PICTURES, SOUND),
    lead: 2 * FRAME,
};

/// This one has 340 KB in every second.
const LARGE: Way = Way {
    sizes: (60_000, 9_000),
    ..USUAL
};

/// So many groups of pictures from a time on. Packets with sound lie in the middle of them.
fn record(groups: i64, start: i64) -> Recording {
    record_as(&USUAL, groups, start)
}

fn record_as(way: &Way, groups: i64, start: i64) -> Recording {
    let mut sender = Sender::default();
    let mut made = Recording::default();
    let mut heard = start + FRAME;
    for number in 0..groups * GROUP.len() as i64 {
        let (group, turn) = (number / GROUP.len() as i64, number % GROUP.len() as i64);
        let (video, audio) = (way.pids)(group);
        if turn == 0 {
            let streams: &[(u8, u16, &[u8])] =
                &[(0x1b, video, &[]), (0x0f, audio, b"\x0a\x04eng\0")];
            made.packets.extend(sender.tables(streams));
        }
        let decode = start + number * FRAME;
        let time = start + group * TURN + (GROUP[turn as usize] + 1) * FRAME;
        let size = if turn == 0 {
            way.sizes.0
        } else {
            way.sizes.1 + 10 * turn as usize
        };
        let bytes = (way.picture)(number, turn, size);
        let mut own = sender.send(video, &pes(0xe0, clock(time), clock(decode), &bytes));
        let mut between = Vec::new();
        while heard < decode + way.lead {
            let frame = |index: i64| {
                let frame = aac((heard / BLOCK + index) as u8, 150 + 7 * index as usize);
                (way.frame)(heard + index * BLOCK, frame)
            };
            let frames = [0, 1, 2].map(frame);
            let data = pes(0xc0, clock(heard), None, &frames.concat());
            between.extend(sender.send(audio, &data));
            made.sound
                .extend(frames.iter().zip(0..).map(|(frame, index)| Shown {
                    time: heard + index * BLOCK,
                    duration: BLOCK as u64,
                    key: true,
                    bytes: frame[7..].to_vec(),
                }));
            heard += 3 * BLOCK;
        }
        let middle = own.len() / 2;
        own.splice(middle..middle, between);
        made.packets.extend(own);
        made.pictures.push(Shown {
            time,
            duration: FRAME as u64,
            key: turn == 0,
            bytes,
        });
    }
    made
}

/// The packets as a file has them, with so many bytes from one to the next.
fn store(packets: &[Raw], step: usize) -> Vec<u8> {
    let front = if step == 192 { 4 } else { 0 };
    let store = |packet: &Raw| {
        let mut room = vec![0x11; step];
        room[front..front + PACKET].copy_from_slice(packet);
        room
    };
    packets.iter().flat_map(store).collect()
}

/// A picture in its packets, with others in between, and where its first byte lies.
pub fn stretch(picture: &[u8]) -> (Vec<u8>, usize) {
    let head = pes(0xe0, clock(START), None, &[]).len();
    let own = Sender::default().send(PICTURES, &pes(0xe0, clock(START), None, picture));
    let other = packet(SOUND, false, 0, &[9; 184]);
    let packets: Vec<_> = own.into_iter().flat_map(|packet| [packet, other]).collect();
    (store(&packets, PACKET), 4 + head)
}

/// Everything in the file from its start on, by track.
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

/// The number of the packet in the middle of the picture with this number.
fn middle(made: &Recording, picture: usize) -> usize {
    let of = |packet: &&(usize, &Raw)| pid(packet.1) == PICTURES;
    let packets = made.packets.iter().enumerate();
    let own: Vec<_> = packets.filter(|packet| of(&packet)).collect();
    let mut starts = own
        .iter()
        .enumerate()
        .filter(|(_, packet)| begins(packet.1));
    let (first, _) = starts.nth(picture).unwrap();
    own[first + 1].0
}

#[test]
fn a_recording_comes_apart_into_its_streams() {
    let made = record(3, START);
    for step in STEPS {
        let bytes = store(&made.packets, step);
        let (file, pictures, sound) = contents(&bytes);
        assert_eq!(file.format(), "mpegts");
        let about = file.about();
        let [picture, tone] = &about.tracks[..] else {
            panic!("{} tracks", about.tracks.len());
        };
        assert_eq!((picture.kind, picture.codec), (Kind::Video, "h264"));
        assert_eq!((picture.width, picture.height), (320, 180));
        assert_eq!(
            (picture.rate, picture.profile, picture.level),
            (25., 100, 12)
        );
        assert_eq!(
            (picture.scale, picture.packing.clone()),
            (SCALE, Packing::Transport(step as u8))
        );
        let config = [&[0, 0, 0, 1], SPS, &[0, 0, 0, 1], PPS].concat();
        assert_eq!(picture.config, config);
        assert_eq!(
            (tone.kind, tone.codec, &*tone.language),
            (Kind::Audio, "aac", "eng")
        );
        assert_eq!(
            (tone.sample_rate, tone.channels, tone.profile),
            (48_000, 2, 1)
        );
        assert_eq!(
            (&tone.config[..], &tone.packing),
            (&[0x11, 0x90][..], &Packing::Plain)
        );
        assert_eq!(about.origin, (START + FRAME) as f64 / SECOND);
        let end = made.sound.last().unwrap().time + BLOCK;
        assert_eq!(about.duration, (end - START - FRAME) as f64 / SECOND);
        assert_same(&pictures, &made.pictures);
        assert_same(&sound, &made.sound);
    }
}

#[test]
fn only_a_host_without_another_reader_gets_one() {
    let bytes = store(&record(1, START).packets, 188);
    let hosts: [fn(&mut Opening); 3] = [|_| (), Opening::alone, Opening::equipped];
    for tell in hosts {
        let mut opening = Opening::new(bytes.len() as u64);
        tell(&mut opening);
        assert!(file::finish(opening, &bytes).is_none());
    }
    assert!(!file::is_known(&bytes));
}

#[test]
fn every_byte_is_read_once() {
    let made = record(80, START);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    let mut cursor = file.seek(0, 0.).unwrap();
    let (mut at, mut count) = (0, 0);
    loop {
        match file.next(&mut cursor) {
            file::Step::Read { offset, count } => {
                assert_eq!(offset, at);
                at += count as u64;
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            file::Step::Done(Some(_)) => count += 1,
            file::Step::Done(None) => break,
        }
    }
    assert_eq!((at, count), (bytes.len() as u64, made.pictures.len()));
}

#[test]
fn a_seek_begins_with_the_key_picture_before_the_moment() {
    let made = record(25, START);
    let bytes = store(&made.packets, 192);
    let file = open(&bytes);
    for step in 0..60 {
        let time = START + FRAME + step * TURN * 25 / 60;
        let seconds = time as f64 / SECOND;
        let first = made
            .pictures
            .iter()
            .rposition(|it| it.key && it.time <= time)
            .unwrap();
        assert_same(&read(&file, &bytes, 0, seconds), &made.pictures[first..]);
        // A decoder of sound has to hear a bit of what comes before.
        let sound = read(&file, &bytes, 1, seconds);
        assert_same(&sound, &made.sound[made.sound.len() - sound.len()..]);
        let early = time - sound[0].time;
        assert!(
            (time - START - FRAME).min(9000) <= early && early < 9000 + BLOCK,
            "{early}"
        );
    }
    // Whoever looks behind the end gets the last group.
    let last = made.pictures.len() - GROUP.len();
    for seconds in [1000., 1e300, f64::INFINITY] {
        assert_same(&read(&file, &bytes, 0, seconds), &made.pictures[last..]);
    }
    for seconds in [0., -1e300, f64::NEG_INFINITY, f64::NAN] {
        assert_same(&read(&file, &bytes, 0, seconds), &made.pictures);
        assert_same(&read(&file, &bytes, 1, seconds), &made.sound);
    }
}

#[test]
fn a_seek_in_a_large_file_takes_a_few_reads() {
    let made = record_as(&LARGE, 60, START);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    for step in 1..20 {
        let time = START + step * TURN * 3;
        let seconds = time as f64 / SECOND;
        for track in 0..2 {
            let (_, reads) = begin(&file, &bytes, track, seconds);
            let size: usize = reads.iter().sum();
            assert!(reads.len() <= 8 && size < 1_200_000, "{seconds}: {reads:?}");
        }
    }
}

#[test]
fn nobody_waits_for_the_end_of_a_recording_if_it_is_the_last_to_arrive() {
    let made = record_as(&LARGE, 40, START);
    let bytes = store(&made.packets, PACKET);
    let whole = open(&bytes);
    let (file, reads) = opening_as(Opening::in_order, &bytes);
    // It takes a second to see how fast the bytes pass.
    assert_eq!(reads.len(), 2, "{reads:?}");
    let length = whole.about().duration;
    assert!((file.about().duration - length).abs() < 0.2 * length);
    assert_eq!(file.about().tracks, whole.about().tracks);
    assert_same(&read(&file, &bytes, 0, 0.), &made.pictures);
    assert_same(&read(&file, &bytes, 1, 0.), &made.sound);
    for seconds in 0..=length as u32 {
        let first = |file| begin(file, &bytes, 0, seconds.into()).0.map(|it| it.time);
        assert_eq!(first(&file), first(&whole), "{seconds}");
    }
    // All of a short one is here at once.
    let bytes = store(&record(2, START).packets, PACKET);
    let (file, reads) = opening_as(Opening::in_order, &bytes);
    assert_eq!(reads.len(), 1);
    assert_eq!(file.about().duration, open(&bytes).about().duration);
}

#[test]
fn a_seek_around_a_hole_takes_a_few_reads() {
    let made = record_as(&LARGE, 60, START);
    let whole = store(&made.packets, 188);
    let (front, back) = whole.split_at(whole.len() / 2);
    // Six seconds of the film are missing, or somebody put zeros into it.
    for (hole, missing) in [(1_900_000, 1_900_000), (1_900_000, 0), (6_000_000, 0)] {
        let bytes = [front, &vec![0; hole], &back[missing..]].concat();
        let file = open(&bytes);
        let pictures = read(&file, &bytes, 0, 0.);
        for step in 0..48 {
            let time = START + 30 * TURN + step * 6 * FRAME;
            for track in 0..2 {
                let (first, reads) = begin(&file, &bytes, track, time as f64 / SECOND);
                let first = first.unwrap();
                if track == 0 {
                    let mut before = pictures.iter().filter(|one| one.key && one.time <= time);
                    assert_eq!(
                        first.time,
                        before.next_back().unwrap().time,
                        "{hole} {step}"
                    );
                }
                // Only what lies close to the hole can make it necessary to go through it.
                let (count, size) = if first.offset as usize > front.len() + hole + 1_000_000 {
                    (12, 1_600_000)
                } else {
                    (30 + hole / 140_000, hole + 4_500_000)
                };
                assert!(reads.len() <= count, "{hole} {step}: {reads:?}");
                assert!(
                    reads.iter().sum::<usize>() < size,
                    "{hole} {step}: {reads:?}"
                );
            }
        }
    }
}

#[test]
fn a_seek_goes_back_as_far_as_the_key_picture_lies() {
    // There is one every five seconds, and those have 1.7 MB.
    let way = Way {
        picture: |number, _, size| avc(number as u8, number % 120 == 0, size),
        ..LARGE
    };
    let made = record_as(&way, 60, START);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    // Up to the last picture before the next one.
    for step in (0..720).step_by(17).chain((119..720).step_by(120)) {
        let key = &made.pictures[step / 120 * 120];
        let passed = step as i64 % 120 * FRAME;
        let (first, reads) = begin(&file, &bytes, 0, (key.time + passed) as f64 / SECOND);
        assert_eq!(first.unwrap().time, key.time, "{step}");
        // It never knows how far, so it can read four times of what lies in between.
        let between = passed as usize * bytes.len() / (60 * TURN as usize);
        let size: usize = reads.iter().sum();
        assert!(size < 4 * between + 1_000_000, "{step}: {reads:?}");
    }
}

#[test]
fn a_seek_finds_sound_that_lies_before_its_pictures() {
    let way = Way {
        lead: 3 * i64::from(SCALE),
        ..LARGE
    };
    let made = record_as(&way, 60, START);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    for step in 1..20 {
        let time = START + step * TURN * 3;
        let (first, _) = begin(&file, &bytes, 1, time as f64 / SECOND);
        let early = time - first.unwrap().time;
        assert!((9000..9000 + BLOCK).contains(&early), "{step}: {early}");
    }
}

#[test]
fn the_sound_leads_a_seek_where_there_are_no_pictures() {
    let mut made = record_as(&LARGE, 60, START);
    let count = made.packets.len();
    for packet in &mut made.packets[count / 4..count * 3 / 4] {
        if pid(packet) == PICTURES {
            *packet = self::packet(NULL, false, 0, &[7; 184]);
        }
    }
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    for step in 20..40 {
        let time = START + step * TURN;
        let (first, reads) = begin(&file, &bytes, 1, time as f64 / SECOND);
        let early = time - first.unwrap().time;
        assert!((9000..9000 + BLOCK).contains(&early), "{step}: {early}");
        let size: usize = reads.iter().sum();
        assert!(size < 1_500_000, "{step}: {reads:?}");
    }
}

#[test]
fn sound_that_ends_before_the_film_costs_no_search() {
    let mut made = record_as(&LARGE, 60, START);
    let rest = made.packets.split_off(made.packets.len() / 3);
    let pictures = rest.iter().filter(|packet| pid(packet) != SOUND);
    made.packets.extend(pictures);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    let late = (START + 50 * TURN) as f64 / SECOND;
    let (first, reads) = begin(&file, &bytes, 1, late);
    assert_eq!(first, None);
    // It looks up to the end of the film, but not in front of the moment.
    assert!(reads.iter().sum::<usize>() < bytes.len() / 3, "{reads:?}");
}

#[test]
fn a_host_knows_what_it_can_let_go() {
    let made = record_as(&LARGE, 20, START);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    for track in 0..2 {
        let mut cursor = file.seek(track, 4.).unwrap();
        let (mut least, mut found) = (None, 0);
        loop {
            match file.next(&mut cursor) {
                file::Step::Read { offset, count } => {
                    // Before the first packet it can still go back.
                    least = (found > 0).then(|| cursor.pending().unwrap_or(offset));
                    cursor.provide(&bytes[offset as usize..][..count]);
                }
                file::Step::Done(Some(sample)) => {
                    assert!(least.is_none_or(|least| sample.offset >= least));
                    found += 1;
                }
                file::Step::Done(None) => break,
            }
        }
        // It holds on to no more than it needs.
        assert!(least.unwrap() > bytes.len() as u64 - 200_000 && found > 100);
    }
}

#[test]
fn a_few_packets_can_be_all_of_a_file() {
    let bytes = store(&record(1, START).packets[..5], 188);
    let found = |bytes: &[u8], size: usize| Walk::new(bytes, size as u64).is_some();
    assert!(found(&bytes, bytes.len()));
    // A longer file would have more of them, and two bytes are the same by chance.
    assert!(!found(&bytes, bytes.len() + 1));
    assert!(!found(&bytes[..2 * 188], 2 * 188));
}

#[test]
fn something_else_can_stand_in_front() {
    let made = record(2, START);
    for size in [1, 47, 188, 5_000, 60_000] {
        // Some of it looks like a packet.
        let mut bytes: Vec<u8> = (0..size)
            .map(|at| if at % 97 == 0 { SYNC } else { 5 })
            .collect();
        bytes.extend(store(&made.packets, 188));
        let (_, pictures, sound) = contents(&bytes);
        assert_same(&pictures, &made.pictures);
        assert_same(&sound, &made.sound);
    }
    let bytes = [vec![5; MAX_GARBAGE], store(&made.packets, 188)].concat();
    assert!(file::open_alone(&bytes).is_none());
}

#[test]
fn packets_out_of_step_are_found_again() {
    let made = record(4, START);
    let at = middle(&made, 14);
    for (step, size) in [(188, 100), (192, 5), (204, 40_000)] {
        let mut bytes = store(&made.packets, step);
        bytes.splice(at * step..at * step, vec![7; size]);
        let (_, pictures, sound) = contents(&bytes);
        // Nothing is missing, so even the picture around that place is whole.
        assert_same(&pictures, &made.pictures);
        assert_same(&sound, &made.sound);
    }
}

#[test]
fn the_last_packets_count_behind_garbage_too() {
    let made = record(2, START);
    let bytes = store(&made.packets, 188);
    // Elsewhere it takes more of them in a row.
    for (count, cut) in [(1, 0), (3, 0), (4, 0), (3, 100)] {
        let (front, back) = bytes.split_at(bytes.len() - count * 188);
        let bytes = [front, &[7; 30], back, &back[..cut]].concat();
        let (_, pictures, sound) = contents(&bytes);
        assert_same(&pictures, &made.pictures);
        assert_same(&sound, &made.sound);
    }
}

#[test]
fn what_is_lost_costs_no_more_than_itself() {
    let made = record(4, START);
    let mut packets = made.packets.clone();
    let lost = packets.remove(middle(&made, 14));
    let (file, pictures, sound) = contents(&store(&packets, 188));
    let size = |index: usize| pictures[index].bytes.len();
    assert_eq!(size(14) + 184, made.pictures[14].bytes.len());
    assert!(!is_broken(&lost));
    let rest = |all: &[Shown]| [&all[..14], &all[15..]].concat();
    assert_same(&rest(&pictures), &rest(&made.pictures));
    assert_same(&sound, &made.sound);
    assert_eq!(file.about().tracks.len(), 2);
    // Three frames share a time, and it is lost with the first one and some of the second.
    // The next time that the file states tells when the third one is heard.
    let mut packets = made.packets.clone();
    let of = |packet: &Raw| pid(packet) == SOUND && begins(packet);
    let (index, _) = packets
        .iter()
        .enumerate()
        .filter(|(_, packet)| of(packet))
        .nth(4)
        .unwrap();
    packets.remove(index);
    let (_, pictures, sound) = contents(&store(&packets, 188));
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &[&made.sound[..12], &made.sound[14..]].concat());
}

#[test]
fn a_hole_in_a_recording_stays() {
    // Somebody cut out a minute.
    let (one, two) = (record(12, START), record(12, START + 72 * TURN / 6 * 10));
    let bytes = store(&[one.packets, two.packets].concat(), 188);
    let (file, pictures, sound) = contents(&bytes);
    assert_eq!(times(&pictures[144..]), times(&two.pictures));
    assert_eq!(times(&sound[one.sound.len()..]), times(&two.sound));
    let length = two.sound.last().unwrap().time + BLOCK - START - FRAME;
    assert_eq!(file.about().duration, length as f64 / SECOND);
    // Nothing is shown in it, so whoever goes there gets what comes before.
    let seconds = (START + 30 * TURN) as f64 / SECOND;
    assert_eq!(read(&file, &bytes, 0, seconds)[0], one.pictures[132]);
}

#[test]
fn a_packet_with_an_error_counts_as_lost() {
    let mut made = record(3, START);
    let at = middle(&made, 5);
    made.packets[at][1] |= 0x80;
    // Whatever else it says is wrong as well.
    made.packets[at][3] |= 0x80;
    let (_, pictures, _) = contents(&store(&made.packets, 188));
    assert_eq!(times(&pictures), times(&made.pictures));
    assert_eq!(pictures[5].bytes.len() + 184, made.pictures[5].bytes.len());
}

#[test]
fn what_only_fills_up_or_comes_twice_does_not_count() {
    let made = record(2, START);
    let mut full = Vec::new();
    for packet in &made.packets {
        full.extend([*packet, *packet, self::packet(NULL, false, 0, &[7; 184])]);
        // A clock without content does not count either.
        let mut clock = self::packet(pid(packet), false, packet[3], &[]);
        clock[3] = 0x20 | packet[3] & 15;
        clock[5] = 0x10;
        full.push(clock);
    }
    let (_, pictures, sound) = contents(&store(&full, 188));
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &made.sound);
}

#[test]
fn a_program_for_subscribers_is_declined() {
    let made = record(2, START);
    // Either the packets are scrambled, or some of them, or what they carry is.
    let ways: [fn(&mut Raw); 3] = [
        |packet| packet[3] |= 0x80,
        |packet| packet[3] |= if packet[3] & 3 == 3 { 0x80 } else { 0 },
        |packet| {
            if begins(packet) {
                let header = packet.windows(4).position(|it| it == [0, 0, 1, 0xe0]);
                packet[header.unwrap() + 6] |= 0x20;
            }
        },
    ];
    for scramble in ways {
        let mut packets = made.packets.clone();
        let own = packets.iter_mut().filter(|packet| pid(packet) == PICTURES);
        own.for_each(scramble);
        assert!(file::open_alone(&store(&packets, 188)).is_none());
    }
}

#[test]
fn a_receiver_can_take_a_moment_to_open_what_it_records() {
    let made = record(8, START);
    let locked = |from: usize, to: usize| {
        let mut packets = made.packets.clone();
        let own = packets[from..to].iter_mut();
        own.filter(|packet| pid(packet) >= PICTURES)
            .for_each(|packet| packet[3] |= 0x80);
        contents(&store(&packets, 188)).1
    };
    // It begins with the first group that is clear.
    assert_same(&locked(0, 30), &made.pictures[GROUP.len()..]);
    // A single packet is damage, and the rest of its picture stays.
    let at = middle(&made, 3);
    assert_eq!(times(&locked(at, at + 1)), times(&made.pictures));
}

#[test]
fn the_program_with_pictures_and_sound_is_the_one_to_play() {
    let made = record(2, START);
    let mut sender = Sender::default();
    // One with sound alone, one that is not in the file, and the right one.
    let mut packets = sender.send(0, &list(&[(7, 81), (8, 82), (1, MAPS)]));
    packets.extend(sender.send(81, &map(7, &[], &[(0x0f, 500, &[])])));
    packets.extend(sender.send(82, &map(8, &[], &[(0x1b, 501, &[]), (0x0f, 502, &[])])));
    packets.extend(sender.send(500, &pes(0xc0, clock(START), None, &aac(1, 100))));
    let rest = made.packets.iter().filter(|packet| pid(packet) != 0);
    packets.extend(rest);
    let (_, pictures, sound) = contents(&store(&packets, 188));
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &made.sound);
}

#[test]
fn a_program_whose_table_never_comes_does_not_hold_up_the_others() {
    let mut made = record(2, START);
    let mut sender = Sender::default();
    let list = sender.send(0, &list(&[(1, MAPS), (9, 90)]))[0];
    for packet in &mut made.packets {
        if pid(packet) == 0 {
            *packet = list;
        }
    }
    let (_, pictures, _) = contents(&store(&made.packets, 188));
    assert_same(&pictures, &made.pictures);
}

#[test]
fn streams_can_change_their_numbers() {
    let way = Way {
        pids: |group| if group < 2 { (256, 257) } else { (300, 301) },
        ..USUAL
    };
    let made = record_as(&way, 5, START);
    let bytes = store(&made.packets, 188);
    let (file, pictures, sound) = contents(&bytes);
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &made.sound);
    // A seek lands behind the change, where the tables say it again.
    let late = made.pictures[40].time as f64 / SECOND;
    let found = read(&file, &bytes, 0, late);
    assert_same(&found, &made.pictures[made.pictures.len() - found.len()..]);
}

#[test]
fn a_number_can_stand_for_something_else_later() {
    let way = Way {
        picture: |number, turn, size| {
            mpeg2(if turn == 0 { 1 } else { 2 }, number as u16 % 12, size)
        },
        ..USUAL
    };
    let (one, mut two) = (
        record(4, START),
        record_as(&way, 4, START + 4 * TURN + FRAME),
    );
    let table = map(
        1,
        &[],
        &[(0x02, PICTURES, &[]), (0x0f, SOUND, b"\x0a\x04eng\0")],
    );
    for own in two.packets.iter_mut().filter(|packet| pid(packet) == MAPS) {
        *own = packet(MAPS, true, own[3], &table);
    }
    let bytes = store(&[one.packets, two.packets].concat(), 188);
    let (_, pictures, sound) = contents(&bytes);
    // The decoder of the first pictures cannot read the others.
    assert_same(&pictures, &one.pictures);
    assert_eq!(sound.last(), two.sound.last());
}

#[test]
fn a_language_keeps_its_place_when_all_numbers_change() {
    let (eng, deu) = (&b"\x0a\x04eng\0"[..], &b"\x0a\x04deu\0"[..]);
    let before = [(0x0f, 257, eng), (0x0f, 258, deu)];
    // The order changes too, and the first one is of another kind.
    let after = [(0x81, 300, eng), (0x0f, 301, deu), (0x0f, 302, eng)];
    let mut sender = Sender::default();
    let mut packets = Vec::new();
    for number in 0..80 {
        let (streams, pids) = if number < 40 {
            (&before[..], [257, 258])
        } else {
            (&after[..], [302, 301])
        };
        packets.extend(sender.tables(streams));
        for (track, pid) in pids.into_iter().enumerate() {
            let data = pes(0xc0, clock(number * BLOCK), None, &aac(track as u8, 100));
            packets.extend(sender.send(pid, &data));
        }
    }
    let bytes = store(&packets, 188);
    let file = open(&bytes);
    for track in 0..2 {
        let sound = read(&file, &bytes, track, 0.);
        assert_eq!(sound.len(), 80);
        let expected = &aac(track as u8, 100)[7..];
        assert!(sound.iter().all(|frame| frame.bytes == expected));
    }
}

#[test]
fn a_picture_can_be_longer_than_its_packet_can_say() {
    let way = Way {
        sizes: (150_000, 70_000),
        ..USUAL
    };
    let made = record_as(&way, 2, START);
    let bytes = store(&made.packets, 188);
    let (file, pictures, sound) = contents(&bytes);
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &made.sound);
    // Each is one stretch of the file, with other packets in the middle.
    let samples = file::samples(&file, &bytes, 0, 0.);
    assert_eq!(samples.len(), 24);
    assert!(
        samples
            .iter()
            .all(|sample| !sample.more && bytes[sample.offset as usize] == SYNC)
    );
}

#[test]
fn a_clock_that_starts_over_goes_on() {
    let start = (1 << 33) - 20 * FRAME;
    let made = record(4, start);
    let bytes = store(&made.packets, 188);
    let (file, pictures, sound) = contents(&bytes);
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &made.sound);
    assert_eq!(file.about().origin, (start + FRAME) as f64 / SECOND);
    let seconds = made.pictures[40].time as f64 / SECOND;
    let found = read(&file, &bytes, 0, seconds);
    assert_same(&found, &made.pictures[made.pictures.len() - found.len()..]);
}

#[test]
fn recordings_that_somebody_joined_play_one_after_the_other() {
    for other in [90_000, 20_000 * i64::from(SCALE), 80_000 * i64::from(SCALE)] {
        let (one, two) = (record(12, 5_000_000), record(12, other));
        let bytes = store(&[one.packets, two.packets].concat(), 188);
        let (file, pictures, sound) = contents(&bytes);
        assert_eq!(pictures.len(), 2 * one.pictures.len());
        let steps = |all: &[Shown]| {
            let mut times = times(all);
            times.sort_unstable();
            let steps = times.windows(2).map(|pair| pair[1] - pair[0]);
            steps.max().unwrap()
        };
        assert!(steps(&pictures) <= 2 * FRAME, "{other}");
        assert!(steps(&sound) <= 4 * BLOCK, "{other}");
        let bytes_of = |all: &[Shown]| all.iter().map(|it| it.bytes.clone()).collect::<Vec<_>>();
        assert_eq!(bytes_of(&pictures[144..]), bytes_of(&two.pictures));
        // The length counts both.
        let length = 24. * TURN as f64 / SECOND;
        assert!(
            (file.about().duration - length).abs() < 0.2,
            "{}",
            file.about().duration
        );
    }
}

#[test]
fn a_long_film_that_somebody_joined_counts_all_of_its_parts() {
    // Too much to read all of it for the length.
    let mut packets = Vec::new();
    for start in [900_000_000, 90_000, 400_000_000] {
        packets.extend(record_as(&LARGE, 8, start).packets);
    }
    let bytes = store(&packets, 188);
    let (file, reads) = opening(&bytes);
    let length = 24. * TURN as f64 / SECOND;
    let found = file.about().duration;
    assert!((found - length).abs() < 0.3, "{found} and not {length}");
    let size: usize = reads.iter().sum();
    assert!(reads.len() < 20 && 2 * size < bytes.len(), "{reads:?}");
    // The clock says nothing about the order, but the length does.
    let late = file.about().origin + 20. * TURN as f64 / SECOND;
    let found = read(&file, &bytes, 0, late);
    assert_eq!(found.len(), 4 * GROUP.len());
}

#[test]
fn something_else_can_follow_a_film() {
    let made = record(40, START);
    let whole = store(&made.packets, 188);
    let length = open(&whole).about().duration;
    let filled = packet(NULL, false, 0, &[7; 184]);
    let rests = [store(&vec![filled; 8_000], 188), vec![0; 700_000]];
    for rest in rests {
        let bytes = [&whole[..], &rest].concat();
        let (file, pictures, sound) = contents(&bytes);
        assert_eq!(file.about().duration, length);
        assert_same(&pictures, &made.pictures);
        assert_same(&sound, &made.sound);
    }
}

#[test]
fn a_film_without_an_end_that_anybody_finds_still_plays() {
    let made = record(12, START);
    let other = packet(900, false, 0, &[9; 184]);
    let bytes = store(&[made.packets, vec![other; 50_000]].concat(), 188);
    let (file, pictures, sound) = contents(&bytes);
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &made.sound);
    // The length follows from the bytes.
    assert!(file.about().duration > 12. * TURN as f64 / SECOND);
}

#[test]
fn a_film_behind_thousands_of_other_streams_opens_at_once() {
    let made = record(4, START);
    let mut sender = Sender::default();
    let others: Vec<(u16, u16)> = (2..=250).map(|number| (number, 1_000 + number)).collect();
    let mut packets = sender.send(0, &list(&[&others[..], &[(1, MAPS)]].concat()));
    // None of their streams is in the file.
    let streams: Vec<_> = (0..60)
        .map(|index| (0x1b, 4_000 + index, &[][..]))
        .collect();
    for &(number, pid) in &others {
        packets.extend(sender.send(pid, &map(number, &[], &streams)));
    }
    packets.extend(vec![packet(900, false, 0, &[9; 184]); 30_000]);
    packets.extend(made.packets.into_iter().filter(|packet| pid(packet) != 0));
    // Looking at all of them again after every packet would take a minute.
    let began = std::time::Instant::now();
    let (_, pictures, sound) = contents(&store(&packets, 188));
    assert!(began.elapsed().as_secs() < 5);
    assert_same(&pictures, &made.pictures);
    assert_same(&sound, &made.sound);
}

#[test]
fn a_length_that_no_file_has_does_no_harm() {
    let bytes = store(&record(12, START).packets, 188);
    let part = |offset: u64, count: usize| {
        let mut part = vec![0; count];
        let here = bytes.get(offset as usize..).unwrap_or_default();
        let size = here.len().min(count);
        part[..size].copy_from_slice(&here[..size]);
        part
    };
    let hosts: [fn(&mut Opening); 2] = [|_| (), Opening::in_order];
    for (size, tell) in [1 << 50, 1 << 60, i64::MAX as u64, u64::MAX]
        .into_iter()
        .flat_map(|size| hosts.map(|tell| (size, tell)))
    {
        let mut opening = Opening::new(size);
        opening.alone();
        opening.equipped();
        tell(&mut opening);
        let mut step = opening.start();
        let file = loop {
            match step {
                file::Step::Read { offset, count } => step = opening.provide(&part(offset, count)),
                file::Step::Done(file) => break file,
            }
        };
        assert_eq!(file.is_some(), size == 1 << 50, "{size}");
        // Some years are enough for every guess.
        assert!(file.as_ref().is_none_or(|file| file.about().duration < 4e8));
        for seconds in [0., 1e9, f64::INFINITY] {
            let Some(file) = &file else { break };
            let mut cursor = file.seek(0, seconds).unwrap();
            for _ in 0..20 {
                if let file::Step::Read { offset, count } = file.next(&mut cursor) {
                    cursor.provide(&part(offset, count));
                }
            }
        }
    }
}

#[test]
fn a_few_zeros_behind_a_long_last_picture_cost_nothing() {
    let way = Way {
        picture: |number, turn, size| {
            let size = if number == 47 { 400_000 } else { size };
            avc(number as u8, turn == 0, size)
        },
        ..USUAL
    };
    let made = record_as(&way, 4, START);
    let mut bytes = store(&made.packets, 188);
    let count = opening(&bytes).1.len();
    for zeros in [10, 1_000, 10_000] {
        bytes.resize(made.packets.len() * 188 + zeros, 0);
        let (file, reads) = opening(&bytes);
        assert!(reads.len() <= count, "{zeros}: {reads:?}");
        assert_same(&read(&file, &bytes, 0, 0.), &made.pictures);
    }
}

#[test]
fn the_empty_rest_of_a_file_is_not_read() {
    let made = record_as(&LARGE, 30, START);
    let whole = store(&made.packets, 188);
    let length = open(&whole).about().duration;
    // From the last one on, a look at the end sees only a few packets of the film.
    let look = opening(&whole).1[1];
    for rest in [3 << 20, 9 << 20, 40 << 20, 16 * look - 3 * 188] {
        let bytes = [&whole[..], &vec![0; rest]].concat();
        let (file, reads) = opening(&bytes);
        assert_eq!(file.about().duration, length);
        let size: usize = reads.iter().sum();
        assert!(reads.len() < 22 && size < 2_000_000, "{rest}: {reads:?}");
        for (track, expected) in [&made.pictures, &made.sound].into_iter().enumerate() {
            assert_same(&read(&file, &bytes, track, 0.), expected);
            assert!(reach(&file, &bytes, track) < whole.len() + 300_000);
        }
    }
    // A hole in a film is not its end, if most of the file is film.
    let mut bytes = [&whole[..], &vec![0; 3 << 20]].concat();
    for part in 1..8 {
        let hole = whole.len() / 8 * part;
        bytes[hole..][..200_000].fill(0);
        let file = open(&bytes);
        assert_eq!(file.about().duration, length, "{part}");
        let found = read(&file, &bytes, 0, length);
        assert_eq!(found.last(), made.pictures.last());
        bytes[hole..][..200_000].copy_from_slice(&whole[hole..][..200_000]);
    }
}

#[test]
fn sound_that_changes_with_the_next_film_says_what_it_needs() {
    // One channel instead of two, until the last seconds.
    const SINGLE: std::ops::Range<i64> = START + 30 * TURN..START + 55 * TURN;
    let way = Way {
        frame: |time, mut frame| {
            if SINGLE.contains(&time) {
                frame[2] &= 0xfe;
                frame[3] = 0x40 | frame[3] & 0x3f;
            }
            frame
        },
        ..USUAL
    };
    let made = record_as(&way, 60, START);
    let bytes = store(&made.packets, 188);
    let (file, _, sound) = contents(&bytes);
    assert_same(&sound, &made.sound);
    let usual = &file.about().tracks[1];
    assert_eq!((usual.channels, &usual.config[..]), (2, &[0x11, 0x90][..]));
    let single = file::Track {
        channels: 1,
        config: vec![0x11, 0x88],
        ..usual.clone()
    };
    let first = |from: i64| made.sound.iter().find(|frame| frame.time >= from);
    let [single, usual] = [(SINGLE.start, single), (SINGLE.end, usual.clone())]
        .map(|(from, track)| (first(from).unwrap().time, track));
    let seek = |time: i64| changes(&file, &bytes, 1, time as f64 / SECOND);
    assert_eq!(seek(START), [single.clone(), usual.clone()]);
    // Whoever begins there gets to know it with the first frame.
    let found = seek(START + 40 * TURN);
    assert!(found[0].0 < START + 40 * TURN && found[0].1 == single.1);
    assert_eq!(found[1..], [usual]);
    assert!(seek(START + 57 * TURN).is_empty());
    assert!(changes(&file, &bytes, 0, 0.).is_empty());
}

#[test]
fn a_recording_that_is_there_twice_plays_twice() {
    // Opening a short file shows all of it. Both ends of a longer one have the same times as
    // if it was there once, and only the whole file could tell that it is longer.
    for (groups, known) in [(12, 24), (60, 60)] {
        let made = record(groups, START);
        let bytes = store(&[&made.packets[..], &made.packets].concat(), 188);
        let (file, pictures, sound) = contents(&bytes);
        let length = (known * TURN) as f64 / SECOND;
        assert!((file.about().duration - length).abs() < 0.2, "{groups}");
        for (found, expected) in [(&pictures, &made.pictures), (&sound, &made.sound)] {
            let (first, second) = found.split_at(expected.len());
            assert_same(first, expected);
            let shift = second[0].time - expected[0].time;
            assert!((shift - groups * TURN).abs() < 4 * FRAME, "{shift}");
            let later = expected.iter().map(|it| Shown {
                time: it.time + shift,
                ..it.clone()
            });
            assert_same(second, &later.collect::<Vec<_>>());
        }
    }
}

#[test]
fn pictures_that_need_what_came_before_the_start_are_left_out() {
    // A picture that a decoder can start with, but not a fresh start: the two that follow it
    // are shown before it and refer to the group before.
    let way = Way {
        picture: |number, turn, size| {
            let mut picture = avc(number as u8, turn == 0 && number == 0, size);
            if turn == 0 && number > 0 {
                let mark = [0, 0, 0, 1, 9, 0xf0];
                let headers = [&[0, 0, 0, 1], SPS, &[0, 0, 0, 1], PPS].concat();
                let message = [0, 0, 0, 1, 6, 6, 1, 0xc4, 0x80];
                let rest = picture.split_off(mark.len());
                picture = [&mark[..], &headers, &message, &rest].concat();
            }
            picture
        },
        ..USUAL
    };
    let mut made = record_as(&way, 4, START);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    assert_same(&read(&file, &bytes, 0, 0.), &made.pictures);
    // The numbers of the usual group leave nothing in front of its first picture, so say that
    // it is shown later than the next ones.
    let mut sender = Sender::default();
    let mut packets = sender.tables(&[(0x1b, PICTURES, &[])]);
    let order = [2, 0, 1, 5, 3, 4];
    made.pictures.clear();
    for number in 0..36 {
        let (group, turn) = (number / 6, number % 6);
        let time = START + (group * 6 + order[turn as usize] + 1) * FRAME;
        let bytes = (way.picture)(number, turn, 600);
        let decode = clock(START + number * FRAME);
        packets.extend(sender.send(PICTURES, &pes(0xe0, clock(time), decode, &bytes)));
        made.pictures.push(Shown {
            time,
            duration: FRAME as u64,
            key: turn == 0,
            bytes,
        });
    }
    let bytes = store(&packets, 188);
    let file = open(&bytes);
    // The very first picture is a fresh start, and nobody misses anything.
    assert_same(&read(&file, &bytes, 0, 0.), &made.pictures);
    for group in 1..6 {
        let first = group * 6;
        let expected = [&made.pictures[first..=first], &made.pictures[first + 3..]].concat();
        let seconds = made.pictures[first].time as f64 / SECOND;
        assert_same(&read(&file, &bytes, 0, seconds), &expected);
    }
}

#[test]
fn a_seek_begins_early_enough_for_a_whole_picture() {
    // Some encoders send no whole picture. They renew a part of the screen with each, and
    // say with the first one that five more make it complete.
    let way = Way {
        picture: |number, turn, size| {
            let mut picture = avc(number as u8, number == 0, size);
            if turn == 0 && number > 0 {
                let message = [0, 0, 0, 1, 6, 6, 2, 0x34, 0x40, 0x80];
                picture.splice(6..6, message);
            }
            picture
        },
        ..USUAL
    };
    let made = record_as(&way, 5, START);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    for step in 0..60 {
        let time = START + (step + 1) * FRAME;
        let ready = |it: &Shown| it.key && it.time + 5 * FRAME <= time;
        let first = made.pictures.iter().rposition(ready).unwrap_or(0);
        let found = read(&file, &bytes, 0, time as f64 / SECOND);
        assert_same(&found, &made.pictures[first..]);
    }
}

#[test]
fn pictures_can_share_their_packets() {
    let mut sender = Sender::default();
    let mut packets = sender.tables(&[(0x02, PICTURES, &[])]);
    let mut made = Vec::new();
    for group in 0..6 {
        // Only the first of five has a time.
        let time = START + 5 * group * FRAME;
        let pictures = [0, 1, 2, 3, 4].map(|turn| Shown {
            time: time + i64::from(turn) * FRAME,
            duration: FRAME as u64,
            key: turn == 0,
            bytes: mpeg2(if turn == 0 { 1 } else { 2 }, turn, 400 + usize::from(turn)),
        });
        let bytes = pictures.iter().flat_map(|picture| &picture.bytes);
        let bytes: Vec<_> = bytes.copied().collect();
        packets.extend(sender.send(PICTURES, &pes(0xe0, clock(time), None, &bytes)));
        made.extend(pictures);
    }
    let bytes = store(&packets, 188);
    let file = open(&bytes);
    assert_same(&read(&file, &bytes, 0, 0.), &made);
    let late = made[17].time as f64 / SECOND;
    assert_same(&read(&file, &bytes, 0, late), &made[15..]);
}

#[test]
fn a_film_begins_with_the_picture_that_is_shown_first() {
    // The two behind the first one are shown before it and need nothing else. The first read
    // ends somewhere around them.
    let order = [(1, 2), (3, 0), (3, 1), (2, 5), (3, 3), (3, 4)];
    for size in (250_000..258_000).step_by(400) {
        let mut sender = Sender::default();
        let mut packets = sender.tables(&[(0x02, PICTURES, &[])]);
        for (number, (kind, turn)) in (0..).zip(order) {
            let mut bytes = mpeg2(kind, turn as u16, if kind == 1 { size } else { 300 });
            if kind == 1 {
                // The group says that it needs nothing from before.
                bytes[29] = 0x40;
            }
            let (time, decode) = (START + turn * FRAME, START + (number - 1) * FRAME);
            packets.extend(sender.send(PICTURES, &pes(0xe0, clock(time), clock(decode), &bytes)));
        }
        packets.extend(vec![packet(NULL, false, 0, &[7; 184]); 2_000]);
        let bytes = store(&packets, 188);
        let file = open(&bytes);
        assert_eq!(file.about().origin, START as f64 / SECOND, "{size}");
        assert_eq!(read(&file, &bytes, 0, 0.).len(), order.len());
    }
}

#[test]
fn pictures_in_an_order_that_nobody_knows_are_declined() {
    // By this header, the order follows from a rule and not from a number in each picture.
    let mut fields = vec![(77, 8), (0, 8), (30, 8)];
    fields.extend([0, 0, 1].map(golomb));
    fields.push((1, 1));
    fields.extend([0, 0, 0, 2].map(golomb));
    fields.push((0, 1));
    fields.extend([golomb(3), golomb(1), (0b1100, 4)]);
    let sequence = [&[0x67], &bits(&fields)[..]].concat();
    let store = |stated: fn(i64) -> bool| {
        let mut sender = Sender::default();
        let mut packets = sender.tables(&[(0x1b, PICTURES, &[])]);
        for number in 0..40 {
            let mut picture = avc(number as u8, number % 10 == 0, 400);
            if let Some(at) = picture.windows(SPS.len()).position(|it| it == SPS) {
                picture.splice(at..at + SPS.len(), sequence.iter().copied());
            }
            let time = clock(START + number * FRAME).filter(|_| stated(number));
            packets.extend(sender.send(PICTURES, &pes(0xe0, time, None, &picture)));
        }
        store(&packets, 188)
    };
    let file = open(&store(|_| true));
    assert_ne!(file.about().tracks[0].held(), Some(0));
    assert!(file::open_alone(&store(|number| number % 10 == 0)).is_none());
}

#[test]
fn a_recording_can_begin_in_the_middle_of_a_picture() {
    let made = record(4, START);
    let at = middle(&made, 5);
    let bytes = store(&made.packets[at..], 188);
    let bytes = &bytes[70..];
    let (file, pictures, sound) = contents(bytes);
    assert_same(&pictures, &made.pictures[12..]);
    assert_same(&sound, &made.sound[made.sound.len() - sound.len()..]);
    // It begins with the first sound, and that is what the length counts from.
    assert_eq!(file.about().origin, sound[0].time as f64 / SECOND);
}

#[test]
fn a_recording_can_end_anywhere() {
    let made = record(3, START);
    let whole = store(&made.packets, 188);
    for end in (whole.len() / 2..whole.len()).step_by(331) {
        let bytes = &whole[..end];
        let (file, pictures, sound) = contents(bytes);
        let (last, rest) = pictures.split_last().unwrap();
        assert_same(rest, &made.pictures[..rest.len()]);
        assert!(made.pictures[rest.len()].bytes.starts_with(&last.bytes));
        assert_same(&sound, &made.sound[..sound.len()]);
        let end = pictures.iter().map(|it| it.time + FRAME).max();
        let end = end.max(sound.last().map(|it| it.time + BLOCK)).unwrap();
        let expected = (end - START - FRAME) as f64 / SECOND;
        assert!((file.about().duration - expected).abs() < 1e-9);
    }
}

#[test]
fn a_track_without_a_packet_is_none() {
    let mut sender = Sender::default();
    let streams: &[(u8, u16, &[u8])] = &[
        (0x1b, PICTURES, &[]),
        (0x81, 400, &[]),
        (0x06, 401, b"\x59\x08swe\x10\0\x01\0\x01"),
        (0x06, 402, b"\x05\x04Opus"),
    ];
    let mut packets = sender.tables(streams);
    for number in 0..30 {
        let time = clock(START + number * FRAME);
        let bytes = avc(number as u8, number % 10 == 0, 400);
        packets.extend(sender.send(PICTURES, &pes(0xe0, time, None, &bytes)));
        packets.extend(sender.send(402, &pes(0xbd, time, None, b"nobody reads this")));
    }
    let bytes = store(&packets, 188);
    let file = open(&bytes);
    // Captions are rare. So that there was none at the start says nothing.
    let codecs: Vec<_> = file
        .about()
        .tracks
        .iter()
        .map(|track| track.codec)
        .collect();
    assert_eq!(codecs, ["h264", "dvb_subtitle", "opus"]);
    assert_eq!(read(&file, &bytes, 1, 0.), []);
    assert!(file.seek(2, 0.).is_none());
    assert_eq!(read(&file, &bytes, 0, 0.).len(), 30);
}

const SIGNS: u16 = 258;

/// A recording with subtitles: when they are due, and how many bytes they have. Each is
/// sent half a second before that. Also what a reader gets of them.
fn subtitled(groups: i64, signs: &[(i64, usize)]) -> (Recording, Vec<Shown>) {
    let mut made = record(groups, START);
    let mut sender = Sender::default();
    let streams: &[(u8, u16, &[u8])] = &[
        (0x1b, PICTURES, &[]),
        (0x0f, SOUND, b"\x0a\x04eng\0"),
        (0x06, SIGNS, b"\x59\x08swe\x10\0\x01\0\x02"),
    ];
    let make = |(number, &(time, size)): (usize, &(i64, usize))| {
        let mut bytes = b"\x20\0\x0f".to_vec();
        bytes.resize(size, number as u8);
        Shown {
            time,
            duration: 0,
            key: true,
            bytes,
        }
    };
    let signs: Vec<_> = signs.iter().enumerate().map(make).collect();
    let mut coming = signs.iter().peekable();
    let mut now = START;
    let mut packets = Vec::new();
    for packet in std::mem::take(&mut made.packets) {
        match pid(&packet) {
            0 => {
                packets.extend(sender.tables(streams));
                while let Some(sign) = coming.next_if(|sign| sign.time < now + i64::from(SCALE) / 2)
                {
                    let data = pes(0xbd, clock(sign.time), None, &sign.bytes);
                    packets.extend(sender.send(SIGNS, &data));
                }
                now += TURN;
            }
            MAPS => {}
            _ => packets.push(packet),
        }
    }
    assert!(coming.next().is_none());
    made.packets = packets;
    (made, signs)
}

/// The times of the subtitles that somebody gets who looks at a moment, if those can be
/// some seconds old.
fn due(file: &File, bytes: &[u8], seconds: f64, lead: f64) -> Vec<i64> {
    let mut cursor = file.seek(2, seconds).unwrap();
    cursor.lead(lead);
    let mut found = Vec::new();
    loop {
        match file.next(&mut cursor) {
            file::Step::Read { offset, count } => {
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            file::Step::Done(Some(sample)) if sample.more => {}
            file::Step::Done(Some(sample)) => found.push(sample.time),
            file::Step::Done(None) => return found,
        }
    }
}

#[test]
fn subtitles_come_one_by_one_and_can_be_far_apart() {
    let after = |seconds: i64| START + seconds * i64::from(SCALE);
    let signs = [
        (after(5), 3_000),
        (after(8), 31),
        (after(9), 60_000),
        // Two that are due at once, as larger ones are.
        (after(9), 184),
        (after(80), 700),
    ];
    let (made, signs) = subtitled(200, &signs);
    for step in STEPS {
        let bytes = store(&made.packets, step);
        let file = open(&bytes);
        let track = &file.about().tracks[2];
        assert_eq!((track.kind, track.codec), (Kind::Text, "dvb_subtitle"));
        assert_eq!(
            (&*track.language, &track.config[..]),
            ("swe", &[0, 1, 0, 2][..])
        );
        assert_same(&read(&file, &bytes, 2, 0.), &signs);
        assert_same(&read(&file, &bytes, 0, 0.), &made.pictures);
        assert_same(&read(&file, &bytes, 1, 0.), &made.sound);
    }
}

#[test]
fn a_seek_finds_the_subtitles_that_can_still_be_on_the_screen() {
    let after = |seconds: i64| START + seconds * i64::from(SCALE);
    let signs: Vec<_> = (1..60).map(|second| (after(second), 500)).collect();
    let (made, signs) = subtitled(130, &signs);
    let bytes = store(&made.packets, 188);
    let file = open(&bytes);
    for moment in [0, 3, 20, 41, 59] {
        let seconds = after(moment) as f64 / SECOND;
        for (lead, most) in [(0., 0), (4., 4), (1e300, 10)] {
            let found = due(&file, &bytes, seconds, lead);
            assert!(times(&signs).ends_with(&found), "{moment} {lead}");
            let early = after(moment) - found[0];
            // It begins to read up to three seconds before that.
            let range = most.min(moment - 1)..=most + 4;
            assert!(
                range.contains(&(early / i64::from(SCALE))),
                "{moment} {lead}: {early}"
            );
        }
    }
    // Behind the last one there is none. The clock goes on to the end.
    let mut cursor = file.seek(2, 1e300).unwrap();
    while let file::Step::Read { offset, count } = file.next(&mut cursor) {
        cursor.provide(&bytes[offset as usize..][..count]);
    }
    let last = made.pictures.iter().map(|it| it.time).max().unwrap();
    assert!(cursor.reached().unwrap() >= last - 4 * FRAME);
}

#[test]
fn subtitles_say_nothing_about_the_length_of_a_film() {
    let end = START + 25 * TURN;
    let (made, signs) = subtitled(25, &[(end - 1, 500)]);
    let bytes = store(&made.packets, 188);
    let plain = store(&record(25, START).packets, 188);
    let (file, plain) = (open(&bytes), open(&plain));
    assert_eq!(file.about().duration, plain.about().duration);
    assert_same(&read(&file, &bytes, 2, 0.), &signs);
}

#[test]
fn what_nobody_here_can_play_is_declined() {
    let mut sender = Sender::default();
    let mut packets = sender.tables(&[(0x06, 402, b"\x05\x04Opus")]);
    for number in 0..30 {
        let time = clock(START + number * FRAME);
        packets.extend(sender.send(402, &pes(0xbd, time, None, b"nobody reads this")));
    }
    assert!(file::open_alone(&store(&packets, 188)).is_none());
    // Tables alone are no film either, and neither is a file without them.
    let mut tables = Vec::new();
    for _ in 0..30 {
        tables.extend(sender.tables(&[(0x1b, PICTURES, &[])]));
    }
    assert!(file::open_alone(&store(&tables, 188)).is_none());
    let mut made = record(1, START);
    made.packets.retain(|packet| pid(packet) != MAPS);
    assert!(file::open_alone(&store(&made.packets, 188)).is_none());
    assert!(file::open_alone(&[SYNC; 5_000]).is_none());
}

#[test]
fn a_radio_station_has_sound_alone() {
    let mut sender = Sender::default();
    let mut packets = sender.tables(&[(0x81, SOUND, b"\x0a\x04deu\0")]);
    let mut expected = Vec::new();
    for number in 0..200 {
        let time = START + number * 2880;
        let bytes = ac3(number as u8);
        packets.extend(sender.send(SOUND, &pes(0xbd, clock(time), None, &bytes)));
        expected.push(Shown {
            time,
            duration: 2880,
            key: true,
            bytes,
        });
    }
    let bytes = store(&packets, 188);
    let file = open(&bytes);
    let track = &file.about().tracks[0];
    assert_eq!(
        (track.codec, track.channels, track.sample_rate),
        ("ac3", 1, 48_000)
    );
    assert_same(&read(&file, &bytes, 0, 0.), &expected);
    let found = read(&file, &bytes, 0, 5.);
    assert_same(&found, &expected[expected.len() - found.len()..]);
    assert!((4 * 90_000..=5 * 90_000).contains(&found[0].time));
}

#[test]
fn a_disc_has_two_kinds_of_sound_in_one_stream() {
    // The header says at its end which kind it is.
    let head = |part: u8, time: i64| {
        let mut head = pes(0xfd, clock(time), None, &[]);
        head[4..6].fill(0);
        head[7] |= 1;
        head[8] += 3;
        head.extend([0x0f, 0x81, part]);
        head
    };
    let mut sender = Sender::default();
    let mut packets = sender.send(0, &list(&[(1, MAPS)]));
    let streams: &[(u8, u16, &[u8])] = &[(0x1b, PICTURES, &[]), (0x83, SOUND, &[])];
    packets.extend(sender.send(MAPS, &map(1, b"\x05\x04HDMV", streams)));
    for number in 0..30 {
        let time = START + number * 2880;
        let bytes = avc(number as u8, number % 10 == 0, 400);
        packets.extend(sender.send(PICTURES, &pes(0xe0, clock(time), None, &bytes)));
        let other = [&head(0x72, time)[..], b"for newer decoders"].concat();
        packets.extend(sender.send(SOUND, &other));
        packets.extend(sender.send(SOUND, &[head(0x76, time), ac3(number as u8)].concat()));
    }
    let bytes = store(&packets, 192);
    let file = open(&bytes);
    let codecs: Vec<_> = file
        .about()
        .tracks
        .iter()
        .map(|track| track.codec)
        .collect();
    assert_eq!(codecs, ["h264", "truehd", "ac3"]);
    let sound = read(&file, &bytes, 2, 0.);
    assert_eq!(sound.len(), 30);
    assert!(
        sound
            .iter()
            .zip(0..)
            .all(|(frame, number)| frame.bytes == ac3(number))
    );
}

#[test]
fn plain_sound_of_a_disc_is_ready_to_play() {
    let mut sender = Sender::default();
    let mut packets = sender.send(0, &list(&[(1, MAPS)]));
    // The second one has more channels, in an order of its own.
    let streams: &[(u8, u16, &[u8])] = &[(0x80, SOUND, &[]), (0x80, SOUND + 1, &[])];
    packets.extend(sender.send(MAPS, &map(1, b"\x05\x04HDMV", streams)));
    for number in 0..400 {
        let time = START + number * 450;
        let bytes = pcm(number as u8);
        packets.extend(sender.send(SOUND, &pes(0xbd, clock(time), None, &bytes)));
        let other = [&[0x0b, 0x40, 0x91, 0x40][..], &[0; 2880]].concat();
        packets.extend(sender.send(SOUND + 1, &pes(0xbd, clock(time), None, &other)));
    }
    let bytes = store(&packets, 192);
    let file = open(&bytes);
    let about = |track: &file::Track| (track.codec, track.channels, track.sample_rate);
    let found: Vec<_> = file.about().tracks.iter().map(about).collect();
    assert_eq!(found, [("pcm_s16be", 2, 48_000), ("pcm_bluray", 6, 48_000)]);
    assert!(file.seek(1, 0.).is_none());
    let sound = read(&file, &bytes, 0, 0.);
    assert_eq!(sound.len(), 400);
    for (number, block) in (0..).zip(&sound) {
        assert_eq!(block.time, START + number * 450);
        assert_eq!(block.bytes, pcm(number as u8)[4..]);
    }
}

#[test]
fn samples_that_nobody_can_play_are_passed_over() {
    let mut sender = Sender::default();
    let mut packets = sender.send(0, &list(&[(1, MAPS)]));
    let streams: &[(u8, u16, &[u8])] = &[(0x80, SOUND, &[])];
    packets.extend(sender.send(MAPS, &map(1, b"\x05\x04HDMV", streams)));
    let surround = [&[0x0b, 0x40, 0x91, 0x40][..], &[0; 2880]].concat();
    let deep = [&[0x05, 0xa0, 0x31, 0xc0][..], &[3; 1440]].concat();
    for number in 0..400 {
        // The menu is in stereo, the trailer is not, and the film has more bits.
        let bytes = match number {
            0..100 => pcm(1),
            100..200 => surround.clone(),
            _ => deep.clone(),
        };
        let stamp = clock(START + number * 450);
        packets.extend(sender.send(SOUND, &pes(0xbd, stamp, None, &bytes)));
    }
    let bytes = store(&packets, 192);
    let file = open(&bytes);
    let sound = read(&file, &bytes, 0, 0.);
    let expected = (0..100).chain(200..400);
    let expected: Vec<_> = expected.map(|number| START + number * 450).collect();
    assert_eq!(times(&sound), expected);
    let [(time, track)] = &changes(&file, &bytes, 0, 0.)[..] else {
        panic!("one change is enough");
    };
    assert_eq!(*time, START + 200 * 450);
    assert_eq!((track.codec, track.channels), ("pcm_s24be", 2));
    // A seek to what nobody can play finds what comes behind it.
    let sound = read(&file, &bytes, 0, (START + 150 * 450) as f64 / SECOND);
    assert_eq!(sound[0].time, START + 200 * 450);
}

#[test]
fn sound_in_the_framing_of_broadcasts_comes_out_of_it() {
    // A frame that says how it is coded, for AAC in stereo at 48 kHz.
    let frame = b"\x56\xe0\x0c\x20\x00\x11\x90\x1f\xe0\x08\x42\x86\xcb\x0e\x5a";
    let mut sender = Sender::default();
    let mut packets = sender.tables(&[(0x11, SOUND, &[])]);
    for number in 0..60 {
        let data = pes(0xc0, clock(START + number * BLOCK), None, frame);
        packets.extend(sender.send(SOUND, &data));
    }
    let bytes = store(&packets, 188);
    let file = open(&bytes);
    let track = &file.about().tracks[0];
    assert_eq!((track.codec, &track.packing), ("aac", &Packing::Latm));
    assert_eq!(
        (&track.config[..], track.sample_rate, track.channels),
        (&[0x11, 0x90][..], 48_000, 2)
    );
    let sound = read(&file, &bytes, 0, 0.);
    assert_eq!(sound.len(), 60);
    let (_, inner) = crate::transmux::read_latm(frame).unwrap();
    assert!(
        sound
            .iter()
            .all(|it| it.bytes == inner && it.duration == BLOCK as u64)
    );
}

#[test]
fn a_stretch_gives_back_the_bytes_of_one_stream() {
    let made = record(1, START);
    for step in STEPS {
        let bytes = store(&made.packets, step);
        let file = open(&bytes);
        let sample = file::samples(&file, &bytes, 0, 0.)[0];
        let stretch = &bytes[sample.offset as usize..][..sample.size as usize];
        let mut whole = Vec::new();
        unpack(step, stretch, &mut whole);
        assert_eq!(whole, made.pictures[0].bytes);
        // Whatever a caller hands over, it gets no more than that has.
        for size in 0..stretch.len() {
            let mut part = Vec::new();
            unpack(step, &stretch[..size], &mut part);
            assert!(part.len() <= size && whole.starts_with(&part), "{size}");
        }
    }
    // What does not begin like a packet is none.
    let (mut bytes, _) = stretch(&[7; 500]);
    bytes[2 * PACKET] = 0;
    let mut rest = Vec::new();
    unpack(PACKET, &bytes, &mut rest);
    assert_eq!(rest, [7; 500 - 184]);
}
