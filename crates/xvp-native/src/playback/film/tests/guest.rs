//! Files that only somebody else's reader understands: a [`tape`](super::tape) on the same
//! stage as every film.

use super::{
    drawn::{signs, widths},
    tape::{Count, Deck, Faults, GOOD, Gate, SECOND, Tape, readers, tape},
    *,
};
use crate::playback::film::guest::Guest;

/// A guest for a tape, with the faults of its reader.
fn guest(faults: Faults, count: &Count) -> Guest {
    let film = Film::new("https://a.test/film.tape", false, false);
    Guest::new(
        film,
        Deck::boxed(faults.clone(), count),
        &readers(faults, count),
    )
}

fn stage(bytes: Vec<u8>, faults: Faults, count: &Count) -> Stage<Guest> {
    let server = Server::new(bytes);
    Stage::new(guest(faults, count), move |fetch: &Fetch, _| {
        server.answer(fetch)
    })
}

fn good(bytes: Vec<u8>) -> Stage<Guest> {
    stage(bytes, Faults::default(), &Count::default())
}

/// Tapes that leave out one thing or another.
fn tapes() -> [Tape; 5] {
    [
        GOOD,
        Tape {
            decode: false,
            ..GOOD
        },
        Tape {
            lasting: false,
            length: false,
            ..GOOD
        },
        Tape {
            index: false,
            decode: false,
            lasting: false,
            ..GOOD
        },
        Tape {
            skew: SECOND / 2,
            ..GOOD
        },
    ]
}

#[test]
fn a_tape_plays_from_its_first_to_its_last_picture() {
    let film = film(40);
    for kind in tapes() {
        let bytes = tape(&film, kind);
        let size = bytes.len() as u64;
        let count = Count::default();
        let mut stage = stage(bytes, Faults::default(), &count);
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 960, "{kind:?}");
        assert_eq!(check(&stage, Lane::Sound, &film[1]), 1875, "{kind:?}");
        assert_eq!(stage.stalls, 1, "{kind:?} {}", stage.story());
        assert_eq!(stage.twice(), 0, "{kind:?} {}", stage.story());
        assert!(media(&stage).1 <= size, "{}", stage.story());
        assert!(media(&stage).0 <= 14, "{}", stage.story());
        assert_eq!(
            stage.statuses(),
            [Status::Buffering, Status::Playing, Status::Ended]
        );
        drop(stage);
        count.assert_gone();
    }
}

#[test]
fn a_tape_takes_no_more_memory_than_there_is() {
    // About 8 Mbit/s.
    let film = [pictures(90, true, |_| 40_000), sound(90, 2, "eng", 300)];
    let mut stage = good(tape(&film, GOOD));
    stage.speed = 1e8;
    stage.send(limit(12 * MIB));
    start(&mut stage);
    let mut kept = 0;
    for _ in 0..40 {
        stage.run(1.);
        kept = kept.max(stage.feed.kept());
    }
    let first = stage.most;
    assert!(first < 16 * MIB && kept < 12 * MIB, "{first} {kept}");
    assert!(stage.ahead(Lane::Picture) >= ms(5_000), "{}", stage.story());
    // Other players went away.
    stage.send(limit(64 * MIB));
    stage.run(10.);
    assert!(
        stage.ahead(Lane::Picture) >= ms(18_000),
        "{}",
        stage.story()
    );
    play_to_the_end(&mut stage);
    assert_eq!(stage.stalls, 1, "{}", stage.story());
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 2160);
}

#[test]
fn a_tape_begins_as_soon_as_the_network_can_keep_up() {
    // About 1.5 Mbit/s, on networks that are ten times and a quarter faster than that.
    let film = [pictures(60, true, |_| 8_000), sound(60, 2, "eng", 200)];
    let bytes = tape(&film, GOOD);
    let pace = bytes.len() as f64 / 60.;
    let waits = [10., 1.25].map(|times| {
        let mut stage = good(bytes.clone());
        stage.speed = pace * times;
        start(&mut stage);
        let since = stage.now;
        stage.until("playback", playing);
        let wait = (stage.now - since).as_secs_f64();
        play_to_the_end(&mut stage);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
        wait
    });
    // Media for 2.5 seconds takes a quarter of a second and two seconds.
    assert!(waits[0] < 0.4 && waits[1] > 2., "{waits:?}");
}

#[test]
fn a_seek_goes_to_its_place_and_what_is_here_takes_no_request() {
    let film = film(120);
    for kind in [
        GOOD,
        Tape {
            decode: false,
            ..GOOD
        },
    ] {
        let mut stage = good(tape(&film, kind));
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(3.);
        // Far away.
        let before = stage.requests.len();
        stage.seek(time(80 * SCALE + 12_345));
        let since = stage.now;
        stage.until("playback", playing);
        assert!(
            stage.now - since < Duration::from_millis(500),
            "{}",
            stage.story()
        );
        assert!(stage.requests.len() <= before + 4, "{}", stage.story());
        stage.run(8.);
        // A little back, and forward again.
        for to in [ms(82_000), ms(95_000), ms(80_500)] {
            let before = stage.received;
            stage.seek(to);
            stage.until("playback", playing);
            assert_eq!(stage.received, before, "{}", stage.story());
            stage.run(0.5);
        }
        stage.run(25.);
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Picture, &film[0]) > 900);
        assert!(check(&stage, Lane::Sound, &film[1]) > 1800);
    }
}

#[test]
fn a_seek_in_a_tape_shows_the_picture_at_that_moment() {
    let film = film(20);
    for kind in tapes() {
        let bytes = tape(&film, kind);
        for ticks in [
            0,
            1,
            FRAME,
            47 * FRAME,
            48 * FRAME,
            250 * FRAME,
            479 * FRAME,
        ] {
            let mut stage = good(bytes.clone());
            stage.send(Input::Seek {
                to: time(ticks),
                held: &[],
            });
            stage.send(Input::Tick);
            stage.until("a picture", |stage| stage.first.is_some());
            stage.run(1.);
            assert_eq!(stage.position, time(ticks), "{kind:?}");
            assert_eq!(stage.status(), Some(Status::Paused), "{}", stage.story());
            stage.send(Input::Play);
            stage.run(0.03);
            let picture = stage.stretches(Lane::Picture)[0].seen[0].1;
            assert_eq!(picture, time(ticks / FRAME * FRAME), "{kind:?} {ticks}");
        }
    }
}

#[test]
fn a_tape_that_is_over_shows_its_last_picture_and_plays_again() {
    let film = film(6);
    for kind in tapes() {
        let mut stage = good(tape(&film, kind));
        stage.send(Input::Tick);
        stage.run(1.);
        stage.seek(ms(6_000));
        stage.run(0.5);
        let last = film[0].shots.iter().map(|shot| shot.at).max().unwrap();
        assert_eq!(stage.next_picture(), Some(time(last)), "{kind:?}");
        stage.send(Input::Play);
        stage.run(1.);
        assert_eq!(stage.status(), Some(Status::Ended), "{}", stage.story());
        let before = stage.received;
        stage.send(Input::Play);
        play_to_the_end(&mut stage);
        assert_eq!(stage.received, before, "{}", stage.story());
        assert!(check(&stage, Lane::Picture, &film[0]) >= 144);
    }
}

#[test]
fn another_language_of_a_tape_is_here_at_once() {
    let mut film = film(60).to_vec();
    film.push(sound(60, 3, "fra", 300));
    let mut stage = good(tape(&film, GOOD));
    start(&mut stage);
    stage.until("playback", playing);
    stage.run(20.);
    let (lane, since) = (Lane::Sound, stage.now);
    stage.send(Input::Select {
        lane,
        choice: Some(1),
    });
    stage.until("playback", playing);
    assert!(stage.now - since <= Duration::from_millis(20));
    let chosen = News::Chosen { lane, choice: 1 };
    assert!(stage.news.iter().any(|(_, news)| *news == chosen));
    play_to_the_end(&mut stage);
    assert_eq!(stage.twice(), 0, "{}", stage.story());
    let sounds = stage.stretches(lane);
    let marks = |stretch: &Stretch| {
        let bytes = stretch.seen.iter().map(|seen| seen.2.bytes().unwrap()[0]);
        let mut marks: Vec<_> = bytes.collect();
        marks.dedup();
        marks
    };
    let marks: Vec<_> = sounds.iter().map(marks).filter(|m| !m.is_empty()).collect();
    assert_eq!(marks, [[2], [3]]);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 1440);
    // The language that the viewer understands comes first.
    let mut stage = good(tape(&film, GOOD));
    stage.send(Input::Prefer(xvp_core::engine::Preferences {
        language: "fr".to_owned(),
        ..Default::default()
    }));
    start(&mut stage);
    stage.until("playback", playing);
    assert!(stage.news.iter().any(|(_, news)| *news == chosen));
}

#[test]
fn other_pictures_of_a_tape_are_read_from_the_position_on() {
    let small = |n| if n % 24 == 0 { 20_000 } else { 3_000 };
    let mut film = film(40).to_vec();
    film.push(pictures(40, false, small));
    let mut stage = good(tape(&film, GOOD));
    start(&mut stage);
    stage.until("playback", playing);
    stage.run(10.);
    let lane = Lane::Picture;
    stage.send(Input::Select {
        lane,
        choice: Some(1),
    });
    stage.until("playback", playing);
    play_to_the_end(&mut stage);
    let last = stage.stretches(lane).last().unwrap();
    let is_small = |seen: &(u32, Time, _)| {
        let seen: &(u32, Time, crate::playback::Piece) = seen;
        matches!(seen.2.size, 3_000 | 20_000)
    };
    assert!(last.seen.iter().all(is_small), "{}", stage.story());
    assert!(last.seen.len() > 24 * 28);
    // The sound may lack what began before the picture that decoding begins with.
    let sounds = stage.stretches(Lane::Sound).last().unwrap();
    assert!(sounds.seen[0].1 - sounds.from < ms(25), "{}", stage.story());
}

#[test]
fn subtitles_of_a_tape_are_there_before_they_are_shown() {
    let mut film = film(60).to_vec();
    let lines = [(1_000, 4_000, "One"), (30_000, 33_000, "Two")];
    film.push(texts(&lines, "eng"));
    film.push(texts(&[(2_000, 5_000, "Un")], "fra"));
    for delay in [0, 1_500, -1_500] {
        let mut stage = good(tape(&film, GOOD));
        stage.send(Input::Subtitle {
            choice: Some(0),
            delay: ms(delay),
        });
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(0.8);
        assert_eq!(texts_at(&stage, 2.), ["One"], "{delay}");
        stage.run(25.);
        assert_eq!(texts_at(&stage, 31.), ["Two"], "{delay}");
        // Others need no request.
        let before = stage.requests.len();
        stage.seek(ms(3_000));
        stage.send(Input::Subtitle {
            choice: Some(1),
            delay: ms(delay),
        });
        assert_eq!(texts_at(&stage, 3.), ["Un"], "{delay}");
        assert_eq!(stage.requests.len(), before);
        // A jump right behind a subtitle that is shown later.
        stage.seek(ms(34_000));
        stage.send(Input::Subtitle {
            choice: Some(0),
            delay: ms(delay),
        });
        stage.until("playback", playing);
        if delay > 0 {
            assert_eq!(texts_at(&stage, 32.5), ["Two"], "{delay}");
        }
    }
}

#[test]
fn signs_of_a_tape_are_there_when_they_are_due() {
    let all = [
        (1_000, 2_500, 100),
        (4_000, 9_000, 200),
        (30_000, 31_000, 300),
        (31_000, 36_000, 400),
        (75_000, 83_000, 500),
    ];
    let mut film = film(100).to_vec();
    film.push(texts(&[(2_000, 5_000, "Hello")], "eng"));
    film.push(Strip {
        language: "zxx",
        ..signs(&all, 40)
    });
    let mut stage = good(tape(&film, GOOD));
    start(&mut stage);
    stage.until("playback", playing);
    // They are read along, and wait for somebody who wants to see them.
    let choose = |stage: &mut Stage<Guest>, choice| {
        stage.send(Input::Subtitle {
            choice: Some(choice),
            delay: Time::ZERO,
        });
    };
    choose(&mut stage, 1);
    stage.run(2.);
    let at = |stage: &Stage<Guest>, at| widths(stage, at).unwrap();
    assert_eq!(at(&stage, 0.9), [0; 0]);
    assert_eq!(at(&stage, 1.1), [100], "{}", stage.story());
    assert_eq!(at(&stage, 2.6), [0; 0]);
    assert_eq!(at(&stage, 8.9), [200]);
    choose(&mut stage, 0);
    assert_eq!(texts_at(&stage, 3.), ["Hello"]);
    choose(&mut stage, 1);
    assert_eq!(at(&stage, 5.), [200]);
    stage.run(20.);
    assert_eq!([at(&stage, 30.9), at(&stage, 31.1)], [[300], [400]]);
    // Somewhere else, and back to a place that has to be read again.
    for (to, sign, width) in [(74_000, 76., 500), (3_000, 5., 200)] {
        stage.seek(ms(to));
        stage.until("playback", playing);
        stage.run(3.);
        assert_eq!(at(&stage, sign), [width], "{to} {}", stage.story());
    }
}

#[test]
fn a_sign_of_a_tape_that_nothing_ends_stays_there() {
    let mut film = film(60).to_vec();
    let mut only = signs(&[(10_000, 11_000, 100)], 40);
    only.shots.truncate(1);
    film.push(Strip {
        language: "zxx",
        ..only
    });
    let mut stage = good(tape(&film, GOOD));
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    start(&mut stage);
    stage.until("playback", playing);
    while stage.position < ms(55_000) {
        stage.run(1.);
        let now = stage.position.as_seconds();
        let expected = if now < 10. { vec![] } else { vec![100] };
        assert_eq!(widths(&stage, now), Some(expected), "{now}");
    }
    assert!(stage.cues.len() < 60, "{}", stage.cues.len());
}

#[test]
fn a_tape_tells_what_it_is() {
    let mut film = film(20).to_vec();
    film.push(sound(20, 3, "fra", 300));
    film.push(texts(&[(1_000, 4_000, "One")], "eng"));
    let mut stage = good(tape(&film, GOOD));
    // This device has no decoder for the pictures of number two.
    start(&mut stage);
    stage.until("playback", playing);
    let news: Vec<_> = stage.news.iter().map(|(_, news)| news).collect();
    let offer = news.iter().find_map(|news| match news {
        News::Offer(offer) => Some(offer),
        _ => None,
    });
    let offer = offer.unwrap();
    assert_eq!((offer.pictures.len(), offer.sounds.len()), (1, 2));
    assert_eq!(offer.sounds[1].language, "fra");
    assert_eq!(offer.subtitles[0].language, "eng");
    assert_eq!(offer.missing.len(), 0);
    let about = news.iter().find_map(|news| match news {
        News::About { tags, chapters } => Some((tags, chapters)),
        _ => None,
    });
    let (tags, chapters) = about.unwrap();
    assert_eq!(tags[0], ("title", "A tape".to_owned()));
    assert_eq!(chapters[0].title, "One");
    assert!(news.iter().any(|news| matches!(news, News::Cover(_))));
    let end = ms(20_000);
    let is_end =
        |news: &&News| matches!(news, News::Timeline { end: at, .. } if at.is_near(end, ms(50)));
    assert!(news.iter().any(is_end));
}

#[test]
fn a_damaged_time_does_not_take_the_reader_along() {
    let whole = film(30);
    for lane in Lane::ALL {
        let mut film = whole.clone();
        // It seems to come long after the end.
        film[lane as usize].shots[100].at += 1_300 * SCALE;
        let mut stage = good(tape(&film, GOOD));
        start(&mut stage);
        for _ in 0..40 {
            stage.run(1.);
        }
        assert_eq!(stage.status(), Some(Status::Ended), "{}", stage.story());
        assert!(stage.position < ms(31_000), "{}", stage.story());
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

#[test]
fn a_server_without_ranges_does_not_have_to_send_everything_first() {
    let film = film(60);
    let bytes = tape(&film, GOOD);
    let server = Server {
        whole: true,
        ..Server::new(bytes.clone())
    };
    let count = Count::default();
    let reader = guest(Faults::default(), &count);
    let mut stage = Stage::new(reader, move |fetch: &Fetch, _| server.answer(fetch));
    start(&mut stage);
    stage.until("playback", playing);
    // The index at the end would come last.
    let half = bytes.len() as u64 / 2;
    assert!(stage.received < half, "{}", stage.story());
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 1440);
    assert_eq!(stage.requests.len(), 1, "{}", stage.story());
}

#[test]
fn a_tape_without_a_length_gets_one_from_what_was_read() {
    let film = film(120);
    let mut stage = good(tape(
        &film,
        Tape {
            length: false,
            ..GOOD
        },
    ));
    start(&mut stage);
    stage.run(5.);
    let end = |stage: &Stage<Guest>| {
        let news = stage.news.iter().rev();
        news.map(|(_, news)| news)
            .find_map(|news| match news {
                News::Timeline { end, .. } => Some(*end),
                _ => None,
            })
            .unwrap()
    };
    assert!(
        end(&stage).is_near(ms(120_000), ms(8_000)),
        "{:?}",
        end(&stage)
    );
    stage.seek(ms(100_000));
    stage.until("playback", playing);
    play_to_the_end(&mut stage);
    assert_eq!(end(&stage), ms(120_000).max(end(&stage)));
    assert!(
        end(&stage).is_near(ms(120_000), ms(50)),
        "{:?}",
        end(&stage)
    );
}

#[test]
fn a_tape_without_a_length_can_be_searched_before_anybody_knows_it() {
    let film = film(120);
    let kind = Tape {
        length: false,
        ..GOOD
    };
    let bytes = tape(&film, kind);
    // Everything that comes counts from there, also before the first of it.
    let mut stage = good(bytes.clone());
    start(&mut stage);
    stage.until("playback", playing);
    stage.seek(ms(100_000));
    stage.send(Input::Select {
        lane: Lane::Sound,
        choice: None,
    });
    stage.send(Input::Rate(2.));
    assert_eq!(stage.position, ms(100_000));
    stage.until("playback", playing);
    assert!(stage.position.is_near(ms(100_000), ms(50)));
    // Far behind the end, there is nothing but the end.
    let mut stage = good(bytes);
    start(&mut stage);
    stage.until("playback", playing);
    stage.seek(ms(1_000_000));
    stage.run(3.);
    assert_eq!(stage.status(), Some(Status::Ended), "{}", stage.story());
    assert!(
        stage.position.is_near(ms(120_000), ms(50)),
        "{}",
        stage.story()
    );
    stage.send(Input::Play);
    stage.until("playback", playing);
    assert!(stage.position < ms(1_000));
}

#[test]
fn a_picture_for_the_timeline_comes_from_what_is_here() {
    let film = film(60);
    let mut stage = good(tape(&film, GOOD));
    start(&mut stage);
    stage.until("playback", playing);
    stage.run(5.);
    let before = stage.requests.len();
    stage.send(Input::Preview(Some(ms(3_510))));
    let packets = preview(&stage).unwrap();
    let last = packets.last().unwrap();
    assert_eq!(last.present, time(3_510 * 48 / FRAME * FRAME));
    assert!(packets[0].key && packets[0].fresh);
    // Another place would take the reader away from what plays.
    stage.send(Input::Preview(Some(ms(55_000))));
    let nothing = News::Preview(None);
    assert!(stage.news.iter().any(|(_, news)| *news == nothing));
    assert_eq!(stage.requests.len(), before);
}

#[test]
fn a_restless_viewer_always_gets_a_whole_tape() {
    let film = rich_film();
    // The last ones went wrong once.
    for seed in (0..24).chain([457, 542, 758]) {
        println!("seed {seed}");
        let kind = tapes()[seed as usize % 5];
        let count = Count::default();
        let guest = guest(Faults::default(), &count);
        wander(seed, guest, tape(&film, kind), &film);
        count.assert_gone();
    }
}

#[test]
fn a_reader_that_understands_nothing_gives_the_file_back() {
    let bytes = tape(&film(5), GOOD);
    let broken = Faults {
        opens_broken: true,
        ..Faults::default()
    };
    let refuses = Faults {
        refuses: true,
        ..Faults::default()
    };
    for (bytes, faults) in [
        (vec![7; 300_000], Faults::default()),
        (vec![7; 300], Faults::default()),
        (bytes.clone(), refuses),
        (bytes[..12].to_vec(), Faults::default()),
        (bytes, broken),
    ] {
        let count = Count::default();
        let mut stage = stage(bytes, faults, &count);
        start(&mut stage);
        stage.run(2.);
        assert!(stage.passed, "{}", stage.story());
        assert!(!declined(&stage));
        count.assert_gone();
    }
}

#[test]
fn a_device_without_a_decoder_for_the_pictures_declines_a_tape() {
    let film = film(5);
    let play = |decodes, strips: &[Strip]| {
        let mut stage = good(tape(strips, GOOD));
        stage.decodes = decodes;
        start(&mut stage);
        stage.run(1.);
        stage
    };
    let lacks = "a codec that this device lacks";
    let blind = play(|mime| mime.starts_with("audio"), &film);
    let answer = News::Declined(lacks);
    assert!(blind.news.iter().any(|(_, news)| *news == answer));
    // A silent film is better than none.
    let mut deaf = play(|mime| mime.starts_with("video"), &film);
    play_to_the_end(&mut deaf);
    assert_eq!(check(&deaf, Lane::Picture, &film[0]), 120);
    let mut alone = play(|_| true, &film[1..]);
    play_to_the_end(&mut alone);
    assert_eq!(check(&alone, Lane::Sound, &film[1]), film[1].shots.len());
}

#[test]
fn a_server_that_fails_at_any_moment_does_no_harm_to_a_tape() {
    let film = film(30);
    let bytes = tape(&film, GOOD);
    for seed in 1..=12 {
        println!("seed {seed}");
        let mut dice = Dice(seed * 77_777);
        let server = Server {
            whole: seed % 4 == 0,
            shy: seed % 4 == 1,
            ..Server::new(bytes.clone())
        };
        let count = Count::default();
        let guest = guest(Faults::default(), &count);
        // One that sends everything at once has to come to its end once.
        let sends_all = server.whole || server.shy;
        let mut stage = Stage::new(guest, move |fetch: &Fetch, _| match dice.roll(4) {
            0 => Reply::status(503),
            1 if !sends_all => Reply {
                breaks: Some(dice.roll(200_000) as usize),
                ..server.answer(fetch)
            },
            _ => server.answer(fetch),
        });
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 720);
        assert_eq!(check(&stage, Lane::Sound, &film[1]), film[1].shots.len());
        drop(stage);
        count.assert_gone();
    }
}

#[test]
fn what_is_here_of_a_tape_plays_before_a_lost_connection_counts() {
    let film = film(100);
    let bytes = tape(&film, GOOD);
    let server = Server::new(bytes);
    let count = Count::default();
    let guest = guest(Faults::default(), &count);
    let mut stage = Stage::new(guest, move |fetch: &Fetch, now| {
        if now > Duration::from_secs(1002) {
            return Reply::status(404);
        }
        server.answer(fetch)
    });
    start(&mut stage);
    let end = stage.now + Duration::from_secs(120);
    while !stage.is_over() && stage.now < end {
        stage.step();
    }
    assert_eq!(stage.failure, Some(Error::Http(404)), "{}", stage.story());
    assert!(stage.position > ms(20_000), "{}", stage.story());
    count.assert_gone();
}

#[test]
fn everything_that_arrived_of_a_tape_plays_before_a_silent_server_counts() {
    let film = film(60);
    let mut stage = good(tape(&film, GOOD));
    stage.speed = 1e6;
    start(&mut stage);
    stage.until("a lot", |stage| stage.received > 4_300_000);
    stage.speed = 0.;
    stage.until("nothing left", |stage| {
        stage.status() == Some(Status::Buffering) && stage.position > Time::ZERO
    });
    // A second has about a quarter of a megabyte.
    assert!(stage.position > ms(16_400), "{}", stage.story());
}

#[test]
fn a_tape_from_a_server_that_cannot_seek_comes_once() {
    let film = film(40);
    let bytes = tape(&film, GOOD);
    for (known, index) in [(true, true), (false, true), (false, false)] {
        let count = Count::default();
        let server = Server {
            whole: true,
            shy: !known,
            ..Server::new(if index {
                bytes.clone()
            } else {
                tape(
                    &film,
                    Tape {
                        index: false,
                        ..GOOD
                    },
                )
            })
        };
        let guest = guest(Faults::default(), &count);
        let mut stage = Stage::new(guest, move |fetch: &Fetch, _| server.answer(fetch));
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(2.);
        stage.seek(ms(20_000));
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Picture, &film[0]) > 24 * 21);
        assert_eq!(stage.requests.len(), 1, "{}", stage.story());
        drop(stage);
        count.assert_gone();
    }
}

#[test]
fn a_tape_that_ends_early_plays_as_far_as_it_goes() {
    let film = film(10);
    let bytes = tape(
        &film,
        Tape {
            index: false,
            ..GOOD
        },
    );
    let mut dice = Dice(0xc07);
    for _ in 0..12 {
        let size = 60_000 + dice.roll(bytes.len() as u64 - 60_000) as usize;
        let mut stage = good(bytes[..size].to_vec());
        start(&mut stage);
        play_to_the_end(&mut stage);
        let last = stage.stretches(Lane::Picture).last().unwrap();
        assert!(!last.seen.is_empty(), "{size}");
        assert!(stage.position <= ms(10_100));
    }
    // The server says that there is more.
    let server = Server {
        claims: Some(bytes.len() as u64),
        ..Server::new(bytes[..1_000_000].to_vec())
    };
    let count = Count::default();
    let guest = guest(Faults::default(), &count);
    let mut stage = Stage::new(guest, move |fetch: &Fetch, _| server.answer(fetch));
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert!(stage.position < ms(9_000), "{}", stage.story());
}

#[test]
fn damage_in_a_tape_costs_no_more_than_what_is_damaged() {
    let film = film(20);
    let bytes = tape(&film, GOOD);
    let faults = |damage, lost| Faults {
        damage,
        lost,
        ..Faults::default()
    };
    let mut stage = stage(bytes.clone(), faults(Some(40), None), &Count::default());
    // Some of it is missing.
    stage.sound = false;
    start(&mut stage);
    play_to_the_end(&mut stage);
    let seen = |stage: &Stage<Guest>, lane| -> usize {
        let stretches = stage.stretches(lane).iter();
        stretches.map(|stretch| stretch.seen.len()).sum()
    };
    assert!(seen(&stage, Lane::Picture) > 440, "{}", stage.story());
    assert!(seen(&stage, Lane::Sound) > 850, "{}", stage.story());
    // Nothing but damage from here on, and the reader never says that this is the end.
    let mut stage = self::stage(bytes, faults(None, Some(600)), &Count::default());
    stage.sound = false;
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert!(stage.position > ms(7_000) && stage.position < ms(11_000));
}

#[test]
fn a_reader_that_breaks_down_ends_the_film_where_it_was() {
    let film = film(60);
    let faults = Faults {
        breaks: Some(900),
        leaves_broken: true,
        ..Faults::default()
    };
    let count = Count::default();
    let mut stage = stage(tape(&film, GOOD), faults, &count);
    start(&mut stage);
    let end = stage.now + Duration::from_secs(60);
    while !stage.is_over() && stage.now < end {
        stage.step();
    }
    assert!(matches!(stage.failure, Some(Error::Media(_))));
    assert!(stage.position > ms(12_000), "{}", stage.story());
    count.assert_gone();
}

#[test]
fn a_reader_that_hangs_is_given_up_and_leaves_when_it_can() {
    let film = film(60);
    let gate = Gate::default();
    let faults = Faults {
        hangs: Some((900, gate.clone())),
        ..Faults::default()
    };
    let count = Count::default();
    let mut stage = stage(tape(&film, GOOD), faults, &count);
    start(&mut stage);
    stage.until("playback", playing);
    // Whoever goes somewhere else meanwhile does not wait for the reader.
    stage.run(5.);
    stage.seek(ms(2_000));
    stage.until("playback", playing);
    let end = stage.now + Duration::from_secs(60);
    while !stage.is_over() && stage.now < end {
        stage.step();
    }
    assert_eq!(stage.failure, Some(Error::Timeout), "{}", stage.story());
    assert!(stage.position > ms(12_000), "{}", stage.story());
    assert!(
        stage.now < end - Duration::from_secs(25),
        "{}",
        stage.story()
    );
    drop(stage);
    assert_eq!(count.living(), 1);
    gate.open();
    count.assert_gone();
}

#[test]
fn a_reader_that_lies_about_times_does_no_harm() {
    let film = small_film();
    let mut dice = Dice(0x11e5);
    for seed in 1..60 {
        println!("seed {seed}");
        let faults = Faults {
            lies: Some(seed * 7_919),
            damage: (seed % 3 == 0).then_some(7),
            ..Faults::default()
        };
        let kind = tapes()[seed as usize % 5];
        let count = Count::default();
        try_out(stage(tape(&film, kind), faults, &count), &mut dice);
        count.assert_gone();
    }
}

#[test]
fn a_tape_on_which_a_new_clock_begins_plays_on() {
    let film = film(20);
    for by in [-9 * SECOND, -200 * SECOND, 7_000 * SECOND] {
        let faults = Faults {
            restarts: Some((700, by)),
            ..Faults::default()
        };
        let mut stage = stage(tape(&film, GOOD), faults, &Count::default());
        start(&mut stage);
        stage.sound = false;
        play_to_the_end(&mut stage);
        assert!(stage.position < ms(21_000), "{by}: {}", stage.story());
        if by < -10 * SECOND {
            assert!(stage.position > ms(19_000), "{by}: {}", stage.story());
        }
    }
}

#[test]
fn a_damaged_tape_does_no_harm() {
    let film = small_film();
    let mut dice = Dice(0x5eed);
    for round in 0..100 {
        let mut bytes = tape(&film, tapes()[round % 5]);
        let size = bytes.len() as u64;
        let places = if round % 2 == 0 { 400 } else { size };
        for _ in 0..=dice.roll(4) {
            let at = dice.roll(places) as usize;
            bytes[at] = [0, 0xff, 0x7f, 1, dice.roll(256) as u8][dice.roll(5) as usize];
        }
        let count = Count::default();
        let mut stage = stage(bytes, Faults::default(), &count);
        stage.send(Input::Tick);
        stage.run(0.5);
        if stage.passed {
            count.assert_gone();
            continue;
        }
        drop(stage);
        let bytes = tape(&film, tapes()[round % 5]);
        try_out(self::stage(bytes, Faults::default(), &count), &mut dice);
        count.assert_gone();
    }
}

#[test]
fn a_large_tape_keeps_no_more_than_it_needs() {
    // 40 Mbit/s for two minutes.
    let size = |n| if n % 24 == 0 { 900_000 } else { 180_000 };
    let film = [pictures(120, true, size), sound(120, 2, "eng", 300)];
    let bytes = tape(&film, GOOD);
    let whole = bytes.len() as u64;
    let mut stage = good(bytes);
    stage.speed = 20_000_000.;
    start(&mut stage);
    stage.until("playback", playing);
    let mut most = 0;
    while stage.status() != Some(Status::Ended) {
        stage.run(1.);
        most = most.max(stage.feed.kept());
    }
    assert!(whole > 550 << 20, "{whole}");
    // What plays, what a viewer can go back to and what comes next.
    assert!(stage.most < 220 << 20, "{}", stage.most >> 20);
    assert!(most < 24 << 20, "{}", most >> 20);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 2880);
    assert_eq!(stage.stalls, 1);
}
