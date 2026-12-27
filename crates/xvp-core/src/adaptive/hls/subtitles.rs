//! HLS subtitle and closed-caption renditions and WebVTT clock mapping.

use super::{Making, Resource, Result, attr};
use crate::captions::broadcast::Service;
use crate::map::Map;
use crate::time::{Time, Timescale};
use std::sync::Arc;

/// One subtitle rendition from an HLS master playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtitle {
    /// Media playlist, relative to the master.
    pub playlist: Resource,
    /// Human-readable NAME.
    pub label: String,
    /// LANGUAGE, if declared.
    pub language: String,
    /// The rendition contains dialogue or other text marked essential.
    pub forced: bool,
    /// Who wrote it.
    pub making: Making,
}

/// A named CLOSED-CAPTIONS service. Unlike a subtitle rendition it has no URI.
#[derive(Debug, PartialEq, Eq)]
pub struct ClosedCaption {
    /// INSTREAM-ID, scoped to this rendition group.
    pub service: Service,
    /// Human-readable NAME.
    pub label: String,
    /// LANGUAGE, if declared.
    pub language: String,
}

fn metadata(entry: &str) -> Option<(&str, String, String, bool)> {
    let flag = |name| match attr(entry, name) {
        Some("YES") => Some(true),
        Some("NO") | None => Some(false),
        _ => None,
    };
    let group = attr(entry, "GROUP-ID")?;
    let label = attr(entry, "NAME")?;
    let language = attr(entry, "LANGUAGE").unwrap_or_default();
    let default = flag("DEFAULT")?;
    let auto = flag("AUTOSELECT")?;
    if group.is_empty()
        || label.is_empty()
        || [group, label, language]
            .iter()
            .any(|v| v.chars().any(char::is_control))
        || (default && !auto && attr(entry, "AUTOSELECT").is_some())
    {
        return None;
    }
    Some((
        group,
        label.chars().take(128).collect(),
        language.chars().take(128).collect(),
        default,
    ))
}

fn rendition(entry: &str) -> Option<(&str, Subtitle, bool)> {
    let (group, label, language, default) = metadata(entry)?;
    let track = Subtitle {
        playlist: Resource::new(attr(entry, "URI")?, None).ok()?,
        label,
        language,
        forced: match attr(entry, "FORCED") {
            Some("YES") => true,
            Some("NO") | None => false,
            _ => return None,
        },
        making: Making::parse(entry),
    };
    Some((group, track, default))
}

pub(super) fn captions(entries: Vec<&str>) -> Map<&str, Arc<Vec<ClosedCaption>>> {
    let mut groups = Map::new();
    for entry in entries {
        let Some((group, label, language, default)) = metadata(entry) else {
            continue;
        };
        let Some(service) = attr(entry, "INSTREAM-ID").and_then(Service::parse) else {
            continue;
        };
        if attr(entry, "URI").is_some() || attr(entry, "FORCED").is_some() {
            continue;
        }
        let tracks = groups.or_insert_with(group, Vec::<ClosedCaption>::new);
        if tracks
            .iter()
            .any(|t| t.label == label || t.service == service)
        {
            continue;
        }
        let track = ClosedCaption {
            service,
            label,
            language,
        };
        if default {
            tracks.insert(0, track)
        } else {
            tracks.push(track)
        }
    }
    groups.map(Arc::new)
}

// An invalid optional rendition must not prevent the video from opening.
// Share each group across the whole ladder, even when declared after it.
pub(super) fn groups(entries: Vec<&str>) -> Map<&str, Arc<Vec<Subtitle>>> {
    let mut groups = Map::new();
    for (group, track, default) in entries.into_iter().filter_map(rendition) {
        let tracks = groups.or_insert_with(group, Vec::<Subtitle>::new);
        if tracks.iter().any(|t| t.label == track.label) {
            continue;
        }
        if default {
            tracks.insert(0, track);
        } else {
            tracks.push(track);
        }
    }
    groups.map(Arc::new)
}

/// The 33-bit clock of MPEG transport streams.
const MPEG: Timescale = Timescale::new(90_000).unwrap();
const WRAP: u64 = 1 << 33;

fn decimal(value: &str) -> Option<u64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

// WebVTT timestamps require two-digit minutes and seconds and three
// fractional digits. Hours, when present, have at least two digits.
fn local_time(value: &str) -> Option<Time> {
    let (whole, fraction) = value.split_once('.')?;
    let mut fields = whole.rsplit(':');
    let seconds = fields.next()?;
    let minutes = fields.next()?;
    let hours = fields.next().unwrap_or("00");
    if seconds.len() != 2
        || minutes.len() != 2
        || hours.len() < 2
        || fraction.len() != 3
        || fields.next().is_some()
    {
        return None;
    }
    let seconds = decimal(seconds)?;
    let minutes = decimal(minutes)?;
    if minutes >= 60 || seconds >= 60 {
        return None;
    }
    // More hours than fit leave no room for a segment beside them.
    let hours = decimal(hours).filter(|h| *h < 1_000_000)?;
    let time = Timescale::SECONDS.time(hours * 3600 + minutes * 60 + seconds);
    Some(time + Timescale::new(1000)?.time(decimal(fraction)?))
}

fn mapping(value: &str) -> Option<(Time, u64)> {
    let (mut local, mut pts) = (None, None);
    for field in value.split(',') {
        let (key, time) = field.trim_ascii().split_once(':')?;
        match key {
            "LOCAL" if local.is_none() => local = Some(local_time(time)?),
            "MPEGTS" if pts.is_none() => pts = Some(decimal(time).filter(|v| *v < WRAP)?),
            _ => return None,
        }
    }
    Some((local?, pts?))
}

/// Add this offset to cue times in a complete WebVTT segment. The caller
/// prepends the initialization section when provided by EXT-X-MAP.
/// media_offset leads from the clock of the media to the presentation.
pub fn webvtt_offset(document: &str, media_start: Time, media_offset: Time) -> Result<Time> {
    if document.len() > 2 * 1024 * 1024 {
        return Err("Invalid WebVTT segment size.");
    }
    let mut lines = document
        .strip_prefix('\u{feff}')
        .unwrap_or(document)
        .lines()
        .flat_map(|line| line.split('\r'));
    let header = lines.next().and_then(|line| line.strip_prefix("WEBVTT"));
    if !header.is_some_and(|s| (s.is_empty() || s.starts_with([' ', '\t'])) && !s.contains("-->")) {
        return Err("Invalid WebVTT header.");
    }
    let mut map = None;
    for line in lines
        .map(str::trim_ascii)
        .take_while(|line| !line.is_empty())
    {
        if let Some(value) = line.strip_prefix("X-TIMESTAMP-MAP") {
            if map.is_some() {
                return Err("Duplicate WebVTT timestamp map.");
            }
            map = Some(
                value
                    .strip_prefix('=')
                    .and_then(mapping)
                    .ok_or("Invalid WebVTT timestamp map.")?,
            );
        }
    }
    let (local, pts) = map.unwrap_or_default();
    // Choose the PES epoch nearest this segment before subtracting LOCAL.
    // LOCAL itself can lie outside the segment and may exceed a full wrap.
    let wrap = WRAP.cast_signed();
    let pts = pts.cast_signed();
    let nearest = MPEG.floor(media_start - media_offset) - pts;
    let epoch = (nearest + wrap / 2).div_euclid(wrap);
    Ok(media_offset + MPEG.time(pts + epoch * wrap) - local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adaptive::{
        MAX_VARIANTS,
        hls::{Manifest, parse_with_keys},
    };
    use crate::time::seconds;

    #[test]
    fn caption_services_belong_to_their_declared_variants() {
        let master = r#"#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=200,CLOSED-CAPTIONS="in"
hi
#EXT-X-STREAM-INF:BANDWIDTH=100,CLOSED-CAPTIONS="in"
lo
#EXT-X-STREAM-INF:BANDWIDTH=300,CLOSED-CAPTIONS=NONE
other
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="in",NAME="English",INSTREAM-ID="CC4"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="in",NAME="French",LANGUAGE="fr",INSTREAM-ID="SERVICE63",DEFAULT=YES
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="in",NAME="French",INSTREAM-ID="SERVICE2"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="in",NAME="Repeat",INSTREAM-ID="CC4"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="in",NAME="With URI",URI="cc",INSTREAM-ID="CC1"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="in",NAME="Forced",FORCED=NO,INSTREAM-ID="CC2"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="in",NAME="Range",INSTREAM-ID="SERVICE64"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="NONE",NAME="None",INSTREAM-ID="CC1""#;
        let Manifest::Master(variants, _) = parse_with_keys(master, false).unwrap() else {
            panic!()
        };
        let list = &variants[0].captions;
        assert!(Arc::ptr_eq(list, &variants[1].captions));
        assert!(variants[2].captions.is_empty());
        assert!(variants.iter().all(|v| v.subtitles.is_empty()));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].service, Service::Digital(63));
        assert_eq!(list[0].language, "fr");
        assert_eq!(list[1].service, Service::Analog(4));
    }

    #[test]
    fn groups_follow_variants_and_ignore_broken_optional_entries() {
        let master = r#"#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=200,SUBTITLES="cc",AUDIO="cc"
hi
#EXT-X-STREAM-INF:BANDWIDTH=100,SUBTITLES="cc"
lo
#EXT-X-STREAM-INF:BANDWIDTH=300,SUBTITLES="unlisted"
other
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="cc",NAME="Audio",URI="sound"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="cc",NAME="Signs, forced",URI="a,b",FORCED=YES
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="cc",NAME="Deutsch",LANGUAGE="de",DEFAULT=YES,AUTOSELECT=YES,URI="de"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="cc",NAME="Missing"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="cc",NAME="Empty",URI=""
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="cc",NAME="Invalid",URI="broken",FORCED=BAD
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="cc",NAME="Deutsch",URI="duplicate"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="another",NAME="English",URI="en""#;
        let Manifest::Master(variants, _) = parse_with_keys(master, false).unwrap() else {
            panic!()
        };
        let tracks = &variants[0].subtitles;
        assert!(Arc::ptr_eq(tracks, &variants[1].subtitles));
        assert!(variants[2].subtitles.is_empty());
        assert_eq!(
            variants[1].audio[0].playlist.as_ref().unwrap().path,
            "sound"
        );
        assert_eq!(tracks.len(), 2);
        assert_eq!((&*tracks[0].label, &*tracks[0].language), ("Deutsch", "de"));
        assert!(!tracks[0].forced);
        assert_eq!(tracks[1].label, "Signs, forced");
        assert_eq!(tracks[1].playlist.path, "a,b");
        assert!(tracks[1].forced);
    }

    #[test]
    fn limit_external_tracks_and_preserve_webvtt_ranges() {
        let mut text = String::from("#EXTM3U\n#EXT-X-STREAM-INF:SUBTITLES=\"s\"\nvideo\n");
        for i in 0..=MAX_VARIANTS {
            text.push_str(&format!(
                "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"{i}\",URI=\"{i}.m3u8\"\n"
            ));
        }
        let Manifest::Master(v, _) = parse_with_keys(&text, false).unwrap() else {
            panic!()
        };
        assert_eq!(v[0].subtitles.len(), MAX_VARIANTS);
        let playlist = r#"#EXTM3U
#EXT-X-MAP:URI="captions.vtt",BYTERANGE="64@0"
#EXTINF:5,
#EXT-X-BYTERANGE:80@64
captions.vtt
#EXTINF:5,
#EXT-X-BYTERANGE:90
captions.vtt
#EXT-X-ENDLIST"#;
        let Manifest::Media(window) = parse_with_keys(playlist, false).unwrap() else {
            panic!()
        };
        let second = &window.segments[1];
        assert_eq!(second.init.as_ref().unwrap().range, Some((0, 63)));
        assert_eq!(second.media.range, Some((144, 233)));
        assert_eq!(second.start, seconds(5.));
    }

    #[test]
    fn map_header_only_and_unwrap_the_nearest_pts_epoch() {
        let doc = "\u{feff}WEBVTT title\r\nX-TIMESTAMP-MAP=MPEGTS:900000, LOCAL:00:02.500\r\n\r\n";
        let offset = |doc: &str, start: f64, offset: f64| {
            webvtt_offset(doc, seconds(start), seconds(offset))
        };
        assert_eq!(offset(doc, 8., -2.), Ok(seconds(5.5)));
        let body = "WEBVTT\n\n00:01.000 --> 00:02.000\nX-TIMESTAMP-MAP=ignored cue text";
        assert_eq!(offset(body, 3., -1.25), Ok(seconds(-1.25)));
        let period = MPEG.time(WRAP);
        let next = webvtt_offset("WEBVTT\n\n", period + seconds(1.), Time::ZERO);
        assert_eq!(next, Ok(period));
        let prior = format!(
            "WEBVTT\rX-TIMESTAMP-MAP=LOCAL:00:00:00.500,MPEGTS:{}\r\r",
            WRAP - 90_000
        );
        assert_eq!(offset(&prior, 0., 0.), Ok(seconds(-1.5)));
        let long = "WEBVTT\nX-TIMESTAMP-MAP=LOCAL:27:00:00.000,MPEGTS:0\n\n";
        assert_eq!(offset(long, 0., 0.), Ok(seconds(-97_200.)));
    }

    #[test]
    fn malformed_maps_cannot_fall_back_to_zero() {
        for value in [
            "LOCAL:00:00.000",
            "MPEGTS:0",
            "LOCAL:00:00.000,MPEGTS:8589934592",
            "LOCAL:00:00.000,MPEGTS:+1",
            "LOCAL:00:60.000,MPEGTS:0",
            "LOCAL:60:00.000,MPEGTS:0",
            "LOCAL:0:00.000,MPEGTS:0",
            "LOCAL:00:00.0,MPEGTS:0",
            "LOCAL:00:00.000,MPEGTS:0,MPEGTS:1",
            "LOCAL:00:00.000,MPEGTS:0\nX-TIMESTAMP-MAP=MPEGTS:1,LOCAL:00:00.000",
        ] {
            let doc = format!("WEBVTT\nX-TIMESTAMP-MAP={value}\n\n");
            let offset = webvtt_offset(&doc, Time::ZERO, Time::ZERO);
            assert!(offset.is_err(), "{value}");
        }
        assert!(webvtt_offset("WEBVTTbad", Time::ZERO, Time::ZERO).is_err());
    }
}
