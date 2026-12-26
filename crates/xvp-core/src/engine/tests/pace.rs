//! How much has to be here before the clock runs.

use super::*;
use crate::start::RESERVE;

/// How many segments the output has when the clock begins, on a connection that carries this
/// many bits in a millisecond.
fn ready(speed: u64, rate: f64) -> i64 {
    let mut host = Host::new(move |_, _| Ok(speed));
    host.watch_at(rate);
    host.open();
    host.send(Event::Play);
    host.until(|host| host.running);
    let ends = host.output.values().map(|(end, _)| *end - host.position);
    let has = ends.min().unwrap();
    (has.as_seconds() * 1000.).round() as i64 / SEGMENT
}

#[test]
fn one_segment_is_enough_to_begin_if_the_next_ones_come_in_time() {
    // The cheapest quality takes 528 bits in a millisecond.
    let speeds = [(800, 1.), (20_000, 1.), (20_000, 2.), (2_000, 3.)];
    let ready = speeds.map(|(speed, rate)| ready(speed, rate));
    assert_eq!(ready, [2, 1, 1, 2]);
}

#[test]
fn every_small_answer_can_tell_how_long_the_server_needs() {
    let mut host = Host::new(|_, _| Ok(20_000));
    host.source = master().into();
    host.latency = 400;
    host.open();
    // Every answer lets the engine ask for the next one.
    let steps = [("film", 400), ("v360/list", 300), ("v360/setup", 200)];
    for (path, latency) in steps {
        host.until(|host| host.tries.contains_key(path));
        host.latency = latency - 100;
        // Lists count until all of them is there, which takes a little longer.
        let waits = latency as f64 / 1_000.;
        let known = |host: &Host| host.engine.throughput.usual_wait() - waits;
        host.until(|host| (0. ..0.05).contains(&known(host)));
    }
    assert!(host.pictures().is_empty());
}

#[test]
fn every_segment_of_the_reserve_waits_for_its_answer() {
    let ready = [500, 900].map(|latency| {
        let mut host = Host::new(|_, _| Ok(20_000));
        host.latency = latency;
        host.open();
        host.send(Event::Play);
        host.until(|host| host.running);
        let ends = host.output.values().map(|(end, _)| *end - host.position);
        ends.min().unwrap()
    });
    // The reserve needs more than one segment, which is too slow for half of the speed.
    assert!(ready[0] < RESERVE && ready[1] >= RESERVE, "{ready:?}");
}

#[test]
fn what_an_output_kept_over_a_seek_says_nothing_about_the_network() {
    let speed = std::rc::Rc::new(std::cell::Cell::new(20_000));
    let network = speed.clone();
    let mut host = Host::new(move |_, _| Ok(network.get()));
    host.keeps = true;
    host.open();
    host.send(Event::Play);
    host.until(|host| host.running);
    let ready = |host: &Host| {
        let ends = host.output.values().map(|(end, _)| *end - host.position);
        ends.min().unwrap()
    };
    assert!(ready(&host) < RESERVE);
    // The viewer left the Wi-Fi.
    speed.set(600);
    host.seek(host.position + Timescale::SECONDS.time(1));
    host.until(|host| host.running);
    assert!(ready(&host) >= RESERVE, "{:?}", ready(&host));
}

#[test]
fn what_an_output_kept_far_away_does_not_hold_up_the_start() {
    let mut host = Host::new(|_, _| Ok(20_000));
    host.source = manifest().replace("PT20S", "PT60S").into();
    host.keeps = true;
    host.open();
    host.send(Event::Play);
    host.seek(ms(40_000));
    host.until(|host| host.position > ms(42_000));
    host.seek(ms(10_000));
    let kept = |command: &Command| matches!(command, Command::Flush { keep: Some(_), .. });
    assert!(host.commands.iter().any(kept));
    host.until(|host| host.running);
    let ends = host.output.values().map(|(end, _)| *end - host.position);
    assert!(ends.min().unwrap() < RESERVE);
}

#[test]
fn a_seek_shows_something_soon_and_the_best_picture_after_that() {
    // The first picture after a seek, and how long it took.
    let sought = |speed: u64| {
        let mut host = Host::new(move |_, _| Ok(speed));
        host.source = manifest().replace("PT20S", "PT60S").into();
        host.open();
        host.send(Event::Play);
        host.until(|h| h.pictures().last().is_some_and(|p| p.starts_with("v1080")));
        let (before, began) = (host.pictures().len(), host.now);
        host.seek(ms(40_000));
        host.until(|host| host.running);
        let took = host.now - began;
        host.until(Host::over);
        assert_eq!(host.error, None);
        let pictures = host.pictures()[before..].to_vec();
        assert!(pictures.last().unwrap().starts_with("v1080"));
        (pictures[0].to_owned(), took)
    };
    // The best one takes 1.7 seconds for what the clock needs here, and 0.5 there.
    let (first, took) = sought(6_000);
    assert!(first == "v720/21" && took < 1_000, "{first} {took}");
    let (first, took) = sought(20_000);
    assert!(first == "v1080/21" && took < 1_000, "{first} {took}");
}

#[test]
fn only_a_clock_that_runs_with_a_part_of_a_segment_takes_a_large_one_after_a_seek() {
    for (early, first) in [(false, "v720/7"), (true, "v1080/7")] {
        let mut host = Host::new(|_, _| Ok(12_000));
        let long = |text: String, scale: i64| {
            let duration = |seconds| format!("duration=\"{}\"", scale * seconds);
            text.replace(&duration(2), &duration(6))
        };
        let text = manifest().replace("PT20S", "PT60S");
        host.source = [90_000, 30_000, 12_800].into_iter().fold(text, long).into();
        host.length = 6_000;
        host.open();
        host.send(Event::Play);
        host.until(|h| h.pictures().last().is_some_and(|p| p.starts_with("v1080")));
        if early {
            host.engine.runs();
        }
        let before = host.pictures().len();
        host.seek(ms(40_000));
        host.until(|host| host.pictures().len() > before);
        assert_eq!(host.pictures()[before], first);
    }
}

#[test]
fn the_list_of_a_quality_that_comes_sooner_is_worth_a_moment() {
    let speed = std::rc::Rc::new(std::cell::Cell::new(20_000));
    let network = speed.clone();
    let mut host = Host::new(move |_, _| Ok(network.get()));
    host.source = master().into();
    host.open();
    host.send(Event::Play);
    let best = |host: &Host| {
        host.pictures()
            .iter()
            .filter(|p| p.starts_with("v1080"))
            .count()
    };
    host.until(|host| best(host) == 1);
    speed.set(6_000);
    host.until(|host| best(host) == 3);
    // Nobody has needed the quality between so far.
    assert!(!host.tries.contains_key("v720/list"));
    let before = host.pictures().len();
    host.seek(ms(16_000));
    host.until(|host| host.running);
    assert_eq!(host.pictures()[before], "v720/9");
}

#[test]
fn a_slow_answer_with_a_fast_body_is_waited_for() {
    let mut host = Host::new(|_, _| Ok(14_000));
    host.source = manifest().replace("PT20S", "PT60S").into();
    host.open();
    host.send(Event::Play);
    host.until(|h| h.pictures().last().is_some_and(|p| p.starts_with("v1080")));
    let before = host.pictures().len();
    host.latency = 5_000;
    host.seek(ms(40_000));
    host.until(|host| host.pictures().len() > before);
    assert_eq!(host.pictures()[before], "v1080/21");
    assert_eq!(
        host.tries
            .keys()
            .filter(|path| path.ends_with("/21"))
            .count(),
        2
    );
}

#[test]
fn a_viewer_can_only_need_a_segment_soon_with_little_in_front_of_it() {
    for (speed, rate) in [(3_000, 1.), (6_000, 2.)] {
        let mut host = Host::new(move |_, _| Ok(speed));
        host.watch_at(rate);
        host.open();
        host.send(Event::Play);
        let mut seen = [0; 2];
        while host.position < ms(9_000) {
            host.step();
            let coming = host.commands.iter().filter_map(|command| match command {
                Command::Fetch {
                    id,
                    purpose: Purpose::Segment { track, .. },
                    ..
                } => Some((*id, *track)),
                _ => None,
            });
            let coming = coming.filter(|(id, _)| host.transfers.iter().any(|t| t.id == *id));
            for (id, track) in coming {
                let ahead = (host.output[&track].0 - host.engine.position).as_seconds() / rate;
                let soon = ahead < RESERVE.as_seconds();
                assert_eq!(host.engine.hurries(id), soon, "{track:?} {ahead}");
                seen[usize::from(soon)] += 1;
            }
        }
        assert!(seen.iter().all(|count| *count > 0), "{seen:?}");
        assert!(!host.engine.hurries(RequestId::from_host(9_999)));
    }
}

#[test]
fn a_host_that_began_on_its_own_gets_no_credit_after_that() {
    let ready = |early: bool| {
        let mut host = Host::new(|_, _| Ok(20_000));
        host.open();
        host.send(Event::Play);
        // The first segments are on their way.
        host.until(|host| !host.output.is_empty());
        if early {
            host.engine.runs();
        }
        host.until(|host| host.running);
        let ends = host.output.values().map(|(end, _)| *end - host.position);
        ends.min().unwrap()
    };
    assert!(ready(false) < RESERVE && ready(true) >= RESERVE);
}

/// What an engine knows that played on a connection of this many bits in a millisecond.
fn known(speed: u32) -> Throughput {
    let mut known = Throughput::default();
    known.observe_answer(speed * 125, wait(1_020), wait(20));
    known.hand_on()
}

#[test]
fn a_film_that_follows_another_one_begins_in_a_quality_that_fits() {
    for source in [manifest(), master()] {
        let first = |known: Option<Throughput>, speed: u64| {
            let mut host = Host::new(move |_, _| Ok(speed));
            host.source = source.into();
            if let Some(known) = known {
                host.engine.expect(known);
            }
            host.open();
            host.until(|host| host.pictures().len() == 2);
            host.pictures().join(" ")
        };
        assert_eq!(first(Some(known(20_000)), 20_000), "v1080/1 v1080/2");
        // The best one would take more than a second for what the clock needs.
        assert_eq!(first(Some(known(8_000)), 8_000), "v720/1 v720/2");
        assert_eq!(first(Some(known(2_000)), 2_000), "v360/1 v360/2");
        assert_eq!(first(None, 20_000), "v360/1 v360/2");
    }
}

#[test]
fn a_film_that_follows_another_one_reads_only_the_list_that_it_needs() {
    let mut host = Host::new(|_, _| Ok(20_000));
    host.source = master().into();
    host.engine.expect(known(20_000));
    host.play();
    let lists = host.tries.keys().filter(|path| path.ends_with("list"));
    let lists: HashSet<_> = lists.map(String::as_str).collect();
    assert_eq!(lists, HashSet::from(["sound/list", "v1080/list"]));
}

#[test]
fn a_connection_that_became_slower_is_noticed_with_the_first_segment() {
    let sources = [manifest(), master(), files()];
    let sources = sources.map(|source| [(source, false), (source, true)]);
    for (source, vague) in sources.concat() {
        let mut host = Host::new(|_, _| Ok(2_000));
        host.source = source.into();
        host.vague = vague;
        host.engine.expect(known(20_000));
        host.open();
        host.send(Event::Play);
        host.until(|host| host.running);
        // All of the first one in the best quality would take four seconds.
        assert!(host.now < 1_500, "{}", host.now);
        host.until(Host::over);
        assert!(host.pictures().iter().all(|path| path.starts_with("v360")));
        let stops = host.status.iter().filter(|s| **s == Status::Buffering);
        assert_eq!(stops.count(), 1);
    }
}

#[test]
fn a_live_show_begins_low_whatever_was_known_before() {
    for kind in [live::Kind::Hls, live::Kind::Dash] {
        let mut host = live::service(kind, |_, _| Ok(20_000));
        host.engine.expect(known(20_000));
        host.open();
        host.send(Event::Play);
        host.until(|host| host.running);
        assert!(host.pictures()[0].starts_with("v360"), "{kind:?}");
    }
}
