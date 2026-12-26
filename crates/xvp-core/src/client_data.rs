//! What a player tells a delivery network about itself with each request: Common Media
//! Client Data, CTA-5004. Every value is optional by design.

use crate::{order::sort_by_key, time::Time};
use std::borrow::Cow;

/// The standard allows this many characters for the two names that an application
/// chooses.
const NAME: usize = 64;
/// The query parameter and the start of its headers.
const KEY: &str = "CMCD";

/// What a request is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Object {
    /// Something that has no name in the standard.
    #[default]
    Other,
    /// What describes a stream.
    Manifest,
    /// Pictures.
    Video,
    /// Sound.
    Audio,
    /// Pictures and sound together.
    Both,
    /// What sets up a decoder.
    Setup,
    /// Subtitles.
    Text,
    /// A key that opens the media.
    Key,
}

impl Object {
    fn token(self) -> &'static str {
        match self {
            Self::Other => "o",
            Self::Manifest => "m",
            Self::Video => "v",
            Self::Audio => "a",
            Self::Both => "av",
            Self::Setup => "i",
            Self::Text => "c",
            Self::Key => "k",
        }
    }

    fn is_media(self) -> bool {
        matches!(self, Self::Video | Self::Audio | Self::Both)
    }
}

/// What is known about one request before it goes out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Note {
    /// What it is for.
    pub object: Object,
    /// Bits per second of the media.
    pub bitrate: Option<u64>,
    /// Bits per second of the best quality that could have been asked for.
    pub top: Option<u64>,
    /// How long the media plays.
    pub length: Option<Time>,
}

/// How playback goes when a request goes out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    /// Whether the source is live, once that is known.
    pub live: Option<bool>,
    /// Speed of playback. Zero counts as normal speed.
    pub rate: f64,
    /// Media ahead of the viewer, once there is any.
    pub ahead: Option<Time>,
    /// Whether the viewer waits for the first picture, or for one after a seek.
    pub starting: bool,
    /// Whether playback had to wait for media since the last request.
    pub starved: bool,
    /// Measured bits per second. Zero if nobody knows.
    pub speed: f64,
}

/// What to tell about one session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientData {
    /// Names the content. Left out if empty.
    pub content: String,
    /// Names this session of one viewer.
    pub session: String,
    /// Use request headers instead of the address. The server has to allow them.
    pub headers: bool,
}

impl ClientData {
    /// The address and the headers for one request.
    pub fn apply(
        &self,
        address: &str,
        note: Note,
        moment: Moment,
    ) -> (String, Vec<(&'static str, String)>) {
        let format = format(address);
        let pairs = self.pairs(note, moment, format);
        if self.headers {
            let names = ["CMCD-Request", "CMCD-Object", "CMCD-Status", "CMCD-Session"];
            let headers = names.into_iter().filter_map(|name| {
                let ours = pairs.iter().filter(|(key, _)| header(key) == name);
                let ours: Vec<_> = ours.map(|(_, pair)| pair.as_str()).collect();
                (!ours.is_empty()).then(|| (name, ours.join(",")))
            });
            return (address.into(), headers.collect());
        }
        let pairs: Vec<_> = pairs.into_iter().map(|(_, pair)| pair).collect();
        let mut address = without(address).into_owned();
        // What is there stays byte for byte. It can carry a signature.
        address.push(if address.contains('?') { '&' } else { '?' });
        address.push_str(KEY);
        address.push('=');
        escape(&pairs.join(","), &mut address);
        (address, Vec::new())
    }

    // In the order of the alphabet, as the standard asks.
    fn pairs(
        &self,
        note: Note,
        moment: Moment,
        format: Option<&str>,
    ) -> Vec<(&'static str, String)> {
        let media = note.object.is_media();
        let rate = if moment.rate > 0. { moment.rate } else { 1. };
        let ahead = moment.ahead.filter(|_| media).map(Time::as_seconds);
        let kilobits = |bits: Option<u64>| bits.filter(|bits| media && *bits > 0).map(kilo);
        let mut pairs = Vec::new();
        let mut number = |key, value: Option<u64>| {
            pairs.extend(value.map(|value| (key, format!("{key}={value}"))));
        };
        number("bl", ahead.map(|ahead| hundreds(ahead * 1_000.)));
        number("br", kilobits(note.bitrate));
        number("d", {
            let length = note.length.filter(|length| media && *length > Time::ZERO);
            length.map(|length| (length.as_seconds() * 1_000.).round() as u64)
        });
        number("dl", ahead.map(|ahead| hundreds(ahead * 1_000. / rate)));
        number("mtp", {
            let measured = moment.speed > 0. && moment.speed.is_finite();
            measured.then(|| hundreds(moment.speed / 1_000.))
        });
        number("tb", kilobits(note.top));
        for (key, holds) in [("bs", moment.starved), ("su", moment.starting)] {
            pairs.extend(holds.then(|| (key, key.into())));
        }
        for (key, name) in [("cid", &self.content), ("sid", &self.session)] {
            pairs.extend((!name.is_empty()).then(|| (key, format!("{key}={}", quoted(name)))));
        }
        let kind = moment.live.map(|live| if live { "l" } else { "v" });
        let object = Some(note.object.token());
        for (key, token) in [("ot", object), ("sf", format), ("st", kind)] {
            pairs.extend(token.map(|token| (key, format!("{key}={token}"))));
        }
        if (rate - 1.).abs() > 0.001 {
            pairs.push(("pr", format!("pr={}", (rate * 100.).round() / 100.)));
        }
        sort_by_key(&mut pairs, |(key, _)| {
            // Each of them has three letters at most.
            let letters = key.bytes().chain([0; 3]).take(3);
            letters.fold(0, |rank, letter| rank << 8 | u64::from(letter))
        });
        pairs
    }
}

/// An address without the data of an earlier request. A list of segments is read again
/// from the address that answered, and that must not name one address after the other.
pub fn without(address: &str) -> Cow<'_, str> {
    let Some((path, query)) = address.split_once('?') else {
        return address.into();
    };
    let ours = |pair: &&str| {
        pair.strip_prefix(KEY)
            .is_some_and(|rest| rest.starts_with('='))
    };
    if !query.split('&').any(|pair| ours(&pair)) {
        return address.into();
    }
    let others: Vec<_> = query.split('&').filter(|pair| !ours(pair)).collect();
    if others.is_empty() {
        return path.into();
    }
    format!("{path}?{}", others.join("&")).into()
}

// The kind of stream, as far as its address says so.
fn format(address: &str) -> Option<&'static str> {
    let path = address.split(['?', '#']).next()?.to_ascii_lowercase();
    if path.ends_with(".m3u8") {
        Some("h")
    } else if path.ends_with(".mpd") {
        Some("d")
    } else if path.contains(".ism/") {
        Some("s")
    } else {
        None
    }
}

// Which header carries a value.
fn header(key: &str) -> &'static str {
    match key {
        "bl" | "dl" | "mtp" | "su" => "CMCD-Request",
        "br" | "d" | "ot" | "tb" => "CMCD-Object",
        "bs" => "CMCD-Status",
        _ => "CMCD-Session",
    }
}

fn kilo(bits: u64) -> u64 {
    bits / 1_000 + u64::from(bits % 1_000 >= 500)
}

fn hundreds(value: f64) -> u64 {
    ((value.max(0.) / 100.).round() as u64).saturating_mul(100)
}

// Names that an application chose are the only free texts.
fn quoted(name: &str) -> String {
    let mut quoted = String::from('"');
    for letter in name.chars().filter(|c| !c.is_control()).take(NAME) {
        if matches!(letter, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(letter);
    }
    quoted.push('"');
    quoted
}

// Everything but letters, digits and a few signs that no address gives a meaning.
fn escape(text: &str, to: &mut String) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            to.push(char::from(byte));
        } else {
            to.push('%');
            to.push(char::from(DIGITS[usize::from(byte >> 4)]));
            to.push(char::from(DIGITS[usize::from(byte & 15)]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(headers: bool) -> ClientData {
        ClientData {
            content: "a \"film\"".into(),
            session: "6e2fb550".into(),
            headers,
        }
    }

    fn segment() -> (Note, Moment) {
        let note = Note {
            object: Object::Video,
            bitrate: Some(3_200_400),
            top: Some(6_000_000),
            length: Some(Time::from_millis(4_004)),
        };
        let moment = Moment {
            live: Some(false),
            rate: 2.,
            ahead: Some(Time::from_millis(21_340)),
            starting: false,
            starved: true,
            speed: 25_412_000.,
        };
        (note, moment)
    }

    #[test]
    fn a_segment_tells_everything_in_its_address() {
        let (note, moment) = segment();
        let (address, headers) = data(false).apply("https://a.example/v/7.m4s", note, moment);
        assert!(headers.is_empty());
        let told = address
            .strip_prefix("https://a.example/v/7.m4s?CMCD=")
            .unwrap();
        assert_eq!(
            told,
            "bl%3D21300%2Cbr%3D3200%2Cbs%2Ccid%3D%22a%20%5C%22film%5C%22%22%2Cd%3D4004%2C\
             dl%3D10700%2Cmtp%3D25400%2Cot%3Dv%2Cpr%3D2%2Csid%3D%226e2fb550%22%2Cst%3Dv%2C\
             tb%3D6000"
        );
    }

    #[test]
    fn headers_keep_the_address_and_put_each_value_into_its_group() {
        let (note, moment) = segment();
        let (address, headers) = data(true).apply("https://a.example/7.m4s?a=b", note, moment);
        assert_eq!(address, "https://a.example/7.m4s?a=b");
        assert_eq!(
            headers,
            [
                ("CMCD-Request", "bl=21300,dl=10700,mtp=25400".to_string()),
                ("CMCD-Object", "br=3200,d=4004,ot=v,tb=6000".into()),
                ("CMCD-Status", "bs".into()),
                (
                    "CMCD-Session",
                    r#"cid="a \"film\"",pr=2,sid="6e2fb550",st=v"#.into()
                ),
            ]
        );
    }

    #[test]
    fn a_manifest_has_only_what_makes_sense_for_it() {
        let note = Note {
            object: Object::Manifest,
            bitrate: Some(1),
            ..Note::default()
        };
        let moment = Moment {
            starting: true,
            ..Moment::default()
        };
        let data = ClientData {
            session: "s".into(),
            ..ClientData::default()
        };
        let (address, _) = data.apply("https://a.example/live.M3U8?token=x%2By", note, moment);
        assert_eq!(
            address,
            "https://a.example/live.M3U8?token=x%2By&CMCD=ot%3Dm%2Csf%3Dh%2Csid%3D%22s%22%2Csu"
        );
        for (path, format) in [("a.mpd", "sf%3Dd"), ("a.ism/manifest", "sf%3Ds")] {
            let (address, _) = data.apply(path, note, moment);
            assert!(address.contains(format), "{address}");
        }
    }

    #[test]
    fn data_never_piles_up() {
        let (note, moment) = segment();
        let (once, _) = data(false).apply("https://a.example/l.m3u8?a=b&c", note, moment);
        let (twice, _) = data(false).apply(&once, note, moment);
        assert_eq!(once, twice);
        assert_eq!(without(&once), "https://a.example/l.m3u8?a=b&c");
        assert_eq!(without("x?CMCD=1"), "x");
        assert_eq!(without("x?CMCDs=1&y"), "x?CMCDs=1&y");
        assert_eq!(without("x"), "x");
    }

    #[test]
    fn odd_values_stay_out_or_harmless() {
        let note = Note {
            object: Object::Both,
            bitrate: Some(u64::MAX),
            top: Some(0),
            length: Some(Time::ZERO - Time::from_millis(5)),
        };
        let moment = Moment {
            rate: f64::NAN,
            ahead: Some(Time::ZERO - Time::from_millis(500)),
            speed: f64::INFINITY,
            ..Moment::default()
        };
        let data = ClientData {
            content: "é\n\u{0}".repeat(100),
            ..ClientData::default()
        };
        let (address, _) = data.apply("x", note, moment);
        assert!(address.contains("ot%3Dav") && !address.contains("%0A"));
        assert_eq!(address.matches("%C3%A9").count(), NAME);
        for absent in ["tb%3D", "d%3D-", "mtp%3D", "pr%3D"] {
            assert!(!address.contains(absent), "{absent}: {address}");
        }
    }
}
