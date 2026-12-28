//! Files that are nothing but frames of sound, for a player that has no other one at its
//! side.

use super::studio::{Kind, Shot, filling};
use super::*;

/// Sound in frames of so many ticks. `make` gives the head of each, which no decoder wants,
/// and the rest.
fn frames(
    seconds: i64,
    lasts: i64,
    make: impl Fn(usize) -> (Vec<u8>, Vec<u8>),
) -> (Vec<u8>, Strip) {
    let mut file = Vec::new();
    let shots = (0..seconds * SCALE / lasts).map(|number| {
        let (head, bytes) = make(number as usize);
        file.extend([&head[..], &bytes].concat());
        Shot {
            at: number * lasts,
            lasts,
            key: true,
            bytes,
        }
    });
    let shots = shots.collect();
    let strip = Strip {
        kind: Kind::Sound,
        language: "und",
        shots,
    };
    (file, strip)
}

/// MP3 with speeds of so many times 16 kbit/s, up to eight of them.
fn mpeg(seconds: i64, speed: impl Fn(usize) -> usize) -> (Vec<u8>, Strip) {
    const NUMBERS: [u8; 9] = [0, 0, 1, 3, 5, 6, 7, 8, 9];
    frames(seconds, 1_152, |number| {
        let speed = speed(number);
        let head = [0xff, 0xfb, NUMBERS[speed] << 4 | 4, 0xc0];
        let bytes = [&head[..], &filling(4, number, speed * 48 - 4)].concat();
        (Vec::new(), bytes)
    })
}

fn steady(seconds: i64) -> (Vec<u8>, Strip) {
    mpeg(seconds, |_| 8)
}

/// The speed is another one all the time, and higher in the second half.
fn uneven(seconds: i64) -> (Vec<u8>, Strip) {
    let half = (seconds * SCALE / 1_152 / 2) as usize;
    mpeg(seconds, |number| {
        4 + number * 7 % 3 + 2 * usize::from(number > half)
    })
}

/// A file of every kind whose places can be worked out.
fn all(seconds: i64) -> [(Vec<u8>, Strip); 4] {
    let aac = |number| {
        let bytes = filling(5, number, 300);
        let size = bytes.len() as u8 + 7;
        let head = [
            0xff,
            0xf1,
            0x4c,
            0x80,
            0x20 | size >> 3,
            size << 5 | 0x1f,
            0xfc,
        ];
        (head.to_vec(), bytes)
    };
    let dolby = |number| {
        let head = [0x0b, 0x77, 0, 0, 20, 0x40, 0x40];
        (Vec::new(), [&head[..], &filling(6, number, 761)].concat())
    };
    let speech = |number| (Vec::new(), [&[0x3c][..], &filling(7, number, 31)].concat());
    let (words, strip) = frames(seconds, 960, speech);
    [
        steady(seconds),
        frames(seconds, 1_024, aac),
        frames(seconds, 1_536, dolby),
        ([b"#!AMR\n", &words[..]].concat(), strip),
    ]
}

/// A stage for a film that nobody else plays.
fn alone(nearby: bool, bytes: Vec<u8>) -> Stage<Film> {
    from(Server::new(bytes), nearby)
}

/// The same for a server of any kind.
fn from(server: Server, nearby: bool) -> Stage<Film> {
    let mut film = Film::new("https://a.test/song", nearby, false);
    film.alone();
    let mut stage = Stage::new(film, move |fetch, _| server.answer(fetch));
    if nearby {
        (stage.delay, stage.speed) = (Duration::from_millis(1), 1e9);
    }
    stage
}

#[test]
fn frames_of_sound_play_from_start_to_end() {
    let files = all(60).into_iter().chain([uneven(60)]);
    for (bytes, strip) in files {
        for nearby in [false, true] {
            let mut stage = alone(nearby, bytes.clone());
            start(&mut stage);
            stage.until("playback", playing);
            // The first read is enough to begin, but MP3 can have a title at its end. On
            // this device, a look at several parts of a file takes no time.
            let most = if nearby { 40 } else { 3 };
            assert!(stage.requests.len() <= most, "{}", stage.story());
            play_to_the_end(&mut stage);
            assert_eq!(check(&stage, Lane::Sound, &strip), strip.shots.len());
            assert_eq!(stage.twice(), 0, "{}", stage.story());
            assert_eq!(stage.stalls, 1, "{}", stage.story());
            assert!(stage.position.is_near(ms(60_000), ms(50)));
        }
    }
}

#[test]
fn a_song_begins_as_soon_as_a_part_of_the_first_read_is_here() {
    for (bytes, strip) in all(100) {
        let mut stage = alone(false, bytes);
        stage.speed = 50_000.;
        start(&mut stage);
        stage.until("the first sound", |stage| stage.first.is_some());
        let (_, trips, received) = stage.first.unwrap();
        assert!(trips == 1 && received < 50_000, "{}", stage.story());
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Sound, &strip), strip.shots.len());
        assert_eq!((stage.twice(), stage.stalls), (0, 1), "{}", stage.story());
    }
}

/// A title at the end of a song.
fn title() -> Vec<u8> {
    [&b"TAG"[..], &[b'a'; 125]].concat()
}

#[test]
fn a_title_at_the_end_is_worth_a_request() {
    for (bytes, strip) in [steady(100), uneven(100)] {
        let mut stage = alone(false, [bytes, title()].concat());
        start(&mut stage);
        stage.until("playback", playing);
        let named = |news: &News| matches!(news, News::About { tags, .. } if !tags.is_empty());
        assert!(stage.news.iter().any(|(_, news)| named(news)));
        assert!(stage.requests.len() <= 3, "{}", stage.story());
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Sound, &strip), strip.shots.len());
    }
}

#[test]
fn nobody_waits_for_a_whole_song_if_the_server_sends_nothing_less() {
    for (bytes, strip) in all(100).into_iter().chain([uneven(100)]) {
        let server = Server {
            whole: true,
            ..Server::new([bytes, title()].concat())
        };
        let mut stage = from(server, false);
        stage.speed = 100_000.;
        start(&mut stage);
        stage.until("playback", playing);
        assert!(stage.received < 300_000, "{}", stage.story());
        stage.run(2.);
        // Nothing else leads there, so all that comes before has to arrive.
        stage.seek(ms(50_000));
        play_to_the_end(&mut stage);
        assert_eq!(stage.requests.len(), 1, "{}", stage.story());
        assert!(check(&stage, Lane::Sound, &strip) > strip.shots.len() / 2);
    }
}

#[test]
fn a_seek_takes_a_request_and_shows_the_right_moment() {
    for (bytes, strip) in all(60) {
        let size = bytes.len() as u64;
        let mut stage = alone(false, bytes);
        stage.speed = 100_000.;
        start(&mut stage);
        stage.until("playback", playing);
        for to in [45_010, 20_500, 59_000, 300] {
            let before = stage.requests.len();
            stage.seek(ms(to));
            stage.until("playback", playing);
            let trips = stage.requests.len() - before;
            assert!(trips <= 2, "{}", stage.story());
            stage.run(0.5);
        }
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Sound, &strip) > strip.shots.len());
        // Hardly anything arrived in vain.
        assert!(stage.received < size + size / 10, "{}", stage.story());
    }
}

#[test]
fn a_far_moment_of_uneven_sound_is_near_the_right_one_and_stays_there() {
    let (bytes, strip) = uneven(120);
    let mut stage = alone(false, bytes);
    stage.speed = 100_000.;
    start(&mut stage);
    stage.until("playback", playing);
    let before = stage.requests.len();
    stage.seek(ms(90_000));
    stage.until("playback", playing);
    assert!(stage.requests.len() - before <= 2, "{}", stage.story());
    stage.run(3.);
    // What was heard comes again at the same moment.
    stage.seek(ms(91_000));
    stage.run(2.);
    play_to_the_end(&mut stage);
    let heard = stage.stretches(Lane::Sound).iter();
    let mut heard = heard.filter(|stretch| stretch.from >= ms(90_000));
    let truth = |bytes: Option<&[u8]>| {
        let mut shots = strip.shots.iter();
        shots.position(|shot| Some(&shot.bytes[..]) == bytes)
    };
    let mut clock = None;
    for stretch in heard.by_ref() {
        let mut last = None;
        for (_, at, piece) in &stretch.seen {
            let number = truth(piece.bytes()).expect("a whole frame");
            assert!(last.is_none_or(|last| number == last + 1), "in a row");
            last = Some(number);
            let off = *at - time(strip.shots[number].at);
            let clock = *clock.get_or_insert(off);
            assert!(off.is_near(clock, ms(1)), "{off:?} {clock:?}");
            assert!(off.is_near(Time::ZERO, ms(15_000)), "{off:?}");
        }
    }
    // All of the end was heard, and the film ends right there.
    let last = stage.stretches(Lane::Sound).last().unwrap();
    let (_, at, piece) = last.seen.last().unwrap();
    assert_eq!(truth(piece.bytes()), Some(strip.shots.len() - 1));
    let end = stage.news.iter().rev().find_map(|(_, news)| match news {
        News::Timeline { end, .. } => Some(*end),
        _ => None,
    });
    assert!(end.unwrap().is_near(*at + time(1_152), ms(1)));
}

#[test]
fn every_moment_of_a_song_on_this_device_is_exact() {
    let (bytes, strip) = uneven(200);
    let mut stage = alone(true, bytes);
    start(&mut stage);
    let mut dice = Dice(0x5049);
    for _ in 0..40 {
        stage.seek(ms(dice.roll(199_000) as i64));
        stage.until("playback", playing);
        stage.run(dice.roll(2_000) as f64 / 1000.);
    }
    play_to_the_end(&mut stage);
    assert!(check(&stage, Lane::Sound, &strip) > 1_000);
    assert!(stage.position.is_near(ms(200_000), ms(50)));
}

#[test]
fn a_song_has_a_title_a_cover_and_no_silence() {
    let (sound, _) = steady(30);
    let count = sound.len() / 384;
    // An encoder put 1105 samples in front of the sound, and 1000 behind it.
    let mut table = sound[..384].to_vec();
    table[4..].fill(0);
    let numbers = [3, count as u32, sound.len() as u32 + 384].map(u32::to_be_bytes);
    let quiet = (576_u32 << 12 | 1_529).to_be_bytes();
    let text = [&b"Xing"[..], &numbers.concat(), b"LAME3.100", &[0; 12]].concat();
    let text = [&text[..], &quiet[1..]].concat();
    table[21..21 + text.len()].copy_from_slice(&text);
    let cover = [&b"\xff\xd8\xff"[..], &[7; 300_000]].concat();
    let entry = |name: &str, body: &[u8]| {
        let size = (body.len() as u32).to_be_bytes();
        [name.as_bytes(), &size, &[0, 0], body].concat()
    };
    let picture = [b"\0image/jpeg\0\x03\0", &cover[..]].concat();
    let entries = [entry("TIT2", b"\0Night"), entry("APIC", &picture)].concat();
    let sevens = [21, 14, 7, 0].map(|shift| (entries.len() >> shift & 0x7f) as u8);
    let tag = [&b"ID3\x03\0\0"[..], &sevens, &entries].concat();
    let bytes = [&tag[..], &table, &sound].concat();
    for nearby in [false, true] {
        let mut stage = alone(nearby, bytes.clone());
        start(&mut stage);
        play_to_the_end(&mut stage);
        let title = |news: &News| match news {
            News::About { tags, .. } => tags[..] == [("title", "Night".to_owned())],
            _ => false,
        };
        assert!(stage.news.iter().any(|(_, news)| title(news)));
        let covers = stage.news.iter().filter_map(|(_, news)| match news {
            News::Cover(cover) => cover.bytes(),
            _ => None,
        });
        assert_eq!(covers.collect::<Vec<_>>(), [&cover[..]]);
        // The frame with the table is not heard, and neither is the silence.
        let seen = &stage.stretches(Lane::Sound).last().unwrap().seen;
        assert_eq!(seen[0].2.bytes(), Some(&sound[384..768]));
        assert_eq!(seen[0].1, time(1_152 - 1_105));
        let samples = count as i64 * 1_152 - 1_105 - 1_000;
        assert!(stage.position.is_near(time(samples), ms(2)));
    }
}

#[test]
fn a_long_song_is_loaded_once_and_not_kept() {
    // More than what stays in memory.
    let (bytes, strip) = steady(1_200);
    let size = bytes.len() as u64;
    assert!(size > 16 * 1024 * 1024);
    for nearby in [false, true] {
        let mut stage = alone(nearby, bytes.clone());
        start(&mut stage);
        stage.hurry(4.);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Sound, &strip), strip.shots.len());
        assert_eq!(stage.twice(), 0, "{}", stage.story());
        assert_eq!(media(&stage).1, size);
        assert!(stage.most < 4 * 1024 * 1024, "{}", stage.most);
    }
}

#[test]
fn a_player_with_another_one_at_its_side_leaves_frames_of_sound_to_it() {
    for (bytes, _) in all(10) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("a word about it", declined);
    }
}

#[test]
fn a_station_is_told_from_a_song_by_the_time_that_it_takes() {
    for (speed, is_station) in [(5e6, false), (20_000., true)] {
        let (bytes, _) = steady(100);
        let mut film = Film::new("https://a.test/live", false, false);
        film.alone();
        let mut stage = Stage::new(film, move |_: &Fetch, _| Reply {
            status: 200,
            body: bytes.clone(),
            ..Reply::default()
        });
        stage.speed = speed;
        start(&mut stage);
        if is_station {
            stage.until("a station", |stage| stage.feed.endless.is_some());
            let found = stage.feed.endless().unwrap();
            // All that came goes on to whoever takes over, and so does the request.
            assert_eq!(found.bytes.len() as u64, stage.received);
            assert!(found.id.is_some() && !found.bytes.is_empty());
        } else {
            play_to_the_end(&mut stage);
        }
        assert!(!declined(&stage), "{}", stage.story());
    }
}

/// Small files of other programs.
const SONGS: [&str; 5] = [
    "song.mp3",
    "song.aac",
    "song.ac3",
    "song.eac3",
    "speech.amr",
];

#[test]
fn songs_of_other_programs_play_to_their_end() {
    for name in SONGS {
        let mut stage = alone(false, sample(name));
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!((stage.requests.len(), stage.stalls), (1, 1), "{name}");
        assert!(stage.position > ms(500), "{name} {}", stage.story());
    }
}

#[test]
fn damaged_songs_do_no_harm() {
    let mut dice = Dice(0x50_c4);
    let files = all(3).into_iter().chain([uneven(3)]);
    let files = files.map(|(bytes, _)| bytes);
    for bytes in files.chain(SONGS.map(sample)) {
        for round in 0..60 {
            let mut bytes = bytes.clone();
            for _ in 0..=dice.roll(6) {
                let at = dice.roll(bytes.len() as u64) as usize;
                bytes[at] = [0, 0xff, dice.roll(256) as u8][dice.roll(3) as usize];
            }
            if round % 3 == 0 {
                bytes.truncate(dice.roll(bytes.len() as u64) as usize);
            }
            try_out(alone(round % 2 == 0, bytes), &mut dice);
        }
    }
}

#[test]
fn music_can_play_mp3_without_giving_up_the_other_reader() {
    let (bytes, strip) = steady(6);
    let mut stage = open(bytes);
    stage.feed.music();
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Sound, &strip), strip.shots.len());
}
