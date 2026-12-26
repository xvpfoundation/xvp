//! Which quality and which language play.

use super::*;

/// Play the film with these wishes. Returns the first qualities of the picture
/// and the best one, on a connection that carries all of them.
fn wished(preferences: Preferences) -> Host {
    let mut host = Host::new(|_, _| Ok(60_000));
    host.send(Event::Prefer(preferences));
    host.play();
    assert_eq!(host.error, None);
    host
}

fn best(host: &Host) -> String {
    let last = host.pictures().last().copied().unwrap().to_owned();
    last.split('/').next().unwrap().to_owned()
}

#[test]
fn a_picture_is_no_better_than_the_viewer_can_see() {
    let limits = [
        (None, None, None, "v1080"),
        // The smallest one that fills the player.
        (Some((640, 360)), None, None, "v360"),
        (Some((640, 361)), None, None, "v720"),
        (Some((9_000, 9_000)), None, None, "v1080"),
        // One that this device can decode in time.
        (None, Some(1_080), None, "v720"),
        (None, Some(720), None, "v360"),
        (None, Some(100), None, "v360"),
        // One that the application pays for.
        (None, None, Some(3_999_999), "v720"),
        (Some((640, 361)), None, Some(500_000), "v360"),
    ];
    for (surface, overload, max_bitrate, expected) in limits {
        let host = wished(Preferences {
            surface,
            overload,
            max_bitrate,
            ..Preferences::default()
        });
        assert_eq!(
            best(&host),
            expected,
            "{surface:?} {overload:?} {max_bitrate:?}"
        );
    }
}

#[test]
fn a_limit_below_every_quality_is_named() {
    let mut host = Host::new(|_, _| Ok(60_000));
    host.send(Event::Prefer(Preferences {
        max_bitrate: Some(1_000),
        ..Preferences::default()
    }));
    host.play();
    let expected = Error::Unsupported(Missing::Quality);
    assert_eq!(host.error, Some(expected));
}

#[test]
fn a_limit_that_changes_counts_from_the_next_segment_on() {
    let mut host = Host::new(|_, _| Ok(60_000));
    host.open();
    host.send(Event::Play);
    host.until(|h| h.running && h.pictures().last().is_some_and(|p| p.starts_with("v1080")));
    let before = host.pictures().len();
    host.send(Event::Prefer(Preferences {
        surface: Some((300, 300)),
        ..Preferences::default()
    }));
    host.until(Host::over);
    // One more was on its way.
    let after = &host.pictures()[before + 1..];
    assert!(!after.is_empty() && after.iter().all(|p| p.starts_with("v360")));
    let flushes = host.commands.iter();
    let flushes = flushes.filter(|c| matches!(c, Command::Flush { .. }));
    assert_eq!(flushes.count(), 1, "what is loaded still plays");
}

#[test]
fn a_viewer_can_insist_on_a_quality_and_leave_it_to_the_engine_again() {
    let mut host = Host::new(|_, _| Ok(60_000));
    host.open();
    host.send(Event::Play);
    host.until(|h| h.running && h.position > ms(3_000));
    let track = Track::Video;
    host.send(Event::Select {
        track,
        quality: Some(0),
    });
    let before = host.pictures().len();
    // It shows at once, not after what is loaded.
    host.until(|h| h.pictures().len() == before + 3);
    let insisted = &host.pictures()[before..];
    assert!(insisted.iter().all(|p| p.starts_with("v360")));
    assert_eq!(insisted.first(), Some(&"v360/2"));
    let quality = None;
    host.send(Event::Select { track, quality });
    host.until(Host::over);
    assert_eq!(host.error, None);
    assert_eq!(best(&host), "v1080");
}

/// The film with more sound: in Arabic, and in English with a description of the
/// picture.
fn spoken() -> &'static str {
    let set = |id: &str, tags: &str, inside: &str| {
        let (duration, offset) = (48 * SEGMENT, 48 * ORIGIN);
        format!(
            r#"<AdaptationSet mimeType="audio/mp4" {tags}>{inside}
            <Representation id="{id}" codecs="mp4a.40.2" bandwidth="128000">
            <SegmentTemplate timescale="48000" duration="{duration}"
            presentationTimeOffset="{offset}" initialization="$RepresentationID$/setup"
            media="$RepresentationID$/$Number$"/></Representation></AdaptationSet>"#
        )
    };
    let described =
        r#"<Accessibility schemeIdUri="urn:tva:metadata:cs:AudioPurposeCS:2007" value="1"/>"#;
    let more = set("arabic", r#"lang="ar-SY""#, "") + &set("told", r#"lang="en""#, described);
    let first = r#"<AdaptationSet mimeType="audio/mp4""#;
    let named = format!(r#"{first} lang="en""#);
    let (head, tail) = manifest().split_once(first).unwrap();
    let tail = tail.replace("</Period>", &format!("{more}</Period>"));
    format!("{head}{named}{tail}").leak()
}

fn sounds(host: &Host) -> Vec<&str> {
    let sound = host.played.iter().filter(|path| !path.starts_with('v'));
    let mut sound: Vec<_> = sound.map(|p| p.split('/').next().unwrap()).collect();
    sound.dedup();
    sound
}

#[test]
fn the_sound_is_in_the_language_of_the_viewer() {
    let wishes = [
        ("", None, "sound"),
        ("en", None, "sound"),
        ("en-GB", Some(false), "sound"),
        ("en", Some(true), "told"),
        ("ar", None, "arabic"),
        ("AR-sy", None, "arabic"),
        ("ar", Some(true), "arabic"),
        // Any sound is better than none.
        ("de", None, "sound"),
        ("de,ar-EG,en", None, "arabic"),
        ("de, en", Some(true), "told"),
    ];
    for (language, description, expected) in wishes {
        let mut host = Host::new(|_, _| Ok(20_000));
        host.source = spoken().into();
        host.send(Event::Prefer(Preferences {
            language: language.to_owned(),
            description,
            ..Preferences::default()
        }));
        host.play();
        assert_eq!(host.error, None);
        assert_eq!(sounds(&host), [expected], "{language:?} {description:?}");
    }
}

/// Packagers copy the three letters of a file into a manifest.
#[test]
fn languages_with_three_letters_are_the_same_languages() {
    let hls = |first: &str, second: &str| {
        let sound = "NAME=\"English\",DEFAULT=YES,";
        let another = format!(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Another\",LANGUAGE=\"{second}\",\
             URI=\"another/list\"\n#EXT-X-STREAM-INF"
        );
        let named = master().replace(sound, &format!("{sound}LANGUAGE=\"{first}\","));
        named.replacen("#EXT-X-STREAM-INF", &another, 1)
    };
    let dash = |first: &str, second: &str| {
        let named = spoken().replacen("lang=\"en\"", &format!("lang=\"{first}\""), 1);
        let named = named.replace("ar-SY", second);
        named.replace("id=\"arabic\"", "id=\"another\"")
    };
    for is_hls in [true, false] {
        for (first, second, wish, expected) in [
            ("es", "de", "de", "another"),
            ("spa", "deu", "de", "another"),
            ("spa", "ger", "de-AT", "another"),
            ("spa", "deu", "ger", "another"),
            ("spa", "deu", "es,de", "sound"),
            ("deu-CH", "deu", "de", "another"),
        ] {
            let mut host = Host::new(|_, _| Ok(20_000));
            let source = if is_hls {
                hls(first, second)
            } else {
                dash(first, second)
            };
            host.source = source.into();
            host.send(Event::Prefer(Preferences {
                language: wish.to_owned(),
                ..Preferences::default()
            }));
            host.play();
            assert_eq!(host.error, None);
            assert_eq!(sounds(&host), [expected], "{first} {second}, {wish}");
        }
    }
}

#[test]
fn a_film_with_its_own_sound_inside_the_video_plays_that() {
    let inside = "NAME=\"English\",LANGUAGE=\"en\"";
    let beside = |name: &str, language: &str| {
        format!("NAME=\"{name}\",LANGUAGE=\"{language}\",URI=\"{name}/list\"")
    };
    let (talk, german) = (beside("talk", "en"), beside("german", "de"));
    let first = format!("{inside},DEFAULT=YES");
    let other = format!("{german},DEFAULT=YES");
    for (entries, wish, expected) in [
        ([&*first, &talk, &german], "", None),
        ([&talk, &german, &first], "", None),
        ([inside, &talk, &german], "", None),
        ([&first, &talk, &german], "en", None),
        ([&first, &talk, &german], "fr", None),
        ([&first, &talk, &german], "de", Some("german")),
        ([inside, &talk, &other], "", Some("german")),
        ([&talk, inside, &german], "", Some("talk")),
    ] {
        let group =
            entries.map(|entry| format!("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",{entry}\n"));
        let (_, variants) = master().split_once("URI=\"sound/list\"\n").unwrap();
        let mut host = Host::new(|_, _| Ok(20_000));
        host.source = format!("#EXTM3U\n{}{variants}", group.concat()).into();
        host.send(Event::Prefer(Preferences {
            language: wish.to_owned(),
            ..Preferences::default()
        }));
        host.play();
        assert_eq!(host.error, None);
        assert_eq!(
            sounds(&host),
            Vec::from_iter(expected),
            "{wish:?} {entries:?}"
        );
    }
}

#[test]
fn the_sound_is_good_but_no_burden_when_a_language_has_several_qualities() {
    let choices: [(&[u32], u32); 4] = [
        (&[64_000, 128_000, 192_000], 128_000),
        (&[192_000, 135_000, 64_000], 135_000),
        (&[320_000, 256_000], 256_000),
        (&[96_000], 96_000),
    ];
    for (rates, expected) in choices {
        let (head, tail) = manifest()
            .split_once(r#"<Representation id="sound""#)
            .unwrap();
        let (one, tail) = tail.split_once("</Representation>").unwrap();
        let all = rates.iter().map(|rate| {
            let one = one.replace("128000", &rate.to_string());
            format!(r#"<Representation id="s{rate}"{one}</Representation>"#)
        });
        let all: String = all.collect();
        // Another one in the same language is a commentary.
        let other = r#"</AdaptationSet><AdaptationSet mimeType="audio/mp4">"#;
        let more = format!(r#"<Representation id="talk"{one}</Representation>"#);
        let mut host = Host::new(|_, _| Ok(20_000));
        host.source = format!("{head}{all}{other}{more}{tail}").into();
        host.play();
        assert_eq!(host.error, None);
        assert_eq!(sounds(&host), [format!("s{expected}")], "{rates:?}");
    }
}

#[test]
fn a_viewer_can_change_the_language_while_it_plays() {
    let mut host = Host::new(|_, _| Ok(20_000));
    host.source = spoken().into();
    host.open();
    host.send(Event::Play);
    host.until(|h| h.running && h.position > ms(5_000));
    host.send(Event::Select {
        track: Track::Audio,
        quality: Some(1),
    });
    host.until(Host::over);
    assert_eq!(host.error, None);
    assert_eq!(sounds(&host), ["sound", "arabic"]);
    let first = host.played.iter().find(|path| path.starts_with("arabic"));
    assert_eq!(first.unwrap(), "arabic/3", "it speaks at once");
}

#[test]
fn a_viewer_can_leave_the_language_to_the_engine_again() {
    let mut host = Host::new(|_, _| Ok(20_000));
    host.source = spoken().into();
    host.open();
    host.until(|h| !h.played.is_empty());
    for (quality, expected) in [(Some(1), "arabic"), (None, "sound")] {
        host.send(Event::Select {
            track: Track::Audio,
            quality,
        });
        // The viewer waits until the output has all that it needs for now.
        let full = |h: &Host| h.output.len() == 2 && h.output.values().all(|o| o.0 > ms(12_000));
        host.until(full);
        assert_eq!(sounds(&host).last(), Some(&expected));
    }
    // The picture was fine all along.
    let mut pictures: Vec<_> = host.played.iter().filter(|p| p.starts_with('v')).collect();
    let all = pictures.len();
    pictures.sort();
    pictures.dedup();
    assert_eq!(pictures.len(), all, "a picture was loaded twice");
}
