//! Deterministic regression corpus for metadata that can be cut off by an
//! interrupted transfer. Check every character boundary, including multibyte
//! text, then disturb individual fields without a random seed or network.
use crate::{
    adaptive::{MAX_SEGMENTS, dash, hls},
    captions,
    playlist::Playlist,
    time::Time,
};

fn variations(input: &str, mut check: impl FnMut(&str)) {
    check(input);
    for (i, ch) in input.char_indices() {
        check(&input[..i]);
        for replacement in ["", "0", "<", "\0", "é", "18446744073709551616"] {
            let mut changed = input.to_owned();
            changed.replace_range(i..i + ch.len_utf8(), replacement);
            check(&changed);
        }
    }
}

#[test]
fn damaged_subtitle_scripts_keep_valid_intervals_and_order() {
    for sample in [
        "WEBVTT\n\nREGION\nid:r\nlines:3\nviewportanchor:20%,70%\n\n00:00.500 --> 00:01.500 region:r\nText",
        "WEBVTT\r\n\r\n00:01.125 --> 00:02.050\r\n<i>مرحبا</i>\r\n\r\n00:00.125 --> 00:01.000\n世界",
        "Dialogue: 1,0:00:00.00,0:00:03.50,Default,,0,0,0,,{\\an8}青\\N{\\i1}Italic",
        "1\n00:00:01,000 --> 00:00:02,999\nText\n\n2\n00:00:03,001 --> 00:00:04,000\nMore",
    ] {
        variations(sample, |s| {
            let Some(cues) = captions::parse(s) else {
                return;
            };
            assert!(cues.is_sorted_by(|a, b| a.start <= b.start));
            for cue in cues {
                assert!(cue.start >= 0. && cue.start < cue.end && cue.end.is_finite());
                assert!(!cue.text.is_empty() && !cue.text.contains('\0'));
            }
        });
    }
}

#[test]
fn damaged_dash_timelines_preserve_random_access_bounds() {
    let sample = r#"<MPD mediaPresentationDuration="PT6S"><Period>
    <AdaptationSet contentType="video" codecs="avc1.42E01E">
    <Representation id="高" bandwidth="600000">
    <SegmentTemplate timescale="90000" media="$RepresentationID$/$Number$-$Time$.m4s">
    <SegmentTimeline><S t="0" d="180000" r="2"/></SegmentTimeline>
    </SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
    variations(sample, |s| {
        let Ok(p) = dash::parse_at(s, false, |_| None) else {
            return;
        };
        for period in p.periods {
            for level in period.video {
                let idx = level.segments;
                assert!(idx.len() <= MAX_SEGMENTS);
                assert!(idx.start(idx.len()).is_none() && idx.get(usize::MAX).is_err());
                for i in [0, idx.len() / 2, idx.len().saturating_sub(1)] {
                    if let Ok(segment) = idx.get(i) {
                        assert_eq!(idx.start(i), Some(segment.start));
                        assert!(segment.duration > Time::ZERO);
                        assert!(segment.start <= idx.end());
                    }
                }
            }
        }
    });
}

#[test]
fn damaged_hls_is_never_reinterpreted_as_a_channel_list() {
    let sample = "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXT-X-MEDIA-SEQUENCE:5\n#EXTINF:2.0,Épisode\nfile.ts\n#EXT-X-ENDLIST\n";
    variations(sample, |s| {
        let _ = hls::parse_with_keys(s, false);
        if s.lines()
            .any(|line| line.trim_start().starts_with("#EXT-X-"))
        {
            assert!(!matches!(Playlist::parse(s), Ok(Playlist::Channels(_))));
        }
    });
}

#[test]
fn damaged_ranges_cannot_change_the_selected_bytes_or_overrun_the_destination() {
    use crate::source::{Body, Read, ReadError};

    let read = Read::new(2048, 128, 512).unwrap();
    variations("bytes 128-639/2048", |value| {
        if read.validate(206, Some(value), None).is_err() {
            return;
        }
        for split in [0, 1, 127, 511, 512] {
            let mut body = Body::resource(512, Some(128), Some(value), None).unwrap();
            assert_eq!(body.accept(split), Ok(0));
            assert_eq!(body.accept(u64::MAX), Err(ReadError::Range));
            assert_eq!(body.finish().is_ok(), split == 512);
            assert_eq!(body.accept(512 - split), Ok(split));
            assert_eq!(body.accept(1), Err(ReadError::Range));
            assert_eq!(body.finish(), Ok(()));
        }
    });
}

#[test]
fn damaged_hls_parts_preserve_strictly_increasing_time_and_sequence() {
    let sample = r#"#EXTM3U
#EXT-X-TARGETDURATION:1
#EXT-X-MAP:URI="init.mp4"
#EXT-X-MEDIA-SEQUENCE:20
#EXT-X-PART:DURATION=0.25,URI="f",BYTERANGE="32@0"
#EXT-X-PART:DURATION=0.25,URI="f",BYTERANGE="32"
#EXTINF:0.5,
whole
#EXT-X-GAP
#EXTINF:1,
missing
#EXTINF:1,
next"#;
    variations(sample, |s| {
        let Ok(hls::Manifest::Media(window)) = hls::parse_with_keys(s, false) else {
            return;
        };
        assert!(!window.segments.is_empty() && window.segments.len() <= MAX_SEGMENTS);
        for pair in window.segments.windows(2) {
            assert!(pair[0].number <= pair[1].number);
            assert!(pair[0].start < pair[1].start, "{s}");
        }
        for item in window.segments {
            assert!(item.start + item.duration > item.start);
            if let Some((first, last)) = item.media.range {
                assert!(first <= last && last < 1 << 53);
            }
        }
    });
}

#[test]
fn hls_rejects_nonadvancing_timestamps_and_late_deltas() {
    for suffix in [
        "#EXT-X-MAP:URI=\"i\"\n#EXT-X-PART:DURATION=1e-300,URI=\"p\"",
        "#EXT-X-SKIP:SKIPPED-SEGMENTS=2\n#EXTINF:1,\nb",
    ] {
        let input = format!("#EXTM3U\n#EXTINF:10,\na\n{suffix}\n#EXT-X-ENDLIST");
        assert!(hls::parse_with_keys(&input, false).is_err(), "{input}");
    }
    // Parts that are longer than their segment give way to it.
    let input = r#"#EXTM3U
#EXTINF:10,
a
#EXT-X-MAP:URI="i"
#EXT-X-PART:DURATION=0.02,URI="p1"
#EXT-X-PART:DURATION=0.02,URI="p2"
#EXTINF:0.01,
b
#EXTINF:2,
c
#EXT-X-ENDLIST"#;
    let Ok(hls::Manifest::Media(window)) = hls::parse_with_keys(input, false) else {
        panic!("{input}");
    };
    let paths: Vec<_> = window.segments.iter().map(|s| &*s.media.path).collect();
    assert_eq!(paths, ["a", "b", "c"]);
    for pair in window.segments.windows(2) {
        assert_eq!(pair[0].start + pair[0].duration, pair[1].start);
    }
}

#[test]
fn skipped_hls_objects_count_against_the_allocation_limit() {
    let mut input = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\na\n");
    input.push_str(&"#EXT-X-GAP\n#EXTINF:1,\nb\n".repeat(MAX_SEGMENTS - 1));
    assert!(hls::parse_with_keys(&input, false).is_ok());
    input.push_str("#EXTINF:1,\nc\n");
    assert!(hls::parse_with_keys(&input, false).is_err());
}
