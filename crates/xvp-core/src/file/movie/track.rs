//! One track of a movie: its codec, its shape and its place on the timeline.

use super::tables::{MAX_SAMPLES, Tables};
use super::{Boxes, child, half, long, place, word};
use crate::captions::pictures::describe_dvd;
use crate::display::Orientation;
use crate::file::track::{Kind, Track, ratio};
use std::ops::Range;

/// The most descriptions of one streamed track. An encrypted one has two.
const MAX_DESCRIPTIONS: usize = 16;

/// A track of streamed media, whose samples are all in segments.
pub(crate) struct Streamed {
    pub id: u32,
    /// What to subtract from the clock of the samples to present them, in ticks.
    pub shift: i64,
    /// One for each description that a sample can go by.
    pub tracks: Vec<Track>,
    /// Whether one of them is of a codec that is known here.
    pub known: bool,
    /// Whether a description is of encrypted samples.
    pub locked: bool,
}

impl Streamed {
    /// Read a `trak` box with pictures or sound, in a movie with this many ticks per
    /// second. A codec that nobody here knows only has a name. None if the box is damaged.
    pub fn read(trak: &[u8], movie_scale: u32) -> Option<Self> {
        let mdia = child(trak, b"mdia")?;
        let blank = Strip::blank(trak, mdia)?;
        let video = blank.about.kind == Kind::Video;
        let stsd = child(child(child(mdia, b"minf")?, b"stbl")?, b"stsd")?;
        let mut streamed = Self {
            id: blank.id,
            shift: shift(trak, movie_scale, blank.about.scale).unwrap_or(0),
            tracks: Vec::new(),
            known: false,
            locked: false,
        };
        for (name, entry) in Boxes(stsd.get(8..)?).take(word(stsd, 4)? as usize) {
            if streamed.tracks.len() == MAX_DESCRIPTIONS {
                return None;
            }
            let mut name = name;
            if matches!(name, b"encv" | b"enca") {
                streamed.locked = true;
                name = original(entry.get(if video { 78 } else { 28 }..)?)?;
            }
            let mut strip = Strip::new(blank.about.clone());
            // A turn that no screen shows is none.
            let shown = strip.header(child(trak, b"tkhd")?).unwrap_or_default();
            strip.roles(trak);
            let known = known(name) && (name != b"mp4a" || numbered(entry));
            streamed.known |= known;
            if !known {
                strip.about.codec = foreign(name);
            } else if video {
                strip.picture(name, entry)?;
                shape(&mut strip, shown);
            } else {
                strip.sound(name, entry)?;
            }
            streamed.tracks.push(strip.about);
        }
        (!streamed.tracks.is_empty()).then_some(streamed)
    }
}

// Whether samples of this name can be read on every platform.
fn known(name: &[u8; 4]) -> bool {
    matches!(
        name,
        b"avc1"
            | b"avc3"
            | b"hvc1"
            | b"hev1"
            | b"dvh1"
            | b"dvhe"
            | b"av01"
            | b"vp09"
            | b"mp4v"
            | b"mp4a"
            | b"ac-3"
            | b"ec-3"
            | b"Opus"
            | b"fLaC"
            | b"alac"
            | b".mp3"
    )
}

// Whether sound that MPEG-4 only has a number for can be read. A damaged entry is not
// for this to judge.
fn numbered(entry: &[u8]) -> bool {
    let esds = Entry::read(entry, false).and_then(|entry| child(entry.inner, b"esds"));
    esds.and_then(descriptor)
        .is_none_or(|(kind, _)| coding(kind).is_some())
}

// The codec of an object type.
fn coding(kind: u8) -> Option<&'static str> {
    match kind {
        0x40 | 0x66..=0x68 => Some("aac"),
        0x69 | 0x6b => Some("mp3"),
        _ => None,
    }
}

/// The name that a sample description had before its samples were encrypted.
pub(crate) fn original(parts: &[u8]) -> Option<&[u8; 4]> {
    child(child(parts, b"sinf")?, b"frma")?.try_into().ok()
}

// What to subtract from the clock of the samples of a stream to present them, in ticks.
// As in browsers, only a pause and the first edit behind it count, and nobody looks at
// how long or how fast that edit is.
fn shift(trak: &[u8], movie_scale: u32, scale: u32) -> Option<i64> {
    let elst = child(child(trak, b"edts")?, b"elst")?;
    let (delay, start) = match edit(elst, 0)? {
        (length, -1, _) => {
            let start = edit(elst, 1).map_or(0, |(_, start, _)| start);
            (ticks(length, movie_scale, scale)?, start)
        }
        (_, start, _) => (0, start),
    };
    let known = (0..1 << 52).contains(&start);
    Some(if known { start } else { 0 } - delay)
}

// A row of an `elst` box: how long the edit is by the clock of the movie, where it starts
// in the media, or -1 for a pause, and its speed.
fn edit(elst: &[u8], index: u32) -> Option<(u64, i64, u32)> {
    let size = match elst.first()? {
        0 => 12,
        1 => 20,
        _ => return None,
    };
    if index >= word(elst, 4)? {
        return None;
    }
    let row = elst.get(8 + index as usize * size..)?;
    Some(if size == 20 {
        (long(row, 0)?, long(row, 8)?.cast_signed(), word(row, 16)?)
    } else {
        let start = word(row, 4)?.cast_signed();
        (word(row, 0)?.into(), start.into(), word(row, 8)?)
    })
}

// A length by the clock of the movie, by the clock of a track.
fn ticks(length: u64, movie_scale: u32, scale: u32) -> Option<i64> {
    let movie_scale = u128::from(movie_scale);
    let ticks = u128::from(length) * u128::from(scale) + movie_scale / 2;
    let ticks = i64::try_from(ticks.checked_div(movie_scale)?).ok();
    ticks.filter(|&ticks| ticks < 1 << 52)
}

/// One track, and what it takes to find its samples.
#[derive(Clone)]
pub(super) struct Strip {
    /// What it holds.
    pub about: Track,
    // Whether its samples can be read.
    pub known: bool,
    pub id: u32,
    // The track that names the chapters, or 0.
    pub chapters: u32,
    pub tables: Tables,
    // What to subtract from the clock of the samples.
    pub shift: i64,
    // Length of the pause before the first sample.
    delay: i64,
    // The most ticks by which a picture precedes its decoding time.
    pub early: i64,
    // Length of the edit in ticks, or 0 without one.
    edit: i64,
    // The movie can have a coarser clock, so the edit is only right to so many ticks.
    blur: i64,
    pub end: i64,
    // Whether the host has the decoders of a device.
    equipped: bool,
    // Bytes of one moment of plain sound, or 0 for other tracks.
    frame: u32,
}

/// Time scale and length of an `mvhd` or `mdhd` box.
pub(crate) fn clock(body: &[u8]) -> Option<(u32, u64)> {
    let (scale, length) = match body.first()? {
        0 => (word(body, 12)?, word(body, 16)?.into()),
        1 => (word(body, 20)?, long(body, 24)?),
        _ => return None,
    };
    (scale > 0 && scale <= 1 << 30).then_some((scale, length))
}

/// What a track holds, from its `hdlr` box.
pub(super) fn kind(hdlr: &[u8]) -> Option<Kind> {
    Some(match hdlr.get(8..12)? {
        b"vide" => Kind::Video,
        b"soun" => Kind::Audio,
        b"text" | b"sbtl" | b"subt" | b"clcp" | b"subp" => Kind::Text,
        _ => Kind::Other,
    })
}

// The name of a codec that only other decoders know, for a message about it.
fn foreign(name: &[u8; 4]) -> &'static str {
    match name {
        b"sowt" | b"twos" | b"lpcm" | b"ipcm" | b"fpcm" | b"raw " | b"NONE" | b"in24" | b"in32"
        | b"fl32" | b"fl64" => "pcm",
        b"ulaw" => "pcm_mulaw",
        b"alaw" => "pcm_alaw",
        b"dtsc" | b"dtsh" | b"dtsl" | b"dtse" => "dts",
        b"mlpa" => "truehd",
        b"samr" => "amr_nb",
        b"sawb" => "amr_wb",
        b".mp2" => "mp2",
        b".mp1" => "mp1",
        b"jpeg" | b"mjpa" => "mjpeg",
        b"s263" | b"h263" | b"H263" => "h263",
        b"apcn" | b"apch" | b"apcs" | b"apco" | b"ap4h" | b"ap4x" => "prores",
        _ => "",
    }
}

impl Strip {
    /// Read a `trak` box. The samples of a fragmented file are `listed` elsewhere.
    /// `at` turns a part of the header into a place in it. A host that is `equipped` gets
    /// what only the decoders of a device play. None declines the whole movie.
    pub(super) fn read(
        trak: &[u8],
        movie_scale: u32,
        listed: Option<&[u8]>,
        equipped: bool,
        at: impl Fn(&[u8]) -> Range<usize>,
    ) -> Option<Self> {
        let mdia = child(trak, b"mdia")?;
        let mdhd = child(mdia, b"mdhd")?;
        let (scale, _) = clock(mdhd)?;
        let hdlr = child(mdia, b"hdlr")?;
        let kind = kind(hdlr)?;
        let stbl = child(child(mdia, b"minf")?, b"stbl")?;
        let listed = listed.unwrap_or(stbl);
        // Plain sound can have as many samples as fit into the number.
        let most = if equipped && kind == Kind::Audio {
            u32::MAX
        } else {
            MAX_SAMPLES
        };
        let tables = Tables::read(listed, most, &at);
        let step = child(listed, b"stts").and_then(|stts| word(stts, 12));
        let mut about = Track::new(kind, scale);
        let code = half(mdhd, if mdhd[0] == 1 { 32 } else { 20 })?;
        about.language = match (language(code), code) {
            (None, 0..0x400) if equipped => numbered_language(code).to_owned(),
            (language, _) => language?,
        };
        about.title = title(trak, hdlr);
        let mut track = Self {
            known: true,
            equipped,
            chapters: child(trak, b"tref")
                .and_then(|tref| word(child(tref, b"chap")?, 0))
                .unwrap_or(0),
            // Nothing reads the samples of a track no player can use.
            tables: match kind {
                Kind::Other => tables.unwrap_or_default(),
                _ => tables?,
            },
            ..Self::new(about)
        };
        let tkhd = child(trak, b"tkhd")?;
        track.id = word(tkhd, if tkhd[0] == 1 { 20 } else { 12 })?;
        if kind == Kind::Other {
            return Some(track);
        }
        track.roles(trak);
        let shown = track.header(tkhd)?;
        // A browser would show it without the flip.
        if track.about.mirrored && !equipped {
            return None;
        }
        track.describe(child(stbl, b"stsd")?)?;
        // The area that these pictures are made for.
        if track.about.codec == "dvd_subtitle" {
            (track.about.width, track.about.height) = shown;
        }
        track.edits(trak, movie_scale)?;
        // The tables count from zero, and fragments can begin at any time.
        if let Some(first) = child(listed, b"tfdt") {
            track.shift -= long(first, 4)?.cast_signed();
            // An edit of no length was written before anyone knew the end.
            if track.edit == 0 && child(trak, b"edts").is_some() {
                track.edit = 1 << 52;
            }
        }
        match kind {
            Kind::Video => {
                shape(&mut track, shown);
                // Every picture stands alone, whatever the file says about it.
                if matches!(track.about.codec, "prores" | "mjpeg") {
                    track.tables.all_keys = true;
                    return Some(track);
                }
                // Pictures between random access points that only decoders
                // recognize would look like damage.
                if child(stbl, b"stps").is_some()
                    || Boxes(stbl).any(|(name, body)| {
                        name == b"sbgp" && body.get(4..8).is_some_and(|kind| kind == b"rap ")
                    })
                    || (track.tables.count > 0 && track.tables.keyless())
                {
                    return None;
                }
            }
            // Every block of sound stands alone. A list of the ones that do
            // would only repeat it.
            Kind::Audio => {
                track.tables.all_keys = true;
                let (rate, scale) = (track.about.sample_rate, track.about.scale);
                if track.frame > 0 {
                    track.tables.bundle(track.frame, rate, scale, step?)?;
                } else if step == Some(1) || track.tables.count > MAX_SAMPLES {
                    // Older codecs count single samples of sound, not blocks of them.
                    return None;
                }
            }
            _ => {}
        }
        Some(track)
    }

    /// The same track with the samples that a fragment lists in a `stbl` box. Its clock is the
    /// one of all fragments. None if there are none, or if they are damaged.
    pub(super) fn with(&self, list: &[u8]) -> Option<Self> {
        let stbl = child(list, b"stbl")?;
        let mut tables = Tables::read(stbl, MAX_SAMPLES, |part| place(list, part))?;
        if tables.count == 0 {
            return None;
        }
        // What stands alone in the first fragment by its nature does so in all of them.
        let codec = self.about.codec;
        tables.all_keys |= self.about.kind == Kind::Audio || matches!(codec, "prores" | "mjpeg");
        if self.frame > 0 {
            let step = word(child(stbl, b"stts")?, 12)?;
            tables.bundle(self.frame, self.about.sample_rate, self.about.scale, step)?;
        }
        let begin = long(child(stbl, b"tfdt")?, 4)?.cast_signed();
        let edit = self.delay + self.edit;
        Some(Self {
            early: tables.early(list)?,
            tables,
            shift: self.shift - begin,
            end: if self.edit > 0 { edit } else { 0 },
            ..self.clone()
        })
    }

    /// List a track that no reader here understands. Encrypted ones still decline the
    /// movie, because no other decoder would help.
    pub(super) fn unknown(trak: &[u8]) -> Option<Self> {
        let mdia = child(trak, b"mdia")?;
        let stsd = child(child(child(mdia, b"minf")?, b"stbl")?, b"stsd")?;
        let (name, _) = Boxes(stsd.get(8..)?).next()?;
        let mut track = Self::blank(trak, mdia)?;
        let kind = track.about.kind;
        if kind == Kind::Other || matches!(name, b"enca" | b"enct" | b"encv") {
            return None;
        }
        if kind != Kind::Text {
            track.about.codec = foreign(name);
        }
        Some(track)
    }

    /// A track with its names, and nothing about its samples.
    fn blank(trak: &[u8], mdia: &[u8]) -> Option<Self> {
        let mdhd = child(mdia, b"mdhd")?;
        let hdlr = child(mdia, b"hdlr")?;
        let mut about = Track::new(kind(hdlr)?, clock(mdhd)?.0);
        about.language = half(mdhd, if mdhd[0] == 1 { 32 } else { 20 })
            .and_then(language)
            .unwrap_or_default();
        about.title = title(trak, hdlr);
        let tkhd = child(trak, b"tkhd")?;
        Some(Self {
            id: word(tkhd, if tkhd.first()? == &1 { 20 } else { 12 })?,
            ..Self::new(about)
        })
    }

    fn new(about: Track) -> Self {
        Self {
            about,
            known: false,
            id: 0,
            chapters: 0,
            tables: Tables::default(),
            shift: 0,
            delay: 0,
            early: 0,
            edit: 0,
            blur: 0,
            end: 0,
            equipped: false,
            frame: 0,
        }
    }

    // What a track is for, as DASH names it.
    fn roles(&mut self, trak: &[u8]) {
        let role = |value: &[u8]| {
            Boxes(child(trak, b"udta").unwrap_or_default()).any(|(name, body)| {
                name == b"kind"
                    && body
                        .get(4..)
                        .and_then(|body| body.strip_prefix(b"urn:mpeg:dash:role:2011\0"))
                        .and_then(|body| body.split(|&b| b == 0).next())
                        == Some(value)
            })
        };
        self.about.forced = role(b"forced-subtitle");
        self.about.description = role(b"description");
        self.about.hearing_impaired = role(b"caption");
        self.about.commentary = role(b"commentary");
    }

    // Read the track header and return the size at which to show pictures.
    fn header(&mut self, tkhd: &[u8]) -> Option<(u32, u32)> {
        self.about.enabled = tkhd.get(3)? & 1 != 0;
        let matrix = match tkhd[0] {
            0 => 40,
            1 => 52,
            _ => return None,
        };
        let mut m = [0; 9];
        for (i, value) in m.iter_mut().enumerate() {
            *value = word(tkhd, matrix + 4 * i)?.cast_signed();
        }
        // Quarter turns and mirrors only. The offsets just move the result back into view.
        if self.about.kind == Kind::Video {
            let orientation = Orientation::of_matrix([m[0], m[1], m[3], m[4]])?;
            // A quarter turn to the left rather than three to the right.
            let rotation = orientation.rotation();
            self.about.rotation = if rotation == -270 { 90 } else { rotation };
            self.about.mirrored = orientation.mirrored;
        }
        if m[2] != 0 || m[5] != 0 {
            return None;
        }
        let size = |at| word(tkhd, matrix + at).map(|n| n >> 16);
        Some((size(36)?, size(40)?))
    }

    // A single untrimmed or trimmed run at normal speed, after an optional
    // pause. Anything else needs a real editor.
    fn edits(&mut self, trak: &[u8], movie_scale: u32) -> Option<()> {
        let Some(elst) = child(trak, b"edts").and_then(|edts| child(edts, b"elst")) else {
            return Some(());
        };
        let ticks = |length| ticks(length, movie_scale, self.about.scale);
        let (delay, last) = match word(elst, 4)? {
            0 => return Some(()),
            1 => (0, 0),
            2 => match edit(elst, 0)? {
                (length, -1, _) => (ticks(length)?, 1),
                _ => return None,
            },
            _ => return None,
        };
        let (length, start, rate) = edit(elst, last)?;
        if !(0..1 << 52).contains(&start) || rate != 1 << 16 {
            return None;
        }
        self.edit = ticks(length)?;
        self.blur = ticks(1)?;
        self.delay = delay;
        self.shift = start - delay;
        Some(())
    }

    // Move a time of the sample tables onto the presentation.
    pub(super) fn present(&self, ticks: i64) -> i64 {
        ticks - self.shift
    }

    // How long a sample lasts. The last sound of a recording often ends within a sample, and
    // the rest is only there because the encoder had to fill it.
    pub(super) fn lasts(&self, time: i64, duration: u64) -> u64 {
        let left = self.delay + self.edit - time;
        let is_filled = self.about.kind == Kind::Audio && self.edit > 0 && left > 0;
        let lasts = left.cast_unsigned();
        if is_filled && lasts + self.blur.cast_unsigned() < duration {
            lasts
        } else {
            duration
        }
    }

    // The first and the last tick to present.
    pub(super) fn span(&mut self, header: &[u8]) -> Option<(i64, i64)> {
        self.early = self.tables.early(header)?;
        let length = self.tables.length(header)?;
        if length <= 0 {
            return None;
        }
        let (first, late) = self.tables.first(header)?;
        let mut span = (self.present(first), self.present(length + late));
        if self.edit > 0 {
            span = (span.0.max(self.delay), span.1.min(self.delay + self.edit));
        }
        if self.about.kind == Kind::Video {
            let step = self.tables.step(header).map(f64::from);
            let mean = length as f64 / f64::from(self.tables.count);
            self.about.rate = f64::from(self.about.scale) / step.unwrap_or(mean);
        }
        let seconds = self.about.seconds(length);
        self.about.weigh(self.tables.bytes(header), seconds);
        (span.0 < span.1).then_some(span)
    }

    // Find the codec in the only sample description.
    fn describe(&mut self, stsd: &[u8]) -> Option<()> {
        // The next version only allows more in a description of sound.
        if *stsd.first()? > u8::from(self.equipped) || word(stsd, 4)? != 1 {
            return None;
        }
        let (name, entry) = Boxes(&stsd[8..]).next()?;
        // A browser either lacks a decoder for the rest, or it wants the names of Dolby
        // and the one for pictures that bring their configuration along to be told apart.
        // Other readers on the web take care of both.
        let common = known(name) && !matches!(name, b"avc3" | b"dvh1" | b"dvhe");
        if !common && !self.equipped && self.about.kind != Kind::Text {
            return None;
        }
        match self.about.kind {
            Kind::Video => {
                // Encrypted, or in stereo.
                let odd = Boxes(entry.get(78..)?)
                    .any(|(name, _)| [b"sinf", b"st3d", b"vexu", b"lhvC", b"mvcC"].contains(&name));
                if odd {
                    return None;
                }
                self.picture(name, entry)?;
                let dolby = matches!(name, b"dvh1" | b"dvhe");
                (!dolby || self.is_shown()).then_some(())
            }
            Kind::Audio => {
                self.sound(name, entry)?;
                let equipped = self.equipped;
                // Encrypted, with extra channels in further substreams, or with a layout
                // that only the configuration spells out. Every decoder of a device knows
                // both, but none plays several programs at once.
                let odd =
                    Boxes(Entry::read(entry, equipped)?.inner).any(|(name, body)| match name {
                        b"sinf" => true,
                        b"dec3" => !matches!(body, [_, a, _, _, b, ..]
                            if a & 7 == 0 && (equipped || b >> 1 & 15 == 0)),
                        _ => false,
                    });
                let plain = self.about.codec != "aac" || self.about.profile >= 0;
                (plain && !odd).then_some(())
            }
            _ => {
                self.about.codec = match name {
                    b"tx3g" | b"text" => "mov_text",
                    b"c608" => "eia_608",
                    b"wvtt" => "webvtt",
                    // The subtitles of a DVD have a number of their own among the streams of
                    // MPEG-4. Nobody knows any other.
                    b"mp4s" => {
                        let esds = entry.get(8..).and_then(|rest| child(rest, b"esds"));
                        match esds.and_then(descriptor) {
                            Some((0xe0, colors)) => {
                                self.about.config = describe_dvd(colors.unwrap_or_default());
                                "dvd_subtitle"
                            }
                            _ => "",
                        }
                    }
                    _ => return None,
                };
                Some(())
            }
        }
    }

    // Whether the record of Dolby Vision tells how to show the pictures: only with a
    // decoder of Dolby, or also as the ordinary ones that they are without it.
    fn is_shown(&self) -> bool {
        let mut records = self.about.records.iter();
        let record = records.find(|(name, _)| matches!(name, b"dvcC" | b"dvvC"));
        let ordinary = |record: &[u8]| record.get(4).is_some_and(|other| other >> 4 != 0);
        record.is_some_and(|(_, record)| self.about.dolby || ordinary(record))
    }

    fn picture(&mut self, name: &[u8; 4], entry: &[u8]) -> Option<()> {
        self.about.width = half(entry, 24)?.into();
        self.about.height = half(entry, 26)?.into();
        if self.about.width == 0 || self.about.height == 0 {
            return None;
        }
        let (codec, record) = match name {
            b"avc1" | b"avc3" => ("h264", Some(b"avcC")),
            b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => ("hevc", Some(b"hvcC")),
            b"vp09" => ("vp9", Some(b"vpcC")),
            b"av01" => ("av1", Some(b"av1C")),
            b"mp4v" => ("mpeg4", Some(b"esds")),
            b"apco" | b"apcs" | b"apcn" | b"apch" | b"ap4h" | b"ap4x" => ("prores", None),
            b"jpeg" | b"mjpa" => ("mjpeg", None),
            b"s263" | b"h263" | b"H263" => ("h263", None),
            _ => return None,
        };
        self.about.codec = codec;
        // The kinds of ProRes only differ in their names.
        let mut config = (codec == "prores").then_some(&name[..]);
        for (name, body) in Boxes(entry.get(78..)?) {
            match name {
                _ if Some(name) == record => config = Some(body),
                b"pasp" => self.about.aspect = ratio(word(body, 0)?, word(body, 4)?),
                b"colr" => self.about.color = color(body),
                b"dvcC" | b"dvvC" => {
                    self.about.describe_dolby(body)?;
                }
                _ => {}
            }
            if matches!(
                name,
                b"vpcC" | b"dvcC" | b"dvvC" | b"mdcv" | b"clli" | b"colr" | b"pasp" | b"clap"
            ) {
                self.about.record(*name, body);
            }
        }
        // Every picture says itself what a decoder has to know.
        if matches!(codec, "mjpeg" | "h263") {
            return Some(());
        }
        let mut config = config?;
        match codec {
            // JPEG also has a number in MPEG-4.
            "mpeg4" if self.equipped && matches!(descriptor(config), Some((0x6c, _))) => {
                self.about.codec = "mjpeg";
                return Some(());
            }
            // The name also stands for older formats. Without a description, the first
            // picture begins with it.
            "mpeg4" => {
                let (0x20, stream) = descriptor(config)? else {
                    return None;
                };
                config = stream.unwrap_or_default();
            }
            "h264" => {
                let signal = crate::transmux::avc_signal(config);
                if self.about.aspect == (0, 0)
                    && let Some((w, h)) = signal.and_then(|signal| signal.aspect)
                {
                    self.about.aspect = ratio(w, h);
                }
                self.about.describe_avc(config)?;
            }
            "hevc" => self.about.describe_hevc(config)?,
            // A full box. The decoder needs no more than these two numbers.
            "vp9" => {
                self.about.profile = (*config.get(4)?).into();
                self.about.level = (*config.get(5)?).into();
                return Some(());
            }
            _ => {}
        }
        self.about.config = config.to_vec();
        Some(())
    }

    fn sound(&mut self, name: &[u8; 4], entry: &[u8]) -> Option<()> {
        let entry = Entry::read(entry, self.equipped)?;
        let inner = entry.inner;
        self.about.channels = entry.channels;
        self.about.sample_rate = entry.rate;
        if let Some(layout) = child(entry.outer, b"chan") {
            self.about.record(*b"chan", layout);
        }
        if self.equipped
            && let Some((codec, size)) = entry.plain(name)
        {
            if !(1..=MAX_CHANNELS).contains(&entry.channels) {
                return None;
            }
            self.about.codec = codec;
            // Some writers leave out a rate above 65,535, but the clock has it.
            if entry.rate == 0 {
                self.about.sample_rate = self.about.scale;
            }
            self.frame = size * entry.channels;
            // MP4 has its own list of speakers.
            if let Some(layout) = child(entry.outer, b"chnl") {
                self.about.record(*b"chnl", layout);
            }
            return Some(());
        }
        for (name, body) in Boxes(inner) {
            if matches!(name, b"dac3" | b"dec3" | b"dOps" | b"dfLa" | b"alac") {
                self.about.record(*name, body);
            }
        }
        match name {
            b"mp4a" => {
                let (kind, config) = descriptor(child(inner, b"esds")?)?;
                self.about.codec = coding(kind)?;
                if self.about.codec == "aac" {
                    self.about.config = config?.to_vec();
                    // A layout that only the configuration spells out leaves the
                    // numbers of the entry, and the profile open.
                    let known = self.about.describe_aac(config?);
                    if known.is_none() && self.equipped {
                        self.about.describe_layout(config?)?;
                    }
                }
            }
            b".mp3" => self.about.codec = "mp3",
            b".mp2" if self.equipped => self.about.codec = "mp2",
            b".mp1" if self.equipped => self.about.codec = "mp1",
            b"Opus" => {
                let config = child(inner, b"dOps")?;
                self.about.codec = "opus";
                self.about.channels = (*config.get(1)?).into();
                self.about.sample_rate = 48_000;
                if config[0] != 0 || config.len() < 11 {
                    return None;
                }
                self.about.config = opus(config);
            }
            b"fLaC" => {
                // The first metadata block of the native format.
                let info = child(inner, b"dfLa")?.get(4..42)?;
                if info[0] & 127 != 0 || info[1..4] != [0, 0, 34] {
                    return None;
                }
                let info = &info[4..];
                let packed = word(info, 10)?;
                self.about.codec = "flac";
                self.about.sample_rate = packed >> 12;
                self.about.channels = (packed >> 9 & 7) + 1;
                self.about.config = info.to_vec();
            }
            b"alac" => {
                let cookie = child(inner, b"alac")?;
                self.about.codec = "alac";
                self.about.channels = (*cookie.get(13)?).into();
                self.about.sample_rate = word(cookie, 24)?;
            }
            b"ac-3" => {
                let config = word_24(child(inner, b"dac3")?)?;
                self.about.codec = "ac3";
                self.dolby_sound(config >> 22, config >> 11 & 7, config >> 10 & 1)?;
            }
            b"ec-3" => {
                let config = child(inner, b"dec3")?;
                let first = u32::from(*config.get(2)?);
                // Further substreams can add channels. This is what every decoder finds.
                let second = u32::from(*config.get(3)?);
                self.about.codec = "eac3";
                self.dolby_sound(first >> 6, second >> 1 & 7, second & 1)?;
                if self.equipped {
                    self.about.channels += further(config);
                }
            }
            _ => return None,
        }
        (self.about.sample_rate > 0 && self.about.channels > 0).then_some(())
    }

    fn dolby_sound(&mut self, rate: u32, mode: u32, bass: u32) -> Option<()> {
        self.about.sample_rate = *[48_000, 44_100, 32_000].get(rate as usize)?;
        self.about.channels = [2, 1, 2, 3, 3, 4, 4, 5][mode as usize] + bass;
        Some(())
    }
}

// A coded picture can fill a frame of another shape.
fn shape(track: &mut Strip, (w, h): (u32, u32)) {
    if track.about.aspect == (0, 0) {
        track.about.aspect = if w > 0 && h > 0 && (w, h) != (track.about.width, track.about.height)
        {
            ratio(track.about.height * w, track.about.width * h)
        } else if track.about.codec == "mpeg4" {
            (0, 0) // The pictures themselves can tell.
        } else {
            (1, 1)
        };
    }
}

// Channels that the further substreams of E-AC-3 add to those of the first one.
fn further(dec3: &[u8]) -> u32 {
    // Pairs of speakers have one bit for both.
    const PAIRS: u32 = 0b0_0111_0011;
    match *dec3 {
        [_, _, _, _, high, low, ..] if high >> 1 & 15 > 0 => {
            let places = u32::from(high & 1) << 8 | u32::from(low);
            places.count_ones() + (places & PAIRS).count_ones()
        }
        _ => 0,
    }
}

/// More channels of plain sound than any film has.
const MAX_CHANNELS: u32 = 64;

/// A description of sound.
struct Entry<'a> {
    /// The boxes behind its numbers.
    outer: &'a [u8],
    /// The ones about the codec, which QuickTime wraps into another box.
    inner: &'a [u8],
    channels: u32,
    rate: u32,
    /// Bits of a sample, though many writers always say 16.
    bits: u32,
    /// The flags of plain sound, and the bytes that one moment of it takes.
    linear: Option<(u32, u32)>,
}

impl<'a> Entry<'a> {
    /// Read the numbers. Only a host that is `equipped` gets the later kinds, since
    /// browsers do not know them.
    fn read(entry: &'a [u8], equipped: bool) -> Option<Self> {
        let version = half(entry, 8)?;
        let high = child(entry.get(28..)?, b"srat").filter(|_| equipped);
        let (size, channels, rate, bits, linear) = match (version, high) {
            // MP4 has this one for rates above 65,535.
            (1, Some(rate)) => (
                28,
                half(entry, 16)?.into(),
                word(rate, 4)?,
                half(entry, 18)?.into(),
                None,
            ),
            (0 | 1, _) => (
                // QuickTime adds the packing of its older codecs.
                if version == 0 { 28 } else { 44 },
                half(entry, 16)?.into(),
                word(entry, 24)? >> 16,
                half(entry, 18)?.into(),
                None,
            ),
            // The old fields are full, and everything is in new ones.
            (2, _) if equipped => {
                let rate = f64::from_bits(long(entry, 32)?).round();
                if !(1. ..=1e6).contains(&rate) {
                    return None;
                }
                // This counts from the name and the size of the box.
                let size = (word(entry, 28)? as usize).checked_sub(8)?;
                (
                    size.max(64),
                    word(entry, 40)?,
                    rate as u32,
                    word(entry, 48)?,
                    Some((word(entry, 52)?, word(entry, 56)?)),
                )
            }
            _ => return None,
        };
        let outer = entry.get(size..)?;
        Some(Self {
            outer,
            inner: child(outer, b"wave").unwrap_or(outer),
            channels,
            rate,
            bits,
            linear,
        })
    }

    /// The codec of plain sound and the bytes of one sample. None if it is anything else.
    fn plain(&self, name: &[u8; 4]) -> Option<(&'static str, u32)> {
        // QuickTime began on computers that store numbers the other way around.
        let little = child(self.inner, b"enda").and_then(|enda| half(enda, 0)) == Some(1);
        let (float, bits, little) = match (name, self.bits) {
            (b"ulaw", _) => return Some(("pcm_mulaw", 1)),
            (b"alaw", _) => return Some(("pcm_alaw", 1)),
            (b"raw " | b"NONE", 8) => return Some(("pcm_u8", 1)),
            (b"raw " | b"NONE", 16) => (false, 16, false),
            (b"twos", bits) => (false, bits, false),
            (b"sowt", bits) => (false, bits, true),
            (b"in24", _) => (false, 24, little),
            (b"in32", _) => (false, 32, little),
            (b"fl32", _) => (true, 32, little),
            (b"fl64", _) => (true, 64, little),
            (b"ipcm" | b"fpcm", _) => {
                let config = child(self.inner, b"pcmC")?;
                let (flags, bits) = (config.get(4)?, *config.get(5)?);
                (name == b"fpcm", bits.into(), flags & 1 != 0)
            }
            (b"lpcm", bits) => return self.linear(bits),
            _ => return None,
        };
        pcm(float, bits, little)
    }

    /// The same for the only name that has flags for everything.
    fn linear(&self, bits: u32) -> Option<(&'static str, u32)> {
        const FLOAT: u32 = 1;
        const BIG: u32 = 2;
        const SIGNED: u32 = 4;
        const HIGH: u32 = 16;
        const APART: u32 = 32;
        let (flags, frame) = self.linear?;
        let room = frame.checked_div(self.channels)?.checked_mul(8)?;
        // What does not fill its bytes is a larger number, unless it is at the wrong end.
        let whole = bits == room || (bits < room && flags & HIGH != 0);
        let apart = flags & APART != 0 && self.channels > 1;
        if !whole || apart {
            return None;
        }
        match flags & (FLOAT | SIGNED) {
            0 => (room == 8).then_some(("pcm_u8", 1)),
            kind => pcm(kind & FLOAT != 0, room, flags & BIG == 0),
        }
    }
}

// The name and the bytes of a number with a sign.
fn pcm(float: bool, bits: u32, little: bool) -> Option<(&'static str, u32)> {
    let name = match (float, bits, little) {
        (false, 8, _) => "pcm_s8",
        (false, 16, true) => "pcm_s16le",
        (false, 16, false) => "pcm_s16be",
        (false, 24, true) => "pcm_s24le",
        (false, 24, false) => "pcm_s24be",
        (false, 32, true) => "pcm_s32le",
        (false, 32, false) => "pcm_s32be",
        (true, 32, true) => "pcm_f32le",
        (true, 32, false) => "pcm_f32be",
        (true, 64, true) => "pcm_f64le",
        (true, 64, false) => "pcm_f64be",
        _ => return None,
    };
    Some((name, bits / 8))
}

// The same fields as in an Ogg file, which stores them the other way around.
fn opus(config: &[u8]) -> Vec<u8> {
    let mut head = b"OpusHead\x01".to_vec();
    head.push(config[1]);
    head.extend([config[3], config[2]]);
    head.extend([config[7], config[6], config[5], config[4]]);
    head.extend([config[9], config[8]]);
    head.extend(&config[10..]);
    head
}

fn word_24(data: &[u8]) -> Option<u32> {
    let [a, b, c] = *data.first_chunk()?;
    Some(u32::from_be_bytes([0, a, b, c]))
}

fn color(colr: &[u8]) -> Option<[u16; 4]> {
    let full = match colr.get(..4)? {
        b"nclx" => colr.get(10)? >> 7,
        b"nclc" => 0,
        _ => return None,
    };
    Some([half(colr, 4)?, half(colr, 6)?, half(colr, 8)?, full.into()])
}

// Three letters of five bits. QuickTime once numbered languages instead.
fn language(code: u16) -> Option<String> {
    match code {
        0 => Some("eng".into()),
        0x7fff => Some(String::new()),
        1..0x400 => None,
        _ => Some(
            [10, 5, 0]
                .map(|shift| char::from((code >> shift & 31) as u8 + 0x60))
                .iter()
                .collect(),
        ),
    }
}

// What such a number stands for. The later ones are too rare to know.
fn numbered_language(code: u16) -> &'static str {
    const NAMES: &str = "engfradeuitanldswespadanpornorhebjpnarafinellislmltturhrvzhourdhintha\
                         korlitpolhunestlavsmefaofasruszhonldglesqironcesslkslvyidsrpmkdbulukrbel";
    let start = 3 * usize::from(code);
    NAMES.get(start..start + 3).unwrap_or_default()
}

// The name on the track, or on its handler unless that is a default.
fn title(trak: &[u8], hdlr: &[u8]) -> String {
    let clean = |bytes: &[u8]| {
        let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
        String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).into_owned()
    };
    if let Some(name) = child(trak, b"udta").and_then(|udta| child(udta, b"name")) {
        let name = clean(name);
        if !name.is_empty() {
            return name;
        }
    }
    let name = hdlr.get(24..).unwrap_or_default();
    // QuickTime stores the length in front.
    let name = match name {
        [length, rest @ ..] if usize::from(*length) == rest.len() => clean(rest),
        _ => clean(name),
    };
    match name.as_str() {
        // By FFmpeg, and by the exports of a Mac and an iPhone.
        "SoundHandler" | "SubtitleHandler" | "VideoHandler" | "Core Media Audio"
        | "Core Media Video" => String::new(),
        _ => name,
    }
}

// Object type and decoder configuration in the descriptors of MPEG-4.
fn descriptor(esds: &[u8]) -> Option<(u8, Option<&[u8]>)> {
    fn next<'a>(data: &mut &'a [u8]) -> Option<(u8, &'a [u8])> {
        let (&tag, mut rest) = data.split_first()?;
        let mut size = 0;
        for i in 0.. {
            let (&byte, tail) = rest.split_first()?;
            rest = tail;
            size = size << 7 | usize::from(byte & 127);
            if byte < 128 {
                break;
            }
            if i == 3 {
                return None;
            }
        }
        // Some writers count more bytes than they store.
        let (body, tail) = rest.split_at(size.min(rest.len()));
        *data = tail;
        Some((tag, body))
    }
    let mut data = esds.get(4..)?;
    let (tag, mut stream) = next(&mut data)?;
    // No dependencies, addresses or clock references.
    if tag != 3 || stream.get(2)? & 0xe0 != 0 {
        return None;
    }
    stream = &stream[3..];
    let (tag, body) = next(&mut stream)?;
    if tag != 4 {
        return None;
    }
    let mut specific = body.get(13..)?;
    let config = next(&mut specific).filter(|&(tag, _)| tag == 5);
    Some((*body.first()?, config.map(|(_, body)| body)))
}
