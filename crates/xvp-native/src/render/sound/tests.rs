use super::*;
use crate::{
    playback::{
        Format, Lane,
        testing::{Dice, format, packet},
    },
    render::tape::Depth,
};
use std::sync::Arc;

const RATE: Timescale = Timescale::new(48_000).unwrap();
const SHAPE: Shape = Shape {
    rate: RATE,
    channels: 2,
    speakers: 3,
    depth: Depth::Short,
};
const ROOM: Time = Time::from_millis(1000);

fn ms(milliseconds: i64) -> Time {
    Time::from_millis(milliseconds)
}

fn codec(name: &'static str) -> Arc<Format> {
    let mut format = format(1, Lane::Sound);
    Arc::make_mut(&mut format).track.codec = name;
    format
}

/// What decoders do to sound. I saw all of this on Android.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Habit {
    /// One block for each packet, with its time.
    None,
    /// The first samples are missing, and as many too many come at the end.
    Skips,
    /// It counts the time by itself, from the first packet on.
    Counts,
    /// It does both, and does not count what it left out.
    SkipsAndCounts,
    /// The first packet gives nothing.
    Overlaps,
    /// Three blocks for each packet, all with its time.
    Splits,
}

/// So many are missing at the start.
const SKIPPED: usize = 529;

/// A decoder whose samples say where they belong.
struct Decoder {
    habit: Habit,
    count: usize,
    first: i64,
    given: i64,
}

type Blocks = Vec<(i64, Vec<u32>)>;

impl Decoder {
    fn new(habit: Habit) -> Self {
        Self {
            habit,
            count: 0,
            first: 0,
            given: 0,
        }
    }

    fn decode(&mut self, key: i64, sound: &[u32]) -> Blocks {
        self.count += 1;
        match self.habit {
            Habit::None => vec![(key, sound.to_vec())],
            Habit::Splits => sound.chunks(500).map(|part| (key, part.to_vec())).collect(),
            Habit::Overlaps if self.count == 1 => Vec::new(),
            Habit::Overlaps => vec![(key, sound.to_vec())],
            Habit::Counts | Habit::SkipsAndCounts => {
                let skips = self.count == 1 && self.habit == Habit::SkipsAndCounts;
                let sound = &sound[if skips { SKIPPED } else { 0 }..];
                if self.count == 1 {
                    self.first = key;
                }
                let key = self.first + self.given * 1_000_000 / 48_000;
                self.given += sound.len() as i64;
                vec![(key, sound.to_vec())]
            }
            Habit::Skips if self.count == 1 => vec![(key, sound[SKIPPED..].to_vec())],
            Habit::Skips => vec![(key, sound.to_vec())],
        }
    }

    /// The rest, and a fresh start.
    fn drain(&mut self) -> Blocks {
        let skips = matches!(self.habit, Habit::Skips | Habit::SkipsAndCounts);
        let has_more = skips && self.count > 0;
        *self = Self::new(self.habit);
        vec![(0, vec![7; if has_more { SKIPPED } else { 0 }])]
    }
}

/// Everything from the packets to the ear.
struct Player {
    sound: Sound,
    decoder: Decoder,
    heard: Vec<u32>,
    drains: usize,
}

impl Player {
    fn new(habit: Habit, start: Time) -> Self {
        let mut sound = Sound::new(ROOM);
        sound.flush();
        sound.begin(start);
        Self {
            sound,
            decoder: Decoder::new(habit),
            heard: Vec::new(),
            drains: 0,
        }
    }

    fn take(&mut self, blocks: Blocks) {
        for (key, frames) in blocks {
            let bytes: Vec<_> = frames
                .iter()
                .flat_map(|frame| frame.to_le_bytes())
                .collect();
            let mut block = self.sound.decoded(key, SHAPE, bytes.len());
            while !self.sound.put(&mut block, &bytes) {
                self.listen(400);
            }
        }
    }

    /// The device takes up to so many frames, and plays them.
    fn listen(&mut self, frames: usize) {
        let Some(tape) = self.sound.tape() else {
            return;
        };
        let next = tape.next(Time::MAX);
        let next = next.start..next.end.min(next.start + frames * 4);
        let (parts, _) = tape.memory()[next.clone()].as_chunks::<4>();
        let parts = parts.iter().copied().map(u32::from_le_bytes);
        self.heard.extend(parts);
        tape.gave(next.len());
        tape.release(tape.given());
    }

    fn drain(&mut self, next: Option<&Packet>) {
        let rest = self.decoder.drain();
        self.take(rest);
        self.sound.finish(next);
        self.drains += 1;
    }

    fn flush(&mut self, at: Time) {
        self.sound.flush();
        self.sound.begin(at);
        self.heard.clear();
    }

    fn skip(&mut self, to: Time) {
        self.sound.skip(to);
        self.heard.clear();
    }

    fn feed(&mut self, packet: &Packet, frames: &[u32]) {
        if !self.sound.follows(packet) {
            self.drain(Some(packet));
        }
        let key = self.sound.feed(packet);
        let blocks = self.decoder.decode(key, frames);
        self.take(blocks);
    }

    /// Everything until the end, as one list of frames.
    fn end(mut self) -> Vec<u32> {
        self.drain(None);
        while self.sound.tape().unwrap().waiting() > Time::ZERO {
            self.listen(1000);
        }
        self.heard
    }
}

/// Packets of a recording between two frames. All have as many samples, but the last one
/// can say that it is shorter. Times are rounded.
fn record(
    format: &Arc<Format>,
    frames: std::ops::Range<i64>,
    round: fn(Time) -> Time,
) -> Vec<(Packet, Vec<u32>)> {
    let mut packets = Vec::new();
    let mut at = frames.start;
    while at < frames.end {
        let present = round(RATE.time(at));
        let duration = round(RATE.time((at + SIZE).min(frames.end))) - present;
        let packet = packet(format, present, duration, true);
        packets.push((packet, numbers(at..at + SIZE)));
        at += SIZE;
    }
    packets[0].0.fresh = true;
    packets
}

/// Frames that say where they belong. Silence is zero, so they begin with a large number.
fn numbers(frames: std::ops::Range<i64>) -> Vec<u32> {
    let frame = |frame: i64| u32::try_from(frame + 1_000_000).unwrap();
    frames.map(frame).collect()
}

fn exactly(time: Time) -> Time {
    time
}

fn to_milliseconds(time: Time) -> Time {
    ms((time.as_seconds() * 1000.).round() as i64)
}

const HABITS: [(Habit, &str); 6] = [
    (Habit::None, "aac"),
    (Habit::Skips, "mp3"),
    (Habit::SkipsAndCounts, "mp3"),
    (Habit::Counts, "opus"),
    (Habit::Overlaps, "vorbis"),
    (Habit::Splits, "flac"),
];

/// Samples in a packet. MP3 has always as many.
const SIZE: i64 = 1152;

/// Samples that a decoder has nothing for at the start.
fn lost(habit: Habit) -> i64 {
    match habit {
        Habit::Skips | Habit::SkipsAndCounts => SKIPPED as i64,
        Habit::Overlaps => SIZE,
        _ => 0,
    }
}

fn silence(frames: i64) -> Vec<u32> {
    vec![0; frames as usize]
}

/// Compare long lists without printing them.
fn check(heard: &[u32], wanted: &[u32], habit: Habit) {
    let differ = heard.iter().zip(wanted).position(|(a, b)| a != b);
    let there = |list: &[u32]| differ.and_then(|at| list.get(at).copied());
    let found = (differ, there(heard), there(wanted));
    assert_eq!(found, (None, None, None), "{habit:?}");
    assert_eq!(heard.len(), wanted.len(), "{habit:?}");
}

#[test]
fn every_sample_is_heard_at_its_time_whatever_the_decoder_does() {
    for (habit, codec_name) in HABITS {
        for round in [exactly, to_milliseconds] {
            let format = codec(codec_name);
            let mut player = Player::new(habit, Time::ZERO);
            // Three seconds, which is more than the tape has room for.
            for (packet, frames) in record(&format, 0..150_000, round) {
                player.feed(&packet, &frames);
            }
            assert_eq!(player.drains, 0, "{habit:?}");
            let lost = lost(habit);
            let wanted = [silence(lost), numbers(lost..150_000)].concat();
            check(&player.end(), &wanted, habit);
        }
    }
}

#[test]
fn short_packets_of_mp3_do_not_get_lost() {
    // Below 32 kHz a packet has half as many samples, and almost all of the first one is
    // missing.
    let rate = Timescale::new(24_000).unwrap();
    let shape = Shape { rate, ..SHAPE };
    let format = codec("mp3");
    for counts in [false, true] {
        for round in [exactly, to_milliseconds] {
            let mut sound = Sound::new(ROOM);
            sound.flush();
            sound.begin(Time::ZERO);
            let mut given = 0;
            for n in 0..40 {
                let [from, to] = [n, n + 1].map(|n| round(rate.time(n * 576)));
                let mut key = sound.feed(&packet(&format, from, to - from, n == 0));
                if counts {
                    key = stamp(Time::ZERO) + given * 1_000_000 / 24_000;
                }
                let frames = if n == 0 { 47 } else { 576 };
                given += frames;
                let bytes = vec![1; frames as usize * 4];
                let mut block = sound.decoded(key, shape, bytes.len());
                assert!(sound.put(&mut block, &bytes));
                // It begins with silence for what is missing.
                let end = sound.tape().unwrap().end();
                assert_eq!(end, rate.time((n + 1) * 576), "{counts} {n}");
            }
        }
    }
}

#[test]
fn a_seek_begins_with_the_sample_of_its_position() {
    for (habit, codec_name) in HABITS {
        let format = codec(codec_name);
        // Some packets before the position are for the decoder, and it lies within one.
        let mut player = Player::new(habit, RATE.time(100_500));
        for (mut packet, frames) in record(&format, 98_000..110_000, exactly) {
            packet.shown = packet.present + packet.duration > RATE.time(100_500);
            player.feed(&packet, &frames);
        }
        check(&player.end(), &numbers(100_500..110_000), habit);
    }
}

#[test]
fn a_recording_can_end_within_a_packet_and_another_one_follows() {
    for (habit, codec_name) in HABITS {
        let format = codec(codec_name);
        let mut player = Player::new(habit, Time::ZERO);
        for (packet, frames) in record(&format, 0..9_300, exactly) {
            player.feed(&packet, &frames);
        }
        // The first packet of the next one is only for the decoder.
        let mut second = record(&format, 9_300 - SIZE..20_000, exactly);
        second[0].0.shown = false;
        for (packet, frames) in second {
            player.feed(&packet, &frames);
        }
        assert_eq!(player.drains, 1);
        let lost = lost(habit);
        let wanted = [silence(lost), numbers(lost..20_000)].concat();
        check(&player.end(), &wanted, habit);
    }
}

#[test]
fn rounded_times_take_no_samples_from_the_end() {
    // Ten packets of AAC last 213 1/3 ms, and the file says 213.
    const END: i64 = 10 * 1024;
    let format = codec("aac");
    let mut player = Player::new(Habit::None, Time::ZERO);
    for start in [0, END] {
        for at in (start..start + END).step_by(1024) {
            let [from, to] = [at, at + 1024].map(|at| to_milliseconds(RATE.time(at)));
            let mut packet = packet(&format, from, to - from, true);
            packet.fresh = at == start;
            player.feed(&packet, &numbers(at..at + 1024));
        }
    }
    assert_eq!(player.drains, 1);
    check(&player.end(), &numbers(0..2 * END), Habit::None);
}

#[test]
fn a_little_padding_behind_the_end_is_not_heard() {
    // It is so little that it could come from the times alone, but these are exact.
    const PADDING: i64 = 60;
    const END: i64 = 8 * SIZE - PADDING;
    let mut format = codec("aac");
    Arc::make_mut(&mut format).track.scale = 48_000;
    let first = record(&format, 0..END, exactly);
    let second = record(&format, END..20_000, exactly);
    let mut player = Player::new(Habit::None, Time::ZERO);
    for (packet, frames) in &first {
        player.feed(packet, frames);
    }
    check(&player.end(), &numbers(0..END), Habit::None);
    // The same if something follows.
    let mut player = Player::new(Habit::None, Time::ZERO);
    for (packet, frames) in first.iter().chain(&second) {
        player.feed(packet, frames);
    }
    assert_eq!(player.drains, 1);
    check(&player.end(), &numbers(0..20_000), Habit::None);
}

#[test]
fn a_song_is_heard_to_its_end_while_the_decoder_settles_for_the_next_one() {
    // The first packet of Opus begins with 6.5 ms that nobody should hear. In a file with
    // several songs, the one before still plays there.
    const SETTLING: i64 = 312;
    let format = codec("opus");
    for habit in [Habit::None, Habit::Counts, Habit::Splits] {
        // The first song ends with a packet, and within one.
        for end in [8 * SIZE, 8 * SIZE + 84] {
            let mut player = Player::new(habit, Time::ZERO);
            let first = record(&format, 0..end, exactly);
            let mut second = record(&format, end - SETTLING..20_000, exactly);
            second[0].1[..SETTLING as usize].fill(7);
            for (packet, frames) in first.iter().chain(&second) {
                player.feed(packet, frames);
            }
            assert_eq!(player.drains, 1);
            check(&player.end(), &numbers(0..20_000), habit);
        }
    }
}

#[test]
fn another_recording_takes_the_place_of_one_that_goes_on_for_longer() {
    let format = codec("aac");
    let mut player = Player::new(Habit::None, Time::ZERO);
    let first = record(&format, 0..12_000, exactly);
    let mut second = record(&format, 9_000..20_000, exactly);
    second.iter_mut().for_each(|(_, frames)| {
        frames.iter_mut().for_each(|frame| *frame += 1_000_000);
    });
    for (packet, frames) in first.iter().chain(&second) {
        player.feed(packet, frames);
    }
    let rest = numbers(9_000..20_000).into_iter();
    let rest = rest.map(|frame| frame + 1_000_000);
    let wanted: Vec<_> = numbers(0..9_000).into_iter().chain(rest).collect();
    check(&player.end(), &wanted, Habit::None);
}

#[test]
fn a_short_packet_ends_a_recording_even_if_nobody_says_so() {
    let format = codec("aac");
    let mut player = Player::new(Habit::None, Time::ZERO);
    let first = record(&format, 0..5_300, exactly);
    let mut second = record(&format, 5_300..9_300, exactly);
    second[0].0.fresh = false;
    for (packet, frames) in first.iter().chain(&second) {
        player.feed(packet, frames);
    }
    assert_eq!(player.drains, 1);
    check(&player.end(), &numbers(0..9_300), Habit::None);
}

#[test]
fn packets_of_flac_can_all_differ_in_length() {
    let format = codec("flac");
    let mut player = Player::new(Habit::None, Time::ZERO);
    let mut at = 0;
    for size in [4096, 512, 576, 4096, 16, 1152, 4608, 192] {
        let next = at + size;
        let duration = RATE.time(next) - RATE.time(at);
        let packet = packet(&format, RATE.time(at), duration, at == 0);
        player.feed(&packet, &numbers(at..next));
        at = next;
    }
    // No frame needs the one before, so the decoder never has to start again.
    assert_eq!(player.drains, 0);
    check(&player.end(), &numbers(0..at), Habit::None);
}

#[test]
fn holes_are_silent_and_exactly_as_long_as_they_should_be() {
    for (habit, codec_name) in HABITS {
        let format = codec(codec_name);
        let mut player = Player::new(habit, Time::ZERO);
        let first = record(&format, 0..5_760, exactly);
        // The next packets come 60 ms later, and nothing says that there is a hole.
        let mut later = record(&format, 8_640..14_400, exactly);
        later[0].0.fresh = false;
        for (packet, frames) in first.iter().chain(&later) {
            player.feed(packet, frames);
        }
        assert_eq!(player.drains, 1, "{habit:?}");
        let lost = lost(habit);
        let wanted = [
            silence(lost),
            numbers(lost..5_760),
            silence(2_880 + lost),
            numbers(8_640 + lost..14_400),
        ];
        check(&player.end(), &wanted.concat(), habit);
    }
}

#[test]
fn a_decoder_that_loses_a_packet_leaves_the_rest_where_it_is() {
    let format = codec("aac");
    let mut player = Player::new(Habit::None, Time::ZERO);
    let packets = record(&format, 0..20_000, to_milliseconds);
    for (at, (packet, frames)) in packets.iter().enumerate() {
        let key = player.sound.feed(packet);
        if at != 7 {
            let blocks = player.decoder.decode(key, frames);
            player.take(blocks);
        }
    }
    let heard = player.end();
    let [from, to] = [7 * SIZE, 8 * SIZE];
    check(&heard[..from as usize], &numbers(0..from), Habit::None);
    // The time of the next one was rounded, so it can be off by half a millisecond.
    let next = numbers(to..to + 1)[0];
    let at = heard.iter().position(|&frame| frame == next).unwrap();
    assert!(at.abs_diff(to as usize) <= 24, "{at}");
    assert!(heard[from as usize..at].iter().all(|&frame| frame == 0));
    let (rest, spare) = heard[at..].split_at((20_000 - to) as usize);
    check(rest, &numbers(to..20_000), Habit::None);
    assert!(spare.len() <= 24, "{}", spare.len());
}

#[test]
fn another_quality_takes_over_without_a_seam() {
    let one = codec("aac");
    let mut other = codec("aac");
    Arc::make_mut(&mut other).number = 2;
    let mut player = Player::new(Habit::None, Time::ZERO);
    for (packet, frames) in record(&one, 0..10_000, exactly) {
        player.feed(&packet, &frames);
    }
    // Its packets lie elsewhere, and begin with some that were heard already.
    for (mut packet, frames) in record(&other, 7_400..18_400, exactly) {
        packet.shown = packet.present >= RATE.time(9_600);
        player.feed(&packet, &frames);
    }
    check(&player.end(), &numbers(0..18_400), Habit::None);
}

#[test]
fn rounded_times_do_not_add_up() {
    // An hour of packets whose times are always a little too late.
    let format = codec("aac");
    let mut sound = Sound::new(ROOM);
    sound.flush();
    sound.begin(Time::ZERO);
    let later = |time: Time| ms((time.as_seconds() * 1000.).ceil() as i64);
    let bytes = vec![1; 1024 * 4];
    let mut given = 0;
    for n in 0..168_750 {
        let at = RATE.time(n * 1024);
        let packet = packet(&format, later(at), later(RATE.time(1024)), n == 0);
        assert!(sound.follows(&packet));
        let key = sound.feed(&packet);
        let mut block = sound.decoded(key, SHAPE, bytes.len());
        assert!(sound.put(&mut block, &bytes));
        let tape = sound.tape().unwrap();
        while !tape.next(Time::MAX).is_empty() {
            let count = tape.next(Time::MAX).len();
            tape.gave(count);
            given += count as u64 / 4;
        }
        assert!(tape.heard(given).is_some());
        tape.release(tape.given());
    }
    assert_eq!(given, 168_750 * 1024);
    assert_eq!(sound.tape().unwrap().end(), Time::from_millis(3_600_000));
}

#[test]
fn another_shape_waits_until_the_device_is_done() {
    let format = codec("aac");
    let mut sound = Sound::new(ROOM);
    sound.flush();
    sound.begin(ms(100));
    let first = packet(&format, ms(100), ms(20), true);
    let key = sound.feed(&first);
    let bytes = vec![1; 960 * 4];
    let mut block = sound.decoded(key, SHAPE, bytes.len());
    assert!(sound.put(&mut block, &bytes));
    // Now there are six channels.
    sound.finish(None);
    let second = packet(&format, ms(120), ms(20), true);
    let key = sound.feed(&second);
    let wide = Shape {
        channels: 6,
        ..SHAPE
    };
    let many = vec![2; 960 * 12];
    let mut block = sound.decoded(key, wide, many.len());
    assert!(!sound.put(&mut block, &many));
    let tape = sound.tape().unwrap();
    assert_eq!(tape.shape(), SHAPE);
    tape.gave(960 * 4);
    tape.release(ms(120));
    assert!(sound.put(&mut block, &many));
    let tape = sound.tape().unwrap();
    assert_eq!((tape.shape(), tape.end()), (wide, ms(140)));
    assert_eq!(tape.heard(0), Some(ms(120)));
}

#[test]
fn whatever_comes_in_the_tape_stays_in_order() {
    let mut dice = Dice(99);
    for round in 0..60 {
        let (habit, codec_name) = HABITS[dice.roll(6) as usize];
        let format = codec(codec_name);
        let mut player = Player::new(habit, ms(dice.roll(2000) as i64));
        let mut at = dice.roll(40_000) as i64;
        for _ in 0..100 {
            let mut packet = packet(&format, RATE.time(at), RATE.time(SIZE), true);
            packet.shown = dice.roll(8) > 0;
            packet.fresh = dice.roll(20) == 0;
            if dice.roll(10) == 0 {
                packet.duration = Time::ZERO;
            }
            player.feed(&packet, &numbers(at..at + SIZE));
            // Mostly the next one follows, but anything can happen.
            at += match dice.roll(12) {
                0 => dice.roll(60_000) as i64,
                1 => -(dice.roll(at.max(1).unsigned_abs()) as i64),
                _ => SIZE,
            };
            if dice.roll(60) == 0 {
                player.decoder.drain();
                player.flush(RATE.time(at));
            }
            if dice.roll(60) == 0 {
                player.skip(RATE.time(at));
            }
        }
        // Nothing here knows what should be heard, but nothing is heard twice, and nothing
        // backwards. Where two recordings meet, their times can be a little off.
        let heard = player.end();
        let sounds: Vec<_> = heard.iter().filter(|&&frame| frame > 7).collect();
        let back = sounds.windows(2).map(|two| two[0].saturating_sub(*two[1]));
        let most = back.max().unwrap_or(0);
        assert!(most <= 96, "round {round}: {habit:?} goes {most} back");
    }
}
