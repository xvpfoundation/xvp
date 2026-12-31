//! Networks, servers and media that fail.

use super::{
    START, assert_shows, assert_true_to,
    live::{behind, live},
    open, playing,
    service::{KEY, Live, Service, Sound, lock},
    source, through,
    world::{Reply, World, ms, wait},
};
use crate::playback::{Cause, Event, Fetch, Lane, News, Reason, Source, Status, testing::Dice};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use xvp_core::{
    engine::{Error, Preferences},
    time::Time,
};

/// A server that is away for a while, counted from the start of the world.
fn away(service: &Service, from: u64, until: u64) -> World {
    let (from, until) = (START + wait(from), START + wait(until));
    through(service, move |_, now| {
        (from..until).contains(&now).then(Reply::default)
    })
}

#[test]
fn a_short_loss_of_the_network_is_not_noticed() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut world = away(&service, 3_000, 9_000);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
}

#[test]
fn a_viewer_sees_all_that_is_loaded_before_the_connection_counts_as_lost() {
    let film = Service {
        count: 60,
        ..Service::default()
    };
    // Longer than all the planned attempts take.
    let mut world = away(&film, 3_000, 13_000);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &film);

    for service in [film, live(301, 8)] {
        let mut world = away(&service, 3_000, 90_000);
        world.send(Event::Play);
        world.until("a new try", |world| {
            matches!(world.status(), Status::Reconnecting { .. })
        });
        assert!(world.player.health().buffered < ms(100));
    }
}

#[test]
fn a_viewer_who_pauses_while_the_network_is_away_loses_nothing() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut world = away(&service, 3_000, 90_000);
    world.send(Event::Play);
    world.run(5.0);
    world.send(Event::Pause);
    world.run(30.0);
    let requests = world.requests.len();
    world.run(50.0);
    assert_eq!(world.status(), Status::Paused);
    assert_eq!(world.requests.len(), requests);
    // It plays at once, and the network is back before the rest is over.
    world.send(Event::Play);
    assert_eq!(world.status(), Status::Playing);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
}

#[test]
fn what_is_loaded_plays_to_its_end_while_the_network_is_away() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    // Longer than the attempts at one request, but shorter than what is loaded.
    let mut world = away(&service, 10_000, 20_000);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_eq!(world.player.health().stalls, 0);
    assert_true_to(&world, &service);

    // Nobody can hide this one, but nothing that is there goes to waste.
    let mut world = away(&service, 10_000, 60_000);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(9.0);
    let loaded = world.position() + ms(8_000);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    assert!(world.position() > loaded);
}

#[test]
fn after_a_long_loss_a_film_goes_on_where_it_stopped() {
    let service = Service {
        count: 100,
        ..Service::default()
    };
    let mut world = away(&service, 3_000, 60_000);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.until("a wait", |world| !world.is_playing());
    let (stopped, since) = (world.position(), world.now);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(stopped, ms(100)));
    // For the viewer it was one wait, whatever the reason.
    let health = world.player.health();
    assert_eq!((health.stalls, health.waited), (1, world.now - since));
    assert_shows(&world, &service, world.position());
    world.until("the end", |world| world.status() == Status::Ended);
    assert_true_to(&world, &service);
}

#[test]
fn a_viewer_in_a_tunnel_waits_for_as_long_as_it_takes() {
    for service in [
        Service {
            count: 100,
            ..Service::default()
        },
        live(301, 8),
    ] {
        let mut world = away(&service, 3_000, 600_000);
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.send(Event::Network { away: true });
        world.until("a new try", |world| {
            matches!(world.status(), Status::Reconnecting { .. })
        });
        let (stopped, tried) = (world.position(), world.requests.len());
        while world.now < START + wait(599_000) {
            world.run(1.0);
            assert!(matches!(world.status(), Status::Reconnecting { .. }));
        }
        // The device can be wrong, so there is an attempt now and then.
        let tried = world.requests.len() - tried;
        assert!((40..=600).contains(&tried), "{tried} requests");
        world.run(1.5);
        world.send(Event::Network { away: false });
        let back = world.now;
        world.until("playback", World::is_playing);
        assert!(world.now - back < wait(1_500), "{:?}", world.now - back);
        if service.live.is_none() {
            assert!(world.position().is_near(stopped, ms(100)));
            world.until("the end", |world| world.status() == Status::Ended);
            assert_true_to(&world, &service);
        }
    }
}

#[test]
fn many_tunnels_do_not_end_a_film() {
    let service = Service {
        count: 200,
        ..Service::default()
    };
    // In every minute and a half, the network is there for only twenty seconds.
    let is_away = |now: Duration| (now - START).as_secs() % 90 >= 20;
    for knows in [true, false] {
        let mut world = through(&service, move |_, now| is_away(now).then(Reply::default));
        world.send(Event::Play);
        let mut was_away = false;
        while !matches!(world.status(), Status::Ended | Status::Failed) {
            world.run(0.1);
            let is_away = is_away(world.now);
            if knows && was_away != is_away {
                world.send(Event::Network { away: is_away });
            }
            was_away = is_away;
        }
        let expected = if knows { Status::Ended } else { Status::Failed };
        assert_eq!(world.status(), expected);
        if knows {
            assert_true_to(&world, &service);
        }
    }
}

#[test]
fn a_network_that_comes_and_goes_is_tried_at_most_once_each_time() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut world = away(&service, 3_000, 600_000);
    world.send(Event::Play);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    let first = world.requests.len();
    for _ in 0..9 {
        world.send(Event::Network { away: true });
        world.run(0.05);
        let tried = world.requests.len();
        // To hear the same again changes nothing.
        for _ in 0..3 {
            world.send(Event::Network { away: false });
        }
        world.run(0.05);
        assert!(world.requests.len() <= tried + 1);
    }
    assert!(world.requests.len() > first);
    assert!(matches!(world.status(), Status::Reconnecting { .. }));
}

#[test]
fn a_network_that_stays_away_is_an_error_in_the_end() {
    let service = Service::default();
    let mut world = away(&service, 300, u64::MAX / 2_000_000);
    world.send(Event::Play);
    world.until("the error", |world| world.status() == Status::Failed);
    let failed = |news: &News| matches!(news, News::Failed(Error::Network));
    assert!(world.news.iter().any(|(_, news)| failed(news)));
    assert_eq!(world.rate, 0.0);
    // Nothing goes on after that.
    let requests = world.requests.len();
    world.send(Event::Play);
    world.send(Event::Seek(ms(0)));
    world.run(5.0);
    assert_eq!(world.requests.len(), requests);
    assert_eq!(world.player.deadline(), None);
}

#[test]
fn a_device_without_a_network_waits_for_it_and_goes_on_at_once() {
    let service = Service {
        count: 100,
        ..Service::default()
    };
    // Far longer than all attempts of a server that is away.
    let mut world = away(&service, 3_000, 300_000);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(4.0);
    world.send(Event::Network { away: true });
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    let stopped = world.position();
    world.run(290.0);
    assert!(matches!(world.status(), Status::Reconnecting { .. }));
    let back = world.now;
    world.send(Event::Network { away: false });
    world.until("playback", World::is_playing);
    assert!(world.now < back + wait(3_000));
    assert!(world.position().is_near(stopped, ms(100)));
    assert_shows(&world, &service, world.position());
}

#[test]
fn connections_that_break_are_tried_again() {
    let service = Service {
        qualities: vec![2_000, 6_000],
        count: 40,
        ..Service::default()
    };
    let server = service.clone();
    let number = Cell::new(0);
    let mut world = through(&service, move |fetch, now| {
        // A source that never showed anything has less patience.
        if fetch.reason != Reason::Media || now < START + wait(1_000) {
            return None;
        }
        number.set(number.get() + 1);
        let reply = server.answer(fetch, now);
        match number.get() % 5 {
            1 => Some(Reply {
                breaks: Some(reply.body.len() / 2),
                ..reply
            }),
            3 => Some(Reply::default()),
            _ => None,
        }
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(world.gaps, [Duration::ZERO; 2]);
    assert_true_to(&world, &service);
}

/// A server that names its files, and sends any part of them.
fn exact(service: &Service, fetch: &Fetch, now: Duration) -> Reply {
    let whole = Reply {
        version: Some("\"a\""),
        ..service.answer(
            &Fetch {
                range: None,
                ..fetch.clone()
            },
            now,
        )
    };
    let Some((first, last)) = fetch.range else {
        return whole;
    };
    Reply {
        status: 206,
        body: whole.body[first as usize..=last as usize].to_vec(),
        ..whole
    }
}

/// How many bytes the servers sent.
fn cost(world: &World) -> usize {
    world.sent.iter().map(|(_, bytes)| bytes).sum()
}

#[test]
fn a_download_that_breaks_goes_on_where_it_ended() {
    let service = Service {
        qualities: vec![8_000],
        count: 12,
        ..Service::default()
    };
    // Every connection breaks after so much, or none does.
    let play = |most: Option<usize>| {
        let server = service.clone();
        let mut world = through(&service, move |fetch, now| {
            let reply = exact(&server, fetch, now);
            let breaks =
                most.filter(|most| fetch.reason == Reason::Media && reply.body.len() > *most);
            Some(Reply { breaks, ..reply })
        });
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        assert_true_to(&world, &service);
        assert_eq!(world.gaps, [Duration::ZERO; 2]);
        cost(&world)
    };
    let whole = play(None);
    assert_eq!(play(Some(300_000)), whole);
}

#[test]
fn a_viewer_who_comes_back_gets_the_rest_of_a_download() {
    let service = Service {
        qualities: vec![40_000],
        count: 40,
        ..Service::default()
    };
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| Some(exact(&server, fetch, now)));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.until("half a segment", |world| {
        let media = world.sent.last();
        media.is_some_and(|(fetch, bytes)| fetch.reason == Reason::Media && *bytes > 500_000)
    });
    let left = world.sent.last().unwrap().clone();
    world.send(Event::Seek(ms(60_000)));
    world.run(0.1);
    world.send(Event::Seek(ms(1_000)));
    world.until("playback", World::is_playing);
    world.run(2.0);
    let again = |fetch: &&Fetch| fetch.address == left.0.address;
    let requests: Vec<_> = world.requests.iter().map(|(_, fetch)| fetch).collect();
    let last = requests.iter().rev().copied().find(again).unwrap();
    assert_eq!(last.range.map(|range| range.0), Some(left.1 as u64));
}

#[test]
fn the_rest_of_another_file_is_not_put_behind_a_beginning() {
    let service = Service {
        qualities: vec![8_000],
        count: 12,
        ..Service::default()
    };
    // Another version, no name, no part, or all of it once more.
    for trouble in 0..4 {
        let server = service.clone();
        let mut world = through(&service, move |fetch, now| {
            let reply = exact(&server, fetch, now);
            Some(match (fetch.range, trouble) {
                (None, _) if now > START + wait(1_000) && fetch.reason == Reason::Media => Reply {
                    breaks: (now.as_millis() % 3 == 0).then_some(200_000),
                    ..reply
                },
                (Some(_), 0) => Reply {
                    version: Some("\"b\""),
                    ..reply
                },
                (Some(_), 1) => Reply {
                    version: None,
                    ..reply
                },
                (Some(_), 2) => Reply::status(416),
                (Some(_), _) => {
                    let whole = Fetch {
                        range: None,
                        ..fetch.clone()
                    };
                    exact(&server, &whole, now)
                }
                _ => reply,
            })
        });
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        assert_true_to(&world, &service);
        assert_eq!(world.gaps, [Duration::ZERO; 2]);
        assert!(
            world
                .requests
                .iter()
                .any(|(_, fetch)| fetch.range.is_some())
        );
    }
}

#[test]
fn a_delivery_network_that_misses_its_server_for_a_moment_is_not_noticed() {
    for status in [500, 507, 520, 522, 530] {
        let service = Service {
            count: 40,
            ..Service::default()
        };
        let away = START + wait(2_000)..START + wait(5_000);
        let mut world = through(&service, move |_, now| {
            away.contains(&now).then(|| Reply::status(status))
        });
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert_true_to(&world, &service);
    }
}

#[test]
fn a_request_that_a_server_forgets_is_sent_again_in_time() {
    let service = Service {
        count: 20,
        ..Service::default()
    };
    let number = Cell::new(0);
    let mut world = through(&service, move |fetch, _| {
        number.set(number.get() + u32::from(fetch.reason == Reason::Media));
        // The setup and two segments, and then nothing.
        (number.get() == 4).then(|| {
            number.set(5);
            Reply {
                silent: true,
                ..Reply::default()
            }
        })
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
}

#[test]
fn a_backup_takes_over_from_a_server_that_fails() {
    for (from, silent) in [(0, false), (4_000, false), (0, true), (4_000, true)] {
        let service = Service {
            count: 40,
            ..Service::default()
        };
        let server = service.clone();
        let source = Source {
            backups: vec!["https://b.test/main.m3u8".to_owned()],
            ..source()
        };
        let answer = move |fetch: &Fetch, now| {
            if fetch.address.starts_with("https://a.") && now >= START + wait(from) {
                return Reply {
                    silent,
                    ..Reply::status(503)
                };
            }
            server.answer(fetch, now)
        };
        let mut world = World::new(source, Preferences::default(), answer);
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        assert_true_to(&world, &service);
        assert_eq!(world.gaps, [Duration::ZERO; 2]);
        let last = &world.requests.last().unwrap().1;
        assert!(last.address.starts_with("https://b."), "{last:?}");
    }
}

#[test]
fn a_silent_variant_or_setup_does_not_hold_up_a_seek() {
    for name in ["v0.m3u8", "init.mp4"] {
        let service = Service::default();
        let missed = Cell::new(false);
        let mut world = through(&service, move |fetch, _| {
            (fetch.address.ends_with(name) && !missed.replace(true)).then(|| Reply {
                silent: true,
                ..Reply::default()
            })
        });
        world.send(Event::Play);
        // A seek can abandon the setup. Wait for it before moving the playhead.
        if name == "init.mp4" {
            world.run(5.);
            assert!(world.is_playing(), "{}", world.story());
        } else {
            world.run(0.5);
        }
        world.send(Event::Seek(ms(3_300)));
        world.run(9.);
        assert!(world.is_playing(), "{}", world.story());
        assert!(world.position() > ms(3_300));
    }
}

#[test]
fn a_server_that_takes_long_to_answer_still_plays() {
    for name in ["v0.m3u8", "init.mp4"] {
        let service = Service::default();
        let server = service.clone();
        let mut world = through(&service, move |fetch, now| {
            let slow = fetch.address.ends_with(name);
            slow.then(|| {
                let mut answer = server.answer(fetch, now);
                answer.grows = vec![(now + wait(6_000), answer.body.len())];
                answer
            })
        });
        world.send(Event::Play);
        world.run(15.);
        assert!(world.is_playing(), "{name}: {}", world.story());
    }
}

#[test]
fn a_server_that_never_answers_is_an_error() {
    let mut world = through(&Service::default(), |_, _| {
        Some(Reply {
            silent: true,
            ..Reply::default()
        })
    });
    world.send(Event::Play);
    world.until("an error", |world| world.status() == Status::Failed);
    let failed = |news: &News| matches!(news, News::Failed(Error::Timeout));
    assert!(world.news.iter().any(|(_, news)| failed(news)));
    // Nobody waits for the platform to give up.
    assert!(world.now <= START + wait(21_000));
}

#[test]
fn a_stream_that_names_two_servers_plays_from_the_one_that_answers() {
    for silent in [false, true] {
        let service = Service {
            count: 40,
            ..Service::default()
        };
        let server = service.clone();
        let mut world = through(&service, move |fetch, now| {
            if fetch.address.ends_with("main.m3u8") {
                // Every quality again, from elsewhere.
                let main = String::from_utf8(server.answer(fetch, now).body).unwrap();
                let again = main.lines().filter(|line| *line != "#EXTM3U");
                let again = again.map(|line| line.replace("v0.m3u8", "https://b.test/v0.m3u8"));
                let again: Vec<_> = again.collect();
                return Some(Reply::ok(
                    format!("{main}{}\n", again.join("\n")).into_bytes(),
                ));
            }
            let away = fetch.address.starts_with("https://a.") && now >= START + wait(3_000);
            away.then(|| Reply {
                silent,
                ..Reply::default()
            })
        });
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert_true_to(&world, &service);
        let last = &world.requests.last().unwrap().1;
        assert!(last.address.starts_with("https://b."), "{last:?}");
    }
}

#[test]
fn a_service_steers_its_viewers_to_another_server() {
    let service = Service {
        count: 40,
        ..Service::default()
    };
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| {
        if fetch.address.starts_with("https://steer.") {
            // It learns nothing about the viewer from cookies.
            assert!(fetch.anonymous && fetch.fresh && fetch.reason == Reason::Service);
            let first = if now < START + wait(5_000) { "a" } else { "b" };
            let text =
                format!("{{\"VERSION\":1,\"TTL\":10,\"PATHWAY-PRIORITY\":[\"{first}\",\"a\"]}}");
            return Some(Reply::ok(text.into_bytes()));
        }
        fetch.address.ends_with("main.m3u8").then(|| {
            let main = String::from_utf8(server.answer(fetch, now).body).unwrap();
            let on = |name: &str| {
                let lines = main.lines().skip(1).map(|line| {
                    let line = line.replace("v0.", &format!("https://{name}.test/v0."));
                    line.replace("BANDWIDTH", &format!("PATHWAY-ID=\"{name}\",BANDWIDTH"))
                });
                lines.collect::<Vec<_>>().join("\n")
            };
            let text = format!(
                "#EXTM3U\n#EXT-X-CONTENT-STEERING:SERVER-URI=\"https://steer.test/\",\
                 PATHWAY-ID=\"a\"\n{}\n{}\n",
                on("a"),
                on("b")
            );
            Reply::ok(text.into_bytes())
        })
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
    let media = world.requests.iter().map(|(_, fetch)| fetch);
    let media = media.filter(|fetch| fetch.reason == Reason::Media);
    let servers: Vec<_> = media.map(|fetch| &fetch.address[..14]).collect();
    assert!(servers.is_sorted() && servers[0] == "https://a.test");
    assert_eq!(servers.last(), Some(&"https://b.test"));
}

#[test]
fn protected_smooth_streaming_is_unsupported_and_a_broken_manifest_is_not() {
    let manifest = |inside: &str| {
        let text =
            format!("<SmoothStreamingMedia Duration=\"40000000\">{inside}</SmoothStreamingMedia>");
        Reply::ok(text.into_bytes())
    };
    let locked = manifest("<Protection><ProtectionHeader/></Protection>");
    for (reply, declined) in [(locked, true), (manifest("<StreamIndex/>"), false)] {
        let mut world = through(&Service::default(), move |_, _| Some(reply.clone()));
        world.send(Event::Play);
        world.until("an error", |world| {
            let last = world.news.last().map(|(_, news)| news);
            matches!(last, Some(News::Failed(_) | News::Declined(_)))
        });
        let last = &world.news.last().unwrap().1;
        let by_name = matches!(last, News::Declined("encrypted Smooth Streaming"));
        assert_eq!(by_name, declined, "{last:?}");
        assert_eq!(
            matches!(last, News::Failed(Error::Media(_))),
            !declined,
            "{last:?}"
        );
    }
}

#[test]
fn an_address_without_a_show_is_an_error_at_once() {
    for (reply, http) in [
        (Reply::status(404), true),
        (Reply::status(403), true),
        (Reply::ok(b"<html>not a playlist</html>".to_vec()), false),
        (Reply::ok(Vec::new()), false),
        (Reply::ok(b"#EXTM3U\n".to_vec()), false),
    ] {
        let mut world = through(&Service::default(), move |_, _| Some(reply.clone()));
        world.send(Event::Play);
        world.until("an error", |world| {
            let last = world.news.last().map(|(_, news)| news);
            matches!(last, Some(News::Failed(_) | News::Declined(_)))
        });
        let last = &world.news.last().unwrap().1;
        assert_eq!(
            matches!(last, News::Failed(Error::Http(_))),
            http,
            "{last:?}"
        );
        assert!(world.now < START + wait(20_000));
    }
}

#[test]
fn a_paused_viewer_does_not_bring_back_a_lost_connection() {
    let service = Service {
        count: 100,
        ..Service::default()
    };
    let mut world = away(&service, 3_000, 90_000);
    world.send(Event::Play);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    world.send(Event::Pause);
    assert_eq!(world.status(), Status::Paused);
    let requests = world.requests.len();
    world.run(60.0);
    assert_eq!(world.requests.len(), requests);
    // Whoever goes somewhere else in the meantime starts there.
    world.send(Event::Seek(ms(120_000)));
    assert_eq!(world.position(), ms(120_000));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(ms(120_000), ms(100)));
    assert_shows(&world, &service, world.position());
}

#[test]
fn a_paused_viewer_who_goes_somewhere_connects_again() {
    let service = Service {
        count: 100,
        ..Service::default()
    };
    let mut world = away(&service, 3_000, 90_000);
    world.send(Event::Play);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    world.send(Event::Pause);
    let lost = |world: &World| {
        let lost = |news: &&(Duration, News)| matches!(news.1, News::Lost(_));
        world.news.iter().filter(lost).count()
    };
    let before = lost(&world);
    // The server is still away. Whoever waits for the position hears that it will not come.
    world.send(Event::Seek(ms(120_000)));
    world.until("the answer", |world| lost(world) > before);
    assert_eq!(world.status(), Status::Paused);
    assert_eq!(world.position(), ms(120_000));
    let requests = world.requests.len();
    world.run(30.0);
    assert_eq!(world.requests.len(), requests);
    // Once it is back, the same shows the picture. Nothing plays.
    world.run(60.0);
    world.send(Event::Seek(ms(150_000)));
    world.until("the picture", |world| {
        world.status() == Status::Paused && !world.player.buffered().is_empty()
    });
    world.run(1.0);
    assert_eq!(world.position(), ms(150_000));
    assert_eq!(world.rate, 0.0);
    assert_shows(&world, &service, world.position());
    // And it plays from there.
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(ms(150_000), ms(100)));
}

#[test]
fn a_viewer_who_wants_to_play_while_the_source_opens_again_does_not_wait_twice() {
    let service = Service {
        count: 100,
        ..Service::default()
    };
    let mut world = away(&service, 3_000, 60_000);
    world.send(Event::Play);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    world.send(Event::Pause);
    world.run(60.0);
    world.send(Event::Seek(ms(120_000)));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.position().is_near(ms(120_000), ms(100)));
    assert_shows(&world, &service, world.position());
}

#[test]
fn media_that_an_output_refuses_is_loaded_again_and_then_left_out() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut world = playing(&service, 4.5);
    // Also before the first picture, because another quality can play.
    world.player.lands();
    for _ in 0..2 {
        world.lose(Lane::Picture);
        world.send(Event::Refused(Lane::Picture));
        world.until("playback", World::is_playing);
        world.run(1.0);
    }
    assert!(
        world
            .news
            .iter()
            .all(|(_, news)| !matches!(news, News::Failed(_)))
    );
    // The second time it was not taken from a cache.
    let fresh = world.requests.iter().filter(|(_, fetch)| fetch.fresh);
    assert!(fresh.count() > 0);
    // An output that refuses everything is an error in the end.
    for _ in 0..40 {
        world.lose(Lane::Picture);
        world.send(Event::Refused(Lane::Picture));
        world.run(1.0);
    }
    assert_eq!(world.status(), Status::Failed);
}

#[test]
fn a_live_show_comes_back_at_its_edge() {
    let service = live(301, 8);
    let mut world = away(&service, 3_000, 50_000);
    world.send(Event::Play);
    world.until("a new try", |world| {
        matches!(world.status(), Status::Reconnecting { .. })
    });
    world.until("playback", World::is_playing);
    world.run(20.0);
    assert!(world.is_playing());
    let (.., end, live, _) = world.timeline().map(|t| ((), t.1, t.2, ())).unwrap();
    assert!(live && end - world.position() < ms(17_000));
}

/// Media that is broken in some way.
fn with_media(mut change: impl FnMut(&mut Vec<u8>, usize) + 'static) -> World {
    let service = Service {
        sound: Sound::Apart,
        ..Service::default()
    };
    let server = service.clone();
    let mut number = 0;
    let mut world = through(&service, move |fetch, now| {
        let mut reply = server.answer(fetch, now);
        if fetch.address.contains("/v0/") {
            number += 1;
            change(&mut reply.body, number);
        }
        Some(reply)
    });
    world.needs = [false, false];
    world.send(Event::Play);
    world
}

#[test]
fn damaged_media_ends_in_an_error_and_not_in_a_loop() {
    let changes: [fn(&mut Vec<u8>, usize); 7] = [
        |bytes, _| bytes.clear(),
        |bytes, _| bytes.truncate(bytes.len() / 2),
        |bytes, _| bytes.truncate(3),
        |bytes, _| bytes.fill(0xff),
        |bytes, _| bytes.fill(0),
        |bytes, number| {
            let at = number * 7 % 60;
            bytes[at] ^= 0xff;
        },
        // The length of the first box is all that there can be.
        |bytes, _| bytes[..4].fill(0xff),
    ];
    for (at, change) in changes.into_iter().enumerate() {
        let mut world = with_media(change);
        let end = world.now + wait(120_000);
        while world.now < end && !matches!(world.status(), Status::Failed | Status::Ended) {
            world.run(0.5);
        }
        assert!(world.requests.len() < 400, "{at}: {}", world.requests.len());
    }
}

#[test]
fn a_film_missing_its_first_segment_starts_at_the_first_picture() {
    let service = Service {
        sound: Sound::Apart,
        length: 2_000,
        ..Service::default()
    };
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| {
        if fetch.address.ends_with("v0/0.m4s") {
            return Some(Reply::ok(vec![0; 3200]));
        }
        if fetch.address.ends_with("a0/1.m4s") {
            let mut answer = server.answer(fetch, now);
            answer.grows = vec![(now + wait(800), answer.body.len())];
            return Some(answer);
        }
        None
    });
    world.send(Event::Play);
    world.until("a picture", |world| world.is_playing());
    assert!(world.position() >= ms(1_950), "{}", world.story());
}

#[test]
fn one_damaged_segment_is_loaded_again() {
    let damaged = Rc::new(Cell::new(0));
    let seen = Rc::clone(&damaged);
    let service = Service::default();
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| {
        let bad = fetch.address.ends_with("/5.m4s") && seen.get() == 0;
        bad.then(|| {
            seen.set(1);
            let mut reply = server.answer(fetch, now);
            reply.body.truncate(500);
            reply
        })
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(world.gaps, [Duration::ZERO; 2]);
    assert_true_to(&world, &service);
}

#[test]
fn a_key_that_does_not_fit_is_an_error() {
    let service = Service {
        transport: true,
        key: true,
        ..Service::default()
    };
    let bodies = [Vec::new(), vec![1; 15], vec![1; 16], vec![1; 4_000]];
    for body in bodies {
        let mut world = through(&service, move |fetch, _| {
            let key = fetch.reason == Reason::Key;
            key.then(|| Reply::ok(body.clone()))
        });
        world.send(Event::Play);
        world.until("an error", |world| {
            let last = world.news.last().map(|(_, news)| news);
            matches!(last, Some(News::Failed(_) | News::Declined(_)))
        });
        assert_eq!(world.screens[0].taken, 0);
    }
}

#[test]
fn a_locked_segment_that_was_cut_is_damaged() {
    let service = Service {
        transport: true,
        key: true,
        ..Service::default()
    };
    let server = service.clone();
    let cut = Cell::new(false);
    let mut world = through(&service, move |fetch, now| {
        let first = fetch.address.ends_with("/3.ts") && !cut.replace(true);
        first.then(|| {
            let mut reply = server.answer(fetch, now);
            reply.body.truncate(reply.body.len() - 7);
            reply
        })
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_true_to(&world, &service);
    assert_eq!(lock(&[1; 32], &KEY, 0).len(), 48);
}

#[test]
fn events_that_nobody_expects_change_nothing() {
    let service = Service::default();
    let mut world = playing(&service, 2.0);
    let before = world.requests.len();
    world.send(Event::Received {
        id: 9_999,
        bytes: &[1, 2, 3],
    });
    world.send(Event::Finished(0));
    world.send(Event::Broke {
        id: 77,
        cause: Cause::Timeout,
    });
    world.send(Event::Inspected(vec![true; 3]));
    world.send(Event::Play);
    world.send(Event::Tick);
    assert_eq!(world.requests.len(), before);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
}

#[test]
fn a_device_without_a_decoder_says_what_is_missing() {
    let service = Service::default();
    let mut world = open(&service);
    world.decodes = |_| false;
    world.send(Event::Play);
    world.run(3.0);
    let declined = |news: &News| matches!(news, News::Declined(_) | News::Failed(_));
    let last = &world.news.last().unwrap().1;
    assert!(declined(last), "{last:?}");
    assert_eq!(world.media().len(), 0);
}

#[test]
fn a_segment_can_be_in_its_own_address() {
    // Here it makes no sense, so another one takes its place.
    let service = Service::default();
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| {
        fetch.address.ends_with("v0.m3u8").then(|| {
            let list = String::from_utf8(server.answer(fetch, now).body).unwrap();
            let list = list.replace("v0/3.m4s", "data:video/mp4;base64,AAAA");
            Reply::ok(list.into_bytes())
        })
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_true_to(&world, &service);
}

/// Dice that the server and the viewer share.
#[derive(Clone)]
struct Shared(Rc<RefCell<Dice>>);

impl Shared {
    fn roll(&self, sides: u64) -> u64 {
        self.0.borrow_mut().roll(sides)
    }
}

/// Everything that can happen, in any order, while the server fails now and then.
pub fn torment(
    name: &str,
    server: impl FnMut(&Fetch, Duration) -> Reply + 'static,
    seed: u64,
) -> World {
    torment_as(name, server, seed, |_| ())
}

/// The same for a player that somebody prepares.
pub fn torment_as(
    name: &str,
    mut server: impl FnMut(&Fetch, Duration) -> Reply + 'static,
    seed: u64,
    prepare: impl FnOnce(&mut World),
) -> World {
    let dice = Shared(Rc::new(RefCell::new(Dice(seed * 7_919))));
    let theirs = dice.clone();
    let answer = move |fetch: &Fetch, now| match theirs.roll(25) {
        0 => Reply::default(),
        1 => Reply::status(500),
        _ => server(fetch, now),
    };
    let source = Source {
        address: format!("https://a.test/{name}"),
        ..source()
    };
    let mut world = World::new(source, Preferences::default(), answer);
    if name.ends_with(".ts") {
        world.player.alone();
    }
    world.needs = [false; 2];
    prepare(&mut world);
    for _ in 0..60 {
        let lane = Lane::ALL[dice.roll(2) as usize];
        match dice.roll(11) {
            0 | 1 => world.send(Event::Play),
            2 => world.send(Event::Pause),
            3 | 4 => world.send(Event::Seek(ms(dice.roll(90_000) as i64))),
            5 => world.send(Event::Rate(dice.roll(5) as f64 / 2.0)),
            6 => world.send(Event::Select {
                lane,
                choice: Some(dice.roll(3) as usize).filter(|at| *at < 2),
            }),
            7 => world.lose(lane),
            8 => world.cut(),
            9 => world.send(Event::Subtitle {
                choice: (dice.roll(2) == 0).then_some(0),
                delay: ms(dice.roll(3_000) as i64 - 1_500),
            }),
            _ => world.run(3.0),
        }
        world.run(dice.roll(100) as f64 / 100.0);
    }
    // Nobody can recover from an error before there was a picture.
    let failed = world.status() == Status::Failed;
    assert!(
        !failed || world.screens[0].taken == 0,
        "{seed} {}",
        world.story()
    );
    if !failed {
        world.send(Event::Rate(1.0));
    }
    world
}

#[test]
fn no_order_of_events_breaks_a_film() {
    for seed in 1..=12 {
        let service = Service {
            count: 40,
            transport: seed % 3 == 0,
            bare: seed % 2 == 0,
            sound: [Sound::Apart, Sound::Inside][seed as usize % 2],
            languages: vec!["en", "de"],
            qualities: vec![2_000, 8_000],
            texts: seed % 4 == 0,
            captions: seed % 4 == 1,
            breaks: if seed % 5 == 0 {
                vec![20, 33]
            } else {
                Vec::new()
            },
            ..Service::default()
        };
        let dash = service.sound == Sound::Apart && !service.transport && seed % 5 > 0;
        let name = if dash { "main.mpd" } else { "main.m3u8" };
        let server = service.clone();
        let server = move |fetch: &Fetch, now| server.answer(fetch, now);
        let mut world = torment_as(name, server, seed, |world| world.shares = seed % 4 < 2);
        if world.status() == Status::Failed {
            continue;
        }
        // Afterwards it plays as if nothing had happened.
        world.send(Event::Seek(ms(60_000)));
        world.send(Event::Play);
        world.until("playback", |world| {
            let last = world.sets.last().unwrap();
            world.is_playing() && last.is_near(ms(60_000), ms(150))
        });
        assert_shows(&world, &service, world.position());
    }
}

#[test]
fn no_order_of_events_breaks_a_live_show() {
    for seed in 1..=9 {
        let mut service = Service {
            sound: Sound::Apart,
            length: 4_000,
            ..live(300, 30)
        };
        service.live = service.live.map(|live| Live {
            part: [None, Some(400)][seed as usize % 2],
            ..live
        });
        let name = if seed % 3 == 0 {
            "main.mpd"
        } else {
            "main.m3u8"
        };
        let server = service.clone();
        let server = move |fetch: &Fetch, now| server.answer(fetch, now);
        let mut world = torment_as(name, server, seed, |world| world.shares = seed % 4 < 2);
        if world.status() == Status::Failed {
            continue;
        }
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        let (_, end, ..) = world.timeline().unwrap();
        world.send(Event::Seek(end));
        world.run(20.0);
        assert!(world.is_playing(), "{seed} {}", world.story());
        let far = behind(&world, &service);
        assert!(far < 20.0, "{seed} {far}");
    }
}

#[test]
fn a_stream_that_nobody_here_can_unpack_is_for_another_player() {
    // Either from the start, or once the first segment was played.
    for first in [0, 2] {
        let service = Service {
            transport: true,
            count: 40,
            ..Service::default()
        };
        let mut world = through(&service, move |fetch, _| {
            let (_, name) = fetch.address.rsplit_once('/')?;
            let number: u64 = name.strip_suffix(".ts")?.parse().ok()?;
            // Whole packets that belong to nothing.
            let strange = [vec![0x47, 0x1f, 0xff, 0x10], vec![0; 184]].concat();
            (number >= first).then(|| Reply::ok(strange.repeat(50)))
        });
        world.send(Event::Play);
        world.until("an answer", |world| {
            let last = world.news.last().map(|(_, news)| news);
            matches!(last, Some(News::Declined(_)))
        });
        assert!(world.position() <= ms(4_100));
        assert_eq!(world.rate, 0.0);
    }
}

#[test]
fn a_viewer_who_seeks_while_a_server_is_silent_gets_there_once_it_speaks() {
    let service = Service {
        count: 6,
        sound: Sound::Apart,
        qualities: vec![2_000, 8_000],
        ..Service::default()
    };
    for seed in 1..60 {
        let mut dice = Dice(seed);
        let is_silent = Rc::new(Cell::new(true));
        let silent = is_silent.clone();
        let mut world = through(&service, move |fetch, _| {
            let is_later = (2..6).any(|part| fetch.address.contains(&format!("/{part}.")));
            (silent.get() && is_later).then(|| Reply {
                waits: true,
                ..Reply::default()
            })
        });
        world.player.set_reserve(ms(180));
        world.send(Event::Seek(ms(3_300)));
        world.send(Event::Play);
        world.until("a wait", |world| {
            world.status() == Status::Buffering && world.picture().is_some()
        });
        world.run(dice.roll(200) as f64 / 1_000.);
        let is_back_first = dice.roll(3) == 0;
        is_silent.set(!is_back_first);
        let mut goal = Time::ZERO;
        for _ in 0..=dice.roll(3) {
            goal = ms(dice.roll(110) as i64 * 100);
            world.send(Event::Seek(goal));
            world.run(dice.roll(80) as f64 / 1_000.);
        }
        world.run(dice.roll(700) as f64 / 1_000.);
        is_silent.set(false);
        world.run(5.);
        let is_there = world.is_playing() || world.status() == Status::Ended;
        assert!(is_there, "{seed} {goal:?} {}", world.story());
        assert!(world.position() > goal, "{seed} {goal:?} {}", world.story());
    }
}
