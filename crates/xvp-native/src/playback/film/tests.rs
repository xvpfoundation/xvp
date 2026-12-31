//! Whole films on a [`Stage`]: what they load, when, and what the outputs show.

mod alone;
mod drawn;
mod flv;
mod frames;
mod guest;
mod ogg;
pub mod studio;
pub mod tape;

use super::Film;
use crate::playback::{
    Fetch, Kind as Source, Lane, News, Preview, Reason, Status,
    source::{Feed, Input},
    testing::{Dice, Reply, Server, Stage, Stretch},
};
use std::time::Duration;
use studio::{
    Cut, FRAME, SCALE, Shelfmark, Strip, element, flv, fragments, holes, label, matroska,
    matroska_and, movie, number, oddity, pictures, plain, program, sound, texts, time, transport,
    turning,
};
use xvp_core::{
    engine::{Error, Preferences},
    memory::Memory,
    time::Time,
};

const FRONT: Cut = Cut {
    front: true,
    turn: SCALE / 2,
};
const BACK: Cut = Cut {
    front: false,
    turn: SCALE / 2,
};
const INDEXED: Shelfmark = Shelfmark {
    index: true,
    length: true,
    lasting: true,
    order: true,
};

fn ms(milliseconds: i64) -> Time {
    Time::from_millis(milliseconds)
}

fn open(bytes: Vec<u8>) -> Stage<Film> {
    serve(Server::new(bytes))
}

fn serve(server: Server) -> Stage<Film> {
    Stage::new(player_for(&server.bytes), move |fetch, _| {
        server.answer(fetch)
    })
}

fn through(site: impl FnMut(&Fetch, Duration) -> Reply + 'static) -> Stage<Film> {
    Stage::new(player(), site)
}

fn player() -> Film {
    Film::new("https://a.test/film.mp4", false, false)
}

/// Whoever has another player leaves FLV to that.
fn player_for(file: &[u8]) -> Film {
    let mut film = player();
    if file.starts_with(b"FLV") {
        film.alone();
    }
    film
}

/// A film where nobody else plays what this declines.
fn open_alone(bytes: Vec<u8>) -> Stage<Film> {
    let mut stage = open(bytes);
    stage.feed.alone();
    stage
}

fn start<F: Feed>(stage: &mut Stage<F>) {
    stage.send(Input::Play);
    stage.send(Input::Tick);
}

/// Compare what an output showed with what the studio put into the file: everything once,
/// in order, with the right bytes. How much that was.
fn check<F: Feed>(stage: &Stage<F>, lane: Lane, strip: &Strip) -> usize {
    let mut all: Vec<_> = strip.shots.iter().collect();
    all.sort_by_key(|shot| shot.at);
    // The last picture stays for whoever goes to a place behind it.
    let stays = all.last().filter(|_| lane == Lane::Picture);
    let stays = stays.map(|shot| shot.at);
    // Matroska rounds to milliseconds. So what begins or ends right where the clock
    // started or stopped can be there or not.
    let near = ms(1);
    let mut count = 0;
    let stretches = stage.stretches(lane).iter();
    for stretch in stretches.filter(|s| s.from < s.until) {
        let Stretch {
            from, until, seen, ..
        } = stretch;
        let mut all = all.iter();
        let mut last = None;
        for (_, at, piece) in seen {
            let shot = all.find(|shot| time(shot.at).is_near(*at, near));
            let shot = shot.unwrap_or_else(|| {
                let near = strip.shots.iter().map(|shot| time(shot.at));
                let near: Vec<_> = near.filter(|shot| shot.is_near(*at, ms(100))).collect();
                panic!(
                    "{at:?} came after {last:?} from {from:?} {near:?} {}",
                    stage.story()
                )
            });
            assert_eq!(piece.bytes(), Some(&shot.bytes[..]));
            // The first one is decoded after a later one, so that can be here without it.
            // Until then, the picture before it stands in.
            let early = if last.is_none() { ms(50) } else { near };
            assert!(
                time(shot.at + shot.lasts) >= *from - early || stays == Some(shot.at),
                "{at:?} from {from:?} until {until:?}"
            );
            last = Some(at);
        }
        let due = strip.shots.iter().filter(|shot| {
            let (start, end) = (time(shot.at), time(shot.at + shot.lasts));
            let stays = stretch.stays.is_some_and(|at| start.is_near(at, near));
            start < *until - near && end > *from + near + near && !stays
        });
        let known = |at: Time| {
            let after = seen.partition_point(|seen| seen.1 < at - near);
            seen.get(after).is_some_and(|seen| seen.1.is_near(at, near))
        };
        let lacks = due.map(|shot| time(shot.at)).filter(|at| !known(*at));
        let lacks: Vec<_> = lacks.collect();
        assert_eq!(lacks, [], "{lane:?} from {from:?} until {until:?}");
        count += seen.len();
    }
    count
}

fn play_to_the_end<F: Feed>(stage: &mut Stage<F>) {
    stage.until("the end", |stage| stage.status() == Some(Status::Ended));
}

/// A film of so many seconds with a picture and a sound, at about 2 Mbit/s.
fn film(seconds: i64) -> [Strip; 2] {
    let size = |n| if n % 24 == 0 { 50_000 } else { 8_000 };
    [pictures(seconds, true, size), sound(seconds, 2, "eng", 300)]
}

/// The same film in every kind of file.
fn files(film: &[Strip]) -> [Vec<u8>; 3] {
    [
        movie(film, FRONT, &[]),
        movie(film, BACK, &[]),
        matroska(film, INDEXED),
    ]
}

/// The same, in fragments, and as FLV, which has no more than one sound.
fn all(film: &[Strip]) -> [Vec<u8>; 5] {
    let [front, back, matroska] = files(film);
    let flv = flv(film, INDEXED);
    [front, back, matroska, fragments(film, true), flv]
}

/// Recordings of a film from a broadcast, with what the outputs get of each. In the last one
/// the sound changes in the middle.
fn recordings(film: &[Strip]) -> [(Vec<u8>, Vec<Strip>); 5] {
    let blocks = &film[1].shots;
    [
        transport(film, 188),
        transport(film, 192),
        transport(film, 204),
        program(film),
        turning(film, blocks[blocks.len() / 2].at),
    ]
}

fn playing<F: Feed>(stage: &Stage<F>) -> bool {
    stage.status() == Some(Status::Playing)
}

/// How many requests for media there were, and how many bytes they asked for.
fn media<F: Feed>(stage: &Stage<F>) -> (usize, u64) {
    let media = stage.requests.iter().map(|(_, fetch)| fetch);
    let media = media.filter(|fetch| fetch.reason == Reason::Media);
    let ranges = media.filter_map(|fetch| fetch.range);
    ranges.fold((0, 0), |(count, sum), (first, last)| {
        (count + 1, sum + last + 1 - first)
    })
}

fn declined<F: Feed>(stage: &Stage<F>) -> bool {
    let declined = |(_, news): &(Duration, News)| matches!(news, News::Declined(_));
    stage.news.iter().any(declined)
}

#[test]
fn a_film_plays_from_its_first_to_its_last_picture() {
    let film = film(40);
    for bytes in all(&film) {
        let size = bytes.len() as u64;
        let mut stage = open(bytes);
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 960);
        assert_eq!(check(&stage, Lane::Sound, &film[1]), 1875);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
        assert_eq!(stage.twice(), 0, "{}", stage.story());
        assert!(media(&stage).1 <= size, "{}", stage.story());
        assert!(media(&stage).0 <= 9, "{}", stage.story());
        assert_eq!(
            stage.statuses().last_chunk(),
            Some(&[Status::Playing, Status::Ended])
        );
    }
}

#[test]
fn a_recording_plays_to_its_end_and_from_the_middle() {
    for (bytes, film) in recordings(&film(40)) {
        let size = bytes.len() as u64;
        let mut stage = open_alone(bytes);
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 960);
        assert_eq!(check(&stage, Lane::Sound, &film[1]), 1875);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
        assert_eq!(stage.twice(), 0, "{}", stage.story());
        assert!(media(&stage).1 <= size, "{}", stage.story());
        stage.seek(time(20 * SCALE + 12_345));
        stage.until("playback", playing);
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Picture, &film[0]) >= 960 + 473);
        assert!(check(&stage, Lane::Sound, &film[1]) >= 1875 + 925);
        assert_eq!(stage.twice(), 0, "{}", stage.story());
    }
}

#[test]
fn sound_that_changes_in_a_recording_gets_another_decoder() {
    let turn = 20 * SCALE;
    let (bytes, film) = turning(&film(40), turn);
    let mut stage = open_alone(bytes);
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 960);
    assert_eq!(check(&stage, Lane::Sound, &film[1]), 1875);
    assert_eq!(stage.stalls, 1, "{}", stage.story());
    for to in [5, 30, 18, 33] {
        stage.seek(time(to * SCALE));
        stage.until("playback", playing);
        stage.run(4.);
    }
    check(&stage, Lane::Sound, &film[1]);
    // Whoever goes back and forth gets the same two all the time.
    let formats = stage.formats.iter();
    let formats = formats.filter(|format| format.track.codec == "aac");
    let sound: Vec<_> = formats
        .map(|format| {
            let track = &format.track;
            (format.number, track.channels, &track.config[..])
        })
        .collect();
    let [(double, 2, [0x11, 0x90]), (single, 1, [0x11, 0x88])] = sound[..] else {
        panic!("{sound:?}");
    };
    for stretch in stage.stretches(Lane::Sound) {
        for (number, at, _) in &stretch.seen {
            let turned = *at > time(turn) - ms(1);
            assert_eq!(*number, if turned { single } else { double }, "{at:?}");
        }
    }
}

#[test]
fn the_first_pictures_take_no_more_requests_than_the_file_makes_necessary() {
    let film = film(60);
    let [front, back, matroska] = files(&film);
    for (bytes, trips) in [(front, 1), (back, 2), (matroska, 1)] {
        let mut stage = open(bytes);
        stage.speed = 1_000_000.;
        start(&mut stage);
        stage.until("a picture", |stage| stage.first.is_some());
        let (at, _, bytes) = stage.first.unwrap();
        let since = at - Duration::from_secs(1000);
        let loading = Duration::from_secs_f64(bytes as f64 / stage.speed);
        let waiting = stage.delay * trips + Duration::from_millis(30);
        assert!(since <= loading + waiting, "{since:?} {}", stage.story());
        assert!(bytes <= 400 * 1024, "{bytes} {}", stage.story());
        stage.until("playback", playing);
    }
}

#[test]
fn a_header_of_any_length_comes_in_one_piece() {
    let film = film(20);
    let size = 5 * 1024 * 1024;
    let filling = [
        &(size as u32).to_be_bytes(),
        &b"free"[..],
        &vec![0; size - 8],
    ]
    .concat();
    // At the end of the file, nobody knows how long it is before its first bytes are here.
    for (cut, requests) in [(FRONT, 2), (BACK, 4)] {
        let mut stage = open(movie(&film, cut, &filling));
        start(&mut stage);
        stage.until("a picture", |stage| stage.first.is_some());
        let (first, ..) = stage.first.unwrap();
        let before = stage.requests.iter().filter(|(at, _)| *at < first);
        assert_eq!(before.count(), requests, "{}", stage.story());
    }
}

#[test]
fn a_recording_without_length_and_index_needs_little_to_begin() {
    let film = film(300);
    let mark = Shelfmark {
        index: false,
        length: false,
        ..INDEXED
    };
    let mut stage = open(matroska(&film, mark));
    start(&mut stage);
    stage.until("a picture", |stage| stage.first.is_some());
    let (first, ..) = stage.first.unwrap();
    let before = stage.requests.iter().filter(|(at, _)| *at < first);
    // The start, and the end for its length.
    assert!(before.count() <= 3, "{}", stage.story());
    stage.until("playback", playing);
    // What lies behind each place where a seek looks is of no use.
    let before = stage.received;
    stage.seek(time(200 * SCALE + 12_345));
    stage.until("playback", playing);
    let read = stage.received - before;
    assert!(read < 2 * 1024 * 1024, "{read} {}", stage.story());
}

#[test]
fn a_long_film_in_fragments_begins_at_once_and_seeks_with_little() {
    let film = film(600);
    for (index, most) in [(true, 1), (false, 4)] {
        let mut stage = open(fragments(&film, index));
        start(&mut stage);
        stage.until("a picture", |stage| stage.first.is_some());
        let (first, ..) = stage.first.unwrap();
        let before = stage.requests.iter().filter(|(at, _)| *at < first);
        // Without an index, the end says how long it is.
        assert!(before.count() <= most, "{}", stage.story());
        stage.until("playback", playing);
        for to in [400, 90, 599] {
            let before = stage.received;
            stage.seek(time(to * SCALE + 12_345));
            let since = stage.now;
            stage.until("playback", playing);
            let (wait, read) = (stage.now - since, stage.received - before);
            assert!(wait < Duration::from_millis(1500), "{}", stage.story());
            // With what it loads ahead.
            assert!(read < 5 * 1024 * 1024, "{read} {}", stage.story());
            stage.run(0.5);
        }
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Picture, &film[0]) > 24);
        assert!(check(&stage, Lane::Sound, &film[1]) > 40);
        assert_eq!(stage.twice(), 0, "{}", stage.story());
    }
}

#[test]
fn a_search_in_a_long_film_asks_for_little_at_each_place() {
    // Most of its bytes are at the start, so the first guesses are wrong.
    let size = |n| if n < 2_400 { 20_000 } else { 1_000 };
    let film = [pictures(600, true, size), sound(600, 2, "eng", 300)];
    let mut stage = open(fragments(&film, false));
    start(&mut stage);
    stage.until("playback", playing);
    for to in [150, 400] {
        let (_, before) = media(&stage);
        stage.seek(time(to * SCALE + 12_345));
        stage.until("playback", playing);
        let (_, asked) = media(&stage);
        // With what it loads ahead. What lies behind each of those places is of no use.
        let asked = asked - before;
        assert!(asked < 3 * 1024 * 1024, "{asked} {}", stage.story());
    }
}

#[test]
fn a_start_in_the_middle_takes_one_small_request_for_each_step() {
    // Long enough for an index of more than 16 KiB, with something large behind it.
    let film = [pictures(1200, true, |_| 400), sound(1200, 2, "eng", 60)];
    let behind = element(0xec, &vec![0; 2 * 1024 * 1024]);
    let mut stage = open([matroska(&film, INDEXED), behind].concat());
    stage.send(Input::Seek {
        to: ms(800_000),
        held: &[],
    });
    start(&mut stage);
    stage.until("a picture", |stage| stage.first.is_some());
    // The header, the index and the pictures.
    let (requests, bytes) = media(&stage);
    assert_eq!(requests, 3, "{}", stage.story());
    assert!(bytes <= 600 * 1024, "{bytes} {}", stage.story());
}

#[test]
fn the_rest_of_what_a_file_says_comes_once_even_at_the_end_of_the_film() {
    let film = film(90);
    let text = |id: u32, text: &str| element(id, text.as_bytes());
    let field = |name: &str, value: &str| {
        element(0x67c8, &[text(0x45a3, name), text(0x4487, value)].concat())
    };
    // More than one read can bring.
    let long = "x".repeat(700_000);
    let fields = [field("COMMENT", &long), field("TITLE", "Night")].concat();
    let tags = element(0x1254_c367, &element(0x7373, &fields));
    let mut stage = open(matroska_and(&film, INDEXED, &[(0x1254_c367, tags)]));
    stage.send(Input::Seek {
        to: ms(89_500),
        held: &[],
    });
    start(&mut stage);
    play_to_the_end(&mut stage);
    stage.run(5.);
    let title = [("title", "Night".to_owned())];
    let is_told = stage.news.iter().any(|(_, news)| match news {
        News::About { tags, .. } => tags[..] == title,
        _ => false,
    });
    assert!(is_told, "{}", stage.story());
    // Only the index, which the seek needed before that.
    assert!(stage.twice() < 16 * 1024, "{}", stage.story());
}

#[test]
fn attached_fonts_only_come_when_the_application_asks() {
    let film = film(60);
    let bytes = vec![3; 600_000];
    let data = [element(0x4660, b"font/ttf"), element(0x465c, &bytes)].concat();
    let attachments = element(0x1941_a469, &element(0x61a7, &data));
    let movie = matroska_and(&film, INDEXED, &[(0x1941_a469, attachments)]);
    for embedded_fonts in [false, true] {
        let mut stage = open(movie.clone());
        stage.send(Input::Prefer(Preferences {
            embedded_fonts,
            ..Preferences::default()
        }));
        start(&mut stage);
        stage.run(20.);
        let fonts = stage.news.iter().filter_map(|(_, news)| match news {
            News::Font(font) => font.bytes(),
            _ => None,
        });
        let wanted = embedded_fonts.then_some(bytes.as_slice());
        assert!(fonts.eq(wanted), "{}", stage.story());
    }
}

#[test]
fn what_lies_behind_the_media_comes_after_the_first_pictures() {
    let film = film(60);
    let text = |id: u32, text: &str| element(id, text.as_bytes());
    let atom = |start: u64, name: &str| {
        let start = number(0x91, start * 1_000_000_000);
        element(0xb6, &[start, element(0x80, &text(0x85, name))].concat())
    };
    let chapters = [atom(0, "One"), atom(12, "Two")].concat();
    let chapters = element(0x1043_a770, &element(0x45b9, &chapters));
    let title = [text(0x45a3, "TITLE"), text(0x4487, "Night")].concat();
    let speed = [text(0x45a3, "BPS"), text(0x4487, "2000000")].concat();
    let track = element(0x63c0, &number(0x63c5, 1));
    let tags = [
        element(0x7373, &element(0x67c8, &title)),
        element(0x7373, &[track, element(0x67c8, &speed)].concat()),
    ];
    let tags = element(0x1254_c367, &tags.concat());
    let cover = [&b"\xff\xd8\xff"[..], &[7; 300_000]].concat();
    let image = [text(0x4660, "image/jpeg"), element(0x465c, &cover)].concat();
    let attachments = element(0x1941_a469, &element(0x61a7, &image));
    let rest = [
        (0x1043_a770, chapters),
        (0x1254_c367, tags),
        (0x1941_a469, attachments),
    ];
    let mut stage = open(matroska_and(&film, INDEXED, &rest));
    start(&mut stage);
    stage.until("playback", playing);
    let (first, ..) = stage.first.unwrap();
    let before = stage.requests.iter().filter(|(at, _)| *at < first);
    assert_eq!(before.count(), 1, "{}", stage.story());
    stage.run(20.);
    let news = |stage: &Stage<Film>| -> Vec<News> {
        stage.news.iter().map(|(_, news)| news.clone()).collect()
    };
    let all = news(&stage);
    let mut about = all.iter().filter_map(|news| match news {
        News::About { tags, chapters } => Some((tags, chapters)),
        _ => None,
    });
    let (tags, chapters) = about.next_back().expect("something about it");
    assert_eq!(tags[..], [("title", "Night".to_owned())]);
    let chapters: Vec<_> = chapters.iter().map(|c| (&*c.title, c.start)).collect();
    assert_eq!(chapters, [("One", 0.), ("Two", 12.)]);
    let covers = all.iter().filter_map(|news| match news {
        News::Cover(cover) => cover.bytes(),
        _ => None,
    });
    assert_eq!(covers.collect::<Vec<_>>(), [&cover[..]]);
    let speeds = all.iter().filter_map(|news| match news {
        News::Offer(offer) => Some(offer.pictures[0].bandwidth),
        _ => None,
    });
    assert_eq!(speeds.collect::<Vec<_>>(), [0, 2_000_000]);
    // The index is here by now, so a seek asks for nothing but media.
    let before = stage.requests.len();
    stage.seek(time(45 * SCALE));
    assert!(stage.requests.len() <= before + 1, "{}", stage.story());
    play_to_the_end(&mut stage);
    check(&stage, Lane::Picture, &film[0]);
    // One at the start, and one for the seek.
    assert_eq!(stage.stalls, 2, "{}", stage.story());
}

#[test]
fn a_seek_takes_one_request_and_what_is_here_takes_none() {
    let film = film(120);
    for bytes in all(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(3.);
        // Far away.
        let before = stage.requests.len();
        stage.seek(time(80 * SCALE + 12_345));
        assert_eq!(stage.requests.len(), before + 1, "{}", stage.story());
        let since = stage.now;
        stage.until("playback", playing);
        assert!(
            stage.now - since < Duration::from_millis(400),
            "{}",
            stage.story()
        );
        stage.run(8.);
        // A little back, and forward again.
        for to in [ms(82_000), ms(95_000), ms(81_000)] {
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
        assert_eq!(stage.twice(), 0, "{}", stage.story());
    }
}

#[test]
fn a_recording_goes_to_another_player_if_there_is_one() {
    for (bytes, _) in recordings(&film(3)) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("an answer", declined);
    }
}

#[test]
fn a_seek_in_a_recording_looks_at_few_places() {
    let film = film(120);
    for (bytes, film) in [transport(&film, 188), program(&film)] {
        let mut stage = open_alone(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        for to in [80, 20, 118, 50] {
            stage.run(8.);
            let before = stage.requests.len();
            stage.seek(time(to * SCALE + 12_345));
            let since = stage.now;
            stage.until("playback", playing);
            let wait = stage.now - since;
            assert!(wait < Duration::from_millis(400), "{}", stage.story());
            let ranges = stage.requests[before..].iter();
            let mut ranges: Vec<_> = ranges.filter_map(|(_, fetch)| fetch.range).collect();
            ranges.sort_unstable();
            let small = ranges.iter().filter(|(from, last)| last - from < 64 * 1024);
            assert!((1..=2).contains(&small.count()), "{to}: {}", stage.story());
            // Nothing comes twice after that.
            assert!(
                ranges.windows(2).all(|pair| pair[0].1 < pair[1].0),
                "{ranges:?}"
            );
        }
        // Whoever goes on nearby finds everything here.
        stage.run(8.);
        let before = stage.received;
        stage.seek(ms(51_000));
        stage.until("playback", playing);
        assert_eq!(stage.received, before, "{}", stage.story());
        stage.run(3.);
        assert!(check(&stage, Lane::Picture, &film[0]) > 300);
        assert!(check(&stage, Lane::Sound, &film[1]) > 600);
    }
}

#[test]
fn a_recording_that_was_cut_off_plays_as_far_as_it_goes() {
    for (bytes, _) in recordings(&film(40)) {
        let mut stage = open_alone(bytes[..bytes.len() / 2].to_vec());
        start(&mut stage);
        play_to_the_end(&mut stage);
        let shown = stage.stretches(Lane::Picture)[0].seen.len();
        assert!((460..490).contains(&shown), "{shown} {}", stage.story());
        assert!(stage.position < ms(21_000), "{}", stage.story());
        stage.seek(ms(35_000));
        stage.run(1.);
        assert_eq!(stage.status(), Some(Status::Ended), "{}", stage.story());
    }
}

#[test]
fn nobody_waits_for_a_whole_recording_if_the_server_sends_nothing_less() {
    let film = film(60);
    for (bytes, film) in [transport(&film, 188), program(&film)] {
        let size = bytes.len() as u64;
        let server = Server {
            whole: true,
            ..Server::new(bytes)
        };
        let mut stage = serve(server);
        stage.feed.alone();
        stage.speed = 200_000.;
        start(&mut stage);
        stage.until("playback", playing);
        assert!(stage.received < size / 4, "{}", stage.story());
        stage.run(8.);
        // The moment is not here yet, and then one is that was played before.
        for to in [30_000, 5_000] {
            stage.seek(ms(to));
            stage.until("playback", playing);
            assert!(stage.received < size * 9 / 10, "{}", stage.story());
            stage.run(2.);
        }
        play_to_the_end(&mut stage);
        assert!(stage.position.is_near(ms(60_000), ms(50)));
        assert_eq!(stage.requests.len(), 1, "{}", stage.story());
        assert!(check(&stage, Lane::Picture, &film[0]) > 1440);
        assert!(check(&stage, Lane::Sound, &film[1]) > 2800);
    }
}

#[test]
fn a_preview_in_a_recording_has_the_picture_at_that_moment() {
    for (bytes, _) in recordings(&film(100)) {
        let mut stage = open_alone(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        for at in [60 * SCALE, 62 * SCALE + SCALE / 2 + 5, 0, 99 * SCALE] {
            stage.news.retain(|(_, n)| !matches!(n, News::Preview(_)));
            stage.send(Input::Preview(Some(time(at))));
            stage.until("a preview", |stage| previews(stage, time(at)));
            let packets = preview(&stage).unwrap();
            assert!(packets[0].key && packets[0].fresh && packets.len() <= 24);
            let last = packets.last().unwrap();
            assert!(
                last.present.is_near(time(at / FRAME * FRAME), ms(1)),
                "{last:?}"
            );
        }
        // What was loaded for the outputs is good for a preview as well.
        stage.run(20.);
        let before = stage.requests.len();
        stage.news.clear();
        let soon = stage.position + ms(9_000);
        stage.send(Input::Preview(Some(soon)));
        stage.until("a preview", |stage| preview(stage).is_some());
        let mut later = stage.requests[before..].iter();
        assert!(
            later.all(|(_, fetch)| fetch.reason == Reason::Media),
            "{}",
            stage.story()
        );
    }
}

#[test]
fn a_recording_of_large_pictures_plays_and_has_previews() {
    // A disc cuts each picture into hundreds of parts.
    let film = [pictures(8, false, |_| 800_000), sound(8, 2, "eng", 300)];
    for (bytes, film) in [transport(&film, 188), program(&film)] {
        let mut stage = open_alone(bytes);
        stage.speed = 1e9;
        start(&mut stage);
        stage.until("playback", playing);
        stage.send(Input::Preview(Some(ms(7_900))));
        stage.until("a preview", |stage| preview(stage).is_some());
        play_to_the_end(&mut stage);
        assert!(stage.most < 162 * 1024 * 1024, "{}", stage.most);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 192);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

#[test]
fn a_seek_back_does_not_wait_for_what_comes_later() {
    let size = |n| if n % 24 == 0 { 20_000 } else { 1_700 };
    let film = [pictures(400, true, size), sound(400, 2, "eng", 100)];
    for bytes in [movie(&film, FRONT, &[]), matroska(&film, INDEXED)] {
        let mut worst = Duration::ZERO;
        for wait in 0..8 {
            let mut stage = open(bytes.clone());
            stage.speed = 250_000.;
            stage.seek(ms(100_000));
            start(&mut stage);
            stage.until("playback", playing);
            stage.run(0.75 * f64::from(wait));
            stage.seek(ms(80_000));
            let since = stage.now;
            stage.until("playback", playing);
            worst = worst.max(stage.now - since);
        }
        // Three seconds of the film take less than one to load.
        assert!(worst < Duration::from_millis(1_200), "{worst:?}");
    }
}

#[test]
fn a_seek_shows_the_picture_at_that_moment() {
    let film = film(20);
    for bytes in all(&film) {
        for ticks in [
            0,
            1,
            FRAME - 1,
            FRAME,
            47 * FRAME,
            48 * FRAME - 60,
            48 * FRAME,
            479 * FRAME,
        ] {
            let mut stage = open(bytes.clone());
            stage.send(Input::Seek {
                to: time(ticks),
                held: &[],
            });
            stage.send(Input::Tick);
            stage.until("a picture", |stage| stage.first.is_some());
            stage.run(1.);
            assert_eq!(stage.position, time(ticks));
            assert_eq!(stage.status(), Some(Status::Paused), "{}", stage.story());
            stage.send(Input::Play);
            stage.run(0.03);
            let picture = stage.stretches(Lane::Picture)[0].seen[0].1;
            // Nobody sees the last moment of a picture.
            let near = [ticks, ticks + SCALE / 500].map(|ticks| time(ticks / FRAME * FRAME));
            let fits = near.iter().any(|at| picture.is_near(*at, ms(1)));
            assert!(fits, "{ticks}: {picture:?}");
        }
    }
}

#[test]
fn a_step_back_while_a_group_is_loading_shows_all_of_it() {
    // One key picture for ten seconds.
    let mut film = film(20);
    for (number, shot) in film[0].shots.iter_mut().enumerate() {
        shot.key &= number % 240 == 0;
    }
    for wait in 1..8 {
        let mut stage = open(movie(&film, FRONT, &[]));
        start(&mut stage);
        stage.until("playback", playing);
        stage.speed = 1_000_000.;
        stage.seek(ms(18_500));
        stage.run(0.2 * f64::from(wait));
        stage.seek(ms(11_000));
        stage.until("playback", playing);
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Picture, &film[0]) >= 24 * 9);
    }
}

#[test]
fn a_step_back_by_one_picture_shows_that_picture() {
    let film = film(20);
    for bytes in all(&film) {
        let mut stage = open(bytes);
        stage.send(Input::Tick);
        stage.run(1.);
        // The end of the film leaves nothing else on the shelves.
        stage.seek(ms(20_000));
        stage.run(0.5);
        stage.seek(time(12 * SCALE));
        stage.run(1.);
        for number in 1..=30 {
            let at = 12 * SCALE - number * FRAME;
            // Matroska rounds to milliseconds.
            stage.seek(time(at) + ms(1));
            stage.run(0.5);
            let shown = stage.next_picture().unwrap();
            assert!(shown.is_near(time(at), ms(1)), "{shown:?} {at}");
        }
    }
}

#[test]
fn what_nobody_loaded_is_no_hole_of_the_film() {
    let mut film = film(20).to_vec();
    film.push(sound(20, 3, "fra", 300));
    for wait in 1..12 {
        let mut stage = open(movie(&film, BACK, &[]));
        stage.speed = 50_000_000.;
        stage.send(Input::Tick);
        stage.run(1.);
        stage.seek(ms(14_137));
        // The new sound is on its way when the viewer goes on.
        let (lane, choice) = (Lane::Sound, Some(1));
        stage.send(Input::Select { lane, choice });
        stage.run(0.01 * f64::from(wait));
        stage.seek(ms(16_279));
        stage.run(0.5);
        stage.seek(ms(14_282));
        stage.send(Input::Play);
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Picture, &film[0]) >= 24 * 5);
        assert!(check(&stage, Lane::Sound, &film[2]) >= 45 * 5);
    }
}

#[test]
fn the_end_of_a_film_is_its_last_picture() {
    let film = film(10);
    for bytes in all(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.send(Input::Pause);
        stage.seek(ms(3_600_000));
        stage.run(1.);
        assert_eq!(stage.status(), Some(Status::Ended), "{}", stage.story());
        assert_eq!(stage.position, time(10 * SCALE).max(stage.position));
        assert!(stage.position < ms(10_100));
        let last = stage.next_picture().expect("a picture");
        assert!(last.is_near(time(239 * FRAME), ms(1)), "{last:?}");
    }
}

#[test]
fn a_film_that_is_over_stays_over() {
    let film = film(10);
    let mut bytes = matroska(&film, INDEXED);
    // The header promises a little more than there is.
    let name = [0x44, 0x89, 1, 0, 0, 0, 0, 0, 0, 8];
    let at = bytes.windows(10).position(|bytes| bytes == name).unwrap() + 10;
    bytes[at..at + 8].copy_from_slice(&10_300_f64.to_be_bytes());
    for (bytes, early) in [(bytes, 0), (movie(&film, FRONT, &[]), 40)] {
        let mut stage = open(bytes);
        start(&mut stage);
        play_to_the_end(&mut stage);
        let end = stage.news.iter().rev().find_map(|(_, news)| match news {
            News::Timeline { end, .. } => Some(*end),
            _ => None,
        });
        assert!(end.unwrap().is_near(stage.position, ms(10)), "{end:?}");
        // The clock can stand still a little before that.
        stage.send(Input::Position(stage.position - ms(early)));
        stage.run(1.);
        assert_eq!(stage.status(), Some(Status::Ended), "{}", stage.story());
    }
}

#[test]
fn a_film_that_is_over_plays_again_without_the_server() {
    let film = film(10);
    for bytes in all(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        play_to_the_end(&mut stage);
        let before = stage.received;
        stage.send(Input::Play);
        assert_eq!(stage.position, Time::ZERO);
        play_to_the_end(&mut stage);
        assert_eq!(stage.received, before, "{}", stage.story());
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 480);
    }
}

#[test]
fn a_header_that_does_not_tell_the_length_costs_few_requests() {
    // A look at each picture leaves a few bytes between them. The end of the film is
    // found with a look at all of that.
    let mark = Shelfmark {
        length: false,
        lasting: false,
        ..INDEXED
    };
    for size in [16_300, 16_401, 17_000, 30_000] {
        let film = [pictures(3, false, |_| size), sound(3, 2, "eng", 300)];
        let mut stage = open(matroska(&film, mark));
        start(&mut stage);
        stage.run(3.);
        assert_eq!(stage.status(), Some(Status::Playing), "{}", stage.story());
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 72);
        let requests = stage.requests.len();
        assert!(requests < 11, "{requests}: {}", stage.story());
    }
}

#[test]
fn a_file_whose_tracks_lie_apart_plays_as_well() {
    let film = film(40);
    for front in [true, false] {
        let mut stage = open(movie(&film, Cut { front, turn: 0 }, &[]));
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 960);
        assert_eq!(check(&stage, Lane::Sound, &film[1]), 1875);
        assert_eq!((stage.stalls, stage.twice()), (1, 0), "{}", stage.story());
    }
}

#[test]
fn sound_alone_and_pictures_alone_play() {
    let [pictures, sound] = film(20);
    for (strip, lane) in [(pictures, Lane::Picture), (sound, Lane::Sound)] {
        for bytes in all(std::slice::from_ref(&strip)) {
            let mut stage = open(bytes);
            start(&mut stage);
            play_to_the_end(&mut stage);
            assert_eq!(check(&stage, lane, &strip), strip.shots.len());
            assert_eq!((stage.stalls, stage.twice()), (1, 0), "{}", stage.story());
        }
    }
}

#[test]
fn plain_sound_plays_beside_the_picture_and_after_a_seek() {
    let [pictures, _] = film(20);
    let film = [pictures, plain(20, 3)];
    for bytes in files(&film) {
        let mut stage = open(bytes);
        stage.decodes = |mime| {
            ["avc1.4D001E", "pcm_s16le"]
                .iter()
                .any(|it| mime.contains(it))
        };
        start(&mut stage);
        stage.run(3.);
        stage.send(Input::Seek {
            to: ms(11_020),
            held: &[],
        });
        play_to_the_end(&mut stage);
        let count = check(&stage, Lane::Sound, &film[1]);
        // Twenty for each of about twelve seconds.
        assert!((220..=250).contains(&count), "{count} {}", stage.story());
        check(&stage, Lane::Picture, &film[0]);
    }
}

#[test]
fn another_language_replaces_the_sound_and_leaves_the_picture_alone() {
    let mut film = film(40).to_vec();
    film.push(sound(40, 3, "fra", 300));
    for bytes in files(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(5.);
        let (before, flushes) = (stage.received, stage.stretches(Lane::Picture).len());
        stage.send(Input::Select {
            lane: Lane::Sound,
            choice: Some(1),
        });
        stage.until("playback", playing);
        // All of it came with the pictures.
        assert_eq!(stage.received, before, "{}", stage.story());
        play_to_the_end(&mut stage);
        assert_eq!(stage.stretches(Lane::Picture).len(), flushes);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 960);
        let chosen = News::Chosen {
            lane: Lane::Sound,
            choice: 1,
        };
        assert!(stage.news.iter().any(|(_, news)| *news == chosen));
        let sounds = stage.stretches(Lane::Sound);
        let [english, french] = &sounds[sounds.len() - 2..] else {
            panic!("two languages");
        };
        assert_eq!(english.until, french.from);
        assert!(french.seen.len() > 1500);
        for (_, at, piece) in &french.seen {
            let shot = film[2]
                .shots
                .iter()
                .find(|s| time(s.at).is_near(*at, ms(1)));
            assert_eq!(piece.bytes(), Some(&shot.unwrap().bytes[..]));
        }
    }
}

#[test]
fn a_new_wish_for_a_language_counts_unless_the_viewer_chose_one() {
    let mut film = film(20).to_vec();
    film.push(sound(20, 3, "fra", 300));
    for chosen in [None, Some(0)] {
        let mut stage = open(movie(&film, FRONT, &[]));
        stage.send(Input::Select {
            lane: Lane::Sound,
            choice: chosen,
        });
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(3.);
        for _ in 0..2 {
            stage.send(Input::Prefer(xvp_core::engine::Preferences {
                language: "nl-BE, fr".to_owned(),
                ..Default::default()
            }));
            stage.run(1.);
        }
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 480);
        let choices = stage.news.iter().filter_map(|(_, news)| match news {
            News::Chosen {
                lane: Lane::Sound,
                choice,
            } => Some(*choice),
            _ => None,
        });
        let expected: &[usize] = if chosen.is_some() { &[0] } else { &[0, 1] };
        assert_eq!(choices.collect::<Vec<_>>(), expected);
    }
}

#[test]
fn another_language_is_here_even_if_the_pictures_are_large() {
    let mut film = vec![pictures(30, true, |_| 60_000), sound(30, 2, "eng", 300)];
    film.push(sound(30, 3, "fra", 300));
    for bytes in files(&film) {
        let mut stage = open(bytes);
        stage.speed = 20_000_000.;
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(5.);
        let (before, now) = (stage.requests.len(), stage.now);
        stage.send(Input::Select {
            lane: Lane::Sound,
            choice: Some(1),
        });
        stage.run(0.01);
        stage.until("playback", playing);
        let (requests, took) = (stage.requests.len() - before, stage.now - now);
        assert!(requests < 4, "{requests} {took:?}: {}", stage.story());
        assert!(took < Duration::from_millis(300), "{took:?}");
        play_to_the_end(&mut stage);
    }
}

#[test]
fn the_sound_that_the_viewer_understands_comes_first() {
    let mut film = film(4).to_vec();
    film.push(sound(4, 3, "fra", 300));
    film.push(sound(4, 4, "deu", 300));
    let choice = |language: &str| {
        let mut stage = open(movie(&film, FRONT, &[]));
        stage.send(Input::Prefer(xvp_core::engine::Preferences {
            language: language.to_owned(),
            ..Default::default()
        }));
        start(&mut stage);
        stage.until("a picture", |stage| stage.first.is_some());
        let choice = stage.news.iter().find_map(|(_, news)| match news {
            News::Chosen {
                lane: Lane::Sound,
                choice,
            } => Some(*choice),
            _ => None,
        });
        choice.unwrap()
    };
    assert_eq!(
        ["", "fr", "de-AT", "deu", "it"].map(choice),
        [0, 1, 2, 2, 0]
    );
}

/// The texts at a moment, as the player would show them.
fn texts_at<F: Feed>(stage: &Stage<F>, at: f64) -> Vec<String> {
    let around =
        |(from, until, _): &&(Time, Time, _)| from.as_seconds() <= at && at < until.as_seconds();
    let Some((_, _, cues)) = stage.cues.iter().rev().find(around) else {
        return Vec::new();
    };
    let cues = cues.iter().flatten();
    let cues = cues.filter(|cue| cue.start <= at && at < cue.end);
    cues.map(|cue| cue.text.clone()).collect()
}

// Length-prefixed AVC SEI with two A/53 triplets. Paint on, then "Hi".
const PAINT_HI: &[u8] =
    b"\0\0\0\x15\x06\x04\x11\xb5\0\x31GA94\x03\x42\xff\xfc\x94\x29\xfc\xc8\xe9\xff\x80";

#[test]
fn the_picture_of_a_file_can_carry_closed_captions() {
    let mut film = film(40);
    for shot in &mut film[0].shots {
        if shot.at == SCALE || shot.at == SCALE * 35 {
            shot.bytes = PAINT_HI.to_vec();
        }
    }
    let mut uninterrupted = open(movie(&film, FRONT, &[]));
    start(&mut uninterrupted);
    uninterrupted.until("playback", playing);
    uninterrupted.run(2.);
    uninterrupted.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    uninterrupted.run(34.);
    // The second paint appends to the first in the absence of an erase.
    let painted = texts_at(&uninterrupted, 35.1);
    assert_eq!(painted, ["HiHi"]);
    for bytes in files(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(2.);
        let track = stage.news.iter().rev().find_map(|(_, news)| match news {
            News::Offer(offer) => offer.subtitles.first(),
            _ => None,
        });
        assert_eq!(track.map(|t| t.codec), Some("cea608"));
        stage.send(Input::Subtitle {
            choice: Some(0),
            delay: Time::ZERO,
        });
        stage.run(0.1);
        assert!(texts_at(&stage, 0.9).is_empty());
        assert_eq!(texts_at(&stage, 1.1), ["Hi"]);
        stage.seek(ms(35_000));
        stage.until("playback", playing);
        stage.run(0.2);
        assert_eq!(texts_at(&stage, 35.1), painted);
        assert!(stage.requests.iter().all(|(_, f)| f.reason != Reason::Text));

        // A new recording can start without an erase command.
        use crate::playback::{
            source::{Act, Outbox},
            testing,
        };
        let super::Stage::Playing(playing) = &mut stage.feed.stage else {
            panic!("film is no longer playing");
        };
        let mut next =
            testing::packet(&testing::format(1, Lane::Picture), ms(36_000), ms(40), true);
        next.fresh = true;
        let mut out = Outbox::default();
        playing.captions(&[next], &stage.feed.wishes, &mut out);
        assert!(matches!(out.next(), Some(Act::Cues { cues: Some(cues), .. }) if cues.is_empty()));
    }
}

#[test]
fn a_transport_recording_shows_a_teletext_page_until_it_is_cleared() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/Teletext.ts");
    let mut stage = open_alone(std::fs::read(file).unwrap());
    start(&mut stage);
    stage.until("playback", playing);
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    stage.run(0.3);
    assert_eq!(texts_at(&stage, 1.), ["Hi"]);
    assert!(texts_at(&stage, 2.5).is_empty());
}

#[test]
fn choosing_captions_after_a_jump_recovers_the_missing_commands() {
    let mut film = film(145);
    film[0].shots[24].bytes = PAINT_HI.to_vec();
    for (number, bytes) in files(&film).into_iter().enumerate() {
        let server = Server::new(bytes);
        let mut refuse = number == 1;
        let mut stage = through(move |fetch, _| {
            if refuse && fetch.reason == Reason::Text {
                refuse = false;
                return Reply::status(404);
            }
            server.answer(fetch)
        });
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(2.);
        let before = stage.preroll;
        stage.seek(ms(127_000));
        stage.until("playback", playing);
        stage.run(0.1);
        assert!(stage.requests.iter().all(|(_, f)| f.reason != Reason::Text));
        let select = |choice| Input::Subtitle {
            choice,
            delay: Time::ZERO,
        };
        stage.send(Input::Pause);
        stage.send(select(Some(0)));
        if number != 0 {
            stage.run(0.3);
            stage.send(select(None));
            stage.send(select(Some(0)));
        }
        stage.until("the screen from before the jump", |s| {
            !texts_at(s, 127.2).is_empty()
        });
        assert_eq!(texts_at(&stage, 127.2), ["Hi"]);
        assert_eq!(stage.preroll - before, 0);
        assert_eq!(stage.status(), Some(Status::Paused));
        stage.send(Input::Play);
        stage.until("playback", playing);
    }
}

#[test]
fn a_quiet_line_21_sample_does_not_replace_the_screen_on_a_seek() {
    let mut cc = texts(
        &[(0, 2_000, ""), (2_000, 26_000, ""), (26_000, 30_000, "")],
        "eng",
    );
    cc.kind = studio::Kind::Line21;
    for (shot, pairs) in
        cc.shots
            .iter_mut()
            .zip([&b"\x94\x29\xc8\xe9"[..], b"\x80\x80", b"\x94\x2c"])
    {
        shot.bytes = studio::atom(b"cdat", &[pairs]);
    }
    let mut stage = open(movie(&[pictures(30, false, |_| 64), cc], FRONT, &[]));
    start(&mut stage);
    stage.until("playback", playing);
    stage.seek(ms(21_000));
    stage.until("playback", playing);
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    stage.run(0.5);
    assert_eq!(texts_at(&stage, 21.), ["Hi"]);
    stage.seek(ms(27_000));
    stage.until("playback", playing);
    assert!(texts_at(&stage, 27.).is_empty());
    stage.seek(ms(1_000));
    stage.until("playback", playing);
    assert_eq!(texts_at(&stage, 1.), ["Hi"]);
}

#[test]
fn a_quicktime_caption_track_can_be_chosen_and_cleared() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/Line21.mp4");
    let bytes = std::fs::read(file).unwrap();
    let mut stage = open(bytes);
    start(&mut stage);
    stage.until("playback", playing);
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    stage.run(0.3);
    assert_eq!(texts_at(&stage, 1.), ["Hi"]);
    assert!(texts_at(&stage, 2.).is_empty());
}

#[test]
fn a_seek_keeps_the_screen_until_its_erase_even_across_key_frames() {
    let mut film = film(46);
    for shot in &mut film[0].shots {
        if [SCALE, 18 * SCALE, 32 * SCALE].contains(&shot.at) {
            shot.bytes = PAINT_HI.to_vec();
        }
        if [5 * SCALE, 30 * SCALE, 39 * SCALE].contains(&shot.at) {
            shot.bytes =
                b"\0\0\0\x12\x06\x04\x0e\xb5\0\x31GA94\x03\x41\xff\xfc\x94\x2c\xff\x80".to_vec();
        }
    }
    for (number, bytes) in files(&film).into_iter().enumerate() {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(2.);
        stage.send(Input::Subtitle {
            choice: Some(0),
            delay: Time::ZERO,
        });
        for (to, text) in [
            (29, true),
            (31, false),
            (35, true),
            (41, false),
            (37, true),
            (0, false),
            (7, false),
            (3, true),
        ] {
            let before = stage.preroll;
            stage.seek(ms(to * 1000));
            stage.until("playback", playing);
            stage.run(0.2);
            let visible = texts_at(&stage, to as f64 + 0.1);
            assert_eq!(visible.len(), usize::from(text), "at {to}: {visible:?}");
            if text {
                assert_eq!(visible, ["Hi"]);
            }
            assert_eq!(stage.preroll - before, 0, "file {number} at {to}");
        }
    }
}

#[test]
fn two_subtitle_languages_follow_a_seek_independently() {
    use crate::playback::{
        Event,
        tests::{films::part, world::World},
    };

    let mut film = film(40).to_vec();
    film.push(texts(&[(0, 3_000, "One"), (30_000, 35_000, "Two")], "eng"));
    film.push(texts(
        &[(0, 3_000, "Eins"), (30_000, 35_000, "Zwei")],
        "deu",
    ));
    for bytes in files(&film) {
        let source = crate::playback::Source {
            address: "https://a.test/film.mkv".to_owned(),
            ..Default::default()
        };
        let mut world = World::new(source, Preferences::default(), move |fetch, _| {
            part(&bytes, fetch)
        });
        world.player.alone();
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.send(Event::Subtitle {
            choice: Some(0),
            delay: Time::ZERO,
        });
        let second = |choice| Event::SecondSubtitle {
            choice,
            delay: ms(500),
        };
        world.send(second(Some(1)));
        let line = |world: &World| {
            world.news.iter().rev().find_map(|(_, news)| match news {
                News::SecondCues(cues) => {
                    Some(cues.first().map(|cue| cue.text.clone()).unwrap_or_default())
                }
                _ => None,
            })
        };
        world.run(0.2);
        assert_eq!(world.player.text_at(world.position()), "One");
        assert_eq!(line(&world), None);
        world.run(0.6);
        assert_eq!(line(&world).as_deref(), Some("Eins"));
        world.send(Event::Seek(ms(31_000)));
        world.until("playback", World::is_playing);
        world.until("both subtitles after seeking", |world| {
            world.position() >= ms(34_000) || line(world).as_deref() == Some("Zwei")
        });
        assert_eq!(line(&world).as_deref(), Some("Zwei"), "{}", world.story());
        assert_eq!(world.player.text_at(world.position()), "Two\nZwei");
        assert_eq!(
            world
                .player
                .text_tracks_at(world.position())
                .map(|track| track[0].text.clone()),
            ["Two", "Zwei"]
        );
        world.send(second(None));
        assert_eq!(line(&world).as_deref(), Some(""));
        assert_eq!(world.player.text_at(world.position()), "Two");
        world.send(second(Some(0)));
        assert_eq!(world.player.text_at(world.position()), "Two");
        world.send(second(Some(1)));
        world.run(0.1);
        assert_eq!(world.player.text_at(world.position()), "Two\nZwei");
        world.send(Event::Subtitle {
            choice: Some(1),
            delay: Time::ZERO,
        });
        world.run(0.1);
        assert_eq!(world.player.text_at(world.position()), "Zwei");
        assert_eq!(line(&world).as_deref(), Some(""));
    }
}

#[test]
fn an_unavailable_second_track_does_not_stop_the_film() {
    let mut film = film(90).to_vec();
    film.push(texts(&[(0, 40_000, "Remote")], "deu"));
    let server = Server::new(movie(
        &film,
        Cut {
            front: true,
            turn: 0,
        },
        &[],
    ));
    let mut stage = through(move |fetch, _| {
        if fetch.reason == Reason::Text {
            Reply::status(404)
        } else {
            server.answer(fetch)
        }
    });
    start(&mut stage);
    stage.until("playback", playing);
    stage.send(Input::SecondSubtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    stage.run(2.);
    assert!(stage.requests.iter().any(|(_, f)| f.reason == Reason::Text));
    assert!(stage.cues.iter().any(|(_, _, cues)| cues.is_none()));
    assert!(playing(&stage));
    assert_eq!(stage.failure, None);
}

#[test]
fn leaving_the_second_language_off_costs_no_extra_reads() {
    let mut film = film(40).to_vec();
    film.push(texts(&[(0, 3_000, "One")], "eng"));
    film.push(texts(&[(30_000, 35_000, "Zwei")], "deu"));
    for bytes in files(&film) {
        let requests = |off| {
            let mut stage = open(bytes.clone());
            start(&mut stage);
            stage.send(Input::Subtitle {
                choice: Some(0),
                delay: Time::ZERO,
            });
            if off {
                stage.send(Input::SecondSubtitle {
                    choice: None,
                    delay: ms(-30_000),
                });
            }
            stage.until("playback", playing);
            stage.run(5.);
            assert_eq!(texts_at(&stage, 1.), ["One"]);
            stage
                .requests
                .iter()
                .map(|(_, fetch)| fetch.range)
                .collect::<Vec<_>>()
        };
        assert_eq!(requests(true), requests(false));
    }
}

#[test]
fn subtitles_are_there_before_they_are_shown() {
    let lines = [
        (1_000, 2_500, "One"),
        (4_000, 9_000, "<i>Two</i>"),
        (30_000, 31_000, "Three"),
        (75_000, 80_000, "Four"),
    ];
    let mut film = film(100).to_vec();
    film.push(texts(&lines, "eng"));
    for bytes in files(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        assert_eq!(stage.cues.len(), 0);
        stage.run(2.);
        let subtitle = |choice| Input::Subtitle {
            choice,
            delay: Time::ZERO,
        };
        stage.send(subtitle(Some(0)));
        stage.run(0.2);
        // The bytes that it lies between are here already.
        let mut requests = stage.requests.iter();
        let any = requests.any(|(_, fetch)| fetch.reason == Reason::Text);
        assert!(!any, "{}", stage.story());
        assert_eq!(texts_at(&stage, 2.2), ["One"], "{}", stage.story());
        assert_eq!(texts_at(&stage, 5.), ["Two"]);
        stage.run(20.);
        assert_eq!(texts_at(&stage, 30.5), ["Three"]);
        // It shows what began before.
        stage.seek(ms(77_000));
        stage.until("playback", playing);
        stage.run(1.5);
        assert_eq!(texts_at(&stage, 77.), ["Four"], "{}", stage.story());
        let count = stage.cues.len();
        stage.send(subtitle(None));
        play_to_the_end(&mut stage);
        assert_eq!(stage.cues.len(), count);
        assert_eq!(stage.stalls, 2, "{}", stage.story());
    }
}

#[test]
fn a_late_or_early_subtitle_is_loaded_for_its_new_time() {
    let mut film = film(60).to_vec();
    film.push(texts(&[(36_000, 37_000, "Late")], "eng"));
    for bytes in files(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.send(Input::Subtitle {
            choice: Some(0),
            delay: ms(-30_000),
        });
        stage.until("playback", playing);
        stage.run(3.);
        assert_eq!(texts_at(&stage, 36.5), ["Late"], "{}", stage.story());
    }
}

#[test]
fn a_subtitle_that_is_to_come_later_than_before_is_there_again() {
    let mut film = film(100).to_vec();
    film.push(texts(
        &[(1_000, 2_000, "One"), (52_000, 53_000, "Two")],
        "eng",
    ));
    for bytes in files(&film) {
        let mut stage = open(bytes);
        stage.seek(ms(60_000));
        start(&mut stage);
        let subtitle = |delay| Input::Subtitle {
            choice: Some(0),
            delay: ms(delay),
        };
        stage.send(subtitle(0));
        stage.until("playback", playing);
        stage.run(2.);
        stage.send(subtitle(12_000));
        stage.run(2.);
        // It is due at 64 seconds.
        assert_eq!(texts_at(&stage, 52.5), ["Two"], "{}", stage.story());
    }
}

#[test]
fn a_clock_a_little_before_its_place_has_subtitles_too() {
    let mut film = film(60).to_vec();
    film.push(texts(&[(19_000, 24_000, "Here")], "eng"));
    for bytes in files(&film) {
        for chosen_first in [false, true] {
            let mut stage = open(bytes.clone());
            let subtitle = || Input::Subtitle {
                choice: Some(0),
                delay: Time::ZERO,
            };
            if chosen_first {
                stage.send(subtitle());
            }
            stage.send(Input::Tick);
            stage.run(1.);
            stage.seek(ms(21_000));
            if !chosen_first {
                stage.send(subtitle());
            }
            stage.run(1.);
            for at in [20.999, 21.] {
                assert_eq!(texts_at(&stage, at), ["Here"], "{}", stage.story());
            }
        }
    }
}

/// Files to which something was done on the way, and what the viewer gets of them.
#[test]
fn a_server_that_cannot_seek_sends_everything_once() {
    let film = film(20);
    let mut plays_early = 0;
    for bytes in files(&film) {
        for shy in [false, true] {
            let server = Server {
                whole: true,
                shy,
                ..Server::new(bytes.clone())
            };
            let mut stage = serve(server);
            start(&mut stage);
            stage.until("playback", playing);
            // Without a size, nobody can tell before the end what it is. And a header at
            // the end is there last.
            let early = stage.received < bytes.len() as u64;
            assert!(!(shy && early), "{}", stage.story());
            plays_early += usize::from(early);
            stage.run(1.);
            stage.seek(ms(15_000));
            play_to_the_end(&mut stage);
            assert_eq!(stage.requests.len(), 1, "{}", stage.story());
            assert!(check(&stage, Lane::Picture, &film[0]) > 130);
        }
    }
    assert_eq!(plays_early, 2);
}

#[test]
fn a_large_file_from_such_a_server_is_for_somebody_else() {
    let site = |_: &Fetch, _| Reply {
        length: Some(65 * 1024 * 1024),
        ..Reply::status(200)
    };
    let mut stage = through(site);
    start(&mut stage);
    stage.run(1.);
    assert!(declined(&stage), "{}", stage.story());
    // It does not say how large it is, and does not stop.
    let mut stage = through(|_, _| Reply {
        status: 200,
        body: vec![0; 66 * 1024 * 1024],
        ..Reply::default()
    });
    stage.speed = 1e9;
    start(&mut stage);
    stage.run(1.);
    assert!(declined(&stage), "{}", stage.story());
}

#[test]
fn a_broadcast_is_told_by_its_first_bytes() {
    let packet = [[0x47].as_slice(), &[0; 187]].concat();
    let body = packet.repeat(10_000);
    let mut stage = through(move |_, _| Reply {
        status: 200,
        body: body.clone(),
        ..Reply::default()
    });
    start(&mut stage);
    stage.until("a word about it", declined);
    assert!(stage.received < 1024 * 1024, "{}", stage.story());
}

#[test]
fn a_server_that_always_breaks_off_is_not_asked_forever() {
    let bytes = movie(&film(20), BACK, &[]);
    let server = Server {
        whole: true,
        ..Server::new(bytes)
    };
    let mut stage = through(move |fetch, _| Reply {
        breaks: Some(500_000),
        ..server.answer(fetch)
    });
    start(&mut stage);
    stage.run(60.);
    assert_eq!(stage.failure, Some(Error::Network), "{}", stage.story());
    assert!(stage.requests.len() < 10, "{}", stage.story());
}

#[test]
fn a_server_that_forgets_the_range_once_does_not_end_the_film() {
    let film = film(60);
    let server = Server::new(movie(&film, FRONT, &[]));
    let mut asked = 0;
    let mut stage = through(move |fetch, _| {
        asked += 1;
        if asked == 3 {
            // It is too large to load all of it.
            let length = Some(65 * 1024 * 1024);
            return Reply {
                length,
                ..Reply::status(200)
            };
        }
        Reply {
            range: fetch
                .range
                .map(|(first, last)| format!("bytes {first}-{last}/68157440")),
            ..server.answer(fetch)
        }
    });
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(stage.stalls, 1, "{}", stage.story());
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 1440);
}

#[test]
fn a_server_that_hides_the_size_is_asked_for_it() {
    let film = film(20);
    let bytes = movie(&film, BACK, &[]);
    let server = Server::new(bytes);
    let mut stage = through(move |fetch, _| {
        let mut reply = server.answer(fetch);
        reply.range = None;
        reply
    });
    start(&mut stage);
    play_to_the_end(&mut stage);
    let heads = stage.requests.iter().filter(|(_, fetch)| fetch.header);
    assert_eq!(heads.count(), 1);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 480);
}

#[test]
fn a_file_that_grows_plays_on_and_one_that_changes_does_not() {
    let film = film(40);
    for bytes in all(&film) {
        let first = Server {
            version: Some("\"a\""),
            ..Server::new(bytes.clone())
        };
        let grown = Server {
            version: Some("\"a\""),
            ..Server::new([&bytes[..], &[0; 9]].concat())
        };
        let other = Server {
            version: Some("\"b\""),
            ..first.clone()
        };
        let shorter = Server {
            version: Some("\"a\""),
            ..Server::new(bytes[..bytes.len() - 9].to_vec())
        };
        for (later, fine) in [(grown, true), (other, false), (shorter, false)] {
            let first = first.clone();
            let mut stage = through(move |fetch, now| {
                let late = now > Duration::from_secs(1002);
                if late { &later } else { &first }.answer(fetch)
            });
            stage.feed.alone();
            start(&mut stage);
            if fine {
                play_to_the_end(&mut stage);
                assert_eq!(check(&stage, Lane::Picture, &film[0]), 960);
            } else {
                stage.run(60.);
                let changed = Some(Error::Media("The file changed while it was open."));
                assert_eq!(stage.failure, changed, "{}", stage.story());
                assert_eq!(stage.status(), Some(Status::Failed));
                assert!(!stage.running);
            }
        }
    }
}

#[test]
fn a_file_that_was_cut_off_plays_as_far_as_it_goes() {
    let film = film(40);
    let [front, _, matroska] = files(&film);
    let half = |bytes: &[u8]| Server::new(bytes[..bytes.len() / 2].to_vec());
    let claims = |bytes: &[u8]| Server {
        claims: Some(bytes.len() as u64),
        ..half(bytes)
    };
    // The reader of MP4 leaves a file to others if it is shorter than it should be.
    let mut stage = serve(half(&front));
    start(&mut stage);
    stage.run(1.);
    assert!(declined(&stage), "{}", stage.story());
    let pieces = [true, false].map(|index| half(&fragments(&film, index)));
    let others = [claims(&front), half(&matroska), claims(&matroska)];
    for server in others.into_iter().chain(pieces) {
        let mut stage = serve(server);
        start(&mut stage);
        play_to_the_end(&mut stage);
        let shown = stage.stretches(Lane::Picture)[0].seen.len();
        assert!((460..490).contains(&shown), "{shown} {}", stage.story());
        assert!(stage.position < ms(21_000), "{}", stage.story());
        let end = stage.news.iter().rev().find_map(|(_, news)| match news {
            News::Timeline { end, .. } => Some(*end),
            _ => None,
        });
        assert!(end.unwrap().is_near(stage.position, ms(10)), "{end:?}");
        // The end that it promised is now its last picture.
        stage.seek(ms(35_000));
        stage.run(1.);
        assert_eq!(stage.status(), Some(Status::Ended), "{}", stage.story());
    }
}

#[test]
fn a_request_that_fails_is_sent_again_for_the_rest() {
    let film = film(30);
    for bytes in all(&film) {
        let server = Server::new(bytes);
        // Every place in the file has its own bad luck, but no more than three times.
        let mut asked = std::collections::HashMap::new();
        let mut stage = through(move |fetch, _| {
            let end = fetch.range.map(|(_, last)| last);
            let count = asked.entry(end).or_insert(0);
            *count += 1;
            match count {
                1 => Reply::status(503),
                2 => Reply::default(),
                3 => Reply {
                    breaks: Some(100_000),
                    ..server.answer(fetch)
                },
                _ => server.answer(fetch),
            }
        });
        stage.feed.alone();
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 720);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

#[test]
fn a_server_that_asks_for_a_pause_gets_it() {
    let server = Server::new(movie(&film(30), FRONT, &[]));
    let mut asked = 0;
    let mut stage = through(move |fetch, _| {
        asked += 1;
        if asked == 2 {
            let wait = Some(Duration::from_secs(4));
            return Reply {
                wait,
                ..Reply::status(429)
            };
        }
        server.answer(fetch)
    });
    start(&mut stage);
    play_to_the_end(&mut stage);
    let times: Vec<_> = stage.requests.iter().map(|(at, _)| *at).collect();
    assert!(
        times[2] - times[1] >= Duration::from_secs(4),
        "{}",
        stage.story()
    );
}

#[test]
fn what_is_here_plays_before_a_lost_connection_counts() {
    let film = film(60);
    for bytes in all(&film) {
        for (status, error) in [(404, Error::Http(404)), (0, Error::Network)] {
            let server = Server::new(bytes.clone());
            let mut stage = through(move |fetch, now| {
                if now > Duration::from_secs(1002) {
                    Reply::status(status)
                } else {
                    server.answer(fetch)
                }
            });
            stage.feed.alone();
            start(&mut stage);
            stage.until("playback", playing);
            stage.run(5.);
            assert!(stage.ahead(Lane::Picture) > ms(20_000));
            stage.run(60.);
            assert_eq!(stage.failure, Some(error), "{}", stage.story());
            assert!(stage.position > ms(25_000), "{}", stage.story());
            check(&stage, Lane::Picture, &film[0]);
        }
    }
}

#[test]
fn what_came_with_the_header_plays_even_if_nothing_follows() {
    let mut stage = open(movie(&film(40), FRONT, &[]));
    // This comes at once, before the device can say what it decodes.
    stage.speed = 2e7;
    start(&mut stage);
    stage.until("the first bytes", |stage| stage.received > 0);
    stage.speed = 0.;
    stage.run(1.);
    assert!(stage.first.is_some(), "{}", stage.story());
}

#[test]
fn everything_that_arrived_plays_before_a_silent_server_counts() {
    let film = film(60);
    let mut stage = open(movie(&film, FRONT, &[]));
    stage.speed = 1e6;
    start(&mut stage);
    stage.until("a lot", |stage| stage.received > 4_200_000);
    stage.speed = 0.;
    stage.until("nothing left", |stage| {
        stage.status() == Some(Status::Buffering) && stage.position > Time::ZERO
    });
    // A second has about a quarter of a megabyte.
    assert!(stage.position > ms(15_800), "{}", stage.story());
}

#[test]
fn a_connection_that_comes_back_in_time_costs_nothing() {
    let film = film(60);
    let server = Server::new(matroska(&film, INDEXED));
    let mut stage = through(move |fetch, now| {
        let gone = Duration::from_secs(1010)..Duration::from_secs(1025);
        if gone.contains(&now) {
            Reply::default()
        } else {
            server.answer(fetch)
        }
    });
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(stage.stalls, 1, "{}", stage.story());
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 1440);
}

#[test]
fn a_file_that_nobody_can_open_fails_at_once() {
    for (status, error) in [
        (404, Error::Http(404)),
        (403, Error::Http(403)),
        (0, Error::Network),
    ] {
        let mut stage = through(move |_, _| Reply::status(status));
        start(&mut stage);
        stage.run(10.);
        assert_eq!(stage.failure, Some(error), "{}", stage.story());
    }
    let mut stage = through(|_, _| Reply {
        silent: true,
        ..Reply::default()
    });
    start(&mut stage);
    stage.run(120.);
    assert_eq!(stage.failure, Some(Error::Timeout), "{}", stage.story());
}

/// Leave out what begins in a stretch of time.
fn cut_out(strip: &mut Strip, from: i64, until: i64) {
    let within = from * SCALE..until * SCALE;
    strip.shots.retain(|shot| !within.contains(&shot.at));
}

#[test]
fn pictures_of_absurd_sizes_are_sorted_as_well() {
    let film = [pictures(4, true, |_| 200), pictures(4, true, |_| 200)];
    let mut bytes = matroska(&film, INDEXED);
    for size in [640_u64, 360] {
        let size = size.to_be_bytes();
        while let Some(at) = bytes.windows(8).position(|bytes| bytes == size) {
            bytes[at..at + 8].copy_from_slice(&u64::from(u32::MAX).to_be_bytes());
        }
    }
    let mut stage = open(bytes);
    start(&mut stage);
    play_to_the_end(&mut stage);
}

#[test]
fn a_hole_in_everything_is_stepped_over() {
    let mut film = film(20);
    for strip in &mut film {
        cut_out(strip, 5, 9);
    }
    for length in [true, false] {
        let mark = Shelfmark { length, ..INDEXED };
        let mut stage = open(matroska(&film, mark));
        // They do not end at the same moment.
        stage.holes = Lane::ALL.map(|lane| (lane, ms(4_900), ms(5_100))).to_vec();
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 24 * 16);
        let took = stage.now - Duration::from_secs(1000);
        assert!(took < Duration::from_secs(18), "{}", stage.story());
        // Somebody who goes there is behind it as well.
        stage.seek(ms(6_000));
        stage.send(Input::Play);
        stage.until("playback", playing);
        assert!(stage.position >= ms(8_900), "{:?}", stage.position);
    }
}

#[test]
fn a_long_hole_leads_past_the_end_that_the_file_names() {
    let mut film = film(20);
    for shot in film.iter_mut().flat_map(|strip| &mut strip.shots) {
        if shot.at >= 10 * SCALE {
            shot.at += 100 * SCALE;
        }
    }
    let mut bytes = matroska(&film, INDEXED);
    // The header says that everything lasts for twelve seconds.
    let name = [0x44, 0x89, 1, 0, 0, 0, 0, 0, 0, 8];
    let at = bytes.windows(10).position(|bytes| bytes == name).unwrap() + 10;
    bytes[at..at + 8].copy_from_slice(&12_000_f64.to_be_bytes());
    let mut stage = open(bytes);
    stage.holes = Lane::ALL.map(|lane| (lane, ms(9_900), ms(10_100))).to_vec();
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 24 * 20);
    let took = stage.now - Duration::from_secs(1000);
    assert!(took < Duration::from_secs(23), "{}", stage.story());
    assert!(stage.position.is_near(ms(120_000), ms(50)));
}

#[test]
fn a_picture_without_a_length_stays_until_the_next_one() {
    let mut film = film(20);
    cut_out(&mut film[0], 5, 9);
    let mark = Shelfmark {
        lasting: false,
        ..INDEXED
    };
    let mut stage = open(matroska(&film, mark));
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 24 * 16);
    assert_eq!(check(&stage, Lane::Sound, &film[1]), film[1].shots.len());
}

/// Pictures that are shown for so many milliseconds each. Seven lie between two others and
/// refer to them, in layers.
fn slides(lengths: &[i64]) -> Strip {
    let mut strip = pictures(1, false, |_| 3_000);
    let shot = strip.shots[1].clone();
    strip.shots.clear();
    let starts = lengths.iter().scan(0, |at, lasts| {
        let start = *at;
        *at += lasts * SCALE / 1000;
        Some(start)
    });
    let starts: Vec<_> = starts.collect();
    let mut order = vec![0];
    for group in (1..lengths.len()).collect::<Vec<_>>().chunks(8) {
        let layers = [7, 3, 1, 0, 2, 5, 4, 6].into_iter();
        order.extend(layers.filter_map(|place| group.get(place)));
    }
    for number in order {
        let mut shot = shot.clone();
        (shot.at, shot.lasts) = (starts[number], lengths[number] * SCALE / 1000);
        shot.key = number % 8 == 0;
        shot.bytes[..8].copy_from_slice(&number.to_be_bytes());
        strip.shots.push(shot);
    }
    strip
}

#[test]
fn a_slide_stays_until_the_next_one() {
    let mut pauses = vec![40; 200];
    for (pause, length) in [(20, 700), (57, 5_000), (150, 2_500)] {
        pauses[pause] = length;
    }
    for lengths in [vec![3_000; 12], vec![500; 50], pauses] {
        let film = slides(&lengths);
        // Matroska does not say how long the last one lasts.
        let whole = lengths[1..].iter().sum::<i64>() as u64;
        let whole = Duration::from_millis(whole);
        let alone = std::slice::from_ref(&film);
        for bytes in all(alone) {
            // A slow network gives them away one by one.
            for speed in [5_000_000., 4_000.] {
                let mut stage = open(bytes.clone());
                stage.speed = speed;
                start(&mut stage);
                stage.until("playback", playing);
                let since = stage.now;
                play_to_the_end(&mut stage);
                let shown = check(&stage, Lane::Picture, &film);
                assert_eq!(shown, lengths.len(), "{}", stage.story());
                let took = stage.now - since;
                assert!(took >= whole, "{took:?} of {whole:?}: {}", stage.story());
            }
        }
    }
}

#[test]
fn slides_begin_soon_if_the_header_tells_their_order() {
    let mut film = [slides(&[4_000; 60]), sound(240, 2, "eng", 300)];
    for shot in &mut film[0].shots {
        shot.bytes.resize(50_000, 1);
    }
    let mark = Shelfmark {
        lasting: false,
        ..INDEXED
    };
    for (order, most) in [(true, 3_000), (false, 6_000)] {
        let mut stage = open(matroska(&film, Shelfmark { order, ..mark }));
        stage.speed = 1_000_000.;
        start(&mut stage);
        stage.until("playback", playing);
        let took = stage.now - Duration::from_secs(1000);
        assert!(
            took < Duration::from_millis(most),
            "{order} {took:?} {}",
            stage.story()
        );
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 60);
    }
}

#[test]
fn a_group_of_pictures_can_last_for_longer_than_what_is_loaded_ahead() {
    let mut film = [slides(&[4_000; 40])];
    let mark = Shelfmark {
        lasting: false,
        ..INDEXED
    };
    let mut bytes = matroska(&film, mark);
    // Every number for a time counts twice as much.
    let [once, twice] = [1_000_000_u64, 2_000_000].map(u64::to_be_bytes);
    let at = bytes.windows(8).position(|bytes| bytes == once).unwrap();
    bytes[at..at + 8].copy_from_slice(&twice);
    for shot in &mut film[0].shots {
        (shot.at, shot.lasts) = (shot.at * 2, shot.lasts * 2);
    }
    let mut stage = open(bytes);
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 40);
}

#[test]
fn a_picture_that_others_need_comes_long_before_it_is_shown() {
    // The first picture of a group is presented 48 seconds later than the second one.
    let mut film = [slides(&[6_000; 40]), sound(240, 2, "eng", 300)];
    for shot in &mut film[0].shots {
        shot.bytes.resize(100_000, 1);
    }
    let cut = Cut {
        front: true,
        turn: SCALE,
    };
    let mut stage = open(movie(&film, cut, &[]));
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 40);
    let requests = stage.requests.len();
    assert!(requests < 40, "{requests}: {}", stage.story());
}

#[test]
fn pictures_with_pauses_between_them_are_all_there_after_a_step_back() {
    // The header says 40 ms, and the pictures come whenever something moved.
    let mut strip = pictures(4, false, |_| 200_000);
    let mut at = 0;
    for (number, shot) in strip.shots.iter_mut().enumerate() {
        (shot.at, shot.lasts) = (at, 40 * SCALE / 1000);
        at += [40, 110, 40, 135, 40, 700, 40][number % 7] * SCALE / 1000;
    }
    let mut film = [strip, sound(16, 2, "eng", 300)];
    let bytes = matroska(&film, INDEXED);
    last_until_the_next(&mut film[0]);
    for (first, then) in [(9., 1_000), (3., 6_000), (0.5, 0), (9., 7_310)] {
        let mut stage = open(bytes.clone());
        stage.speed = 5_000_000.;
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(first);
        stage.seek(ms(then));
        stage.until("playback", playing);
        stage.run(1.);
        stage.seek(ms(then / 2));
        play_to_the_end(&mut stage);
        // Nothing of this has to be loaded again.
        let requests = stage.requests.len();
        for to in [8_000, 100, 4_000] {
            stage.seek(ms(to));
            stage.until("playback", playing);
            stage.run(1.);
        }
        play_to_the_end(&mut stage);
        assert_eq!(stage.requests.len(), requests, "{}", stage.story());
        assert!(check(&stage, Lane::Picture, &film[0]) > 50);
    }
}

#[test]
fn one_output_plays_on_while_the_other_one_has_nothing() {
    for lane in Lane::ALL {
        let mut film = film(20);
        cut_out(&mut film[lane as usize], 5, 9);
        let mut stage = open(matroska(&film, INDEXED));
        stage.holes = vec![(lane, ms(4_900), ms(9_100))];
        start(&mut stage);
        play_to_the_end(&mut stage);
        let took = stage.now - Duration::from_secs(1000);
        assert!(took >= Duration::from_secs(20), "{}", stage.story());
        let pictures = check(&stage, Lane::Picture, &film[0]);
        assert_eq!(pictures, film[0].shots.len());
        assert_eq!(check(&stage, Lane::Sound, &film[1]), film[1].shots.len());
    }
}

#[test]
fn a_film_goes_on_until_its_longer_track_ends() {
    let [pictures, _] = film(20);
    let film = [pictures, sound(12, 2, "eng", 300)];
    for bytes in all(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 480);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

#[test]
fn a_device_that_lacks_a_decoder_leaves_the_film_to_others() {
    let film = film(4);
    let bytes = movie(&film, FRONT, &[]);
    let nothing: fn(&str) -> bool = |_| false;
    for decodes in [
        |mime: &str| mime.starts_with("audio"),
        |mime: &str| mime.starts_with("video"),
        nothing,
    ] {
        let mut stage = open(bytes.clone());
        stage.decodes = decodes;
        start(&mut stage);
        stage.run(1.);
        assert!(declined(&stage), "{}", stage.story());
        assert!(stage.first.is_none());
    }
    // Without any sound there is none to miss.
    let mut stage = open(movie(&film[..1], FRONT, &[]));
    stage.decodes = |mime| mime.starts_with("video");
    start(&mut stage);
    play_to_the_end(&mut stage);
}

#[test]
fn what_is_no_film_goes_to_whoever_plays_it() {
    let hls = "\u{feff}#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\na.ts\n";
    let dash = "<?xml version=\"1.0\"?>\n<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\"/>";
    for manifest in [hls, dash] {
        let mut stage = open(manifest.as_bytes().to_vec());
        start(&mut stage);
        stage.run(1.);
        assert_eq!(stage.kind, Some(Source::Stream), "{}", stage.story());
    }
    let channels = "#EXTM3U\n#EXTINF:-1,One\nhttp://a.test/1\n";
    let page = "<html><body>Please sign in</body></html>";
    for other in [channels, page, "x", "\0\0\0\x18ftypisom\0\0\0\0"] {
        let mut stage = open(other.as_bytes().to_vec());
        start(&mut stage);
        stage.run(1.);
        assert!(declined(&stage), "{other} {}", stage.story());
    }
}

#[test]
fn a_film_tells_what_it_is() {
    let cover = [&b"\xff\xd8\xff"[..], &[7; 300_000]].concat();
    let extra = label("Night", &[(0, "One"), (12, "Two")], &cover);
    let film = film(20);
    for cut in [FRONT, BACK] {
        let mut stage = open(movie(&film, cut, &extra));
        start(&mut stage);
        play_to_the_end(&mut stage);
        let about = stage.news.iter().find_map(|(_, news)| match news {
            News::About { tags, chapters } => Some((tags, chapters)),
            _ => None,
        });
        let (tags, chapters) = about.expect("something about it");
        assert_eq!(tags[..], [("title", "Night".to_owned())]);
        let chapters = chapters.iter().map(|c| (&*c.title, c.start, c.end));
        let chapters: Vec<_> = chapters.collect();
        assert_eq!(chapters[0], ("One", 0., 12.));
        assert_eq!((chapters[1].0, chapters[1].1), ("Two", 12.));
        let covers = stage.news.iter().filter_map(|(_, news)| match news {
            News::Cover(cover) => cover.bytes(),
            _ => None,
        });
        assert_eq!(covers.collect::<Vec<_>>(), [&cover[..]]);
        assert_eq!(stage.twice(), 0, "{}", stage.story());
    }
}

#[test]
fn a_viewer_in_a_hurry_gets_more_in_advance() {
    let film = film(100);
    for bytes in all(&film) {
        let mut stage = open(bytes);
        stage.speed = 10_000_000.;
        start(&mut stage);
        stage.hurry(4.);
        stage.until("playback", playing);
        stage.run(4.);
        assert!(stage.ahead(Lane::Picture) >= ms(75_000).min(ms(99_000) - stage.position));
        play_to_the_end(&mut stage);
        assert!(stage.now < Duration::from_secs(1027), "{}", stage.story());
        assert_eq!(stage.stalls, 1, "{}", stage.story());
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 2400);
    }
}

#[test]
fn a_paused_film_loads_and_shows_its_first_picture() {
    for bytes in all(&film(60)) {
        let mut stage = open(bytes);
        stage.send(Input::Tick);
        stage.run(5.);
        assert_eq!(stage.statuses(), [Status::Paused]);
        assert_eq!(stage.next_picture(), Some(Time::ZERO));
        assert!(stage.ahead(Lane::Picture) >= ms(29_000));
        let received = stage.received;
        stage.run(20.);
        assert_eq!(stage.received, received);
        stage.send(Input::Play);
        assert_eq!(stage.status(), Some(Status::Playing));
        assert_eq!(stage.stalls, 0);
    }
}

#[test]
fn a_film_begins_where_the_viewer_wants() {
    for bytes in all(&film(100)) {
        let size = bytes.len() as u64;
        let mut stage = open(bytes);
        stage.send(Input::Seek {
            to: ms(70_000),
            held: &[],
        });
        start(&mut stage);
        stage.until("playback", playing);
        assert!(stage.position.is_near(ms(70_000), ms(50)));
        // Nothing of the beginning, except what came with the header.
        assert!(stage.received < size / 8, "{}", stage.story());
        play_to_the_end(&mut stage);
    }
}

/// The pictures of the last preview.
fn preview<F: Feed>(stage: &Stage<F>) -> Option<&[crate::playback::Packet]> {
    let last = stage.news.iter().rev().find_map(|(_, news)| match news {
        News::Preview(preview) => Some(preview),
        _ => None,
    });
    match last? {
        Some(Preview::Frames(packets)) => Some(packets),
        other => panic!("{other:?}"),
    }
}

/// Whether the last preview ends with the picture at a moment.
fn previews(stage: &Stage<Film>, at: Time) -> bool {
    let last = preview(stage).and_then(|packets| packets.last());
    last.is_some_and(|last| last.present <= at && at < last.present + last.duration)
}

fn previews_told(stage: &Stage<Film>) -> usize {
    let told = stage.news.iter();
    told.filter(|(_, news)| matches!(news, News::Preview(_)))
        .count()
}

/// A film on this device.
fn nearby(bytes: Vec<u8>) -> Stage<Film> {
    let server = Server::new(bytes);
    let mut near = Film::new("file:///film.mp4", true, false);
    near.alone();
    let mut stage = Stage::new(near, move |fetch: &Fetch, _| server.answer(fetch));
    (stage.delay, stage.speed) = (Duration::from_millis(1), 1e9);
    stage
}

#[test]
fn a_preview_begins_with_the_key_picture() {
    for bytes in files(&film(100)) {
        let mut stage = nearby(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(0.1);
        let at = ms(62_500);
        stage.send(Input::Preview(Some(at)));
        let asked = stage.now;
        stage.until("a preview", |stage| preview(stage).is_some());
        let key = preview(&stage).unwrap();
        assert!(key.len() == 1 && key[0].key && key[0].present < at);
        assert!(stage.now - asked < Duration::from_millis(20));
        stage.until("the exact one", |stage| previews(stage, at));
        // It is close enough to that one until the viewer stays.
        let told = previews_told(&stage);
        stage.send(Input::Preview(Some(ms(62_300))));
        stage.run(0.05);
        assert_eq!(previews_told(&stage), told);
        stage.until("the next one", |stage| previews(stage, ms(62_300)));
    }
}

#[test]
fn who_goes_back_to_the_key_picture_sees_it_again() {
    for bytes in files(&film(100)) {
        let mut stage = nearby(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.send(Input::Preview(Some(ms(62_500))));
        stage.until("a preview", |stage| preview(stage).is_some());
        let key = preview(&stage).unwrap()[0].present;
        stage.until("the exact one", |stage| previews(stage, ms(62_500)));
        stage.send(Input::Preview(Some(key + ms(60))));
        stage.run(0.5);
        let shown = preview(&stage).unwrap().last().unwrap().present;
        assert!(shown - key <= ms(60), "{shown:?} {key:?}");
    }
}

#[test]
fn a_moment_that_the_viewer_left_holds_up_no_other_one() {
    for bytes in files(&film(100)) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(20.);
        stage.speed = 40_000.;
        stage.send(Input::Preview(Some(ms(62_900))));
        stage.until("a preview", |stage| preview(stage).is_some());
        let told = stage.news.len();
        stage.send(Input::Preview(Some(ms(82_900))));
        stage.until("the last one", |stage| previews(stage, ms(82_900)));
        let mut later = stage.news[told..].iter();
        let left = later.any(|(_, news)| match news {
            News::Preview(Some(Preview::Frames(packets))) => packets[0].present < ms(70_000),
            _ => false,
        });
        assert!(!left, "{}", stage.story());
    }
}

#[test]
fn someone_who_never_stops_sees_pictures_too() {
    for bytes in files(&film(100)) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(8.);
        // Faster than the server answers.
        for step in 0..100 {
            stage.send(Input::Preview(Some(ms(40_000 + step * 500))));
            stage.run(0.01);
        }
        assert!(previews_told(&stage) >= 3, "{}", stage.story());
        stage.until("the last one", |stage| previews(stage, ms(89_500)));
    }
}

#[test]
fn a_question_for_a_thumbnail_has_one_answer_and_the_last_one_counts() {
    let answered = |stage: &mut Stage<Film>, at: Time| {
        let told = previews_told(stage);
        stage.send(Input::Thumbnail(at));
        stage.until("a thumbnail", |stage| previews_told(stage) > told);
        assert!(previews(stage, at), "{at:?} {}", stage.story());
        stage.run(0.5);
        assert_eq!(previews_told(stage), told + 1, "{at:?}");
    };
    for bytes in all(&film(100)) {
        for mut stage in [open(bytes.clone()), nearby(bytes)] {
            // Somebody can ask before the film is open.
            stage.send(Input::Thumbnail(ms(62_500)));
            start(&mut stage);
            stage.until("a thumbnail", |stage| preview(stage).is_some());
            assert!(previews(&stage, ms(62_500)));
            stage.until("playback", playing);
            // The next one can be close to it, or the same.
            for at in [62_500, 62_490, 62_300, 60_000, 60_010, 82_900] {
                answered(&mut stage, ms(at));
            }
            let told = previews_told(&stage);
            stage.send(Input::Thumbnail(ms(75_000)));
            answered(&mut stage, ms(90_300));
            assert_eq!(previews_told(&stage), told + 1);
        }
    }
}

#[test]
fn nobody_can_point_at_one_picture_of_a_long_film() {
    // One key picture every five seconds, for two hours.
    let mut long = pictures(7_200, false, |_| 40);
    for (at, shot) in long.shots.iter_mut().enumerate() {
        shot.key = at % 120 == 0;
    }
    let mut stage = nearby(movie(&[long], FRONT, &[]));
    start(&mut stage);
    stage.until("playback", playing);
    stage.send(Input::Preview(Some(ms(3_604_000))));
    stage.run(1.);
    assert_eq!(previews_told(&stage), 1);
    let packets = preview(&stage).unwrap();
    assert!(packets.len() == 1 && packets[0].present.is_near(ms(3_600_000), ms(1)));
}

#[test]
fn a_preview_has_the_picture_at_that_moment_and_what_it_refers_to() {
    let film = film(100);
    for bytes in all(&film) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        for (at, count) in [(60 * SCALE, 1), (62 * SCALE + SCALE / 2 + 5, 14), (0, 1)] {
            stage.news.retain(|(_, n)| !matches!(n, News::Preview(_)));
            stage.send(Input::Preview(Some(time(at))));
            stage.until("a preview", |stage| previews(stage, time(at)));
            let packets = preview(&stage).unwrap();
            assert!(packets[0].key && packets[0].fresh);
            assert!(packets[1..].iter().all(|packet| !packet.fresh));
            let last = packets.last().unwrap();
            let expected = time(at / FRAME * FRAME);
            assert!(last.present.is_near(expected, ms(1)), "{last:?}");
            assert!(packets.len() <= count, "{} {count}", packets.len());
            let order = packets.windows(2).all(|p| p[0].decode <= p[1].decode);
            assert!(order);
        }
        // Someone who moves along the timeline gets the last one.
        let before = stage.news.len();
        for second in 70..90 {
            stage.send(Input::Preview(Some(ms(second * 1000 + 500))));
            stage.run(0.02);
        }
        stage.run(1.5);
        let last = preview(&stage).unwrap().last().unwrap().present;
        assert!(last.is_near(ms(89_500), ms(1)), "{last:?}");
        let answers = stage.news[before..].iter();
        let answers = answers.filter(|(_, news)| matches!(news, News::Preview(_)));
        assert!(answers.count() <= 20);
        // Nobody wants one any more.
        stage.send(Input::Preview(Some(ms(5_000))));
        stage.send(Input::Preview(None));
        let count = stage.news.len();
        stage.run(1.);
        assert!(stage.news.len() == count, "{}", stage.story());
        play_to_the_end(&mut stage);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 2400);
    }
}

#[test]
fn a_preview_waits_for_playback() {
    let film = film(100);
    for bytes in all(&film) {
        let mut stage = open(bytes);
        // The network is hardly faster than the film.
        stage.speed = 330_000.;
        start(&mut stage);
        stage.until("the offer", |stage| !stage.news.is_empty());
        stage.send(Input::Preview(Some(ms(80_000))));
        stage.until("playback", playing);
        let asked = |stage: &Stage<Film>| {
            let mut requests = stage.requests.iter();
            requests.any(|(_, fetch)| fetch.reason == Reason::Preview)
        };
        assert!(!asked(&stage), "{}", stage.story());
        stage.until("a preview", |stage| preview(stage).is_some());
        assert!(stage.ahead(Lane::Picture) > ms(5_000));
        assert_eq!(stage.stalls, 0);
    }
}

#[test]
fn a_preview_of_what_was_loaded_takes_no_request() {
    let film = [pictures(30, true, |_| 200_000), sound(30, 2, "eng", 300)];
    for bytes in all(&film) {
        let mut stage = open(bytes);
        stage.speed = 50_000_000.;
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(5.);
        let before = stage.requests.len();
        stage.send(Input::Preview(Some(ms(12_300))));
        let answered = |stage: &Stage<Film>| {
            let mut news = stage.news.iter();
            news.any(|(_, news)| matches!(news, News::Preview(Some(_))))
        };
        stage.until("a preview", answered);
        let requests = stage.requests[before..].iter();
        let looks = requests.filter(|(_, fetch)| fetch.reason == Reason::Preview);
        assert_eq!(looks.count(), 0, "{}", stage.story());
    }
}

#[test]
fn a_refused_preview_keeps_both_subtitle_tracks_running() {
    let mut film = film(100).to_vec();
    film.push(texts(&[(0, 20_000, "One")], "eng"));
    film.push(texts(&[(0, 20_000, "Zwei")], "deu"));
    let server = Server::new(movie(&film, FRONT, &[]));
    let mut stage = through(move |fetch, _| {
        if fetch.reason == Reason::Preview {
            Reply::status(404)
        } else {
            server.answer(fetch)
        }
    });
    start(&mut stage);
    stage.until("playback", playing);
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    stage.send(Input::SecondSubtitle {
        choice: Some(1),
        delay: Time::ZERO,
    });
    stage.send(Input::Preview(Some(ms(80_000))));
    stage.until("missing preview", |s| {
        s.news.iter().any(|(_, n)| matches!(n, News::Preview(None)))
    });
    assert!(
        stage
            .requests
            .iter()
            .any(|(_, f)| f.reason == Reason::Preview)
    );
    for line in ["One", "Zwei"] {
        assert!(
            stage
                .cues
                .iter()
                .any(|(_, _, batch)| batch.iter().flatten().any(|c| c.text == line))
        );
    }
    assert_eq!(stage.failure, None);
}

#[test]
fn a_preview_of_what_a_file_lacks_is_answered() {
    let film = film(100);
    let [front, _, matroska] = files(&film);
    for bytes in [front, matroska] {
        let server = Server {
            claims: Some(bytes.len() as u64),
            ..Server::new(bytes[..bytes.len() / 2].to_vec())
        };
        let mut stage = serve(server);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(5.);
        stage.send(Input::Preview(Some(ms(80_000))));
        let answer = |(_, news): &(Duration, News)| matches!(news, News::Preview(_));
        stage.until("an answer", |stage| stage.news.iter().any(answer));
        play_to_the_end(&mut stage);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

#[test]
fn a_preview_of_many_or_large_pictures_shows_an_earlier_one() {
    // One key picture for all of it.
    let mut long = pictures(5, false, |_| 5_000);
    for shot in &mut long.shots[1..] {
        shot.key = false;
    }
    let large = pictures(5, false, |_| 400_000);
    for (strip, most) in [(long, 90), (large, 7)] {
        for bytes in all(&[strip]) {
            let mut stage = open(bytes);
            stage.speed = 1e9;
            start(&mut stage);
            stage.until("playback", playing);
            stage.send(Input::Preview(Some(ms(4_900))));
            stage.until("a preview", |stage| preview(stage).is_some());
            stage.run(0.5);
            let packets = preview(&stage).unwrap();
            assert!(packets[0].key && packets.len() <= most, "{}", packets.len());
            assert!(packets.len() > most / 2, "{}", packets.len());
        }
    }
    // Without a picture there is none.
    let mut stage = open(movie(&film(4)[1..], FRONT, &[]));
    start(&mut stage);
    stage.until("playback", playing);
    stage.send(Input::Preview(Some(ms(1_000))));
    let (_, last) = stage.news.last().unwrap();
    assert_eq!(*last, News::Preview(None));
}

#[test]
fn a_film_on_this_device_opens_at_once() {
    for bytes in all(&film(60)) {
        let mut stage = nearby(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        let since = stage.now - Duration::from_secs(1000);
        assert!(since < Duration::from_millis(80), "{}", stage.story());
        stage.seek(ms(50_000));
        stage.until("playback", playing);
        play_to_the_end(&mut stage);
    }
}

#[test]
fn a_preview_of_a_film_on_this_device_comes_at_once() {
    for bytes in all(&film(60)) {
        let mut stage = nearby(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(0.1);
        for at in [ms(50_010), ms(1_200), ms(59_990)] {
            stage.news.clear();
            stage.send(Input::Preview(Some(at)));
            let asked = stage.now;
            stage.until("a preview", |stage| preview(stage).is_some());
            assert!(stage.now - asked < Duration::from_millis(20), "{at:?}");
            stage.until("the exact one", |stage| previews(stage, at));
            assert!(stage.now - asked < Duration::from_millis(160), "{at:?}");
        }
    }
}

#[test]
fn a_picture_on_its_side_says_so() {
    let mut bytes = movie(&film(4), FRONT, &[]);
    let words = |all: [i32; 5]| all.map(i32::to_be_bytes).concat();
    let one = 1 << 16;
    let upright = words([one, 0, 0, 0, one]);
    let at = bytes.windows(20).position(|bytes| bytes == upright);
    let at = at.unwrap();
    bytes[at..at + 20].copy_from_slice(&words([0, one, 0, -one, 0]));
    let mut stage = open(bytes);
    start(&mut stage);
    stage.until("playback", playing);
    stage.send(Input::Preview(Some(ms(1_000))));
    stage.until("a preview", |stage| preview(stage).is_some());
    let first = &preview(&stage).unwrap()[0];
    assert_eq!(first.format.track.rotation, -90);
}

#[test]
fn styled_subtitles_of_a_real_file_are_there() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/ass.mkv");
    let mut stage = open(std::fs::read(root).unwrap());
    start(&mut stage);
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    play_to_the_end(&mut stage);
    let (_, _, cues) = stage.cues.last().unwrap();
    let cues = cues.as_ref().unwrap();
    let texts: Vec<_> = cues.iter().map(|cue| cue.text.as_str()).collect();
    assert_eq!(texts[..2], ["Yellow", "Italic"]);
    assert!(!cues[1].styles.is_empty());
}

#[test]
fn subtitles_that_are_pictures_are_offered_like_others() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
    for (name, codec) in [
        ("sup.mkv", "hdmv_pgs_subtitle"),
        ("dvdsub.mkv", "dvd_subtitle"),
        ("dvbsub.mkv", "dvb_subtitle"),
    ] {
        let mut stage = open(std::fs::read(format!("{root}{name}")).unwrap());
        start(&mut stage);
        stage.until("playback", playing);
        let offer = stage.news.iter().find_map(|(_, news)| match news {
            News::Offer(offer) => Some(offer),
            _ => None,
        });
        let offer = offer.unwrap();
        let subtitles: Vec<_> = offer.subtitles.iter().map(|track| track.codec).collect();
        assert_eq!(subtitles, [codec], "{name}");
    }
}

#[test]
fn a_film_of_large_pictures_does_not_fill_the_memory() {
    let film = [pictures(8, false, |_| 800_000), sound(8, 2, "eng", 300)];
    for bytes in [movie(&film, FRONT, &[]), matroska(&film, INDEXED)] {
        let mut stage = open(bytes);
        stage.speed = 1e9;
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(2.);
        assert!(stage.received < 150 * 1024 * 1024, "{}", stage.received);
        assert!(stage.feed.reads.held() < 16 * 1024 * 1024);
        play_to_the_end(&mut stage);
        assert!(stage.most < 162 * 1024 * 1024, "{}", stage.most);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 192);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

const MIB: u64 = 1024 * 1024;

/// There is so much memory for a film.
fn limit(bytes: u64) -> Input<'static> {
    let memory = Some(Memory::new(bytes));
    Input::Prefer(Preferences {
        memory,
        ..Preferences::default()
    })
}

#[test]
fn a_film_takes_no_more_memory_than_there_is() {
    // About 8 Mbit/s.
    let film = [pictures(90, true, |_| 40_000), sound(90, 2, "eng", 300)];
    let recordings = [transport(&film, 188), program(&film)];
    let files = files(&film).map(|bytes| (bytes, film.to_vec()));
    for (bytes, film) in files.into_iter().chain(recordings) {
        let mut stage = open_alone(bytes);
        stage.speed = 1e8;
        stage.send(limit(12 * MIB));
        start(&mut stage);
        let mut memory = 0;
        for _ in 0..40 {
            stage.run(1.);
            memory = memory.max(stage.memory(&stage.feed.reads.blocks()));
        }
        // The limit is for packets. All that is there because of them comes to little more.
        assert!(memory < 20 * MIB, "{memory} {}", stage.story());
        let first = stage.most;
        assert!(first < 16 * MIB, "{first}");
        assert!(stage.ahead(Lane::Picture) >= ms(6_000), "{}", stage.story());
        // Other players went away.
        stage.send(limit(64 * MIB));
        stage.run(10.);
        assert!(
            stage.ahead(Lane::Picture) >= ms(20_000),
            "{}",
            stage.story()
        );
        assert!(
            stage.most > first && stage.most < 68 * MIB,
            "{}",
            stage.most
        );
        play_to_the_end(&mut stage);
        assert_eq!(stage.stalls, 1, "{}", stage.story());
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 2160);
    }
}

#[test]
fn a_film_takes_hardly_more_memory_than_its_packets() {
    // About 5 Mbit/s. Some pictures are larger than what arrives at once, and a few are larger
    // than a block.
    let size = |n| match n % 48 {
        0 if n % 480 == 0 => 400_000,
        0 => 120_000,
        n => 12_000 + n % 7 * 3_000,
    };
    let film = [pictures(60, true, size), sound(60, 2, "eng", 300)];
    for bytes in all(&film) {
        let mut stage = open(bytes);
        stage.speed = 2_500_000.;
        start(&mut stage);
        stage.until("playback", playing);
        stage.run(9.);
        let mut seen = 0;
        while stage.position < ms(50_000) {
            stage.run(1.);
            let (media, memory) = (stage.media(), stage.memory(&stage.feed.reads.blocks()));
            // Copies of what lies across two blocks would take 11 to 20% more.
            let most = media + media / 40;
            assert!(memory <= most, "{media} {memory} {}", stage.story());
            seen = seen.max(media);
        }
        assert!(seen > 25_000_000, "{seen}");
        play_to_the_end(&mut stage);
        assert_eq!(check(&stage, Lane::Picture, &film[0]), 1440);
    }
}

#[test]
fn what_is_long_over_goes_when_more_comes() {
    for bytes in all(&film(130)) {
        let mut stage = open(bytes);
        start(&mut stage);
        stage.until("playback", playing);
        let mut most = Time::ZERO;
        while stage.position < ms(90_000) {
            stage.run(1.);
            most = most.max(stage.past() + stage.ahead(Lane::Picture));
        }
        // 30 seconds ahead, 25 behind, and what leads to the first picture of these.
        assert!(
            most > ms(50_000) && most < ms(59_000),
            "{most:?} {}",
            stage.story()
        );
    }
}

#[test]
fn a_film_plays_without_a_stop_even_if_there_is_no_memory() {
    let film = film(40);
    for bytes in files(&film) {
        let mut stage = open(bytes);
        stage.send(limit(0));
        start(&mut stage);
        stage.until("playback", playing);
        stage.seek(ms(20_000));
        stage.until("playback", playing);
        stage.seek(Time::ZERO);
        play_to_the_end(&mut stage);
        assert_eq!(stage.failure, None);
        assert!(stage.most < 4 * MIB, "{}", stage.most);
    }
}

#[test]
fn a_film_on_this_device_stays_there() {
    for bytes in files(&film(60)) {
        let server = Server::new(bytes);
        let near = Film::new("file:///film.mp4", true, false);
        let mut stage = Stage::new(near, move |fetch: &Fetch, _| server.answer(fetch));
        (stage.delay, stage.speed) = (Duration::from_millis(1), 1e9);
        stage.send(limit(64 * MIB));
        start(&mut stage);
        let mut ahead = Time::ZERO;
        while stage.status() != Some(Status::Ended) {
            stage.run(1.);
            ahead = ahead.max(stage.ahead(Lane::Picture));
        }
        // A server that is far away gets it to send three times as much in advance.
        assert!(ahead >= ms(5_000) && ahead < ms(12_000), "{ahead:?}");
        assert_eq!(stage.stalls, 1, "{}", stage.story());
    }
}

#[test]
fn real_files_play_to_their_end() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
    for name in [
        "testdata/AV1.mp4",
        "testdata/Clip.mp4",
        "testdata/Deep.mkv",
        "testdata/Tracks.mkv",
        "testdata/Variable.mp4",
        "testdata/ass.mkv",
        "testdata/dvbsub.mkv",
        "testdata/dvdsub.mkv",
        "testdata/karaoke.mkv",
        "testdata/sup.mkv",
        "crates/xvp-core/tests/damaged/samples/film.mp4",
        "crates/xvp-core/tests/damaged/samples/long.avi",
        "crates/xvp-core/tests/damaged/samples/old.avi",
        "crates/xvp-core/tests/damaged/samples/pieces.mp4",
        "crates/xvp-core/tests/damaged/samples/recording.flv",
        "crates/xvp-core/tests/damaged/samples/recording.mkv",
    ] {
        let bytes = std::fs::read(format!("{root}{name}")).expect(name);
        let mut stage = open(bytes);
        // An AVI file starts with the pictures that others refer to.
        stage.holes = vec![(Lane::Picture, Time::ZERO, ms(170))];
        start(&mut stage);
        stage.send(Input::Subtitle {
            choice: Some(0),
            delay: Time::ZERO,
        });
        play_to_the_end(&mut stage);
        assert_eq!(stage.stalls, 1, "{name} {}", stage.story());
        assert!(stage.position > ms(500), "{name} {}", stage.story());
    }
}

#[test]
fn real_recordings_play_to_their_end() {
    for (name, pictures) in [("broadcast.ts", 12), ("disc.mpg", 20)] {
        let mut stage = open_alone(sample(name));
        start(&mut stage);
        play_to_the_end(&mut stage);
        assert_eq!(stage.stalls, 1, "{name} {}", stage.story());
        let shown = stage.stretches(Lane::Picture).iter();
        let shown: usize = shown.map(|stretch| stretch.seen.len()).sum();
        assert_eq!(shown, pictures, "{name} {}", stage.story());
    }
}

/// A viewer who does something else all the time, on a network that fails now and then.
fn wander<F: Feed>(seed: u64, player: F, bytes: Vec<u8>, film: &[Strip]) {
    let mut luck = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut dice = Dice(luck.roll(u64::MAX) | 1);
    let server = Server::new(bytes);
    let mut stage = Stage::new(player, move |fetch: &Fetch, _| match luck.roll(12) {
        0 => Reply::status(503),
        1 => Reply {
            breaks: Some(luck.roll(300_000) as usize),
            ..server.answer(fetch)
        },
        _ => server.answer(fetch),
    });
    stage.speed = [400_000., 2_000_000., 50_000_000.][dice.roll(3) as usize];
    // The pictures come first, if there are any.
    let lanes = &Lane::ALL[usize::from(film[0].kind == studio::Kind::Sound)..];
    let gaps = lanes.iter().zip(film);
    let gaps = gaps.flat_map(|(lane, strip)| holes(strip).into_iter().map(move |h| (*lane, h)));
    let (from, until) = (ms(5), ms(5));
    stage.holes = gaps
        .map(|(lane, hole)| (lane, hole.0 - from, hole.1 + until))
        .collect();
    let end = 21_000;
    stage.send(Input::Tick);
    for _ in 0..25 {
        match dice.roll(12) {
            0..3 => stage.seek(ms(dice.roll(end) as i64)),
            3 => stage.seek(time(dice.roll(480) as i64 * FRAME)),
            4 | 5 => stage.send(Input::Play),
            6 => stage.send(Input::Pause),
            7 => stage.hurry([0.5, 1., 2., 4.][dice.roll(4) as usize]),
            8 => {
                let choice = Some(dice.roll(3) as usize).filter(|choice| *choice < 2);
                let lane = Lane::Sound;
                stage.send(Input::Select { lane, choice });
            }
            9 => {
                let choice = Some(dice.roll(2) as usize).filter(|choice| *choice < 1);
                let delay = ms(dice.roll(4_000) as i64 - 2_000);
                stage.send(Input::Subtitle { choice, delay });
            }
            10 => {
                let at = (dice.roll(4) > 0).then_some(ms(dice.roll(end) as i64));
                stage.send(Input::Preview(at));
            }
            11 => stage.send(limit(dice.roll(3_000_000))),
            _ => (),
        }
        stage.run(dice.roll(2_500) as f64 / 1000.);
    }
    stage.hurry(1.);
    stage.send(Input::Play);
    // If the film is over, it begins again.
    stage.until("playback", |stage| stage.status() != Some(Status::Ended));
    play_to_the_end(&mut stage);
    check(&stage, lanes[0], &film[0]);
}

#[test]
fn a_slow_network_makes_the_clock_wait_for_every_picture() {
    let film = film(30);
    for bytes in all(&film) {
        for rate in [1., 2., 4.] {
            let mut stage = open(bytes.clone());
            stage.speed = 200_000.;
            start(&mut stage);
            stage.hurry(rate);
            play_to_the_end(&mut stage);
            assert_eq!(check(&stage, Lane::Picture, &film[0]), 720);
            assert_eq!(check(&stage, Lane::Sound, &film[1]), film[1].shots.len());
        }
    }
}

/// A film with two languages and a subtitle.
fn rich_film() -> Vec<Strip> {
    let mut film = film(20).to_vec();
    film.push(sound(20, 3, "fra", 300));
    film.push(texts(
        &[(1_000, 5_000, "One"), (12_000, 13_000, "Two")],
        "eng",
    ));
    film
}

#[test]
fn a_restless_viewer_always_gets_a_whole_mp4() {
    let film = rich_film();
    for (seed, cut) in (0..16).zip([FRONT, BACK].into_iter().cycle()) {
        println!("seed {seed}");
        wander(seed, player(), movie(&film, cut, &[]), &film);
    }
}

#[test]
fn a_restless_viewer_always_gets_a_whole_matroska() {
    let film = rich_film();
    for seed in 0..16 {
        println!("seed {seed}");
        let mark = Shelfmark {
            index: seed % 4 != 0,
            length: seed % 4 != 1,
            ..INDEXED
        };
        wander(seed, player(), matroska(&film, mark), &film);
    }
}

#[test]
fn a_restless_viewer_always_gets_a_whole_recording() {
    let film = rich_film();
    for (seed, (bytes, film)) in (0..20).zip(recordings(&film).iter().cycle()) {
        println!("seed {seed}");
        let mut player = player();
        player.alone();
        wander(seed, player, bytes.clone(), film);
    }
}

/// Some files say only when each one begins.
fn last_until_the_next(strip: &mut Strip) {
    let mut times: Vec<_> = strip.shots.iter().map(|shot| shot.at).collect();
    times.sort_unstable();
    for shot in &mut strip.shots {
        let next = times.partition_point(|at| *at <= shot.at);
        shot.lasts = times.get(next).map_or(shot.lasts, |next| next - shot.at);
    }
}

#[test]
fn a_restless_viewer_always_gets_a_whole_oddity() {
    for seed in 0..24 {
        println!("seed {seed}");
        let mut dice = Dice(seed * 77_777 + 1);
        let mut film = oddity(&mut dice, 20);
        let mark = Shelfmark {
            index: dice.roll(4) > 0,
            length: dice.roll(4) > 0,
            lasting: dice.roll(2) > 0,
            order: dice.roll(2) > 0,
        };
        let cut = Cut {
            front: dice.roll(2) > 0,
            turn: [0, SCALE / 10, SCALE / 2, 3 * SCALE][dice.roll(4) as usize],
        };
        let walks = dice.roll(2) == 0;
        let bytes = if walks {
            matroska(&film, mark)
        } else {
            movie(&film, cut, &[])
        };
        // A picture stays until the next one, whatever the file says.
        let lasting = if walks { 1 } else { 3 };
        film[..lasting].iter_mut().for_each(last_until_the_next);
        wander(seed, player(), bytes, &film);
    }
}

/// Play a file that may make no sense, and go somewhere in it. Whatever happens, it comes
/// to an end soon.
fn try_out<F: Feed>(mut stage: Stage<F>, dice: &mut Dice) {
    (stage.sound, stage.speed) = (false, 1e9);
    start(&mut stage);
    stage.send(Input::Subtitle {
        choice: Some(0),
        delay: Time::ZERO,
    });
    stage.run(0.3);
    stage.send(Input::Preview(Some(ms(dice.roll(3_000) as i64))));
    stage.run(0.3);
    stage.seek(ms(dice.roll(4_000) as i64));
    stage.run(4.);
    let status = stage.status();
    let ended = matches!(status, Some(Status::Ended | Status::Failed));
    // The header can say that it lasts for a year.
    let runs = status == Some(Status::Playing);
    assert!(stage.is_over() || ended || runs, "{}", stage.story());
    assert!(stage.requests.len() < 60, "{}", stage.story());
}

/// A small film with everything in it.
fn small_film() -> Vec<Strip> {
    let mut film = vec![pictures(3, true, |_| 200), sound(3, 2, "eng", 60)];
    film.push(texts(&[(500, 2_500, "One")], "eng"));
    film
}

#[test]
fn a_damaged_file_does_no_harm() {
    let film = small_film();
    let mut dice = Dice(0x5eed);
    for bytes in files(&film).into_iter().chain([flv(&film[..2], INDEXED)]) {
        for round in 0..150 {
            let mut bytes = bytes.clone();
            let size = bytes.len() as u64;
            // Most of the damage is where the numbers are.
            let places = if round % 2 == 0 { 400 } else { size };
            for _ in 0..=dice.roll(4) {
                let at = dice.roll(places) as usize;
                let at = if round % 4 == 2 {
                    size as usize - 1 - at
                } else {
                    at
                };
                bytes[at] = [0, 0xff, 0x7f, 1, dice.roll(256) as u8][dice.roll(5) as usize];
            }
            try_out(open(bytes), &mut dice);
        }
    }
}

#[test]
fn a_file_that_ends_anywhere_does_no_harm() {
    let film = small_film();
    let mut dice = Dice(0xca7);
    for bytes in files(&film).into_iter().chain([flv(&film[..2], INDEXED)]) {
        for _ in 0..60 {
            let end = dice.roll(bytes.len() as u64) as usize;
            try_out(open(bytes[..end].to_vec()), &mut dice);
        }
    }
}

#[test]
fn a_damaged_recording_does_no_harm() {
    let mut dice = Dice(0xdeaf);
    for (bytes, _) in recordings(&small_film()) {
        for round in 0..120 {
            let mut bytes = bytes.clone();
            let size = bytes.len() as u64;
            if round % 3 == 0 {
                bytes.truncate(dice.roll(size) as usize);
            } else {
                for _ in 0..=dice.roll(12) {
                    let at = dice.roll(size) as usize;
                    bytes[at] = [0, 0xff, 0x47, 1, dice.roll(256) as u8][dice.roll(5) as usize];
                }
            }
            try_out(open_alone(bytes), &mut dice);
        }
    }
}

/// A small file of another program.
fn sample(name: &str) -> Vec<u8> {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../xvp-core/tests/damaged/samples/"
    );
    std::fs::read(format!("{root}{name}")).expect(name)
}

#[test]
fn damaged_files_of_other_programs_do_no_harm() {
    let mut dice = Dice(0xbad);
    for name in [
        "film.mp4",
        "pieces.mp4",
        "old.avi",
        "long.avi",
        "recording.flv",
        "recording.mkv",
        "broadcast.ts",
        "disc.mpg",
    ] {
        let bytes = sample(name);
        for round in 0..120 {
            let mut bytes = bytes.clone();
            for _ in 0..=dice.roll(4) {
                let at = dice.roll(bytes.len() as u64) as usize;
                bytes[at] = dice.roll(256) as u8;
            }
            // Without another player, more of them are played.
            let alone = round % 2 == 0;
            let stage = if alone {
                open_alone(bytes)
            } else {
                open(bytes)
            };
            try_out(stage, &mut dice);
        }
    }
}
