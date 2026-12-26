//! Watching faster or slower than the media was made for.

use super::*;

/// A film that is longer than what the engine keeps ahead, in milliseconds.
pub(super) const LONG: i64 = 60_000;

/// This film on a connection that carries this many bits in a
/// millisecond.
fn long(speed: u64) -> Host {
    let mut host = Host::new(move |_, _| Ok(speed));
    host.source = manifest().replace("PT20S", "PT60S").into();
    host
}

/// How often playback stopped although the viewer wanted to go on.
fn stops(host: &Host) -> usize {
    let waits = host.status.iter();
    let waits = waits.filter(|status| **status == Status::Buffering);
    waits.count() - 1
}

/// The last quality of the picture.
fn last(host: &Host) -> &str {
    let last = *host.pictures().last().unwrap();
    last.split('/').next().unwrap()
}

/// How far a viewer who has yet to press play lets the output get.
fn stocked(rate: f64) -> Time {
    let mut host = long(60_000);
    host.watch_at(rate);
    host.open();
    while host.now < 30_000 {
        host.step();
    }
    let ends = host.output.values().map(|(end, _)| *end);
    ends.min().unwrap()
}

#[test]
fn someone_who_watches_faster_gets_a_picture_that_still_arrives_in_time() {
    let expected = [
        (3_000, 0.5, "v1080"),
        (3_000, 1.0, "v720"),
        (3_000, 2.0, "v360"),
        (6_000, 1.0, "v1080"),
        (6_000, 2.0, "v720"),
        (6_000, 4.0, "v360"),
    ];
    for (speed, rate, expected) in expected {
        let mut host = long(speed);
        host.watch_at(rate);
        host.play();
        assert_eq!(host.error, None);
        assert_eq!(last(&host), expected, "at {rate}");
        assert_eq!(stops(&host), 0, "at {rate}");
    }
}

#[test]
fn an_engine_that_knows_the_rate_keeps_the_picture_steady() {
    let falls = |knows: bool| {
        let mut host = long(6_000);
        host.rate = 2.0;
        if knows {
            host.watch_at(2.0);
        }
        host.play();
        let height = |path: &&str| path[1..].split('/').next().unwrap().parse::<u32>();
        let heights: Vec<_> = host.pictures().iter().map(height).collect();
        let heights = heights.windows(2);
        heights
            .filter(|pair| pair[1].clone().unwrap() < pair[0].clone().unwrap())
            .count()
    };
    assert_eq!(falls(true), 0);
    assert!(
        falls(false) > 0,
        "it takes more than the connection carries"
    );
}

#[test]
fn quality_follows_a_rate_that_changes_while_it_plays() {
    let mut host = long(6_000);
    host.open();
    host.send(Event::Play);
    host.until(|h| h.position > ms(8_000));
    assert_eq!(last(&host), "v1080");
    host.watch_at(2.0);
    host.until(|h| h.position > ms(14_000));
    assert_eq!(last(&host), "v720");
    host.watch_at(1.0);
    host.until(Host::over);
    assert_eq!(last(&host), "v1080");
    assert_eq!((stops(&host), &host.error), (0, &None));
}

#[test]
fn more_is_kept_ahead_of_someone_who_watches_faster_but_never_without_limit() {
    let expected = [
        (0.25, 16_000),
        (1.0, 16_000),
        (1.5, 24_000),
        (2.0, 32_000),
        (4.0, 32_000),
        (1e9, 32_000),
    ];
    for (rate, end) in expected {
        assert_eq!(stocked(rate), ms(end), "at {rate}");
    }
}

#[test]
fn a_slow_segment_is_given_up_at_once_by_someone_who_would_wait_for_it() {
    // The fifth segment takes four seconds, and six seconds of media are ahead.
    for (rate, patient) in [(1.0, true), (2.0, false)] {
        let slow = "v1080/5";
        let mut host = Host::new(move |path, _| Ok(if path == slow { 2_000 } else { 20_000 }));
        host.open();
        host.send(Event::Play);
        host.until(|h| h.tries.contains_key(slow));
        host.watch_at(rate);
        host.position = ms(2_000);
        host.send(Event::Position(host.position));
        // This is when the engine first judges a download.
        let judged = host.now + 500;
        host.until(|h| h.now == judged);
        let mut under_way = host.kept.values();
        assert_eq!(
            under_way.any(|(path, _)| path == slow),
            patient,
            "at {rate}"
        );
        host.until(Host::over);
        assert_eq!((stops(&host), &host.error), (0, &None), "at {rate}");
    }
}

#[test]
fn someone_who_watches_faster_notices_a_pause_of_the_server_sooner() {
    let busy = Failure::Busy {
        status: 503,
        wait: wait(8_000),
    };
    // Twelve seconds of media are ahead when the server asks for the pause.
    for (rate, plays) in [(1.0, true), (2.0, false)] {
        let mut host = Host::new(move |path, attempt| match (path, attempt) {
            ("v1080/7", 1) => Err(busy),
            _ => Ok(60_000),
        });
        host.watch_at(rate);
        host.play();
        let expected = (!plays).then(|| Error::from(busy));
        assert_eq!((stops(&host), &host.error), (0, &expected), "at {rate}");
    }
}

#[test]
fn a_rate_that_no_viewer_can_want_changes_nothing() {
    let play = |rate: Option<f64>| {
        let mut host = long(6_000);
        host.open();
        host.send(Event::Play);
        host.until(|h| h.position > ms(5_000));
        if let Some(rate) = rate {
            host.send(Event::Rate(rate));
        }
        host.until(Host::over);
        host.commands
    };
    let usual = play(None);
    let odd = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -2.0];
    for rate in odd.into_iter().chain([1.0]) {
        assert_eq!(play(Some(rate)), usual, "{rate}");
    }
    assert_ne!(play(Some(2.0)), usual);
}
