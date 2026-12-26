//! Whole playback of senders without an end.

mod channels;
mod trouble;

use crate::playback::{
    Event, Fetch, Lane, News, Readers, Source, Status,
    testing::Dice,
    tests::{
        START,
        world::{Reply, Sender, World, ms, wait},
    },
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use xvp_core::{engine::Preferences, time::Time};

/// A frame of MP3 with 128 kbit/s, and how long it lasts.
const FRAME: usize = 417;
const LASTS: f64 = 1152. / 44_100.;

/// A frame that says which one it is.
fn frame(number: u32) -> Vec<u8> {
    let mut frame = vec![0xff, 0xfb, 0x90, 0xc0];
    frame.extend(number.to_be_bytes());
    frame.resize(FRAME, 7);
    frame
}

/// A radio station.
#[derive(Clone)]
struct Station {
    /// What it sends at once to somebody who comes, in seconds.
    burst: f64,
    /// It sends this often.
    every: f64,
    /// How much faster its clock runs, in millionths.
    off: f64,
    /// Whether it says that it is one, and which song plays.
    icy: bool,
    /// How a song is called.
    title: fn(u32) -> Vec<u8>,
}

const STATION: Station = Station {
    burst: 4.,
    every: 0.1,
    off: 0.,
    icy: true,
    title: |number| format!("Song {number}").into_bytes(),
};
/// Bytes between two notes, and the length of a note.
const INTERVAL: usize = 16_000;
const NOTE: usize = 1 + 16 * 8;
/// Every song has so many frames.
const SONG: u32 = 2_000;

impl Station {
    /// The number of the frame that it sends at a time.
    fn number(&self, now: Duration) -> f64 {
        let passed = (now - START).as_secs_f64() + 100.;
        let passed = (passed / self.every).floor() * self.every;
        passed * (1. + self.off / 1e6) / LASTS
    }

    /// Bytes of its sound.
    fn sound(first: u32, from: usize, until: usize) -> Vec<u8> {
        let numbers = from / FRAME..until.div_ceil(FRAME);
        let frames: Vec<_> = numbers.flat_map(|n| frame(first + n as u32)).collect();
        let skipped = from / FRAME * FRAME;
        frames[from - skipped..until.max(from) - skipped].to_vec()
    }

    fn note(&self, first: u32, at: usize) -> Vec<u8> {
        let number = (first + (at / FRAME) as u32) / SONG;
        let title = (self.title)(number);
        let mut note = [&b"\x08StreamTitle='"[..], &title, b"';StreamUrl='';"].concat();
        note.resize(NOTE, 0);
        note
    }

    /// The answer to somebody who comes now.
    fn answer(&self, now: Duration) -> Reply {
        let station = self.clone();
        let first = (self.number(now) - self.burst / LASTS) as u32;
        // Nobody waits for the start of a frame.
        let cut = first as usize * 31 % FRAME;
        let sender = move |from: usize, now: Duration| {
            let end = station.number(now) as usize - first as usize;
            let end = (end * FRAME).saturating_sub(cut);
            if !station.icy {
                return Self::sound(first, from + cut, (end + cut).max(from + cut));
            }
            let mut bytes = Vec::new();
            let mut at = from;
            loop {
                let (block, within) = (at / (INTERVAL + NOTE), at % (INTERVAL + NOTE));
                let sound = block * INTERVAL + within.min(INTERVAL);
                if within < INTERVAL {
                    let until = ((block + 1) * INTERVAL).min(end);
                    if sound >= until {
                        return bytes;
                    }
                    bytes.extend(Self::sound(first, sound + cut, until + cut));
                } else {
                    let note = station.note(first, sound + cut);
                    bytes.extend(&note[within - INTERVAL..]);
                }
                at = from + bytes.len();
            }
        };
        Reply {
            status: 200,
            live: Some(Sender(Rc::new(sender))),
            station: self.icy.then(|| "Radio Ã\u{89}t\u{c3}\u{a9}".to_owned()),
            interval: self.icy.then_some(INTERVAL as u32),
            ..Reply::default()
        }
    }
}

fn open(site: impl FnMut(&Fetch, Duration) -> Reply + 'static) -> World {
    let source = Source {
        address: "https://a.test/live".to_owned(),
        ..Source::default()
    };
    let mut world = World::new(source, Preferences::default(), site);
    world.player.alone();
    world.needs = [false, true];
    world
}

fn tune(station: &Station) -> World {
    let station = station.clone();
    open(move |_, now| station.answer(now))
}

/// The number of the frame that is heard.
fn heard(world: &World) -> Option<u32> {
    let packet = world.screens[1].shows(world.position())?;
    let bytes = packet.data.bytes()?;
    Some(u32::from_be_bytes(bytes[4..8].try_into().unwrap()))
}

/// Listen for some seconds. Every frame has to follow the one before.
fn listen(world: &mut World, seconds: f64) {
    let mut last = heard(world);
    let end = world.now + Duration::from_secs_f64(seconds);
    while world.now < end {
        let before = world.position();
        world.run(0.25);
        let passed = (world.position() - before).as_seconds() / LASTS;
        let now = heard(world);
        if let (Some(last), Some(now)) = (last, now) {
            let off = f64::from(now) - f64::from(last) - passed;
            assert!(off.abs() < 2.5, "{last} {now} {passed} {}", world.story());
        }
        last = now;
    }
}

/// How far the listener is behind the sender.
fn behind(world: &World, station: &Station) -> f64 {
    (station.number(world.now) - f64::from(heard(world).unwrap())) * LASTS
}

fn titles(world: &World) -> Vec<String> {
    let title = |(_, news): &(Duration, News)| match news {
        News::About { tags, .. } => tags.iter().find(|tag| tag.0 == "title").cloned(),
        _ => None,
    };
    world
        .news
        .iter()
        .filter_map(title)
        .map(|tag| tag.1)
        .collect()
}

#[test]
fn a_station_plays_at_once_and_with_one_request() {
    for icy in [true, false] {
        for burst in [0., 0.5, 4., 20.] {
            let station = Station {
                burst,
                icy,
                ..STATION
            };
            let mut world = tune(&station);
            world.send(Event::Play);
            world.until("playback", World::is_playing);
            let took = (world.now - START).as_secs_f64();
            let least = (1.2 - burst).max(if icy { 0. } else { 1. });
            assert!(took < least + 0.4, "{icy} {burst} {took}");
            listen(&mut world, 60.);
            world.assert_smooth();
            assert_eq!(world.requests.len(), 1, "{}", world.story());
            let (start, end, live, distance) = world.timeline().unwrap();
            assert!(live && start == Time::ZERO, "{}", world.story());
            let ahead = end - world.position();
            assert!(ahead.is_near(distance, ms(1_500)), "{ahead:?} {distance:?}");
        }
    }
}

#[test]
fn radio_keeps_its_distance_whatever_the_clocks_do() {
    for (off, every) in [(-150., 0.1), (150., 1.), (0., 0.7)] {
        let station = Station {
            burst: 1.,
            off,
            every,
            ..STATION
        };
        let mut world = tune(&station);
        world.stride = wait(50);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(60.);
        let first = behind(&world, &station);
        world.run(2_000.);
        let last = behind(&world, &station);
        assert!((first - last).abs() < 1.8, "{off} {first} {last}");
        world.assert_smooth();
        assert_eq!(world.requests.len(), 1);
        let kept = world.player.health().kept;
        assert!(kept < 1024 * 1024, "{kept}");
        let (start, end, ..) = world.timeline().unwrap();
        assert!((end - start).is_near(ms(300_000), ms(3_000)));
    }
}

#[test]
fn a_connection_that_breaks_anywhere_is_not_heard() {
    let mut dice = Dice(0x7ad10);
    for round in 0..12 {
        let mut ends = vec![dice.roll(40_000) as usize; 3];
        ends.push(100_000 + dice.roll(30_000) as usize);
        let away = START + wait(20_000)..START + wait(20_000 + dice.roll(2_500));
        let closes = round % 2 == 0;
        let ends = RefCell::new(ends);
        let mut world = open(move |_, now| {
            if away.contains(&now) {
                return Reply::default();
            }
            Reply {
                breaks: ends.borrow_mut().pop(),
                closes,
                ..STATION.answer(now)
            }
        });
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        listen(&mut world, 40.);
        world.run(1.);
        world.cut();
        listen(&mut world, 20.);
        world.assert_smooth();
        assert!(world.requests.len() > 5);
        assert!(!world.statuses().contains(&Status::Ended));
    }
}

#[test]
fn a_long_silence_ends_with_a_new_connection_and_the_same_timeline() {
    for paused in [false, true] {
        let away = START + wait(30_000)..START + wait(60_000);
        let mut world = open(move |_, now| {
            if away.contains(&now) {
                return Reply::status(503);
            }
            STATION.answer(now)
        });
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(29.);
        world.run((START + wait(30_000) - world.now).as_secs_f64());
        if paused {
            world.send(Event::Pause);
        }
        world.cut();
        world.run(50.);
        if paused {
            assert_eq!(world.status(), Status::Paused, "{}", world.story());
            world.send(Event::Play);
        }
        world.until("playback", World::is_playing);
        world.run(20.);
        listen(&mut world, 20.);
        let again = |status: &Status| matches!(status, Status::Reconnecting { .. });
        assert_eq!(world.statuses().iter().any(again), !paused);
        let (start, end, live, _) = world.timeline().unwrap();
        assert!(live && start == Time::ZERO, "{}", world.story());
        // The time without sound is no part of it.
        assert!(end > ms(80_000) && end < ms(98_000), "{}", world.story());
    }
}

#[test]
fn a_listener_who_paused_goes_on_and_can_come_back_to_now() {
    let mut world = tune(&STATION);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(30.);
    let last = heard(&world).unwrap();
    world.send(Event::Pause);
    world.run(120.);
    assert_eq!(world.status(), Status::Paused);
    world.send(Event::Play);
    world.run(0.1);
    assert!(heard(&world).unwrap() - last < 8, "{}", world.story());
    listen(&mut world, 60.);
    assert!(behind(&world, &STATION) > 110.);
    let (_, end, _, distance) = world.timeline().unwrap();
    world.send(Event::Seek(end - distance));
    world.until("playback", World::is_playing);
    listen(&mut world, 30.);
    assert!(behind(&world, &STATION) < 6., "{}", world.story());
    // And to something that is over.
    world.send(Event::Seek(ms(12_345)));
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(ms(12_345), ms(50)));
    listen(&mut world, 30.);
    assert_eq!(world.requests.len(), 1);
    assert_eq!(world.player.health().stalls, 0);
}

#[test]
fn a_long_pause_costs_the_network_nothing() {
    let mut world = tune(&STATION);
    world.stride = wait(50);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(30.);
    world.send(Event::Pause);
    world.run(1_500.);
    let received = world.player.health().received;
    assert!(received < 340 * 16_100, "{received}");
    world.send(Event::Play);
    world.run(0.2);
    assert!(world.is_playing());
    assert!(world.position() < ms(31_000), "{}", world.story());
    world.run(400.);
    assert_eq!(world.requests.len(), 2);
    world.assert_smooth();
}

#[test]
fn the_song_is_told_when_it_is_heard_whatever_its_name_has_in_it() {
    let station = Station {
        title: |number| match number % 3 {
            0 => "It's \"Ça\"; no".to_owned().into_bytes(),
            1 => b"Caf\xe9 del Mar".to_vec(),
            _ => Vec::new(),
        },
        ..STATION
    };
    let mut world = tune(&station);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(180.);
    let titles = titles(&world);
    let expected = ["It's \"Ça\"; no", "Café del Mar", "Radio Été"];
    assert!(titles.len() > 3, "{titles:?}");
    let known = |title: &String| expected.contains(&title.as_str());
    assert!(titles.iter().all(known), "{titles:?}");
    // It changes with the sound and not before.
    let news = world.news.iter();
    let songs = news.filter(|(_, news)| matches!(news, News::About { .. }));
    assert!(songs.count() >= 3);
    let (_, fetch) = &world.requests[0];
    assert_eq!(fetch.headers, [("Icy-MetaData", "1".to_owned())]);
}

#[test]
fn a_station_names_its_songs_also_if_another_reader_is_at_hand() {
    let mut world = tune(&STATION);
    world.player.invite(Readers::new(|| None, || ()));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(60.);
    let (_, fetch) = &world.requests[0];
    assert_eq!(fetch.headers, [("Icy-MetaData", "1".to_owned())]);
    assert_eq!(world.requests.len(), 1);
    // Until the first song has a name, the station has one.
    assert_eq!(titles(&world), ["Radio Été", "Song 1", "Song 2"]);
}

#[test]
fn a_song_without_a_stated_length_plays_to_its_end() {
    let song = |frames: u32| (0..frames).flat_map(frame).collect::<Vec<_>>();
    // Some arrive at once, others while they play, and then the network fails.
    for (frames, speed) in [
        (1_500, 1e6),
        (4_000, 1e6),
        (2_500, 40_000.),
        (1_200, 20_000.),
    ] {
        for lost in [false, true] {
            // Everything comes again after a break, and that takes longer than anybody waits.
            if lost && speed < 30_000. {
                continue;
            }
            let bytes = song(frames);
            let size = bytes.len();
            let mut breaks = lost.then_some(size / 2);
            let mut world = open(move |_, _| Reply {
                status: 200,
                body: bytes.clone(),
                hide_length: true,
                breaks: breaks.take(),
                ..Reply::default()
            });
            (world.speed, world.stride) = (speed, wait(40));
            world.send(Event::Play);
            world.until("playback", World::is_playing);
            world.until("the end", |world| world.status() == Status::Ended);
            let length = Time::from_seconds(f64::from(frames) * LASTS).unwrap();
            assert!(
                world.position().is_near(length, ms(60)),
                "{}",
                world.story()
            );
            assert!(heard(&world).unwrap() + 5 > frames);
            world.assert_smooth();
            let (.., live, _) = world.timeline().unwrap();
            assert!(!live);
            // And once more.
            world.send(Event::Play);
            world.run(1.);
            assert!(world.is_playing() && world.position() < ms(1_100));
        }
    }
}

#[test]
fn memory_has_a_limit() {
    // Four times as fast as it is heard.
    let sender = |from: usize, now: Duration| {
        let end = (now - START).as_secs_f64() * 4. / LASTS;
        let end = (end as usize * FRAME).min(from + 200_000);
        Station::sound(0, from, end.max(from))
    };
    let mut world = open(move |_, _| Reply {
        status: 200,
        live: Some(Sender(Rc::new(sender))),
        ..Reply::default()
    });
    world.stride = wait(50);
    world.send(Event::Play);
    world.run(3_600.);
    assert!(world.is_playing(), "{}", world.story());
    let kept = world.player.health().kept;
    assert!(kept < 4 * 1024 * 1024, "{kept}");
}

#[test]
fn what_is_no_sound_is_for_somebody_else() {
    for byte in [0, 0x47, 0xff, b'x'] {
        let mut world = open(move |_, _| Reply {
            status: 200,
            live: Some(Sender(Rc::new(move |from, now| {
                let end = ((now - START).as_secs_f64() * 100_000.) as usize;
                vec![byte; end.saturating_sub(from)]
            }))),
            ..Reply::default()
        });
        world.send(Event::Play);
        world.run(60.);
        let declined = |(_, news): &_| matches!(news, News::Declined(_));
        assert!(world.news.iter().any(declined), "{byte} {}", world.story());
    }
}

#[test]
fn an_output_that_drops_everything_gets_it_again() {
    let mut world = tune(&STATION);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    for _ in 0..10 {
        world.run(7.3);
        world.lose(Lane::Sound);
    }
    listen(&mut world, 5.);
    assert_eq!(world.player.health().stalls, 0, "{}", world.story());
}
