//! Segments that play while they still arrive, and those that are given up on the way.

use super::{
    assert_true_to,
    clip::{Shape, piece},
    number, open, open_dash,
    service::{Service, Sound},
    start::{SOUND, stream, watch, weather},
    through,
    world::{Reply, World, ms, wait},
};
use crate::playback::{Event, Fetch, Status, testing::Dice};
use std::{cell::Cell, rc::Rc};
use xvp_core::start::RESERVE;

/// How large its pictures are, and how many bytes a second of them takes with the sound.
const SIZE: usize = 20_000;
const RATE: f64 = SIZE as f64 * 25. + SOUND;

/// Some segments with this many milliseconds.
fn few(length: i64, count: u64) -> Service {
    Service {
        count,
        ..stream(length, &[SIZE])
    }
}

/// The same with pictures and sound in one transport stream.
fn mixed(service: Service) -> Service {
    Service {
        transport: true,
        sound: Sound::Inside,
        ..service
    }
}

/// A viewer presses play on a network that is so many times as fast as the stream.
fn begin(mut world: World, times: f64) -> World {
    (world.shares, world.speed) = (true, RATE * times);
    world.send(Event::Play);
    world
}

/// From a place in the stream on, every picture was there once and in order.
fn assert_complete_from(world: &World, service: &Service, from: i64) {
    assert_true_to(world, service);
    let marks: Vec<_> = world.seen.iter().map(|(_, label)| label.at).collect();
    let first = marks
        .iter()
        .rposition(|at| *at == ms(service.clock(0) + from));
    let marks = &marks[first.unwrap()..];
    let gap = marks.windows(2).find(|two| two[1] != two[0] + ms(40));
    assert_eq!(gap, None, "{}", world.story());
    let all = service.count as i64 * service.length - from;
    assert_eq!(marks.len() as i64, all / 40, "{}", world.story());
}

fn assert_complete(world: &World, service: &Service) {
    assert_complete_from(world, service, 0);
}

#[test]
fn a_stream_begins_long_before_its_first_segment_is_here() {
    let mix = |service: &Service| open(&mixed(service.clone()));
    for open in [open as fn(&Service) -> World, open_dash, mix] {
        for length in [2_000, 4_000, 6_000] {
            let service = few(length, 3);
            let mut world = open(&service);
            world.shares = true;
            let network = vec![(0., RATE * 4., false)];
            let seen = watch(&mut world, &network, 60., false);
            // All of the segment takes a quarter of the time that it lasts.
            assert!(seen.moves < 0.45, "{seen:?} {}", world.story());
            assert_eq!(world.status(), Status::Ended);
            world.assert_smooth();
            assert_complete(&world, &service);
        }
    }
}

#[test]
fn a_seek_goes_on_long_before_the_segment_is_here() {
    for service in [few(6_000, 8), mixed(few(6_000, 8))] {
        let mut world = begin(open(&service), 4.);
        world.run(3.);
        let began = world.now;
        world.send(Event::Seek(ms(30_500)));
        world.until("playback", World::is_playing);
        let took = world.now - began;
        assert!(took < wait(700), "{took:?} {}", world.story());
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert_complete_from(&world, &service, 30_520);
    }
}

#[test]
fn after_a_stall_a_stream_waits_for_whole_segments() {
    // One is enough if it is long. The others need the next one as well, also if they came
    // fast enough for somebody who did not have to stop.
    for (length, times, least) in [(6_000, 4., 4_500), (2_960, 10., 2_400), (2_000, 4., 2_400)] {
        let service = few(length, 5);
        let mut world = begin(open(&service), times);
        world.until("playback", World::is_playing);
        let ready = |world: &World| world.player.health().buffered;
        assert!(ready(&world) < RESERVE, "{}", world.story());
        world.speed = 0.;
        world.until("a stall", |world| world.status() == Status::Buffering);
        world.speed = RATE * times * times;
        world.until("playback", World::is_playing);
        assert!(ready(&world) > ms(least), "{:?}", ready(&world));
        world.until("the end", |world| world.status() == Status::Ended);
        assert_eq!(world.player.health().stalls, 1);
        assert_complete(&world, &service);
    }
}

#[test]
fn a_segment_that_completes_while_it_plays_does_not_stop_the_clock() {
    // Nothing else is on its way at that moment.
    let service = Service {
        sound: Sound::None,
        ..few(2_000, 20)
    };
    let mut world = begin(open(&service), 4.);
    world.run(1.);
    world.speed = RATE * 0.8;
    let ready = |world: &World| world.player.health().buffered;
    world.until("little", |world| ready(world) < ms(1_000));
    world.speed = RATE * 1.15;
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_complete(&world, &service);
}

#[test]
fn a_connection_that_breaks_within_a_segment_repeats_and_leaves_out_nothing() {
    for after in [100, 200, 300, 500, 900, 1_400, 1_900, 3_000] {
        for service in [few(6_000, 3), mixed(few(6_000, 3))] {
            let mut world = begin(open(&service), 3.);
            world.run(f64::from(after) / 1_000.);
            world.cut();
            world.until("the end", |world| world.status() == Status::Ended);
            assert_eq!(world.gaps, [wait(0); 2], "{after} {}", world.story());
            assert_complete(&world, &service);
        }
    }
}

#[test]
fn another_quality_that_takes_over_within_a_segment_repeats_and_leaves_out_nothing() {
    let mut within = 0;
    for after in [200, 300, 500, 700, 900, 1_100] {
        let service = Service {
            count: 6,
            ..stream(6_000, &[4_000, SIZE])
        };
        let mut world = begin(open_dash(&service), 4.);
        world.run(4.);
        world.send(Event::Seek(ms(24_200)));
        world.run(f64::from(after) / 1_000.);
        // From here on only the small one gets through.
        world.speed = RATE * 0.3;
        world.until("the end", |world| world.status() == Status::Ended);
        assert_eq!(world.gaps, [wait(0); 2], "{after} {}", world.story());
        assert_complete_from(&world, &service, 24_200);
        let changes = world
            .seen
            .windows(2)
            .filter(|two| two[0].1.mark != two[1].1.mark);
        let starts = |at: i64| at % service.length == 0;
        let at = changes.map(|two| (two[1].0.as_seconds() * 1_000.).round() as i64);
        within += at
            .filter(|at| *at > 24_300 && !starts(at / 40 * 40))
            .count();
    }
    assert!(within >= 2, "{within}");
}

#[test]
fn a_segment_with_a_damaged_end_plays_up_to_there() {
    let (streamed, mixed) = (few(6_000, 3), mixed(few(6_000, 3)));
    for (service, tries, count) in [
        (&streamed, 1, 450),
        (&streamed, u32::MAX, 0),
        (&mixed, 1, 450),
        (&mixed, u32::MAX, 0),
    ] {
        let (server, tried) = (service.clone(), Rc::new(Cell::new(0)));
        let world = through(service, move |fetch: &Fetch, now| {
            let end = if server.transport { ".ts" } else { ".m4s" };
            let first = fetch.address.contains("/v0/") && number(fetch, end) == Some(0);
            let bad = first && tried.get() < tries;
            bad.then(|| {
                tried.set(tried.get() + 1);
                let mut reply = server.answer(fetch, now);
                // This is within a packet of a transport stream.
                let end = reply.body.len() * 2 / 3 / 188 * 188 + 100;
                reply.body.truncate(end);
                reply
            })
        });
        let mut world = begin(world, 4.);
        world.until("playback", World::is_playing);
        assert!(world.position() < ms(500));
        world.until("the end", |world| world.status() == Status::Ended);
        assert_true_to(&world, service);
        let forward = |two: &[(_, super::clip::Label)]| two[0].1.at < two[1].1.at;
        assert!(world.seen.windows(2).all(forward), "{}", world.story());
        if count > 0 {
            assert_complete(&world, service);
        }
    }
}

#[test]
fn a_segment_that_is_damaged_in_the_middle_is_given_up_on_the_way() {
    let service = Service {
        pieces: 4,
        ..few(6_000, 3)
    };
    let (server, tried) = (service.clone(), Rc::new(Cell::new(false)));
    let world = through(&service, move |fetch: &Fetch, now| {
        let first = fetch.address.contains("/v0/") && number(fetch, ".m4s") == Some(0);
        (first && !tried.replace(true)).then(|| {
            let mut reply = server.answer(fetch, now);
            // The list of the second piece says that it has four billion pictures.
            let lists = reply.body.windows(4).enumerate();
            let mut lists = lists.filter(|(_, name)| name == b"trun");
            let count = lists.nth(1).unwrap().0 + 8;
            reply.body[count..count + 4].fill(0xff);
            reply
        })
    });
    let mut world = begin(world, 4.);
    world.until("the end", |world| world.status() == Status::Ended);
    let sent = world.sent.iter();
    let tries = sent
        .filter(|(fetch, _)| fetch.address.contains("/v0/") && number(fetch, ".m4s") == Some(0));
    let tries: Vec<_> = tries.map(|(_, bytes)| *bytes).collect();
    assert!(tries.len() == 2 && tries[0] < tries[1] * 3 / 4, "{tries:?}");
    assert_eq!(world.gaps, [wait(0); 2], "{}", world.story());
    assert_complete(&world, &service);
}

#[test]
fn what_needs_its_end_first_waits_for_it() {
    // One that is encrypted, and one whose sound is behind all of its pictures.
    let locked = Service {
        key: true,
        ..few(4_000, 3)
    };
    let inside = Service {
        sound: Sound::Inside,
        ..few(4_000, 3)
    };
    for (service, shows) in [(locked, false), (inside, true)] {
        let mut world = begin(open(&service), 4.);
        // All of it takes a second.
        world.run(0.9);
        assert!(!world.is_playing(), "{}", world.story());
        assert_eq!(world.screens[0].taken > 0, shows);
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert_complete(&world, &service);
    }
}

#[test]
fn no_network_makes_a_picture_come_twice_or_never() {
    let count = std::env::var("COUNT").map_or(24, |count| count.parse().unwrap());
    let mut waits = 0;
    for seed in 1..=count {
        let mut dice = Dice(seed * 7_919);
        let qualities = [&[6_000][..], &[2_000, 6_000, 12_000]][dice.roll(2) as usize];
        let length = [2_000, 4_000, 6_000][dice.roll(3) as usize];
        let service = Service {
            count: 24_000 / length as u64,
            ..stream(length, qualities)
        };
        let mix = |service: &Service| open(&mixed(service.clone()));
        let open = [open as fn(&Service) -> World, open_dash, mix][dice.roll(3) as usize];
        let mut world = open(&service);
        world.shares = dice.roll(4) > 0;
        world.delay = wait([5, 40, 150, 600][dice.roll(4) as usize]);
        let rate = qualities[0] as f64 * 25. + SOUND;
        let weather = weather(&mut dice, rate, 200.);
        let seen = watch(&mut world, &weather, 200., false);
        if world.status() == Status::Failed {
            continue;
        }
        assert_eq!(world.status(), Status::Ended, "{seed} {}", world.story());
        assert_eq!(world.gaps, [wait(0); 2], "{seed} {}", world.story());
        assert_complete(&world, &service);
        waits += seen.stalls;
    }
    assert!(waits > 0);
}

#[test]
fn sound_in_a_fragment_of_its_own_is_there_from_the_start() {
    let service = Service {
        sound: Sound::Inside,
        ..few(6_000, 3)
    };
    // Each segment has all of its pictures, and then all of its sound.
    let server = service.clone();
    let mut world = through(&service, move |fetch, _| {
        let from = number(fetch, ".m4s")? as i64 * server.length;
        let shape = Shape {
            pictures: Some(SIZE),
            sound: true,
            captions: false,
            mark: 0,
        };
        let pictures = Shape {
            sound: false,
            ..shape
        };
        let sound = Shape {
            pictures: None,
            ..shape
        };
        let parts = [pictures, sound].map(|part| piece(part, from, from + server.length, true));
        Some(Reply::ok(parts.concat()))
    });
    (world.shares, world.speed) = (true, RATE * 4.);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
}

#[test]
fn a_seek_begins_with_little_only_if_the_network_just_was_fast() {
    let service = Service {
        sound: Sound::None,
        ..few(2_000, 6)
    };
    // The same is ready in both cases, and the server is silent from then on. What was loaded
    // before the seek tells nothing about the network. If it was loaded for the seek, that
    // took no time, and nobody can know what comes.
    let begin = |times: f64, before: Option<i64>| {
        let mut world = through(&service, |fetch, _| {
            let is_late = number(fetch, ".m4s").is_some_and(|number| number >= 2);
            is_late.then(|| Reply {
                silent: true,
                ..Reply::default()
            })
        });
        world.speed = RATE * times;
        if let Some(before) = before {
            world.send(Event::Seek(ms(before)));
            world.run(3.);
        }
        world.send(Event::Seek(ms(2_400)));
        world.send(Event::Play);
        world.run(1.2);
        world.status()
    };
    // The network is this many times as fast as the stream.
    for times in [4., 8., 16.] {
        assert_eq!(begin(times, None), Status::Playing, "{times}");
        assert_eq!(begin(times, Some(2_300)), Status::Buffering, "{times}");
    }
}
