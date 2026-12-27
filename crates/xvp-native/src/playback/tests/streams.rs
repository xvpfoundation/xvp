//! Films in segments.

use super::{
    START, assert_shows, assert_true_to,
    clip::{self, Shape, piece},
    number, open, open_dash, play_out, playing,
    service::{Service, Sound},
    source, through,
    world::{Reply, World, ms, wait},
};
use crate::playback::{Event, Fetch, Kind, Lane, News, Reason, Source, Status, index};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};
use xvp_core::{
    client_data::{ClientData, without},
    engine::Preferences,
    time::Time,
};

#[test]
fn a_film_in_segments_plays_to_its_end() {
    let world = play_out(&Service::default());
    // The clock was set once, and the outputs had nothing to drop.
    assert_eq!(world.sets, [Time::ZERO]);
    assert_eq!(world.screens[0].flushes + world.screens[1].flushes, 0);
    // 30 seconds with 25 pictures in each.
    assert_eq!(world.screens[0].taken, 750);
}

#[test]
fn a_long_film_does_not_pile_up() {
    let service = Service {
        count: 200,
        qualities: vec![6_000],
        ..Service::default()
    };
    let mut world = playing(&service, 60.0);
    let early = world.player.health();
    assert!(early.kept > 0 && early.speed > 0.0);
    world.run(240.0);
    world.send(Event::Tick);
    let late = world.player.health();
    assert!(late.kept < early.kept * 5 / 4, "{early:?} {late:?}");
    assert!(late.received > late.kept * 2, "{late:?}");
    let held = world.player.buffered();
    let ahead = held[0].1 - world.position();
    assert_eq!(held.len(), 1);
    assert!(late.buffered.is_near(ahead, ms(50)), "{late:?} {held:?}");
    assert!(ahead <= ms(60_000));
    assert!(world.position() - held[0].0 <= ms(60_000), "{held:?}");
}

#[test]
fn the_first_picture_is_there_before_the_segment() {
    // Two seconds of video need 1.6 to arrive.
    let service = Service {
        sound: Sound::Apart,
        qualities: vec![8_000],
        ..Service::default()
    };
    let mut world = open(&service);
    world.speed = 250_000.0;
    let wait_for = |world: &mut World| {
        let (from, had) = (world.now, world.screens[0].taken);
        world.until("a picture", |world| world.screens[0].taken > had);
        let early = world.now - from;
        world.until("the others", |world| world.screens[0].taken > had + 20);
        (early, world.now - from)
    };
    let (early, whole) = wait_for(&mut world);
    assert!(early * 2 < whole, "{early:?} of {whole:?}");
    // The decoder goes on behind it once the others are here.
    assert_eq!(world.screens[0].begins, [Time::ZERO]);

    // The same for a place in the middle of one that is not here yet.
    world.send(Event::Seek(ms(20_400)));
    let (early, whole) = wait_for(&mut world);
    assert!(early * 2 < whole, "{early:?} of {whole:?}");
    world.speed = 5_000_000.0;
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
}

#[test]
fn transport_streams_play_as_one_film() {
    let service = Service {
        transport: true,
        ..Service::default()
    };
    let world = play_out(&service);
    // Every segment brings a setup, but the outputs keep their decoders.
    for screen in &world.screens {
        assert_eq!((screen.formats.len(), screen.begins.len()), (1, 1));
    }
}

#[test]
fn sound_can_come_apart_alone_or_not_at_all() {
    for sound in [Sound::Apart, Sound::Alone, Sound::None] {
        for transport in [false, true] {
            let service = Service {
                sound,
                transport,
                ..Service::default()
            };
            let world = play_out(&service);
            let taken = [0, 1].map(|lane| world.screens[lane].taken > 0);
            let expected = [sound != Sound::Alone, sound != Sound::None];
            assert_eq!(taken, expected, "{sound:?}");
        }
    }
}

#[test]
fn sound_needs_no_container() {
    for sound in [Sound::Apart, Sound::Alone] {
        let world = play_out(&Service {
            sound,
            transport: true,
            bare: true,
            ..Service::default()
        });
        let screen = &world.screens[index(Lane::Sound)];
        assert_eq!((screen.formats.len(), screen.begins.len()), (1, 1));
    }
}

#[test]
fn sound_without_a_time_lies_where_the_list_says() {
    for sound in [Sound::Apart, Sound::Alone] {
        let service = Service {
            sound,
            transport: true,
            bare: true,
            ..Service::default()
        };
        let server = service.clone();
        let mut world = through(&service, move |fetch, now| {
            let mut reply = server.answer(fetch, now);
            if reply.body.starts_with(b"ID3") {
                let tag = 10 + usize::from(reply.body[9]);
                reply.body.drain(..tag);
            }
            Some(reply)
        });
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert!(world.position().is_near(ms(30_000), ms(50)));
        // 30 seconds with 48,000 samples in each, 1024 at a time.
        let sound = &world.screens[index(Lane::Sound)];
        assert_eq!((sound.taken, sound.begins.len()), (1_406, 1));
    }
}

/// Everything that the usual service has in a segment.
const BOTH: Shape = Shape {
    pictures: Some(2_000),
    sound: true,
    captions: false,
    mark: 0,
};
const SOUND: Shape = Shape {
    pictures: None,
    ..BOTH
};

#[test]
fn a_segment_can_begin_with_a_fragment_of_sound() {
    let service = Service::default();
    let server = service.clone();
    let mut world = through(&service, move |fetch, _| {
        let from = server.clock(number(fetch, ".m4s")?);
        let pictures = Shape {
            // They arrive a moment later.
            pictures: Some(20_000),
            sound: false,
            ..BOTH
        };
        let parts = [SOUND, pictures].map(|shape| piece(shape, from, from + 2_000, true));
        Some(Reply::ok(parts.concat()))
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
}

#[test]
fn pictures_can_begin_later_than_the_sound() {
    for transport in [true, false] {
        let service = Service {
            transport,
            ..Service::default()
        };
        let server = service.clone();
        let mut world = through(&service, move |fetch, _| {
            let make = if transport {
                clip::transport
            } else {
                |shape, from, until| piece(shape, from, until, true)
            };
            let end = if transport { ".ts" } else { ".m4s" };
            let from = server.clock(number(fetch, end).filter(|at| *at < 2)?);
            Some(Reply::ok(make(SOUND, from, from + 2_000)))
        });
        world.needs = [false, true];
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert_true_to(&world, &service);
        assert_eq!(world.screens[0].taken, 650);
    }
}

#[test]
fn pictures_can_change_within_a_segment() {
    let service = Service {
        transport: true,
        ..Service::default()
    };
    let server = service.clone();
    let mut world = through(&service, move |fetch, _| {
        let from = server.clock(number(fetch, ".ts").filter(|at| *at == 3)?);
        let mut bytes = clip::transport(BOTH, from, from + 1_000);
        let other = clip::transport(BOTH, from + 1_000, from + 2_000);
        bytes.extend(clip::another(other));
        Some(Reply::ok(bytes))
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
    let [pictures, sound] = &world.screens;
    // To the other format and back, without a sound of it.
    assert_eq!((pictures.formats.len(), pictures.taken), (3, 750));
    assert_eq!((sound.formats.len(), sound.begins.len()), (1, 1));
}

#[test]
fn a_setup_can_have_several_descriptions_that_segments_choose_from() {
    let service = Service::default();
    let made = service.clone();
    // Each segment changes to the other one half way.
    let server = move |fetch: &Fetch, _| {
        if fetch.address.ends_with("/init.mp4") {
            return Some(Reply::ok(clip::setup_with(2, BOTH)));
        }
        let from = made.clock(number(fetch, ".m4s")?);
        let halves = [
            clip::piece_with(1, BOTH, from, from + 1_000, true),
            clip::piece_with(2, BOTH, from + 1_000, from + 2_000, true),
        ];
        Some(Reply::ok(halves.concat()))
    };
    for start in [0, 7_400] {
        let mut world = through(&service, server.clone());
        world.send(Event::Seek(ms(start)));
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        world.assert_smooth();
        assert_true_to(&world, &service);
        let screen = &world.screens[index(Lane::Picture)];
        // From the half of the segment with that place. The decoder can have something of
        // the one before it already, which is here first.
        let least = (30_000 - start / 1_000 * 1_000) / 40;
        let most = (30_000 - start / 2_000 * 2_000) / 40;
        let taken = screen.taken as i64;
        assert!((least..=most).contains(&taken), "{taken}");
        assert_eq!(screen.formats.len(), screen.taken.div_ceil(25));
        for (label, level) in &screen.levels {
            let late = label.at.as_seconds() as i64 % 2;
            assert_eq!(
                i64::from(*level),
                i64::from(clip::SPS[3]) + late,
                "{label:?}"
            );
        }
    }
}

#[test]
fn a_setup_that_nobody_reads_is_for_another_quality() {
    let service = Service {
        qualities: vec![2_000, 8_000, 12_000],
        sound: Sound::Apart,
        ..Service::default()
    };
    // All of it is here, but not what it is meant to say.
    let through = |strange: fn(&str) -> bool| {
        through(&service, move |fetch, _| {
            let setup = fetch.address.ends_with("/init.mp4");
            let strange = setup && strange(&fetch.address);
            strange.then(|| Reply::ok(clip::atom(b"free", &[&[0; 100]])))
        })
    };
    let mut world = through(|address| !address.contains("/v1/") && !address.contains("/a0/"));
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
    assert!(world.seen.iter().all(|(_, label)| label.mark == 1));

    // If nobody reads any of them, another player may.
    let mut world = through(|address| !address.contains("/a0/"));
    world.send(Event::Play);
    let over = |world: &World| {
        let last = world.news.last().map(|(_, news)| news);
        matches!(last, Some(News::Failed(_) | News::Declined(_)))
    };
    world.until("a refusal", over);
    let last = world.news.last().map(|(_, news)| news);
    assert!(matches!(last, Some(News::Declined(_))), "{}", world.story());
}

#[test]
fn segments_can_be_parts_of_files_with_a_setup_in_front() {
    let service = Service {
        count: 12,
        breaks: vec![6],
        ..Service::default()
    };
    let mut list = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n".to_owned();
    let setup = clip::setup(BOTH);
    let mut files = HashMap::new();
    for (name, mut file, numbers) in [
        ("film.mp4", setup.clone(), 0..6),
        ("ad.mp4", clip::another(setup), 6..12),
    ] {
        let size = file.len();
        list +=
            &format!("#EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"{name}\",BYTERANGE=\"{size}@0\"\n");
        for number in numbers {
            let from = service.clock(number);
            let bytes = piece(BOTH, from, from + 2_000, true);
            let (size, at) = (bytes.len(), file.len());
            list += &format!("#EXTINF:2,\n#EXT-X-BYTERANGE:{size}@{at}\n{name}\n");
            file.extend(bytes);
        }
        files.insert(format!("https://a.test/{name}"), file);
    }
    list += "#EXT-X-ENDLIST\n";
    let mut world = through(&service, move |fetch, _| {
        let Some(file) = files.get(&fetch.address) else {
            return Some(Reply::ok(list.clone().into_bytes()));
        };
        let (first, last) = fetch.range.unwrap();
        Some(Reply {
            status: 206,
            total: Some(file.len() as u64),
            ..Reply::ok(file[first as usize..=last as usize].to_vec())
        })
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
    assert_eq!(world.screens[0].formats.len(), 2);
    assert_eq!(world.screens[0].taken, 600);
}

#[test]
fn a_film_plays_from_dash() {
    let service = Service {
        sound: Sound::Apart,
        qualities: vec![2_000, 6_000],
        ..Service::default()
    };
    let mut world = open_dash(&service);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
}

#[test]
fn radio_plays_from_dash_and_offers_no_pictures() {
    let mut world = open_dash(&Service {
        sound: Sound::Alone,
        ..Service::default()
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    let taken = [0, 1].map(|lane| world.screens[lane].taken > 0);
    assert_eq!(taken, [false, true]);
    let offers = world.news.iter().filter_map(|(_, news)| match news {
        News::Offer(offer) => Some((offer.pictures.len(), offer.sounds.len())),
        _ => None,
    });
    assert!(offers.eq([(0, 1)]));
}

/// Ten chunks of two seconds as Smooth Streaming, which has no setup and whose fragments
/// do not say when they are.
fn smooth_manifest() -> String {
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02X}")).collect::<String>();
    let private = format!("00000001{}00000001{}", hex(&clip::SPS), hex(&clip::PPS));
    let chunks = |at: fn(u64) -> u64| {
        let chunk = |n| format!("<c t=\"{}\" d=\"{}\"/>", at(n), at(n + 1) - at(n));
        (0..10).map(chunk).collect::<String>()
    };
    let video = chunks(|n| n * 180_000);
    // Whole blocks of sound.
    let audio = chunks(|n| (n * 96_000).div_ceil(1024) * 1024);
    format!(
        "<?xml version=\"1.0\"?><SmoothStreamingMedia MajorVersion=\"2\" Duration=\"200000000\">\
         <StreamIndex Type=\"video\" TimeScale=\"90000\" \
         Url=\"QualityLevels({{bitrate}})/Fragments(video={{start time}})\">\
         <QualityLevel Bitrate=\"480000\" FourCC=\"H264\" MaxWidth=\"640\" MaxHeight=\"360\" \
         CodecPrivateData=\"{private}\"/>{video}</StreamIndex>\
         <StreamIndex Type=\"audio\" TimeScale=\"48000\" \
         Url=\"QualityLevels({{bitrate}})/Fragments(audio={{start time}})\">\
         <QualityLevel Bitrate=\"80000\" FourCC=\"AACL\" SamplingRate=\"48000\" Channels=\"2\" \
         CodecPrivateData=\"1190\"/>{audio}</StreamIndex></SmoothStreamingMedia>"
    )
}

#[test]
fn a_film_plays_from_smooth_streaming() {
    let source = Source {
        address: "https://a.test/main.ism/Manifest".to_owned(),
        kind: Some(Kind::Stream),
        ..source()
    };
    let answer = |fetch: &Fetch, _| {
        let address = &fetch.address;
        if address.ends_with("/Manifest") {
            return Reply::ok(smooth_manifest().into_bytes());
        }
        // The mark of the player is not for the server.
        assert!(!address.contains('#'), "{address}");
        let time = address.rsplit(['=', ')']).nth(1).unwrap();
        let ticks: i64 = time.parse().unwrap();
        let video = address.contains("video=");
        let shape = Shape {
            pictures: video.then_some(2_000),
            sound: !video,
            captions: false,
            mark: 0,
        };
        let from = if video { ticks / 90 } else { ticks / 48 };
        let from = (from + 1_000) / 2_000 * 2_000;
        Reply::ok(clip::piece(shape, from, from + 2_000, true))
    };
    let mut world = World::new(source, Preferences::default(), answer);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    for (position, label) in &world.seen {
        assert!(
            label.at.is_near(*position, ms(60)),
            "{label:?} {position:?}"
        );
    }
    assert!(world.position().is_near(ms(20_000), ms(100)));
}

#[test]
fn radio_offers_its_qualities_as_sound() {
    let service = Service {
        sound: Sound::Alone,
        qualities: vec![1, 2_000],
        ..Service::default()
    };
    let mut world = open(&service);
    world.send(Event::Play);
    world.until("sound", World::is_playing);
    let offer = world.news.iter().find_map(|(_, news)| match news {
        News::Offer(offer) => Some(offer.clone()),
        _ => None,
    });
    let offer = offer.unwrap();
    assert_eq!((offer.pictures.len(), offer.sounds.len()), (0, 2));
    let chosen = |news: &News| {
        matches!(
            news,
            News::Chosen {
                lane: Lane::Sound,
                ..
            }
        )
    };
    assert!(world.news.iter().any(|(_, news)| chosen(news)));
    world.send(Event::Select {
        lane: Lane::Sound,
        choice: Some(1),
    });
    world.run(3.0);
    assert_eq!(world.sound().map(|label| label.mark), Some(1));
}

#[test]
fn a_list_that_promises_a_little_too_much_does_not_delay_a_pause_for_media() {
    // The sound of a segment ends with its last frame, somewhere near to where the list
    // says.
    for last in 4..8 {
        let service = Service {
            sound: Sound::Apart,
            count: 30,
            ..Service::default()
        };
        let mut world = through(&service, move |fetch, _| {
            let is_late = number(fetch, ".m4s").is_some_and(|number| number > last);
            let is_silent = is_late && fetch.address.contains("/a0/");
            is_silent.then(|| Reply {
                silent: true,
                ..Reply::default()
            })
        });
        world.player.set_reserve(ms(400));
        world.send(Event::Play);
        world.until("playback", World::is_playing);
        world.until("the pause", |world| world.status() == Status::Buffering);
        let left = world.player.health().buffered;
        assert!(left > ms(390) && left < ms(500), "{last} {left:?}");
    }
}

#[test]
fn encrypted_segments_open_with_their_key() {
    for transport in [false, true] {
        let service = Service {
            transport,
            key: true,
            ..Service::default()
        };
        let world = play_out(&service);
        let keys = world
            .requests
            .iter()
            .filter(|(_, f)| f.reason == Reason::Key);
        assert_eq!(keys.count(), 1);
    }
}

#[test]
fn ads_from_another_recording_play_without_a_gap() {
    for transport in [false, true] {
        for sound in [Sound::Inside, Sound::Apart] {
            let service = Service {
                transport,
                sound,
                breaks: vec![4, 6],
                ..Service::default()
            };
            let world = play_out(&service);
            // The decoders begin anew with every recording.
            for screen in &world.screens {
                let at = &screen.begins;
                assert_eq!(at.len(), 3, "{at:?}");
                assert!(at[1].is_near(ms(8_000), ms(50)), "{at:?}");
                assert!(at[2].is_near(ms(12_000), ms(50)), "{at:?}");
            }
        }
    }
}

#[test]
fn the_quality_follows_the_network_in_both_directions() {
    let service = Service {
        qualities: vec![2_000, 8_000, 20_000],
        count: 60,
        ..Service::default()
    };
    let mut world = open(&service);
    world.speed = 1_500_000.0;
    world.send(Event::Play);
    world.until("the best quality", |world| {
        world.picture().is_some_and(|label| label.mark == 2)
    });
    world.speed = 120_000.0;
    world.until("the least quality", |world| {
        world.picture().is_some_and(|label| label.mark == 0)
    });
    world.speed = 1_500_000.0;
    world.until("the best quality again", |world| {
        world.picture().is_some_and(|label| label.mark == 2)
    });
    world.assert_smooth();
    assert_true_to(&world, &service);
    let flushes: usize = world.screens.iter().map(|screen| screen.flushes).sum();
    assert_eq!(flushes, 0);
    // The application heard about each of them.
    let chosen = world.news.iter().filter_map(|(_, news)| match news {
        News::Chosen {
            lane: Lane::Picture,
            choice,
        } => Some(*choice),
        _ => None,
    });
    let chosen: Vec<_> = chosen.collect();
    assert!(chosen.windows(2).all(|pair| pair[0] != pair[1]));
    assert!(chosen.contains(&2) && chosen.contains(&0), "{chosen:?}");
}

#[test]
fn a_viewer_chooses_a_quality_and_a_language() {
    let service = Service {
        qualities: vec![2_000, 4_000],
        sound: Sound::Apart,
        languages: vec!["en", "de"],
        ..Service::default()
    };
    let mut world = open(&service);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(3.0);
    let choose = |lane, choice| Event::Select { lane, choice };
    world.send(choose(Lane::Sound, Some(1)));
    world.run(1.0);
    assert_eq!(world.sound().map(|label| label.mark), Some(101));
    // Only the sound was emptied, and the picture stayed.
    assert_eq!(world.screens[index(Lane::Picture)].flushes, 0);
    assert_eq!(world.screens[index(Lane::Sound)].flushes, 1);
    // The better quality came by itself. The viewer wants the other one.
    world.run(6.0);
    assert_eq!(world.picture().map(|label| label.mark), Some(1));
    let other = 0;
    world.send(choose(Lane::Picture, Some(0)));
    world.run(1.0);
    assert_eq!(world.picture().map(|label| label.mark), Some(other));
    // Nobody offered this one.
    world.send(choose(Lane::Picture, Some(9)));
    world.run(1.0);
    assert_eq!(world.picture().map(|label| label.mark), Some(other));
    assert_true_to(&world, &service);
    assert_eq!(world.player.health().stalls, 0, "a choice is no stall");
}

#[test]
fn a_seek_to_what_is_here_loads_nothing_again() {
    for transport in [false, true] {
        let service = Service {
            transport,
            count: 60,
            ..Service::default()
        };
        let mut world = playing(&service, 10.0);
        let sets = world.sets.len();
        for (at, to) in [14_300, 3_700, 9_000].into_iter().enumerate() {
            let before = world.media();
            let flushes = [0, 1].map(|lane| world.screens[lane].flushes);
            world.send(Event::Seek(ms(to)));
            assert!(world.is_playing(), "{}", world.story());
            assert_shows(&world, &service, world.position());
            assert_eq!(world.position(), ms(to));
            world.run(0.5);
            assert_shows(&world, &service, world.position());
            // One flush of each output, and the clock was set once.
            let after = [0, 1].map(|lane| world.screens[lane].flushes);
            assert_eq!(after, flushes.map(|count| count + 1));
            assert_eq!(world.sets.len(), sets + at + 1);
            let media = world.media();
            let mut new = media[before.len()..].iter();
            assert!(new.all(|name| !before.contains(name)), "{}", world.story());
        }
        world.run(5.0);
        world.assert_smooth();
        assert_true_to(&world, &service);
    }
}

#[test]
fn a_segment_in_which_a_viewer_arrived_is_whole_for_whoever_goes_back() {
    for transport in [false, true] {
        for sound in [Sound::Apart, Sound::Inside] {
            for into in [50, 90, 130, 1500] {
                let service = Service {
                    transport,
                    sound,
                    count: 15,
                    ..Service::default()
                };
                let mut world = open(&service);
                world.send(Event::Seek(ms(20_000 + into)));
                world.send(Event::Play);
                world.until("playback", World::is_playing);
                world.run(1.0);
                let before = world.media();
                world.send(Event::Seek(ms(17_000)));
                world.until("playback", World::is_playing);
                world.run(6.0);
                // Nothing is missing where the two meet, and nothing was loaded twice.
                world.assert_smooth();
                assert_true_to(&world, &service);
                let media = world.media();
                let mut new = media[before.len()..].iter();
                assert!(new.all(|name| !before.contains(name)), "{}", world.story());
            }
        }
    }
}

#[test]
fn a_viewer_can_go_back_to_right_before_what_is_here() {
    for transport in [false, true] {
        for back in [10, 50, 90, 130] {
            let service = Service {
                transport,
                count: 15,
                ..Service::default()
            };
            let mut world = open(&service);
            // Nothing is here from before the start of a segment.
            world.send(Event::Seek(ms(20_000)));
            world.send(Event::Play);
            world.until("playback", World::is_playing);
            world.run(1.0);
            // The outputs play on across less than 100 ms, so they do not wait for the
            // segment in front of that.
            world.send(Event::Seek(ms(20_000 - back)));
            world.run(1.5);
            world.assert_smooth();
            // By then it is here as well.
            for to in [20_000 - back, 19_000, 19_990] {
                world.send(Event::Seek(ms(to)));
                world.run(1.5);
                world.assert_smooth();
                assert_shows(&world, &service, world.position());
            }
            world.until("the end", |world| world.status() == Status::Ended);
            world.assert_smooth();
            assert_true_to(&world, &service);
        }
    }
}

/// Two seconds of video take most of a second here, so mostly some are on their way.
const SLOW: f64 = 480_000.0;

fn watched(count: u64, pieces: i64) -> World {
    let mut world = open(&Service {
        sound: Sound::Apart,
        qualities: vec![8_000],
        count,
        pieces,
        ..Service::default()
    });
    world.send(Event::Play);
    world
}

#[test]
fn a_seek_waits_only_until_the_last_one_shows_its_picture() {
    let mut world = playing(&Service::default(), 10.0);
    world.send(Event::Seek(ms(3_000)));
    world.send(Event::Seek(ms(4_000)));
    assert_eq!(world.sets.last(), Some(&ms(3_000)));
    world.send(Event::Landed);
    assert_eq!(world.sets.last(), Some(&ms(4_000)));
    // A platform that says nothing goes on too, only later.
    world.send(Event::Seek(ms(5_000)));
    assert_eq!(world.sets.last(), Some(&ms(4_000)));
    world.run(0.15);
    assert_eq!(world.sets.last(), Some(&ms(5_000)));
}

#[test]
fn a_picture_that_takes_long_is_not_dropped_for_the_next_seek() {
    let mut world = playing(&Service::default(), 10.0);
    world.player.lands();
    world.send(Event::Seek(ms(3_000)));
    world.send(Event::Seek(ms(4_000)));
    world.run(0.4);
    assert_eq!(world.sets.last(), Some(&ms(3_000)));
    // Of those in between, only the last one counts.
    world.send(Event::Seek(ms(4_500)));
    world.send(Event::Landed);
    assert_eq!(world.sets.last(), Some(&ms(4_500)));
    // Something went wrong with this one.
    world.send(Event::Seek(ms(5_000)));
    world.run(0.75);
    assert_eq!(world.sets.last(), Some(&ms(5_000)));
}

#[test]
fn a_seek_to_what_is_here_does_not_start_a_download_again() {
    let mut world = watched(60, 1);
    world.speed = SLOW;
    world.until("some media", |world| world.position() > ms(3_000));
    for to in [2_100, 500, 3_300, 1_000, 2_700] {
        let more = world.media().len();
        world.until("another segment", |world| world.media().len() > more);
        world.run(0.3);
        world.send(Event::Seek(ms(to)));
        assert!(world.is_playing(), "{}", world.story());
    }
    let media = world.media();
    let names: std::collections::HashSet<_> = media.iter().collect();
    assert_eq!(names.len(), media.len(), "{}", world.story());
}

#[test]
fn what_is_here_behind_a_segment_that_arrives_can_be_shown() {
    for pieces in [1, 4] {
        let mut world = watched(200, pieces);
        world.until("a long way", |world| world.position() > ms(100_000));
        world.send(Event::Seek(ms(62_000)));
        world.speed = SLOW;
        let behind = |world: &World| {
            let mut held = world.player.buffered().into_iter();
            held.find(|stretch| stretch.0 > ms(70_000))
        };
        let (from, until) = behind(&world).expect("the end of what was here stays");
        assert!(until > from + ms(6_000));
        world.run(2.2);
        assert!(behind(&world).is_some_and(|held| held.0 == from));
        let count = world.media().len();
        world.send(Event::Seek(from + ms(3_000)));
        assert!(world.is_playing(), "{pieces} {}", world.story());
        world.run(2.0);
        let media = world.media();
        let (before, after) = media.split_at(count);
        let again = after.iter().any(|name| before.contains(name));
        assert!(!again, "{pieces} {}", world.story());
    }
}

#[test]
fn a_seek_elsewhere_loads_what_is_there() {
    for (transport, sound) in [
        (false, Sound::Inside),
        (true, Sound::Inside),
        (false, Sound::Apart),
    ] {
        let service = Service {
            transport,
            sound,
            count: 100,
            ..Service::default()
        };
        let mut world = playing(&service, 4.0);
        for to in [151_300, 77_700, 0, 199_000] {
            world.send(Event::Seek(ms(to)));
            // The beginning was watched and is still here.
            let is_here = to == 0;
            let status = if is_here {
                Status::Playing
            } else {
                Status::Buffering
            };
            assert_eq!(world.status(), status);
            assert_eq!(world.position(), ms(to));
            assert_eq!(world.rate > 0.0, is_here);
            world.until("playback", World::is_playing);
            assert_shows(&world, &service, world.position());
            world.run(0.7);
            assert_shows(&world, &service, world.position());
        }
        assert_eq!(world.gaps, [Duration::ZERO; 2], "{}", world.story());
        assert_eq!(world.player.health().stalls, 0, "a seek is no stall");
    }
}

#[test]
fn a_finger_on_the_scrubber_does_not_pile_up_work() {
    let service = Service {
        count: 300,
        ..Service::default()
    };
    let mut world = playing(&service, 5.0);
    let requests = world.requests.len();
    let flushes = world.screens[0].flushes;
    // Two seconds, sixty times in each, all over the film.
    for step in 0..120 {
        world.send(Event::Seek(ms(20_000 + step * 4_100)));
        world.run(1.0 / 60.0);
    }
    let last = ms(20_000 + 119 * 4_100);
    world.until("the last place", |world| {
        world.is_playing() && world.sets.last() == Some(&last)
    });
    assert!(world.position().is_near(last, ms(60)), "{}", world.story());
    assert_shows(&world, &service, world.position());
    let flushes = world.screens[0].flushes - flushes;
    assert!(flushes <= 10, "{flushes} flushes");
    let requests = world.requests.len() - requests;
    assert!(requests <= 60, "{requests} requests");
}

#[test]
fn seeks_in_the_same_moment_are_one() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut world = playing(&service, 6.0);
    let sets = world.sets.len();
    for to in [2_000, 3_000, 4_000, 5_000] {
        world.send(Event::Seek(ms(to)));
    }
    world.run(0.2);
    // The first one at once, and then the last one.
    assert_eq!(world.sets[sets..], [ms(2_000), ms(5_000)]);
}

#[test]
fn a_paused_viewer_sees_the_place_of_a_seek() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut world = open(&service);
    world.until("a picture", |world| world.status() == Status::Paused);
    assert_shows(&world, &service, Time::ZERO);
    for to in [1_240, 55_120, 0] {
        world.send(Event::Seek(ms(to)));
        world.run(1.5);
        assert_eq!(world.position(), ms(to));
        assert_shows(&world, &service, ms(to));
    }
    assert_eq!(world.statuses(), [Status::Paused]);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
}

#[test]
fn a_seek_to_the_end_shows_the_last_picture() {
    let service = Service::default();
    let mut world = open(&service);
    world.until("a picture", |world| world.status() == Status::Paused);
    world.send(Event::Seek(service.duration()));
    world.run(2.0);
    let last = ms(service.clock(14)) + ms(1_960);
    assert_eq!(world.picture().map(|label| label.at), Some(last));
}

#[test]
fn only_the_last_picture_appears_at_the_end() {
    let service = Service {
        qualities: vec![20_000],
        ..Service::default()
    };
    let server = service.clone();
    // Every segment arrives in five parts, and each can be shown on its own.
    let mut world = through(&service, move |fetch, _| {
        let from = server.clock(number(fetch, ".m4s")?);
        let shape = Shape {
            pictures: Some(20_000),
            ..BOTH
        };
        let part = |at: i64| piece(shape, from + at * 400, from + at * 400 + 400, at == 0);
        Some(Reply::ok((0..5).flat_map(part).collect()))
    });
    world.run(1.0);
    world.speed = 600_000.0;
    let before = world.seen.len();
    world.send(Event::Seek(service.duration()));
    world.run(5.0);
    assert_eq!(world.seen.len(), before + 1, "{:?}", world.seen);
    assert_shows(&world, &service, ms(29_960));
}

#[test]
fn after_the_end_playback_begins_again() {
    let service = Service {
        count: 3,
        ..Service::default()
    };
    let mut world = play_out(&service);
    world.run(1.0);
    assert_eq!(world.status(), Status::Ended);
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert!(world.position() < ms(500));
    world.until("the end", |world| world.status() == Status::Ended);
    // Whoever goes back from the end goes on watching.
    world.send(Event::Seek(ms(1_000)));
    world.run(1.0);
    assert!(world.is_playing());
    assert!(world.position().is_near(ms(2_000), ms(100)));
    // But not who has paused there.
    world.until("the end", |world| world.status() == Status::Ended);
    world.send(Event::Pause);
    world.send(Event::Seek(ms(1_000)));
    world.run(1.0);
    assert_eq!(world.status(), Status::Paused);
    assert_shows(&world, &service, ms(1_000));
}

#[test]
fn a_film_starts_where_the_application_says() {
    let service = Service::default();
    let server = service.clone();
    let source = Source {
        start: Some(ms(13_400)),
        ..source()
    };
    let mut world = World::new(source, Preferences::default(), move |fetch, now| {
        server.answer(fetch, now)
    });
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    assert_eq!(world.sets, [ms(13_400)]);
    assert_shows(&world, &service, ms(13_400));
    assert!(!world.media().contains(&"v0/0.m4s".to_owned()));
}

#[test]
fn a_delivery_network_hears_how_playback_goes() {
    let service = Service {
        sound: Sound::Apart,
        ..Service::default()
    };
    let server = service.clone();
    let told: Rc<RefCell<Vec<String>>> = Rc::default();
    let source = Source {
        client_data: Some(ClientData {
            session: "s".into(),
            ..ClientData::default()
        }),
        ..source()
    };
    let list = told.clone();
    let mut world = World::new(source, Preferences::default(), move |fetch, now| {
        list.borrow_mut().push(fetch.address.clone());
        let mut fetch = fetch.clone();
        // One set of data in each address, whatever answered the last request.
        fetch.address = without(&fetch.address).into_owned();
        assert!(!fetch.address.contains("CMCD"), "{}", fetch.address);
        server.answer(&fetch, now)
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    let told = told.borrow();
    assert!(
        told.iter()
            .all(|address| address.contains("?CMCD=") && address.contains("sid%3D"))
    );
    let of = |name: &str| told.iter().rfind(|address| address.contains(name)).unwrap();
    assert!(
        told[0].contains("ot%3Dm%2Csf%3Dh%2Csid%3D%22s%22%2Csu"),
        "{}",
        told[0]
    );
    let segment = of("v0/9.m4s");
    for part in ["bl%3D", "br%3D", "d%3D2000", "ot%3Dv", "st%3Dv", "tb%3D"] {
        assert!(segment.contains(part), "{part}: {segment}");
    }
    assert!(!segment.contains("%2Csu"), "{segment}");
    let sound = told
        .iter()
        .any(|address| address.contains("/9.m4s?") && address.contains("ot%3Da%2C"));
    assert!(sound);
}

#[test]
fn twice_the_speed_takes_half_the_time() {
    let service = Service::default();
    let mut world = open(&service);
    world.send(Event::Rate(2.0));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    let begun = world.now;
    assert_eq!(world.rate, 2.0);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    let took = (world.now - begun).as_secs_f64();
    assert!((14.9..15.2).contains(&took), "{took}");
    // Nonsense changes nothing.
    world.send(Event::Rate(f64::NAN));
}

#[test]
fn an_output_that_loses_everything_gets_it_again() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut world = playing(&service, 7.3);
    let requests = world.media();
    for lanes in [&[Lane::Picture][..], &[Lane::Sound], &Lane::ALL] {
        for lane in lanes {
            world.lose(*lane);
        }
        assert_shows(&world, &service, world.position());
        assert!(world.sound().is_some());
        world.run(0.8);
        assert_shows(&world, &service, world.position());
    }
    world.assert_smooth();
    let media = world.media();
    let mut later = media[requests.len()..].iter();
    assert!(later.all(|name| !requests.contains(name)));
}

#[test]
fn a_segment_can_be_faster_than_its_setup() {
    let service = Service {
        qualities: vec![20_000],
        ..Service::default()
    };
    let mut world = through(&service, |fetch, now| {
        let setup = fetch.address.ends_with("init.mp4");
        // It comes when all of the first segment is here.
        let late = START + wait(1_500);
        let late = Reply {
            grows: vec![(late, usize::MAX)],
            ..Service {
                qualities: vec![20_000],
                ..Service::default()
            }
            .answer(fetch, now)
        };
        setup.then_some(late)
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_true_to(&world, &service);
}

#[test]
fn a_setup_that_fails_at_first_is_loaded_again() {
    let service = Service::default();
    let tries = Rc::new(RefCell::new(0));
    let counter = Rc::clone(&tries);
    let mut world = through(&service, move |fetch, _| {
        let setup = fetch.address.ends_with("init.mp4");
        *counter.borrow_mut() += i32::from(setup);
        (setup && *counter.borrow() == 1).then(|| Reply::status(503))
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_eq!(*tries.borrow(), 2);
}

#[test]
fn a_server_that_asks_for_a_pause_gets_it() {
    let service = Service::default();
    let asked = Rc::new(RefCell::new(Vec::new()));
    let times = Rc::clone(&asked);
    let mut world = through(&service, move |fetch, now| {
        let wanted = fetch.address.ends_with("/9.m4s");
        if wanted {
            times.borrow_mut().push(now);
        }
        (wanted && times.borrow().len() == 1).then(|| Reply {
            retry: Some(wait(3_000)),
            ..Reply::status(503)
        })
    });
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    let asked = asked.borrow();
    assert_eq!(asked.len(), 2);
    assert!(asked[1] - asked[0] >= wait(3_000));
}

#[test]
fn a_download_that_has_just_ended_is_not_cancelled() {
    let service = Service {
        qualities: vec![2_000, 8_000],
        count: 60,
        ..Service::default()
    };
    for (runs, late) in [(0.1, 500), (0.2, 1000)] {
        let mut world = open(&service);
        world.send(Event::Play);
        world.until("the best quality", |world| {
            world.picture().is_some_and(|label| label.mark == 1)
        });
        world.speed = 40_000.;
        world.send(Event::Seek(ms(90_000)));
        world.run(runs);
        // The thread is busy for a while. Then it gives a slow download up, and hears at the
        // same time that its connection broke.
        world.now += wait(late);
        world.cut();
        world.speed = 2_000_000.;
        world.until("playback", World::is_playing);
    }
}

/// Tools round where an ad begins, and leave a place empty that has none.
#[test]
fn a_film_goes_on_where_its_periods_do_not_quite_meet() {
    for (length, next) in [(11.98, 12.0), (12.02, 12.0), (12.0, 12.05)] {
        let service = Service {
            sound: Sound::Apart,
            ..Service::default()
        };
        let mut world = open_dash(&service);
        let server = service.clone();
        world.change(move |fetch, now| {
            let mut reply = server.answer(fetch, now);
            if fetch.address.ends_with(".mpd") {
                let text = String::from_utf8(reply.body).unwrap();
                let (head, rest) = text.split_once("<Period id=\"p\" start=\"PT0S\">").unwrap();
                let (first, tail) = rest.split_once("</Period>").unwrap();
                let clock = |number| format!("Offset=\"{}\"", server.clock(number));
                let second = first.replace("Number=\"0\"", "Number=\"6\"");
                let second = second.replace(&clock(0), &clock(6));
                assert_ne!(first, second);
                let text = format!(
                    "{head}<Period start=\"PT0S\" duration=\"PT{length}S\">{first}</Period>\
                     <Period start=\"PT{next}S\" duration=\"PT0S\"></Period>\
                     <Period start=\"PT{next}S\">{second}</Period>{tail}"
                );
                reply.body = text.into_bytes();
            }
            reply
        });
        world.send(Event::Play);
        world.until("the end", |world| world.status() == Status::Ended);
        assert_eq!(world.player.health().stalls, 0, "{}", world.story());
        assert_true_to(&world, &service);
        // One picture and its sound may miss.
        assert!(
            world.gaps.iter().all(|gap| *gap <= wait(60)),
            "{:?}",
            world.gaps
        );
        assert!(world.position().is_near(service.duration(), ms(100)));
        let mut media = world.requests.iter().map(|(_, fetch)| &fetch.address);
        assert!(media.all(|address| !address.ends_with("/15.m4s")));
    }
}
