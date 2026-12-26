//! One source that follows another without a gap.

use super::{
    clip::{self, Shape},
    films::part,
    live::live,
    open,
    service::{Service, Sound, short},
    source,
    world::{Reply, World, ms, wait},
};
use crate::playback::{Event, Fetch, News, Source, Status};
use std::time::Duration;
use xvp_core::{engine::Preferences, time::Time};

const SHAPE: Shape = Shape {
    pictures: Some(4_000),
    sound: true,
    captions: false,
    mark: 0,
};

fn film(length: i64, start: Option<Time>) -> World {
    let file = clip::film(SHAPE, length, true);
    let source = Source {
        address: "https://a.test/film.mp4".to_owned(),
        start,
        ..source()
    };
    World::new(source, Preferences::default(), move |fetch, _| {
        part(&file, fetch)
    })
}

#[test]
fn the_next_source_opens_in_the_last_seconds() {
    for rate in [1.0, 2.0] {
        let mut world = film(40_000, None);
        assert!(!world.player.is_ending());
        world.send(Event::Rate(rate));
        world.send(Event::Play);
        world.until("the last seconds", |world| world.player.is_ending());
        let left = ms(40_000) - world.position();
        assert!(
            left.is_near(ms((10_000.0 * rate) as i64), ms(200)),
            "{left:?}"
        );
        // Somebody who goes back still has a while.
        world.send(Event::Seek(ms(5_000)));
        world.run(1.0);
        assert!(!world.player.is_ending());
    }
}

#[test]
fn the_next_source_takes_nothing_away_from_this_one() {
    let mut world = film(40_000, Some(ms(33_000)));
    // The rest of the film is still on its way when it begins.
    world.speed = 60_000.0;
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(!world.player.is_ending(), "{}", world.story());
    world.until("the rest", |world| world.player.is_ending());
    let held = world.player.buffered();
    assert!(held.last().unwrap().1.is_near(ms(40_000), ms(100)));
    assert!(world.position() < ms(40_000));
    // Going back a little needs more of the film, but the end is still near.
    world.send(Event::Seek(ms(31_000)));
    world.run(0.5);
    let held = world.player.buffered();
    assert!(held.last().is_none_or(|held| held.1 < ms(39_000)));
    assert!(world.player.is_ending());
}

#[test]
fn a_source_says_where_it_ends_and_begins() {
    let mut world = film(30_000, None);
    assert_eq!((world.player.entrance(), world.player.exit()), (None, None));
    world.until("a beginning", |world| world.player.entrance().is_some());
    assert_eq!(world.player.entrance(), Some(Time::ZERO));
    assert_eq!(world.status(), Status::Paused);
    world.send(Event::Play);
    world.until("the last bytes", |world| world.player.exit().is_some());
    let exit = world.player.exit().unwrap();
    assert!(exit.is_near(ms(30_000), ms(50)), "{exit:?}");
    world.until("the end", |world| world.status() == Status::Ended);
    // It has said that it is over, so it is too late.
    assert_eq!(world.player.exit(), None);

    let mut world = film(30_000, Some(ms(12_000)));
    world.until("a beginning", |world| world.player.entrance().is_some());
    let entrance = world.player.entrance().unwrap();
    assert!(entrance.is_near(ms(12_000), ms(50)), "{entrance:?}");
}

#[test]
fn a_viewer_who_stops_early_needs_only_what_comes_before_that() {
    let mut world = film(40_000, None);
    // It arrives a little faster than it plays.
    world.speed = 70_000.0;
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    let is_ending = |world: &World, stop: i64| world.player.is_ending_by(Some(ms(stop)));
    assert!(!is_ending(&world, 9_000), "{}", world.story());
    world.until("all until then", |world| is_ending(world, 9_000));
    let held = world.player.buffered().last().unwrap().1;
    assert!(held >= ms(8_900) && held < ms(20_000), "{held:?}");
    assert!(!is_ending(&world, 30_000));
    // The end of the source comes first.
    let is_same = |world: &World| is_ending(world, 50_000) == world.player.is_ending();
    assert!(is_same(&world) && !world.player.is_ending());
    world.until("the last seconds", |world| world.player.is_ending());
    assert!(is_same(&world));
}

#[test]
fn nobody_waits_for_the_end_of_a_source_whose_media_is_over() {
    let mut world = open(&short());
    world.send(Event::Play);
    world.until("the last bytes", |world| world.player.exit().is_some());
    let exit = world.player.exit().unwrap();
    assert!(exit.is_near(ms(9_000), ms(50)), "{exit:?}");
    // It is the same if nothing follows.
    world.until("the end", |world| world.status() == Status::Ended);
    let end = world.position();
    assert!(end.is_near(exit, ms(50)), "{end:?}");
}

#[test]
fn a_live_show_neither_ends_nor_waits() {
    let mut world = open(&live(120, 12));
    world.run(30.0);
    assert_eq!((world.player.entrance(), world.player.exit()), (None, None));
    assert!(!world.player.is_ending());
}

#[test]
fn a_stream_follows_like_a_film() {
    let service = Service::default();
    let mut world = open(&service);
    world.until("a beginning", |world| world.player.entrance().is_some());
    world.send(Event::Play);
    world.until("the last bytes", |world| world.player.exit().is_some());
    let exit = world.player.exit().unwrap();
    assert!(exit.is_near(service.duration(), ms(50)), "{exit:?}");
}

#[test]
fn a_source_is_not_over_while_another_one_follows() {
    let mut world = film(20_000, None);
    world.send(Event::Play);
    world.until("the last bytes", |world| world.player.exit().is_some());
    let exit = world.player.exit();
    world.player.set_followed(true);
    assert_eq!(world.player.exit(), exit);
    world.until("the exit", |world| world.position() > ms(20_100));
    assert_eq!(world.status(), Status::Playing);
    assert_eq!(world.rate, 1.0);
    // Nothing follows any more.
    world.player.set_followed(false);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(world.rate, 0.0);
}

/// A stream in three qualities at this address.
fn stream(source: Source, change: impl Fn(&mut Reply) + 'static) -> World {
    let service = Service {
        qualities: vec![2_000, 5_000, 12_000],
        ..Service::default()
    };
    let answer = move |fetch: &Fetch, now| {
        let mut reply = service.answer(fetch, now);
        change(&mut reply);
        reply
    };
    let mut world = World::new(source, Preferences::default(), answer);
    world.speed = 1_100_000.0;
    world
}

/// The same, shortly before its end.
fn ending(source: Source, change: impl Fn(&mut Reply) + 'static) -> World {
    let mut world = stream(source, change);
    world.send(Event::Play);
    world.until("the last seconds", |world| world.player.is_ending());
    world
}

fn at(address: &str) -> Source {
    Source {
        address: address.to_owned(),
        ..source()
    }
}

const FILM: &str = "https://a.test/main.m3u8";

#[test]
fn the_next_stream_begins_with_what_this_one_knows_about_the_connection() {
    // In which quality it begins after this one.
    let first = |before: Option<World>| {
        let mut next = stream(at(FILM), |_| ());
        if let Some(before) = before {
            next.player.expect(&before.player);
        }
        next.send(Event::Tick);
        next.until("a picture", |world| world.picture().is_some());
        next.picture().unwrap().mark
    };
    assert_eq!(first(None), 0);
    assert_eq!(
        first(Some(ending(at("https://a.test/main.m3u8?1"), |_| ()))),
        2
    );
    // Another server can be slower.
    let other = ending(at("https://b.test/main.m3u8"), |_| ());
    assert_eq!(first(Some(other)), 1);
    // These did not come from a server. One of them is a download that keeps its address.
    let file = Source {
        nearby: true,
        ..at(FILM)
    };
    assert_eq!(first(Some(ending(file, |_| ()))), 0);
    assert_eq!(
        first(Some(ending(at(FILM), |reply| reply.nearby = true))),
        0
    );
    assert_eq!(first(Some(ending(at("app://a.test/main.m3u8"), |_| ()))), 0);
}

#[test]
fn the_next_stream_does_not_wait_for_what_a_slower_connection_cannot_carry() {
    let before = ending(at(FILM), |_| ());
    // Some servers send one answer after the other, and some do not say how long one is.
    for (shares, hide_length) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut next = stream(at(FILM), move |reply| reply.hide_length = hide_length);
        (next.shares, next.speed) = (shares, 250_000.0);
        next.player.expect(&before.player);
        next.send(Event::Play);
        let began = next.now;
        next.until("playback", |world| world.status() == Status::Playing);
        let took = next.now - began;
        assert!(took < wait(1_500), "{shares} {hide_length} {took:?}");
        next.until("the end", |world| world.status() == Status::Ended);
        assert_eq!(next.gaps, [Duration::ZERO; 2]);
    }
}

#[test]
fn a_first_segment_that_plays_while_it_arrives_is_not_given_up() {
    let world = |speed: f64| {
        let service = Service {
            qualities: vec![2_000, 8_000, 22_000],
            sound: Sound::Apart,
            length: 6_000,
            ..Service::default()
        };
        let answer = move |fetch: &Fetch, now| service.answer(fetch, now);
        let mut world = World::new(source(), Preferences::default(), answer);
        world.speed = speed;
        world
    };
    let mut before = world(2_500_000.0);
    before.send(Event::Play);
    before.until("the last seconds", |world| world.player.is_ending());
    // The connection became slower, but what arrives plays longer than it takes.
    let mut next = world(600_000.0);
    next.player.expect(&before.player);
    next.send(Event::Play);
    next.run(8.0);
    let waits = |(_, news): &&(_, News)| *news == News::Status(Status::Buffering);
    assert_eq!(next.news.iter().filter(waits).count(), 1);
}
