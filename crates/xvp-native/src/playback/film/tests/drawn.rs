//! Films with subtitles that are pictures, as discs and television have them.

use super::studio::{Kind, Shot, element, matroska_with, number};
use super::*;
use crate::playback::{
    Event, Source,
    cues::Cues,
    tests::{films::part, world::World},
};
use std::sync::{Arc, Weak};
use xvp_core::{
    captions::{Cue, Picture},
    engine::Preferences,
    reading::Reading,
};

/// What a Blu-ray disc shows from a moment on: a sign of this width, or nothing. Each line
/// is a run of one color. A large one begins in the corner.
fn sign(width: u16, height: u16) -> Vec<u8> {
    let segment = |kind: u8, parts: &[&[u8]]| {
        let body = parts.concat();
        [&[kind][..], &(body.len() as u16).to_be_bytes(), &body].concat()
    };
    let size = [1920u16, 1080].map(u16::to_be_bytes).concat();
    let place = if height > 200 { [0, 0] } else { [200u16, 900] };
    let place = place.map(u16::to_be_bytes).concat();
    let state = [0x10, 0, 0, 0x80, 0, 0];
    if width == 0 {
        let nothing = [&size[..], &state, &[0]];
        return [segment(0x16, &nothing), segment(0x80, &[])].concat();
    }
    let run = [0, 0xc0 | (width >> 8) as u8, width as u8, 1, 0, 0].repeat(height.into());
    let count = (run.len() as u32 + 4).to_be_bytes();
    let shape = [width, height].map(u16::to_be_bytes).concat();
    [
        segment(0x16, &[&size, &state, &[1, 0, 0, 0, 0], &place]),
        segment(0x14, &[&[0, 0, 1, 235, 128, 128, 255]]),
        segment(0x15, &[&[0, 0, 0, 0xc0], &count[1..], &shape, &run]),
        segment(0x80, &[]),
    ]
    .concat()
}

/// Signs as a track, each with its start and its end in milliseconds and its width. As on a
/// disc, a packet of its own says that one goes, if the next one does not follow at once.
pub fn signs(all: &[(i64, i64, u16)], height: u16) -> Strip {
    let shot = |at: i64, width| Shot {
        at: at * SCALE / 1000,
        lasts: 0,
        key: true,
        bytes: sign(width, height),
    };
    let next = all.iter().skip(1).map(|next| next.0).chain([i64::MAX]);
    let shots = all
        .iter()
        .zip(next)
        .flat_map(|((from, until, width), next)| {
            let end = (*until < next).then(|| shot(*until, 0));
            [Some(shot(*from, *width)), end]
        });
    Strip {
        kind: Kind::Text,
        language: "eng",
        shots: shots.flatten().collect(),
    }
}

/// One picture each second, so that a long film is not large.
fn slides(seconds: i64) -> Strip {
    let mut film = pictures(seconds, false, |_| 30);
    film.shots.retain(|shot| shot.at % SCALE == 0);
    film.shots.iter_mut().for_each(|shot| shot.lasts = SCALE);
    film
}

fn disc() -> Vec<u8> {
    element(0x86, b"S_HDMV/PGS")
}

fn alone(bytes: Vec<u8>) -> Stage<Film> {
    let server = Server::new(bytes);
    let mut film = player();
    film.alone();
    Stage::new(film, move |fetch: &Fetch, _| server.answer(fetch))
}

fn choose(stage: &mut Stage<Film>) {
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
}

/// The pictures at a moment, as the player would show them. None if it does not know.
fn shown<T: Feed>(stage: &Stage<T>, at: f64) -> Option<Vec<Arc<Picture>>> {
    let around =
        |(from, until, _): &&(Time, Time, _)| from.as_seconds() <= at && at < until.as_seconds();
    let (_, _, cues) = stage.cues.iter().rev().find(around)?;
    let cues = cues.iter().flatten();
    let cues = cues.filter(|cue| cue.start <= at && at < cue.end);
    Some(cues.filter_map(|cue| cue.picture.clone()).collect())
}

pub fn widths<T: Feed>(stage: &Stage<T>, at: f64) -> Option<Vec<u32>> {
    let pictures = shown(stage, at)?;
    Some(pictures.iter().map(|picture| picture.width).collect())
}

fn offered(stage: &Stage<Film>) -> usize {
    let mut offers = stage.news.iter().filter_map(|(_, news)| match news {
        News::Offer(offer) => Some(offer.subtitles.len()),
        _ => None,
    });
    offers.next_back().unwrap()
}

#[test]
fn signs_are_there_when_they_are_due_and_right_after_a_seek_into_one() {
    let all = [
        (1_000, 2_500, 100),
        (4_000, 9_000, 200),
        (30_000, 31_000, 300),
        (31_000, 36_000, 400),
        (75_000, 83_000, 500),
    ];
    let mut film = film(100).to_vec();
    film.push(signs(&all, 40));
    let mut stage = alone(matroska_with(&film, INDEXED, &disc()));
    start(&mut stage);
    choose(&mut stage);
    stage.until("playback", playing);
    stage.run(2.);
    let at = |stage: &Stage<Film>, at| widths(stage, at).unwrap();
    assert_eq!(at(&stage, 0.9), [0; 0]);
    assert_eq!(at(&stage, 1.1), [100], "{}", stage.story());
    assert_eq!(at(&stage, 2.6), [0; 0]);
    assert_eq!(at(&stage, 8.9), [200]);
    let place = shown(&stage, 5.).unwrap()[0].place;
    assert_eq!([place.left, place.top], [200. / 1920., 900. / 1080.]);
    stage.run(20.);
    assert_eq!([at(&stage, 30.9), at(&stage, 31.1)], [[300], [400]]);
    // Into the middle, forwards and backwards. Nobody knows that it is still there before the
    // file is here up to that place.
    for (to, width) in [(81_000, 500), (34_000, 400), (5_000, 200)] {
        stage.seek(ms(to));
        stage.until("playback", playing);
        let playing = stage.now;
        stage.until("the sign", |stage| {
            widths(stage, stage.position.as_seconds()) == Some(vec![width])
        });
        let waited = stage.now - playing;
        assert!(waited < Duration::from_millis(1_500), "{to} {waited:?}");
    }
    play_to_the_end(&mut stage);
    assert_eq!(widths(&stage, 82.9), Some(vec![500]));
}

#[test]
fn a_sign_without_an_end_stays_for_as_long_as_the_film_goes_on() {
    let mut film = film(100).to_vec();
    let mut only = signs(&[(10_000, 11_000, 100)], 40);
    only.shots.truncate(1);
    film.push(only);
    let mut stage = alone(matroska_with(&film, INDEXED, &disc()));
    start(&mut stage);
    choose(&mut stage);
    stage.until("playback", playing);
    while stage.position < ms(95_000) {
        stage.run(1.);
        let now = stage.position.as_seconds();
        let expected = if now < 10. { vec![] } else { vec![100] };
        assert_eq!(widths(&stage, now), Some(expected), "{now}");
    }
    // Nobody has to hear all the time that nothing is different.
    assert!(stage.cues.len() < 20, "{}", stage.cues.len());
}

#[test]
fn a_file_can_pack_its_pictures_and_say_how_long_they_last() {
    let mut strip = signs(&[(1_000, 3_000, 100)], 40);
    strip.shots.truncate(1);
    strip.shots[0].lasts = 2 * SCALE;
    // As a zlib stream without compression.
    let bytes = &mut strip.shots[0].bytes;
    let size = bytes.len() as u16;
    let (mut a, mut b) = (1, 0);
    for byte in bytes.iter() {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    let head = [
        &[0x78, 1, 1][..],
        &size.to_le_bytes(),
        &(!size).to_le_bytes(),
    ]
    .concat();
    *bytes = [&head[..], bytes, &(b << 16 | a).to_be_bytes()].concat();
    let packing = element(0x6240, &element(0x5034, &number(0x4254, 0)));
    let about = [disc(), element(0x6d80, &packing)].concat();
    let film = [pictures(10, true, |_| 200), sound(10, 2, "eng", 60), strip];
    let mut stage = alone(matroska_with(&film, INDEXED, &about));
    start(&mut stage);
    choose(&mut stage);
    stage.until("playback", playing);
    stage.run(0.5);
    assert_eq!(widths(&stage, 2.9), Some(vec![100]), "{}", stage.story());
    assert_eq!(widths(&stage, 3.1), Some(vec![]));
}

#[test]
fn two_hours_with_1_500_signs_stay_small_in_memory() {
    let all: Vec<_> = (0..1_500)
        .map(|n| (n * 4_800 + 1_000, n * 4_800 + 5_000, 900 + n as u16 % 100))
        .collect();
    let film = [slides(7_200), signs(&all, 120)];
    let mut stage = alone(matroska_with(&film, INDEXED, &disc()));
    stage.sound = false;
    start(&mut stage);
    choose(&mut stage);
    stage.until("playback", playing);
    let (mut seen, mut most) = (0, 0);
    for (n, sign) in all.iter().enumerate() {
        let from = stage.position;
        stage.run((ms(sign.0 + 100) - from).as_seconds());
        let now = stage.position.as_seconds();
        assert_eq!(widths(&stage, now), Some(vec![900 + n as u32 % 100]), "{n}");
        seen += 1;
        // What the player holds is the last list.
        let (_, _, cues) = stage.cues.last().unwrap();
        let pictures = cues.iter().flatten().filter_map(|cue| cue.picture.as_ref());
        most = most.max(pictures.map(|picture| picture.size()).sum::<usize>());
        let keep = stage.cues.len().saturating_sub(3);
        stage.cues.drain(..keep);
    }
    assert_eq!(seen, 1_500);
    assert!(most < 10 * 1024 * 1024, "{most}");
}

#[test]
fn large_pictures_wait_until_there_is_room_and_none_is_missing() {
    // Two megabytes each, so that only some can wait.
    let all: Vec<_> = (0..40)
        .map(|n| (n * 500 + 1_000, n * 500 + 1_500, 1_800 + n as u16))
        .collect();
    let mut film = film(30).to_vec();
    film.push(signs(&all, 1_080));
    let mut stage = alone(matroska_with(&film, INDEXED, &disc()));
    start(&mut stage);
    choose(&mut stage);
    stage.until("playback", playing);
    for (n, sign) in all.iter().enumerate() {
        stage.run((ms(sign.0 + 100) - stage.position).as_seconds());
        let now = stage.position.as_seconds();
        assert_eq!(widths(&stage, now), Some(vec![1_800 + n as u32]), "{n}");
        let (_, _, cues) = stage.cues.last().unwrap();
        let size = |cue: &Cue| cue.picture.as_ref().map_or(0, |picture| picture.size());
        let held: usize = cues.iter().flatten().map(size).sum();
        assert!(held < 16 * 1024 * 1024, "{held}");
    }
    // Who goes back sees them again.
    stage.seek(ms(1_100));
    stage.until("playback", playing);
    stage.run(0.1);
    let now = stage.position.as_seconds();
    assert_eq!(widths(&stage, now).unwrap().len(), 1, "{}", stage.story());
}

#[test]
fn seeks_between_large_pictures_leave_little_in_memory() {
    let all: Vec<_> = (0..90)
        .map(|n| (n * 1_000 + 500, n * 1_000 + 1_500, 1_800 + n as u16))
        .collect();
    let mut film = film(100).to_vec();
    film.push(signs(&all, 1_080));
    let mut stage = alone(matroska_with(&film, INDEXED, &disc()));
    start(&mut stage);
    choose(&mut stage);
    stage.until("playback", playing);
    let mut player = Cues::default();
    let mut all = Vec::new();
    for to in [10, 80, 20, 70, 30, 60, 40, 50] {
        stage.seek(ms(to * 1_000));
        stage.until("playback", playing);
        stage.run(3.);
        for (from, until, cues) in stage.cues.drain(..) {
            let pictures = cues.iter().flatten().filter_map(|cue| cue.picture.as_ref());
            all.extend(pictures.map(Arc::downgrade));
            player.add(from..until, cues.unwrap_or_default());
        }
        assert_eq!(player.show(stage.position).unwrap().len(), 1, "{to}");
        // What the film and the player still have, each picture once.
        all.sort_by_key(Weak::as_ptr);
        all.dedup_by(|a, b| a.ptr_eq(b));
        let sizes = all.iter().filter_map(Weak::upgrade);
        let held: usize = sizes.map(|picture| picture.size()).sum();
        assert!(held < 32 * 1024 * 1024, "{to} {held}");
    }
}

#[test]
fn others_have_their_turn_between_pictures_without_end() {
    let all: Vec<_> = (0..3_000)
        .map(|n| (n + 1_000, n + 1_001, 1_000 + n as u16 % 100))
        .collect();
    let mut film = film(10).to_vec();
    film.push(signs(&all, 40));
    let mut stage = alone(matroska_with(&film, INDEXED, &disc()));
    start(&mut stage);
    choose(&mut stage);
    stage.until("a sign in the middle", |stage| {
        widths(stage, 2.5) == Some(vec![1_000])
    });
    assert!(stage.position < ms(3_000), "{:?}", stage.position);
    let counts = stage.cues.iter();
    let counts = counts.map(|(_, _, cues)| cues.as_ref().map_or(0, Vec::len));
    let counts: Vec<_> = counts.collect();
    let steps = counts
        .windows(2)
        .map(|pair| pair[1].saturating_sub(pair[0]));
    assert!(steps.max().unwrap() <= 8, "{counts:?}");
}

#[test]
fn a_forced_track_is_chosen_without_the_viewer() {
    let film = [
        pictures(10, true, |_| 200),
        sound(10, 2, "eng", 60),
        signs(&[(1_000, 3_000, 100)], 40),
    ];
    let reading = Reading {
        languages: vec!["en".to_owned()],
        ..Reading::default()
    };
    for (flag, choice) in [(1, Some(0)), (0, None)] {
        let about = [disc(), element(0x55aa, &[flag])].concat();
        let mut stage = alone(matroska_with(&film, INDEXED, &about));
        start(&mut stage);
        stage.until("playback", playing);
        let mut offers = stage.news.iter().filter_map(|(_, news)| match news {
            News::Offer(offer) => Some(&offer.subtitles),
            _ => None,
        });
        let offer = offers.next_back().unwrap();
        assert_eq!(reading.pick(offer, "en"), choice);
    }
}

/// Red, green, blue and opacity of a pixel, by its place in the picture from 0 to 1.
fn pixel(picture: &Picture, x: f64, y: f64) -> [u8; 4] {
    let (width, height) = (f64::from(picture.width), f64::from(picture.height));
    let at = (y * height) as usize * picture.width as usize + (x * width) as usize;
    picture.pixels().as_chunks().0[at]
}

#[test]
fn real_files_of_every_kind_show_their_picture() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
    for name in [
        "sup.mkv",
        "dvdsub.mkv",
        "dvbsub.mkv",
        "sup.m2ts",
        "dvdsub.mpg",
        "dvbsub.ts",
    ] {
        let bytes = std::fs::read(format!("{root}{name}")).unwrap();
        let mut stage = alone(bytes);
        start(&mut stage);
        choose(&mut stage);
        stage.until("playback", playing);
        assert_eq!(offered(&stage), 1, "{name}");
        stage.run(0.2);
        // FFmpeg paints it from 48 to 80 and from 55 to 61, on 128 to 72. A disc does not say
        // that, because they all have the same size.
        let [width, height] = match name {
            "dvdsub.mpg" => [720., 480.],
            _ => [128., 72.],
        };
        let [picture] = &shown(&stage, 1.).unwrap()[..] else {
            panic!("one picture in {name}");
        };
        let place = picture.place;
        assert_eq!((picture.width, picture.height), (32, 6), "{name}");
        let left_top = [48. / width, 55. / height];
        assert_eq!([place.left, place.top], left_top, "{name}");
        let size = [32. / width, 6. / height];
        assert_eq!([place.width, place.height], size, "{name}");
        assert_eq!(pixel(picture, 0.5, 0.5), [255; 4], "{name}");
        assert_eq!(widths(&stage, 3.1), Some(vec![]), "{name}");
        play_to_the_end(&mut stage);
    }
}

/// The same signs in three kinds, the last two of them from the encoders of FFmpeg: letters
/// with a dark edge in white, then in yellow, and then in red, blue and red.
#[test]
fn every_kind_has_the_same_letters_at_the_same_place() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
    let discs = std::fs::read(format!("{root}Signs.mkv")).unwrap();
    let movie = std::fs::read(format!("{root}Signs.mp4")).unwrap();
    for (bytes, choice) in [(&discs, 0), (&discs, 1), (&discs, 2), (&movie, 0)] {
        let mut stage = alone(bytes.clone());
        start(&mut stage);
        stage.send(Input::Subtitle {
            choice: Some(choice),
            delay: Time::ZERO,
        });
        stage.until("playback", playing);
        assert_eq!(offered(&stage), if bytes == &discs { 3 } else { 1 });
        stage.run(3.);
        assert_eq!(widths(&stage, 0.9), Some(vec![]));
        assert_eq!(
            widths(&stage, 8.5).map(|all| all.len()),
            Some(0),
            "{choice}"
        );
        let one = |at| {
            let mut all = shown(&stage, at).unwrap();
            assert_eq!(all.len(), 1, "{choice} at {at}");
            all.remove(0)
        };
        let near = |[a, b]: [f64; 2], place: [f64; 2]| {
            // The edges fade out, and only two of these formats can say how much.
            let size = [1280., 720.];
            let is_near = |at: usize| ([a, b][at] - place[at] / size[at]).abs() < 4. / size[at];
            assert!(is_near(0) && is_near(1), "{choice}: {a} {b} {place:?}");
        };
        let (first, second, third) = (one(2.), one(6.), one(10.));
        for (picture, left_top, size) in [
            (&first, [365., 585.], [540., 80.]),
            (&second, [485., 585.], [300., 80.]),
            (&third, [545., 65.], [180., 80.]),
        ] {
            near([picture.place.left, picture.place.top], left_top);
            near([picture.place.width, picture.place.height], size);
        }
        // The left leg of an H and of an L, and the middle of X, V and P.
        let is = |[red, green, blue, opacity]: [u8; 4], color: [bool; 3]| {
            let seen = [red, green, blue].map(|part| part > 128);
            assert_eq!((seen, opacity), (color, 255), "{choice}");
        };
        is(pixel(&first, 10. / 550., 0.5), [true; 3]);
        is(pixel(&second, 10. / 310., 0.5), [true, true, false]);
        // A DVD has four colors in all, so its encoder has to mix some.
        if choice != 1 && bytes == &discs {
            is(pixel(&third, 30. / 190., 0.5), [true, false, false]);
            is(pixel(&third, 70. / 190., 0.2), [false, false, true]);
        }
    }
}

/// A whole player with such a film, which shows its signs.
fn watch(bytes: Vec<u8>, nearby: bool) -> World {
    let source = Source {
        address: "https://a.test/film.mkv".to_owned(),
        nearby,
        ..Source::default()
    };
    let answer = move |fetch: &Fetch, _| part(&bytes, fetch);
    let mut world = World::new(source, Preferences::default(), answer);
    world.player.alone();
    world.send(Event::Play);
    let is_offer = |(_, news): &(Duration, News)| matches!(news, News::Offer(_));
    world.until("an offer", |world| world.news.iter().any(is_offer));
    world.send(Event::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    world
}

/// The widths of the signs that a viewer saw, for each change.
fn seen(world: &World) -> Vec<Vec<u32>> {
    let cues = world.news.iter().filter_map(|(_, news)| match news {
        News::Cues(cues) => Some(cues),
        _ => None,
    });
    let width = |cue: &Cue| cue.picture.as_ref().unwrap().width;
    cues.map(|cues| cues.iter().map(width).collect()).collect()
}

#[test]
fn two_signs_keep_their_own_delays_and_survive_seeks() {
    let mut film = film(40).to_vec();
    film.push(signs(&[(1_000, 3_000, 100), (25_000, 32_000, 200)], 40));
    film.push(signs(&[(1_000, 3_000, 150), (25_000, 32_000, 250)], 40));
    let mut world = watch(matroska_with(&film, INDEXED, &disc()), true);
    world.until("playback", World::is_playing);
    world.send(Event::SecondSubtitle {
        choice: Some(1),
        delay: ms(500),
    });
    let widths = |world: &World, at| {
        world
            .player
            .drawing(ms(at))
            .iter()
            .map(|p| p.width)
            .collect::<Vec<_>>()
    };
    world.run(1.7);
    assert_eq!(widths(&world, 1_300), [100]);
    assert_eq!(widths(&world, 1_700), [100, 150]);
    let both = world.player.drawing(ms(1_700));
    assert!(both[1].place.top + both[1].place.height < both[0].place.top);
    assert_eq!(
        world.player.drawing(ms(3_200))[0].place.top,
        both[0].place.top
    );
    world.send(Event::Pause);
    world.send(Event::Seek(ms(27_000)));
    world.until("both signs while paused", |world| {
        world.status() == Status::Paused && widths(world, 27_000).len() == 2
    });
    assert_eq!(world.position(), ms(27_000));
    assert_eq!(widths(&world, 27_000), [200, 250], "{}", world.story());
    world.send(Event::Subtitle {
        choice: None,
        delay: Time::ZERO,
    });
    assert!(world.player.draws());
    assert_eq!(widths(&world, 27_000), [250]);
    world.send(Event::SecondSubtitle {
        choice: None,
        delay: Time::ZERO,
    });
    assert!(!world.player.draws());
}

#[test]
fn two_full_screens_stay_inside_the_picture() {
    let mut film = film(5).to_vec();
    film.push(signs(&[(0, 3_000, 100)], 40));
    let mut world = watch(matroska_with(&film, INDEXED, &disc()), true);
    world.until("playback", World::is_playing);
    world.run(0.2);
    let mut one = world.player.drawing(ms(100));
    let place = &mut Arc::make_mut(&mut one[0]).place;
    place.top = 0.;
    let mut two = one.clone();
    crate::playback::separate_pictures(&mut one, &mut two);
    assert!(two[0].place.top >= one[0].place.height);
    let before = two.clone();
    crate::playback::separate_pictures(&mut one, &mut two);
    assert_eq!(two, before);
    for parts in [&mut one, &mut two] {
        let p = &mut Arc::make_mut(&mut parts[0]).place;
        (p.top, p.height, p.left, p.width) = (0., 1., 0., 1.);
    }
    crate::playback::separate_pictures(&mut one, &mut two);
    let (a, b) = (one[0].place, two[0].place);
    assert!(b.top + b.height <= a.top && a.top + a.height <= 1.);
    assert_eq!(a.width, a.height);
    assert_eq!(b.width, b.height);
}

#[test]
fn a_sign_and_a_second_language_keep_their_own_delays() {
    let mut film = film(10).to_vec();
    let shot = film[0]
        .shots
        .iter_mut()
        .find(|shot| shot.at == SCALE)
        .unwrap();
    let size = (shot.bytes.len() as u32 - 4).to_be_bytes();
    shot.bytes = [PAINT_HI, &size, &shot.bytes[4..]].concat();
    film.push(signs(&[(1_000, 3_000, 100)], 40));
    let mut world = watch(matroska_with(&film, INDEXED, &disc()), true);
    world.until("playback", World::is_playing);
    world.run(1.2);
    world.send(Event::SecondSubtitle {
        choice: Some(1),
        delay: Time::ZERO,
    });
    world.send(Event::Subtitle {
        choice: Some(0),
        delay: ms(500),
    });
    world.run(0.1);
    assert!(world.player.draws());
    assert_eq!(world.player.text_at(ms(1_300)), "Hi");
    assert!(world.player.drawing(ms(1_300)).is_empty());
    assert_eq!(world.player.drawing(ms(1_500))[0].width, 100);
    world.send(Event::Subtitle {
        choice: None,
        delay: Time::ZERO,
    });
    assert!(!world.player.draws());
    assert!(world.player.drawing(ms(1_500)).is_empty());
    assert_eq!(world.player.text_at(ms(1_500)), "Hi");
}

#[test]
fn a_sign_does_not_flicker() {
    for nearby in [false, true] {
        let mut film = film(100).to_vec();
        let mut only = signs(&[(10_000, 11_000, 100)], 40);
        only.shots.truncate(1);
        film.push(only);
        let mut world = watch(matroska_with(&film, INDEXED, &disc()), nearby);
        world.until("the end", |world| world.status() == Status::Ended);
        assert_eq!(seen(&world), [[100]], "{nearby}");
    }
}
