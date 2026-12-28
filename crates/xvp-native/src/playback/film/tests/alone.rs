//! Files with nothing but sound, for a player that has no other one at its side.

use super::studio::{Kind, Shot, filling};
use super::*;

/// Ticks of a packet of plain sound, and bytes of each tick.
const PART: i64 = 1_200;
const MOMENT: i64 = 4;

/// Sound in packets of so many ticks, each with the bytes that `make` gives.
fn strip(seconds: i64, lasts: i64, make: impl Fn(usize) -> Vec<u8>) -> Strip {
    let shots = (0..seconds * SCALE / lasts).map(|number| Shot {
        at: number * lasts,
        lasts,
        key: true,
        bytes: make(number as usize),
    });
    Strip {
        kind: Kind::Sound,
        language: "und",
        shots: shots.collect(),
    }
}

fn joined(strip: &Strip) -> Vec<u8> {
    let bytes = strip.shots.iter().flat_map(|shot| &shot.bytes);
    bytes.copied().collect()
}

/// A checksum with this polynomial and so many bits.
fn checksum(bytes: &[u8], polynomial: u32, bits: u32) -> u32 {
    let top = 1 << (bits - 1);
    bytes.iter().fold(0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte) << (bits - 8), |sum, _| {
            let next = sum << 1 & (2 * top - 1);
            if sum & top == 0 {
                next
            } else {
                next ^ polynomial
            }
        })
    })
}

/// A frame of FLAC: its number, its length, a checksum of that, and one of all of it.
fn frame(number: usize, lasts: i64, size: usize) -> Vec<u8> {
    let mut frame = vec![0xff, 0xf8, 0x70, 0x10];
    match number as u32 {
        small @ 0..0x80 => frame.push(small as u8),
        large => frame.extend(char::from_u32(large).unwrap().to_string().bytes()),
    }
    frame.extend((lasts as u16 - 1).to_be_bytes());
    frame.push(checksum(&frame, 0x07, 8) as u8);
    frame.extend(filling(5, number, size));
    frame.extend((checksum(&frame, 0x8005, 16) as u16).to_be_bytes());
    frame
}

fn flac(seconds: i64, lasts: i64, size: usize) -> (Vec<u8>, Strip) {
    let strip = strip(seconds, lasts, |number| frame(number, lasts, size));
    let samples = strip.shots.len() as u64 * lasts as u64;
    let length = (lasts as u16).to_be_bytes();
    let bits = (SCALE as u64) << 44 | 1 << 41 | 15 << 36 | samples;
    let header = [&b"fLaC\x80\0\0\x22"[..], &length, &length, &[0; 6]].concat();
    let header = [&header[..], &bits.to_be_bytes(), &[0; 16]].concat();
    ([header, joined(&strip)].concat(), strip)
}

/// A file of the kind WAV, with sound that takes so many bytes per second.
fn wave(tag: u16, pace: i64, block: u16, bits: u16, strip: Strip) -> (Vec<u8>, Strip) {
    let sound = joined(&strip);
    let word = |value: usize| (value as u32).to_le_bytes();
    let shorts = |values: [u16; 2]| values.map(u16::to_le_bytes).concat();
    let format = [
        &shorts([tag, 2])[..],
        &word(SCALE as usize),
        &word(pace as usize),
        &shorts([block, bits]),
    ];
    let format = [&b"fmt "[..], &word(16), &format.concat()].concat();
    let data = [&b"data"[..], &word(sound.len()), &sound].concat();
    let size = word(4 + format.len() + data.len());
    let file = [&b"RIFF"[..], &size, b"WAVE", &format, &data].concat();
    (file, strip)
}

fn plain(seconds: i64) -> (Vec<u8>, Strip) {
    let size = (PART * MOMENT) as usize;
    let strip = strip(seconds, PART, |number| filling(3, number, size));
    wave(1, SCALE * MOMENT, MOMENT as u16, 16, strip)
}

/// MP3 with 128 kbit/s.
fn mpeg(seconds: i64) -> (Vec<u8>, Strip) {
    let frame = |number| [&b"\xff\xfb\x94\xc0"[..], &filling(4, number, 380)].concat();
    wave(0x55, 16_000, 1, 0, strip(seconds, 1_152, frame))
}

/// Every kind of file, with the name that its codec has.
fn all(seconds: i64) -> [(&'static str, Vec<u8>, Strip); 3] {
    let (flac, frames) = flac(seconds, 4_096, 9_000);
    let (plain, packets) = plain(seconds);
    let (mpeg, blocks) = mpeg(seconds);
    [
        ("flac", flac, frames),
        ("pcm_s16le", plain, packets),
        ("mp3", mpeg, blocks),
    ]
}

/// A film that nobody else plays.
fn lonely(nearby: bool) -> Film {
    let mut film = Film::new("https://a.test/sound", nearby, false);
    film.alone();
    film
}

fn alone(nearby: bool, server: Server) -> Stage<Film> {
    Stage::new(lonely(nearby), move |fetch, _| server.answer(fetch))
}

#[test]
fn a_film_plays_without_a_sound_that_nobody_decodes() {
    let film = film(6);
    let bytes = movie(&film, FRONT, &[]);
    let mut stage = alone(false, Server::new(bytes.clone()));
    stage.decodes = |mime| mime.starts_with("video");
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), film[0].shots.len());
    let mut sounds = stage.stretches(Lane::Sound).iter();
    assert!(sounds.all(|stretch| stretch.seen.is_empty()));
    let mut offers = stage.news.iter().filter_map(|(_, news)| match news {
        News::Offer(offer) => Some(offer),
        _ => None,
    });
    let offer = offers.next_back().unwrap();
    assert_eq!((offer.pictures.len(), offer.sounds.len()), (1, 0));
    assert_eq!(offer.missing.len(), 1);
    assert!(offer.missing[0].mime.starts_with("audio/mp4; codecs="));
    // Sound without its pictures is no film, and a song without its sound is nothing.
    let song = movie(&film[1..], FRONT, &[]);
    let nothing: fn(&str) -> bool = |_| false;
    let sound: fn(&str) -> bool = |mime| mime.starts_with("audio");
    let pictures: fn(&str) -> bool = |mime| mime.starts_with("video");
    for (bytes, decodes) in [(&bytes, nothing), (&bytes, sound), (&song, pictures)] {
        let mut stage = alone(false, Server::new(bytes.clone()));
        stage.decodes = decodes;
        start(&mut stage);
        stage.run(1.);
        assert!(declined(&stage), "{}", stage.story());
    }
}

#[test]
fn sound_alone_plays_from_start_to_end_with_a_seek_in_the_middle() {
    for (codec, bytes, strip) in all(40) {
        let size = bytes.len() as u64;
        for nearby in [false, true] {
            let mut stage = alone(nearby, Server::new(bytes.clone()));
            start(&mut stage);
            play_to_the_end(&mut stage);
            let count = check(&stage, Lane::Sound, &strip);
            assert_eq!(count, strip.shots.len(), "{codec} {}", stage.story());
            assert_eq!(stage.twice(), 0, "{codec} {}", stage.story());
            assert!(stage.received <= size, "{codec} {}", stage.story());
            assert!(media(&stage).0 <= 8, "{codec} {}", stage.story());

            let mut stage = alone(nearby, Server::new(bytes.clone()));
            start(&mut stage);
            stage.until("playback", playing);
            stage.run(3.);
            let before = stage.requests.len();
            stage.seek(ms(25_020));
            stage.until("playback", playing);
            let trips = stage.requests.len() - before;
            assert!(trips <= 2, "{codec} {}", stage.story());
            play_to_the_end(&mut stage);
            let shown = stage.stretches(Lane::Sound).iter();
            let shown = shown.map(|stretch| (stretch.until - stretch.from).as_seconds());
            let lasts = time(strip.shots[0].lasts).as_seconds();
            let least = (shown.sum::<f64>() / lasts) as usize;
            let count = check(&stage, Lane::Sound, &strip);
            assert!(
                (least..least + 4).contains(&count),
                "{codec} {count} {least}"
            );
            assert_eq!(stage.twice(), 0, "{codec} {}", stage.story());
        }
    }
}

#[test]
fn a_restless_viewer_always_gets_all_of_the_sound() {
    for (codec, bytes, strip) in all(20) {
        for seed in 0..12 {
            println!("{codec} seed {seed}");
            let film = std::slice::from_ref(&strip);
            wander(seed, lonely(seed % 4 == 0), bytes.clone(), film);
        }
    }
}

#[test]
fn another_player_gets_what_it_can_play_as_well() {
    for (codec, bytes, _) in all(5) {
        let mut stage = open(bytes.clone());
        start(&mut stage);
        stage.until("an answer", declined);
        // The device has the last word.
        let mut stage = alone(false, Server::new(bytes));
        stage.decodes = |_| false;
        start(&mut stage);
        stage.until("an answer", declined);
        assert!(media(&stage).0 == 1, "{codec} {}", stage.story());
    }
}

#[test]
fn a_server_that_does_not_know_the_length_has_to_send_all_of_it() {
    for (codec, bytes, strip) in all(10) {
        let server = Server {
            shy: true,
            whole: true,
            ..Server::new(bytes)
        };
        let mut stage = alone(false, server.clone());
        start(&mut stage);
        play_to_the_end(&mut stage);
        let count = check(&stage, Lane::Sound, &strip);
        assert_eq!(count, strip.shots.len(), "{codec} {}", stage.story());
        // With another player, nobody waits for the end.
        let mut stage = serve(server);
        start(&mut stage);
        stage.until("an answer", declined);
    }
}

#[test]
fn nobody_waits_for_a_title_behind_the_sound_if_the_server_cannot_seek() {
    for (bytes, strip) in [plain(60), mpeg(200)] {
        let list = b"LIST\x10\0\0\0INFOINAM\x04\0\0\0One\0";
        let bytes = [&bytes[..], list].concat();
        for whole in [false, true] {
            let server = Server {
                whole,
                ..Server::new(bytes.clone())
            };
            let mut stage = alone(false, server);
            start(&mut stage);
            stage.until("the first packets", |stage| stage.first.is_some());
            let (_, _, received) = stage.first.unwrap();
            assert!(received < 300_000, "{received}");
            play_to_the_end(&mut stage);
            assert_eq!(check(&stage, Lane::Sound, &strip), strip.shots.len());
            let titled =
                |(_, news): &_| matches!(news, News::About { tags, .. } if !tags.is_empty());
            assert_eq!(stage.news.iter().any(titled), !whole);
        }
    }
}

#[test]
fn a_frame_that_arrives_in_two_parts_is_not_loaded_twice() {
    // Nothing else holds on to the first part once the output has played all before it.
    let (bytes, strip) = flac(60, 24_000, 90_000);
    for nearby in [false, true] {
        for speed in [150_000., 175_000., 182_000., 400_000.] {
            let mut stage = alone(nearby, Server::new(bytes.clone()));
            stage.speed = speed;
            start(&mut stage);
            stage.until("playback", playing);
            stage.run(4.);
            stage.seek(ms(30_000));
            play_to_the_end(&mut stage);
            assert!(check(&stage, Lane::Sound, &strip) > 60);
            assert_eq!(stage.twice(), 0, "{speed} {}", stage.story());
        }
    }
}

#[test]
fn music_can_play_without_giving_up_the_other_reader() {
    for (codec, bytes, strip) in all(6) {
        let mut stage = open(bytes.clone());
        stage.feed.music();
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(
            check(&stage, Lane::Sound, &strip),
            strip.shots.len(),
            "{codec}"
        );

        let mut stage = open(bytes);
        stage.feed.music();
        stage.decodes = |_| false;
        start(&mut stage);
        stage.run(1.);
        assert!(declined(&stage), "{codec} {}", stage.story());
    }
    let mut stage = open(movie(&film(6), FRONT, &[]));
    stage.feed.music();
    stage.decodes = |mime| mime.starts_with("video");
    start(&mut stage);
    stage.run(1.);
    assert!(declined(&stage), "{}", stage.story());
}
