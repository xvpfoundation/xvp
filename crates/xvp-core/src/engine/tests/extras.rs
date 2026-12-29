//! What surrounds playback: media that stays, dates, marks and timeline pictures.

use super::*;

/// Whether a picture shows the moment that the viewer points at.
pub fn check(host: &Host, path: &str, view: View, at: Time) {
    if path.starts_with("images") {
        return; // The test for them knows the place.
    }
    let name = path.rsplit('/').next().unwrap();
    let pieces = name.contains('.');
    let (name, piece) = name.split_once('.').unwrap_or((name, "0"));
    let [number, piece] = [name, piece].map(|n| n.parse::<i64>().unwrap());
    let (number, start) = if let Some(live) = &host.live {
        let number = if number > 100 { number - 85 } else { number };
        // A segment that was shown tells where the ones near it lie.
        let shown = host.shown.iter();
        let nearest = shown.min_by_key(|(shown, _)| (number.abs_diff(**shown), **shown));
        let Some((shown, offset)) = nearest else {
            return;
        };
        assert!(live.last >= number.max(*shown));
        assert_eq!(piece, 0, "no picture starts there");
        (number, *offset + ms((number - 1) * SEGMENT))
    } else if host.source.matches("<Period").count() == 2 {
        return; // Its numbers start again.
    } else {
        (number, ms((number - 1) * SEGMENT))
    };
    // Estimates of a live list can be this far off.
    let slack = ms(if host.live.is_some() { 60 } else { 2 });
    let quality = path.split('/').next().unwrap();
    // Nothing shows a hole or what is still to be recorded, except the picture
    // right before it.
    let next = number + 1;
    let alone = match &host.live {
        Some(live) => live.ready(quality, next, None) > host.now as i64 - 6_000,
        None => (host.gaps)(quality, next),
    };
    // The oldest segment can go while the picture loads.
    let first = host.live.is_some() && at >= start - ms(2_000) - slack;
    let end = start + ms(SEGMENT) + if alone { ms(2_000) } else { Time::ZERO };
    let within = (first || start - slack <= at) && at <= end + slack;
    assert!(within, "{number} at {start:?} does not show {at:?}");
    if let View::Frame { at: into, .. } = view {
        // Only the first piece of a segment can be decoded alone.
        let length = if pieces { live::PART } else { SEGMENT };
        let shown = at.clamp(start, start + ms(length));
        assert!(
            (start + into).is_near(shown, slack),
            "{into:?} into {number} at {start:?} is not {at:?}"
        );
    }
}

fn paused(source: &'static str) -> Host {
    let mut host = Host::new(|_, _| Ok(8_000));
    host.source = source.into();
    host.keeps = true;
    host.open();
    host
}

#[test]
fn a_paused_first_picture_does_not_cost_an_extra_segment() {
    for source in [manifest(), master()] {
        let mut host = paused(source);
        host.until(|h| h.reach(Track::Video, Time::ZERO) >= ms(16_000));
        let before = host.tries.clone();
        host.send(Event::Position(ms(21)));
        assert_eq!(host.tries, before);
        host.send(Event::Play);
        host.until(Host::over);
        assert_eq!(host.error, None);
        assert_eq!(host.pictures().len(), 10);
    }
}

#[test]
fn a_seek_loads_nothing_that_the_output_still_has() {
    for source in [manifest(), files()] {
        let mut host = paused(source);
        host.until(|h| h.reach(Track::Video, Time::ZERO) >= ms(16_000));
        let before = host.played.clone();
        host.seek(ms(18_500));
        host.until(|h| h.reach(Track::Audio, ms(18_500)) >= ms(20_000));
        host.seek(ms(3_100));
        host.send(Event::Play);
        host.until(Host::over);
        assert_eq!(host.error, None);
        // Each segment was loaded once, whatever the quality.
        let mut numbers: Vec<_> = host.played.iter().map(|path| part(path)).collect();
        numbers.sort();
        let all = numbers.len();
        numbers.dedup();
        assert_eq!(
            (numbers.len(), all),
            (20, 20),
            "{before:?} {:?}",
            host.played
        );
        // There was no need to wait either.
        let expected = [Status::Playing, Status::Ended];
        assert_eq!(host.status[host.status.len() - 2..], expected);
    }
}

#[test]
fn a_viewer_who_goes_back_and_forth_loads_everything_once() {
    // How many segments come again with this much memory.
    let again = |memory: Option<u64>| {
        let mut host = Host::new(|_, _| Ok(8_000));
        host.source = manifest().replace("PT20S", "PT60S").into();
        host.keeps = true;
        host.send(Event::Prefer(Preferences {
            memory: memory.map(Memory::new),
            ..Preferences::default()
        }));
        host.open();
        for at in [45_000, 3_000, 46_000, 4_000].map(ms) {
            host.seek(at);
            let has = |h: &Host, track| h.reach(track, at) >= at + ms(6_000);
            host.until(|h| has(h, Track::Video) && has(h, Track::Audio));
        }
        assert_eq!(host.error, None);
        let mut parts: Vec<_> = host.played.iter().map(|path| part(path)).collect();
        let all = parts.len();
        parts.sort();
        parts.dedup();
        all - parts.len()
    };
    assert_eq!(again(None), 0);
    assert!(again(Some(8_000_000)) > 4, "there is no memory");
}

#[test]
fn what_is_closest_stays_if_there_is_no_memory_for_all() {
    // What stays over a seek to half a minute if there are eight seconds of media at each of
    // these places.
    let keeps = |places: [i64; 2]| {
        let mut host = Host::new(|_, _| Ok(20_000));
        host.source = manifest().replace("PT20S", "PT60S").into();
        // Twelve seconds of the best picture may stay.
        host.send(Event::Prefer(Preferences {
            memory: Some(Memory::new(24_000_000)),
            ..Preferences::default()
        }));
        host.open();
        host.until(|h| h.pictures().last().is_some_and(|p| p.starts_with("v1080")));
        let held = places.map(|from| Held {
            track: Track::Video,
            from: ms(from),
            until: ms(from + 8_000),
        });
        let (to, engine) = (ms(30_000), &mut host.engine);
        engine.handle(Event::Seek { to, held: &held }, wait(host.now));
        let commands = std::iter::from_fn(|| engine.poll());
        let keep = commands.filter_map(|command| match command {
            Command::Flush { keep, .. } => keep,
            _ => None,
        });
        keep.last().unwrap()
    };
    assert_eq!(keeps([14_000, 70_000]), (ms(14_000), ms(60_000)));
    let (from, until) = keeps([4_000, 62_000]);
    assert!(from > ms(12_000) && until == ms(70_000), "{from:?}");
}

fn part(path: &str) -> (bool, i64) {
    let (quality, number) = path.split_once('/').unwrap();
    (quality == "sound", number.parse().unwrap())
}

#[test]
fn a_second_jump_can_stay_in_the_segment_of_the_first() {
    for (source, steady) in [(manifest(), true), (files(), true), (master(), false)] {
        let mut host = paused(source);
        host.seek(ms(4_500));
        host.until(|h| h.reach(Track::Video, ms(4_500)) >= ms(6_000));
        let from = ms(4_500);
        assert_eq!(host.engine.same_segment(from, ms(5_500)), steady);
        assert!(!host.engine.same_segment(from, ms(4_000)));
        assert!(!host.engine.same_segment(from, ms(6_000)));
        assert!(!host.engine.same_segment(from, ms(LENGTH)));
    }
}

#[test]
fn a_seek_can_wait_for_the_rest_of_a_picture_segment_when_sound_is_here() {
    for source in [manifest(), master()] {
        let mut host = Host::new(|_, _| Ok(1_000));
        host.early = true;
        host.source = source.into();
        if source == master() {
            let list = playlist("", true).replace("#EXT-X-DISCONTINUITY\n", "");
            for folder in ["v360", "v720", "v1080", "sound"] {
                host.files.insert(format!("{folder}/list"), list.clone());
            }
        }
        host.open();
        host.send(Event::Play);
        host.until(|h| {
            h.arriving.values().any(|&(track, _)| track == Track::Video)
                && h.reach(Track::Audio, ms(LAG)) >= ms(SEGMENT)
        });
        let to = ms(1_500);
        let picture = Held {
            track: Track::Video,
            from: Time::ZERO,
            until: ms(500),
        };
        let sound = Held {
            track: Track::Audio,
            from: ms(LAG),
            until: ms(SEGMENT),
        };
        let held = [picture, sound];
        assert!(host.engine.continues(to, &held, None));
        assert!(!host.engine.continues(to, &[picture], None));
        assert!(
            !host
                .engine
                .continues(to, &[picture, Held { until: to, ..sound }], None)
        );
        assert!(!host.engine.continues(ms(300), &held, None));
        assert!(!host.engine.continues(ms(SEGMENT), &held, None));

        host.until(|h| h.reach(Track::Video, Time::ZERO) >= ms(SEGMENT));
        assert!(!host.engine.continues(to, &held, None));
        let append = Some((Time::ZERO, ms(SEGMENT)));
        assert!(host.engine.continues(to, &held, append));
        assert!(
            !host
                .engine
                .continues(to, &held, Some((Time::ZERO, ms(900))))
        );
    }
}

#[test]
fn a_seek_keeps_the_download_that_is_still_next() {
    let mut host = paused(manifest());
    let coming = |host: &Host| {
        let mut left = host.transfers.iter().map(|t| host.kept[&t.id].0.clone());
        left.find(|path| path.starts_with('v') && is_segment(path))
    };
    host.until(|h| h.reach(Track::Video, Time::ZERO) >= ms(8_000) && coming(h).is_some());
    let path = coming(&host);
    host.seek(ms(1_000));
    assert_eq!(coming(&host), path);
    assert_eq!(host.tries[&path.unwrap()], 1);
}

#[test]
fn another_quality_or_an_ad_starts_with_an_empty_output() {
    let flushes = |host: &Host| {
        let commands = host.commands.iter();
        let keeps = commands.filter_map(|c| match c {
            Command::Flush { keep, .. } => Some(keep.is_some()),
            _ => None,
        });
        keeps.collect::<Vec<_>>()
    };
    let mut host = paused(manifest());
    host.until(|h| h.reach(Track::Video, Time::ZERO) >= ms(8_000));
    let (track, quality) = (Track::Video, Some(0));
    host.send(Event::Select { track, quality });
    // Nothing of the old quality is left to keep, but all of the sound.
    assert_eq!(host.reach(Track::Video, Time::ZERO), Time::ZERO);
    assert!(host.reach(Track::Audio, Time::ZERO) >= ms(8_000));
    host.seek(ms(5_000));
    assert_eq!(flushes(&host), [false, true]);

    // The ad may have to join what comes before it in another place.
    let mut host = paused(master());
    host.until(|h| h.reach(Track::Video, Time::ZERO) >= ms(8_000));
    host.seek(ms(5_000));
    assert_eq!(flushes(&host), [false, false]);
}

/// The film with a date on the first segment and on the one after the ad.
fn dated(marks: &str) -> &'static str {
    let mut text = playlist_with("v360/", true, SEGMENT, |number| match number {
        1 => "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T10:00:00Z\n",
        7 => "#EXT-X-PROGRAM-DATE-TIME:2026-01-01T10:30:00.250Z\n",
        _ => "",
    });
    let at = text.find("#EXTINF").unwrap();
    text.insert_str(at, marks);
    text.leak()
}

fn date(text: &str) -> Time {
    hls::date(text).unwrap()
}

#[test]
fn a_date_follows_the_segment_at_the_playhead() {
    let mut host = Host::new(|_, _| Ok(8_000));
    host.source = dated("").into();
    host.play();
    let dates = host.commands.iter().filter_map(|c| match c {
        Command::Date(zero) => Some(zero.unwrap()),
        _ => None,
    });
    // The second one is the date at position 12.
    let second = date("2026-01-01T10:30:00.250Z") - ms(12_000);
    assert!(dates.eq([date("2026-01-01T10:00:00Z"), second]));
}

#[test]
fn a_mark_is_told_once_and_again_after_a_seek() {
    let marks = "#EXT-X-DATERANGE:ID=\"ad\",CLASS=\"break\",START-DATE=\"2026-01-01T10:00:08Z\",DURATION=4\n\
                 #EXT-X-DATERANGE:ID=\"late\",START-DATE=\"2026-01-01T10:30:04Z\"\n\
                 #EXT-X-DATERANGE:ID=\"past\",START-DATE=\"2026-01-01T09:58:00Z\",DURATION=3\n";
    let mut host = Host::new(|_, _| Ok(8_000));
    host.source = dated(marks).into();
    let ranges = |host: &Host| {
        let ranges = host.commands.iter().filter_map(|c| match c {
            Command::Range { start, range } => Some((*start, range.id.clone())),
            _ => None,
        });
        ranges.collect::<Vec<_>>()
    };
    let told = [
        (ms(8_000), "ad".to_owned()),
        (ms(15_750), "late".to_owned()),
    ];
    host.open();
    host.until(|h| h.played.len() > 3);
    assert_eq!(ranges(&host), told);
    host.seek(ms(3_000));
    host.send(Event::Play);
    host.until(Host::over);
    assert_eq!(ranges(&host), [told.clone(), told].concat());
}

#[test]
fn a_manifest_announces_everything_once_and_again_after_a_seek() {
    let event = |id| format!(r#"<Event presentationTime="{id}" id="{id}" duration="2"/>"#);
    let events: String = (0..240).map(event).collect();
    // One was over long before the film, and one a little before.
    let events = format!(
        r#"<Period><EventStream schemeIdUri="urn:a" timescale="4">{events}</EventStream>
        <EventStream schemeIdUri="urn:b" presentationTimeOffset="90"><Event duration="20"/>
        <Event duration="40" id="9"/></EventStream>"#
    );
    let film = manifest().replace("PT20S", "PT60S");
    let mut host = paused(film.replace("<Period>", &events).leak());
    let told = |host: &Host, scheme| {
        let messages = host.commands.iter().filter_map(|c| match c {
            Command::Message(message) => Some(message),
            _ => None,
        });
        let messages = messages.filter(|message| message.scheme == scheme);
        messages.map(|m| (m.start, m.id)).collect::<Vec<_>>()
    };
    let expected = |ids: std::ops::Range<u32>| {
        let all = ids.map(|id| (Time::from_millis(i64::from(id) * 250), id));
        all.collect::<Vec<_>>()
    };
    // Always the next ones of a long list, and each long before its time.
    host.until(|h| !told(h, "urn:a").is_empty());
    assert_eq!(told(&host, "urn:a"), expected(0..64));
    assert_eq!(told(&host, "urn:b"), [(ms(-90_000), 9)]);
    host.send(Event::Play);
    host.until(Host::over);
    assert_eq!(told(&host, "urn:a"), expected(0..240));

    host.commands.clear();
    host.seek(ms(50_000));
    host.until(|h| !told(h, "urn:a").is_empty());
    assert_eq!(told(&host, "urn:a"), expected(0..240));
    assert_eq!(told(&host, "urn:b"), []);
}

#[test]
fn a_mark_that_surrounds_the_stream_is_told_wherever_playback_starts() {
    let marks = [("before", "PRE,ONCE"), ("after", "POST"), ("past", "ONCE")].map(|(id, cue)| {
        format!(
            "#EXT-X-DATERANGE:ID=\"{id}\",START-DATE=\"2026-01-01T09:50:00Z\",\
             DURATION=3,CUE=\"{cue}\"\n"
        )
    });
    let mut host = Host::new(|_, _| Ok(8_000));
    host.source = dated(&marks.concat()).into();
    host.open();
    host.until(|h| h.played.len() > 3);
    let told = host.commands.iter().filter_map(|c| match c {
        Command::Range { range, .. } => Some(range.id.as_str()),
        _ => None,
    });
    assert!(told.eq(["before", "after"]));
}

/// Images for the timeline of the film, six pictures for ten seconds each.
fn images() -> &'static str {
    let set = r#"<AdaptationSet mimeType="image/jpeg" contentType="image">
        <SegmentTemplate media="images/$Number$" duration="10"/>
        <Representation id="images" bandwidth="9000" width="600" height="200">
        <EssentialProperty schemeIdUri="http://dashif.org/guidelines/thumbnail_tile" value="3x2"/>
        </Representation></AdaptationSet></Period>"#;
    manifest().replace("</Period>", set).leak()
}

fn trick(source: &str, codecs: &str) -> &'static str {
    let set = format!(
        r#"<AdaptationSet mimeType="video/mp4" codecs="{codecs}">
        <EssentialProperty schemeIdUri="http://dashif.org/guidelines/trickmode" value="1"/>
        <SegmentTemplate media="small/$Number$" duration="2" initialization="small/setup"/>
        <Representation id="small" bandwidth="9000"/></AdaptationSet></Period>"#
    );
    source
        .replace(
            r#"<AdaptationSet mimeType="video"#,
            r#"<AdaptationSet id="1" mimeType="video"#,
        )
        .replace("</Period>", &set)
        .leak()
}

#[test]
fn dash_previews_use_the_best_source_in_each_period() {
    let first = trick(manifest(), "avc1.42c01e");
    let second = images().split_once("<Period>").unwrap().1;
    let source = first.replace("</MPD>", &format!(r#"<Period start="PT10S">{second}"#));
    let mut host = paused(source.leak());
    host.until(|h| h.played.len() > 2);
    for (i, (at, path)) in [(13_300, "images/1"), (3_300, "small/2")]
        .into_iter()
        .enumerate()
    {
        host.point(Some(ms(at)));
        host.until(|h| h.pointers.len() > i);
        let (name, view) = host.pointers[i].as_ref().unwrap();
        assert_eq!(name, path);
        assert_eq!(matches!(view, View::Cell { .. }), i == 0);
    }
}

#[test]
fn a_viewer_sees_the_picture_for_each_moment_of_the_timeline() {
    let frame = |at| (at, None);
    let cell = |column, row| (Time::ZERO, Some((column, row)));
    let broken = trick(manifest(), "avc1.42c01e").replace("small/$Number$", "small/$Bad$");
    for (source, name, (at, spot)) in [
        (broken.leak() as &str, "v360/7", frame(ms(1_300))),
        (manifest(), "v360/7", frame(ms(1_300))),
        (files(), "v360/7", frame(ms(1_300))),
        (master(), "v360/7", frame(ms(1_300))),
        (dated(""), "v360/7", frame(ms(1_300))),
        (images(), "images/2", cell(1, 0)),
        (trick(images(), "avc1.42c01e"), "images/2", cell(1, 0)),
        (
            trick(manifest(), "hvc1.1.6.L150"),
            "v360/7",
            frame(ms(1_300)),
        ),
        (
            trick(manifest(), "avc1.42c01e"),
            "small/7",
            frame(ms(1_300)),
        ),
    ] {
        let mut host = paused(source);
        host.until(|h| h.played.len() > 2);
        host.point(Some(ms(13_300)));
        host.until(|h| !h.pointers.is_empty());
        let (path, view) = host.pointers[0].clone().unwrap();
        assert_eq!(path, name);
        match (view, spot) {
            (View::Frame { setup, at: into }, None) => {
                assert!(setup.is_some() && into.is_near(at, ms(2)), "{into:?}");
            }
            (View::Cell { column, row, .. }, spot) => assert_eq!(spot, Some((column, row))),
            (View::Frame { .. }, Some(_)) => panic!("there are images"),
        }
        // Another moment of the same segment needs nothing more.
        let before = host.tries.clone();
        host.point(Some(ms(13_600)));
        assert_eq!(host.pointers.len(), 2);
        assert_eq!(host.tries[name], before[name]);
        // The next one shares the setup.
        host.point(Some(ms(3_600)));
        host.until(|h| h.pointers.len() > 2);
        assert!(host.pointers[2].is_some());
        assert_eq!(host.tries.get("v360/setup"), before.get("v360/setup"));
    }
}

#[test]
fn a_picture_that_cannot_be_had_disturbs_nothing() {
    let mut host = Host::new(|path, _| match path {
        "v360/7" => Err(Failure::Lost),
        _ => Ok(8_000),
    });
    host.open();
    host.point(Some(ms(13_300)));
    host.send(Event::Play);
    host.until(|h| !h.pointers.is_empty());
    assert_eq!(host.pointers, [None]);
    // Someone who points somewhere else does not wait for what was here.
    host.point(Some(ms(3_300)));
    host.point(Some(ms(9_300)));
    host.point(None);
    assert!(host.transfers.iter().all(|t| !host.asides.contains(&t.id)));
    host.until(Host::over);
    assert_eq!((host.error.clone(), host.pointers.len()), (None, 1));
}

#[test]
fn a_picture_that_cannot_be_had_is_not_loaded_on() {
    // The part that decoders need first is missing, and the rest takes long.
    let mut host = Host::new(|path, _| match path {
        "v360/setup" => Err(Failure::Status(404)),
        "v360/7" => Ok(10),
        _ => Ok(8_000),
    });
    host.open();
    host.point(Some(ms(13_300)));
    host.until(|h| !h.pointers.is_empty());
    assert_eq!(host.pointers, [None]);
    assert_eq!(host.tries["v360/7"], 1);
    assert!(host.transfers.iter().all(|t| !host.asides.contains(&t.id)));
}

#[test]
fn a_server_that_asks_for_a_pause_gets_it_if_nobody_notices() {
    let busy = |seconds| Failure::Busy {
        status: 503,
        wait: Duration::from_secs(seconds),
    };
    // It is asked for the last segments long before they are due.
    for (number, seconds, plays) in [(1, 2, false), (9, 5, true), (9, 60, false)] {
        let mut host = Host::new(move |path, attempt| match path.split_once('/') {
            Some(("sound", name)) if name == number.to_string() && attempt == 1 => {
                Err(busy(seconds))
            }
            _ => Ok(8_000),
        });
        host.play();
        let expected = (!plays).then(|| Error::from(busy(seconds)));
        assert_eq!(host.error, expected);
        let stops = host.status.iter().filter(|s| **s == Status::Buffering);
        assert_eq!(stops.count(), 1);
    }
}

#[test]
fn a_silent_server_is_given_up_sooner_for_another_address() {
    for (from, alternatives, soonest, latest) in [
        (0, true, 4_000, 4_100),
        (0, false, 90_000, 100_000),
        // It has several chances, because the film is loaded already.
        (3_000, true, 25_000, 40_000),
        (3_000, false, 90_000, 110_000),
    ] {
        let mut host = Host::new(|_, _| Ok(8_000));
        host.trouble = Box::new(move |_, _, now| (now >= from).then_some(Failure::Timeout));
        host.send(Event::Prefer(Preferences {
            alternatives,
            ..Preferences::default()
        }));
        host.play();
        assert_eq!(host.error, Some(Error::Timeout));
        assert!((soonest..latest).contains(&host.now), "{from} {}", host.now);
    }
}

#[test]
fn the_application_can_have_a_better_address_or_forbid_one() {
    for (alternatives, tries) in [(true, 1), (false, 6)] {
        let mut host = Host::new(|_, _| Err(Failure::Status(503)));
        host.send(Event::Prefer(Preferences {
            alternatives,
            ..Preferences::default()
        }));
        host.play();
        assert_eq!(host.error, Some(Error::Http(503)));
        assert_eq!(host.tries["film"], tries);
    }
    let mut host = Host::new(|path, _| match path {
        "sound/3" => Err(Failure::Refused),
        _ => Ok(8_000),
    });
    host.play();
    assert_eq!(
        (host.error, host.tries["sound/3"]),
        (Some(Error::Refused), 1)
    );
}
