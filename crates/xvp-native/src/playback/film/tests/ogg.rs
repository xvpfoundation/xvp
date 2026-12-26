//! Music and films in Ogg. Only a player without another one beside it opens them. They
//! have no index, so a seek has to look for its place.

use super::{
    check, declined, media, ms, play_to_the_end, playing, preview, previews, start,
    studio::{FRAME, Kind, SCALE, Shot, Strip, pictures, time},
    wander,
};
use crate::playback::{
    Lane, News, Reason,
    film::Film,
    source::Input,
    testing::{
        Dice, Server, Stage,
        ogg::{BLOCK, OPUS, Packet, SKIP, Stream, chain, file, opus, vorbis},
    },
};

fn open(bytes: Vec<u8>) -> Stage<Film> {
    let mut film = Film::new("https://a.test/music.ogg", false, false);
    film.alone();
    let server = Server::new(bytes);
    Stage::new(film, move |fetch, _| server.answer(fetch))
}

/// Sound in packets of 20 ms. The first one begins in front of the start.
fn music(seconds: i64, size: impl Fn(i64) -> usize) -> Strip {
    let shots = (0..(seconds * SCALE + SKIP) / BLOCK).map(|number| {
        let mut bytes = vec![number as u8; size(number)];
        bytes[0] = OPUS;
        bytes[1..5].copy_from_slice(&(number as u32).to_be_bytes());
        Shot {
            at: number * BLOCK - SKIP,
            lasts: BLOCK,
            key: true,
            bytes,
        }
    });
    Strip {
        kind: Kind::Sound,
        language: "und",
        shots: shots.collect(),
    }
}

fn voice(strip: &Strip) -> Stream {
    opus(strip.shots.iter().map(|shot| shot.bytes.clone()), &[])
}

/// Sound of Vorbis. Its first packet is a short one, and gives nothing.
fn tune(seconds: i64) -> Strip {
    let mut strip = music(seconds, |_| 240);
    for (number, shot) in (0..).zip(&mut strip.shots) {
        (shot.at, shot.lasts, shot.bytes[0]) = match number {
            0 => (-128, 128, 0),
            1 => (0, 576, 2),
            _ => (576 + (number - 2) * 1_024, 1_024, 2),
        };
    }
    strip
}

/// The pictures as Theora has them. A bit in the first byte tells which ones are no key
/// pictures.
fn screen(strip: &mut Strip) -> Stream {
    let mut head = b"\x80theora\x03\x02\x01".to_vec();
    // The size in blocks and in pixels, the rate, the shape of a pixel, and how many bits
    // of a position count from the last key picture.
    head.extend([0, 40, 0, 23, 0, 2, 128, 0, 1, 104, 0, 0]);
    head.extend([0, 0, 0, 24, 0, 0, 0, 1]);
    head.extend([0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 6 << 5]);
    let mut key = 0;
    let packets = (1..).zip(&mut strip.shots).map(|(number, shot)| {
        if shot.key {
            key = number;
        } else {
            shot.bytes[0] |= 0x40;
        }
        Packet {
            bytes: shot.bytes.clone(),
            granule: key << 6 | (number - key),
            end: (number * FRAME) as f64 / SCALE as f64,
        }
    });
    Stream {
        packets: packets.collect(),
        headers: vec![
            head,
            b"\x81theora\0\0\0\0\0\0\0\0".to_vec(),
            b"\x82theora".to_vec(),
        ],
    }
}

/// A film at about 700 kbit/s whose first third has almost nothing to see.
fn uneven(seconds: i64) -> Strip {
    pictures(seconds, false, |number| match number as i64 {
        number if number < seconds * 8 => 100,
        number if number % 24 == 0 => 20_000,
        _ => 4_000,
    })
}

#[test]
fn ogg_plays_from_its_first_to_its_last_packet() {
    let sound = music(60, |_| 240);
    let mut film = pictures(60, false, |n| if n % 24 == 0 { 20_000 } else { 3_000 });
    let streams = [screen(&mut film), voice(&sound)];
    for (streams, count) in [(&streams[1..], 0), (&streams[..], 1440)] {
        let bytes = file(streams);
        let size = bytes.len() as u64;
        let mut stage = open(bytes);
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Sound, &sound), sound.shots.len());
        if count > 0 {
            assert_eq!(check(&stage, Lane::Picture, &film), count);
        }
        assert_eq!(stage.stalls, 1, "{}", stage.story());
        assert_eq!(stage.twice(), 0, "{}", stage.story());
        assert_eq!(stage.received, size, "{}", stage.story());
        assert!(media(&stage).0 <= 9, "{}", stage.story());
    }
}

#[test]
fn sound_in_ogg_can_begin_long_after_the_pictures() {
    // Nothing says so, and it takes megabytes to get there.
    for (from, to) in [(8, 28), (12, 17)] {
        let mut film = pictures(30, false, |n| if n % 24 == 0 { 40_000 } else { 9_000 });
        let mut sound = music(to - from, |_| 240);
        let mut voice = voice(&sound);
        for (shot, packet) in sound.shots.iter_mut().zip(&mut voice.packets) {
            shot.at += from * SCALE;
            packet.granule += from * SCALE;
            packet.end += from as f64;
        }
        let mut stage = open(file(&[screen(&mut film), voice]));
        let holes = [(0, from), (to, 30)].map(|(from, to)| (ms(from * 1_000), ms(to * 1_000)));
        stage.holes = Vec::from(holes.map(|(from, to)| (Lane::Sound, from, to)));
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film), film.shots.len());
        assert_eq!(check(&stage, Lane::Sound, &sound), sound.shots.len());
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

#[test]
fn a_seek_in_ogg_takes_one_request_where_the_bytes_are_spread_evenly() {
    let sound = music(300, |_| 240);
    let mut film = pictures(300, false, |n| if n % 24 == 0 { 10_000 } else { 1_000 });
    let streams = [screen(&mut film), voice(&sound)];
    for streams in [&streams[1..], &streams[..]] {
        let mut stage = open(file(streams));
        start(&mut stage);
        stage.until("playback", playing);
        for to in [201_234, 100_000, 280_000] {
            stage.run(2.);
            let before = stage.requests.len();
            stage.seek(ms(to));
            assert_eq!(stage.requests.len(), before + 1, "{}", stage.story());
            let since = stage.now;
            stage.until("playback", playing);
            assert!((stage.now - since).as_millis() < 150, "{}", stage.story());
        }
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Sound, &sound) > 1_300);
        if streams.len() > 1 {
            assert!(check(&stage, Lane::Picture, &film) > 24 * 26);
        }
    }
}

#[test]
fn a_seek_in_ogg_gives_up_what_it_does_not_need() {
    // Loud music after a long quiet part. Nothing in the file says where it begins.
    let sound = music(300, |number| if number < 7_500 { 10 } else { 480 });
    let mut stage = open(file(&[voice(&sound)]));
    stage.speed = 125_000.;
    start(&mut stage);
    stage.until("playback", playing);
    for to in [200_000, 100_000, 280_000, 160_000] {
        let (requests, received) = (stage.requests.len(), stage.received);
        stage.seek(ms(to));
        let since = stage.now;
        stage.until("playback", playing);
        // Each look sees about 100 KB, and four are enough. Then it reads ahead.
        assert!(stage.requests.len() <= requests + 5, "{}", stage.story());
        assert!(stage.received <= received + 480_000, "{}", stage.story());
        assert!((stage.now - since).as_millis() < 4_000, "{}", stage.story());
        stage.run(1.);
    }
    play_to_the_end(&mut stage);
    assert!(check(&stage, Lane::Sound, &sound) > 6_900);
}

#[test]
fn a_film_in_ogg_goes_on_after_any_seeks() {
    let sound = music(120, |number| 20 + number as usize % 300);
    let mut film = uneven(120);
    let bytes = file(&[screen(&mut film), voice(&sound)]);
    let mut dice = Dice(0x5eed_0099);
    for _ in 0..4 {
        let mut stage = open(bytes.clone());
        stage.speed = 200_000. * (1 + dice.roll(20)) as f64;
        start(&mut stage);
        for _ in 0..8 {
            stage.run(dice.roll(3_000) as f64 / 1_000.);
            stage.seek(ms(dice.roll(119_000) as i64));
        }
        stage.until("playback", playing);
        play_to_the_end(&mut stage);
        assert!(
            check(&stage, Lane::Picture, &film) > 20,
            "{}",
            stage.story()
        );
        assert!(check(&stage, Lane::Sound, &sound) > 40);
    }
}

#[test]
fn a_restless_viewer_always_gets_a_whole_ogg() {
    // Requests fail and break off, and most of the time the server is slow.
    let mut film = [uneven(20), music(20, |number| 20 + number as usize % 300)];
    let bytes = file(&[screen(&mut film[0]), voice(&film[1])]);
    for seed in 0..16 {
        println!("seed {seed}");
        let mut player = Film::new("https://a.test/music.ogg", false, false);
        player.alone();
        wander(seed, player, bytes.clone(), &film);
    }
}

#[test]
fn a_server_that_cannot_seek_sends_ogg_once() {
    let sound = music(60, |_| 240);
    let whole = Server {
        whole: true,
        ..Server::new(file(&[voice(&sound)]))
    };
    let mut film = Film::new("https://a.test/music.ogg", false, false);
    film.alone();
    let mut stage = Stage::new(film, move |fetch, _| whole.answer(fetch));
    start(&mut stage);
    stage.until("playback", playing);
    stage.run(1.);
    stage.seek(ms(40_000));
    play_to_the_end(&mut stage);
    assert_eq!(stage.requests.len(), 1, "{}", stage.story());
    assert!(check(&stage, Lane::Sound, &sound) > 1_000);
}

#[test]
fn a_preview_of_ogg_has_the_picture_at_that_moment() {
    let mut film = uneven(120);
    let bytes = file(&[screen(&mut film), voice(&music(120, |_| 240))]);
    let mut stage = open(bytes);
    start(&mut stage);
    stage.until("playback", playing);
    stage.run(3.);
    for at in [90, 70, 20, 118] {
        let at = at * SCALE + 5 * FRAME + 7;
        let before = stage.requests.len();
        stage
            .news
            .retain(|(_, news)| !matches!(news, News::Preview(_)));
        stage.send(Input::Preview(Some(time(at))));
        stage.until("a preview", |stage| previews(stage, time(at)));
        let packets = preview(&stage).unwrap();
        assert!(packets[0].key && packets.len() == 6, "{packets:?}");
        assert_eq!(packets[5].present, time(at / FRAME * FRAME));
        let asked = stage.requests[before..].iter();
        let looks = asked.filter(|(_, fetch)| fetch.reason == Reason::Preview);
        assert!(looks.count() <= 4, "{}", stage.story());
    }
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film), film.shots.len());
    assert_eq!(stage.stalls, 1, "{}", stage.story());
}

/// The same with 80 ms in front that only settle the decoder.
fn slow(seconds: i64) -> Strip {
    let mut strip = music(seconds, |_| 240);
    let shots = strip.shots.iter_mut();
    shots.for_each(|shot| shot.at -= 3_840 - SKIP);
    strip
}

/// Three songs one after the other in one file, and what should be heard of them. Each ends
/// within its last packet. The next one begins with sound that only settles the decoder,
/// which can be longer than what is left of that packet, or several packets long.
fn recording(make: fn(i64) -> Strip, write: fn(Vec<Vec<u8>>) -> Stream) -> (Vec<u8>, Strip) {
    let (mut songs, mut all, mut end) = (Vec::new(), make(0), 0);
    for (number, (seconds, cut)) in (1..).zip([(12, 700), (6, 0), (9, 300)]) {
        let mut song = make(seconds);
        for shot in &mut song.shots {
            shot.bytes[5] = number;
            shot.at += end;
        }
        let packets = song.shots.iter().map(|shot| shot.bytes.clone());
        let mut stream = write(packets.collect());
        stream.packets.last_mut().unwrap().granule -= cut;
        songs.push(stream);
        let last = song.shots.last_mut().unwrap();
        last.lasts -= cut;
        let start = std::mem::replace(&mut end, last.at + last.lasts);
        let first = &mut song.shots[0];
        if first.lasts < BLOCK && start > 0 {
            // It gives nothing, and must not take the place of the song before.
            (first.at, first.lasts) = (start, 1);
        }
        let heard = |shot: &Shot| shot.at + shot.lasts > start;
        all.shots.extend(song.shots.into_iter().filter(heard));
    }
    (chain(&songs), all)
}

#[test]
fn a_recording_of_a_radio_station_plays_from_song_to_song() {
    let short = recording(
        |seconds| music(seconds, |_| 240),
        |packets| opus(packets, &[]),
    );
    let long = recording(slow, |packets| {
        let mut stream = opus(packets, &[]);
        stream.headers[0][10..12].copy_from_slice(&3_840_u16.to_le_bytes());
        stream
    });
    for (bytes, all) in [short, long, recording(tune, vorbis)] {
        let end = all.shots.last().map(|last| time(last.at + last.lasts));
        let mut stage = open(bytes.clone());
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Sound, &all), all.shots.len());
        assert_eq!((stage.stalls, stage.twice()), (1, 0), "{}", stage.story());
        assert!(end.is_some_and(|end| stage.position.is_near(end, ms(20))));
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        for to in [23_000, 14_000, 3_000, 19_500] {
            stage.run(1.);
            stage.seek(ms(to));
            stage.until("playback", playing);
        }
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Sound, &all) > 500, "{}", stage.story());
    }
}

#[test]
fn the_cover_of_music_lies_in_its_comments() {
    // A front cover as JPEG, without a description, as text.
    let picture = "AAAAAwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAT/2P/g";
    let comments = [
        ("TITLE", &b"Night"[..]),
        ("METADATA_BLOCK_PICTURE", picture.as_bytes()),
    ];
    let packets = music(3, |_| 240).shots.into_iter().map(|shot| shot.bytes);
    let mut stage = open(file(&[opus(packets, &comments)]));
    start(&mut stage);
    play_to_the_end(&mut stage);
    let covers = stage.news.iter().filter_map(|(_, news)| match news {
        News::Cover(cover) => cover.bytes(),
        _ => None,
    });
    assert_eq!(covers.collect::<Vec<_>>(), [b"\xff\xd8\xff\xe0"]);
    let title = |news: &News| matches!(news, News::About { tags, .. } if tags[0].1 == "Night");
    assert!(stage.news.iter().any(|(_, news)| title(news)));
}

#[test]
fn ogg_is_left_to_another_player_if_there_is_one() {
    let bytes = file(&[voice(&music(3, |_| 240))]);
    let film = Film::new("https://a.test/music.ogg", false, false);
    let server = Server::new(bytes);
    let mut stage = Stage::new(film, move |fetch, _| server.answer(fetch));
    start(&mut stage);
    stage.run(1.);
    assert!(declined(&stage), "{}", stage.story());
}
