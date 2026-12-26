//! Whole playback, from the manifest to the outputs, without a network or a device.

mod breaks;
pub(crate) mod clip;
mod early;
pub(crate) mod films;
mod guests;
mod headers;
mod live;
mod offline;
mod parts;
mod pieces;
mod relay;
pub(crate) mod service;
mod start;
mod steps;
mod streams;
mod texts;
mod trouble;
pub(crate) mod world;

use crate::playback::{Event, Fetch, Source, Status};
use clip::Label;
use service::{Service, Sound};
use std::time::Duration;
use world::{Reply, World, ms};
use xvp_core::{engine::Preferences, time::Time};

pub const START: Duration = Duration::from_secs(1000);

pub fn source() -> Source {
    Source {
        address: "https://a.test/main.m3u8".to_owned(),
        // The time at which the world begins.
        date: Time::from_millis(1_798_084_800_000),
        ..Source::default()
    }
}

/// Open a service through somebody who can answer in its place.
pub fn through(
    service: &Service,
    mut other: impl FnMut(&Fetch, Duration) -> Option<Reply> + 'static,
) -> World {
    let server = service.clone();
    let answer = move |fetch: &Fetch, now: Duration| {
        let reply = other(fetch, now);
        reply.unwrap_or_else(|| server.answer(fetch, now))
    };
    let mut world = World::new(source(), Preferences::default(), answer);
    world.needs = [service.sound != Sound::Alone, service.sound != Sound::None];
    world
}

pub fn open(service: &Service) -> World {
    through(service, |_, _| None)
}

/// The same service as DASH.
pub fn open_dash(service: &Service) -> World {
    let server = service.clone();
    let source = Source {
        address: "https://a.test/main.mpd".to_owned(),
        ..source()
    };
    let mut world = World::new(source, Preferences::default(), move |fetch, now| {
        server.answer(fetch, now)
    });
    world.needs = [service.sound != Sound::Alone, service.sound != Sound::None];
    world
}

/// The number of a segment, if its name ends like this.
pub fn number(fetch: &Fetch, end: &str) -> Option<u64> {
    let (_, name) = fetch.address.rsplit_once('/')?;
    name.strip_suffix(end)?.parse().ok()
}

/// Every picture was on the screen at its time.
pub fn assert_true_to(world: &World, service: &Service) {
    assert!(!world.seen.is_empty());
    for (position, label) in &world.seen {
        let number = (position.as_seconds() * 1000.0) as i64 / service.length;
        let within = *position - ms(number * service.length);
        let expected = ms(service.clock(number as u64)) + within;
        // A picture stays until the next one.
        let near = label.at.is_near(expected, ms(60));
        let last = number as u64 >= service.count;
        assert!(near || last, "{label:?} at {position:?}, not {expected:?}");
    }
}

/// It played to its end without a break, and did not have to wait before that if the network
/// was fast enough.
pub fn assert_plain(world: &World) {
    let statuses = world.statuses();
    let plain = statuses.strip_prefix(&[Status::Buffering]);
    let plain = plain.unwrap_or(&statuses);
    let story = || world.story();
    assert_eq!(plain, [Status::Playing, Status::Ended], "{}", story());
}

pub fn play_out(service: &Service) -> World {
    let mut world = open(service);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_plain(&world);
    if service.sound != Sound::Alone {
        assert_true_to(&world, service);
    }
    assert!(world.position().is_near(service.duration(), ms(100)));
    assert_eq!(world.rate, 0.0);
    world
}

/// A film that plays, with some of it on the shelves.
pub fn playing(service: &Service, seconds: f64) -> World {
    let mut world = open(service);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(seconds);
    world
}

pub fn assert_shows(world: &World, service: &Service, at: Time) {
    let Label { at: shown, .. } = world.picture().unwrap();
    let number = (at.as_seconds() * 1000.0) as i64 / service.length;
    let expected = ms(service.clock(number as u64)) + at - ms(number * service.length);
    assert!(shown.is_near(expected, ms(45)), "{shown:?} {expected:?}");
}
