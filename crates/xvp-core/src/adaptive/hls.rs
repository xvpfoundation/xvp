//! HLS master and media playlists, including rolling live windows.

use super::shape::hls_channels;
use super::{MAX_MANIFEST_BYTES, MAX_SEGMENTS, MAX_VARIANTS, Resource, Result, Segment, Shape};
use crate::map::Map;
use crate::order::sort_by_key;
use crate::time::{Time, Timescale, nanoseconds};
use std::{sync::Arc, time::Duration};

mod directives;
mod subtitles;
mod write;
pub use directives::{
    DateRange, Extras, Preview, SessionData, SessionFile, SessionKey, Steering, Tiles, Variables,
    complete, date, substitute,
};
pub use subtitles::{ClosedCaption, Subtitle, webvtt_offset};
pub(crate) use write::master;

/// A rendition advertised by a master playlist.
#[derive(Debug)]
pub struct Variant {
    /// Media playlist.
    pub playlist: Resource,
    /// Peak bitrate in bits per second.
    pub bandwidth: u64,
    /// Codec list from the master.
    pub codecs: String,
    /// Explicit master playlist display and codec declarations, if usable.
    pub formats: Formats,
    /// Display resolution declared by the master playlist.
    pub resolution: String,
    /// The same with the frame rate, as numbers.
    pub shape: Shape,
    /// Audio choices, with the default first. Empty if the only sound is inside the video.
    pub audio: Arc<Vec<Audio>>,
    /// External subtitle choices for this variant, with the default first.
    pub subtitles: Arc<Vec<Subtitle>>,
    /// Broadcast services carried in this variant's compressed video.
    pub captions: Arc<Vec<ClosedCaption>>,
    /// Delivery pathway. Variants that differ only here carry the same media.
    pub pathway: String,
}

/// Bounded, syntactic HLS hints. No claim about sample format or decoder support.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Formats {
    /// SDR, PQ or HLG, or absent when the value is omitted or unknown.
    pub video_range: Option<&'static str>,
    /// Normalized CODECS, including associated audio and text.
    pub base: String,
    /// SUPPLEMENTAL-CODECS including compatibility brands, never required for base playback.
    pub supplemental: String,
}

fn codec_list(value: &str, supplemental: bool) -> String {
    if value.len() > 2048 {
        return String::new();
    }
    let mut list = String::new();
    for (index, item) in value.split(',').map(str::trim).enumerate() {
        let mut fields = item.split('/');
        let codec = fields.next().unwrap_or_default();
        if index >= 16
            || codec.is_empty()
            || codec.len() > 128
            || !codec.as_bytes()[0].is_ascii_alphanumeric()
            || !codec
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
            || fields.any(|brand| {
                !supplemental
                    || brand.len() != 4
                    || !brand.bytes().all(|c| c.is_ascii_alphanumeric())
            })
        {
            return String::new();
        }
        if index > 0 {
            list.push(',');
        }
        list.push_str(item);
    }
    list
}

impl Formats {
    fn parse(attrs: &str, codecs: &str) -> Self {
        let base = codec_list(codecs, false);
        let supplemental = if base.is_empty() {
            String::new()
        } else {
            codec_list(attr(attrs, "SUPPLEMENTAL-CODECS").unwrap_or_default(), true)
        };
        let video_range = match attr(attrs, "VIDEO-RANGE") {
            Some("PQ") => Some("PQ"),
            Some("HLG") => Some("HLG"),
            Some("SDR") => Some("SDR"),
            _ => None,
        };
        Self {
            base,
            supplemental,
            video_range,
        }
    }
}

/// One named HLS audio rendition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audio {
    /// Media playlist. None for the sound inside the video.
    pub playlist: Option<Resource>,
    /// LANGUAGE is independent of the human-readable NAME.
    pub language: String,
    /// The audio playlist advertises description of the picture.
    pub description: bool,
    /// Channels, if the master says.
    pub channels: Option<u32>,
    /// Name or language from the master.
    pub label: String,
    /// Who made it.
    pub making: Making,
}

/// How a rendition came to be, as far as its CHARACTERISTICS say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Making {
    /// A machine wrote or spoke it.
    pub generated: bool,
    /// It takes the place of the original for those who prefer its language.
    pub translated: bool,
}

/// What a rendition says about itself, one name after the other.
fn characteristics(entry: &str) -> impl Iterator<Item = &str> {
    let list = attr(entry, "CHARACTERISTICS").unwrap_or_default();
    list.split(',').map(str::trim)
}

impl Making {
    fn parse(entry: &str) -> Self {
        let mut making = Self::default();
        for name in characteristics(entry) {
            match name {
                "public.machine-generated" => making.generated = true,
                // Dubbed and spoken over are two ways to translate.
                "public.translation"
                | "public.translation.dubbed"
                | "public.translation.voice-over" => making.translated = true,
                _ => {}
            }
        }
        making
    }
}

/// Full-segment AES-128. The media sequence supplies an omitted IV.
#[derive(Debug, PartialEq, Eq)]
pub struct Encryption {
    /// Raw key resource.
    pub key: Resource,
    /// Explicit big-endian initialization vector.
    pub iv: Option<u128>,
}

/// An HLS response is either a list of renditions or an ordered timeline.
#[derive(Debug)]
pub enum Manifest {
    /// Variants in ascending bandwidth order.
    Master(Vec<Variant>, Extras),
    /// A finite or rolling timeline.
    Media(Window),
}

/// A partial segment may depend on the preceding part for decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    /// Index within the parent media sequence, starting at zero.
    pub index: u16,
    /// True for a random access point.
    pub independent: bool,
}

/// One full segment omitted from the presentation timeline. Retain the
/// boundary and extent, never a requestable resource for a missing object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// Number of playable entries preceding the gap in this snapshot.
    pub after: usize,
    /// Omitted interval.
    pub duration: Time,
    /// Discontinuity sequence of the missing segment.
    pub epoch: u64,
}

/// One complete media playlist snapshot.
#[derive(Debug)]
pub struct Window {
    /// Ordered, nonempty intervals.
    pub segments: Vec<Segment>,
    /// Unavailable full segments were omitted from the presentation timeline.
    pub has_gaps: bool,
    /// Missing intervals in playlist order, including leading and trailing gaps.
    pub gaps: Vec<Gap>,
    /// The longest time between two pieces of news, or none at the end of the stream.
    pub refresh: Option<Duration>,
    /// Desired live latency when partial segments are available.
    pub hold_back: Option<Time>,
    /// Distance from the live edge that the server asks for.
    pub distance: Option<Time>,
    /// Next media sequence and part for a blocking reload, when advertised.
    pub blocking: Option<(u64, u16)>,
    /// Last published sequence and part in other renditions of a live stream.
    pub reports: Vec<(Resource, u64, u16)>,
    /// Preferred start, from the end when negative.
    pub start: Option<Time>,
    /// Media sequence numbers with their wall-clock time since 1970.
    pub dates: Vec<(u64, Time)>,
    /// Date ranges in playlist order.
    pub ranges: Vec<DateRange>,
    /// The layout of an image playlist.
    pub tiles: Option<Tiles>,
    /// The server can leave out segments older than this.
    pub skip_until: Option<Duration>,
}

const MAX_RANGES: usize = 1024;
/// How many values a service can tell of a stream, each in a few languages.
const MAX_DATA: usize = 256;

// Commas inside quoted codec lists and URIs are data, never delimiters.
fn attr<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    fields(text).find_map(|(name, value)| (name == key).then_some(value))
}

/// Read an attribute list up to the first mistake.
fn fields(mut text: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || {
        let (name, rest) = text.split_once('=')?;
        let (value, next) = if let Some(quoted) = rest.strip_prefix('"') {
            quoted.split_once('"')?
        } else {
            rest.split_once(',').unwrap_or((rest, ""))
        };
        text = next.trim_start_matches(',');
        Some((name.trim(), value.trim()))
    })
}

/// A duration in nanoseconds, up to one day. Segments add these up, and only
/// the sum becomes a [`Time`], so a long playlist does not drift.
fn positive(text: &str) -> Result<i64> {
    nanoseconds(text)
        .filter(|n| (1..=86_400_000_000_000).contains(n))
        .ok_or("Invalid HLS duration.")
}

/// A place on the timeline, from the nanoseconds before it.
fn time(nanoseconds: i64) -> Time {
    Timescale::NANOSECONDS.time(nanoseconds)
}

/// Shortest place a segment can take on the timeline, a millisecond.
const SHORTEST: i64 = 1_000_000;

// Packagers that round durations write `#EXTINF:0,` for a short last segment.
// It still holds media, so give it a place on the timeline.
fn extent(text: &str) -> Result<i64> {
    match nanoseconds(text.trim()) {
        Some(0..SHORTEST) => Ok(SHORTEST),
        _ => positive(text.trim()),
    }
}

// Parts and segments share a sorted timeline. A positive duration can still be
// shorter than one unit of it.
fn advance(start: i64, duration: i64) -> Result<i64> {
    start
        .checked_add(duration)
        .filter(|&end| time(end) > time(start))
        .ok_or("Nonadvancing HLS timestamp.")
}

fn integer(text: &str) -> Result<u64> {
    text.parse().map_err(|_| "Invalid HLS sequence or range.")
}

fn slice(text: &str, prior: Option<u64>) -> Result<(u64, u64)> {
    let (length, start) = match text.split_once('@') {
        Some((length, at)) => (length, integer(at)?),
        None => (text, prior.ok_or("Missing HLS byte offset.")?),
    };
    let length = integer(length)?.checked_sub(1).ok_or("Empty HLS range.")?;
    Ok((
        start,
        start.checked_add(length).ok_or("HLS range overflow.")?,
    ))
}

/// Why a playlist is refused whose media only a key system opens.
pub(crate) const PROTECTED: &str = "Unsupported HLS encryption. Use clear media or AES-128.";

fn encryption(text: &str) -> Result<Option<Arc<Encryption>>> {
    match attr(text, "METHOD") {
        Some("NONE") => return Ok(None),
        Some("AES-128") if attr(text, "KEYFORMAT").is_none_or(|v| v == "identity") => {}
        Some(_) => return Err(PROTECTED),
        None => return Err("Missing HLS encryption method."),
    }
    let key = Resource::new(attr(text, "URI").ok_or("Missing HLS key.")?, None)?;
    let iv = attr(text, "IV")
        .map(|v| {
            let digits = v
                .strip_prefix("0x")
                .or_else(|| v.strip_prefix("0X"))
                .unwrap_or(v);
            u128::from_str_radix(digits, 16).map_err(|_| "Invalid HLS IV.")
        })
        .transpose()?;
    Ok(Some(Arc::new(Encryption { key, iv })))
}

/// Whether a codec carries sound and no picture.
pub fn sound_only(codec: &str) -> bool {
    let name = codec.trim().split('.').next().unwrap_or_default();
    [
        "mp4a", "ac-3", "ec-3", "ac-4", "opus", "Opus", "fLaC", "flac", "alac", "dtsc", "dtse",
        "mp3",
    ]
    .contains(&name)
}

/// One audio group serves the whole ladder, because changing it would change
/// the sound with the picture. Take the one most variants name, and the later
/// one of equals, which belongs to the higher qualities.
pub fn sound_group<'a>(variants: impl Iterator<Item = &'a Variant>) -> Arc<Vec<Audio>> {
    let mut groups: Vec<(&Arc<Vec<Audio>>, usize)> = Vec::new();
    for variant in variants {
        match groups
            .iter_mut()
            .find(|(group, _)| *group == &variant.audio)
        {
            Some((_, count)) => *count += 1,
            None => groups.push((&variant.audio, 1)),
        }
    }
    let best = groups.into_iter().max_by_key(|(_, count)| *count);
    best.map(|(group, _)| Arc::clone(group)).unwrap_or_default()
}

/// Accept encrypted fMP4 samples only with an attached host key system.
/// License acquisition is an application decision. Never follow a key
/// delivery URI for sample encryption.
pub fn parse_with_keys(input: &str, has_keys: bool) -> Result<Manifest> {
    if input.len() > MAX_MANIFEST_BYTES {
        return Err("HLS playlist too large.");
    }
    let mut lines = input
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim_ascii)
        .filter(|s| !s.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err("Invalid HLS header.");
    }
    let mut variants = Vec::new();
    let mut audio = Vec::new();
    let mut subtitle_entries = Vec::new();
    let mut caption_entries = Vec::new();
    let mut pending = None;
    // Two lines per regular segment. Reserve from the byte count for long
    // manifests to avoid rescanning them and growing the vector repeatedly.
    let mut segments: Vec<Segment> = Vec::with_capacity((input.len() / 24).min(MAX_SEGMENTS));
    let mut part_target = None;
    let mut hold_back = None;
    let mut distance = None;
    // Parts that cannot play, so only whole segments count.
    let mut whole = false;
    let mut can_block = false;
    let mut reports = Vec::new();
    let mut part_index = 0_u16;
    let mut number = 0_u64;
    let mut epoch = 0_u64;
    let mut target = 0;
    let mut end = false;
    let mut duration = None;
    let mut range = None;
    let mut previous_range: Option<(&str, u64)> = None;
    let mut gap = false;
    let mut gaps = Vec::new();
    let mut delta = false;
    let mut init = None;
    let mut init_key = None;
    let mut key = None;
    let mut protected = false;
    let mut start = 0;
    // Where the segment that the current parts belong to begins.
    let mut parent = 0;
    // Whether they lack something, so that only the whole segment can play.
    let mut partial = false;
    let mut extras = Extras::default();
    let mut dates = Vec::new();
    let mut date_pending = None;
    let mut ranges = Vec::new();
    let mut tiles = None;
    let mut skip_until = None;
    for line in lines {
        // Most lines in a VOD playlist are EXTINF records and URIs.
        // Leave the URI opaque, including any colons in its scheme or path.
        if let Some(value) = line.strip_prefix("#EXTINF:") {
            duration = Some(extent(value.split_once(',').map_or(value, |(n, _)| n))?);
            continue;
        }
        let (tag, value) = if line.starts_with('#') {
            line.split_once(':').unwrap_or((line, ""))
        } else {
            ("", "")
        };
        match tag {
            "#EXT-X-STREAM-INF" => pending = Some(value),
            "#EXT-X-MEDIA" => match attr(value, "TYPE") {
                Some("AUDIO") if audio.len() < MAX_VARIANTS => audio.push(value),
                Some("SUBTITLES") if subtitle_entries.len() < MAX_VARIANTS => {
                    subtitle_entries.push(value)
                }
                Some("CLOSED-CAPTIONS") if caption_entries.len() < MAX_VARIANTS => {
                    caption_entries.push(value)
                }
                _ => {}
            },
            "#EXT-X-MEDIA-SEQUENCE" => {
                if !segments.is_empty() || !gaps.is_empty() || delta {
                    return Err("Late HLS media sequence.");
                }
                number = integer(value)?;
            }
            "#EXT-X-DISCONTINUITY-SEQUENCE" => epoch = integer(value)?,
            "#EXT-X-DISCONTINUITY" => {
                epoch = epoch.checked_add(1).ok_or("Invalid discontinuity.")?
            }
            "#EXT-X-PART-INF" => {
                part_target = Some(positive(
                    attr(value, "PART-TARGET").ok_or("Missing HLS part target.")?,
                )?)
            }
            "#EXT-X-RENDITION-REPORT" if reports.len() < MAX_VARIANTS => reports.push(value),
            "#EXT-X-SERVER-CONTROL" => {
                can_block = attr(value, "CAN-BLOCK-RELOAD") == Some("YES");
                hold_back = attr(value, "PART-HOLD-BACK").map(positive).transpose()?;
                distance = attr(value, "HOLD-BACK").and_then(|v| positive(v).ok());
                skip_until = attr(value, "CAN-SKIP-UNTIL")
                    .and_then(|v| positive(v).ok())
                    .map(|n| Duration::from_nanos(n.cast_unsigned()));
            }
            "#EXT-X-SKIP" => {
                if !segments.is_empty() || !gaps.is_empty() || delta {
                    return Err("Late or repeated HLS delta.");
                }
                delta = true;
                let skipped =
                    integer(attr(value, "SKIPPED-SEGMENTS").ok_or("Invalid HLS delta.")?)?;
                number = number.checked_add(skipped).ok_or("Invalid HLS sequence.")?;
            }
            // Parts are a shortcut to segments that also arrive whole. Without
            // one that can play, follow the stream at the usual distance.
            "#EXT-X-PART"
                if whole
                    || (init.is_none() || key.is_some())
                        && segments.iter().all(|s| s.part.is_none()) =>
            {
                whole = true;
            }
            "#EXT-X-PART" => {
                if part_index == 0 {
                    parent = start;
                }
                partial |= init.is_none() || key.is_some() || attr(value, "GAP") == Some("YES");
                if partial {
                    part_index += 1;
                    continue;
                }
                if segments.len() + gaps.len() >= MAX_SEGMENTS {
                    return Err("Too many HLS parts.");
                }
                let path = attr(value, "URI").ok_or("Missing HLS part URL.")?;
                let duration =
                    positive(attr(value, "DURATION").ok_or("Missing HLS part duration.")?)?;
                let next = advance(start, duration)?;
                let prior = segments
                    .last()
                    .filter(|s| s.media.path == path)
                    .and_then(|s| s.media.range)
                    .map(|(_, b)| b + 1);
                let bytes = attr(value, "BYTERANGE")
                    .map(|r| slice(r, prior))
                    .transpose()?;
                let independent = attr(value, "INDEPENDENT") == Some("YES");
                dates.extend(date_pending.take().map(|date| (number, date)));
                segments.push(Segment {
                    media: Resource::new(path, bytes)?,
                    number,
                    epoch,
                    start: time(start),
                    duration: time(next) - time(start),
                    init: init.clone(),
                    encryption: None,
                    init_encryption: init_key.clone(),
                    part: Some(Part {
                        index: part_index,
                        independent,
                    }),
                });
                part_index += 1;
                start = next;
            }
            "#EXT-X-TARGETDURATION" => target = positive(value)?,
            // These describe the presentation. Playback works without them.
            "#EXT-X-START" => {
                extras.start = attr(value, "TIME-OFFSET").and_then(nanoseconds).map(time);
            }
            "#EXT-X-PROGRAM-DATE-TIME" => date_pending = date(value),
            "#EXT-X-DATERANGE" if ranges.len() < MAX_RANGES => {
                ranges.extend(DateRange::parse(value));
            }
            "#EXT-X-CONTENT-STEERING" => extras.steering = Steering::parse(value),
            "#EXT-X-SESSION-DATA" if extras.data.len() < MAX_DATA => {
                let data = SessionData::parse(value);
                let new = data.filter(|new| extras.data.iter().all(|known| !known.is_same(new)));
                extras.data.extend(new);
            }
            "#EXT-X-SESSION-KEY" if extras.keys.len() < MAX_VARIANTS => {
                let key = SessionKey::parse(value, has_keys);
                extras
                    .keys
                    .extend(key.filter(|key| !extras.keys.contains(key)));
            }
            "#EXT-X-I-FRAME-STREAM-INF" | "#EXT-X-IMAGE-STREAM-INF"
                if extras.previews.len() < MAX_VARIANTS =>
            {
                let images = tag == "#EXT-X-IMAGE-STREAM-INF";
                extras.previews.extend(Preview::parse(value, images));
            }
            "#EXT-X-TILES" if tiles.is_none() => tiles = Tiles::parse(value),
            "#EXT-X-ENDLIST" => end = true,
            "#EXT-X-BYTERANGE" => range = Some(value),
            "#EXT-X-KEY" => {
                protected = matches!(attr(value, "METHOD"), Some("SAMPLE-AES" | "SAMPLE-AES-CTR"));
                if protected && has_keys {
                    key = None;
                } else {
                    key = encryption(value)?;
                }
            }
            "#EXT-X-MAP" => {
                let path = attr(value, "URI").ok_or("Missing HLS initialization URL.")?;
                let bytes = attr(value, "BYTERANGE")
                    .map(|r| slice(r, Some(0)))
                    .transpose()?;
                init = Some(Arc::new(Resource::new(path, bytes)?));
                init_key.clone_from(&key);
            }
            "#EXT-X-GAP" => gap = true,
            _ if line.starts_with('#') => {}
            _ => {
                if let Some(attrs) = pending.take() {
                    // A longer ladder still plays from the renditions listed first.
                    if variants.len() >= MAX_VARIANTS {
                        continue;
                    }
                    // Selection treats an undeclared rate as the lowest rendition.
                    let bandwidth = attr(attrs, "BANDWIDTH")
                        .or_else(|| attr(attrs, "AVERAGE-BANDWIDTH"))
                        .map_or(Ok(0), integer)?;
                    let codecs = attr(attrs, "CODECS").unwrap_or_default();
                    variants.push((
                        attrs,
                        Variant {
                            playlist: Resource::new(line, None)?,
                            bandwidth,
                            codecs: codecs.into(),
                            formats: Formats::parse(attrs, codecs),
                            resolution: attr(attrs, "RESOLUTION")
                                .unwrap_or("")
                                .chars()
                                .take(128)
                                .collect(),
                            shape: Shape::hls(
                                attr(attrs, "RESOLUTION").unwrap_or(""),
                                attr(attrs, "FRAME-RATE"),
                            ),
                            audio: Arc::default(),
                            subtitles: Arc::default(),
                            captions: Arc::default(),
                            pathway: attr(attrs, "PATHWAY-ID").unwrap_or(".").into(),
                        },
                    ));
                    continue;
                }
                if segments.len() + gaps.len() >= MAX_SEGMENTS {
                    return Err("Too many HLS segments.");
                }
                if protected && init.is_none() {
                    return Err("Sample encryption requires fragmented MP4.");
                }
                let duration = duration.take().ok_or("Missing segment duration.")?;
                // Keep published parts when the parent appears. Previously
                // appended parts must never be fetched again as a whole segment.
                if part_index > 0 {
                    previous_range = None;
                    let boundary = advance(parent, duration)?;
                    let last = segments.last().map_or(Time::ZERO, |s: &Segment| s.start);
                    let adds_up = start.abs_diff(boundary) <= 50_000_000 && time(boundary) > last;
                    let complete = adds_up && !partial && !gap;
                    (part_index, partial) = (0, false);
                    if complete {
                        start = boundary;
                        number = number.checked_add(1).ok_or("Invalid HLS sequence.")?;
                        range = None;
                        continue;
                    }
                    let whole = |s: &Segment| s.part.is_none() || s.number != number;
                    segments.truncate(segments.iter().rposition(whole).map_or(0, |at| at + 1));
                    start = parent;
                }
                dates.extend(date_pending.take().map(|date| (number, date)));
                let bytes = range
                    .take()
                    .map(|r| {
                        let prior = previous_range
                            .filter(|(path, _)| *path == line)
                            .map(|(_, start)| start);
                        slice(r, prior)
                    })
                    .transpose()?;
                let media = Resource::new(line, bytes)?;
                previous_range = bytes.map(|(_, end)| (line, end + 1));
                // A missing object still occupies a sequence number (also the
                // default key IV) and may set the next implicit byte offset.
                if gap {
                    gaps.push(Gap {
                        after: segments.len(),
                        duration: time(duration),
                        epoch,
                    });
                    gap = false;
                    number = number.checked_add(1).ok_or("Invalid HLS sequence.")?;
                    continue;
                }
                let next = advance(start, duration)?;
                segments.push(Segment {
                    media,
                    init: init.clone(),
                    number,
                    epoch,
                    start: time(start),
                    duration: time(next) - time(start),
                    encryption: key.clone(),
                    init_encryption: init_key.clone(),
                    part: None,
                });
                start = next;
                number = number.checked_add(1).ok_or("Invalid HLS sequence.")?;
            }
        }
    }
    if pending.is_some() || duration.is_some() || range.is_some() || gap {
        return Err("Truncated HLS playlist.");
    }
    if !variants.is_empty() {
        if !segments.is_empty() {
            return Err("Mixed HLS playlist types.");
        }
        let mut result = Vec::new();
        let mut groups = Map::new();
        let subtitles = subtitles::groups(subtitle_entries);
        let captions = subtitles::captions(caption_entries);
        for (attrs, mut variant) in variants {
            if let Some(choices) = attr(attrs, "CLOSED-CAPTIONS")
                .filter(|id| *id != "NONE")
                .and_then(|id| captions.get(id))
            {
                variant.captions = Arc::clone(choices);
            }
            if let Some(choices) = attr(attrs, "SUBTITLES").and_then(|id| subtitles.get(id)) {
                variant.subtitles = Arc::clone(choices);
            }
            if let Some(group) = attr(attrs, "AUDIO") {
                // Multiple video resolutions usually share one language list.
                if !groups.contains_key(group) {
                    let mut choices = Vec::new();
                    for entry in audio.iter().filter(|a| attr(a, "GROUP-ID") == Some(group)) {
                        let label = attr(entry, "NAME")
                            .or_else(|| attr(entry, "LANGUAGE"))
                            .unwrap_or("")
                            .chars()
                            .take(128)
                            .collect();
                        let playlist = attr(entry, "URI").map(|path| Resource::new(path, None));
                        let option = Audio {
                            description: characteristics(entry)
                                .any(|item| item == "public.accessibility.describes-video"),
                            making: Making::parse(entry),
                            channels: attr(entry, "CHANNELS").and_then(hls_channels),
                            playlist: playlist.transpose()?,
                            language: attr(entry, "LANGUAGE")
                                .unwrap_or_default()
                                .chars()
                                .take(128)
                                .collect(),
                            label,
                        };
                        if attr(entry, "DEFAULT") == Some("YES") {
                            choices.insert(0, option);
                        } else {
                            choices.push(option);
                        }
                    }
                    if choices.iter().all(|option| option.playlist.is_none()) {
                        choices.clear();
                    }
                    groups.insert(group, Arc::new(choices));
                }
                variant.audio = groups.get(group).cloned().unwrap_or_default();
            }
            result.push(variant);
        }
        sort_by_key(&mut result, |v| v.bandwidth);
        return Ok(Manifest::Master(result, extras));
    }
    if segments.is_empty() || (!end && target == 0) {
        return Err("Empty or invalid HLS media playlist.");
    }
    let part_target = part_target.filter(|_| !whole);
    // Omitted attributes describe the same last part as this playlist.
    let report = |value: &str| {
        let last = segments.last()?;
        let path = Resource::new(attr(value, "URI")?, None).ok()?;
        let number = match attr(value, "LAST-MSN") {
            Some(n) => integer(n).ok()?,
            None => last.number,
        };
        let part = match attr(value, "LAST-PART") {
            Some(n) => u16::try_from(integer(n).ok()?).ok()?,
            None => last.part?.index,
        };
        Some((path, number, part))
    };
    let reports = reports.into_iter().filter_map(report).collect();
    Ok(Manifest::Media(Window {
        reports,
        segments,
        has_gaps: !gaps.is_empty(),
        gaps,
        refresh: (!end).then(|| {
            let news = part_target.unwrap_or(target);
            Duration::from_nanos(news.clamp(100_000_000, 30_000_000_000).cast_unsigned())
        }),
        hold_back: part_target.map(|part| time(hold_back.unwrap_or(part * 3).max(part * 2))),
        distance: distance.map(time),
        blocking: (can_block && part_target.is_some() && !end).then_some((number, part_index)),
        start: extras.start,
        dates,
        ranges,
        tiles,
        skip_until,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::seconds;

    fn parse(input: &str) -> Result<Manifest> {
        parse_with_keys(input, false)
    }

    #[test]
    fn preserve_absolute_urls_and_titles_with_colons() {
        let input = concat!(
            "#EXTM3U\r\n",
            "#EXTINF:2,Title: Part 1\r\n",
            "https://example.test/a:b.ts?q=1\r\n",
            "#EXT-X-ENDLIST",
        );
        let Manifest::Media(window) = parse(input).unwrap() else {
            panic!("Unexpected playlist type")
        };
        assert_eq!(
            window.segments[0].media.path,
            "https://example.test/a:b.ts?q=1"
        );
    }

    #[test]
    fn parts_do_not_duplicate_their_parent() {
        let input = r#"#EXTM3U
#EXT-X-TARGETDURATION:1
#EXT-X-PART-INF:PART-TARGET=0.5
#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=1.5
#EXT-X-MAP:URI="init.mp4"
#EXT-X-MEDIA-SEQUENCE:8
#EXT-X-SKIP:SKIPPED-SEGMENTS=2
#EXT-X-PART:DURATION=0.5,URI="p",BYTERANGE="100@0",INDEPENDENT=YES
#EXT-X-PART:DURATION=0.5,URI="p",BYTERANGE="100"
#EXTINF:1,
whole
#EXT-X-PART:DURATION=0.5,URI="next",INDEPENDENT=YES
#EXT-X-PRELOAD-HINT:TYPE=PART,URI="future""#;
        let Manifest::Media(window) = parse(input).unwrap() else {
            panic!()
        };
        assert_eq!(window.blocking, Some((11, 1)));
        assert_eq!(window.hold_back, Some(seconds(1.5)));
        assert_eq!(window.segments.len(), 3);
        assert_eq!(window.segments[1].media.range, Some((100, 199)));
        let last = window.segments.last().unwrap();
        assert_eq!(last.start + last.duration, seconds(1.5));
        assert!(parse(&input.replace("DURATION=0.5", "DURATION=NaN")).is_err());
    }

    #[test]
    fn parts_that_lack_something_leave_their_whole_segment() {
        let input = r#"#EXTM3U
#EXT-X-TARGETDURATION:2
#EXT-X-PART-INF:PART-TARGET=1
#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=3
#EXT-X-MAP:URI="init.mp4"
#EXT-X-MEDIA-SEQUENCE:5
#EXT-X-PART:DURATION=1,URI="5.0",INDEPENDENT=YES
#EXT-X-PART:DURATION=1,URI="5.1"
#EXTINF:2,
5
#EXT-X-PART:DURATION=1,URI="6.0",INDEPENDENT=YES
#EXT-X-PART:DURATION=1,URI="6.1"
#EXTINF:2,
6
#EXT-X-PART:DURATION=1,URI="7.0",INDEPENDENT=YES
#EXT-X-PART:DURATION=1,URI="7.1"
#EXTINF:2,
7
#EXT-X-PART:DURATION=1,URI="8.0",INDEPENDENT=YES"#;
        let read = |from: &str, to: &str| {
            let changed = input.replace(from, to);
            assert_ne!(changed, input);
            let Manifest::Media(window) = parse(&changed).unwrap() else {
                panic!()
            };
            window
        };
        let all = ["5.0", "5.1", "6.0", "6.1", "7.0", "7.1", "8.0"];
        let whole = ["5.0", "5.1", "6", "7.0", "7.1", "8.0"];
        for (from, to, expected) in [
            // A little off is what rounding does.
            ("1,URI=\"6.1\"", "0.96,URI=\"6.1\"", &all[..]),
            ("1,URI=\"6.1\"", "0.9,URI=\"6.1\"", &whole),
            ("URI=\"6.0\"", "GAP=YES,URI=\"6.0\"", &whole),
            ("URI=\"6.1\"", "GAP=YES,URI=\"6.1\"", &whole),
            ("URI=\"8.0\"", "GAP=YES,URI=\"8.0\"", &all[..6]),
        ] {
            let window = read(from, to);
            let paths: Vec<_> = window.segments.iter().map(|s| &*s.media.path).collect();
            assert_eq!(paths, expected, "{to}");
            let starts = window.segments.iter().map(|s| (s.number, s.start));
            for (number, start) in starts.filter(|(number, _)| *number != 6) {
                let first = seconds((number - 5) as f64 * 2.);
                assert!(
                    start == first || start == first + seconds(1.),
                    "{to} {start:?}"
                );
            }
            // The part that is missing counts too.
            assert_eq!(window.blocking, Some((8, 1)), "{to}");
        }
        // A whole segment that is missing takes its parts with it.
        let window = read("#EXTINF:2,\n6", "#EXT-X-GAP\n#EXTINF:2,\n6");
        let paths: Vec<_> = window.segments.iter().map(|s| &*s.media.path).collect();
        assert_eq!(paths, ["5.0", "5.1", "7.0", "7.1", "8.0"]);
        assert_eq!((window.gaps.len(), window.gaps[0].after), (1, 2));
    }

    #[test]
    fn parts_that_cannot_play_leave_the_whole_segments() {
        let input = r#"#EXTM3U
#EXT-X-TARGETDURATION:4
#EXT-X-PART-INF:PART-TARGET=1
#EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=3,HOLD-BACK=16
#EXT-X-MEDIA-SEQUENCE:5
#EXTINF:4,
five.ts
#EXT-X-PART:DURATION=2,URI="six.a.ts",INDEPENDENT=YES
#EXT-X-PART:DURATION=2,URI="six.b.ts"
#EXTINF:4,
six.ts
#EXT-X-PART:DURATION=2,URI="seven.a.ts",INDEPENDENT=YES
#EXT-X-PRELOAD-HINT:TYPE=PART,URI="seven.b.ts""#;
        let encrypted = input.replace(
            "#EXTINF:4,\nfive",
            "#EXT-X-MAP:URI=\"i\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:4,\nfive",
        );
        assert_ne!(encrypted, input);
        for playlist in [input, &encrypted] {
            let Manifest::Media(window) = parse(playlist).unwrap() else {
                panic!()
            };
            let paths: Vec<_> = window.segments.iter().map(|s| &*s.media.path).collect();
            assert_eq!(paths, ["five.ts", "six.ts"]);
            assert_eq!(window.segments[1].number, 6);
            assert_eq!((window.blocking, window.hold_back), (None, None));
            assert_eq!(window.refresh, Some(Duration::from_secs(4)));
            assert_eq!(window.distance, Some(seconds(16.)));
        }
    }

    #[test]
    fn supplemental_formats_remain_hints_separate_from_required_codecs() {
        let input = r#"#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=400,VIDEO-RANGE=HLG,CODECS="hvc1.2.4.L153.b0",SUPPLEMENTAL-CODECS="dvh1.08.07/db4h"
hlg.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=200,CODECS="hvc1.2.4.L150, mp4a.40.2",SUPPLEMENTAL-CODECS="dvh1.08.06/db1p, hvc1.2.4.L150/cdm4",VIDEO-RANGE=PQ
pq.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=500,CODECS="avc1.42",SUPPLEMENTAL-CODECS="https://invalid/path",VIDEO-RANGE=UNKNOWN
other.m3u8
"#;
        let Manifest::Master(v, _) = parse(input).unwrap() else {
            panic!()
        };
        assert_eq!(v[0].formats.base, "hvc1.2.4.L150,mp4a.40.2");
        assert_eq!(
            v[0].formats.supplemental,
            "dvh1.08.06/db1p,hvc1.2.4.L150/cdm4"
        );
        assert_eq!(v[0].formats.video_range, Some("PQ"));
        assert_eq!(v[1].formats.video_range, Some("HLG"));
        assert_eq!(v[1].codecs, "hvc1.2.4.L153.b0");
        assert_eq!(v[2].formats.video_range, None);
        assert!(v[2].formats.supplemental.is_empty());
        for list in [
            "av01/12",
            "av01/",
            "a,,b",
            "av01/cdm4?secret",
            &"a".repeat(129),
            &"a,".repeat(1025),
            &vec!["av01"; 17].join(","),
        ] {
            assert!(codec_list(list, true).is_empty());
        }
        assert!(
            Formats::parse(r#"SUPPLEMENTAL-CODECS="dvh1.08.07/db4h""#, "")
                .supplemental
                .is_empty()
        );
    }

    #[test]
    fn parse_variant_with_separate_audio_and_quoted_commas() {
        let input = r#"#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=220,CODECS="avc1.42,mp4a.40.2",AUDIO="a"
video.m3u8
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",LANGUAGE="nl",NAME="Dutch",URI="a,b.m3u8""#;
        let Manifest::Master(v, _) = parse(input).unwrap() else {
            panic!("Unexpected playlist type")
        };
        assert_eq!(v[0].audio[0].language, "nl");
        assert_eq!(v[0].audio[0].label, "Dutch");
        let playlist = v[0].audio[0].playlist.as_ref().unwrap();
        assert_eq!(playlist.path, "a,b.m3u8");
        assert_eq!(v[0].codecs, "avc1.42,mp4a.40.2");
    }

    #[test]
    fn gaps_preserve_sequence_ranges_and_discontinuity_numbers() {
        let text = "#EXTM3U
#EXT-X-MEDIA-SEQUENCE:45
#EXTINF:2,
#EXT-X-BYTERANGE:100@0
file.ts
#EXTINF:2,
#EXT-X-GAP
#EXT-X-BYTERANGE:100
file.ts
#EXT-X-DISCONTINUITY
#EXT-X-GAP
#EXTINF:2,
#EXT-X-BYTERANGE:100
file.ts
#EXTINF:2,
#EXT-X-BYTERANGE:100
file.ts
#EXT-X-ENDLIST";
        let Manifest::Media(window) = parse(text).unwrap() else {
            panic!()
        };
        assert!(window.has_gaps);
        assert_eq!(
            window.gaps,
            [0, 1].map(|epoch| Gap {
                after: 1,
                duration: seconds(2.),
                epoch
            })
        );
        assert_eq!(window.segments.len(), 2);
        let last = &window.segments[1];
        assert_eq!((last.number, last.epoch, last.start), (48, 1, seconds(2.)));
        assert_eq!(last.media.range, Some((300, 399)));
        assert!(parse(&format!("{text}\n#EXT-X-GAP")).is_err());
        assert!(parse("#EXTM3U\n#EXTINF:2,\n#EXT-X-GAP\nx.ts\n#EXT-X-ENDLIST").is_err());
    }

    #[test]
    fn track_live_sequences_maps_discontinuities_and_ranges() {
        let input = r#"#EXTM3U
#EXT-X-MEDIA-SEQUENCE:42
#EXT-X-TARGETDURATION:4
#EXT-X-MAP:URI="init"
#EXTINF:4,
#EXT-X-BYTERANGE:5@4
p
#EXT-X-DISCONTINUITY
#EXTINF:3.5,
#EXT-X-BYTERANGE:10
p"#;
        let Manifest::Media(w) = parse(input).unwrap() else {
            panic!("Unexpected playlist type")
        };
        let last = &w.segments[1];
        assert_eq!(
            (last.number, last.epoch, last.media.range),
            (43, 1, Some((9, 18)))
        );
        assert_eq!(last.init.as_ref().unwrap().path, "init");
        assert_eq!(w.refresh, Some(Duration::from_secs(4)));
    }

    #[test]
    fn a_zero_length_segment_keeps_its_place_and_its_media() {
        let input = "#EXTM3U\n#EXTINF:4,\na\n#EXTINF: 0.000,\nb\n#EXTINF:0,\nc\n#EXT-X-ENDLIST";
        let Manifest::Media(window) = parse(input).unwrap() else {
            panic!("Unexpected playlist type")
        };
        let starts: Vec<_> = window.segments.iter().map(|s| s.start).collect();
        assert_eq!(starts, [0., 4., 4.001].map(seconds));
        assert_eq!(window.segments[2].media.path, "c");
        assert_eq!(window.segments[2].number, 2);
    }

    #[test]
    fn a_long_playlist_does_not_drift() {
        // Six hours in pieces of 9.97667 seconds. Adding those as floating-point
        // numbers leaves the last one off by a few digits.
        let count = 2160;
        let list = "#EXTINF:9.97667,\na\n".repeat(count);
        let Manifest::Media(window) = parse(&format!("#EXTM3U\n{list}#EXT-X-ENDLIST")).unwrap()
        else {
            panic!("Unexpected playlist type")
        };
        for pair in window.segments.windows(2) {
            assert_eq!(pair[0].start + pair[0].duration, pair[1].start);
        }
        let last = window.segments.last().unwrap();
        assert_eq!(
            last.start + last.duration,
            time(count as i64 * 9_976_670_000)
        );
        assert_ne!((0..count).map(|_| 9.97667).sum::<f64>(), 21549.6072);
    }

    #[test]
    fn an_initialization_vector_prefix_is_read_in_either_case() {
        for prefix in ["0x", "0X", ""] {
            let input = format!(
                "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\",IV={prefix}000000000000000000000000000000ff\n#EXTINF:2,\na\n#EXT-X-ENDLIST"
            );
            let Manifest::Media(window) = parse(&input).unwrap() else {
                panic!("Unexpected playlist type")
            };
            assert_eq!(
                window.segments[0].encryption.as_ref().unwrap().iv,
                Some(255)
            );
        }
        assert!(
            parse("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\",IV=0x0x1\n#EXTINF:2,\na").is_err()
        );
    }

    #[test]
    fn a_long_ladder_plays_from_its_first_renditions() {
        let mut input = String::from("#EXTM3U\n");
        for index in 0..MAX_VARIANTS + 44 {
            input += &format!(
                "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"{index}\",URI=\"a{index}\"\n"
            );
            input += &format!(
                "#EXT-X-STREAM-INF:BANDWIDTH={},AUDIO=\"a\"\nv{index}\n",
                index + 1
            );
        }
        let Manifest::Master(variants, _) = parse(&input).unwrap() else {
            panic!("Unexpected playlist type")
        };
        assert_eq!(variants.len(), MAX_VARIANTS);
        assert_eq!(variants[0].playlist.path, "v0");
        assert_eq!(variants[MAX_VARIANTS - 1].bandwidth, MAX_VARIANTS as u64);
        assert_eq!(variants[0].audio.len(), MAX_VARIANTS);
    }

    #[test]
    fn a_rendition_without_a_declared_rate_still_plays() {
        let input = "#EXTM3U\n#EXT-X-STREAM-INF:RESOLUTION=1280x720\na\n#EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=900\nb\n";
        let Manifest::Master(variants, _) = parse(input).unwrap() else {
            panic!("Unexpected playlist type")
        };
        let rates: Vec<_> = variants.iter().map(|v| v.bandwidth).collect();
        assert_eq!(rates, [0, 900]);
    }

    #[test]
    fn a_playlist_up_to_the_manifest_limit_is_read() {
        let line = format!(
            "#EXTINF:2,\nhttps://example.test/{}.ts?token={}\n",
            "s",
            "t".repeat(400)
        );
        let mut input = String::from("#EXTM3U\n");
        while input.len() + line.len() < 2 * 1024 * 1024 {
            input += &line;
        }
        input += "#EXT-X-ENDLIST";
        let Manifest::Media(window) = parse(&input).unwrap() else {
            panic!("Unexpected playlist type")
        };
        assert!(window.segments.len() > 4000);
        assert!(parse(&"a".repeat(MAX_MANIFEST_BYTES + 1)).is_err());
    }

    #[test]
    fn reject_invalid_or_protected_resources() {
        for value in [
            "#EXTINF:NaN,\na",
            "#EXTINF:-1,\na",
            "#EXT-X-KEY:METHOD=SAMPLE-AES\n#EXTINF:2,\na",
            "#EXTINF:1,\n#EXT-X-BYTERANGE:2@18446744073709551615\na",
            "#EXTINF:2,",
        ] {
            assert!(parse(&format!("#EXTM3U\n{value}\n#EXT-X-ENDLIST")).is_err());
        }
    }
}
