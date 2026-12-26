//! HLS tags that concern a whole playlist: variables, the wall clock, date
//! ranges, delivery pathways, preview images, data and keys for the session, and
//! delta updates.

use super::{Resource, Result, attr, integer, positive, time};
use crate::adaptive::{
    MAX_MANIFEST_BYTES,
    events::{MAX_BODY, is_label, number},
};
use crate::base64;
use crate::map::Map;
use crate::time::{Time, Timescale, nanoseconds};
use std::borrow::Cow;

/// Values from EXT-X-DEFINE, by name.
pub type Variables = Map<String, String>;

const MAX_VARIABLES: usize = 256;

/// Everything in a master playlist besides its variants.
#[derive(Debug, Default)]
pub struct Extras {
    /// Preferred start, from the end when negative.
    pub start: Option<Time>,
    /// Where to ask which delivery pathway to use.
    pub steering: Option<Steering>,
    /// Playlists of key frames or image grids, for previews.
    pub previews: Vec<Preview>,
    /// What the service says about the whole stream.
    pub data: Vec<SessionData>,
    /// Keys that the playlists will need.
    pub keys: Vec<SessionKey>,
}

/// EXT-X-SESSION-DATA, such as the title in one language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionData {
    /// DATA-ID, a name like `com.example.movie.title`.
    pub id: String,
    /// LANGUAGE of the value, or empty.
    pub language: String,
    /// VALUE, or empty if it is in a file.
    pub value: String,
    /// The file, relative to the master.
    pub file: Option<SessionFile>,
}

/// Session data that is too much for a playlist. Nobody loads it but an application
/// that wants it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionFile {
    /// Where it is.
    pub address: String,
    /// Whether it can be anything. It is JSON otherwise.
    pub raw: bool,
}

/// EXT-X-SESSION-KEY, a key that the playlists name again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionKey {
    /// Where an AES-128 key is, relative to the master.
    Plain(Resource),
    /// What a key system asks for a licence with, as a `pssh` box.
    System(Vec<u8>),
}

/// EXT-X-CONTENT-STEERING.
#[derive(Debug, PartialEq, Eq)]
pub struct Steering {
    /// Steering manifest, relative to the master.
    pub server: Resource,
    /// Pathway to use until the server answers.
    pub pathway: String,
}

/// A playlist that holds pictures only.
#[derive(Debug, PartialEq, Eq)]
pub struct Preview {
    /// Media playlist.
    pub playlist: Resource,
    /// Peak bitrate in bits per second.
    pub bandwidth: u64,
    /// Codec list from the master.
    pub codecs: String,
    /// JPEG images in place of video key frames.
    pub images: bool,
}

/// A grid of equally spaced pictures in each image of a playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tiles {
    /// Pictures per row.
    pub columns: u32,
    /// Rows per image.
    pub rows: u32,
    /// How long each picture covers. DASH spreads them over the segment.
    pub duration: Option<Time>,
}

/// EXT-X-DATERANGE. The attribute list is untrusted text for the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateRange {
    /// Unique within the playlist.
    pub id: String,
    /// CLASS, or empty.
    pub class: String,
    /// Time since 1970.
    pub start: Time,
    /// Absent while the end is unknown.
    pub duration: Option<Time>,
    /// The complete attribute list.
    pub attributes: String,
}

fn query<'a>(address: &'a str, name: &str) -> Option<Cow<'a, str>> {
    let (_, query) = address.split('#').next()?.split_once('?')?;
    let value = query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name).then_some(value)
    })?;
    if !value.contains('%') {
        return Some(Cow::Borrowed(value));
    }
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        let code = (byte == b'%')
            .then(|| std::str::from_utf8(tail.get(..2)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(code.unwrap_or(byte));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8(bytes).ok().map(Cow::Owned)
}

fn expand<'a>(line: &'a str, variables: &Variables) -> Result<Cow<'a, str>> {
    if !line.contains("{$") {
        return Ok(Cow::Borrowed(line));
    }
    let mut result = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((before, reference)) = rest.split_once("{$") {
        let (name, after) = reference.split_once('}').ok_or("Invalid HLS variable.")?;
        result.push_str(before);
        result.push_str(variables.get(name).ok_or("Undefined HLS variable.")?);
        rest = after;
    }
    result.push_str(rest);
    Ok(Cow::Owned(result))
}

/// Replace the variables of a playlist loaded from `address`. A media playlist
/// can import those of its master.
pub fn substitute<'a>(
    input: &'a str,
    address: &str,
    inherited: &Variables,
) -> Result<(Cow<'a, str>, Variables)> {
    let mut variables = Variables::new();
    if !input.contains("#EXT-X-DEFINE:") {
        return Ok((Cow::Borrowed(input), variables));
    }
    let mut result = String::with_capacity(input.len());
    for line in input.lines() {
        let line = expand(line.trim_ascii(), &variables)?;
        if let Some(value) = line.strip_prefix("#EXT-X-DEFINE:") {
            let (name, value) = if let Some(name) = attr(value, "NAME") {
                (name, attr(value, "VALUE").map(Cow::Borrowed))
            } else if let Some(name) = attr(value, "IMPORT") {
                (name, inherited.get(name).map(|v| Cow::Borrowed(&**v)))
            } else {
                let name = attr(value, "QUERYPARAM").ok_or("Invalid HLS variable.")?;
                (name, query(address, name))
            };
            let value = value.ok_or("Undefined HLS variable.")?;
            if variables.len() == MAX_VARIABLES
                || value.chars().any(char::is_control)
                || variables.insert(name.into(), value.into()).is_some()
            {
                return Err("Invalid HLS variable.");
            }
            continue;
        }
        if result.len() + line.len() >= MAX_MANIFEST_BYTES {
            return Err("HLS playlist too large.");
        }
        result.push_str(&line);
        result.push('\n');
    }
    Ok((Cow::Owned(result), variables))
}

/// Time since 1970. A time without a zone counts as UTC.
pub fn date(text: &str) -> Option<Time> {
    let (day, clock) = text.trim().split_once(['T', 't', ' '])?;
    let mut fields = day.splitn(3, '-').map(|v| v.parse::<u16>().ok());
    let (year, month, day) = (fields.next()??, fields.next()??, fields.next()??);
    let split = clock.find(['Z', 'z', '+', '-']).unwrap_or(clock.len());
    let (clock, zone) = clock.split_at(split);
    let mut fields = clock.splitn(3, ':');
    let hour = fields.next()?.parse::<u8>().ok()?;
    let minute = fields.next()?.parse::<u8>().ok()?;
    let second = nanoseconds(fields.next().unwrap_or("0"))?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 24
        || minute > 59
        || !(0..61_000_000_000).contains(&second)
    {
        return None;
    }
    let shift = match zone.as_bytes() {
        [] | [b'Z' | b'z'] => 0,
        [sign, digits @ ..] => {
            let digits = std::str::from_utf8(digits).ok()?.replace(':', "");
            let value = digits.parse::<u16>().ok()?;
            let minutes = match digits.len() {
                2 => value * 60,
                4 => value / 100 * 60 + value % 100,
                _ => return None,
            };
            i64::from(minutes) * if *sign == b'-' { -1 } else { 1 }
        }
    };
    // Days from the civil calendar. March starts the year, so a leap day
    // comes last.
    let (month, day) = (i64::from(month), i64::from(day));
    let year = i64::from(year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let minutes = days * 1440 + i64::from(hour) * 60 + i64::from(minute) - shift;
    Some(Timescale::SECONDS.time(minutes * 60) + time(second))
}

impl DateRange {
    /// Every attribute with its name, in the order of the playlist.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &str)> {
        super::fields(&self.attributes)
    }

    pub(super) fn parse(value: &str) -> Option<Self> {
        let start = date(attr(value, "START-DATE")?)?;
        let seconds = |name| {
            attr(value, name)
                .and_then(nanoseconds)
                .filter(|n| *n >= 0)
                .map(time)
        };
        let end = || {
            attr(value, "END-DATE")
                .and_then(date)
                .map(|end| end - start)
                .filter(|length| *length >= Time::ZERO)
        };
        Some(Self {
            id: attr(value, "ID")?.into(),
            class: attr(value, "CLASS").unwrap_or_default().into(),
            start,
            duration: seconds("DURATION")
                .or_else(end)
                .or_else(|| seconds("PLANNED-DURATION")),
            attributes: value.into(),
        })
    }

    /// A stable number for hosts that compare event identities.
    pub fn number(&self) -> u32 {
        number(self.id.as_bytes())
    }
}

impl Steering {
    pub(super) fn parse(value: &str) -> Option<Self> {
        Some(Self {
            server: Resource::new(attr(value, "SERVER-URI")?, None).ok()?,
            pathway: attr(value, "PATHWAY-ID").unwrap_or(".").into(),
        })
    }
}

impl SessionData {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let id = attr(text, "DATA-ID").filter(|id| !id.is_empty())?;
        let language = attr(text, "LANGUAGE").unwrap_or_default();
        let (value, file) = match (attr(text, "VALUE"), attr(text, "URI")) {
            (Some(value), None) => (value, None),
            (None, Some(path)) => {
                let raw = attr(text, "FORMAT") == Some("RAW");
                let address = Resource::new(path, None).ok()?.path;
                ("", Some(SessionFile { address, raw }))
            }
            _ => return None,
        };
        let fits = is_label(id) && is_label(language) && value.len() <= MAX_BODY;
        fits.then(|| Self {
            id: id.into(),
            language: language.into(),
            value: value.into(),
            file,
        })
    }

    /// Whether both say the same thing in the same language. The first one counts.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.id == other.id && self.language.eq_ignore_ascii_case(&other.language)
    }
}

const PLAYREADY: u128 = 0x9a04_f079_9840_4286_ab92_e65b_e088_5f95;

impl SessionKey {
    pub(super) fn parse(text: &str, has_keys: bool) -> Option<Self> {
        match attr(text, "METHOD")? {
            "AES-128" if attr(text, "KEYFORMAT").is_none_or(|v| v == "identity") => {
                Resource::new(attr(text, "URI")?, None)
                    .ok()
                    .map(Self::Plain)
            }
            "SAMPLE-AES" | "SAMPLE-AES-CTR" if has_keys => {
                let (kind, data) = attr(text, "URI")?.split_once("base64,")?;
                let data = base64::decode(data.as_bytes()).filter(|_| kind.starts_with("data:"))?;
                if data.len() > MAX_BODY {
                    return None;
                }
                if attr(text, "KEYFORMAT") == Some("com.microsoft.playready") {
                    return Some(Self::System(playready(&data)));
                }
                // Every other system is named by its number and has the whole box here.
                let size = data
                    .first_chunk::<4>()
                    .map(|size| u32::from_be_bytes(*size));
                let whole = size == u32::try_from(data.len()).ok() && data.len() >= 32;
                (whole && &data[4..8] == b"pssh").then_some(Self::System(data))
            }
            _ => None,
        }
    }
}

/// The box around a PlayReady object, which playlists leave out.
fn playready(object: &[u8]) -> Vec<u8> {
    let length = object.len() as u32;
    [
        &(length + 32).to_be_bytes()[..],
        b"pssh\0\0\0\0",
        &PLAYREADY.to_be_bytes(),
        &length.to_be_bytes(),
        object,
    ]
    .concat()
}

impl Preview {
    pub(super) fn parse(value: &str, images: bool) -> Option<Self> {
        Some(Self {
            playlist: Resource::new(attr(value, "URI")?, None).ok()?,
            bandwidth: attr(value, "BANDWIDTH").and_then(|v| integer(v).ok())?,
            codecs: attr(value, "CODECS").unwrap_or_default().into(),
            images,
        })
    }
}

impl Tiles {
    pub(super) fn parse(value: &str) -> Option<Self> {
        let (columns, rows) = attr(value, "LAYOUT")?.split_once('x')?;
        let side = |v: &str| v.parse().ok().filter(|v| (1..=64).contains(v));
        Some(Self {
            columns: side(columns)?,
            rows: side(rows)?,
            duration: Some(time(positive(attr(value, "DURATION")?).ok()?)),
        })
    }
}

/// The number behind a tag, or zero without one.
fn number_of(playlist: &str, tag: &str) -> Option<u64> {
    playlist
        .lines()
        .find_map(|line| line.trim_ascii().strip_prefix(tag))
        .map_or(Some(0), |v| v.parse().ok())
}

fn first_number(playlist: &str) -> Option<u64> {
    number_of(playlist, "#EXT-X-MEDIA-SEQUENCE:")
}

fn first_epoch(playlist: &str) -> Option<u64> {
    number_of(playlist, "#EXT-X-DISCONTINUITY-SEQUENCE:")
}

/// Complete a delta update with the segments it leaves out, taken from the
/// previous complete playlist. None if that one no longer reaches far enough.
pub fn complete(previous: &str, delta: &str) -> Option<String> {
    let at = delta.find("#EXT-X-SKIP:")?;
    let (head, rest) = delta.split_at(at);
    let (skip, tail) = rest.split_once('\n')?;
    let first = first_number(delta)?;
    let count: u64 = attr(skip.split_once(':')?.1, "SKIPPED-SEGMENTS")?
        .parse()
        .ok()?;
    let end = first.checked_add(count)?;
    let mut number = first_number(previous)?;
    let mut epoch = first_epoch(previous)?;
    if number > first || previous.contains("#EXT-X-SKIP:") {
        return None;
    }
    let mut result = String::with_capacity(previous.len() + tail.len());
    result.push_str(head);
    // Segments that left the window still set the key and initialization.
    let (mut key, mut map) = (None, None);
    let mut tags = Vec::new();
    let mut lines = previous.lines().map(str::trim_ascii);
    while number < end {
        let line = lines.next()?;
        match line.split_once(':').map_or(line, |(tag, _)| tag) {
            "#EXT-X-KEY" => key = Some(line),
            "#EXT-X-MAP" => map = Some(line),
            "#EXTINF"
            | "#EXT-X-BYTERANGE"
            | "#EXT-X-DISCONTINUITY"
            | "#EXT-X-GAP"
            | "#EXT-X-PROGRAM-DATE-TIME" => tags.push(line),
            "" => {}
            _ if line.starts_with('#') => {}
            _ => {
                let discontinuity = |tag: &&str| *tag == "#EXT-X-DISCONTINUITY";
                epoch += tags.iter().filter(|tag| discontinuity(tag)).count() as u64;
                if number == first && first_epoch(delta) == Some(epoch) {
                    // The sequence number already counts the one in front.
                    tags.retain(|tag| !discontinuity(tag));
                }
                if number >= first {
                    if number == first
                        && tags
                            .iter()
                            .any(|tag| tag.starts_with("#EXT-X-BYTERANGE") && !tag.contains('@'))
                    {
                        return None;
                    }
                    for tag in key.take().into_iter().chain(map.take()) {
                        result.push_str(tag);
                        result.push('\n');
                    }
                    for tag in tags.iter().chain([&line]) {
                        result.push_str(tag);
                        result.push('\n');
                    }
                }
                tags.clear();
                number += 1;
            }
        }
    }
    result.push_str(tail);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::super::{Manifest, parse_with_keys};
    use super::*;
    use crate::time::seconds;

    fn master(lines: &str, has_keys: bool) -> (Vec<super::super::Variant>, Extras) {
        let text = format!(
            "#EXTM3U\n{lines}\n#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\",SUBTITLES=\"t\"\nv\n"
        );
        let Manifest::Master(variants, extras) = parse_with_keys(&text, has_keys).unwrap() else {
            panic!()
        };
        (variants, extras)
    }

    #[test]
    fn a_master_can_say_more_about_the_stream() {
        // The first three are the examples of RFC 8216.
        let long = "x".repeat(MAX_BODY + 1);
        let (_, extras) = master(
            &format!(
                r#"#EXT-X-SESSION-DATA:DATA-ID="com.example.lyrics",URI="lyrics.json"
#EXT-X-SESSION-DATA:DATA-ID="com.example.title",LANGUAGE="en",VALUE="This is an example"
#EXT-X-SESSION-DATA:DATA-ID="com.example.title",LANGUAGE="es",VALUE="Este es un ejemplo"
#EXT-X-SESSION-DATA:DATA-ID="com.example.title",LANGUAGE="EN",VALUE="Another"
#EXT-X-SESSION-DATA:DATA-ID="com.example.poster",URI="p.jpg",FORMAT=RAW
#EXT-X-SESSION-DATA:DATA-ID="both",URI="a",VALUE="a"
#EXT-X-SESSION-DATA:DATA-ID="neither"
#EXT-X-SESSION-DATA:DATA-ID="",VALUE="a"
#EXT-X-SESSION-DATA:DATA-ID="{long}",VALUE="a"
#EXT-X-SESSION-DATA:DATA-ID="long",VALUE="{long}"
#EXT-X-SESSION-DATA:VALUE="a""#
            ),
            false,
        );
        let told = extras.data.iter().map(|data| {
            let file = data.file.as_ref().map(|file| (&*file.address, file.raw));
            (&*data.id, &*data.language, &*data.value, file)
        });
        assert!(told.eq([
            ("com.example.lyrics", "", "", Some(("lyrics.json", false))),
            ("com.example.title", "en", "This is an example", None),
            ("com.example.title", "es", "Este es un ejemplo", None),
            ("com.example.poster", "", "", Some(("p.jpg", true))),
        ]));
        let many = |n| format!("#EXT-X-SESSION-DATA:DATA-ID=\"{n}\",VALUE=\"\"\n");
        let many: String = (0..1_000).map(many).collect();
        assert_eq!(master(&many, false).1.data.len(), 256);
    }

    #[test]
    fn a_master_can_name_the_keys_of_its_playlists() {
        let box_of = |system: u128, data: &[u8]| {
            let size = data.len() as u32;
            let parts: [&[u8]; 5] = [
                &(size + 32).to_be_bytes(),
                b"pssh\0\0\0\0",
                &system.to_be_bytes(),
                &size.to_be_bytes(),
                data,
            ];
            parts.concat()
        };
        let widevine = box_of(0xedef_8ba9_79d6_4ace_a3c8_27dc_d51d_21ed, b"one");
        let uri = |data: &[u8]| format!("URI=\"data:text/plain;base64,{}\"", base64::encode(data));
        let key = |rest: &str| format!("#EXT-X-SESSION-KEY:{rest}\n");
        let cenc = |data: &[u8]| {
            let (uri, format) = (uri(data), "urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed");
            key(&format!(
                "METHOD=SAMPLE-AES-CTR,{uri},KEYFORMAT=\"{format}\""
            ))
        };
        let lines = [
            key("METHOD=AES-128,URI=\"k\""),
            key("METHOD=AES-128,URI=\"k\",KEYFORMAT=\"identity\""),
            cenc(&widevine),
            key(&format!(
                "METHOD=SAMPLE-AES,{},KEYFORMAT=\"com.microsoft.playready\"",
                uri(b"object")
            )),
            // None of these is of use.
            key("METHOD=NONE"),
            key("METHOD=AES-128"),
            key("METHOD=SAMPLE-AES,URI=\"skd://1\",KEYFORMAT=\"com.apple.streamingkeydelivery\""),
            cenc(&widevine[..widevine.len() - 1]),
            cenc(b"short"),
            cenc(&[0; 9_000]),
            key("METHOD=SAMPLE-AES,URI=\"data:text/plain;base64,*\""),
        ];
        let plain = SessionKey::Plain(Resource::new("k", None).unwrap());
        let object = SessionKey::System(box_of(PLAYREADY, b"object"));
        let all = [plain, SessionKey::System(widevine), object];
        assert_eq!(master(&lines.concat(), true).1.keys, all);
        // Without a key system only the first one can be of use.
        assert_eq!(master(&lines.concat(), false).1.keys, all[..1]);
    }

    #[test]
    fn a_track_says_who_made_it() {
        let lines = [
            ("AUDIO", "a", "public.translation.dubbed"),
            (
                "AUDIO",
                "a",
                "public.machine-generated, public.accessibility.describes-video",
            ),
            (
                "SUBTITLES",
                "t",
                "public.machine-generated,public.translation",
            ),
            ("SUBTITLES", "t", "public.translations"),
        ];
        let lines = lines.iter().enumerate().map(|(at, (kind, group, names))| {
            format!(
                "#EXT-X-MEDIA:TYPE={kind},GROUP-ID=\"{group}\",NAME=\"{at}\",URI=\"{at}\",\
                 CHARACTERISTICS=\"{names}\"\n"
            )
        });
        let (variants, _) = master(&lines.collect::<String>(), false);
        let sounds = variants[0].audio.iter().map(|audio| audio.making);
        let texts = variants[0].subtitles.iter().map(|text| text.making);
        let told = sounds.chain(texts).map(|m| (m.generated, m.translated));
        assert!(told.eq([(false, true), (true, false), (true, true), (false, false)]));
    }

    #[test]
    fn a_delta_update_counts_the_discontinuity_in_front_once() {
        let ad = "#EXT-X-DISCONTINUITY\n#EXTINF:2,\nad\n#EXT-X-DISCONTINUITY\n#EXTINF:2,\nb\n";
        let previous = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:7\n\
             #EXT-X-DISCONTINUITY-SEQUENCE:3\n#EXTINF:2,\na\n{ad}"
        );
        // A server may count it once the segment before is gone, or later.
        for sequence in [3, 4] {
            let delta = format!(
                "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:8\n\
                 #EXT-X-DISCONTINUITY-SEQUENCE:{sequence}\n#EXT-X-SKIP:SKIPPED-SEGMENTS=2\n\
                 #EXTINF:2,\nc\n"
            );
            let whole = complete(&previous, &delta).unwrap();
            let Manifest::Media(window) = parse_with_keys(&whole, false).unwrap() else {
                panic!()
            };
            let epochs = window
                .segments
                .iter()
                .map(|s| (s.media.path.as_str(), s.epoch));
            assert!(epochs.eq([("ad", 4), ("b", 5), ("c", 5)]), "{whole}");
        }
    }

    #[test]
    fn variables_come_from_the_playlist_its_master_and_its_address() {
        let master = "#EXTM3U\n#EXT-X-DEFINE:NAME=\"cdn\",VALUE=\"https://a.test\"\n#EXT-X-DEFINE:QUERYPARAM=\"t\"\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"avc1.42\"\n{$cdn}/v.m3u8?t={$t}\n";
        let (text, variables) =
            substitute(master, "https://a.test/m?x=1&t=a%2Fb#f", &Variables::new()).unwrap();
        let Manifest::Master(variants, _) = parse_with_keys(&text, false).unwrap() else {
            panic!()
        };
        assert_eq!(variants[0].playlist.path, "https://a.test/v.m3u8?t=a/b");
        let media =
            "#EXTM3U\n#EXT-X-DEFINE:IMPORT=\"cdn\"\n#EXTINF:2,\n{$cdn}/1.ts\n#EXT-X-ENDLIST";
        let (text, _) = substitute(media, "", &variables).unwrap();
        assert!(text.contains("https://a.test/1.ts"));
        for bad in ["IMPORT=\"nope\"", "QUERYPARAM=\"t\"", "VALUE=\"a\""] {
            let text = format!("#EXTM3U\n#EXT-X-DEFINE:{bad}\n");
            assert!(substitute(&text, "https://a.test/", &variables).is_err());
        }
        assert!(substitute("#EXT-X-DEFINE:NAME=\"a\",VALUE=\"b\"\n{$c}", "", &variables).is_err());
        // Without definitions the same characters are an ordinary address.
        let plain = "#EXTM3U\n#EXTINF:2,\n{$a}.ts\n#EXT-X-ENDLIST";
        assert!(matches!(
            substitute(plain, "", &variables).unwrap().0,
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn dates_convert_to_the_epoch_across_zones_and_leap_days() {
        assert_eq!(date("1970-01-01T00:00:00Z"), Some(Time::ZERO));
        let leap_day = Time::from_millis(1_709_209_815_250);
        assert_eq!(date("2024-02-29T12:30:15.250Z"), Some(leap_day));
        let march = Time::from_millis(951_868_800_000);
        assert_eq!(date("2000-03-01T00:00:00Z"), Some(march));
        let utc = date("2026-12-22T10:00:00Z");
        for same in [
            "2026-12-22T12:00:00+02:00",
            "2026-12-22T12:00:00+0200",
            "2026-12-22T05:00:00-05",
            "2026-12-22T10:00:00",
        ] {
            assert_eq!(date(same), utc);
        }
        for bad in [
            "",
            "2026-12-22",
            "2026-13-01T00:00:00Z",
            "2026-01-01T99:00:00Z",
            "x",
        ] {
            assert_eq!(date(bad), None);
        }
    }

    #[test]
    fn date_ranges_take_the_most_exact_length_available() {
        let range = |more: &str| {
            DateRange::parse(&format!(
                "ID=\"a\",CLASS=\"ad\",START-DATE=\"2026-01-01T00:00:00Z\"{more}"
            ))
            .unwrap()
        };
        assert_eq!(range("").duration, None);
        assert_eq!(range(",PLANNED-DURATION=9").duration, Some(seconds(9.)));
        let ended = range(",PLANNED-DURATION=9,END-DATE=\"2026-01-01T00:00:05Z\"");
        assert_eq!(ended.duration, Some(seconds(5.)));
        assert_eq!(
            range(",DURATION=4.5,PLANNED-DURATION=9").duration,
            Some(seconds(4.5))
        );
        assert_eq!(range("").number(), ended.number());
        let fields: Vec<_> = ended.fields().take(2).collect();
        assert_eq!(fields, [("ID", "a"), ("CLASS", "ad")]);
        assert!(DateRange::parse("ID=\"a\"").is_none());
    }

    #[test]
    fn a_delta_update_is_completed_from_the_previous_playlist() {
        let head = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-PART-INF:PART-TARGET=1\n";
        let previous = format!(
            "{head}#EXT-X-MEDIA-SEQUENCE:10\n#EXT-X-MAP:URI=\"i\"\n#EXTINF:2,\na\n#EXTINF:2,\nb\n#EXT-X-DISCONTINUITY\n#EXTINF:2,\nc\n#EXT-X-PART:DURATION=1,URI=\"d0\"\n"
        );
        let delta = format!(
            "{head}#EXT-X-MEDIA-SEQUENCE:11\n#EXT-X-SKIP:SKIPPED-SEGMENTS=2\n#EXTINF:2,\nd\n#EXT-X-PART:DURATION=1,URI=\"e0\",INDEPENDENT=YES\n"
        );
        let text = complete(&previous, &delta).unwrap();
        let Manifest::Media(window) = parse_with_keys(&text, false).unwrap() else {
            panic!()
        };
        let found: Vec<_> = window
            .segments
            .iter()
            .map(|s| (s.media.path.as_str(), s.number, s.epoch))
            .collect();
        assert_eq!(
            found,
            [("b", 11, 0), ("c", 12, 1), ("d", 13, 1), ("e0", 14, 1)]
        );
        assert_eq!(window.segments[0].init.as_ref().unwrap().path, "i");
        // Too old, too new, or itself incomplete.
        assert!(complete(&previous, &delta.replace("=2\n#EXTINF", "=9\n#EXTINF")).is_none());
        assert!(complete(&previous.replace(":10", ":12"), &delta).is_none());
        assert!(complete(&delta, &delta).is_none());
        let ranged = previous.replace("#EXTINF:2,\nb", "#EXTINF:2,\n#EXT-X-BYTERANGE:5\nb");
        assert!(complete(&ranged, &delta).is_none());
    }
}
