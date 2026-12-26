//! What is different about FLV: only a player that is alone plays it, many files have no
//! index, and all that a player knows is where the next tag begins.

use super::*;
use studio::{Kind, headers};

const PLAIN: Shelfmark = Shelfmark {
    index: false,
    length: false,
    ..INDEXED
};

#[test]
fn a_player_that_is_not_alone_leaves_flv_to_the_other_one() {
    let server = Server::new(flv(&film(5), INDEXED));
    let mut stage = through(move |fetch, _| server.answer(fetch));
    start(&mut stage);
    stage.run(1.);
    assert!(declined(&stage), "{}", stage.story());
    assert_eq!(stage.requests.len(), 1);
}

#[test]
fn a_film_that_says_nothing_about_itself_plays_and_can_be_searched() {
    let film = film(120);
    let bytes = flv(&film, PLAIN);
    for to in [80_000, 30_300, 110_990, 55_555] {
        let mut stage = open(bytes.clone());
        start(&mut stage);
        stage.until("playback", playing);
        // The start, and the end for the length. What follows then plays at once.
        assert!(stage.requests.len() <= 4, "{}", stage.story());
        let end = stage.news.iter().rev().find_map(|(_, news)| match news {
            News::Timeline { end, .. } => Some(*end),
            _ => None,
        });
        assert!(end.unwrap().is_near(ms(120_000), ms(20)), "{end:?}");
        stage.run(3.);
        let (requests, received, since) = (stage.requests.len(), stage.received, stage.now);
        stage.seek(ms(to));
        stage.until("playback", playing);
        // One look finds the place. The film goes on from there, a few seconds early.
        assert!(stage.requests.len() - requests <= 4, "{}", stage.story());
        assert!(stage.received - received < 1_800_000, "{}", stage.story());
        assert!(stage.now - since < Duration::from_millis(450));
        stage.run(3.);
        assert_eq!(stage.twice(), 0, "{}", stage.story());
        play_to_the_end(&mut stage);
        assert!(check(&stage, Lane::Picture, &film[0]) > 250);
        assert!(check(&stage, Lane::Sound, &film[1]) > 500);
    }
}

#[test]
fn a_group_that_lasts_long_is_loaded_once() {
    // Fifteen seconds from one key picture to the next. Which one a viewer needs is only
    // clear when all of that is here.
    let mut film = film(120);
    for (number, shot) in film[0].shots.iter_mut().enumerate() {
        shot.key &= number % 360 == 0;
    }
    for mark in [INDEXED, PLAIN] {
        let bytes = flv(&film, mark);
        for to in [74_000, 44_900] {
            let mut stage = open(bytes.clone());
            stage.seek(ms(to));
            start(&mut stage);
            stage.until("playback", playing);
            stage.run(3.);
            assert_eq!(stage.twice(), 0, "{}", stage.story());
            assert!(check(&stage, Lane::Picture, &film[0]) > 70);
            assert!(check(&stage, Lane::Sound, &film[1]) > 140);
        }
    }
}

#[test]
fn a_server_that_cannot_seek_sends_flv_once() {
    let film = film(20);
    for mark in [INDEXED, PLAIN] {
        let whole = Server {
            whole: true,
            ..Server::new(flv(&film, mark))
        };
        let mut stage = serve(whole.clone());
        start(&mut stage);
        stage.until("playback", playing);
        // Also if the header does not say how long the film is, nobody waits for its end.
        assert!(stage.received < whole.bytes.len() as u64 / 2);
        stage.run(1.);
        stage.seek(ms(15_000));
        play_to_the_end(&mut stage);
        assert!(stage.position.is_near(ms(20_000), ms(50)), "{mark:?}");
        assert_eq!(stage.requests.len(), 1, "{}", stage.story());
        assert!(check(&stage, Lane::Picture, &film[0]) > 130);
        // One without an end is a live stream, and nobody should wait for that.
        let mut stage = serve(Server { shy: true, ..whole });
        start(&mut stage);
        stage.run(1.);
        assert!(declined(&stage), "{}", stage.story());
        assert!(stage.received < 100_000, "{}", stage.story());
    }
}

#[test]
fn a_file_that_was_cut_off_plays_to_the_last_whole_tag() {
    let film = film(40);
    let bytes = flv(&film, INDEXED);
    let half = Server::new(bytes[..bytes.len() / 2].to_vec());
    let claims = Server {
        claims: Some(bytes.len() as u64),
        ..half.clone()
    };
    for server in [half, claims] {
        let mut stage = serve(server);
        start(&mut stage);
        play_to_the_end(&mut stage);
        let shown = stage.stretches(Lane::Picture)[0].seen.len();
        assert!((460..490).contains(&shown), "{shown} {}", stage.story());
        assert!(stage.position < ms(21_000), "{}", stage.story());
    }
}

#[test]
fn a_second_recording_in_the_file_goes_on_with_its_own_headers() {
    let mut film = film(20);
    let size = |n| if n % 24 == 0 { 40_000 } else { 7_000 };
    let second = [pictures(15, true, size), sound(15, 2, "eng", 280)];
    // The first one does not say how many pictures wait for others, and the second does.
    let silent = Shelfmark {
        order: false,
        ..PLAIN
    };
    let bytes = [&flv(&film, silent)[..], &flv(&second, PLAIN)[13..]].concat();
    // The clock goes on 40 ms behind the last tag, which is one with sound. That comes a
    // picture later than its time here says.
    let end = film[1].shots.last().unwrap().at + FRAME;
    let again = end + SCALE * 40 / 1000;
    let headers = headers(&second[0]);
    for (strip, mut more) in film.iter_mut().zip(second) {
        if more.kind == Kind::Picture {
            more.shots[0].bytes.splice(0..0, headers.clone());
        }
        more.shots.iter_mut().for_each(|shot| shot.at += again);
        strip.shots.extend(more.shots);
    }
    let mut stage = open(bytes);
    start(&mut stage);
    play_to_the_end(&mut stage);
    assert_eq!(check(&stage, Lane::Picture, &film[0]), 480 + 360);
    assert_eq!(check(&stage, Lane::Sound, &film[1]), 938 + 704);
    // Nothing in the file says how long both are, so the film grows on the way.
    let mut ends = stage.news.iter().filter_map(|(_, news)| match news {
        News::Timeline { end, .. } => Some(*end),
        _ => None,
    });
    assert!(ends.next().unwrap().is_near(ms(15_000), ms(100)));
    assert!(ends.next_back().unwrap().is_near(ms(35_071), ms(50)));
    for to in [30_000, 5_000, 19_000] {
        stage.seek(ms(to));
        stage.until("playback", playing);
        stage.run(3.);
    }
    assert!(check(&stage, Lane::Picture, &film[0]) > 840 + 3 * 70);
    assert!(check(&stage, Lane::Sound, &film[1]) > 1642 + 3 * 130);
}

#[test]
fn a_restless_viewer_always_gets_a_whole_flv() {
    let film = film(20);
    for seed in 0..16 {
        println!("seed {seed}");
        let mark = Shelfmark {
            index: seed % 3 != 0,
            length: seed % 4 != 1,
            lasting: seed % 5 != 0,
            order: seed % 2 == 0,
        };
        let bytes = flv(&film, mark);
        wander(seed, player_for(&bytes), bytes, &film);
    }
}
