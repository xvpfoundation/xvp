//! One picture more, and one less.

use super::{
    open, playing,
    service::Service,
    world::{World, ms},
};
use crate::playback::{Event, Status};
use xvp_core::time::Time;

/// The pictures of the service last this long.
const PICTURE: Time = Time::from_millis(40);

fn paused(seconds: f64) -> World {
    let mut world = playing(&Service::default(), seconds);
    world.send(Event::Pause);
    world.run(0.2);
    world
}

fn shown(world: &World) -> Time {
    world.picture().unwrap().at
}

#[test]
fn the_next_picture_needs_no_other_media() {
    let mut world = paused(4.3);
    let flushes = world.screens[0].flushes;
    let first = shown(&world);
    for count in 1..=30 {
        let step = world.go(true).unwrap();
        world.run(0.05);
        assert!(step.ready);
        assert_eq!(world.position(), step.to);
        let expected = first + ms(count * 40);
        assert!(shown(&world).is_near(expected, ms(2)), "{count}");
    }
    assert_eq!(world.screens[0].flushes, flushes);
    assert_eq!(world.status(), Status::Paused);
    assert_eq!(world.rate, 0.0);
}

#[test]
fn the_picture_before_can_be_in_an_older_segment() {
    let mut world = paused(4.3);
    let first = shown(&world);
    for count in 1..=30 {
        world.go(false).unwrap();
        world.run(0.5);
        let expected = first - ms(count * 40);
        assert!(shown(&world).is_near(expected, ms(2)), "{count}");
        assert_eq!(world.status(), Status::Paused);
    }
}

#[test]
fn a_film_has_a_first_and_a_last_picture() {
    let service = Service::default();
    let mut world = open(&service);
    world.until("the beginning", |world| world.status() == Status::Paused);
    world.run(0.3);
    assert_eq!(world.go(false), None);
    let end = service.duration();
    world.send(Event::Seek(end - ms(100)));
    world.run(1.0);
    let mut count = 0;
    while world.go(true).is_some() {
        world.run(0.5);
        count += 1;
        assert!(count < 5);
    }
    assert!(end - world.position() <= PICTURE + ms(2));
    assert_eq!(world.status(), Status::Paused);
}

#[test]
fn quick_steps_add_up() {
    let mut world = paused(6.1);
    let first = shown(&world);
    for _ in 0..5 {
        world.go(false).unwrap();
        world.run(0.01);
    }
    world.run(1.0);
    let back = first - shown(&world);
    assert!(back >= ms(4 * 40) && back <= ms(6 * 40), "{back:?}");
    for _ in 0..5 {
        world.go(true).unwrap();
        world.run(0.01);
    }
    world.run(1.0);
    assert!(shown(&world).is_near(first, PICTURE + ms(2)));
}
