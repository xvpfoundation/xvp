//! Shows that go on while they are watched.

use super::{
    START,
    clip::Label,
    open, open_dash, playing,
    service::{Live, Service, Sound},
    world::{World, ms},
};
use crate::playback::{Event, Status};
use std::time::Duration;

/// A live show that began so many seconds before the world, with this many segments in
/// its list.
pub fn live(began: u64, window: u64) -> Service {
    Service {
        count: 10_000,
        live: Some(Live {
            window,
            since: START - Duration::from_secs(began),
            part: None,
        }),
        ..Service::default()
    }
}

/// What the show does at a time, on the clock of its media.
pub fn behind(world: &World, service: &Service) -> f64 {
    let since = service.live.unwrap().since;
    let now = (world.now - since).as_secs_f64();
    let shown = world.picture().unwrap().at.as_seconds() - 10.0;
    now - shown
}

#[test]
fn a_live_show_goes_on_near_its_edge() {
    for (transport, sound) in [
        (false, Sound::Inside),
        (true, Sound::Inside),
        (false, Sound::Apart),
    ] {
        let service = Service {
            transport,
            sound,
            ..live(301, 8)
        };
        let mut world = open(&service);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        let first = behind(&world, &service);
        assert!((4.0..10.0).contains(&first), "{first}");
        world.run(120.0);
        world.assert_smooth();
        let last = behind(&world, &service);
        assert!((last - first).abs() < 0.1, "{first} {last}");
        let (start, end, live, _) = world.timeline().unwrap();
        assert!(live && start < world.position() && world.position() < end);
        // Only a little stays behind the viewer.
        let kept = world.player.buffered();
        assert!(kept[0].0 > world.position() - ms(60_000), "{kept:?}");
    }
}

#[test]
fn a_live_show_may_need_long_for_its_first_segment() {
    // Six seconds of 200 kB each, on a line that carries a little less.
    let service = Service {
        length: 6_000,
        qualities: vec![8_000],
        ..live(300, 6)
    };
    let mut world = open(&service);
    world.speed = 150_000.0;
    world.send(Event::Play);
    world.until("a picture", |world| world.screens[0].taken > 0);
    let first = world.now;
    world.until("playback", World::is_playing);
    assert!(world.now - first > Duration::from_secs(6));
    let again = |news: &crate::playback::News| {
        matches!(
            news,
            crate::playback::News::Status(Status::Reconnecting { .. })
        )
    };
    assert!(
        !world.news.iter().any(|(_, news)| again(news)),
        "{}",
        world.story()
    );
}

#[test]
fn a_live_show_ends_when_its_service_says_so() {
    let service = Service {
        count: 160,
        ..live(300, 8)
    };
    let mut world = open(&service);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    let (.., live, _) = world.timeline().unwrap();
    assert!(!live);
    let last = ms(service.clock(159) + 1_960);
    assert_eq!(world.seen.last().map(|seen| seen.1.at), Some(last));
}

#[test]
fn a_pause_beyond_the_window_of_a_live_show_goes_on_in_it() {
    let service = live(300, 8);
    let mut world = playing(&service, 5.0);
    world.send(Event::Pause);
    let paused = world.position();
    world.run(3.0);
    assert_eq!(world.status(), Status::Paused);
    assert_eq!(world.position(), paused);
    world.run(90.0);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    // What is here plays, and then the oldest that the service still has.
    assert!(world.position().is_near(paused, ms(100)));
    world.run(60.0);
    assert!(world.is_playing());
    let far = behind(&world, &service);
    assert!(far < 17.0, "{far}");
    assert_eq!(world.gaps, [Duration::ZERO; 2]);
}

#[test]
fn a_live_show_with_parts_plays_close_to_its_edge() {
    let service = Service {
        length: 4_000,
        live: Some(Live {
            window: 10,
            since: START - Duration::from_millis(100_300),
            part: Some(400),
        }),
        ..live(0, 0)
    };
    let mut world = open(&service);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(60.0);
    world.assert_smooth();
    let (.., distance) = world.timeline().unwrap();
    let far = behind(&world, &service) - distance.as_seconds();
    assert!((0.0..0.8).contains(&far), "{far} {distance:?}");
    let parts = world
        .media()
        .into_iter()
        .filter(|name| name.matches('.').count() == 2);
    assert!(parts.count() > 100);
}

#[test]
fn a_segment_plays_while_it_is_recorded() {
    for part in [None, Some(400)] {
        let service = Service {
            length: 4_000,
            sound: Sound::Apart,
            live: Some(Live {
                window: 10,
                since: START - Duration::from_millis(100_300),
                part,
            }),
            ..live(0, 0)
        };
        let mut world = open_dash(&service);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(60.0);
        let far = behind(&world, &service);
        match part {
            // Less than a segment, which would be impossible if it had to be complete.
            Some(_) => assert!(far < 3.8, "{far} {}", world.story()),
            None => assert!((8.0..16.0).contains(&far), "{far}"),
        }
        world.assert_smooth();
    }
}

#[test]
fn a_live_show_goes_on_through_its_ads() {
    for transport in [false, true] {
        for sound in [Sound::Inside, Sound::Apart] {
            let service = Service {
                transport,
                sound,
                breaks: vec![154, 157, 162],
                ..live(301, 8)
            };
            let mut world = playing(&service, 40.0);
            world.assert_smooth();
            for screen in &world.screens {
                assert_eq!(screen.begins.len(), 4, "{:?}", screen.begins);
            }
            // Only where another recording begins is a picture not the next one.
            let next = |pair: &[(_, Label)]| pair[1].1.at - pair[0].1.at == ms(40);
            let jumps = world.seen.windows(2).filter(|pair| !next(pair));
            assert_eq!(jumps.count(), 3);
            world.send(Event::Pause);
            assert_eq!(world.status(), Status::Paused);
        }
    }
}

#[test]
fn a_live_show_cannot_be_watched_faster_than_it_happens() {
    let service = live(301, 8);
    let mut world = playing(&service, 1.0);
    world.send(Event::Rate(2.0));
    world.run(60.0);
    // It waits at the edge again and again, and never shows a wrong moment.
    assert_eq!(world.gaps, [Duration::ZERO; 2]);
    let (_, end, ..) = world.timeline().unwrap();
    assert!(world.position() <= end);
    world.send(Event::Rate(1.0));
    world.until("playback", World::is_playing);
}

#[test]
fn whoever_goes_back_and_at_once_to_the_live_edge_gets_there() {
    let mut random = 0x9e37_79b9_u64;
    let mut roll = |limit: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random % limit
    };
    for round in 0..25 {
        let service = Service {
            sound: [Sound::Inside, Sound::Apart][usize::try_from(roll(2)).unwrap()],
            ..live(301 + roll(20), 60)
        };
        let mut world = open(&service);
        world.delay = Duration::from_millis(1 + roll(400));
        world.speed = 100_000.0 + roll(2_000_000) as f64;
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(roll(3_000) as f64 / 1000.0);
        let first = behind(&world, &service);
        world.send(Event::Seek(world.position() - ms(30_000)));
        world.run(roll(3_000) as f64 / 1000.0);
        let (_, end, _, distance) = world.timeline().unwrap();
        world.send(Event::Seek(end - distance));
        world.run(8.0);
        assert!(world.is_playing(), "{round} {}", world.story());
        let last = behind(&world, &service);
        assert!(
            last < first + 8.0,
            "{round}: {first} {last} {}",
            world.story()
        );
    }
}
