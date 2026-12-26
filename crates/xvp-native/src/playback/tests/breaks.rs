//! Breaks that a stream announces, such as ads.

use super::{
    assert_plain, assert_shows,
    live::live,
    number,
    service::Service,
    source,
    world::{Reply, World, ms, wait},
};
use crate::playback::{Event, Fetch, Lane, News, Reason, Second, Source, Status};
use std::time::Duration;
use xvp_core::{engine::Preferences, time::Time};

/// A film of 30 seconds, or a show, with breaks. Each has a name, the second when it is
/// due and what else is to say.
fn with(service: Service, breaks: &[(&str, u64, &str)]) -> Service {
    let more = breaks.iter().map(|(name, at, rest)| {
        let (minutes, seconds) = (at / 60, at % 60);
        format!(
            "#EXT-X-DATERANGE:ID=\"{name}\",CLASS=\"com.apple.hls.interstitial\",\
             START-DATE=\"2026-12-24T04:{minutes:02}:{seconds:02}Z\",{rest}\n"
        )
    });
    Service {
        more: more.collect(),
        ..service
    }
}

fn open(service: &Service, list: &'static str) -> World {
    let server = service.clone();
    let source = Source {
        breaks: true,
        ..source()
    };
    World::new(source, Preferences::default(), move |fetch, now| {
        if fetch.address.starts_with("https://ads.test/list") {
            assert_eq!(fetch.reason, Reason::Service);
            return Reply::ok(list.into());
        }
        server.answer(fetch, now)
    })
}

/// What the second player was told, in short.
fn told(world: &World) -> Vec<String> {
    let all = world.second.told.iter().map(|(_, second)| match second {
        Second::Open { address, .. } => format!("open {}", &address[17..]),
        Second::Show(Some(ad)) => format!("show {} {}/{}", ad.id, ad.index + 1, ad.count),
        Second::Show(None) => "over".to_owned(),
        Second::Play(plays) => format!("play {plays}"),
        Second::Close => "close".to_owned(),
    });
    all.collect()
}

fn at(world: &World, second: &str) -> Time {
    let index = told(world).iter().position(|told| told.starts_with(second));
    world.second.told[index.expect(second)].0
}

const SHOWN: [&str; 5] = ["open 4000", "show a 1/1", "play true", "over", "close"];

#[test]
fn the_stream_waits_for_a_break_and_goes_on_without_a_seam() {
    let breaks = [(
        "a",
        7,
        "X-ASSET-URI=\"https://ads.test/4000\",X-RESUME-OFFSET=0",
    )];
    let service = with(Service::default(), &breaks);
    let mut world = open(&service, "");
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(told(&world), SHOWN);
    // The last picture before the break stays below it.
    let shown = at(&world, "show");
    assert!(shown > ms(6_970) && shown <= ms(7_000), "{shown:?}");
    assert_eq!(at(&world, "over"), shown);
    assert!(world.sets.len() == 1, "{:?}", world.sets);
    world.assert_smooth();
    let took = world.now
        - world
            .news
            .iter()
            .find(|news| news.1 == News::Status(Status::Playing))
            .unwrap()
            .0;
    assert!((33.8..34.3).contains(&took.as_secs_f64()), "{took:?}");
    // A viewer sees no difference to other seconds.
    assert_plain(&world);
    assert_eq!(world.player.health().stalls, 0);
    assert_eq!(world.player.health().waited, Duration::ZERO);
}

#[test]
fn a_break_replaces_a_part_of_the_stream() {
    let service = with(
        Service::default(),
        &[("a", 7, "X-ASSET-URI=\"https://ads.test/4000\"")],
    );
    let mut world = open(&service, "");
    world.send(Event::Play);
    world.until("the break", |world| world.second.over);
    world.until("the stream", |world| !world.second.over);
    // Nobody sees the old picture again: the stream has the new one already.
    assert!(world.position().is_near(ms(11_000), ms(60)));
    assert_shows(&world, &service, world.position());
    world.until("the end", |world| world.status() == Status::Ended);
    assert!(
        world
            .seen
            .iter()
            .all(|(at, _)| *at < ms(7_000) || *at >= ms(10_990))
    );
    assert_eq!(world.player.health().stalls, 0);
}

#[test]
fn a_viewer_pauses_in_a_break_and_skips_it() {
    let list = r#"{"ASSETS": [{"URI": "4000"}, {"URI": "broken"}, {"URI": "5000"}],
        "SKIP-CONTROL": {"OFFSET": 5}}"#;
    let breaks = [(
        "a",
        7,
        "X-ASSET-LIST=\"https://ads.test/list\",X-RESUME-OFFSET=0",
    )];
    let service = with(Service::default(), &breaks);
    let mut world = open(&service, list);
    world.send(Event::Play);
    world.until("the break", |world| world.second.over);
    world.run(1.0);
    world.send(Event::Pause);
    assert_eq!(world.status(), Status::Paused);
    world.run(20.0);
    assert!(world.second.over);
    world.send(Event::Play);
    assert_eq!(world.status(), Status::Playing);
    world.send(Event::Skip);
    assert!(world.second.over);
    world.until("the last ad", |world| {
        told(world).contains(&"show a 3/3".to_owned())
    });
    world.run(1.5);
    world.send(Event::Skip);
    assert!(!world.second.over && world.is_playing());
    assert!(world.position().is_near(ms(7_000), ms(40)));
    let expected = [
        "open 4000",
        "show a 1/3",
        "play true",
        "play false",
        "play true",
        "open broken",
        "open 5000",
        "show a 3/3",
        "play true",
        "show a 3/3",
        "play true",
        "over",
        "close",
    ];
    assert_eq!(told(&world), expected);
}

#[test]
fn a_break_comes_before_the_first_picture_and_after_the_last() {
    let service = with(
        Service::default(),
        &[
            ("a", 0, "CUE=\"PRE\",X-ASSET-URI=\"https://ads.test/4000\""),
            (
                "b",
                30,
                "CUE=\"POST\",X-ASSET-URI=\"https://ads.test/2000\"",
            ),
        ],
    );
    let mut world = open(&service, "");
    world.run(5.0);
    // It is ready, but it is the viewer who starts it.
    assert_eq!(told(&world), ["open 4000"]);
    assert_eq!(world.status(), Status::Paused);
    world.send(Event::Play);
    assert!(world.second.over && world.status() == Status::Playing);
    assert_eq!(world.rate, 0.0);
    world.until("the stream", |world| !world.second.over);
    assert!(world.position() < ms(20), "{:?}", world.position());
    world.until("the last break", |world| world.second.over);
    assert!(world.position().is_near(service.duration(), ms(100)));
    assert_eq!(world.status(), Status::Playing);
    world.until("the end", |world| world.status() == Status::Ended);
    let last = ["open 2000", "show b 1/1", "play true", "over", "close"];
    assert_eq!(told(&world)[5..], last);
    // From the beginning, and without the breaks that were already seen.
    world.send(Event::Seek(Time::ZERO));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(told(&world).len(), 10);
}

#[test]
fn a_break_can_replace_the_rest_of_the_stream() {
    let rest = "X-ASSET-URI=\"https://ads.test/5000\"";
    let service = with(Service::default(), &[("a", 27, rest)]);
    let mut world = open(&service, "");
    world.send(Event::Seek(ms(25_000)));
    world.send(Event::Play);
    world.until("the break", |world| world.second.over);
    world.until("the end", |world| world.status() == Status::Ended);
    assert!(world.position().is_near(ms(30_000), ms(40)));
}

#[test]
fn the_last_picture_of_a_film_comes_back_after_a_break() {
    let rest = "CUE=\"POST\",X-ASSET-URI=\"https://ads.test/2000\"";
    let service = with(Service::default(), &[("a", 30, rest)]);
    let mut world = open(&service, "");
    world.send(Event::Play);
    world.until("the break", |world| world.second.over);
    let last = world.picture();
    assert!(last.is_some());
    // The stream does not begin again when the viewer plays on.
    world.send(Event::Pause);
    world.run(1.0);
    assert_eq!(world.status(), Status::Paused);
    world.send(Event::Play);
    assert_eq!(world.status(), Status::Playing);
    // Somebody else needed the output in the meantime.
    world.until("the end", |world| world.status() == Status::Ended);
    world.lose(Lane::Picture);
    world.lose(Lane::Sound);
    world.run(1.0);
    assert_eq!(world.picture(), last);
    assert_eq!(world.status(), Status::Ended);
}

#[test]
fn a_viewer_leaves_a_break_for_another_place() {
    for (cue, second) in [("ONCE", 7), ("POST", 30)] {
        let rest = format!("CUE=\"{cue}\",X-ASSET-URI=\"https://ads.test/9000\"");
        let service = with(Service::default(), &[("a", second, &rest)]);
        let mut world = open(&service, "");
        world.send(Event::Play);
        world.until("the break", |world| world.second.over);
        world.run(1.0);
        world.send(Event::Seek(ms(20_000)));
        world.until("the stream", |world| !world.second.over);
        assert_shows(&world, &service, world.position());
        assert!(world.position().is_near(ms(20_000), ms(60)));
        world.run(1.0);
        assert!(world.is_playing());
    }
}

#[test]
fn a_break_that_a_viewer_must_see_plays_before_a_later_place() {
    let rest = "X-RESTRICT=\"SKIP,JUMP\",X-ASSET-URI=\"https://ads.test/4000\"";
    let service = with(Service::default(), &[("a", 7, rest)]);
    let mut world = open(&service, "");
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(1.0);
    world.send(Event::Seek(ms(20_000)));
    world.until("the break", |world| world.second.over);
    world.run(1.0);
    // Trying again does not help, but the player remembers the place.
    world.send(Event::Seek(ms(24_000)));
    world.send(Event::Skip);
    world.run(1.0);
    assert!(world.second.over);
    world.until("the stream", |world| !world.second.over);
    assert!(world.position().is_near(ms(24_000), ms(60)));
    world.until("the end", |world| world.status() == Status::Ended);
}

#[test]
fn a_break_that_fails_does_not_hold_the_stream() {
    for address in [
        "X-ASSET-URI=\"https://ads.test/broken\"",
        "X-ASSET-LIST=\"https://ads.test/list\"",
    ] {
        for at in [0, 7] {
            let service = with(Service::default(), &[("a", at, address)]);
            let mut world = open(&service, "404 Not Found");
            world.send(Event::Play);
            world.until("the end", |world| world.status() == Status::Ended);
            assert!(!told(&world).iter().any(|told| told.starts_with("show")));
            assert_eq!(world.gaps, [Duration::ZERO; 2]);
            let took = world.now.as_secs_f64() - 1000.0;
            assert!(took < 31.5, "{address} at {at}: {took}");
        }
    }
}

#[test]
fn a_second_player_that_gets_stuck_does_not_hold_the_stream() {
    // How long the stream stands still: once for a while without anything new, and as long as
    // there was something to see. The last ad does not get a chance.
    for (list, stands) in [
        (
            r#"{"ASSETS": [{"URI": "never"}, {"URI": "never"}, {"URI": "3000"}]}"#,
            8.0,
        ),
        (
            r#"{"ASSETS": [{"URI": "2000"}, {"URI": "stops"}, {"URI": "3000"}]}"#,
            12.3,
        ),
        (
            r#"{"ASSETS": [{"URI": "1000"}, {"URI": "broken"}, {"URI": "never"}]}"#,
            9.1,
        ),
    ] {
        let breaks = [(
            "a",
            7,
            "X-ASSET-LIST=\"https://ads.test/list\",X-RESUME-OFFSET=0",
        )];
        let service = with(Service::default(), &breaks);
        let mut world = open(&service, list);
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        let took = world.now.as_secs_f64() - 1000.0 - 30.0;
        assert!(
            (stands - 0.1..stands + 0.7).contains(&took),
            "{list}: {took}"
        );
        assert!(told(&world).iter().all(|told| told != "open 3000"));
        assert_eq!(told(&world).last().unwrap(), "close");
    }
}

#[test]
fn a_viewer_who_pauses_has_all_the_time_in_the_world() {
    let breaks = [("a", 7, "X-ASSET-URI=\"https://ads.test/never\"")];
    let service = with(Service::default(), &breaks);
    let mut world = open(&service, "");
    world.send(Event::Play);
    world.until("the break", |world| world.status() == Status::Buffering);
    world.until("the stream", |world| world.position() > ms(1_000));
    let due = world.now + wait(6_000);
    world.until("the break", |world| world.now > due);
    world.send(Event::Pause);
    world.run(60.0);
    assert_eq!(told(&world), ["open never"]);
    world.send(Event::Play);
    let since = world.now;
    world.until("the stream", |world| world.status() == Status::Playing);
    let took = (world.now - since).as_secs_f64();
    assert!((8.0..8.1).contains(&took), "{took}");
    assert!(world.position().is_near(ms(7_000), ms(40)));
    world.until("the end", |world| world.status() == Status::Ended);
}

#[test]
fn a_list_of_ads_that_comes_in_drops_is_not_worth_the_wait() {
    let breaks = [("a", 7, "X-ASSET-LIST=\"https://ads.test/list\"")];
    let service = with(Service::default(), &breaks);
    let server = service;
    let source = Source {
        breaks: true,
        ..source()
    };
    let site = move |fetch: &Fetch, now: Duration| {
        if !fetch.address.starts_with("https://ads.test/list") {
            return server.answer(fetch, now);
        }
        let grows = (0..500).map(|at| (now + wait(at * 1_000), at as usize));
        Reply {
            grows: grows.collect(),
            ..Reply::ok(vec![b' '; 500])
        }
    };
    let mut world = World::new(source, Preferences::default(), site);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    let took = world.now.as_secs_f64() - 1000.0;
    assert!((37.5..39.5).contains(&took), "{took}");
}

#[test]
fn whoever_sees_an_ad_does_not_hear_that_the_stream_is_gone() {
    let breaks = [("a", 7, "X-ASSET-URI=\"https://ads.test/9000\"")];
    let service = with(Service::default(), &breaks);
    let mut world = open(&service, "");
    world.speed = 60_000.0;
    world.send(Event::Play);
    world.until("the break", |world| world.second.over);
    let before = world.statuses().len();
    for _ in 0..8 {
        world.cut();
        world.run(1.0);
    }
    assert!(world.second.over);
    assert_eq!(world.statuses().len(), before, "{:?}", world.statuses());
    world.until("the end", |world| world.status() == Status::Ended);
}

#[test]
fn a_show_goes_on_after_a_break_as_if_it_had_run() {
    let rest = "X-ASSET-URI=\"https://ads.test/8000\"";
    let service = with(live(300, 8), &[("a", 302, rest)]);
    let mut world = open(&service, "");
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    let end = |world: &World| {
        let ends = world.news.iter().rev();
        let mut ends = ends.filter_map(|(at, news)| match news {
            News::Timeline { end, .. } => Some(*end - Time::from(*at)),
            _ => None,
        });
        ends.next().unwrap() + Time::from(world.now)
    };
    world.run(1.0);
    let behind = end(&world) - world.position();
    world.until("the break", |world| world.second.over);
    world.until("the show", |world| !world.second.over);
    world.run(3.0);
    let later = end(&world) - world.position();
    assert!(later.is_near(behind, ms(2_500)), "{behind:?} {later:?}");
    assert!(world.is_playing());
}

#[test]
fn an_application_can_do_without_breaks() {
    let breaks = [("a", 7, "X-ASSET-URI=\"https://ads.test/4000\"")];
    let service = with(Service::default(), &breaks);
    let world = super::play_out(&service);
    assert!(world.second.told.is_empty());
    let ranges = |news: &&(Duration, News)| matches!(news.1, News::Range { .. });
    assert_eq!(world.news.iter().filter(ranges).count(), 1);
    assert!(
        world
            .requests
            .iter()
            .all(|(_, fetch)| number(fetch, "4000").is_none())
    );
}

#[test]
fn nothing_follows_without_a_gap_where_a_break_comes() {
    let ad = "X-ASSET-URI=\"https://ads.test/4000\"";
    let first = format!("{ad},CUE=\"PRE\"");
    let last = format!("{ad},CUE=\"POST\"");
    let service = with(Service::default(), &[("a", 0, &first)]);
    let mut world = open(&service, "");
    world.run(5.0);
    assert!(world.player.is_primed());
    assert_eq!(world.player.entrance(), None);
    // It is over once the viewer has seen it.
    world.send(Event::Play);
    world.until("the last bytes", |world| world.player.exit().is_some());

    let service = with(Service::default(), &[("b", 0, &last)]);
    let mut world = open(&service, "");
    world.until("a beginning", |world| world.player.entrance().is_some());
    world.send(Event::Play);
    while world.status() != Status::Ended {
        assert_eq!(world.player.exit(), None);
        world.run(0.5);
    }
}
