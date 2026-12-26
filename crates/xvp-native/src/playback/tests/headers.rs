//! Segments of a transport stream that lean on each other.

use super::{
    assert_shows, assert_true_to,
    clip::{self, Lacks, Shape},
    live::{behind, live},
    number, open, play_out, playing,
    service::{Service, Sound},
    through,
    trouble::torment,
    world::{Reply, World, ms},
};
use crate::playback::{Event, Fetch, Lane, News, Preview, Status, index};
use std::time::Duration;
use xvp_core::time::Time;

/// The first segment says how the pictures are coded, and no other does.
fn leaning() -> Service {
    Service {
        transport: true,
        lacks: |number| match number {
            0 => Lacks::Nothing,
            _ => Lacks::Headers,
        },
        ..Service::default()
    }
}

/// How often a file was asked for.
fn asked(world: &World, name: &str) -> usize {
    let requests = world.requests.iter();
    requests.filter(|(_, f)| f.address.ends_with(name)).count()
}

/// Every key picture was decoded with the headers of its own quality.
fn assert_fitting(world: &World) {
    let levels = &world.screens[index(Lane::Picture)].levels;
    assert!(!levels.is_empty());
    for (label, level) in levels {
        assert_eq!(*level, clip::SPS[3] + label.mark, "{label:?}");
    }
}

fn finish(world: &mut World) {
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
}

#[test]
fn a_film_says_only_once_how_it_is_coded() {
    for (sound, key) in [(Sound::Inside, false), (Sound::Apart, true)] {
        let service = Service {
            sound,
            key,
            ..leaning()
        };
        let world = play_out(&service);
        let screen = &world.screens[0];
        assert_eq!((screen.taken, screen.formats.len()), (750, 1));
        assert_eq!(asked(&world, "v0/0.ts"), 1);
    }
}

#[test]
fn a_film_can_begin_in_the_middle() {
    for key in [false, true] {
        let service = Service { key, ..leaning() };
        let mut world = open(&service);
        world.send(Event::Seek(ms(17_000)));
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        assert_shows(&world, &service, world.position());
        // The first segment was needed for what it says, and only once.
        world.send(Event::Seek(ms(9_000)));
        world.until("playback there", |world| {
            world.is_playing() && world.position() < ms(12_000)
        });
        finish(&mut world);
        world.assert_smooth();
        assert_true_to(&world, &service);
        assert_fitting(&world);
        assert_eq!(asked(&world, "v0/0.ts"), 1);
    }
}

#[test]
fn every_quality_says_for_itself_how_it_is_coded() {
    let service = Service {
        qualities: vec![2_000, 12_000],
        count: 30,
        ..leaning()
    };
    let mut world = open(&service);
    world.speed = 100_000.0;
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(8.0);
    world.speed = 2_000_000.0;
    world.run(14.0);
    world.speed = 150_000.0;
    finish(&mut world);
    world.assert_smooth();
    assert_true_to(&world, &service);
    assert_fitting(&world);
    let marks = world.seen.iter().map(|(_, label)| label.mark);
    let mut marks: Vec<_> = marks.collect();
    marks.dedup();
    assert!(marks.starts_with(&[0, 1]), "{marks:?}");
    // The better one began in the middle.
    assert_eq!(asked(&world, "v1/0.ts"), 1);
}

#[test]
fn an_ad_has_headers_of_its_own() {
    // The ad and what comes after it say how they are coded in their first segments.
    let service = Service {
        breaks: vec![4, 7],
        lacks: |number| match number {
            0 | 4 | 7 => Lacks::Nothing,
            _ => Lacks::Headers,
        },
        ..leaning()
    };
    // Tell by the level whose headers a picture has.
    let server = service.clone();
    let level = |number: u64| u8::from((4..7).contains(&number)) + clip::SPS[3];
    let change = move |fetch: &Fetch, now| {
        let ad = number(fetch, ".ts").filter(|at| level(*at) > clip::SPS[3])?;
        let mut reply = server.answer(fetch, now);
        if ad == 4 {
            reply.body = clip::another(reply.body);
        }
        Some(reply)
    };
    for start in [0, 11_000, 25_000] {
        let mut world = through(&service, change.clone());
        world.send(Event::Seek(ms(start)));
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(1.0);
        // Back into the film before the ad, whose headers nobody asked for so far.
        world.send(Event::Seek(ms(3_000)));
        finish(&mut world);
        world.assert_smooth();
        assert_true_to(&world, &service);
        for (label, found) in &world.screens[0].levels {
            let in_ad = |at: u64| ms(service.clock(at)) == label.at;
            let expected = (0..15).find(|at| in_ad(*at)).map(level);
            assert_eq!(Some(*found), expected, "{label:?}");
        }
    }
}

#[test]
fn an_ad_without_headers_gets_those_from_before_it() {
    let service = Service {
        breaks: vec![4, 7],
        ..leaning()
    };
    let mut world = open(&service);
    finish(&mut world);
    world.assert_smooth();
    assert_true_to(&world, &service);
    assert_eq!(world.screens[0].taken, 750);
}

#[test]
fn a_list_can_name_the_header_of_a_transport_stream() {
    for (lacks, sound) in [
        (Lacks::Tables, Sound::Inside),
        (Lacks::Headers, Sound::Inside),
        (Lacks::Tables, Sound::None),
        (Lacks::Nothing, Sound::Inside),
    ] {
        let service = Service {
            opening: true,
            lacks: match lacks {
                Lacks::Tables => |_| Lacks::Tables,
                Lacks::Headers => |_| Lacks::Headers,
                Lacks::Nothing => |_| Lacks::Nothing,
            },
            sound,
            ..leaning()
        };
        let mut world = open(&service);
        world.send(Event::Seek(ms(8_500)));
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.send(Event::Seek(Time::ZERO));
        finish(&mut world);
        world.assert_smooth();
        assert_true_to(&world, &service);
        assert_eq!(asked(&world, "v0/init.mp4"), 1);
    }
}

#[test]
fn headers_can_change_between_segments() {
    let service = Service {
        lacks: |number| match number {
            0 | 6 => Lacks::Nothing,
            _ => Lacks::Headers,
        },
        ..leaning()
    };
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| {
        number(fetch, ".ts").filter(|at| *at == 6)?;
        let reply = server.answer(fetch, now);
        Some(Reply::ok(clip::another(reply.body)))
    });
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(20.0);
    // Both kinds are known by now, and each counts for what comes behind it.
    world.send(Event::Seek(ms(5_000)));
    finish(&mut world);
    world.assert_smooth();
    assert_true_to(&world, &service);
    for (label, level) in &world.screens[0].levels {
        let late = label.at >= ms(service.clock(6));
        assert_eq!(*level, clip::SPS[3] + u8::from(late), "{label:?}");
    }
}

#[test]
fn a_live_show_can_be_joined_between_its_headers() {
    let service = Service {
        transport: true,
        // Its list always has some segment that says how the pictures are coded.
        lacks: |number| match number % 4 {
            2 => Lacks::Nothing,
            _ => Lacks::Headers,
        },
        ..live(301, 8)
    };
    for began in [301, 303, 305, 307] {
        let service = Service {
            live: live(began, 8).live,
            ..service.clone()
        };
        let mut world = open(&service);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        let first = behind(&world, &service);
        world.run(40.0);
        assert_eq!(world.player.health().stalls, 0, "{}", world.story());
        assert!((behind(&world, &service) - first).abs() < 0.1);
    }
}

#[test]
fn what_nobody_says_is_for_another_player() {
    let service = Service {
        lacks: |_| Lacks::Headers,
        ..leaning()
    };
    let mut world = open(&service);
    world.send(Event::Seek(ms(9_000)));
    world.send(Event::Play);
    let over = |world: &World| {
        let last = world.news.last().map(|(_, news)| news);
        matches!(last, Some(News::Failed(_) | News::Declined(_)))
    };
    world.until("a refusal", over);
    let last = world.news.last().map(|(_, news)| news);
    assert!(matches!(last, Some(News::Declined(_))), "{last:?}");
    assert!(world.requests.len() < 20, "{}", world.story());
}

#[test]
fn pictures_for_the_timeline_can_need_the_header_of_their_list() {
    let lacks: [fn(u64) -> Lacks; 2] = [|_| Lacks::Nothing, |_| Lacks::Tables];
    for (opening, lacks) in [false, true].into_iter().zip(lacks) {
        let service = Service {
            opening,
            lacks,
            frames: true,
            count: 60,
            ..leaning()
        };
        let mut world = playing(&service, 1.0);
        for _ in 0..2 {
            world.send(Event::Preview(Some(ms(80_900))));
            let frames = |world: &World| {
                let news = world.news.iter().rev();
                let mut news = news.map(|(_, news)| news);
                news.find_map(|news| match news {
                    News::Preview(Some(Preview::Frames(frames))) => Some(frames.clone()),
                    _ => None,
                })
            };
            world.until("a picture", |world| frames(world).is_some());
            let label = clip::read(frames(&world).unwrap()[0].data.bytes().unwrap());
            assert_eq!(label.at, ms(service.clock(40)));
            world.send(Event::Preview(None));
        }
        assert_eq!(asked(&world, "i0/40.ts"), 1);
    }
}

#[test]
fn no_order_of_events_breaks_a_film_that_leans_on_its_first_segment() {
    for seed in 1..=10 {
        let service = Service {
            count: 40,
            qualities: vec![2_000, 8_000],
            sound: [Sound::Apart, Sound::Inside][seed as usize % 2],
            opening: seed % 4 == 1,
            breaks: if seed % 5 == 0 { vec![20] } else { Vec::new() },
            ..leaning()
        };
        let server = service.clone();
        let answer = move |fetch: &Fetch, now| server.answer(fetch, now);
        let mut world = torment("main.m3u8", answer, seed);
        if world.status() == Status::Failed {
            continue;
        }
        world.send(Event::Seek(ms(60_000)));
        world.send(Event::Play);
        world.until("playback", |world| {
            let last = world.sets.last().unwrap();
            world.is_playing() && last.is_near(ms(60_000), ms(150))
        });
        assert_shows(&world, &service, world.position());
        assert_fitting(&world);
    }
}

/// Everything in a broadcast.
const SHOW: Shape = Shape {
    pictures: Some(2_000),
    sound: true,
    captions: false,
    mark: 0,
};

#[test]
fn sound_goes_on_over_the_borders_of_a_broadcast() {
    let service = Service {
        transport: true,
        ..Service::default()
    };
    let times: Vec<_> = (0..16).map(|number| service.clock(number)).collect();
    let segments = clip::broadcast(SHOW, &times);
    let mut world = through(&service, move |fetch, _| {
        let number = number(fetch, ".ts")? as usize;
        Some(Reply::ok(segments[number].clone()))
    });
    finish(&mut world);
    world.assert_smooth();
    assert_true_to(&world, &service);
    // Not a single block is missing.
    let sound = &world.screens[index(Lane::Sound)];
    assert_eq!((sound.taken, sound.begins.len()), (1_406, 1));
    assert_eq!(world.gaps, [Duration::ZERO; 2]);
}
