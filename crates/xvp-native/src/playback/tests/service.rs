//! A streaming service that makes up its show as it is asked for it.

use super::{
    START,
    clip::{self, Lacks, Shape, bare, piece, setup},
    world::{Reply, ms},
};
use crate::playback::Fetch;
use cbc::{
    Encryptor,
    cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7},
};
use std::{fmt::Write as _, time::Duration};
use xvp_core::{fragment::Header, time::Time};

/// Where the sound is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Inside,
    Apart,
    None,
    /// There are no pictures.
    Alone,
}

/// A live service.
#[derive(Clone, Copy, Debug)]
pub struct Live {
    /// How many segments its list has.
    pub window: u64,
    /// When the show began.
    pub since: Duration,
    /// How long a part of a segment lasts, in milliseconds.
    pub part: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Service {
    pub transport: bool,
    /// What each segment of a transport stream leaves to those before it, by number.
    pub lacks: fn(u64) -> Lacks,
    /// Whether a transport stream has a header of its own.
    pub opening: bool,
    /// Sound that is not beside a picture has no container.
    pub bare: bool,
    /// Bytes in a picture of each quality.
    pub qualities: Vec<usize>,
    pub sound: Sound,
    /// The names of the languages that are apart.
    pub languages: Vec<&'static str>,
    /// Milliseconds in a segment, and how many there are.
    pub length: i64,
    pub count: u64,
    /// How many pieces with a list of their own a segment has.
    pub pieces: i64,
    /// Whether the last segment has only its first piece, whatever the lists say.
    pub cut: bool,
    pub live: Option<Live>,
    pub key: bool,
    /// Segments with which another recording begins.
    pub breaks: Vec<u64>,
    /// Whether there are subtitles with a line in every segment.
    pub texts: bool,
    /// Whether the pictures carry captions.
    pub captions: bool,
    /// Whether there is a list of single pictures for the timeline.
    pub frames: bool,
    /// Text at the end of the lists of media.
    pub more: String,
}

pub const KEY: [u8; 16] = *b"open sesame, now";
const VECTOR: u64 = 0xfeed;

impl Default for Service {
    fn default() -> Self {
        Self {
            transport: false,
            lacks: |_| Lacks::Nothing,
            opening: false,
            bare: false,
            qualities: vec![2_000],
            sound: Sound::Inside,
            languages: vec!["en"],
            length: 2_000,
            count: 15,
            pieces: 1,
            cut: false,
            live: None,
            key: false,
            breaks: Vec::new(),
            texts: false,
            captions: false,
            frames: false,
            more: String::new(),
        }
    }
}

/// A show of twelve seconds by its lists, whose media is over after nine.
pub fn short() -> Service {
    Service {
        length: 4_000,
        count: 3,
        pieces: 4,
        cut: true,
        ..Service::default()
    }
}

/// The hour in which the world begins, at its start.
const DATE: &str = "2026-12-24T04:";
const HOUR: i64 = 4 * 3_600_000;

impl Service {
    /// Where a segment is on the clock of its media, in milliseconds. A clock starts
    /// over with every recording.
    pub fn clock(&self, number: u64) -> i64 {
        let begun = self.breaks.iter().filter(|start| **start <= number);
        let recording = begun.clone().count() as i64;
        let first = begun.max().copied().unwrap_or(0);
        10_000 + 7_000 * recording + (number - first) as i64 * self.length
    }

    fn shape(&self, quality: usize) -> Shape {
        Shape {
            pictures: (self.sound != Sound::Alone).then(|| self.qualities[quality]),
            sound: matches!(self.sound, Sound::Inside | Sound::Alone),
            captions: self.captions,
            mark: quality as u8,
        }
    }

    /// What the sound of a language is made of.
    fn voice(language: usize) -> Shape {
        Shape {
            pictures: None,
            sound: true,
            captions: false,
            mark: 100 + language as u8,
        }
    }

    fn master(&self) -> String {
        let mut text = "#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n".to_owned();
        let codecs = match self.sound {
            Sound::Alone => "mp4a.40.2",
            Sound::None => "avc1.42c00a",
            _ => "avc1.42c00a,mp4a.40.2",
        };
        let mut group = String::new();
        if self.sound == Sound::Apart {
            group += ",AUDIO=\"a\"";
            for (at, language) in self.languages.iter().enumerate() {
                let default = if at == 0 { "YES" } else { "NO" };
                let _ = writeln!(
                    text,
                    "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"{language}\",\
                     LANGUAGE=\"{language}\",DEFAULT={default},AUTOSELECT=YES,\
                     URI=\"a{at}.m3u8\""
                );
            }
        }
        if self.texts {
            group += ",SUBTITLES=\"t\"";
            text += "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"t\",NAME=\"English\",\
                     LANGUAGE=\"en\",URI=\"t0.m3u8\"\n\
                     #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"t\",NAME=\"Deutsch\",\
                     LANGUAGE=\"de\",URI=\"t1.m3u8\"\n";
        }
        if self.captions {
            group += ",CLOSED-CAPTIONS=\"c\"";
            text += "#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID=\"c\",NAME=\"Captions\",\
                     LANGUAGE=\"en\",INSTREAM-ID=\"CC1\"\n\
                     #EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID=\"c\",NAME=\"Digital\",\
                     LANGUAGE=\"en\",INSTREAM-ID=\"SERVICE1\"\n";
        }
        if self.frames {
            text += "#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=90000,CODECS=\"avc1.42c00a\",\
                     RESOLUTION=640x360,URI=\"i0.m3u8\"\n";
        }
        for (at, size) in self.qualities.iter().enumerate() {
            let bandwidth = size * 25 * 8 + 80_000;
            let height = 360 * (at + 1);
            let width = height * 16 / 9;
            let size = if self.sound == Sound::Alone {
                String::new()
            } else {
                format!(",RESOLUTION={width}x{height}")
            };
            let _ = writeln!(
                text,
                "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth}{size},CODECS=\"{codecs}\"{group}\nv{at}.m3u8"
            );
        }
        text
    }

    /// Where the first picture of a segment is in its bytes.
    fn frame(&self, number: u64) -> (usize, usize) {
        let start = self.clock(number);
        let shape = Shape {
            sound: false,
            ..self.shape(0)
        };
        if self.transport {
            let lacks = (self.lacks)(number);
            let one = clip::transport_without(lacks, shape, start, start + 1000 / clip::RATE);
            return (0, one.len());
        }
        let bytes = piece(shape, start, start + self.length, true);
        let header = Header::read(&setup(shape)).unwrap();
        let first = header.samples(&bytes).unwrap()[0];
        (0, first.offset + first.size)
    }

    /// How many segments are complete at a time, and how many parts of the next one.
    fn done(&self, now: Duration) -> (u64, u64) {
        let Some(live) = self.live else {
            return (self.count, 0);
        };
        let elapsed = now.saturating_sub(live.since).as_millis() as i64;
        let whole = (elapsed / self.length) as u64;
        if whole >= self.count {
            return (self.count, 0);
        }
        let part = live.part.map_or(0, |part| elapsed % self.length / part);
        (whole, part as u64)
    }

    fn list(&self, name: &str, now: Duration) -> String {
        let (done, parts) = self.done(now);
        let window = self.live.map_or(self.count, |live| live.window);
        let first = done.saturating_sub(window);
        let target = self.length as u64 / 1000;
        let mut text = format!("#EXTM3U\n#EXT-X-VERSION:9\n#EXT-X-TARGETDURATION:{target}\n");
        let _ = writeln!(text, "#EXT-X-MEDIA-SEQUENCE:{first}");
        let passed = self.breaks.iter().filter(|at| **at < first).count();
        let _ = writeln!(text, "#EXT-X-DISCONTINUITY-SEQUENCE:{passed}");
        if self.live.is_none() {
            text += "#EXT-X-PLAYLIST-TYPE:VOD\n";
        }
        let part = self.live.and_then(|live| live.part);
        if let Some(part) = part {
            let part = part as f64 / 1000.0;
            let back = part * 3.0;
            let _ = writeln!(text, "#EXT-X-PART-INF:PART-TARGET={part}");
            let _ = writeln!(
                text,
                "#EXT-X-SERVER-CONTROL:PART-HOLD-BACK={back},CAN-BLOCK-RELOAD=NO"
            );
        }
        if self.key {
            text += "#EXT-X-KEY:METHOD=AES-128,URI=\"key\"";
            if !self.transport {
                // The setup has no number to start with.
                let _ = write!(text, ",IV=0x{VECTOR:032x}");
            }
            text += "\n";
        }
        if name.starts_with('i') {
            text += "#EXT-X-I-FRAMES-ONLY\n";
        }
        if (!self.transport || self.opening) && !name.starts_with('t') {
            let _ = writeln!(text, "#EXT-X-MAP:URI=\"{name}/init.mp4\"");
        }
        let kind = match (&name[..1], self.transport) {
            ("t", _) => "vtt",
            (_, true) => "ts",
            _ => "m4s",
        };
        let seconds = self.length as f64 / 1000.0;
        let list = |text: &mut String, number: u64, count: u64| {
            for index in 0..count {
                let last = (index as i64 + 1) * part.unwrap_or_default() <= self.length;
                assert!(last);
                let first = if index == 0 { ",INDEPENDENT=YES" } else { "" };
                let length = part.unwrap_or_default() as f64 / 1000.0;
                let _ = writeln!(
                    text,
                    "#EXT-X-PART:DURATION={length},URI=\"{name}/{number}.{index}.m4s\"{first}"
                );
            }
        };
        for number in first..done {
            if self.breaks.contains(&number) {
                text += "#EXT-X-DISCONTINUITY\n";
            }
            if self.live.is_some() || self.more.contains("START-DATE") {
                let at = number * self.length as u64;
                let (minutes, seconds) = (at / 60_000, at % 60_000);
                let (seconds, rest) = (seconds / 1000, seconds % 1000);
                let _ = writeln!(
                    text,
                    "#EXT-X-PROGRAM-DATE-TIME:{DATE}{minutes:02}:{seconds:02}.{rest:03}Z"
                );
            }
            if let Some(part) = part.filter(|_| number + 3 > done) {
                list(&mut text, number, (self.length / part) as u64);
            }
            let _ = writeln!(text, "#EXTINF:{seconds},");
            if name.starts_with('i') {
                let (offset, size) = self.frame(number);
                let _ = writeln!(text, "#EXT-X-BYTERANGE:{size}@{offset}");
            }
            let _ = writeln!(text, "{name}/{number}.{kind}");
        }
        list(&mut text, done, parts);
        if done == self.count {
            text += "#EXT-X-ENDLIST\n";
        }
        text + &self.more
    }

    /// The media of one address, or none if it does not exist yet.
    fn media(&self, name: &str, file: &str, now: Duration) -> Option<Vec<u8>> {
        if name.starts_with('t') {
            let number = file.split('.').next()?.parse().ok()?;
            let (done, _) = self.done(now);
            let start = self.clock(number);
            // The clock of the text starts with the segment.
            let ticks = start * 90;
            let line = if name == "t1" { "Zeile" } else { "Line" };
            let text = format!(
                "WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:{ticks},LOCAL:00:00:00.000\n\n\
                 00:00:00.500 --> 00:00:01.500\n{line} {number}\n"
            );
            return (number < done).then(|| text.into_bytes());
        }
        let at = name[1..].parse().ok()?;
        let shape = match &name[..1] {
            "a" => Self::voice(at),
            "i" => Shape {
                sound: false,
                ..self.shape(at)
            },
            _ => self.shape(at),
        };
        if file == "init.mp4" {
            let setup = if self.opening {
                clip::opening(shape)
            } else {
                setup(shape)
            };
            return Some(if self.key {
                lock(&setup, &KEY, VECTOR)
            } else {
                setup
            });
        }
        let mut names = file.split('.');
        let number = names.next()?.parse().ok()?;
        let part = names.next().and_then(|part| part.parse::<i64>().ok());
        let (done, parts) = self.done(now);
        let start = self.clock(number);
        let bytes = if let Some(part) = part {
            if number > done || (number == done && part as u64 >= parts) {
                return None;
            }
            let length = self.live?.part?;
            let from = start + part * length;
            piece(shape, from, from + length, part == 0)
        } else if number >= done {
            return None;
        } else if self.bare && shape.pictures.is_none() {
            bare(shape, start, start + self.length)
        } else if self.transport {
            let lacks = (self.lacks)(number);
            clip::transport_without(lacks, shape, start, start + self.length)
        } else {
            let length = self.length / self.pieces;
            let piece = |n| piece(shape, start + n * length, start + (n + 1) * length, n == 0);
            let is_cut = self.cut && number + 1 == self.count;
            let count = if is_cut { 1 } else { self.pieces };
            (0..count).flat_map(piece).collect()
        };
        Some(if self.key {
            let start = if self.transport { number } else { VECTOR };
            lock(&bytes, &KEY, start)
        } else {
            bytes
        })
    }

    pub fn answer(&self, fetch: &Fetch, now: Duration) -> Reply {
        let path = fetch.address.split(".test/").nth(1).unwrap_or_default();
        let path = path.split('?').next().unwrap_or_default();
        if path == "main.mpd" {
            return Reply::ok(self.presentation().into_bytes());
        }
        if path == "main.m3u8" {
            return Reply::ok(self.master().into_bytes());
        }
        if path == "key" {
            return Reply::ok(KEY.to_vec());
        }
        if let Some(name) = path.strip_suffix(".m3u8") {
            return Reply::ok(self.list(name, now).into_bytes());
        }
        if let Some(reply) = self.growing(path, now) {
            return reply;
        }
        let media = path.split_once('/');
        let media = media.and_then(|(name, file)| self.media(name, file, now));
        let Some(mut media) = media else {
            return Reply::status(404);
        };
        if let Some((first, last)) = fetch.range {
            media = media[first as usize..=last as usize].to_vec();
            return Reply {
                status: 206,
                ..Reply::ok(media)
            };
        }
        Reply::ok(media)
    }

    /// The same as DASH.
    fn presentation(&self) -> String {
        let seconds = |time: i64| time as f64 / 1000.0;
        let begin = self.clock(0);
        let mut offset = String::new();
        let mut text = "<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" ".to_owned();
        if let Some(live) = self.live {
            // The show can begin before the hour does.
            let age = START.saturating_sub(live.since).as_millis() as i64;
            let day = HOUR - age;
            let (hour, rest) = (day / 3_600_000, day % 3_600_000);
            let (minute, second) = (rest / 60_000, seconds(rest % 60_000));
            let window = seconds(live.window as i64 * self.length);
            let _ = write!(
                text,
                "type=\"dynamic\" minimumUpdatePeriod=\"PT2S\" timeShiftBufferDepth=\"PT{window}S\" \
                 availabilityStartTime=\"2026-12-24T{hour:02}:{minute:02}:{second:06.3}Z\">"
            );
            if let Some(part) = live.part {
                let early = seconds(self.length - part);
                offset = format!(
                    "availabilityTimeOffset=\"{early}\" availabilityTimeComplete=\"false\""
                );
                text += "<ServiceDescription id=\"0\"><Latency target=\"3000\"/>\
                         </ServiceDescription>";
            }
        } else {
            let length = self.duration().as_seconds();
            let _ = write!(
                text,
                "type=\"static\" mediaPresentationDuration=\"PT{length}S\">"
            );
        }
        text += "<Period id=\"p\" start=\"PT0S\">";
        let length = self.length;
        let template = format!(
            "<SegmentTemplate timescale=\"1000\" duration=\"{length}\" startNumber=\"0\" \
             presentationTimeOffset=\"{begin}\" initialization=\"$RepresentationID$/init.mp4\" \
             media=\"$RepresentationID$/$Number$.m4s\" {offset}/>"
        );
        if self.sound != Sound::Alone {
            let _ = write!(
                text,
                "<AdaptationSet contentType=\"video\" mimeType=\"video/mp4\" \
                 segmentAlignment=\"true\" startWithSAP=\"1\">{template}"
            );
            for (at, size) in self.qualities.iter().enumerate() {
                let bandwidth = size * 25 * 8 + 80_000;
                let height = 360 * (at + 1);
                let width = height * 16 / 9;
                let _ = write!(
                    text,
                    "<Representation id=\"v{at}\" codecs=\"avc1.42c00a\" \
                     bandwidth=\"{bandwidth}\" width=\"{width}\" height=\"{height}\"/>"
                );
            }
            text += "</AdaptationSet>";
        }
        let _ = write!(
            text,
            "<AdaptationSet contentType=\"audio\" mimeType=\"audio/mp4\" \
             lang=\"en\" segmentAlignment=\"true\" startWithSAP=\"1\">{template}\
             <Representation id=\"a0\" codecs=\"mp4a.40.2\" bandwidth=\"80000\" \
             audioSamplingRate=\"48000\"/></AdaptationSet></Period></MPD>"
        );
        text
    }

    /// A segment that is still being recorded arrives as fast as that.
    fn growing(&self, path: &str, now: Duration) -> Option<Reply> {
        let live = self.live?;
        let length = live.part?;
        let (name, file) = path.split_once('/')?;
        let number: u64 = file.strip_suffix(".m4s")?.parse().ok()?;
        let at = name[1..].parse().ok()?;
        let shape = match &name[..1] {
            "a" => Self::voice(at),
            _ => self.shape(at),
        };
        let begun = live.since + Duration::from_millis(number * self.length as u64);
        let mut reply = Reply::ok(Vec::new());
        for part in 0..self.length / length {
            let from = self.clock(number) + part * length;
            reply
                .body
                .extend(piece(shape, from, from + length, part == 0));
            let ready = begun + Duration::from_millis(((part + 1) * length) as u64);
            reply.grows.push((ready, reply.body.len()));
        }
        // Before there is anything of it, there is no answer.
        (now >= reply.grows[0].0).then_some(reply)
    }

    /// How long all of it plays.
    pub fn duration(&self) -> Time {
        ms(self.count as i64 * self.length)
    }
}

/// Encrypt a segment with its number for a start.
pub fn lock(bytes: &[u8], key: &[u8; 16], number: u64) -> Vec<u8> {
    let iv = u128::from(number).to_be_bytes();
    let mut locked = bytes.to_vec();
    locked.resize(bytes.len() + 16, 0);
    let closer = Encryptor::<aes::Aes128>::new(key.into(), &iv.into());
    let size = closer.encrypt_padded::<Pkcs7>(&mut locked, bytes.len());
    let size = size.unwrap().len();
    locked.truncate(size);
    locked
}
