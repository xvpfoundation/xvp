//! How soon playback begins, and whether it goes on from there.

use super::{
    START, assert_true_to,
    films::part,
    open, open_dash,
    service::{Service, Sound},
    source, through,
    world::{Reply, World, ms, wait},
};
use crate::playback::{
    Event, Fetch, Reason, Source, Status,
    film::tests::studio::{Cut, SCALE, Shelfmark, Strip, matroska, movie, pictures, sound},
    testing::Dice,
};
use std::rc::Rc;
use xvp_core::{engine::Preferences, start::RESERVE, time::Time};

const FRONT: Cut = Cut {
    front: true,
    turn: SCALE / 10,
};
const BACK: Cut = Cut {
    front: false,
    turn: SCALE / 10,
};
const INDEXED: Shelfmark = Shelfmark {
    index: true,
    length: true,
    lasting: true,
    order: true,
};

/// A film with this many bits per second. With `wild`, each scene has another number.
fn film(bits: usize, seconds: i64, wild: bool) -> [Strip; 2] {
    let mut dice = Dice(77);
    let mut scene = || match wild {
        true => 0.4 + dice.roll(120) as f64 / 100.,
        false => 1.,
    };
    let scenes: Vec<_> = (0..=seconds / 4).map(|_| scene()).collect();
    let size = |n: usize| {
        let share = if n.is_multiple_of(24) {
            0.25
        } else {
            0.75 / 23.
        };
        (bits as f64 / 8. * scenes[n / 96] * share) as usize
    };
    [pictures(seconds, true, size), sound(seconds, 2, "eng", 341)]
}

fn serve(file: &Rc<Vec<u8>>) -> World {
    let file = Rc::clone(file);
    let source = Source {
        address: "https://a.test/film.mp4".to_owned(),
        ..source()
    };
    let site = move |fetch: &Fetch, _| part(&file, fetch);
    World::new(source, Preferences::default(), site)
}

/// From when on, how many bytes a network carries in a second, and whether it loses all that
/// is on its way.
pub type Weather = Vec<(f64, f64, bool)>;

/// A network that changes at any time and breaks now and then. `rate` is what the film takes.
pub fn weather(dice: &mut Dice, rate: f64, seconds: f64) -> Weather {
    let mut between = |low: f64, high: f64| {
        let place = dice.roll(10_000) as f64 / 10_000.;
        low * (high / low).powf(place)
    };
    let base = rate * between(1.1, 40.);
    let (mut all, mut at) = (Vec::new(), 0.);
    while at < seconds {
        let kind = between(1., 1000.);
        if kind > 300. && at > 0. {
            all.push((at, 0., kind > 600.));
            at += between(0.2, 6.);
        } else {
            all.push((at, base * between(0.25, 2.5), false));
            at += between(0.2, 10.);
        }
    }
    all
}

/// What a viewer saw: after how many seconds the first picture was there and when it moved,
/// how many requests of media there were until then, and how often and how long it stopped.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub picture: f64,
    pub moves: f64,
    pub asked: usize,
    pub stalls: u32,
    pub waited: f64,
}

impl Seen {
    fn add(&mut self, other: Self) {
        self.picture += other.picture;
        self.moves += other.moves;
        self.asked += other.asked;
        self.stalls += other.stalls;
        self.waited += other.waited;
    }
}

/// Watch for so many seconds. A viewer who is `patient` presses play once the whole reserve is
/// here, and so sees what everybody would see if that was the only rule.
pub fn watch(world: &mut World, weather: &Weather, seconds: f64, patient: bool) -> Seen {
    let mut seen = Seen::default();
    let since = |world: &World| (world.now - START).as_secs_f64();
    let (mut next, mut pressed) = (0, false);
    while since(world) < seconds && !matches!(world.status(), Status::Ended | Status::Failed) {
        while let Some((_, speed, breaks)) = weather.get(next).filter(|now| now.0 <= since(world)) {
            world.speed = *speed;
            if *breaks {
                world.cut();
            }
            next += 1;
        }
        if !pressed && (!patient || world.player.health().buffered >= RESERVE) {
            world.send(Event::Play);
            pressed = true;
        }
        world.run(0.01);
        let health = world.player.health();
        if std::mem::replace(&mut seen.stalls, health.stalls) < health.stalls {
            let left = health.buffered;
            assert!(left < ms(100), "it stops with {left:?} {}", world.story());
        }
        if seen.picture == 0. && world.screens[0].shows(world.position()).is_some() {
            seen.picture = since(world);
        }
        if seen.moves == 0. && world.is_playing() {
            seen.moves = since(world);
            let media = |(_, fetch): &&(_, Fetch)| fetch.reason == Reason::Media;
            seen.asked = world.requests.iter().filter(media).count();
        }
    }
    let health = world.player.health();
    (seen.stalls, seen.waited) = (health.stalls, health.waited.as_secs_f64());
    seen
}

#[test]
fn a_film_begins_sooner_on_a_fast_network_and_stops_on_none() {
    let mp4 = Rc::new(movie(&film(1_000_000, 12, true), FRONT, &[]));
    let rate = mp4.len() as f64 / 12.;
    for (factor, most) in [(1.5, 1.01), (2., 1.01), (4., 0.8), (10., 0.8), (50., 1.01)] {
        for delay in [5, 40, 150, 600] {
            let [before, now] = [true, false].map(|patient| {
                let mut world = serve(&mp4);
                world.delay = wait(delay);
                let seen = watch(&mut world, &vec![(0., rate * factor, false)], 20., patient);
                assert_eq!(world.status(), Status::Ended);
                seen
            });
            let name = format!("{factor} times, {delay} ms: {before:?}, {now:?}");
            assert_eq!((before.stalls, now.stalls), (0, 0), "{name}");
            // The world and the viewer look at the clock this often.
            assert!(now.moves <= before.moves * most + 0.02, "{name}");
        }
    }
}

#[test]
fn a_network_that_breaks_stops_a_film_that_began_sooner_hardly_more_often() {
    let mp4 = Rc::new(movie(&film(400_000, 20, true), FRONT, &[]));
    let rate = mp4.len() as f64 / 20.;
    let mut sums = [Seen::default(); 2];
    for seed in 1..=40 {
        for (sum, patient) in sums.iter_mut().zip([true, false]) {
            let mut dice = Dice(seed * 7_919);
            let mut world = serve(&mp4);
            world.delay = wait([5, 40, 150, 600][dice.roll(4) as usize]);
            let weather = weather(&mut dice, rate, 60.);
            sum.add(watch(&mut world, &weather, 60., patient));
        }
    }
    let [before, now] = sums;
    assert!(now.moves < before.moves * 0.95, "{before:?} {now:?}");
    assert!(now.stalls <= before.stalls + 2, "{before:?} {now:?}");
    // Nobody waits longer in all.
    let all = |seen: Seen| seen.moves + seen.waited;
    assert!(all(now) < all(before), "{before:?} {now:?}");
}

#[test]
fn a_picture_that_arrives_early_does_not_hide_a_gap_in_the_buffer() {
    let mp4 = Rc::new(movie(&film(400_000, 60, true), FRONT, &[]));
    let mut world = serve(&mp4);
    let mut dice = Dice(150 * 7_919);
    world.delay = wait([5, 40, 150, 600][dice.roll(4) as usize]);
    let network = weather(&mut dice, mp4.len() as f64 / 60., 3.);
    let seen = watch(&mut world, &network, 3., false);
    assert_eq!(seen.stalls, 1, "{}", world.story());
}

#[test]
fn media_at_the_deadline_plays_before_the_next_stall() {
    let mp4 = Rc::new(movie(&film(4_075_000, 60, false), FRONT, &[]));
    let mut world = serve(&mp4);
    let mut dice = Dice(270 * 7_919);
    world.shares = true;
    world.delay = wait([5, 40, 150, 600][dice.roll(4) as usize]);
    let network = weather(&mut dice, mp4.len() as f64 / 60., 120.);
    let seen = watch(&mut world, &network, 32., false);
    assert_eq!(seen.stalls, 2, "{}", world.story());
    // The last sound that arrives at the deadline takes the film past 15.85 seconds.
    assert!(world.position() > ms(15_850), "{}", world.story());
}

#[test]
fn after_a_stall_a_film_waits_for_the_whole_reserve() {
    let mp4 = Rc::new(movie(&film(2_000_000, 60, false), FRONT, &[]));
    let mut world = serve(&mp4);
    world.speed = 1_000_000.;
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    let ready = |world: &World| world.player.health().buffered;
    assert!(ready(&world) < RESERVE, "{}", world.story());
    world.speed = 0.;
    world.until("a stall", |world| world.status() == Status::Buffering);
    world.speed = 1_000_000.;
    world.until("playback", World::is_playing);
    // The clock is a moment ahead of the look at it.
    assert!(ready(&world) > RESERVE - ms(100), "{}", world.story());
    assert_eq!(world.player.health().stalls, 1);
}

#[test]
fn a_film_does_not_begin_with_less_than_the_outputs_need() {
    let mp4 = Rc::new(movie(&film(2_000_000, 20, false), FRONT, &[]));
    // Sound that is heard late needs its media that much earlier, however fast the network.
    for (reserve, least) in [(0, 500), (200, 500), (600, 1200), (1500, 3000)] {
        let mut world = serve(&mp4);
        world.player.set_reserve(ms(reserve));
        world.speed = 3_000_000.;
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        let ready = world.player.health().buffered;
        let is_right = ready >= ms(least) && ready < ms(least + 200);
        assert!(is_right, "{reserve} {ready:?}");
        world.run(30.);
        let health = world.player.health();
        assert_eq!((health.stalls, world.status()), (0, Status::Ended));
    }
}

#[test]
fn a_film_on_a_fast_network_needs_no_more_round_trips_than_its_header() {
    let film = film(2_000_000, 60, false);
    let files = [
        (movie(&film, FRONT, &[]), 1),
        (movie(&film, BACK, &[]), 2),
        (matroska(&film, INDEXED), 2),
    ];
    for (file, trips) in files {
        let mut world = serve(&Rc::new(file));
        world.delay = wait(200);
        let seen = watch(&mut world, &vec![(0., 10_000_000., false)], 2., false);
        let most = 0.2 * f64::from(trips) + 0.1;
        assert!(seen.moves < most, "{seen:?} {}", world.story());
    }
}

#[test]
fn a_stream_begins_with_its_first_segment_if_the_next_one_comes_in_time() {
    let service = Service {
        sound: Sound::Apart,
        ..Service::default()
    };
    for (open, trips) in [(open as fn(&Service) -> World, 3.), (open_dash, 2.)] {
        let mut world = open(&service);
        world.delay = wait(200);
        let seen = watch(&mut world, &vec![(0., 2_000_000., false)], 60., false);
        assert!(seen.moves < 0.2 * trips + 0.1, "{seen:?} {}", world.story());
        assert_eq!((seen.stalls, world.status()), (0, Status::Ended));
        // This one is hardly fast enough, so it waits for the whole reserve.
        let mut world = open(&service);
        let seen = watch(&mut world, &vec![(0., 80_000., false)], 60., false);
        assert!(seen.moves > 1.5, "{seen:?} {}", world.story());
        assert_eq!((seen.stalls, world.status()), (0, Status::Ended));
    }
}

/// A name, how many bytes it takes in a second, and how to open it.
type Medium = (&'static str, f64, Box<dyn Fn() -> World>);

/// Prints what the rule changes: `cargo test --release -p xvp-native -- --ignored --nocapture
/// measures`. `COUNT` is the number of networks for each medium.
#[test]
#[ignore = "takes minutes"]
fn measures_starts_and_stalls() {
    let mp4 = |bits, wild| Rc::new(movie(&film(bits, 60, wild), FRONT, &[]));
    let steady = mp4(5_000_000, false);
    println!("times delay | picture moves asked stalls, with the whole reserve and now");
    for factor in [1.2, 1.5, 2., 4., 10., 50.] {
        for delay in [5, 40, 150, 600] {
            let mut line = format!("{factor:5} {delay:5}");
            for patient in [true, false] {
                let mut world = serve(&steady);
                world.delay = wait(delay);
                let speed = steady.len() as f64 / 60. * factor;
                let seen = watch(&mut world, &vec![(0., speed, false)], 80., patient);
                let (picture, moves) = (seen.picture * 1000., seen.moves * 1000.);
                line += &format!(
                    " | {picture:5.0} {moves:5.0} {} {}",
                    seen.asked, seen.stalls
                );
            }
            println!("{line}");
        }
    }
    let count = std::env::var("COUNT").map_or(300, |count| count.parse().unwrap());
    let service = Service {
        sound: Sound::Apart,
        count: 30,
        ..Service::default()
    };
    let play = |name, file: Rc<Vec<u8>>| -> Medium {
        let rate = file.len() as f64 / 60.;
        (name, rate, Box::new(move || serve(&file)))
    };
    let other = service.clone();
    let media = [
        play("film 0.4", mp4(400_000, true)),
        play("film 2", mp4(2_000_000, true)),
        play("film 5", mp4(5_000_000, true)),
        play("film 5 even", steady),
        ("HLS", 60_000., Box::new(move || open(&service))),
        ("DASH", 60_000., Box::new(move || open_dash(&other))),
    ];
    for (name, rate, open) in media {
        let mut sums = [Seen::default(); 2];
        let mut more = 0;
        for seed in 1..=count {
            let both = [true, false].map(|patient| {
                let mut dice = Dice(seed * 7_919);
                let mut world = open();
                world.delay = wait([5, 40, 150, 600][dice.roll(4) as usize]);
                let weather = weather(&mut dice, rate, 120.);
                watch(&mut world, &weather, 120., patient)
            });
            more += u32::from(both[1].stalls > both[0].stalls);
            sums.iter_mut()
                .zip(both)
                .for_each(|(sum, seen)| sum.add(seen));
        }
        for (rule, sum) in ["reserve", "now"].iter().zip(sums) {
            println!(
                "{name:12} {rule:8} picture {:5.0} moves {:5.0} ms, {:4} stalls of {:6.1} s",
                sum.picture * 1000. / count as f64,
                sum.moves * 1000. / count as f64,
                sum.stalls,
                sum.waited
            );
        }
        println!("{name:12} {more} of {count} stop more often");
    }
}

/// Bytes of the sound of a stream in a second.
pub const SOUND: f64 = 200. * 48_000. / 1_024.;

/// A minute of a stream whose segments last so many milliseconds. Each is one fragment.
pub fn stream(length: i64, qualities: &[usize]) -> Service {
    Service {
        sound: Sound::Apart,
        length,
        count: 60_000 / length as u64,
        qualities: qualities.to_vec(),
        ..Service::default()
    }
}

/// Prints how soon streams begin and go on after a seek, and how often they stop:
/// `cargo test --profile prove -p xvp-native -- --ignored --nocapture measures_streams`.
/// `COUNT` is the number of networks for each of them.
#[test]
#[ignore = "takes minutes"]
fn measures_streams() {
    type Open = fn(&Service) -> World;
    let kinds = [("HLS", open as Open), ("DASH", open_dash)];
    let (size, qualities) = (20_000, [4_000, 10_000, 20_000]);
    // A network where one download waits for the other brings the sound last.
    let shares = std::env::var("APART").is_err();
    println!("kind seconds times | at 5, 40 and 150 ms: picture moves stalls, and after a seek");
    for (name, open) in kinds {
        for length in [2_000, 4_000, 6_000] {
            for factor in [1.2, 1.5, 2., 4., 10.] {
                let mut line = format!("{name:4} {} {factor:4}", length / 1_000);
                for delay in [5, 40, 150] {
                    let service = stream(length, &[size]);
                    let speed = (size as f64 * 25. + SOUND) * factor;
                    let mut world = open(&service);
                    (world.delay, world.shares) = (wait(delay), shares);
                    let seen = watch(&mut world, &vec![(0., speed, false)], 80., false);
                    assert_true_to(&world, &service);
                    let mut world = open(&service);
                    (world.delay, world.shares, world.speed) = (wait(delay), shares, speed);
                    world.send(Event::Play);
                    world.run(8.);
                    let began = world.now;
                    world.send(Event::Seek(ms(45_300)));
                    world.until("playback", World::is_playing);
                    let sought = (world.now - began).as_millis();
                    let [picture, moves] = [seen.picture, seen.moves].map(|s| s * 1000.);
                    let stalls = seen.stalls;
                    line += &format!(" | {picture:5.0} {moves:5.0} {stalls} {sought:5}");
                }
                println!("{line}");
            }
        }
    }
    let count = std::env::var("COUNT").map_or(300, |count| count.parse().unwrap());
    let mp4 = Rc::new(movie(&film(4_075_000, 60, false), FRONT, &[]));
    let mut media: Vec<Medium> = vec![(
        "film",
        mp4.len() as f64 / 60.,
        Box::new(move || serve(&mp4)),
    )];
    for (name, open) in kinds {
        for length in [2_000, 4_000, 6_000] {
            for qualities in [&[size][..], &qualities] {
                let service = stream(length, qualities);
                let rate = qualities[0] as f64 * 25. + SOUND;
                let all = format!("{name} {} s, {}", length / 1_000, qualities.len());
                media.push((all.leak(), rate, Box::new(move || open(&service))));
            }
        }
    }
    for (name, rate, open) in media {
        let (mut sum, mut most) = (Seen::default(), 0);
        for seed in 1..=count {
            let mut dice = Dice(seed * 7_919);
            let mut world = open();
            world.shares = shares;
            world.delay = wait([5, 40, 150, 600][dice.roll(4) as usize]);
            let weather = weather(&mut dice, rate, 120.);
            let seen = watch(&mut world, &weather, 120., false);
            most = most.max(seen.stalls);
            sum.add(seen);
        }
        let [picture, moves] = [sum.picture, sum.moves].map(|s| s * 1000. / count as f64);
        println!(
            "{name:12} picture {picture:5.0} moves {moves:5.0} ms, {:4} stalls of {:6.1} s, at most {most}",
            sum.stalls, sum.waited
        );
    }
}

#[test]
fn no_byte_of_a_film_with_a_long_header_comes_twice() {
    // A cover, for example.
    let extra = [&1_500_008u32.to_be_bytes()[..], b"free", &[0; 1_500_000]].concat();
    let film = movie(&film(2_000_000, 30, false), FRONT, &extra);
    let mut world = serve(&Rc::new(film));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    let ranges = world.requests.iter().filter_map(|(_, fetch)| fetch.range);
    let mut ranges: Vec<_> = ranges.collect();
    ranges.sort_unstable();
    let apart = ranges.windows(2).all(|two| two[0].1 < two[1].0);
    assert!(apart, "{}", world.story());
}

/// How much was ready when the clock began.
fn reserve(world: &mut World) -> Time {
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.player.health().buffered
}

#[test]
fn a_film_that_begins_with_much_more_than_it_takes_later_does_not_begin_too_soon() {
    // Its first ten seconds take five times as much as the others. Matroska does not say so.
    let size = |n: usize| if n < 240 { 50_000 } else { 10_000 };
    let strips = [pictures(60, true, size), sound(60, 2, "eng", 341)];
    let mut world = serve(&Rc::new(matroska(&strips, INDEXED)));
    world.speed = 50_000. * 24. * 1.3;
    let ready = reserve(&mut world);
    assert!(ready > RESERVE - ms(100), "{ready:?} {}", world.story());
}

#[test]
fn a_service_that_promises_less_than_it_sends_does_not_begin_too_soon() {
    let service = Service {
        sound: Sound::Apart,
        count: 20,
        ..Service::default()
    };
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| {
        let mut reply = server.answer(fetch, now);
        if fetch.address.ends_with("main.m3u8") {
            let text = String::from_utf8(reply.body).unwrap();
            let less = text.replace("BANDWIDTH=480000", "BANDWIDTH=48000");
            assert_ne!(text, less);
            reply = Reply::ok(less.into_bytes());
        }
        Some(reply)
    });
    world.speed = 72_000.;
    let ready = reserve(&mut world);
    assert!(ready > RESERVE - ms(100), "{ready:?} {}", world.story());
}

#[test]
fn a_network_that_was_lost_has_to_show_that_it_is_back() {
    let mp4 = Rc::new(movie(&film(2_000_000, 30, false), FRONT, &[]));
    let rate = mp4.len() as f64 / 30.;
    let mut world = serve(&mp4);
    world.speed = rate * 4.;
    world.send(Event::Play);
    world.run(0.15);
    assert!(!world.is_playing(), "{}", world.story());
    // The phone looks for another network.
    world.delay = wait(3_000);
    world.cut();
    let ready = reserve(&mut world);
    assert!(ready > RESERVE - ms(100), "{ready:?} {}", world.story());
}

#[test]
fn a_seek_takes_one_request_until_the_film_goes_on() {
    let mp4 = Rc::new(movie(&film(5_000_000, 100, true), FRONT, &[]));
    let mut world = serve(&mp4);
    world.speed = 2_500_000.;
    world.send(Event::Play);
    world.run(4.);
    // To what is here, far ahead, and back.
    for (to, most, longest) in [(12, 0, 0.02), (80, 1, 0.6), (20, 1, 0.6)] {
        let (asked, began) = (world.requests.len(), world.now);
        world.send(Event::Seek(ms(to * 1000)));
        world.until("playback", World::is_playing);
        let asked = world.requests.len() - asked;
        let took = (world.now - began).as_secs_f64();
        let name = format!("{asked} requests to {to} s, {took} s {}", world.story());
        assert!(asked <= most && took < longest, "{name}");
        world.run(2.);
    }
}
