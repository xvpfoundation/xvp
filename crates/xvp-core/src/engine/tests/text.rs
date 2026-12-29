//! Subtitles beside the picture and inside it.

use super::*;
use crate::{adaptive::dash, engine::text::Track as Text};

/// The film with an ad, and subtitles in files of their own.
pub fn subtitled(extra: &str) -> &'static str {
    let media = r#"#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="text",NAME="English",LANGUAGE="en",URI="text/list""#;
    master()
        .replacen("#EXTM3U\n", &format!("#EXTM3U\n{media}\n{extra}"), 1)
        .replace("STREAM-INF:", r#"STREAM-INF:SUBTITLES="text","#)
        .leak()
}

/// Half a second into each segment one line shows for a second. It counts from
/// the start of the segment, and a map leads to the clock of the media.
fn line(host: &Host, number: i64) -> String {
    said(host.segment(&format!("v360/{number}")).0, number)
}

/// The same for a segment that starts at this time on its clock.
pub fn said(start: Time, number: i64) -> String {
    let ticks = (start.as_seconds() * 90_000.0).round();
    format!(
        "WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:{ticks}\n\n\
         00:00.500 --> 00:01.500\nLine {number}\n"
    )
}

/// Give the film subtitles.
pub fn subtitle(host: &mut Host) {
    host.source = subtitled("").into();
    let named = |line: &str| match line.parse::<i64>() {
        Ok(number) => format!("{number}.vtt\n"),
        Err(_) => format!("{line}\n"),
    };
    let list = playlist("", false).lines().map(named).collect();
    host.files.insert("text/list".to_owned(), list);
    for number in 1..=LENGTH / SEGMENT {
        let text = line(host, number);
        host.files.insert(format!("text/{number}.vtt"), text);
    }
}

fn hls(network: impl FnMut(&str, u32) -> Result<u64, Failure> + 'static) -> Host {
    let mut host = Host::new(network);
    subtitle(&mut host);
    host
}

/// Every stretch that could be loaded shows its line and no other.
pub fn check(host: &Host) {
    for part in &host.cues {
        if part.2.is_some() {
            // Sound sets the clock where nobody has a picture.
            shown(part, LAG);
        }
    }
}

fn choose(track: Option<usize>) -> Event<'static> {
    let delay = Time::ZERO;
    Event::Subtitle { track, delay }
}

type Stretch = (Time, Time, Option<Vec<Cue>>);

/// The number of the line in a stretch, checked against its place.
fn shown((from, until, cues): &Stretch, early: i64) -> i64 {
    let [cue] = cues.as_deref().unwrap() else {
        panic!("{cues:?} is not one line");
    };
    let number: i64 = cue.text.strip_prefix("Line ").unwrap().parse().unwrap();
    let start = ms((number - 1) * SEGMENT);
    assert_eq!((*from, *until), (start, start + ms(SEGMENT)));
    let late = cue.start - start.as_seconds() - 0.5;
    let known = [0, early].map(|early| late + early as f64 / 1_000.0);
    assert!(known.iter().any(|late| late.abs() < 0.001), "{cue:?}");
    number
}

fn lines(host: &Host) -> Vec<i64> {
    host.cues.iter().map(|part| shown(part, 0)).collect()
}

#[test]
fn subtitles_follow_the_clock_of_every_recording() {
    let mut host = hls(|_, _| Ok(20_000));
    host.send(choose(Some(0)));
    host.play();
    assert_eq!(host.error, None);
    assert_eq!(host.pictures().len(), 10);
    let [
        Subtitle {
            label,
            language,
            codec,
            forced: false,
            making: Making {
                generated: false, ..
            },
            captions: false,
            inside: None,
        },
    ] = &host.subtitles[..]
    else {
        panic!("{:?}", host.subtitles);
    };
    assert_eq!((&**label, &**language, *codec), ("English", "en", "webvtt"));
    assert!(lines(&host).into_iter().eq(1..=10));
    assert!((1..=10).all(|n| host.tries[&format!("text/{n}.vtt")] == 1));
    assert_eq!(host.tries["text/list"], 1);

    // Without a choice nothing is loaded.
    let mut host = hls(|_, _| Ok(20_000));
    host.play();
    assert_eq!(host.tries.get("text/list"), None);
}

#[test]
fn subtitles_of_a_machine_stay_beside_those_of_a_person() {
    // A name counts once in a group, so they are for different qualities.
    let machine = r#"#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="machine",NAME="English",LANGUAGE="en",URI="machine/list",CHARACTERISTICS="public.machine-generated""#;
    let mut host = hls(|_, _| Ok(20_000));
    host.source = subtitled(&format!("{machine}\n"))
        .replacen(r#"INF:SUBTITLES="text""#, r#"INF:SUBTITLES="machine""#, 1)
        .into();
    host.play();
    let subtitles = host.subtitles.iter();
    let mut told: Vec<_> = subtitles.map(|s| (&*s.label, s.making.generated)).collect();
    told.sort_unstable();
    assert_eq!(told, [("English", false), ("English", true)]);
}

#[test]
fn a_viewer_who_moves_on_does_not_wait_for_old_subtitles() {
    let mut host = hls(|path, _| Ok(if path == "text/1.vtt" { 1 } else { 20_000 }));
    host.open();
    host.send(choose(Some(0)));
    host.until(|h| h.tries.contains_key("text/1.vtt"));
    host.seek(ms(13_000));
    host.until(|h| h.cues.len() == 3);
    assert_eq!(lines(&host), [7, 8, 9]);
    // What the host has is not loaded again.
    for to in [15_000, 12_100, 14_900] {
        host.seek(ms(to));
        host.until(|h| h.status.last() == Some(&Status::Paused));
    }
    assert_eq!(host.tries["text/7.vtt"], 1);
    assert_eq!(host.tries["text/8.vtt"], 1);
    // Another choice starts over, and none cancels.
    host.send(choose(None));
    host.send(choose(Some(0)));
    host.until(|h| h.tries["text/list"] == 2 && h.tries["text/8.vtt"] == 2);
}

#[test]
fn late_subtitles_show_what_was_said_before() {
    let mut host = hls(|_, _| Ok(20_000));
    host.open();
    host.seek(ms(7_600));
    let (track, delay) = (Some(0), ms(3_500));
    host.send(Event::Subtitle { track, delay });
    host.until(|h| h.cues.len() == 3);
    assert_eq!(lines(&host), [3, 4, 5]);
    // Only the picture tells where the lines before the ad belong.
    let mut host = hls(|_, _| Ok(20_000));
    host.open();
    host.seek(ms(9_000));
    host.send(Event::Subtitle { track, delay });
    host.until(|h| !h.cues.is_empty());
    assert_eq!(lines(&host), [5]);
}

#[test]
fn a_film_plays_on_without_the_subtitles_that_are_broken() {
    let mut host = hls(|path, _| match path {
        "text/2.vtt" => Err(Failure::Status(404)),
        "text/4.vtt" => Err(Failure::Lost),
        _ => Ok(20_000),
    });
    let page = "<html>Sign in</html>".to_owned();
    host.files.insert("text/3.vtt".to_owned(), page);
    let endless = line(&host, 6) + &"NOTE\n\n".repeat(400_000);
    host.files.insert("text/6.vtt".to_owned(), endless);
    host.send(choose(Some(0)));
    host.play();
    assert_eq!(host.error, None);
    let status = [
        Status::Loading,
        Status::Buffering,
        Status::Playing,
        Status::Ended,
    ];
    assert_eq!(host.status, status, "the picture never waits");
    let broken = host.cues.iter().filter(|(.., cues)| cues.is_none());
    let broken: Vec<_> = broken.map(|(from, ..)| *from).collect();
    // The film is past the last one when the attempts run out.
    assert_eq!(broken, [ms(2_000), ms(4_000), ms(10_000)]);
    host.cues.retain(|(.., cues)| cues.is_some());
    assert_eq!(lines(&host), [1, 5, 7, 8, 9, 10]);
    assert_eq!((host.tries["text/2.vtt"], host.tries["text/4.vtt"]), (1, 5));

    let mut host = hls(|path, _| match path {
        "text/list" => Err(Failure::Status(403)),
        _ => Ok(20_000),
    });
    host.send(choose(Some(0)));
    host.play();
    assert_eq!(host.error, None);
    assert_eq!(host.cues, [(Time::ZERO, Time::MAX, None)]);
}

#[test]
fn broken_subtitles_with_a_setup_are_given_up() {
    let mut host = hls(|_, _| Ok(20_000));
    let list = host.files["text/list"].replacen("#EXTINF", "#EXT-X-MAP:URI=\"head\"\n#EXTINF", 1);
    host.files.insert("text/list".to_owned(), list);
    host.files
        .insert("text/head".to_owned(), "no movie".to_owned());
    host.send(choose(Some(0)));
    host.play();
    assert_eq!(host.error, None);
    let expected = LENGTH / SEGMENT;
    assert_eq!(host.cues.len() as i64, expected);
    assert!(host.cues.iter().all(|(.., cues)| cues.is_none()));
    // Either of the two can be the broken one, so both are loaded again.
    assert!((1..=expected).all(|n| host.tries[&format!("text/{n}.vtt")] == 3));
}

#[test]
fn subtitles_that_cannot_be_read_are_not_asked_for() {
    let mut host = hls(|_, _| Ok(20_000));
    let list = &host.files["text/list"];
    let key = "#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n";
    let open = "#EXT-X-KEY:METHOD=NONE\n#EXTINF:2.0,\n3.vtt";
    let list = list
        .replacen("#EXTINF", &format!("{key}#EXTINF"), 1)
        .replace("#EXTINF:2.0,\n3.vtt", open);
    host.files.insert("text/list".to_owned(), list);
    host.open();
    host.seek(ms(1_000));
    host.send(choose(Some(0)));
    // The viewer stands still, so nothing but the engine itself goes on.
    host.until(|h| h.cues.len() == 3);
    let there: Vec<_> = host.cues.iter().map(|(.., cues)| cues.is_some()).collect();
    assert_eq!(there, [false, false, true]);
    assert_eq!(host.tries.get("text/1.vtt"), None);
}

#[test]
fn live_subtitles_stay_with_the_picture() {
    for kind in [live::Kind::Hls, live::Kind::Parts] {
        // Some services count their subtitles in another way.
        for counts in [0, 200] {
            let mut host = live::service(kind, |_, _| Ok(20_000));
            host.rounds = if kind == live::Kind::Hls { 3 } else { 0 };
            let show = host.live.as_mut().unwrap();
            (show.subtitles, show.window) = (Some(counts), 20);
            let show = *show;
            host.send(choose(Some(0)));
            host.open();
            host.send(Event::Play);
            host.until(|h| h.now > 25_000);
            host.seek(host.timeline.0);
            host.cues.clear();
            let mut asked = HashSet::new();
            while !host.over() {
                host.step();
                let all = host
                    .tries
                    .keys()
                    .filter_map(|path| path.strip_prefix("text/"));
                let all = all.filter_map(|name| name.strip_suffix(".vtt"));
                for name in all.map(str::to_owned).collect::<Vec<_>>() {
                    let place = host.shown.get(&show.place(&name));
                    if asked.insert(name.clone())
                        && let Some(offset) = place
                    {
                        let start = show.moment(&name) + *offset;
                        assert!(start < host.position + AHEAD + ms(100), "{name} is early");
                    }
                }
                assert!(host.now < 300_000);
            }
            assert_eq!(host.error, None, "{kind:?} {counts}");
            let mut compared = 0;
            for (from, _, cues) in &host.cues {
                for cue in cues.iter().flatten() {
                    let name = cue.text.strip_prefix("Line ").unwrap();
                    let Some(offset) = host.shown.get(&show.place(name)) else {
                        continue; // Nobody saw the picture.
                    };
                    let start = show.moment(name) + *offset;
                    let late = cue.start - start.as_seconds() - 0.5;
                    assert!(late.abs() < 0.002, "{kind:?} {counts} {name}: {late}");
                    assert!(
                        from.is_near(start, ms(3 * LAG)),
                        "{name}: {from:?} {start:?}"
                    );
                    compared += 1;
                }
            }
            assert!(compared > 25, "{kind:?} {counts}: {compared}");
        }
    }
}

#[test]
fn captions_inside_the_picture_are_listed_and_get_a_run_up() {
    let mut host = Host::new(|_, _| Ok(20_000));
    let inside = r#"#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="Deutsch",LANGUAGE="de",INSTREAM-ID="CC3""#;
    let source = subtitled(&format!("{inside}\n"));
    host.source = source
        .replace("STREAM-INF:", r#"STREAM-INF:CLOSED-CAPTIONS="cc","#)
        .into();
    host.open();
    host.until(|h| h.status.last() == Some(&Status::Paused));
    let caption = &host.subtitles[1];
    assert_eq!((&*caption.label, caption.codec), ("Deutsch", "cea608"));
    let service = crate::captions::broadcast::Service::Analog(3);
    assert_eq!(caption.inside, Some(Inside { group: 0, service }));
    let carries = |c: &Command| match c {
        Command::Announce { video, .. } => video.iter().all(|q| q.captions == Some(0)),
        _ => false,
    };
    assert!(host.commands.iter().any(carries));
    // The line at this position can come from the segment before.
    let before = host.played.len();
    host.seek(ms(15_000));
    host.until(|h| h.pictures().len() > 1 && h.status.last() == Some(&Status::Paused));
    let first = host.played[before..].iter().find(|p| p.starts_with('v'));
    assert!(first.unwrap().ends_with("/7"), "{first:?}");
    // Nothing is loaded for a choice of these.
    host.send(choose(Some(1)));
    host.send(Event::Play);
    host.until(Host::over);
    assert_eq!((host.error, host.cues), (None, Vec::new()));
}

/// A film in three periods. The second has no subtitles, and the segments of the
/// others reach beyond their periods.
fn periods() -> Vec<Text> {
    let video = r#"<AdaptationSet contentType="video" codecs="avc1"><Representation>
        <SegmentTemplate duration="1" media="$Number$.m4s"/></Representation></AdaptationSet>"#;
    let xml = format!(
        r#"<MPD mediaPresentationDuration="PT6S">
        <Period>{video}<AdaptationSet mimeType="application/ttml+xml"><Representation>
            <SegmentTemplate duration="2" media="first-$Number$.xml"/>
        </Representation></AdaptationSet></Period>
        <Period start="PT2.5S">{video}</Period>
        <Period start="PT4S">{video}<AdaptationSet mimeType="application/ttml+xml"><Representation>
            <SegmentTemplate timescale="10" presentationTimeOffset="25" media="last-$Time$.xml">
            <SegmentTimeline><S t="0" d="20" r="2"/></SegmentTimeline></SegmentTemplate>
        </Representation></AdaptationSet></Period></MPD>"#
    );
    let manifest = dash::parse_at(&xml, false, |_| None).unwrap();
    let mut offer = Offer::Dash {
        manifest: Box::new(manifest),
        base: "https://media.test/".to_owned(),
    };
    // Playback calls the first second zero.
    offer.subtitles(ms(1_000))
}

#[test]
fn a_period_without_the_language_is_silent() {
    let tracks = periods();
    let [
        Text {
            source: Some(source),
            ..
        },
    ] = &tracks[..]
    else {
        panic!("one track from both periods");
    };
    let length = Some(ms(5_000));
    for (at, path, from, until) in [
        (1_100, "first-2.xml", 1_000, 1_500),
        (1_500, "last-20.xml", 3_000, 4_500),
        (4_500, "last-40.xml", 4_500, 5_000),
    ] {
        let (place, span) = source.stretch(ms(at), length).unwrap();
        let item = source.media.get(place).unwrap();
        assert_eq!(item.media.path, format!("https://media.test/{path}"));
        assert_eq!(span, (ms(from), ms(until)));
    }
    assert!(source.stretch(ms(5_000), length).is_none());
}

#[test]
fn a_newer_manifest_keeps_the_places_of_the_subtitles() {
    let named = |name: &str| {
        let mut track = periods().remove(0);
        track.info.label = name.to_owned();
        track
    };
    let mut all = Subtitles::default();
    assert!(all.adopt(vec![named("a"), named("b"), named("a")]));
    assert!(!all.adopt(vec![named("b"), named("a")]), "nothing new");
    assert!(all.adopt(vec![named("c"), named("b")]));
    let names: Vec<_> = all.list().into_iter().map(|track| track.label).collect();
    assert_eq!(names, ["a", "b", "a", "c"]);
}

fn other(track: Option<usize>) -> Event<'static> {
    Event::SecondSubtitle {
        track,
        delay: Time::ZERO,
    }
}

fn languages(uri: &str) -> &'static str {
    let extra = format!(
        r#"#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="text",NAME="Français",LANGUAGE="fr",URI="{uri}""#
    );
    subtitled(&format!("{extra}\n"))
}

fn pair(network: impl FnMut(&str, u32) -> Result<u64, Failure> + 'static) -> Host {
    let mut host = hls(network);
    host.source = languages("fr/list").into();
    host.files
        .insert("fr/list".to_owned(), host.files["text/list"].clone());
    for n in 1..=LENGTH / SEGMENT {
        let french = line(&host, n).replace("Line", "Ligne");
        host.files.insert(format!("fr/{n}.vtt"), french);
    }
    host.send(choose(Some(0)));
    host.send(other(Some(1)));
    host
}

fn received(host: &Host, second: bool) -> Vec<(Time, Time, Option<&str>)> {
    host.commands
        .iter()
        .filter_map(|command| {
            let Command::Cues {
                from,
                until,
                cues,
                second: slot,
            } = command
            else {
                return None;
            };
            (*slot == second).then(|| {
                (
                    *from,
                    *until,
                    cues.as_ref().map(|lines| {
                        assert_eq!(lines.len(), 1);
                        lines[0].text.as_str()
                    }),
                )
            })
        })
        .collect()
}

#[test]
fn refusing_one_playlist_leaves_the_other_playing() {
    for second in [false, true] {
        let refused = if second { "fr/list" } else { "text/list" };
        let mut host = pair(move |path, _| {
            if path != refused {
                Ok(20_000)
            } else if second {
                Err(Failure::Damaged)
            } else {
                Err(Failure::Status(403))
            }
        });
        host.play();
        assert_eq!(host.error, None);
        assert_eq!(host.pictures().len(), 10);
        assert_eq!(host.tries[refused], if second { 3 } else { 1 });
        assert_eq!(received(&host, second), [(Time::ZERO, Time::MAX, None)]);
        let good = received(&host, !second);
        assert_eq!(good.len(), 10);
        assert_eq!(good[9].2, Some(if second { "Line 10" } else { "Ligne 10" }));
    }
}

#[test]
fn separate_retries_deliver_each_line_once_and_only_to_its_language() {
    let mut host = pair(|path, attempt| match (path, attempt) {
        ("fr/list", 1) | ("text/2.vtt", 1) => Err(Failure::Lost),
        ("fr/4.vtt", 1) => Err(Failure::Damaged),
        ("fr/6.vtt", _) => Err(Failure::Status(404)),
        _ => Ok(20_000),
    });
    host.play();
    assert_eq!(host.error, None);
    for path in ["fr/list", "text/2.vtt", "fr/4.vtt"] {
        assert_eq!(host.tries[path], 2, "{path}");
    }
    let primary = received(&host, false);
    let secondary = received(&host, true);
    assert_eq!((primary.len(), secondary.len()), (10, 10));
    for (i, (a, b)) in primary.iter().zip(secondary).enumerate() {
        let n = i + 1;
        assert_eq!((a.0, a.1), (b.0, b.1));
        assert_eq!(a.2.unwrap(), format!("Line {n}"));
        assert_eq!(b.2, (n != 6).then(|| format!("Ligne {n}")).as_deref());
    }
}

#[test]
fn canceled_playlist_and_segment_replies_cannot_replace_the_new_reader() {
    for slow in ["fr/list", "fr/1.vtt"] {
        let mut host = pair(move |path, n| Ok(if path == slow && n == 1 { 1 } else { 20_000 }));
        host.open();
        host.until(|h| h.tries.contains_key(slow));
        let id = *host
            .kept
            .iter()
            .find(|(_, (path, _))| path == slow)
            .unwrap()
            .0;
        host.send(other(None));
        assert!(host.commands.contains(&Command::Cancel(id)));
        host.send(other(Some(1)));
        host.until(|h| h.tries.get(slow) == Some(&2));
        if slow == "fr/list" {
            host.send(Event::Failed {
                id,
                failure: Failure::Status(404),
            });
        } else {
            let body = line(&host, 1);
            host.send(Event::Body {
                id,
                body: body.as_bytes(),
                address: "https://media.test/film/fr/1.vtt",
            });
        }
        host.send(Event::Play);
        host.until(Host::over);
        assert_eq!(host.error, None);
        assert_eq!(host.tries["text/list"], 1);
        assert_eq!(received(&host, false).len(), 10);
        let second = received(&host, true);
        assert_eq!(second.len(), 10);
        assert_eq!(second[0].2, Some("Ligne 1"));
    }
}

fn dash_pair() -> Host {
    let mut host = Host::new(|_, _| Ok(8_000));
    let tracks = r#"<AdaptationSet mimeType="text/vtt" lang="en"><Representation>
        <SegmentTemplate duration="2" media="en/$Number$.vtt"/>
        </Representation></AdaptationSet>
        <AdaptationSet mimeType="application/ttml+xml" lang="fr"><Representation>
        <SegmentTemplate duration="2" media="fr/$Number$.xml"/>
        </Representation></AdaptationSet></Period>"#;
    host.source = manifest().replace("</Period>", tracks).into();
    for n in 1..=10 {
        let start = 2 * (n - 1);
        host.files.insert(
            format!("en/{n}.vtt"),
            format!(
                "WEBVTT\n\n00:{start:02}.000 --> 00:{:02}.000\nLine {n}\n",
                start + 1
            ),
        );
        host.files.insert(
            format!("fr/{n}.xml"),
            format!(r#"<tt><body><p begin="{start}s" dur="1s">Ligne {n}</p></body></tt>"#),
        );
    }
    host
}

#[test]
fn dash_documents_and_segments_follow_independent_delays() {
    let mut host = dash_pair();
    host.open();
    host.seek(ms(9_000));
    host.send(choose(Some(0)));
    host.send(Event::SecondSubtitle {
        track: Some(1),
        delay: ms(4_000),
    });
    host.until(|h| h.cues.len() >= 6 || h.over());
    assert_eq!(host.error, None);
    assert_eq!(
        received(&host, false)[0],
        (ms(8_000), ms(10_000), Some("Line 5"))
    );
    assert_eq!(
        received(&host, true)[0],
        (ms(4_000), ms(6_000), Some("Ligne 3"))
    );
}

#[test]
fn dash_moves_both_languages_with_the_picture() {
    let mut host = dash_pair();
    host.source = routes::on(&host.source, &["one", "two"]).into();
    host.trouble = Box::new(|server, path, _| {
        (server == "one" && path.starts_with('v') && path.ends_with("/3")).then_some(Failure::Lost)
    });
    host.send(choose(Some(0)));
    host.send(other(Some(1)));
    host.play();
    assert_eq!(host.error, None);
    assert!(host.served.iter().any(|p| p.starts_with("two:v")));
    for (second, language) in [(false, "en"), (true, "fr")] {
        let language = format!("/{language}/");
        let paths: Vec<_> = host
            .commands
            .iter()
            .filter_map(|command| match command {
                Command::Fetch {
                    from,
                    purpose: Purpose::Text,
                    ..
                } if from.path.contains(&language) => Some(from.path.as_str()),
                _ => None,
            })
            .collect();
        assert!(paths.first().unwrap().starts_with("https://one."));
        let moved = paths.partition_point(|p| p.starts_with("https://one."));
        assert!(moved < paths.len(), "{paths:?}");
        assert!(paths[moved..].iter().all(|p| p.starts_with("https://two.")));
        let notes = received(&host, second);
        assert_eq!(notes.len(), 10);
        assert!(notes.iter().all(|s| s.2.is_some()));
    }
}

#[test]
fn dash_matches_subtitle_servers_by_name_across_periods() {
    let period = |start, urls: &str| {
        format!(
            r#"<Period start="PT{start}S">
      <AdaptationSet mimeType="video/mp4"><Representation codecs="avc1">
        <SegmentTemplate duration="1" media="$Number$.m4s"/>
      </Representation></AdaptationSet>
      <AdaptationSet mimeType="text/vtt">{urls}
        <Representation><BaseURL>file:///invalid.vtt</BaseURL></Representation>
        <Representation><BaseURL>sub/{start}.vtt</BaseURL></Representation>
      </AdaptationSet></Period>"#
        )
    };
    let first = period(
        0,
        r#"<BaseURL serviceLocation="a">https://first.test/</BaseURL>
        <BaseURL serviceLocation="local">file:///invalid/</BaseURL>
        <BaseURL serviceLocation="empty"> </BaseURL>
        <BaseURL serviceLocation="b">https://second.test/</BaseURL>"#,
    );
    let next = period(
        2,
        r#"<BaseURL serviceLocation="b">https://second.test/later/</BaseURL>
        <BaseURL serviceLocation="a">https://first.test/later/</BaseURL>"#,
    );
    let xml = format!(r#"<MPD mediaPresentationDuration="PT4S">{first}{next}</MPD>"#);
    let mut offer = Offer::Dash {
        manifest: Box::new(dash::parse_at(&xml, false, |_| None).unwrap()),
        base: "https://media.test/".to_owned(),
    };
    let mut source = offer.subtitles(Time::ZERO).remove(0).source.unwrap();
    assert_eq!(source.media.routes.len(), 2);
    let later = source.stretch(ms(2000), None).unwrap().0;
    assert_eq!(
        source.media.get(later).unwrap().media.path,
        "https://first.test/later/sub/2.vtt"
    );
    assert!(source.media.follow(1));
    for (time, path) in [
        (0, "https://second.test/sub/0.vtt"),
        (2000, "https://second.test/later/sub/2.vtt"),
    ] {
        let place = source.stretch(ms(time), None).unwrap().0;
        assert_eq!(source.media.get(place).unwrap().media.path, path);
    }
}

#[test]
fn dash_bounds_the_inherited_addresses_of_optional_subtitle_servers() {
    // Each mirror keeps the prefix from the period as well as its own path.
    let prefix = "a".repeat(1024);
    let server = format!("<BaseURL>{}/</BaseURL>", "b".repeat(4000));
    let alternatives = server.repeat(7);
    let versions = "<Representation><BaseURL>sub.vtt</BaseURL></Representation>".repeat(256);
    let tracks = format!(
        r#"<AdaptationSet mimeType="text/vtt">
        <BaseURL>main/</BaseURL>{alternatives}{versions}</AdaptationSet></Period>"#
    );
    let xml = manifest()
        .replace("<Period>", &format!("<Period><BaseURL>{prefix}/</BaseURL>"))
        .replace("</Period>", &tracks);
    let parsed = dash::parse_at(&xml, false, |_| None).unwrap();
    let period = &parsed.periods[0];
    assert!(!period.video.is_empty());
    assert_eq!(period.text[0].mirrors.len(), 8);
    let bytes: usize = period
        .text
        .iter()
        .flat_map(|t| &t.mirrors)
        .flat_map(|m| &m.bases)
        .map(String::len)
        .sum();
    assert!(bytes <= crate::adaptive::MAX_MANIFEST_BYTES);
}

#[test]
fn a_live_playlist_tries_again_without_interrupting_the_other() {
    let mut host = live::service(live::Kind::Hls, |path, n| match (path, n) {
        ("text/fr", 1 | 4) => Err(Failure::Status(403)),
        _ => Ok(20_000),
    });
    host.files
        .insert("film".to_owned(), languages("text/fr").to_owned());
    host.send(choose(Some(0)));
    host.send(other(Some(1)));
    host.open();
    host.send(Event::Play);
    host.until(|h| h.now >= 29_000);
    assert_eq!(host.tries["text/fr"], 1);
    assert_eq!(received(&host, true), [(Time::ZERO, Time::MAX, None)]);
    let first = received(&host, false).len();
    assert!(first > 10);
    host.until(Host::over);
    assert_eq!(host.error, None);
    assert!(host.tries["text/fr"] > 4);
    let primary = received(&host, false);
    let secondary = received(&host, true);
    assert!(primary.len() > first);
    assert!(secondary.len() > 1);
    assert!(secondary[1..].iter().all(|s| s.2.is_some()));
    assert_eq!(secondary.last(), primary.last());
}

#[test]
fn both_live_languages_follow_the_picture_to_its_next_server() {
    let mut slow = 2;
    let mut host = live::service(live::Kind::Hls, move |path, _| {
        if path.ends_with(".vtt") && slow > 0 {
            slow -= 1;
            return Ok(1);
        }
        Ok(20_000)
    });
    let names = ["one", "two"];
    let mut master = routes::on(master(), &names);
    for server in names {
        let path = format!("PATHWAY-ID=\"{server}\"");
        let tracks = format!(
            r#"#EXTM3U
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="{server}",NAME="English",LANGUAGE="en",URI="https://{server}{ROOT}text/list"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="{server}",NAME="Français",LANGUAGE="fr",URI="https://{server}{ROOT}text/fr""#
        );
        master = master
            .replace(&path, &format!("{path},SUBTITLES=\"{server}\""))
            .replace("#EXTM3U", &tracks);
    }
    host.files.insert("film".to_owned(), master);
    host.send(choose(Some(0)));
    host.send(other(Some(1)));
    host.open();
    host.send(Event::Play);
    host.until(|h| h.kept.values().filter(|(p, _)| p.ends_with(".vtt")).count() == 2);
    let waiting: Vec<_> = host
        .kept
        .iter()
        .filter_map(|(&id, (path, _))| path.ends_with(".vtt").then_some(id))
        .collect();
    host.trouble = Box::new(|server, _, _| (server == "one").then_some(Failure::Status(403)));
    host.until(|h| h.now >= 10_000 || h.over());
    assert_eq!(host.error, None);
    for id in waiting {
        assert!(host.commands.contains(&Command::Cancel(id)));
    }
    let fetches = host.commands.iter().filter_map(|command| match command {
        Command::Fetch { from, .. } if from.path.contains("/text/") => Some(from.path.as_str()),
        _ => None,
    });
    let mut moved = fetches.skip_while(|path| !path.starts_with("https://two."));
    assert!(moved.next().is_some());
    for path in moved {
        assert!(path.starts_with("https://two."), "{path}");
    }
    for second in [false, true] {
        let lines = received(&host, second);
        assert!(!lines.is_empty());
        assert!(lines.iter().all(|s| s.2.is_some()));
    }
}
