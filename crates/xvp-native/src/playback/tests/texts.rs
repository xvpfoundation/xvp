//! Everything around the pictures and the sound: subtitles, captions, pictures for the
//! timeline and what a service marks on it.

use super::{
    clip,
    live::live,
    open, playing,
    service::Service,
    through,
    world::{Reply, World, ms},
};
use crate::playback::{Event, News, Preview};
use std::time::Duration;
use xvp_core::time::Time;

/// The lines that came, and where the clock was.
fn lines(world: &World) -> Vec<String> {
    let news = world.news.iter().filter_map(|(_, news)| match news {
        News::Cues(cues) => Some(cues),
        _ => None,
    });
    let text = news.map(|cues| cues.iter().map(|cue| cue.text.as_str()).collect::<String>());
    text.collect()
}

fn read(world: &mut World, choice: usize, delay: Time) {
    let choice = Some(choice);
    world.send(Event::Subtitle { choice, delay });
}

#[test]
fn subtitles_come_and_go_at_their_time() {
    for transport in [false, true] {
        let service = Service {
            texts: true,
            transport,
            ..Service::default()
        };
        let mut world = playing(&service, 4.0);
        assert!(lines(&world).is_empty(), "{:?}", lines(&world));
        read(&mut world, 0, Time::ZERO);
        world.until("a line", |world| !lines(world).is_empty());
        assert!(world.position().is_near(ms(4_500), ms(30)));
        world.until("no line", |world| lines(world).len() == 2);
        assert!(world.position().is_near(ms(5_500), ms(30)));
        world.run(4.0);
        assert_eq!(lines(&world), ["Line 2", "", "Line 3", "", "Line 4", ""]);
        // A viewer can move them, and turn them off. The last one is back.
        read(&mut world, 0, ms(700));
        world.until("a line", |world| lines(world).len() == 7);
        assert!(world.position() < ms(10_000));
        world.until("a line", |world| lines(world).len() == 9);
        assert_eq!(lines(&world)[6..], ["Line 4", "", "Line 5"]);
        assert!(world.position().is_near(ms(11_200), ms(30)));
        world.send(Event::Subtitle {
            choice: None,
            delay: Time::ZERO,
        });
        assert_eq!(lines(&world).last().map(String::as_str), Some(""));
        let count = lines(&world).len();
        world.run(4.0);
        assert_eq!(lines(&world).len(), count);
    }
}

#[test]
fn a_picture_that_is_prepared_early_has_its_own_line() {
    let service = Service {
        texts: true,
        ..Service::default()
    };
    let mut world = playing(&service, 4.0);
    read(&mut world, 0, ms(700));
    world.run(0.2);
    let texts = [5_100, 5_300, 6_300].map(|at| world.player.text_at(ms(at)));
    assert_eq!(texts, ["", "Line 2", ""]);
}

#[test]
fn a_seek_shows_the_subtitles_of_the_new_place() {
    let service = Service {
        texts: true,
        count: 60,
        ..Service::default()
    };
    let mut world = playing(&service, 1.0);
    read(&mut world, 0, Time::ZERO);
    world.run(1.0);
    for (to, line) in [(100_900, "Line 50"), (3_000, "Line 1"), (41_100, "Line 20")] {
        world.send(Event::Seek(ms(to)));
        world.until("playback", World::is_playing);
        world.run(0.2);
        assert_eq!(lines(&world).last().map(String::as_str), Some(line));
    }
}

#[test]
fn separate_subtitle_playlists_keep_their_own_clocks() {
    for transport in [false, true] {
        let service = Service {
            texts: true,
            transport,
            count: 60,
            ..Service::default()
        };
        let mut world = playing(&service, 2.);
        read(&mut world, 0, Time::ZERO);
        let second = |choice| Event::SecondSubtitle {
            choice,
            delay: ms(500),
        };
        world.send(second(Some(1)));
        for n in [45, 1, 33, 50, 5] {
            let at = n * 2_000;
            world.send(Event::Seek(ms(at + 700)));
            world.until("playback", World::is_playing);
            world.run(0.5);
            let text = |offset| world.player.text_at(ms(at + offset));
            assert_eq!(text(700), format!("Line {n}"));
            assert_eq!(text(1_200), format!("Line {n}\nZeile {n}"));
            assert_eq!(text(1_700), format!("Zeile {n}"));
        }
        world.send(second(None));
        assert_eq!(world.player.text_at(ms(11_200)), "Line 5");
    }
}

#[test]
fn two_services_in_the_same_stream_follow_a_seek_together() {
    for transport in [false, true] {
        let service = Service {
            captions: true,
            transport,
            count: 60,
            ..Service::default()
        };
        let mut world = playing(&service, 2.);
        read(&mut world, 0, Time::ZERO);
        world.send(Event::SecondSubtitle {
            choice: Some(1),
            delay: Time::ZERO,
        });
        world.send(Event::Seek(ms(90_500)));
        world.until("playback", World::is_playing);
        world.run(0.1);
        let at = service.clock(45) / 1000;
        assert_eq!(
            world.player.text_at(world.position()),
            format!("{at:04}\nD{at:04}")
        );
        world.send(Event::SecondSubtitle {
            choice: None,
            delay: Time::ZERO,
        });
        assert_eq!(world.player.text_at(world.position()), format!("{at:04}"));
    }
}

#[test]
fn captions_in_the_picture_are_read() {
    // The old way and the digital one.
    for (transport, choice, letter) in [
        (false, 0, ""),
        (true, 0, ""),
        (false, 1, "D"),
        (true, 1, "D"),
    ] {
        let service = Service {
            captions: true,
            transport,
            count: 60,
            breaks: vec![4],
            ..Service::default()
        };
        let mut world = playing(&service, 2.0);
        read(&mut world, choice, Time::ZERO);
        world.run(9.0);
        // The second of the clock in which a segment begins.
        let mut seen = lines(&world);
        // Its letters come in pairs.
        seen.retain(|line| line != "00");
        let expected = [12, 14, 16, 17].map(|at| [format!("{letter}{at:04}"), String::new()]);
        assert!(seen.starts_with(expected.as_flattened()), "{seen:?}");
        world.send(Event::Seek(ms(90_500)));
        world.until("playback", World::is_playing);
        world.run(0.1);
        let second = service.clock(45) / 1000;
        assert_eq!(lines(&world).last(), Some(&format!("{letter}{second:04}")));
    }
}

#[test]
fn the_timeline_has_pictures() {
    let service = Service {
        frames: true,
        count: 60,
        ..Service::default()
    };
    let mut world = playing(&service, 1.0);
    world.send(Event::Preview(Some(ms(80_900))));
    let preview = |world: &World| {
        world.news.iter().rev().find_map(|(_, news)| match news {
            News::Preview(preview) => preview.clone(),
            _ => None,
        })
    };
    world.until("a picture", |world| preview(world).is_some());
    let Some(Preview::Frames(frames)) = preview(&world) else {
        panic!("no pictures");
    };
    // Only the first picture of a segment is here.
    assert_eq!(frames.len(), 1);
    assert!(frames[0].key && frames[0].shown);
    let label = clip::read(frames[0].data.bytes().unwrap());
    assert_eq!(label.at, ms(service.clock(40)));
    world.run(5.0);
    world.assert_smooth();
}

#[test]
fn a_service_marks_places_and_dates() {
    let service = Service {
        more: "#EXT-X-DATERANGE:ID=\"ad\",CLASS=\"break\",\
               START-DATE=\"2026-12-24T04:05:00Z\",DURATION=4\n"
            .to_owned(),
        ..live(300, 8)
    };
    let mut world = playing(&service, 1.0);
    let range = world.news.iter().find_map(|(_, news)| match news {
        News::Range { start, range } => Some((*start, range.id.clone())),
        _ => None,
    });
    let date = world.news.iter().rev().find_map(|(_, news)| match news {
        News::Date(date) => *date,
        _ => None,
    });
    let (start, name) = range.unwrap();
    assert_eq!(name, "ad");
    // The show was on for five minutes at that date.
    let expected = date.unwrap() + start;
    assert_eq!(expected, ms(1_798_084_800_000 + 300_000));
    world.run(3.0);
    assert_eq!(world.gaps, [Duration::ZERO; 2]);
}

#[test]
fn a_stream_without_pictures_for_the_timeline_says_so() {
    let mut world = open(&Service::default());
    world.send(Event::Preview(Some(ms(1_000))));
    world.run(2.0);
    world.send(Event::Preview(Some(ms(3_000))));
    world.run(2.0);
    let none = world
        .news
        .iter()
        .filter(|(_, news)| *news == News::Preview(None));
    assert!(none.count() > 0);
}

#[test]
fn an_image_can_hold_many_pictures_for_the_timeline() {
    let service = Service::default();
    let server = service.clone();
    let mut world = through(&service, move |fetch, now| {
        let name = fetch.address.rsplit('/').next()?;
        let text = match name {
            "main.m3u8" => {
                let mut main = server.answer(fetch, now).body;
                main.extend(
                    b"#EXT-X-IMAGE-STREAM-INF:BANDWIDTH=9000,RESOLUTION=160x90,\
                      CODECS=\"jpeg\",URI=\"images.m3u8\"\n",
                );
                main
            }
            "images.m3u8" => b"#EXTM3U\n#EXT-X-TARGETDURATION:30\n#EXT-X-IMAGES-ONLY\n\
                #EXT-X-TILES:RESOLUTION=160x90,LAYOUT=5x3,DURATION=2\n\
                #EXTINF:30,\nall.jpg\n#EXT-X-ENDLIST\n"
                .to_vec(),
            "all.jpg" => b"all of the pictures".to_vec(),
            _ => return None,
        };
        Some(Reply::ok(text))
    });
    world.send(Event::Play);
    world.run(1.0);
    world.send(Event::Preview(Some(ms(16_500))));
    world.run(1.0);
    let preview = world.news.iter().find_map(|(_, news)| match news {
        News::Preview(preview) => preview.clone(),
        _ => None,
    });
    let Some(Preview::Cell {
        image,
        column,
        row,
        columns,
        rows,
    }) = preview
    else {
        panic!("{preview:?} {}", world.story());
    };
    assert_eq!(image.bytes(), Some(&b"all of the pictures"[..]));
    assert_eq!((column, row, columns, rows), (3, 1, 5, 3));
}
