//! Streamed MP4: a header, and then segments that list their own samples.
//!
//! With a [`Header`], [`Header::samples`] finds every encoded picture and block of sound
//! in a segment, for a host that has decoders and no parser. A browser has a parser and
//! gets the segment as it is. Both need the time at which a segment starts, and
//! [`Clock`] tells it to both in the same way.
//!
//! Nothing here looks into compressed media, only at the boxes around it.

use crate::adaptive::cmaf::{self, Chunks};
use crate::file::movie::{
    self, Boxes, Run, Share, Streamed, Usual, child, decode_time, original, place, word,
};
use crate::file::{Kind, Track};
use crate::media::video_codec;
use crate::time::{Time, Timescale};
use std::{borrow::Cow, ops::Range};

/// Samples in the fragments of one segment: six hours of sound in one piece.
const MAX_SAMPLES: u32 = 1 << 20;
/// More tracks than any header has.
const MAX_TRACKS: usize = 64;

/// What the header of streamed MP4 describes: the `moov` box of a setup, or of a segment
/// that brings its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    mime: String,
    clock: Clock,
    tracks: Vec<Track>,
    protected: bool,
    strips: Vec<Strip>,
    /// What samples can leave out, by the number of their track.
    usual: Vec<(u32, Usual)>,
}

/// What the samples of one track have in common.
#[derive(Clone, Debug, PartialEq)]
struct Strip {
    id: u32,
    scale: Timescale,
    /// What to subtract from the clock of the media to present it, in ticks.
    shift: i64,
    /// Where its descriptions are in [`Header::tracks`].
    places: Range<usize>,
}

/// One encoded picture or block of sound in a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Position in [`Header::tracks`].
    pub track: usize,
    /// Where it starts in the segment.
    pub offset: usize,
    /// Length in bytes, never zero.
    pub size: usize,
    /// When to decode it, on the clock of the media.
    pub decode: Time,
    /// When to present it, on the clock of the media. An edit in the header can make that
    /// earlier than [`Sample::decode`].
    pub present: Time,
    /// How long it lasts.
    pub duration: Time,
    /// Whether decoding can start here.
    pub key: bool,
}

impl Header {
    /// Read a setup, or a segment that brings its own. None if it is incomplete or
    /// damaged, or if nobody here knows the codec of any track.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let moov = child(bytes, b"moov")?;
        let scale = child(moov, b"mvhd").and_then(movie::clock);
        let scale = scale.map_or(0, |(scale, _)| scale);
        let mut summary = Summary::default();
        let mut tracks = Vec::new();
        let mut strips = Vec::new();
        let (mut known, mut protected) = (false, false);
        for trak in traks(moov) {
            let Some(outline) = Outline::read(trak)? else {
                continue;
            };
            if strips.len() == MAX_TRACKS {
                return None;
            }
            let mut streamed = Streamed::read(trak, scale)?;
            let first = streamed.tracks.first()?;
            let codec = outline.codec().unwrap_or_else(|| outline.other(first));
            summary.add(&outline, codec)?;
            strips.push(Strip {
                id: streamed.id,
                scale: Timescale::new(first.scale)?,
                shift: streamed.shift,
                places: tracks.len()..tracks.len() + streamed.tracks.len(),
            });
            tracks.append(&mut streamed.tracks);
            known |= streamed.known;
            protected |= streamed.locked;
        }
        let trex = Boxes(child(moov, b"mvex").unwrap_or_default())
            .filter(|(name, _)| *name == b"trex")
            .take(MAX_TRACKS);
        let usual = trex.map(|(_, trex)| Usual::read(trex));
        let usual = usual.collect::<Option<_>>()?;
        let (mime, clock) = summary.finish()?;
        known.then_some(Self {
            mime,
            clock,
            tracks,
            protected,
            strips,
            usual,
        })
    }

    /// MIME type with the codecs of all tracks. A codec that is not known here is in it by
    /// the name that the media gives it.
    pub fn mime(&self) -> &str {
        &self.mime
    }

    /// The clock by which a segment is placed: the one of the picture, or of the first
    /// sound without one.
    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// The tracks with pictures or sound, in the order of the header. One that changes how
    /// it is encoded has several descriptions, and is in the list once for each. A codec
    /// that is not known here is an empty name, or one that says why nothing plays it.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Where [`Header::tracks`] has all descriptions of the same track. A segment can go on
    /// with another one of them at any key picture.
    pub fn descriptions(&self, track: usize) -> Range<usize> {
        let mut places = self.strips.iter().map(|strip| strip.places.clone());
        let same = places.find(|places| places.contains(&track));
        same.unwrap_or(track..track)
    }

    /// Whether a track is encrypted, at least in parts. Then only a player with a licence
    /// can decode the samples.
    pub fn is_protected(&self) -> bool {
        self.protected
    }

    /// Every sample of every fragment in a segment, in the order of the segment. None if
    /// it is damaged, or if bytes of a sample are missing. Tracks can be missing, and so
    /// can a picture at which decoding could start.
    pub fn samples(&self, media: &[u8]) -> Option<Vec<Sample>> {
        self.samples_up_to(media, MAX_SAMPLES)
    }

    /// Reject a run before allocating more packets than the decoder can stage.
    pub fn samples_up_to(&self, media: &[u8], limit: u32) -> Option<Vec<Sample>> {
        let (samples, rest) = self.walk(media, media.len() as u64, limit.min(MAX_SAMPLES))?;
        rest.is_empty().then_some(samples)
    }

    /// Every sample that the beginning of a segment lists, in the order of the segment.
    /// Bytes of the samples can be missing, but only at the end. None if it is damaged, or
    /// if it ends inside anything but samples.
    pub fn listed(&self, media: &[u8]) -> Option<Vec<Sample>> {
        let (samples, rest) = self.walk(media, u64::from(u32::MAX), MAX_SAMPLES)?;
        let whole = rest.is_empty() || rest.get(4..8) == Some(b"mdat");
        whole.then_some(samples)
    }

    /// The samples of a segment of this size, and what follows the last complete box.
    fn walk<'a>(&self, media: &'a [u8], size: u64, left: u32) -> Option<(Vec<Sample>, &'a [u8])> {
        let mut walk = Walk {
            header: self,
            size,
            left,
            next: vec![None; self.strips.len()],
            samples: Vec::new(),
        };
        let mut boxes = Boxes(media);
        loop {
            let start = media.len() - boxes.0.len();
            match boxes.next() {
                Some((b"moof", moof)) => walk.fragment(moof, start as u64)?,
                Some(_) => {}
                None => return Some((walk.samples, boxes.0)),
            }
        }
    }

    fn usual(&self, track: u32) -> Usual {
        let known = self.usual.iter().find(|(id, _)| *id == track);
        known.map_or_else(Usual::default, |(_, usual)| *usual)
    }
}

/// A walk through the fragments of one segment.
struct Walk<'a> {
    header: &'a Header,
    /// Length of the segment.
    size: u64,
    /// How many samples it can still have.
    left: u32,
    /// Decoding time of the next sample of each track, in ticks.
    next: Vec<Option<i64>>,
    samples: Vec<Sample>,
}

impl Walk<'_> {
    /// Take the samples of a `moof` box that begins at `start`.
    fn fragment(&mut self, moof: &[u8], start: u64) -> Option<()> {
        let mut end = start;
        for (name, traf) in Boxes(moof) {
            if name != b"traf" {
                continue;
            }
            let share = Share::read(traf, start, end, |id| Some(self.header.usual(id)))?;
            let strips = &self.header.strips;
            let strip = strips.iter().position(|strip| strip.id == share.track);
            if let (Some(index), Some(tfdt)) = (strip, child(traf, b"tfdt")) {
                let ticks = i64::try_from(decode_time(tfdt)?).ok();
                // Later than any clock, and additions still fit.
                self.next[index] = Some(ticks.filter(|&ticks| ticks < 1 << 62)?);
            }
            end = share.base;
            for (name, body) in Boxes(traf) {
                if name == b"trun" {
                    let mut run = Run::read(body, &share, end, &mut self.left)?;
                    match strip {
                        Some(index) => self.run(&mut run, index, share.usual.description)?,
                        // Text is of no use here, and still moves what follows it.
                        None => run.by_ref().for_each(drop),
                    }
                    end = run.end();
                }
            }
            Boxes(traf).complete().then_some(())?;
        }
        Boxes(moof).complete().then_some(())
    }

    fn run(&mut self, run: &mut Run<'_>, index: usize, description: u32) -> Option<()> {
        let strip = &self.header.strips[index];
        // Browsers take the first one if there is none with this number.
        let mut places = strip.places.clone();
        let track = places.nth((description as usize).saturating_sub(1));
        let track = track.unwrap_or(strip.places.start);
        let sound = self.header.tracks[track].kind == Kind::Audio;
        let mut decode = self.next[index]?;
        for row in run {
            if row.end > self.size {
                return None;
            }
            let present = decode + i64::from(row.offset) - strip.shift;
            let start = strip.scale.time(present);
            // Only a duration, which decoders do not want to see.
            if row.size > 0 {
                self.samples.push(Sample {
                    track,
                    offset: row.end as usize - row.size as usize,
                    size: row.size as usize,
                    decode: strip.scale.time(decode),
                    present: start,
                    duration: strip.scale.time(present + i64::from(row.duration)) - start,
                    // Every block of sound stands alone.
                    key: sound || row.key,
                });
            }
            decode += i64::from(row.duration);
        }
        self.next[index] = Some(decode);
        Some(())
    }
}

fn traks(moov: &[u8]) -> impl Iterator<Item = &[u8]> {
    Boxes(moov)
        .filter(|(name, _)| *name == b"trak")
        .map(|(_, trak)| trak)
}

/// The parts of a track that its name and its clock are in.
struct Outline<'a> {
    picture: bool,
    trak: &'a [u8],
    mdia: &'a [u8],
    /// The first description of its samples, by its name before any encryption.
    name: &'a [u8; 4],
    entry: &'a [u8],
}

impl<'a> Outline<'a> {
    /// None if the track is damaged, and nothing within if it has no pictures or sound.
    fn read(trak: &'a [u8]) -> Option<Option<Self>> {
        let mdia = child(trak, b"mdia")?;
        let handler = child(mdia, b"hdlr")?.get(8..12)?;
        if !matches!(handler, b"vide" | b"soun") {
            return Some(None);
        }
        let stsd = child(child(child(mdia, b"minf")?, b"stbl")?, b"stsd")?;
        let (name, entry) = Boxes(stsd.get(8..)?).next()?;
        let name = match name {
            b"encv" => original(entry.get(78..)?)?,
            b"enca" => original(entry.get(28..)?)?,
            _ => name,
        };
        Some(Some(Self {
            picture: handler == b"vide",
            trak,
            mdia,
            name,
            entry,
        }))
    }

    /// The codec by the name that browsers know, if they play it from a segment.
    fn codec(&self) -> Option<String> {
        let config = |name| child(self.entry.get(78..)?, name);
        match self.name {
            b"avc1" | b"avc3" => video_codec("h264", 0, 0, config(b"avcC")?),
            b"hvc1" | b"hev1" => video_codec("hevc", 0, 0, config(b"hvcC")?),
            b"av01" => video_codec("av1", 0, 0, config(b"av1C")?),
            b"vp09" => video_codec("vp9", 0, 0, &[]),
            b"mp4a" => Some("mp4a.40.2".into()),
            b"ac-3" | b"ec-3" | b"Opus" => {
                Some(std::str::from_utf8(self.name).ok()?.to_ascii_lowercase())
            }
            _ => None,
        }
    }

    /// The codec by the name that others know.
    fn other(&self, track: &Track) -> String {
        match self.name {
            b"dvh1" | b"dvhe" => {
                let records = &mut track.records.iter();
                let dolby = records.find(|(name, _)| matches!(name, b"dvcC" | b"dvvC"));
                if let Some([_, _, high, low, ..]) = dolby.map(|(_, record)| &record[..]) {
                    let level = (high & 1) << 5 | low >> 3;
                    return format!("dvh1.{:02}.{level:02}", high >> 1);
                }
                video_codec("hevc", 0, 0, &track.config).unwrap_or_default()
            }
            b"fLaC" => "flac".into(),
            b".mp3" => "mp3".into(),
            name => name.escape_ascii().to_string(),
        }
    }

    fn clock(&self) -> Option<Clock> {
        // Both begin with two dates, which are longer in the newer version.
        let field = |body: &[u8]| word(body, if *body.first()? == 1 { 20 } else { 12 });
        Some(Clock {
            track: field(child(self.trak, b"tkhd")?)?,
            scale: Timescale::new(field(child(self.mdia, b"mdhd")?)?)?,
        })
    }
}

/// The name and the clock of a header, from its tracks.
#[derive(Default)]
struct Summary {
    picture: bool,
    codecs: Vec<String>,
    clock: Option<Clock>,
}

impl Summary {
    fn add(&mut self, track: &Outline<'_>, codec: String) -> Option<()> {
        self.codecs.push(codec);
        if self.clock.is_none() || track.picture {
            self.clock = Some(track.clock()?);
        }
        self.picture |= track.picture;
        Some(())
    }

    fn finish(self) -> Option<(String, Clock)> {
        let kind = if self.picture { "video" } else { "audio" };
        let codecs = self.codecs.join(", ");
        Some((format!("{kind}/mp4; codecs=\"{codecs}\""), self.clock?))
    }
}

/// The MIME type and the clock of a header, for a host whose platform reads the rest.
/// None if it is incomplete, or has a codec that no browser plays from a segment.
pub fn inspect(bytes: &[u8]) -> Option<(String, Clock)> {
    let mut summary = Summary::default();
    for trak in traks(child(bytes, b"moov")?) {
        if let Some(track) = Outline::read(trak)? {
            summary.add(&track, track.codec()?)?;
        }
    }
    summary.finish()
}

/// Bytes that can lie where this code cannot see them. A browser keeps segments outside
/// of the memory of WebAssembly, and copies only what is asked for.
pub trait Bytes {
    /// How many there are.
    fn count(&self) -> usize;
    /// This many of them from a position on, or fewer where they end.
    fn part(&self, from: usize, count: usize) -> Cow<'_, [u8]>;
}

impl<T: AsRef<[u8]> + ?Sized> Bytes for T {
    fn count(&self) -> usize {
        self.as_ref().len()
    }

    fn part(&self, from: usize, count: usize) -> Cow<'_, [u8]> {
        let rest = self.as_ref().get(from..).unwrap_or_default();
        Cow::Borrowed(&rest[..count.min(rest.len())])
    }
}

/// The track by which a segment is placed on the timeline, and how fast its clock runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    track: u32,
    scale: Timescale,
}

impl Clock {
    /// The most of a piece to look at. A list of samples is much shorter.
    pub const LIST: usize = 64 * 1024;

    /// When decoding of the segment starts, by its own clock. None if no fragment has the
    /// track, or if the first one that does cannot tell.
    pub fn start(self, media: &[u8]) -> Option<Time> {
        let fragments = Boxes(media).filter(|(name, _)| *name == b"moof");
        for (name, traf) in fragments.flat_map(|(_, moof)| Boxes(moof)) {
            if name == b"traf" && word(child(traf, b"tfhd")?, 4)? == self.track {
                return Some(self.scale.time(decode_time(child(traf, b"tfdt")?)?));
            }
        }
        None
    }

    /// Where the piece of a segment that starts at a time begins. None if no piece
    /// starts there, or if the segment is not made of pieces.
    pub fn offset(self, media: &(impl Bytes + ?Sized), time: Time) -> Option<usize> {
        /// Clocks and lists round.
        const NEAR: Time = Time::from_millis(2);
        let mut reader = Chunks::default();
        let mut start = 0;
        let mut at = 0_usize;
        while at < media.count() {
            let mut header = media.part(at, 8);
            if word(&header, 0)? == 1 {
                header = media.part(at, 16);
                if header.len() != 16 {
                    return None;
                }
            }
            at = at.checked_add(reader.header(&header).ok()? as usize)?;
            if at > media.count() {
                return None;
            }
            if !reader.boundary() {
                continue;
            }
            let begins = self.start(&media.part(start, (at - start).min(Self::LIST)))?;
            if begins >= time - NEAR {
                return (begins <= time + NEAR).then_some(start);
            }
            start = at;
        }
        None
    }
}

/// Whether this is media, and all of it. A server can answer with a page, or with half
/// of what it was asked for.
pub fn is_whole(media: &(impl Bytes + ?Sized)) -> bool {
    let count = media.count() as u64;
    let mut at = 0;
    while at < count {
        let mut header = media.part(at as usize, 8);
        if header.starts_with(&[0, 0, 0, 1]) {
            header = media.part(at as usize, 16);
        }
        match cmaf::size(&header, at == 0) {
            Ok(Some(size)) => at = at.saturating_add(size),
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
    at > 0 && at == count
}

/// The tracks with sound in a header that has pictures too.
fn sounds(moov: &[u8]) -> Option<Vec<u32>> {
    let mut picture = false;
    let mut sounds = Vec::new();
    for trak in traks(moov) {
        match Outline::read(trak)? {
            Some(track) if track.picture => picture = true,
            Some(track) => sounds.push(track.clock()?.track),
            None => (),
        }
    }
    picture.then_some(sounds)
}

/// The number of the track that a box is about.
fn number(name: &[u8; 4], body: &[u8]) -> Option<u32> {
    match name {
        b"trak" => Some(Outline::read(body)??.clock()?.track),
        b"trex" => word(body, 4),
        b"traf" => word(child(body, b"tfhd")?, 4),
        _ => None,
    }
}

/// Where to write `free` over the names of boxes, so that a browser passes over the sound
/// inside a film. It would play that instead of the separate sound that the viewer chose.
/// Nothing else moves. A header tells which tracks are `hidden`, and its segments need them.
pub fn hide(media: &(impl Bytes + ?Sized), hidden: &mut Vec<u32>) -> Vec<usize> {
    let mut places = Vec::new();
    let mut at = 0;
    while at < media.count() {
        let mut header = media.part(at, 8);
        if header.starts_with(&[0, 0, 0, 1]) {
            header = media.part(at, 16);
        }
        let Ok(Some(size)) = cmaf::size(&header, at == 0) else {
            break;
        };
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        if let Some(b"moov" | b"moof") = header.get(4..8) {
            let whole = media.part(at, size);
            let (name, body) = Boxes(&whole).next().unwrap_or((b"free", &[]));
            if name == b"moov" {
                *hidden = sounds(body).unwrap_or_default();
            }
            let usual = child(body, b"mvex").unwrap_or_default();
            for (name, body) in Boxes(body).chain(Boxes(usual)) {
                if number(name, body).is_some_and(|track| hidden.contains(&track)) {
                    places.push(at + place(&whole, name).start);
                }
            }
        }
        at = at.saturating_add(size);
    }
    places
}

#[cfg(test)]
mod tests;
