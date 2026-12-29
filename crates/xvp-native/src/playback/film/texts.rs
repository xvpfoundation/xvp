//! The subtitles inside of a film.

use super::{reads::Reads, reel::Reel, unpack::unpack};
use crate::playback::{
    Packet,
    source::{Act, Outbox},
};
use std::borrow::Cow;
use xvp_core::{
    captions::{
        self, Cue,
        ass::Script,
        broadcast::{FileCaptions, Service},
        pictures::Pictures,
        teletext,
    },
    file::{File, Packing},
    time::Time,
};

/// The most subtitles to remember, and their size in bytes.
pub const MANY: usize = 2048;
pub const LARGE: usize = 2 * 1024 * 1024;
/// Pictures take more. So many bytes of them can wait for their time, and then nothing more
/// is read in advance.
const LARGE_PICTURES: usize = 8 * 1024 * 1024;
const WAITING_PICTURES: usize = 4 * 1024 * 1024;
/// How many packets with pictures to read before others have their turn.
const TURN: usize = 8;
/// How long after its end a subtitle can go. A viewer who steps back sees it again.
const BEHIND: Time = Time::from_millis(30_000);
/// Who shows a picture without an end hears this long in advance that it goes on.
const NOTICE: Time = Time::from_millis(5_000);
/// How long before a moment to begin. A clock that stands still can be a little before the
/// place where it was, and nothing would be known there.
const EARLIER: Time = Time::from_millis(500);

/// Where to begin to read for a moment.
pub fn beginning(at: Time) -> Time {
    (at - EARLIER).max(Time::ZERO)
}

/// The track that the viewer chose.
pub struct Texts {
    /// Position in the offer.
    pub choice: usize,
    pub reel: Reel,
    /// Reads the subtitles if they are pictures.
    pictures: Option<Pictures>,
    script: Option<Script>,
    pages: Pages,
    /// From where on every subtitle is here.
    from: Time,
    /// Until where the others know what there is.
    told: Time,
    cues: Vec<Cue>,
}

impl Texts {
    pub fn new(choice: usize, reel: Reel, from: Time, pictures: Option<Pictures>) -> Self {
        Self {
            choice,
            reel,
            pictures,
            script: None,
            pages: Pages::default(),
            from,
            told: from,
            cues: Vec::new(),
        }
    }

    /// Go to another moment. What is here stays, if that is close enough.
    pub fn seek(&mut self, file: &File, to: Time, length: Time) {
        let to = to.max(Time::ZERO);
        if to < self.from || to > self.reel.reached() {
            let from = beginning(to);
            self.reel.restart(file, from, length, None);
            (self.from, self.told) = (from, from);
            self.cues.clear();
            self.pages = Pages::default();
            if let Some(pictures) = &mut self.pictures {
                pictures.restart();
            }
        }
    }

    /// Read the subtitles until a moment, as far as they are here. The whole list, if
    /// there are new ones.
    pub fn read(
        &mut self,
        file: &File,
        reads: &mut Reads,
        until: Time,
        at: Time,
        second: bool,
        out: &mut Outbox,
    ) -> Option<Act> {
        self.reel.look(file, reads, until);
        let mut news = false;
        let mut turn = 0;
        while self.reel.reached() < until && !self.is_full(at) {
            if self.pictures.is_some() && turn == TURN {
                self.reel.busy = true;
                break;
            }
            let Some(packet) = self.reel.take(reads, out) else {
                break;
            };
            news |= self.add(&packet).unwrap_or(false);
            turn += 1;
        }
        let known = self.reel.reached().min(until).max(self.from);
        // It is on the screen for as long as nobody says that it goes.
        let is_open = |cue: &Cue| cue.end == f64::INFINITY;
        let goes_on = known > self.told && self.told < at + NOTICE;
        if !news && !(goes_on && self.cues.iter().any(is_open)) {
            return None;
        }
        let old = (at - BEHIND).as_seconds();
        self.cues.retain(|cue| cue.end > old);
        self.from = self.from.max(at - BEHIND);
        self.reel.release(at - BEHIND);
        self.trim(at);
        // A subtitle stays to its end, even if nobody knows yet what comes with it.
        let ends = self
            .cues
            .iter()
            .filter_map(|cue| Time::from_seconds(cue.end));
        self.told = ends.fold(known, Time::max);
        Some(Act::Cues {
            second,
            from: self.from,
            until: self.told,
            cues: Some(self.cues.clone()),
        })
    }

    /// Read a packet. Tells whether the list is another one now.
    fn add(&mut self, packet: &Packet) -> Option<bool> {
        let data = unwrap(packet)?;
        if let Some(pictures) = &mut self.pictures {
            let (start, duration) = (packet.present, packet.duration);
            return Some(pictures.read(&data, start, duration, &mut self.cues));
        }
        if let Some(changed) = self.pages.read(packet, &data, false, &mut self.cues) {
            return Some(changed);
        }
        let script = self.script.get_or_insert_with(|| script(packet));
        self.cues.push(read(packet, &data, script)?);
        Some(true)
    }

    /// Whether so many pictures wait for their time that others have to wait as well.
    fn is_full(&self, at: Time) -> bool {
        let at = at.as_seconds();
        let coming = self.cues.iter().rev().take_while(|cue| cue.start > at);
        self.pictures.is_some() && coming.map(size).sum::<usize>() > WAITING_PICTURES
    }

    /// Forget the oldest ones if there are too many.
    fn trim(&mut self, at: Time) {
        let is_over = |cue: &Cue| cue.end <= at.as_seconds();
        let mut total = 0;
        let fits = |cue: &&Cue| {
            total += size(cue);
            if self.pictures.is_some() {
                total <= LARGE_PICTURES || !is_over(cue)
            } else {
                total <= LARGE
            }
        };
        let count = self.cues.iter().rev().take(MANY).take_while(fits).count();
        for cue in self.cues.drain(..self.cues.len() - count) {
            // Who goes back to there has to read them again.
            let end = Time::from_seconds(cue.end).unwrap_or_default();
            self.from = self.from.max(end.min(at));
        }
    }
}

/// Unlike a line of timed text, a page can change over several packets.
#[derive(Default)]
pub(super) struct Pages {
    page: Option<Box<teletext::Decoder>>,
    line21: Option<Box<FileCaptions>>,
}

impl Pages {
    pub fn read(
        &mut self,
        packet: &Packet,
        data: &[u8],
        unpacked: bool,
        cues: &mut Vec<Cue>,
    ) -> Option<bool> {
        let track = &packet.format.track;
        let at = packet.present.as_seconds();
        match track.codec {
            "eia_608" => {
                let cc = self.line21.get_or_insert_with(Default::default);
                cc.push(
                    if unpacked { "a53_608" } else { track.codec },
                    &[],
                    data,
                    at,
                );
                if !cc.advance(f64::INFINITY) {
                    return Some(false);
                }
                *cues = cc.cues(Service::Analog(1));
                Some(true)
            }
            "dvb_teletext" => {
                let page = self
                    .page
                    .get_or_insert_with(|| Box::new(teletext::Decoder::new(&track.config)));
                Some(teletext(page, data, at, cues))
            }
            _ => None,
        }
    }
}

// Successive packets can add lines to a page that is already on screen.
fn teletext(page: &mut teletext::Decoder, data: &[u8], at: f64, cues: &mut Vec<Cue>) -> bool {
    let closed = page.push(data, at);
    let next = page.current(f64::INFINITY);
    let open = cues.last().filter(|cue| cue.end == f64::INFINITY);
    if closed.is_none() && open == next.as_ref() {
        return false;
    }
    if open.is_some() {
        cues.pop();
    }
    cues.extend(closed);
    cues.extend(next);
    true
}

/// Bytes in memory.
pub fn size(cue: &Cue) -> usize {
    cue.text.len() + cue.picture.as_ref().map_or(0, |picture| picture.size())
}

/// What the file has packed. None if it makes no sense.
pub fn unwrap(packet: &Packet) -> Option<Cow<'_, [u8]>> {
    let data = packet.data.bytes()?;
    Some(match &packet.format.track.packing {
        // The reel has taken off what lies between the pieces of a broadcast.
        Packing::Plain | Packing::Transport(_) => data.into(),
        Packing::Prefix(prefix) => [prefix, data].concat().into(),
        Packing::Lines(lines) => {
            let mut rest = data;
            for _ in 0..*lines {
                let end = rest.iter().position(|byte| *byte == b'\n')?;
                rest = &rest[end + 1..];
            }
            rest.into()
        }
        Packing::Zlib => unpack(data, LARGE)?.into(),
        Packing::Latm => return None,
    })
}

/// Read one subtitle that is a text. None for one that says nothing or that makes no sense.
pub fn cue(packet: &Packet) -> Option<Cue> {
    read(packet, &unwrap(packet)?, &script(packet))
}

fn script(packet: &Packet) -> Script {
    let track = &packet.format.track;
    if matches!(track.codec, "ass" | "ssa")
        && track.config.len() <= 256 * 1024
        && let Ok(header) = std::str::from_utf8(&track.config)
    {
        return Script::parse(header);
    }
    Script::default()
}

fn read(packet: &Packet, data: &[u8], script: &Script) -> Option<Cue> {
    if packet.duration <= Time::ZERO {
        return None;
    }
    let start = packet.present.as_seconds();
    let end = (packet.present + packet.duration).as_seconds();
    let track = &packet.format.track;
    let (mut cue, _) = captions::sample(track.codec, data, script, start, end)?;
    if track.codec == "webvtt" && track.packing == Packing::Lines(2) {
        let settings = packet.data.bytes()?.split(|b| *b == b'\n').nth(1)?;
        if let Ok(line) = std::str::from_utf8(settings) {
            cue.placement = captions::webvtt_placement(line).or(cue.placement);
        }
    }
    (!cue.text.is_empty()).then_some(cue)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{Format, Lane, Piece, testing};
    use std::sync::Arc;
    use xvp_core::file::Track;

    /// What a viewer reads of a packet that lasts from the second second to the fourth.
    fn text(codec: &'static str, packing: Packing, data: &[u8]) -> Option<String> {
        Some(shown(codec, packing, data)?.text)
    }

    fn shown(codec: &'static str, packing: Packing, data: &[u8]) -> Option<Cue> {
        let track = Track {
            codec,
            packing,
            ..testing::format(1, Lane::Sound).track.clone()
        };
        let format = Arc::new(Format { number: 1, track });
        let time = Time::from_millis(2_000);
        let packet = Packet {
            data: Piece::all(data.to_vec()),
            ..testing::packet(&format, time, time, true)
        };
        let shown = cue(&packet)?;
        assert_eq!((shown.start, shown.end), (2., 4.));
        let still = Packet {
            duration: Time::ZERO,
            ..packet
        };
        assert_eq!(cue(&still), None);
        Some(shown)
    }

    #[test]
    fn teletext_shows_a_page_before_its_end_arrives() {
        let mut pages = Pages::default();
        let mut cues = Vec::new();
        let mut format = testing::format(1, Lane::Sound);
        let track = &mut Arc::make_mut(&mut format).track;
        track.codec = "dvb_teletext";
        track.config = vec![0, 0x88];
        let mut push = |data: &[u8], at, cues: &mut Vec<Cue>| {
            let packet = testing::packet(&format, Time::from_millis(at), Time::ZERO, true);
            pages.read(&packet, data, false, cues).unwrap()
        };
        let mut header = vec![
            0x10, 3, 44, 0x20, 0xe4, 0xa8, 0xa8, 0x0b, 0x0b, 0xa8, 0x0b, 0xa8, 0x0b, 0xa8, 0xa8,
        ];
        header.resize(47, 4);
        let mut line = vec![
            0x10, 3, 44, 0x21, 0xe4, 0x0b, 0xa8, 0xd0, 0xd0, 0x83, 0x51, 0x51,
        ];
        line.resize(47, 4);
        assert!(!push(&header, 2000, &mut cues));
        assert!(push(&line, 2100, &mut cues));
        assert_eq!((&*cues[0].text, cues[0].end), ("A", f64::INFINITY));
        assert!(!push(&line, 2200, &mut cues));
        assert!(push(&header, 4000, &mut cues));
        assert_eq!(cues.len(), 1);
        assert_eq!((cues[0].start, cues[0].end), (2., 4.));
    }

    #[test]
    fn webvtt_keeps_its_place_in_a_film() {
        let read = |data: &[u8]| shown("webvtt", Packing::Lines(2), data).unwrap();
        let outside =
            captions::parse("WEBVTT\n\n00:02.000 --> 00:04.000 line:0 align:left\nOne").unwrap();
        assert_eq!(read(b"name\nline:0 align:left\nOne"), outside[0]);
        assert_eq!(read(b"\n\nOne"), read(b"name\nline:bad\nOne"));
    }

    #[test]
    fn a_subtitle_is_read_however_the_file_packs_it() {
        let hello = Some("Hello, world".to_owned());
        let prefix = || Packing::Prefix(b"Hel".to_vec());
        // "0,0,Default,,0,0,0,,{\\i1}Hello,{\\i0} world" in a zlib stream.
        let packed = b"\x78\xda\x33\xd0\x31\xd0\x71\x49\x4d\x4b\x2c\xcd\x29\xd1\x01\x32\x41\x50\xa7\x3a\x26\xd3\xb0\xd6\x23\x35\x27\x27\x1f\xc4\x34\xa8\x55\x28\xcf\x2f\xca\x49\x01\x00\x07\x47\x0d\x59";
        let event = b"0,0,Default,,0,0,0,,{\\i1}Hello,{\\i0} world";
        for (codec, packing, data) in [
            ("subrip", Packing::Plain, &b"Hello, world"[..]),
            (
                "mov_text",
                Packing::Plain,
                b"\0\x0cHello, world\0\0\0\x08styl",
            ),
            ("subrip", prefix(), b"lo, world"),
            ("webvtt", Packing::Lines(2), b"\nalign:left\nHello, world"),
            ("ass", Packing::Plain, event),
            ("ass", Packing::Zlib, packed),
        ] {
            assert_eq!(text(codec, packing, data), hello, "{codec}");
        }
        for (codec, packing, data) in [
            ("subrip", Packing::Plain, &b""[..]),
            ("subrip", Packing::Plain, b"\xff\xfe"),
            ("mov_text", Packing::Plain, b"\0\x0dHello, world"),
            ("webvtt", Packing::Lines(2), b"\nHello, world"),
            ("ass", Packing::Zlib, event),
            ("ass", Packing::Zlib, &packed[..packed.len() - 1]),
        ] {
            assert_eq!(text(codec, packing, data), None, "{codec}");
        }
    }
}
