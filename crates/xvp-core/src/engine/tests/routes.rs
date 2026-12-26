//! Servers that fail, come back, fall silent or get stuck, and services that say
//! which one to prefer.

use super::{
    live::{Kind, service},
    *,
};

/// A manifest whose media is on several servers.
pub(super) fn on(source: &str, names: &[&str]) -> String {
    if source.starts_with("#EXTM3U") {
        return pathways(names);
    }
    let (head, rest) = source.split_once("<Period").unwrap();
    let bases = names
        .iter()
        .map(|name| format!(r#"<BaseURL serviceLocation="{name}">https://{name}{ROOT}</BaseURL>"#));
    let bases: String = bases.collect();
    format!("{head}{bases}<Period{rest}")
}

/// The film as DASH on several servers.
fn mirrored(names: &[&str]) -> String {
    on(manifest(), names)
}

/// The master playlist with a pathway for each of several servers.
fn pathways(names: &[&str]) -> String {
    let (_, rest) = master().split_once('\n').unwrap();
    let copies = names.iter().map(|name| {
        let at = format!("https://{name}{ROOT}");
        rest.replace("\"a\"", &format!("\"a-{name}\""))
            .replace("BANDWIDTH=", &format!("PATHWAY-ID=\"{name}\",BANDWIDTH="))
            .replace("sound/list", &format!("{at}sound/list"))
            .replace("\nv", &format!("\n{at}v"))
    });
    format!("#EXTM3U\n{}", copies.collect::<String>())
}

/// The same with a steering service.
pub(super) fn steered(source: &str, first: &str) -> String {
    let server = format!("https://steer{ROOT}ask?token=1");
    if source.starts_with("#EXTM3U") {
        let line = format!(
            "#EXTM3U\n#EXT-X-CONTENT-STEERING:SERVER-URI=\"{server}\",PATHWAY-ID=\"{first}\"\n"
        );
        source.replacen("#EXTM3U\n", &line, 1)
    } else {
        let tag = format!(
            r#"<ContentSteering defaultServiceLocation="{first}">{server}</ContentSteering><BaseURL"#
        );
        source.replacen("<BaseURL", &tag, 1)
    }
}

/// The segments that came from a server.
fn from<'a>(host: &'a Host, server: &str) -> Vec<&'a str> {
    let all = host.served.iter().filter_map(|s| s.split_once(':'));
    let all = all.filter(|(from, _)| *from == server);
    all.map(|(_, path)| path).collect()
}

const SMOOTH: [Status; 4] = [
    Status::Loading,
    Status::Buffering,
    Status::Playing,
    Status::Ended,
];

#[test]
fn a_film_goes_on_from_another_server_without_a_pause() {
    for source in [mirrored(&["one", "two"]), pathways(&["one", "two"])] {
        for failure in [
            Failure::Lost,
            Failure::Timeout,
            Failure::Status(403),
            Failure::Status(404),
            Failure::Status(503),
            Failure::Damaged,
        ] {
            let mut host = Host::new(|_, _| Ok(8_000));
            host.source = source.clone().into();
            let fails = move |server: &str, now| server == "one" && now > 3_000;
            host.trouble = Box::new(move |server, _, now| fails(server, now).then_some(failure));
            host.play();
            assert_eq!(host.error, None);
            assert_eq!(host.status, SMOOTH, "{failure:?}");
            assert_eq!(host.pictures().len(), 10);
            let (one, two) = (from(&host, "one"), from(&host, "two"));
            assert!(one.len() > 2 && two.len() > 2, "{one:?} {two:?}");
            for track in ["v", "sound"] {
                let of = |all: &[&str]| all.iter().filter(|p| p.starts_with(track)).count();
                assert_eq!(of(&one) + of(&two), 10, "nothing is loaded twice");
            }
            // Each track can find out by itself, but none asks again.
            let lost = host.servers.values().filter(|s| *s == "one").count();
            let setups = 2 * 4;
            assert!(lost <= one.len() + setups + 2, "{lost} requests");
        }
    }
}

#[test]
fn a_film_starts_on_another_server_if_the_first_is_down() {
    for source in [mirrored(&["one", "two"]), pathways(&["one", "two"])] {
        let mut host = Host::new(|_, _| Ok(8_000));
        host.source = source.into();
        host.trouble = Box::new(|server, _, _| (server == "one").then_some(Failure::Timeout));
        host.play();
        assert_eq!(host.status, SMOOTH);
        assert!(from(&host, "one").is_empty());
        let shown = |(_, event): &&(Duration, Event)| matches!(event, Event::Stored { .. });
        let (first, _) = host.arrivals.iter().find(shown).unwrap();
        assert!(*first < wait(4_500), "it waited for {first:?}");
    }
}

#[test]
fn a_server_that_keeps_its_key_is_left_whoever_asked_for_it() {
    let keys = ["one", "two"]
        .map(|name| format!("#EXT-X-SESSION-KEY:METHOD=AES-128,URI=\"https://{name}{ROOT}key\"\n"));
    for lines in [String::new(), keys.concat()] {
        let master = pathways(&["one", "two"]).replacen('\n', &format!("\n{lines}"), 1);
        let mut host = distant(master, |_, _| Ok(20_000));
        host.trouble = Box::new(|server, path, _| {
            (server == "one" && path == "key").then_some(Failure::Timeout)
        });
        host.open();
        host.send(Event::Play);
        host.until(|host| host.status.last() == Some(&Status::Playing));
        assert!(host.now < 6_000, "it waited for {} ms", host.now);
    }
}

#[test]
fn a_film_fails_only_once_every_server_did() {
    for source in [mirrored(&["one", "two"]), pathways(&["one", "two"])] {
        let mut host = Host::new(|_, _| Ok(8_000));
        host.source = source.into();
        host.trouble = Box::new(|_, path, _| path.ends_with("/setup").then_some(Failure::Lost));
        host.play();
        assert_eq!(host.error, Some(Error::Network));
        let used: std::collections::HashSet<_> = host.servers.values().collect();
        assert_eq!(used.len(), 3, "the page and both servers");
    }
}

#[test]
fn a_change_of_server_skips_nothing_that_is_on_its_way_to_the_output() {
    for speed in 1..=20 {
        let slow = |path: &str| path.starts_with("sound");
        let mut host = Host::new(move |path, _| Ok(if slow(path) { speed * 200 } else { 20_000 }));
        (host.source, host.early) = (pathways(&["one", "two"]).into(), true);
        host.open();
        host.send(Event::Play);
        host.until(|h| h.position > ms(3_000));
        host.trouble = Box::new(|server, path, _| {
            let lost = server == "one" && path.starts_with('v') && path.ends_with("/8");
            lost.then_some(Failure::Lost)
        });
        // Just the end of a segment of sound is left to show here.
        host.seek(ms(14_000 + LAG - 5));
        host.until(Host::over);
        assert_eq!(host.error, None);
        assert_eq!(host.holes, [], "at {speed}");
    }
}

#[test]
fn a_live_show_goes_on_from_another_server() {
    for kind in [Kind::Hls, Kind::Parts, Kind::Dash, Kind::Periods] {
        let mut host = service(kind, |_, _| Ok(8_000));
        host.mirrors = &["one", "two"];
        host.trouble = Box::new(|server, _, now| {
            let down = server == "one" && now > 9_000;
            down.then_some(Failure::Status(502))
        });
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        assert_eq!(host.status, SMOOTH, "{kind:?}");
        assert!(from(&host, "one").len() > 4, "{kind:?}");
        assert!(from(&host, "two").len() > 10, "{kind:?}");
    }
}

#[test]
fn a_live_segment_that_is_a_moment_late_is_no_reason_to_leave_a_server() {
    for kind in [Kind::Hls, Kind::Dash] {
        let mut host = service(kind, |_, _| Ok(8_000));
        host.mirrors = &["one", "two"];
        // Every segment is missing the first time that somebody asks for it.
        let mut seen = std::collections::HashSet::new();
        host.trouble = Box::new(move |_, path, _| {
            let late = is_segment(path) && seen.insert(path.to_owned());
            late.then_some(Failure::Status(404))
        });
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        assert!(from(&host, "two").is_empty(), "{kind:?}");
    }
}

#[test]
fn a_live_list_that_no_longer_moves_is_read_from_another_server() {
    for kind in [Kind::Hls, Kind::Parts] {
        let mut host = service(kind, |_, _| Ok(8_000));
        host.mirrors = &["one", "two"];
        host.stuck = Some(("one", 9_000));
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        assert!(from(&host, "two").len() > 10, "{kind:?}");
    }
}

#[test]
fn a_steering_service_moves_playback_to_the_server_it_prefers() {
    let dash = r#"{"VERSION":1,"TTL":5,"SERVICE-LOCATION-PRIORITY":["two","one"]}"#;
    let hls = r#"{"VERSION":1,"TTL":5,"PATHWAY-PRIORITY":["two","one"]}"#;
    for (source, answer) in [
        (mirrored(&["one", "two"]), dash),
        (pathways(&["one", "two"]), hls),
    ] {
        let mut host = Host::new(|_, _| Ok(8_000));
        host.source = steered(&source, "one").into();
        host.steering = vec!["<html>", answer];
        host.play();
        assert_eq!(host.status, SMOOTH);
        // An answer that nobody understands changes nothing for five minutes.
        assert_eq!((host.asked.len(), from(&host, "two").len()), (1, 0));

        let mut host = Host::new(|_, _| Ok(2_500));
        host.source = steered(&source, "two").into();
        host.steering = vec![
            r#"{"VERSION":1,"TTL":4,"PATHWAY-PRIORITY":["one"],"RELOAD-URI":"next"}"#,
            answer,
        ];
        host.play();
        assert_eq!(host.status, SMOOTH);
        assert!(from(&host, "one").len() > 2 && from(&host, "two").len() > 2);
        let times: Vec<_> = host.asked.iter().map(|(at, _)| at / 1000).collect();
        assert_eq!(&times[..3], [0, 4, 9]);
        let first = &host.asked[0].1;
        assert!(first.starts_with("ask?token=1&_"), "{first}");
        let name = if source.starts_with('#') {
            "one"
        } else {
            "%22one%22"
        };
        let second = &host.asked[1].1;
        assert!(second.starts_with("next?_"), "{second}");
        assert!(second.contains(&format!("_pathway={name}&")), "{second}");
        assert!(second.contains("_throughput="), "{second}");
    }
}

#[test]
fn a_steering_service_that_wants_to_be_left_alone_is() {
    let mut host = service(Kind::Hls, |_, _| Ok(8_000));
    host.mirrors = &["one", "two"];
    host.steering = vec![r#"{"VERSION":1,"TTL":3,"PATHWAY-PRIORITY":["two"]}"#];
    let mut count = 0;
    host.trouble = Box::new(move |server, _, _| {
        count += u32::from(server == "steer");
        (server == "steer" && count > 2).then_some(Failure::Status(410))
    });
    host.play();
    assert_eq!(host.error, None);
    assert_eq!(host.asked.len(), 2);
    let asked = host.servers.values().filter(|s| *s == "steer").count();
    assert_eq!(asked, 3);
}

#[test]
fn a_steering_service_can_add_servers() {
    let answer = r#"{"VERSION":1,"TTL":9,"PATHWAY-PRIORITY":["four","one"],"PATHWAY-CLONES":[
        {"BASE-ID":"one","ID":"three","URI-REPLACEMENT":{"HOST":"three.test"}},
        {"BASE-ID":"three","ID":"four","URI-REPLACEMENT":{"HOST":"four.test"}},
        {"BASE-ID":"none","ID":"five"},{"ID":7},8]}"#;
    for source in [mirrored(&["one", "two"]), pathways(&["one", "two"])] {
        let mut host = Host::new(|_, _| Ok(8_000));
        host.source = steered(&source, "one").into();
        host.steering = vec![answer];
        host.trouble = Box::new(|server, _, now| {
            let down = server == "four" && now > 3_000;
            down.then_some(Failure::Status(500))
        });
        host.play();
        assert_eq!(host.status, SMOOTH);
        assert!(from(&host, "four").len() > 2);
        assert!(from(&host, "one").len() > 2);
        assert!(from(&host, "two").is_empty());
    }
}

/// A film on three servers that fail at random, but never all at once.
pub(super) fn session(seed: u64) -> Host {
    let mut random = random(seed);
    let mut luck = random.clone();
    let mut fate = random.clone();
    let names = ["one", "two", "three"];
    let mut host = Host::new(move |_, _| Ok(800 + luck(12_000)));
    host.source = if seed.is_multiple_of(2) {
        mirrored(&names)
    } else {
        pathways(&names)
    }
    .into();
    let steers = seed.is_multiple_of(3);
    if steers {
        host.source = steered(&host.source, "two").into();
        host.steering = vec![
            r#"{"VERSION":1,"TTL":2,"PATHWAY-PRIORITY":["three","one"]}"#,
            r#"{"VERSION":1,"TTL":3,"PATHWAY-PRIORITY":["one","two"]}"#,
        ];
    }
    let safe = names[seed as usize % names.len()];
    host.trouble = Box::new(move |server, _, _| {
        let fails = server != safe && names.contains(&server) && fate(6) == 0;
        let failures = [
            Failure::Lost,
            Failure::Timeout,
            Failure::Status(404),
            Failure::Damaged,
        ];
        fails.then(|| failures[fate(4) as usize])
    });
    host.reserve = ms(random(60) as i64);
    host.early = seed % 4 < 2;
    host.show = shows(seed);
    host.open();
    for _ in 0..6 {
        for _ in 0..random(300) {
            host.step();
        }
        host.send(match random(4) {
            0 => Event::Pause,
            1 => Event::Seek {
                to: ms(random(LENGTH as u64 + 1_000) as i64),
                held: &[],
            },
            _ => Event::Play,
        });
    }
    host.send(Event::Play);
    host.until(Host::over);
    assert_eq!(host.error, None, "seed {seed}");
    host
}

#[test]
fn random_failures_of_servers_never_end_a_film() {
    simulate(300, session);
}
