//! One file with everything in it.

use super::{
    START, assert_plain,
    clip::{self, Shape},
    open,
    service::Service,
    source,
    trouble::torment,
    world::{Reply, World, ms, wait},
};
use crate::playback::{
    Event, Fetch, Lane, News, Preview, Reason, Source, Status,
    testing::ogg::{self, OPUS},
};
use std::{ops::RangeInclusive, rc::Rc, time::Duration};
use xvp_core::{engine::Preferences, time::Time};

const SHAPE: Shape = Shape {
    pictures: Some(4_000),
    sound: true,
    captions: false,
    mark: 0,
};

/// A server with one file, which can fail before it answers.
fn serve(
    file: Vec<u8>,
    source: Source,
    mut other: impl FnMut(&Fetch, Duration) -> Option<Reply> + 'static,
) -> World {
    World::new(source, Preferences::default(), move |fetch, now| {
        other(fetch, now).unwrap_or_else(|| part(&file, fetch))
    })
}

/// The answer of a server that knows ranges.
pub fn part(file: &[u8], fetch: &Fetch) -> Reply {
    let Some((first, last)) = fetch.range else {
        return Reply::ok(file.to_vec());
    };
    if first >= file.len() as u64 {
        return Reply::status(416);
    }
    let last = (last as usize).min(file.len() - 1);
    Reply {
        status: 206,
        total: Some(file.len() as u64),
        ..Reply::ok(file[first as usize..=last].to_vec())
    }
}

fn film() -> Source {
    Source {
        address: "https://a.test/film.mp4".to_owned(),
        ..source()
    }
}

/// Every picture was on the screen at its time.
fn assert_true(world: &World) {
    assert!(!world.seen.is_empty());
    for (position, label) in &world.seen {
        assert!(
            label.at.is_near(*position, ms(60)),
            "{label:?} {position:?}"
        );
    }
}

#[test]
fn a_file_plays_to_its_end() {
    for (front, sound) in [(true, true), (false, true), (true, false)] {
        let file = clip::film(Shape { sound, ..SHAPE }, 30_000, front);
        let size = file.len() as u64;
        let mut world = serve(file, film(), |_, _| None);
        world.needs = [true, sound];
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert_true(&world);
        assert!(world.position().is_near(ms(30_000), ms(50)));
        assert_plain(&world);
        assert_eq!(world.sets, [Time::ZERO]);
        assert_eq!(world.screens[0].taken, 750);
        // Nothing was loaded twice, except for a little around the index.
        assert!(world.player.health().received < size + size / 10);
    }
}

#[test]
fn whoever_goes_back_from_the_end_goes_on_watching() {
    let file = clip::film(SHAPE, 6_000, true);
    let back = ms(1_000);
    let world = || {
        let mut world = serve(file.clone(), film(), |_, _| None);
        world.send(Event::Play);
        world
    };
    // Also in the very moment in which it ends.
    for moment in 0..60 {
        let mut world = world();
        world.until("the last moments", |world| world.position() > ms(5_850));
        world.run(f64::from(moment) * 0.005);
        world.send(Event::Seek(back));
        world.run(1.0);
        assert!(world.is_playing(), "{moment}: {}", world.story());
        assert!(world.position().is_near(ms(2_000), ms(100)));
        // Nobody sees a button that changes in between.
        assert!(!world.statuses().contains(&Status::Paused), "{moment}");
    }
    // Nobody leaves the end by a seek to it.
    let at_the_end = || {
        let mut world = world();
        world.until("the end", |world| world.status() == Status::Ended);
        world.send(Event::Seek(ms(9_000)));
        world.run(1.0);
        assert_eq!(world.status(), Status::Ended);
        world
    };
    let mut watcher = at_the_end();
    watcher.send(Event::Seek(back));
    watcher.run(1.0);
    assert!(watcher.is_playing(), "{}", watcher.story());
    // Whoever steps back wants one picture.
    let mut world = at_the_end();
    assert!(world.go(false).is_some());
    world.run(1.0);
    assert_eq!(world.status(), Status::Paused);
    // Who pauses there stays paused.
    let mut world = at_the_end();
    world.send(Event::Pause);
    world.send(Event::Seek(back));
    world.run(1.0);
    assert_eq!(world.status(), Status::Paused);
    assert!(world.position().is_near(back, ms(50)));
}

#[test]
fn a_player_that_is_alone_plays_flv_from_its_start_to_its_end() {
    let file = clip::flv(SHAPE, 60_000);
    let size = file.len() as u64;
    // Somebody else has a player for it.
    let mut world = serve(file.clone(), film(), |_, _| None);
    world.send(Event::Play);
    world.run(1.0);
    let last = world.news.last().map(|(_, news)| news);
    assert!(matches!(last, Some(News::Declined(_))), "{}", world.story());
    // Nobody else has. The server is gone for a while, so the source is opened again.
    let away = START + wait(4_000)..START + wait(40_000);
    let mut world = serve(file, film(), move |_, now| {
        away.contains(&now).then(Reply::default)
    });
    world.player.alone();
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(20.0);
    assert!(world.position().is_near(ms(20_000), ms(400)));
    world.assert_smooth();
    let again = |status: &Status| matches!(status, Status::Reconnecting { .. });
    world.until("a loss", |world| world.statuses().iter().any(again));
    world.until("playback", World::is_playing);
    assert!(world.position() > ms(25_000));
    world.send(Event::Seek(ms(3_100)));
    world.send(Event::Seek(ms(45_100)));
    world.until("playback", |world| {
        world.is_playing() && world.sets.last().unwrap().is_near(ms(45_100), ms(100))
    });
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(world.gaps, [Duration::ZERO; 2], "{}", world.story());
    assert_true(&world);
    assert!(world.position().is_near(ms(60_000), ms(50)));
    assert!(
        world.player.health().received < 2 * size,
        "{}",
        world.story()
    );
}

#[test]
fn an_output_knows_when_nothing_follows() {
    let mut world = serve(clip::film(SHAPE, 30_000, true), film(), |_, _| None);
    world.send(Event::Play);
    let through =
        |world: &World| [Lane::Picture, Lane::Sound].map(|it| world.player.is_through(it));
    world.until("the first picture", |world| world.picture().is_some());
    assert_eq!(through(&world), [false; 2]);
    world.until("the last picture", |world| world.screens[0].taken == 750);
    assert!(through(&world)[0]);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(through(&world), [true; 2]);
    world.send(Event::Seek(ms(1_000)));
    assert_eq!(through(&world), [false; 2]);
}

/// A film of one picture that is over in a moment.
fn moment() -> Vec<u8> {
    let shape = Shape {
        sound: false,
        ..SHAPE
    };
    let mut file = clip::film(shape, 40, true);
    let table = file.windows(4).position(|name| name == b"stts").unwrap();
    // The name, the version, the count of rows and the count of pictures come first.
    file[table + 16..table + 20].copy_from_slice(&360_u32.to_be_bytes());
    file
}

#[test]
fn a_moment_of_a_film_has_an_end() {
    let mut world = serve(moment(), film(), |_, _| None);
    world.needs = [true, false];
    world.run(1.0);
    assert_eq!(world.statuses(), [Status::Paused]);
    for _ in 0..2 {
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        // Once more from the beginning.
        world.send(Event::Seek(Time::ZERO));
        world.until("the beginning", |world| world.status() != Status::Ended);
    }
}

#[test]
fn a_file_can_be_searched() {
    let file = clip::film(SHAPE, 60_000, true);
    let mut world = serve(file, film(), |_, _| None);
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
    assert_true(&world);
    // The clock was set once for each of them, and once at the beginning.
    assert_eq!(world.sets.len(), 6);
    assert_eq!(world.player.health().stalls, 0);
}

#[test]
fn a_seek_does_not_count_on_what_goes_in_the_same_moment() {
    let file = clip::film(SHAPE, 120_000, true);
    let service = Service {
        count: 60,
        ..Service::default()
    };
    for mut world in [serve(file, film(), |_, _| None), open(&service)] {
        world.send(Event::Play);
        // The first ten seconds go as soon as the source hears of this position, which is
        // with the seek.
        world.until("the moment", |world| world.position() > ms(35_000));
        world.send(Event::Seek(ms(5_000)));
        world.until("playback", World::is_playing);
        world.run(1.0);
        assert_eq!(world.sets, [Time::ZERO, ms(5_000)], "{}", world.story());
        assert!(world.position().is_near(ms(6_000), ms(100)));
        world.assert_smooth();
    }
}

#[test]
fn frames_of_sound_play_for_a_player_that_asks_for_them() {
    // A minute of MP3 with 320 kbit/s.
    let frame = |number: u32| [&b"\xff\xfb\xe4\xc0"[..], &number.to_be_bytes(), &[7; 952]].concat();
    let file: Vec<_> = (0..2_500).flat_map(frame).collect();
    for (lost, alone) in [(false, true), (true, true), (true, false)] {
        // Only the first request gets an answer before that.
        let away = START + wait(100)..START + wait(30_000);
        let mut world = serve(file.clone(), film(), move |_, now| {
            (lost && away.contains(&now)).then(Reply::default)
        });
        if alone {
            world.player.alone();
        } else {
            world.player.music();
        }
        world.needs = [false, true];
        world.speed = 100_000.0;
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.send(Event::Seek(ms(40_010)));
        world.until("the end", |world| world.status() == Status::Ended);
        assert!(world.position().is_near(ms(60_000), ms(50)));
        // Whoever opens it again still knows what to try.
        let again = |status: &Status| matches!(status, Status::Reconnecting { .. });
        assert_eq!(
            world.statuses().iter().any(again),
            lost,
            "{}",
            world.story()
        );
        if !lost {
            world.assert_smooth();
        }
    }
    let mut world = serve(file, film(), |_, _| None);
    world.send(Event::Play);
    world.until("an answer", |world| {
        let last = world.news.last().map(|(_, news)| news);
        matches!(last, Some(News::Declined(_)))
    });
}

#[test]
fn a_format_for_others_plays_if_there_is_no_other_player() {
    // A minute of Opus, with the number of each packet.
    let packets = (0..=3_000_u32).map(|number| {
        let number = number.to_be_bytes();
        [&[OPUS], &number[..], &[7; 200]].concat()
    });
    let file = ogg::file(&[ogg::opus(packets, &[])]);
    let music = || Source {
        address: "https://a.test/music.ogg".to_owned(),
        ..source()
    };
    let mut world = serve(file.clone(), music(), |_, _| None);
    world.send(Event::Play);
    world.until("an answer", |world| {
        let last = world.news.last().map(|(_, news)| news);
        matches!(last, Some(News::Declined(_)))
    });
    let mut world = serve(file, music(), |_, _| None);
    world.player.alone();
    world.needs = [false, true];
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(20.);
    for to in [50_000, 20_000] {
        world.send(Event::Seek(ms(to)));
        world.until("playback", |world| {
            world.is_playing() && world.sets.last().unwrap().is_near(ms(to), ms(1))
        });
        world.run(2.);
        let sound = world.screens[1].shows(world.position()).unwrap();
        let number = &sound.data.bytes().unwrap()[1..5];
        // The first packet begins a little in front of the start.
        let expected = (sound.present.as_seconds() + 0.0065) / 0.02;
        assert_eq!(number, (expected.round() as u32).to_be_bytes());
    }
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert!(world.position().is_near(ms(60_013), ms(50)));
}

#[test]
fn a_decoder_begins_anew_with_each_song_of_a_recording() {
    // Songs of 10 s with 80 ms in front that only settle the decoder.
    let songs = [(); 3].map(|()| {
        let mut song = ogg::opus((0..504).map(|_| vec![OPUS; 200]), &[]);
        song.headers[0][10..12].copy_from_slice(&3_840_u16.to_le_bytes());
        song
    });
    let music = Source {
        address: "https://a.test/recording.ogg".to_owned(),
        ..source()
    };
    let mut world = serve(ogg::chain(&songs), music, |_, _| None);
    world.player.alone();
    world.needs = [false, true];
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    let sound = &world.screens[1];
    // The decoder gets every packet, also the ones that nobody hears.
    assert_eq!((sound.taken, sound.flushes), (3 * 504, 0));
    let begins: Vec<_> = [-80, 9_920, 19_920].map(ms).into();
    assert!(sound.begins.len() == 3 && world.position().is_near(ms(30_000), ms(20)));
    let near = |(found, wanted): (&Time, &Time)| found.is_near(*wanted, ms(1));
    assert!(
        sound.begins.iter().zip(&begins).all(near),
        "{:?}",
        sound.begins
    );
}

#[test]
fn a_recording_plays_where_there_is_no_other_player() {
    let times: Vec<_> = (0..=20).map(|second| second * 2_000).collect();
    let file = clip::broadcast(SHAPE, &times).concat();
    let source = || Source {
        address: "https://a.test/recording.ts".to_owned(),
        ..source()
    };
    let mut world = serve(file.clone(), source(), |_, _| None);
    world.send(Event::Play);
    world.until("an answer", |world| {
        let last = world.news.last().map(|(_, news)| news);
        matches!(last, Some(News::Declined(_)))
    });
    let mut world = serve(file, source(), |_, _| None);
    world.player.alone();
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(3.0);
    world.send(Event::Seek(ms(20_520)));
    world.until("playback", |world| {
        world.is_playing() && world.sets.last().unwrap().is_near(ms(20_520), ms(100))
    });
    world.until("the end", |world| world.status() == Status::Ended);
    // By their header, pictures last for a tenth of a second. So the last one does.
    assert!(world.position().is_near(ms(40_060), ms(5)));
    assert_eq!(world.gaps, [Duration::ZERO; 2], "{}", world.story());
    assert_true(&world);
    // The three seconds at the start, and everything behind the place in the middle.
    assert!((75 + 485..=75 + 490).contains(&world.seen.len()));
    assert_eq!(world.player.health().stalls, 0);
}

#[test]
fn a_file_goes_on_after_everything_that_can_happen_to_it() {
    let file = clip::film(SHAPE, 60_000, true);
    let away = START + wait(4_000)..START + wait(40_000);
    let source = Source {
        start: Some(ms(10_000)),
        ..film()
    };
    let mut world = serve(file, source, move |_, now| {
        away.contains(&now).then(Reply::default)
    });
    world.speed = 200_000.0;
    world.send(Event::Rate(2.0));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(ms(10_000), ms(100)));
    world.run(1.0);
    world.lose(Lane::Picture);
    world.lose(Lane::Sound);
    world.until("the end", |world| world.status() == Status::Ended);
    let again = |status: &Status| matches!(status, Status::Reconnecting { .. });
    assert!(world.statuses().iter().any(again), "{}", world.story());
    assert_true(&world);
    assert!(world.position().is_near(ms(60_000), ms(50)));
}

#[test]
fn a_film_that_never_begins_is_given_up() {
    // Every connection breaks at the same place: before the first pictures, or within the
    // header. The second one cannot even be opened, so nobody hopes for long.
    let file = clip::film(SHAPE, 60_000, true);
    for (end, longest) in [(64 * 1024, 70.), (20_000, 8.)] {
        let bytes = file.clone();
        let mut world = serve(file.clone(), film(), move |fetch, _| {
            let first = fetch.range?.0 as usize;
            let breaks = Some(end - end.min(first));
            Some(Reply {
                breaks,
                ..part(&bytes, fetch)
            })
        });
        world.send(Event::Play);
        world.run(longest - 5.);
        assert_ne!(world.status(), Status::Failed);
        world.run(5.);
        assert_eq!(world.status(), Status::Failed, "{}", world.story());
        assert_eq!(world.position(), Time::ZERO);
        let count = world.requests.len();
        assert!(count < 80, "{count}");
        world.run(600.);
        assert_eq!(world.requests.len(), count);
    }
}

#[test]
fn a_pause_for_media_begins_as_early_as_the_outputs_need() {
    let stream = Service {
        count: 30,
        ..Service::default()
    };
    for (reserve, stays) in [(None, 0..100), (Some(400), 350..550)] {
        let file = clip::film(SHAPE, 60_000, true);
        for mut world in [serve(file, film(), |_, _| None), open(&stream)] {
            if let Some(reserve) = reserve {
                world.player.set_reserve(ms(reserve));
            }
            world.speed = 100_000.0;
            world.send(Event::Play);
            world.until("playback", World::is_playing);
            world.speed = 1_000.0;
            world.until("the pause", |world| world.status() == Status::Buffering);
            let left = world.player.health().buffered;
            let is_right = left >= ms(stays.start) && left < ms(stays.end);
            assert!(is_right, "{reserve:?} {left:?}");
        }
    }
}

#[test]
fn a_file_that_an_output_refuses_is_an_error_in_the_end() {
    let file = clip::film(SHAPE, 60_000, true);
    let mut world = serve(file, film(), |_, _| None);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    for _ in 0..20 {
        if world.status() == Status::Failed {
            break;
        }
        world.lose(Lane::Picture);
        world.send(Event::Refused(Lane::Picture));
        world.run(10.0);
    }
    assert_eq!(world.status(), Status::Failed);
    // A bad copy in a cache does not come again.
    let again = &world.requests.last().unwrap().1;
    assert!(again.fresh && again.reason == Reason::Media);
}

#[test]
fn a_film_that_never_showed_a_picture_is_for_another_player() {
    for landed in [false, true] {
        let file = clip::film(SHAPE, 60_000, true);
        let mut world = serve(file, film(), |_, _| None);
        world.player.lands();
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        if landed {
            world.send(Event::Landed);
        }
        world.lose(Lane::Picture);
        world.send(Event::Refused(Lane::Picture));
        let is_declined = |(_, news): &(Duration, News)| matches!(news, News::Declined(_));
        assert_eq!(world.news.iter().any(is_declined), !landed);
        if landed {
            world.until("playback", World::is_playing);
        }
    }
}

/// A film whose last seconds no output takes. It is over without them.
fn broken() -> World {
    let file = clip::film(SHAPE, 30_000, true);
    let mut world = serve(file, film(), |_, _| None);
    world.needs = [false; 2];
    world.send(Event::Seek(ms(29_000)));
    world.send(Event::Play);
    while world.status() != Status::Ended {
        world.until("an answer", |world| {
            world.is_playing() || world.status() == Status::Ended
        });
        world.lose(Lane::Picture);
        world.send(Event::Refused(Lane::Picture));
    }
    assert!(world.position().is_near(ms(30_000), ms(50)));
    world
}

#[test]
fn a_film_with_a_broken_end_can_be_watched_again() {
    let mut world = broken();
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.position() < ms(100));
    // Or from somewhere else.
    let mut world = broken();
    world.send(Event::Seek(ms(10_000)));
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(ms(10_000), ms(100)));
    assert_true(&world);
    let mut world = broken();
    world.send(Event::Pause);
    world.send(Event::Seek(ms(10_000)));
    // It opens again for the picture there, and waits with it for the viewer.
    assert!(matches!(world.status(), Status::Reconnecting { .. }));
    world.until("the picture there", |world| {
        world.status() == Status::Paused
    });
    world.run(5.0);
    assert_eq!(world.status(), Status::Paused);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(ms(10_000), ms(100)));
    assert_true(&world);
}

#[test]
fn whoever_stays_at_the_end_begins_again() {
    let file = clip::film(SHAPE, 10_000, true);
    let service = Service {
        count: 5,
        ..Service::default()
    };
    for mut world in [serve(file, film(), |_, _| None), open(&service)] {
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        let (_, end, ..) = world.timeline().unwrap();
        world.send(Event::Seek(end));
        world.run(1.0);
        assert_eq!(world.status(), Status::Ended);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        assert!(world.position() < ms(100), "{:?}", world.position());
    }
}

#[test]
fn a_film_that_ends_before_a_seek_goes_on_there() {
    let file = clip::film(SHAPE, 10_000, true);
    let service = Service {
        count: 5,
        ..Service::default()
    };
    for mut world in [serve(file, film(), |_, _| None), open(&service)] {
        world.send(Event::Rate(4.0));
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.run(1.0);
        // Seeks wait for each other, and the film is over in the meantime.
        world.send(Event::Seek(ms(9_900)));
        world.run(0.02);
        world.send(Event::Seek(ms(5_000)));
        world.run(1.0);
        assert!(world.is_playing(), "{}", world.story());
        assert!(world.position().is_near(ms(8_800), ms(300)));
        // Whoever goes away from the end does not come by the beginning.
        world.send(Event::Seek(ms(9_900)));
        world.until("the end", |world| world.status() == Status::Ended);
        let before = world.sets.len();
        world.send(Event::Seek(ms(4_000)));
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        assert!(
            world.sets[before..].iter().all(|at| *at > ms(3_000)),
            "{:?}",
            world.sets
        );
    }
}

#[test]
fn a_film_shows_a_picture_for_the_timeline() {
    let file = clip::film(SHAPE, 60_000, true);
    let mut world = serve(file, film(), |_, _| None);
    world.send(Event::Play);
    world.run(5.0);
    world.send(Event::Preview(Some(ms(41_000))));
    world.run(1.0);
    let mut previews = world.news.iter().filter_map(|(_, news)| match news {
        News::Preview(preview) => preview.as_ref(),
        _ => None,
    });
    let Some(Preview::Frames(frames)) = previews.next_back() else {
        panic!("{}", world.story());
    };
    let label = clip::read(frames[0].data.bytes().unwrap());
    assert!(frames[0].key && label.at == ms(40_000), "{label:?}");
    assert!(world.is_playing());
}

/// The film that a viewer torments.
const SMALL: Shape = Shape {
    pictures: Some(1_000),
    ..SHAPE
};

/// Everything that can happen, in any order, to a film.
fn survive(name: &str, file: Vec<u8>, seeds: RangeInclusive<u64>) {
    let file = Rc::new(file);
    for seed in seeds {
        let bytes = Rc::clone(&file);
        let server = move |fetch: &Fetch, _| part(&bytes, fetch);
        let mut world = torment(name, server, seed);
        if world.status() == Status::Failed {
            continue;
        }
        world.send(Event::Seek(ms(60_000)));
        world.send(Event::Play);
        world.until("playback", |world| {
            let last = world.sets.last().unwrap();
            world.is_playing() && last.is_near(ms(60_000), ms(150))
        });
        assert_true(&world);
    }
}

#[test]
fn no_order_of_events_breaks_a_file() {
    survive("film.mp4", clip::film(SMALL, 90_000, true), 1..=6);
}

#[test]
fn no_order_of_events_breaks_a_file_with_its_index_at_the_end() {
    survive("film.mp4", clip::film(SMALL, 90_000, false), 7..=12);
}

#[test]
fn no_order_of_events_breaks_a_recording() {
    let times: Vec<_> = (0..=45).map(|second| second * 2_000).collect();
    let file = clip::broadcast(SMALL, &times).concat();
    survive("recording.ts", file, 13..=24);
}

#[test]
fn an_address_can_lead_to_a_stream_or_to_a_file() {
    // The name of a file, and a manifest behind it.
    let service = Service::default();
    let source = Source {
        address: "https://a.test/watch".to_owned(),
        ..source()
    };
    let server = service.clone();
    let mut world = World::new(source, Preferences::default(), move |fetch, now| {
        if !fetch.address.ends_with("/watch") {
            return server.answer(fetch, now);
        }
        let address = "https://a.test/main.m3u8".to_owned();
        let main = Fetch {
            address,
            ..fetch.clone()
        };
        server.answer(
            &Fetch {
                range: None,
                ..main
            },
            now,
        )
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    // Something else is for another player.
    for body in [b"<html></html>".to_vec(), vec![7; 4_000_000], Vec::new()] {
        let mut world = serve(body, film(), |_, _| None);
        world.send(Event::Play);
        world.until("an answer", |world| {
            let last = world.news.last().map(|(_, news)| news);
            matches!(last, Some(News::Declined(_) | News::Failed(_)))
        });
        assert!(world.requests.len() < 10);
    }
}

#[test]
fn a_player_without_another_one_plays_sound_alone() {
    // Ten seconds of silence as WAV: one channel of 8 kHz with 16 bits.
    let header =
        b"RIFF\x24\x71\x02\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0\
        data\0\x71\x02\0";
    let file = [&header[..], &[0; 160_000]].concat();
    let mut world = serve(file.clone(), film(), |_, _| None);
    world.player.alone();
    world.needs = [false, true];
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.send(Event::Seek(ms(7_010)));
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert!(world.position().is_near(ms(10_000), ms(50)));
    let mut world = serve(file, film(), |_, _| None);
    world.send(Event::Play);
    world.until("an answer", |world| {
        let last = world.news.last().map(|(_, news)| news);
        matches!(last, Some(News::Declined(_)))
    });
}

#[test]
fn a_paused_film_does_not_ask_a_dead_server_for_ever() {
    let away = START + wait(6_000)..START + wait(1_800_000);
    let gone = move |_: &Fetch, now| away.contains(&now).then(Reply::default);
    let file = clip::film(SHAPE, 120_000, true);
    let mut world = serve(file, film(), gone);
    world.speed = 220_000.;
    world.send(Event::Play);
    world.run(4.);
    world.send(Event::Pause);
    world.run(120.);
    let requests = world.requests.len();
    world.run(600.);
    assert_eq!(world.status(), Status::Paused);
    assert_eq!(world.requests.len(), requests, "{}", world.story());
    world.run(1_200.);
    // The server is back, and the viewer as well.
    world.send(Event::Play);
    assert_eq!(world.status(), Status::Playing);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
}
