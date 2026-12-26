//! What goes wrong out there, and what a phone should not do because of it.

use super::{LASTS, STATION, Station, behind, frame, heard, listen, open, tune};
use crate::playback::{
    Event, News, Status,
    testing::Dice,
    tests::{
        START,
        world::{Reply, Sender, World, ms, wait},
    },
};
use std::{cell::Cell, rc::Rc, time::Duration};
use xvp_core::time::Time;

fn frames(count: u32) -> Vec<u8> {
    (0..count).flat_map(frame).collect()
}

/// The live flag of everything that the application heard of the timeline.
fn lives(world: &World) -> Vec<bool> {
    let live = |(_, news): &(Duration, News)| match news {
        News::Timeline { live, .. } => Some(*live),
        _ => None,
    };
    world.news.iter().filter_map(live).collect()
}

#[test]
fn no_frame_is_heard_twice_or_left_out_after_a_break() {
    let mut dice = Dice(0x51a7e);
    for _ in 0..8 {
        let end = 60_000 + dice.roll(30_000) as usize;
        let breaks = Cell::new(Some(end));
        let mut world = open(move |_, now| Reply {
            breaks: breaks.take(),
            ..STATION.answer(now)
        });
        world.stride = wait(5);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        // Two or three frames at a time.
        world.speed = 200_000.;
        let mut last = heard(&world).unwrap();
        let end = world.now + wait(12_000);
        while world.now < end {
            world.run(0.005);
            let now = heard(&world).unwrap();
            assert!(now == last || now == last + 1, "{last} {now}");
            last = now;
        }
        assert_eq!(world.requests.len(), 2);
        world.assert_smooth();
    }
}

#[test]
fn a_listener_hears_that_a_station_is_gone_although_a_little_is_left() {
    // Half a second of sound is not enough to begin.
    let first = Cell::new(true);
    let mut world = open(move |_, now| {
        if first.take() {
            return Reply {
                breaks: Some(8_000),
                ..STATION.answer(now)
            };
        }
        Reply::status(503)
    });
    world.send(Event::Play);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    assert!(world.requests.len() < 10, "{}", world.requests.len());
}

#[test]
fn somebody_who_paused_asks_a_dead_station_only_a_few_times() {
    let away = START + wait(20_000);
    let mut world = open(move |_, now| {
        if now >= away {
            return Reply::status(503);
        }
        STATION.answer(now)
    });
    world.stride = wait(50);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(20.);
    world.send(Event::Pause);
    world.cut();
    world.run(1_800.);
    assert_eq!(world.status(), Status::Paused);
    assert!(world.requests.len() < 16, "{}", world.requests.len());
    // It is back as soon as they play, and goes on where they were.
    world.change(|_, now| STATION.answer(now));
    world.send(Event::Play);
    world.run(1.);
    assert!(world.is_playing(), "{}", world.story());
    listen(&mut world, 1.5);
    world.run(20.);
    assert!(world.is_playing(), "{}", world.story());
    assert!(behind(&world, &STATION) < 8., "{}", world.story());
}

#[test]
fn a_station_that_says_a_few_words_at_a_time_is_not_asked_all_the_time() {
    // Something else each time, or that it is not for this listener again and again.
    for other in [true, false] {
        let mut from = 0;
        let mut world = open(move |_, _| {
            from += if other { 400 } else { 0 };
            Reply {
                station: Some("Radio".to_owned()),
                hide_length: true,
                ..Reply::ok((from..from + 400).flat_map(frame).collect())
            }
        });
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(120.);
        // That is a little more than ten seconds each time.
        assert_eq!(world.is_playing(), other, "{}", world.story());
        let most = if other { 20 } else { 40 };
        assert!(world.requests.len() < most, "{}", world.requests.len());
    }
}

#[test]
fn whoever_begins_late_hears_what_is_on_now() {
    let mut world = tune(&STATION);
    world.stride = wait(50);
    // The application prepares the station, and its user takes some time.
    world.send(Event::Tick);
    world.run(200.);
    assert_eq!(world.status(), Status::Paused);
    let received = world.player.health().received;
    assert!(received < 60 * 16_000, "{received}");
    world.send(Event::Play);
    world.run(3.);
    assert!(world.is_playing(), "{}", world.story());
    assert!(
        behind(&world, &STATION) < 6.,
        "{}",
        behind(&world, &STATION)
    );
    listen(&mut world, 30.);
    assert_eq!(world.player.health().stalls, 0, "{}", world.story());
}

#[test]
fn a_listener_can_go_back_while_the_station_is_away() {
    for after in [9., 9.5, 10., 11., 12., 14.] {
        let away = START + wait(60_000)..START + wait(80_000);
        let mut world = open(move |_, now| {
            if away.contains(&now) {
                return Reply::status(503);
            }
            STATION.answer(now)
        });
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run((START + wait(60_000) - world.now).as_secs_f64());
        world.cut();
        world.run(after);
        assert!(matches!(world.status(), Status::Reconnecting { .. }));
        world.send(Event::Seek(ms(20_000)));
        world.until("playback", World::is_playing);
        let off = world.position() - ms(20_000);
        assert!(
            off < ms(2_000) && off > -ms(100),
            "{after} {}",
            world.story()
        );
        listen(&mut world, 30.);
        // Now is still where it was.
        let (_, end, _, distance) = world.timeline().unwrap();
        assert!(distance < ms(5_000), "{after} {}", world.story());
        world.send(Event::Seek(end));
        world.until("playback", World::is_playing);
        world.run(1.);
        assert!(behind(&world, &STATION) < 8., "{after} {}", world.story());
    }
}

#[test]
fn a_song_that_comes_slowly_and_breaks_still_plays_to_its_end() {
    for speed in [20_000., 24_000.] {
        let bytes = frames(1_600);
        let mut breaks = Some(bytes.len() / 2);
        let mut world = open(move |_, _| Reply {
            status: 200,
            body: bytes.clone(),
            hide_length: true,
            breaks: breaks.take(),
            ..Reply::default()
        });
        world.speed = speed;
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.until("the end", |world| world.status() == Status::Ended);
        let length = Time::from_seconds(1_600. * LASTS).unwrap();
        assert!(world.position().is_near(length, ms(60)));
        assert_eq!(world.requests.len(), 2, "{}", world.story());
        assert_eq!(world.sets.len(), 1, "{}", world.story());
    }
}

#[test]
fn a_song_is_no_broadcast_once_that_is_clear() {
    let mut world = open(|_, _| Reply {
        hide_length: true,
        ..Reply::ok(frames(8_000))
    });
    // The song is here after ten seconds, and takes more than three minutes.
    world.speed = 330_000.;
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(5.);
    assert_eq!(lives(&world).last(), Some(&false), "{}", world.story());
    world.send(Event::Seek(ms(150_000)));
    world.run(8.);
    world.send(Event::Seek(ms(150_000)));
    world.run(3.);
    assert!(world.is_playing() && world.position() > ms(150_000));
    let first = lives(&world).iter().position(|live| !live).unwrap();
    assert!(lives(&world)[first..].iter().all(|live| !live));
}

#[test]
fn a_station_whose_studio_is_away_for_a_moment_comes_back() {
    let away = START + wait(30_000)..START + wait(50_000);
    let mut world = open(move |_, now| {
        if away.contains(&now) {
            return Reply::status(404);
        }
        STATION.answer(now)
    });
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run((START + wait(30_000) - world.now).as_secs_f64());
    world.cut();
    world.run(45.);
    assert!(world.is_playing(), "{}", world.story());
    listen(&mut world, 20.);
}

#[test]
fn a_station_that_is_not_there_is_told_at_once() {
    for status in [401, 403, 404, 410] {
        let mut world = open(move |_, _| Reply::status(status));
        world.send(Event::Play);
        world.run(1.);
        assert_eq!(world.status(), Status::Failed, "{status}");
        assert_eq!(world.requests.len(), 1);
    }
}

#[test]
fn a_box_can_take_its_time_to_answer_again() {
    let mut world = tune(&STATION);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(20.);
    // It looks for its channel first.
    world.delay = wait(7_000);
    world.cut();
    world.run(40.);
    assert!(world.is_playing(), "{}", world.story());
    listen(&mut world, 20.);
    assert!(world.requests.len() < 5, "{}", world.story());
}

#[test]
fn a_long_file_without_a_stated_length_plays_on_with_little_memory() {
    // A frame of MP3 with 320 kbit/s. Three quarters of an hour of them take 110 MB.
    let count = 105_000_u32;
    let size = 1_044;
    let long = move |number: usize| {
        let mut frame = vec![0xff, 0xfb, 0xe0, 0xc0];
        frame.extend((number as u32).to_be_bytes());
        frame.resize(size, 7);
        frame
    };
    let sender = move |from: usize, _: Duration| {
        let until = (from + 200_000).min(count as usize * size);
        let numbers = from / size..until.div_ceil(size);
        let bytes: Vec<_> = numbers.flat_map(long).collect();
        let skipped = from / size * size;
        bytes[from - skipped..until.max(from) - skipped].to_vec()
    };
    let mut world = open(move |_, _| Reply {
        status: 200,
        live: Some(Sender(Rc::new(sender))),
        breaks: Some(count as usize * size),
        closes: true,
        ..Reply::default()
    });
    (world.stride, world.speed) = (wait(100), 400_000.);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    for _ in 0..50 {
        world.run(60.);
        let kept = world.player.health().kept;
        assert!(kept < 8 * 1024 * 1024, "{kept}");
        if world.status() == Status::Ended {
            break;
        }
        assert!(world.is_playing(), "{}", world.story());
    }
    world.until("the end", |world| world.status() == Status::Ended);
    let length = Time::from_seconds(f64::from(count) * LASTS).unwrap();
    assert!(world.position().is_near(length, ms(60)));
    world.assert_smooth();
    assert!(world.requests.len() < 5, "{}", world.story());
}

#[test]
fn a_question_that_nobody_answered_is_asked_again() {
    // The station changes its format when it comes back, and the connection of the player
    // is over before the device has said whether it can play that.
    let mut world = tune(&STATION);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(10.);
    let other = |number: u32| {
        let mut frame = vec![0xff, 0xfb, 0x94, 0xc0];
        frame.extend(number.to_be_bytes());
        frame.resize(384, 7);
        frame
    };
    let again = move |from: usize, now: Duration| {
        let end = (now - START).as_secs_f64() / (1152. / 48_000.);
        let bytes: Vec<_> = (0..end as u32).flat_map(other).collect();
        bytes.get(from..).unwrap_or_default().to_vec()
    };
    world.change(move |_, _| Reply {
        status: 200,
        live: Some(Sender(Rc::new(again))),
        ..Reply::default()
    });
    world.deaf = true;
    world.cut();
    world.run(9.);
    assert!(matches!(world.status(), Status::Reconnecting { .. }));
    world.deaf = false;
    world.run(20.);
    assert!(world.is_playing(), "{}", world.story());
}

#[test]
fn nobody_can_be_faster_than_a_broadcast() {
    let mut world = tune(&STATION);
    world.send(Event::Play);
    world.send(Event::Rate(2.));
    world.until("playback", World::is_playing);
    world.run(60.);
    assert!(world.player.health().stalls < 2, "{}", world.story());
    // Whoever is behind catches up.
    world.send(Event::Pause);
    world.run(60.);
    world.send(Event::Play);
    world.run(30.);
    assert!(behind(&world, &STATION) < 45.);
    world.run(60.);
    assert!(behind(&world, &STATION) < 8.);
    assert!(world.player.health().stalls < 2, "{}", world.story());
}

#[test]
fn a_file_without_a_stated_length_can_begin_in_the_middle() {
    let bytes = frames(8_000);
    let source = crate::playback::Source {
        address: "https://a.test/podcast".to_owned(),
        start: Some(ms(100_000)),
        ..Default::default()
    };
    let mut world = World::new(source, Default::default(), move |_, _| Reply {
        hide_length: true,
        ..Reply::ok(bytes.clone())
    });
    world.player.alone();
    world.needs = [false, true];
    world.speed = 500_000.;
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(
        world.position().is_near(ms(100_000), ms(100)),
        "{}",
        world.story()
    );
    // Nobody can begin a broadcast in the middle, so this one begins now.
    let source = crate::playback::Source {
        address: "https://a.test/live".to_owned(),
        start: Some(ms(100_000)),
        ..Default::default()
    };
    let station = Station {
        icy: false,
        ..STATION
    };
    let mut world = World::new(source, Default::default(), move |_, now| {
        station.answer(now)
    });
    world.player.alone();
    world.needs = [false, true];
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.now - START < wait(5_000), "{}", world.story());
}

#[test]
fn bytes_that_make_no_sense_from_some_time_on_end_playback() {
    // A sign-in page of a hotel takes the place of the station.
    let page = b"<html>Please sign in</html>".repeat(100);
    let mut world = tune(&STATION);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(20.);
    world.change(move |_, _| Reply::ok(page.clone()));
    world.cut();
    world.run(200.);
    assert_eq!(world.status(), Status::Failed, "{}", world.story());
    assert!(world.requests.len() < 60, "{}", world.requests.len());
}
