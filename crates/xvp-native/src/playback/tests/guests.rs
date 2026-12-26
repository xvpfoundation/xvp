//! Files that go from the readers of the core to the one of somebody else and back, as an
//! application sees it.

use super::{
    START,
    clip::{self, Part, Shape},
    films::part,
    source,
    trouble::torment_as,
    world::{Reply, World, ms, wait},
};
use crate::playback::{
    Event, Fetch, Lane, News, Readers, Source, Status,
    film::tests::{
        studio::{Kind, Shelfmark, Shot, Strip, matroska, pictures, plain, texts},
        tape::{Count, Faults, GOOD, Gate, Tape, readers, tape},
    },
};
use std::time::Duration;
use xvp_core::{engine::Preferences, time::Time};

const SHAPE: Shape = Shape {
    pictures: Some(4_000),
    sound: true,
    captions: false,
    mark: 0,
};

/// A film with two languages and a subtitle on a tape, where every sample says when it
/// belongs.
fn reel(length: i64, kind: Tape) -> Vec<u8> {
    let [film, sound] = clip::samples(SHAPE, length);
    let [_, other] = clip::samples(Shape { mark: 1, ..SHAPE }, length);
    let strip = |kind, language, samples: Vec<Part>| Strip {
        kind,
        language,
        shots: samples
            .into_iter()
            .map(|(at, lasts, key, bytes)| Shot {
                at,
                lasts,
                key,
                bytes,
            })
            .collect(),
    };
    let film = [
        strip(Kind::Picture, "und", film),
        strip(Kind::Sound, "eng", sound),
        strip(Kind::Sound, "fra", other),
        texts(
            &[(11_000, 14_000, "Hello"), (15_000, 17_000, "World")],
            "eng",
        ),
    ];
    tape(&film, kind)
}

fn film(name: &str) -> Source {
    Source {
        address: format!("https://a.test/{name}"),
        ..source()
    }
}

/// A player with another reader, for one file on a server that can fail.
fn serve(
    file: Vec<u8>,
    source: Source,
    readers: Readers,
    mut other: impl FnMut(&Fetch, Duration) -> Option<Reply> + 'static,
) -> World {
    let mut world = World::new(source, Preferences::default(), move |fetch, now| {
        other(fetch, now).unwrap_or_else(|| part(&file, fetch))
    });
    // The other half of Android does the same.
    world.player.alone();
    world.player.invite(readers);
    world
}

fn declines(world: &World) -> Vec<&'static str> {
    let reason = |(_, news): &(Duration, News)| match news {
        News::Declined(reason) => Some(*reason),
        _ => None,
    };
    world.news.iter().filter_map(reason).collect()
}

/// Every picture was on the screen at its time.
fn assert_true(world: &World) {
    assert!(!world.seen.is_empty());
    for (position, label) in &world.seen {
        let near = label.at.is_near(*position, ms(60));
        assert!(near, "{label:?} {position:?} {}", world.story());
    }
}

#[test]
fn a_file_that_only_another_reader_understands_plays_like_every_other_one() {
    let file = reel(30_000, GOOD);
    let size = file.len() as u64;
    let count = Count::default();
    let mut world = serve(
        file,
        film("film.tape"),
        readers(Faults::default(), &count),
        |_, _| None,
    );
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true(&world);
    assert!(world.position().is_near(ms(30_000), ms(50)));
    // Nobody hears that two of them had a look.
    let plain = [Status::Playing, Status::Ended];
    assert_eq!(world.statuses(), plain, "{}", world.story());
    assert_eq!(world.sets, [Time::ZERO]);
    assert_eq!(world.screens[0].taken, 750);
    assert!(world.player.health().received < size + size / 10);
    assert_eq!(count.made(), 1);
    drop(world);
    count.assert_gone();
}

#[test]
fn what_the_viewer_wanted_before_counts_for_the_other_reader() {
    for nearby in [false, true] {
        begin_in_the_middle(nearby);
    }
}

fn begin_in_the_middle(nearby: bool) {
    let count = Count::default();
    let source = Source {
        start: Some(ms(12_000)),
        nearby,
        ..film("film.tape")
    };
    let readers = readers(Faults::default(), &count);
    let mut world = serve(reel(180_000, GOOD), source, readers, |_, _| None);
    world.send(Event::Rate(2.0));
    world.send(Event::Play);
    world.send(Event::Preview(Some(ms(12_500))));
    world.until("playback", World::is_playing);
    assert_eq!(world.rate, 2.0);
    assert!(world.position().is_near(ms(12_000), ms(100)));
    world.send(Event::Select {
        lane: Lane::Sound,
        choice: Some(1),
    });
    world.send(Event::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    world.run(2.0);
    assert_eq!(world.sound().unwrap().mark, 1);
    let cues = |world: &World| {
        let shows = |(_, news): &(Duration, News)| match news {
            News::Cues(cues) => cues.first().map(|cue| cue.text.clone()),
            _ => None,
        };
        world.news.iter().filter_map(shows).collect::<Vec<_>>()
    };
    assert_eq!(cues(&world), ["World"], "{}", world.story());
    world.send(Event::Seek(ms(150_000)));
    world.run(0.5);
    world.send(Event::Seek(ms(12_000)));
    world.run(0.8);
    // One that began before that is worth some more bytes only if they are here.
    let hello: &[&str] = if nearby { &["Hello"] } else { &[] };
    assert_eq!(cues(&world)[1..], *hello, "{}", world.story());
    assert_true(&world);
}

#[test]
fn a_file_that_nobody_understands_is_declined_once() {
    let file = vec![7; 400_000];
    let count = Count::default();
    let refuses = Faults {
        refuses: true,
        ..Faults::default()
    };
    let broken = Faults {
        opens_broken: true,
        ..Faults::default()
    };
    let nobody = Readers::new(|| None, || ());
    let fails = Readers::new(|| panic!("no reader at all"), || ());
    for readers in [
        readers(refuses, &count),
        readers(broken, &count),
        nobody,
        fails,
    ] {
        let mut world = serve(file.clone(), film("film.xyz"), readers, |_, _| None);
        world.send(Event::Play);
        world.run(5.0);
        let reason = "a format that no reader here understands";
        assert_eq!(declines(&world), [reason]);
        count.assert_gone();
    }
    assert_eq!(count.made(), 2);
}

#[test]
fn a_film_with_a_strange_track_plays_without_it_if_nobody_helps() {
    let mut file = clip::film(SHAPE, 10_000, true);
    let name = file.windows(4).position(|name| name == b"mp4a").unwrap();
    file[name..name + 4].copy_from_slice(b"what");
    let count = Count::default();
    let readers = readers(Faults::default(), &count);
    let mut world = serve(file, film("film.mp4"), readers, |_, _| None);
    world.needs = [true, false];
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true(&world);
    // The other one had its chance.
    assert_eq!(count.made(), 1);
    // Nobody asks for one if our own understands everything.
    let file = clip::film(SHAPE, 5_000, true);
    let readers = tape_readers(&count);
    let mut world = serve(file, film("film.mp4"), readers, |_, _| None);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(count.made(), 1);
}

#[test]
fn a_film_whose_sound_only_another_reader_unpacks_goes_there_first() {
    let mark = Shelfmark {
        index: true,
        length: true,
        lasting: true,
        order: true,
    };
    let film_of = |codec: &[u8]| {
        let mut file = matroska(&[pictures(5, true, |_| 200), plain(5, 2)], mark);
        let name = b"A_PCM/INT/LIT";
        let at = file.windows(name.len()).position(|part| part == name);
        let at = at.unwrap();
        file[at..at + name.len()].fill(0);
        file[at..at + codec.len()].copy_from_slice(codec);
        file
    };
    for (codec, asks) in [(&b"A_WAVPACK4"[..], 1), (b"A_TTA1", 1), (b"A_ALAC", 0)] {
        let count = Count::default();
        let readers = tape_readers(&count);
        let mut world = serve(film_of(codec), film("film.mkv"), readers, |_, _| None);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        assert_eq!(count.made(), asks, "{codec:?}");
    }
}

fn tape_readers(count: &Count) -> Readers {
    readers(Faults::default(), count)
}

#[test]
fn a_tape_can_be_searched_and_stepped_through() {
    let count = Count::default();
    let file = reel(60_000, GOOD);
    let mut world = serve(file, film("film.tape"), tape_readers(&count), |_, _| None);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(3.0);
    for to in [45_100, 2_100, 45_900, 59_000, 20_020] {
        world.send(Event::Seek(ms(to)));
        world.until("playback", |world| {
            world.is_playing() && world.sets.last().unwrap().is_near(ms(to), ms(100))
        });
        world.run(0.5);
        assert!(world.position().is_near(ms(to + 500), ms(100)));
    }
    assert_eq!(world.gaps, [Duration::ZERO; 2]);
    world.send(Event::Pause);
    world.run(0.5);
    for forward in [true, true, false, false, false, true] {
        let before = world.picture().unwrap().at;
        world.go(forward);
        world.run(0.3);
        let after = world.picture().unwrap().at;
        let by = if forward { ms(40) } else { ms(-40) };
        assert!(after.is_near(before + by, ms(2)), "{before:?} {after:?}");
    }
    assert_true(&world);
    drop(world);
    count.assert_gone();
}

#[test]
fn a_tape_goes_on_after_a_server_was_away() {
    let count = Count::default();
    let away = START + wait(2_000)..START + wait(60_000);
    let source = Source {
        start: Some(ms(10_000)),
        ..film("film.tape")
    };
    let gone = move |_: &Fetch, now| away.contains(&now).then(Reply::default);
    let file = reel(90_000, GOOD);
    let mut world = serve(file, source, tape_readers(&count), gone);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.until("the end", |world| world.status() == Status::Ended);
    let again = |status: &Status| matches!(status, Status::Reconnecting { .. });
    assert!(world.statuses().iter().any(again), "{}", world.story());
    assert!(world.position().is_near(ms(90_000), ms(50)));
    assert_true(&world);
    assert!(count.made() >= 2);
    drop(world);
    count.assert_gone();
}

#[test]
fn nothing_holds_up_a_viewer_who_leaves_a_place_where_no_bytes_come() {
    let count = Count::default();
    let file = reel(60_000, GOOD);
    // Nobody ever gets the middle of the file.
    let half = file.len() as u64 / 2;
    let silent = move |fetch: &Fetch, _| {
        let range = fetch.range.unwrap();
        let middle = range.1 > half && range.0 < half + 400_000;
        middle.then(|| Reply {
            silent: true,
            ..Reply::default()
        })
    };
    let mut world = serve(file, film("film.tape"), tape_readers(&count), silent);
    world.send(Event::Seek(ms(30_500)));
    world.send(Event::Play);
    world.run(3.0);
    assert!(!world.is_playing(), "{}", world.story());
    let since = world.now;
    world.send(Event::Seek(ms(2_000)));
    world.until("playback", World::is_playing);
    assert!(world.now - since < wait(600), "{}", world.story());
    world.send(Event::Seek(ms(30_500)));
    world.run(1.0);
    // The reader waits for bytes, and the player goes away.
    assert_eq!(count.living(), 1);
    drop(world);
    count.assert_gone();
}

#[test]
fn a_reader_that_hangs_from_the_beginning_costs_a_thread_and_nothing_else() {
    let gate = Gate::default();
    let count = Count::default();
    let faults = Faults {
        hangs: Some((1, gate.clone())),
        ..Faults::default()
    };
    let readers = readers(faults, &count);
    let file = reel(10_000, GOOD);
    // One after the other, on the same device.
    for _ in 0..5 {
        let readers = readers.clone();
        let mut world = serve(file.clone(), film("film.tape"), readers, |_, _| None);
        world.send(Event::Play);
        world.run(100.0);
        assert!(!world.is_playing());
        let over = !declines(&world).is_empty() || world.status() == Status::Failed;
        assert!(over, "{}", world.story());
        assert!(count.living() <= 8);
    }
    gate.open();
    count.assert_gone();
}

#[test]
fn no_order_of_events_breaks_a_tape() {
    let file = reel(90_000, GOOD);
    for seed in 1..=16 {
        println!("seed {seed}");
        let count = Count::default();
        let readers = tape_readers(&count);
        let file = file.clone();
        let server = move |fetch: &Fetch, _| part(&file, fetch);
        let mut world = torment_as("film.tape", server, seed, |world| {
            world.player.invite(readers);
        });
        if world.status() != Status::Failed {
            world.send(Event::Seek(ms(60_000)));
            world.send(Event::Play);
            world.until("the end", |world| world.status() == Status::Ended);
        }
        drop(world);
        count.assert_gone();
    }
}
