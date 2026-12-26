//! Television as an MPEG transport stream.

use super::open;
use crate::playback::{
    Event, Lane, News, Status, index,
    testing::Dice,
    tests::{
        START,
        clip::{self, Shape},
        world::{Reply, Sender, World, ms, wait},
    },
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use xvp_core::time::Time;

const SHOW: Shape = Shape {
    pictures: Some(900),
    sound: true,
    captions: false,
    mark: 1,
};
/// When the clock of a transport stream begins anew, in milliseconds.
const WRAP: i64 = 95_443_718;
/// A key picture comes this often.
const GROUP: i64 = 2_000;

/// What a channel sends from the start of the world on, in parts of two seconds.
#[derive(Clone)]
struct Channel(Rc<Vec<Vec<u8>>>);

/// Some seconds of a show whose clock begins somewhere.
fn show(shape: Shape, from: i64, groups: i64) -> Vec<Vec<u8>> {
    if shape.pictures.is_none() {
        let part = |group| {
            let at = from + group * GROUP;
            clip::transport(shape, at, at + GROUP)
        };
        return (0..groups).map(part).collect();
    }
    let times: Vec<_> = (0..=groups).map(|group| from + group * GROUP).collect();
    clip::broadcast(shape, &times)
}

impl Channel {
    /// How many of its bytes there are at a time.
    fn end(&self, now: Duration) -> usize {
        let groups = (now - START).as_secs_f64() * 1000. / GROUP as f64;
        let whole = groups as usize;
        let before = self.0.iter().take(whole).map(Vec::len).sum::<usize>();
        let part = self.0.get(whole).map_or(0, Vec::len) as f64;
        before + (part * groups.fract()) as usize
    }

    /// The answer to somebody who comes now and gets what was sent since a while ago.
    fn answer(&self, now: Duration, burst: Duration) -> Reply {
        let first = self.end((now - burst).max(START));
        let (channel, all) = (self.clone(), self.0.concat());
        let sender = move |from: usize, now: Duration| {
            let end = channel.end(now).max(first + from);
            all[first + from..end].to_vec()
        };
        Reply {
            status: 200,
            live: Some(Sender(Rc::new(sender))),
            ..Reply::default()
        }
    }
}

/// Watch a channel from its first byte on.
fn tune(parts: Vec<Vec<u8>>) -> World {
    let channel = Channel(Rc::new(parts));
    let mut world = open(move |_, now| channel.answer(now, wait(500)));
    world.needs = [true; 2];
    world.stride = wait(20);
    world.now += wait(3_100);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world
}

/// How often two pictures that followed each other were none of the same show.
fn breaks(world: &World) -> usize {
    let next = |pair: &&[(Time, clip::Label)]| {
        let [(at, a), (then, b)] = pair else {
            return false;
        };
        !(b.at - a.at).is_near(*then - *at, ms(45))
    };
    world.seen.windows(2).filter(next).count()
}

/// Whether the sound belongs to the picture.
fn is_in_step(world: &World) -> bool {
    let (Some(picture), Some(sound)) = (world.picture(), world.sound()) else {
        return false;
    };
    picture.at.is_near(sound.at, ms(65))
}

#[test]
fn a_channel_plays_from_the_first_picture_on() {
    let mut world = tune(show(SHOW, 5_000, 40));
    let took = world.now - START - wait(3_100);
    // The next key picture is there after a second and a half.
    assert!(took < wait(3_000), "{took:?} {}", world.story());
    for _ in 0..50 {
        world.run(1.);
        assert!(is_in_step(&world), "{}", world.story());
    }
    world.assert_smooth();
    assert_eq!((breaks(&world), world.requests.len()), (0, 1));
    let (start, _, live, _) = world.timeline().unwrap();
    assert!(live && start < ms(50));
    let (.., offer) = world
        .news
        .iter()
        .find_map(|(at, news)| match news {
            News::Offer(offer) => Some((at, offer)),
            _ => None,
        })
        .unwrap();
    assert_eq!((offer.pictures.len(), offer.sounds.len()), (1, 1));
}

#[test]
fn a_clock_that_wraps_around_or_begins_anew_is_not_noticed() {
    let wraps = show(SHOW, WRAP / GROUP * GROUP - 20_000, 40);
    let jumps = [show(SHOW, 500_000, 10), show(SHOW, 7_000, 30)].concat();
    let back = [show(SHOW, 50_000, 10), show(SHOW, 49_000, 30)].concat();
    for (parts, count) in [(wraps, 0), (jumps, 1), (back, 1)] {
        let mut world = tune(parts);
        world.run(60.);
        world.assert_smooth();
        // The numbers in the pictures do not wrap.
        assert!(breaks(&world) <= count, "{}", world.story());
        assert!(is_in_step(&world), "{}", world.story());
        assert!(world.position().is_near(ms(60_000), ms(200)));
        assert_eq!(world.screens[0].flushes, 0);
    }
}

#[test]
fn tracks_come_and_go() {
    let silent = Shape {
        sound: false,
        mark: 2,
        ..SHOW
    };
    let radio = Shape {
        pictures: None,
        ..SHOW
    };
    for other in [silent, radio] {
        let parts = [
            show(SHOW, 10_000, 8),
            show(other, 26_000, 8),
            show(SHOW, 42_000, 14),
        ];
        let mut world = tune(parts.concat());
        world.needs = [other.pictures.is_some(), other.sound];
        world.run(50.);
        assert!(world.is_playing(), "{}", world.story());
        assert_eq!(world.player.health().stalls, 0, "{}", world.story());
        assert!(is_in_step(&world), "{}", world.story());
        assert!(world.position() > ms(49_000), "{}", world.story());
        let offers = world.news.iter();
        let offers = offers.filter(|(_, news)| matches!(news, News::Offer(_)));
        assert!(offers.count() <= 3);
    }
}

#[test]
fn a_channel_goes_on_after_every_break() {
    let mut dice = Dice(0x7e1e);
    for round in 0..8 {
        let burst = wait([500, 6_000][round % 2]);
        let channel = Channel(Rc::new(show(SHOW, 30_000, 40)));
        let ends = vec![
            dice.roll(40_000) as usize,
            dice.roll(90_000) as usize,
            250_000,
        ];
        let ends = RefCell::new(ends);
        let mut world = open(move |_, now| Reply {
            breaks: ends.borrow_mut().pop().map(|end| end + 1),
            ..channel.answer(now, burst)
        });
        world.needs = [true; 2];
        world.stride = wait(20);
        world.now += wait(6_100);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(60.);
        assert!(world.is_playing(), "{}", world.story());
        assert!(is_in_step(&world), "{}", world.story());
        assert_eq!(world.requests.len(), 4, "{}", world.story());
        if burst > wait(3_000) {
            // What was missed comes with the next connection.
            assert_eq!(breaks(&world), 0, "{}", world.story());
            world.assert_smooth();
        }
    }
}

#[test]
fn a_viewer_can_go_back_in_a_channel_and_an_output_can_begin_again() {
    let mut world = tune(show(SHOW, 5_000, 90));
    world.run(40.);
    for (to, lane) in [
        (12_345, Lane::Picture),
        (30_000, Lane::Sound),
        (3_000, Lane::Picture),
    ] {
        world.send(Event::Seek(ms(to)));
        world.until("playback", World::is_playing);
        assert!(
            world.position().is_near(ms(to), ms(60)),
            "{}",
            world.story()
        );
        world.run(5.);
        world.lose(lane);
        world.run(5.);
        assert!(is_in_step(&world), "{}", world.story());
        assert!(world.screens[index(lane)].taken > 0);
    }
    assert_eq!(world.requests.len(), 1);
    assert_eq!(world.player.health().stalls, 0, "{}", world.story());
    assert!(!world.statuses().contains(&Status::Ended));
}

#[test]
fn damage_does_not_stop_a_channel() {
    let mut dice = Dice(0xda3a6e);
    for _ in 0..6 {
        let mut parts = show(SHOW, 5_000, 30);
        for part in &mut parts {
            for _ in 0..dice.roll(3) {
                let at = dice.roll(part.len() as u64) as usize;
                if dice.roll(2) == 0 {
                    part[at] = dice.roll(256) as u8;
                } else {
                    let end = (at + dice.roll(1_000) as usize).min(part.len());
                    part.drain(at..end);
                }
            }
        }
        let mut world = tune(parts);
        world.needs = [false; 2];
        world.run(50.);
        assert!(world.is_playing(), "{}", world.story());
        assert!(world.position() > ms(42_000), "{}", world.story());
    }
}

/// A gateway that begins a program of its own for everybody who comes, whose clock begins
/// at the same time each time.
fn gateway(same: bool, breaks: Vec<Option<usize>>) -> World {
    let (count, breaks) = (RefCell::new(0), RefCell::new(breaks));
    let mut world = open(move |_, now| {
        *count.borrow_mut() += 1;
        let other = |mark| Shape { mark, ..SHOW };
        let mark = *count.borrow();
        // What it says first can be the same, too.
        let first = if same { 1 } else { mark };
        let parts = [show(other(first), 2_000, 1), show(other(mark), 4_000, 60)];
        let all = parts.concat();
        let sizes: Vec<_> = all.iter().map(Vec::len).collect();
        let all = all.concat();
        let sender = move |from: usize, at: Duration| {
            let groups = (at - now).as_secs_f64() * 1000. / GROUP as f64 + 0.4;
            let whole = sizes.iter().take(groups as usize).sum::<usize>();
            let part = sizes.get(groups as usize).map_or(0, |size| *size) as f64;
            let end = whole + (part * groups.fract()) as usize;
            all[from..end.max(from)].to_vec()
        };
        Reply {
            status: 200,
            live: Some(Sender(Rc::new(sender))),
            breaks: breaks.borrow_mut().pop().flatten(),
            ..Reply::default()
        }
    });
    world.needs = [true; 2];
    world.stride = wait(20);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world
}

#[test]
fn a_clock_that_begins_anew_with_each_connection_stops_nothing() {
    for same in [false, true] {
        let mut world = gateway(same, vec![None, None, Some(600_000)]);
        let label = world.picture().unwrap().mark;
        while world.requests.len() < 2 {
            world.run(0.5);
        }
        world.run(10.);
        assert!(world.is_playing(), "{same} {}", world.story());
        assert!(world.picture().unwrap().mark > label, "{}", world.story());
        world.run(30.);
        assert!(
            world.is_playing() && is_in_step(&world),
            "{}",
            world.story()
        );
        assert_eq!(world.requests.len(), 2, "{same} {}", world.story());
        let (.., live, _) = world.timeline().unwrap();
        assert!(live);
    }
}
