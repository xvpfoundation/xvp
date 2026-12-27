//! Playlists for what a download has stored. They say the same as the ones that were
//! read, except that every place is a file beside them. What nobody has stored, such as a
//! file with session data, is left out.

use super::{Audio, Encryption, Gap, Making, Preview, SessionData, Variant, Window};
use crate::time::{Time, Timescale};
use std::{fmt::Write, sync::Arc};

const DAY: i64 = 86_400;

/// Text for between quotation marks, which it cannot hold itself.
fn plain(text: &str) -> String {
    text.replace('"', "'")
}

/// Seconds with all their decimals.
fn seconds(nanoseconds: i64) -> String {
    let sign = if nanoseconds < 0 { "-" } else { "" };
    let count = nanoseconds.unsigned_abs();
    format!(
        "{sign}{}.{:09}",
        count / 1_000_000_000,
        count % 1_000_000_000
    )
}

fn nanoseconds(time: Time) -> i64 {
    Timescale::NANOSECONDS.floor(time)
}

/// A time since 1970 in words that [`super::date`] reads.
fn date(time: Time) -> String {
    let whole = Timescale::SECONDS.floor(time);
    let rest = nanoseconds(time - Timescale::SECONDS.time(whole));
    let (days, clock) = (whole.div_euclid(DAY), whole.rem_euclid(DAY));
    // Days to the civil calendar. March starts the year, so a leap day comes last.
    let days = days + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let of_year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day = of_era - (365 * of_year + of_year / 4 - of_year / 100);
    let month = (5 * day + 2) / 153;
    let year = era * 400 + of_year + i64::from(month >= 10);
    let (day, month) = (day - (153 * month + 2) / 5 + 1, (month + 2) % 12 + 1);
    let (hour, minute, second) = (clock / 3600, clock / 60 % 60, clock % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{rest:09}Z")
}

/// How the files behind a tag are locked. Without a number of its own, a segment uses the
/// one that it has in the playlist.
fn lock(encryption: Option<&Arc<Encryption>>, number: u64) -> String {
    let Some(encryption) = encryption else {
        return "#EXT-X-KEY:METHOD=NONE".to_owned();
    };
    let iv = encryption.iv.unwrap_or(u128::from(number));
    let key = plain(&encryption.key.path);
    format!("#EXT-X-KEY:METHOD=AES-128,URI=\"{key}\",IV=0x{iv:032x}")
}

impl Window {
    /// This playlist as text, for a stream that has an end.
    pub(crate) fn text(&self) -> String {
        let lengths = self.segments.iter().map(|segment| segment.duration);
        let longest = lengths
            .chain(self.gaps.iter().map(|gap| gap.duration))
            .max();
        let longest = Timescale::SECONDS.ceil(longest.unwrap_or_default()).max(1);
        let mut out = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-PLAYLIST-TYPE:VOD\n".to_owned();
        let _ = writeln!(out, "#EXT-X-TARGETDURATION:{longest}");
        let before = self.gaps.iter().filter(|gap| gap.after == 0).count() as u64;
        let first = self.segments.first().map_or(0, |segment| segment.number);
        let mut number = first.saturating_sub(before);
        let _ = writeln!(out, "#EXT-X-MEDIA-SEQUENCE:{number}");
        if let Some(start) = self.start {
            let _ = writeln!(out, "{}", offset(start));
        }
        if let Some(tiles) = self.tiles {
            let each = seconds(nanoseconds(tiles.duration.unwrap_or_default()));
            let (columns, rows) = (tiles.columns, tiles.rows);
            let _ = writeln!(out, "#EXT-X-TILES:LAYOUT={columns}x{rows},DURATION={each}");
        }
        for range in &self.ranges {
            let _ = writeln!(out, "#EXT-X-DATERANGE:{}", range.attributes);
        }
        let mut dates = self.dates.iter().peekable();
        let mut gaps = self.gaps.iter().peekable();
        let mut epoch = None;
        let mut locked = "#EXT-X-KEY:METHOD=NONE".to_owned();
        let mut setup = None;
        let mut begin = |out: &mut String, number: u64, now: u64| {
            if epoch != Some(now) {
                // The parser counts both, and other players know what the first one means.
                let next = epoch.and_then(|epoch: u64| epoch.checked_add(1));
                if next == Some(now) {
                    let _ = writeln!(out, "#EXT-X-DISCONTINUITY");
                } else {
                    let _ = writeln!(out, "#EXT-X-DISCONTINUITY-SEQUENCE:{now}");
                }
                epoch = Some(now);
            }
            while let Some((_, time)) = dates.next_if(|(at, _)| *at <= number) {
                let _ = writeln!(out, "#EXT-X-PROGRAM-DATE-TIME:{}", date(*time));
            }
        };
        let absent = |out: &mut String, gap: &Gap| {
            let length = seconds(nanoseconds(gap.duration).max(1));
            let _ = writeln!(out, "#EXT-X-GAP\n#EXTINF:{length},\nmissing");
        };
        for (at, segment) in self.segments.iter().enumerate() {
            while let Some(gap) = gaps.next_if(|gap| gap.after <= at) {
                begin(&mut out, number, gap.epoch);
                absent(&mut out, gap);
                number = number.saturating_add(1);
            }
            number = segment.number;
            begin(&mut out, number, segment.epoch);
            let wanted = Some((&segment.init, &segment.init_encryption));
            if let Some(init) = segment.init.as_ref().filter(|_| wanted != setup) {
                turn(
                    &mut out,
                    &mut locked,
                    segment.init_encryption.as_ref(),
                    number,
                );
                let bytes = init.range.map_or(String::new(), |(first, last)| {
                    format!(",BYTERANGE=\"{}@{first}\"", last - first + 1)
                });
                let path = plain(&init.path);
                let _ = writeln!(out, "#EXT-X-MAP:URI=\"{path}\"{bytes}");
                setup = wanted;
            }
            turn(&mut out, &mut locked, segment.encryption.as_ref(), number);
            // Differences of places add up to the last one, and rounded lengths do not.
            let (start, end) = (segment.start, segment.start + segment.duration);
            let length = seconds((nanoseconds(end) - nanoseconds(start)).max(1));
            let _ = writeln!(out, "#EXTINF:{length},");
            if let Some((first, last)) = segment.media.range {
                let count = last - first + 1;
                let _ = writeln!(out, "#EXT-X-BYTERANGE:{count}@{first}");
            }
            let _ = writeln!(out, "{}", segment.media.path);
            number = number.saturating_add(1);
        }
        for gap in gaps {
            begin(&mut out, number, gap.epoch);
            absent(&mut out, gap);
            number = number.saturating_add(1);
        }
        out.push_str("#EXT-X-ENDLIST\n");
        out
    }
}

/// Say how the next file is locked, if that changes.
fn turn(out: &mut String, now: &mut String, next: Option<&Arc<Encryption>>, number: u64) {
    let next = lock(next, number);
    if *now != next {
        let _ = writeln!(out, "{next}");
        *now = next;
    }
}

/// What a rendition says about itself.
fn characteristics(description: bool, making: Making) -> String {
    let all = [
        (description, "public.accessibility.describes-video"),
        (making.generated, "public.machine-generated"),
        (making.translated, "public.translation"),
    ];
    let names = all
        .into_iter()
        .filter_map(|(told, name)| told.then_some(name));
    let names: Vec<_> = names.collect();
    if names.is_empty() {
        return String::new();
    }
    format!(",CHARACTERISTICS=\"{}\"", names.join(","))
}

fn offset(start: Time) -> String {
    let start = seconds(nanoseconds(start));
    format!("#EXT-X-START:TIME-OFFSET={start}")
}

/// A master playlist with a single quality, its sound and its subtitles.
pub(crate) fn master(
    variant: &Variant,
    start: Option<Time>,
    images: Option<&Preview>,
    data: &[SessionData],
) -> String {
    let mut out = "#EXTM3U\n#EXT-X-VERSION:7\n".to_owned();
    if let Some(start) = start {
        let _ = writeln!(out, "{}", offset(start));
    }
    let spoken = |language: &str| match language {
        "" => String::new(),
        language => format!(",LANGUAGE=\"{}\"", plain(language)),
    };
    for data in data.iter().filter(|data| data.file.is_none()) {
        let (id, value) = (plain(&data.id), plain(&data.value));
        let language = spoken(&data.language);
        let _ = writeln!(
            out,
            "#EXT-X-SESSION-DATA:DATA-ID=\"{id}\",VALUE=\"{value}\"{language}"
        );
    }
    let named = |kind: &str, label: &str, language: &str| {
        let (label, language) = (plain(label), spoken(language));
        let group = kind.to_ascii_lowercase();
        format!("#EXT-X-MEDIA:TYPE={kind},GROUP-ID=\"{group}\",NAME=\"{label}\"{language}")
    };
    for (at, audio) in variant.audio.iter().enumerate() {
        let Audio {
            playlist,
            language,
            description,
            channels,
            label,
            making,
        } = audio;
        let first = if at == 0 { "YES" } else { "NO" };
        let mut text = named("AUDIO", label, language);
        let _ = write!(text, ",DEFAULT={first},AUTOSELECT=YES");
        text += &characteristics(*description, *making);
        if let Some(channels) = channels {
            let _ = write!(text, ",CHANNELS=\"{channels}\"");
        }
        if let Some(playlist) = playlist {
            let _ = write!(text, ",URI=\"{}\"", playlist.path);
        }
        let _ = writeln!(out, "{text}");
    }
    for track in variant.subtitles.iter() {
        let text = named("SUBTITLES", &track.label, &track.language);
        let forced = if track.forced { "YES" } else { "NO" };
        let (path, making) = (&track.playlist.path, characteristics(false, track.making));
        let _ = writeln!(out, "{text},FORCED={forced}{making},URI=\"{path}\"");
    }
    for track in variant.captions.iter() {
        let text = named("CLOSED-CAPTIONS", &track.label, &track.language);
        let service = track.service.instream_id();
        let _ = writeln!(out, "{text},INSTREAM-ID=\"{service}\"");
    }
    if let Some(images) = images {
        let (rate, path) = (images.bandwidth, &images.playlist.path);
        let _ = writeln!(
            out,
            "#EXT-X-IMAGE-STREAM-INF:BANDWIDTH={rate},URI=\"{path}\""
        );
    }
    let mut text = format!("#EXT-X-STREAM-INF:BANDWIDTH={}", variant.bandwidth);
    let mut add = |name: &str, value: &str| {
        if !value.is_empty() {
            let _ = write!(text, ",{name}=\"{}\"", plain(value));
        }
    };
    add("CODECS", &variant.codecs);
    add("SUPPLEMENTAL-CODECS", &variant.formats.supplemental);
    for (group, there) in [
        ("AUDIO", !variant.audio.is_empty()),
        ("SUBTITLES", !variant.subtitles.is_empty()),
        ("CLOSED-CAPTIONS", !variant.captions.is_empty()),
    ] {
        if there {
            add(group, &group.to_ascii_lowercase());
        }
    }
    let size = &variant.resolution;
    if !size.is_empty() && size.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        let _ = write!(text, ",RESOLUTION={size}");
    }
    if let Some(pace) = variant.shape.pace {
        let _ = write!(text, ",FRAME-RATE={}.{:03}", pace / 1000, pace % 1000);
    }
    if let Some(range) = variant.formats.video_range {
        let _ = write!(text, ",VIDEO-RANGE={range}");
    }
    let _ = writeln!(out, "{text}\n{}", variant.playlist.path);
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Extras, Manifest, parse_with_keys};
    use super::*;

    fn window(text: &str) -> Window {
        match parse_with_keys(text, false).unwrap() {
            Manifest::Media(window) => window,
            Manifest::Master(..) => panic!("a media playlist"),
        }
    }

    fn whole(text: &str) -> (Vec<Variant>, Extras) {
        match parse_with_keys(text, false).unwrap() {
            Manifest::Master(variants, extras) => (variants, extras),
            Manifest::Media(_) => panic!("a master playlist"),
        }
    }

    /// Everything that a player takes from a segment. A key without a number uses the one
    /// of the segment.
    fn told(window: &Window) -> Vec<String> {
        let segments = window.segments.iter().map(|segment| {
            let lock = |encryption: &Option<Arc<Encryption>>| {
                let number = u128::from(segment.number);
                let lock = |e: &Arc<Encryption>| (e.key.clone(), e.iv.unwrap_or(number));
                encryption.as_ref().map(lock)
            };
            format!(
                "{} {} {:?} {:?} {:?} {:?} {:?} {:?}",
                segment.number,
                segment.epoch,
                segment.start,
                segment.duration,
                segment.media,
                segment.init,
                lock(&segment.encryption),
                lock(&segment.init_encryption)
            )
        });
        let rest = format!(
            "{:?} {:?} {:?} {:?} {:?} {:?}",
            window.gaps, window.dates, window.ranges, window.tiles, window.start, window.refresh
        );
        segments.chain([rest]).collect()
    }

    #[test]
    fn a_playlist_that_is_written_says_what_was_read() {
        let text = r#"#EXTM3U
#EXT-X-TARGETDURATION:7
#EXT-X-MEDIA-SEQUENCE:40
#EXT-X-DISCONTINUITY-SEQUENCE:3
#EXT-X-START:TIME-OFFSET=-4.5
#EXT-X-DATERANGE:ID="a",CLASS="b",START-DATE="2024-02-29T23:59:59.5Z",X-NAME="c,d"
#EXT-X-GAP
#EXTINF:6.006,
gone
#EXT-X-KEY:METHOD=AES-128,URI="k1",IV=0x0000000000000000000000000000000f
#EXT-X-MAP:URI="setup",BYTERANGE="100@0"
#EXT-X-KEY:METHOD=AES-128,URI="k2"
#EXT-X-PROGRAM-DATE-TIME:2024-02-29T23:59:59.123456789+01:00
#EXTINF:6.006,A title
#EXT-X-BYTERANGE:1000@100
file
#EXTINF:5.9999999,
#EXT-X-BYTERANGE:500
file
#EXT-X-GAP
#EXTINF:2,
gone
#EXT-X-DISCONTINUITY
#EXT-X-KEY:METHOD=NONE
#EXT-X-MAP:URI="other"
#EXT-X-PROGRAM-DATE-TIME:1969-12-31T00:00:00Z
#EXTINF:0.0416667,
last?a=1&b
#EXT-X-DISCONTINUITY
#EXT-X-DISCONTINUITY
#EXTINF:0,
end
#EXT-X-GAP
#EXTINF:3,
gone
#EXT-X-ENDLIST"#;
        let read = window(text);
        assert_eq!((read.segments.len(), read.gaps.len()), (4, 3));
        let again = window(&read.text());
        assert_eq!(told(&again), told(&read), "{}", read.text());
    }

    #[test]
    fn grids_of_images_keep_their_layout() {
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:12\n\
            #EXT-X-TILES:RESOLUTION=160x90,LAYOUT=3x2,DURATION=2.002\n\
            #EXTINF:12,\ntiles.jpg\n#EXT-X-ENDLIST\n";
        let read = window(text);
        assert!(read.tiles.is_some());
        assert_eq!(told(&window(&read.text())), told(&read));
    }

    #[test]
    fn a_master_that_is_written_says_what_was_read() {
        let text = r#"#EXTM3U
#EXT-X-START:TIME-OFFSET=12.25
#EXT-X-SESSION-DATA:DATA-ID="com.a.title",VALUE="Night, and day",LANGUAGE="en"
#EXT-X-SESSION-DATA:DATA-ID="com.a.year",VALUE=""
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="Deutsch",LANGUAGE="de",URI="de",CHANNELS="6"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="English, described",LANGUAGE="en",URI="en",CHARACTERISTICS="public.accessibility.describes-video,public.translation"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="Inside the video",LANGUAGE="fr"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="t",NAME="Deutsch",LANGUAGE="de",FORCED=YES,URI="t1",CHARACTERISTICS="public.machine-generated"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="t",NAME="Other",URI="t2"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="c",NAME="CC",LANGUAGE="en",INSTREAM-ID="CC1"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="c",NAME="More",INSTREAM-ID="SERVICE3"
#EXT-X-IMAGE-STREAM-INF:BANDWIDTH=900,CODECS="jpeg",URI="images"
#EXT-X-STREAM-INF:BANDWIDTH=4000,CODECS="hvc1.2.4.L150,ec-3",SUPPLEMENTAL-CODECS="dvh1.08.06/db1p",RESOLUTION=1920x1080,FRAME-RATE=23.976,VIDEO-RANGE=PQ,AUDIO="a",SUBTITLES="t",CLOSED-CAPTIONS="c"
video
"#;
        let (variants, extras) = whole(text);
        let images = extras.previews.first();
        let written = master(&variants[0], extras.start, images, &extras.data);
        let (again, more) = whole(&written);
        assert_eq!(format!("{again:?}"), format!("{variants:?}"), "{written}");
        assert_eq!((more.start, &more.data), (extras.start, &extras.data));
        assert_eq!(more.data.len(), 2);
        assert_eq!(more.previews[0].playlist, extras.previews[0].playlist);
        assert!(more.previews[0].images);
    }

    #[test]
    fn a_name_cannot_add_attributes() {
        let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=x\"y,URI=\"s\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\",RESOLUTION=1x1\"z\nvideo\n";
        let (variants, extras) = whole(text);
        assert_eq!(variants[0].audio[0].label, "x\"y");
        let (again, _) = whole(&master(&variants[0], extras.start, None, &[]));
        assert_eq!(again[0].audio[0].label, "x'y");
        assert_eq!(again[0].audio[0].playlist.as_ref().unwrap().path, "s");
        assert_eq!(again[0].resolution, "");
    }

    #[test]
    fn dates_come_back_from_every_part_of_the_calendar() {
        for text in [
            "1970-01-01T00:00:00Z",
            "1969-12-31T23:59:59.25Z",
            "2000-02-29T12:00:00.000000001Z",
            "2023-12-31T23:59:59.999Z",
            "2100-03-01T00:00:00Z",
            "1601-01-01T00:00:00Z",
        ] {
            let time = super::super::date(text).unwrap();
            assert_eq!(super::super::date(&date(time)), Some(time), "{text}");
        }
    }
}
