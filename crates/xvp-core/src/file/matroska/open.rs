//! Find out what a file holds.

use super::ebml::{self, Elements, HEAD, float, text, uint};
use super::seek::{self, Cue};
use super::walk::{self, Walk};
use super::{Matroska, PEEK, id, track};
use crate::file::window::{Need, Window};
use crate::file::{About, Chapter, File, Format, Host, Kind, MAX_COVER, Part, Step};
use crate::order::{rank, signed, sort_by_key};
use std::sync::OnceLock;
use track::Entry;

/// The longest header, index and list of tags worth reading.
const MAX_HEADER: u64 = 8 * 1024 * 1024;
const MAX_TAGS: u64 = 1024 * 1024;
/// A film has a few fonts of this size at most.
const MAX_FONTS: usize = 4;
const MAX_FONT: usize = 2 * 1024 * 1024;
/// How far to look for the first block of a track.
const SURVEY: u64 = 8 * 1024 * 1024;
/// Pictures to tell the rate from.
const PICTURES: usize = 40;
/// Fewer do if they last for this many seconds.
const SECONDS: f64 = 3.;

/// How far before the end of a recording to look for its last clusters.
const ENDING: u64 = 1024 * 1024;

/// The parts of a file that can come after its media and say something about it. It plays
/// without them.
const LATER: [u32; 3] = [id::CHAPTERS, id::TAGS, id::ATTACHMENTS];

enum Phase {
    /// The name of the format.
    Start,
    /// Everything before the first cluster.
    Head,
    /// The tracks, if they lie elsewhere.
    Tracks,
    /// The first blocks of each track.
    Survey,
    /// A cluster close to the end, for a film that does not know its length.
    Last(Stretch),
    /// The blocks from there on.
    Tail(Walk),
    /// What the header says lies elsewhere.
    Rest,
}

/// A part of the file in which to look for a cluster.
struct Stretch {
    from: u64,
    /// Where the search is.
    at: u64,
    end: u64,
}

/// Files inside the file. Only where the wanted ones are, since each can be large.
struct Files {
    at: u64,
    end: u64,
    file: Attachment,
}

#[derive(Default)]
struct Attachment {
    name: String,
    kind: String,
    data: Option<Part>,
}

/// Reads what a file says about itself.
pub struct Opening {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    at: u64,
    /// Where the body of the only segment begins and ends.
    segment: (u64, u64),
    scale: u64,
    duration: Option<f64>,
    about: About,
    entries: Vec<Entry>,
    tracks: bool,
    host: Host,
    clusters: Option<u64>,
    /// Names and places from the table of contents, and which are read.
    places: Vec<(u32, u64)>,
    read: Vec<u32>,
    files: Option<Files>,
    cues: Option<Vec<Cue>>,
    walk: Option<Walk>,
    /// The first times of each track, in units of the file.
    times: Vec<Vec<i64>>,
    /// What tags say about tracks: the name of one there, and its bits per second.
    speeds: Vec<(u64, u32)>,
    /// The end of the last block.
    last: i64,
    /// Whether somebody has the file already.
    is_open: bool,
}

impl Opening {
    /// Start with the length of the file.
    pub(in crate::file) fn new(size: u64, host: Host) -> Self {
        // The first read may already hold all there is to know.
        let mut window = Window::new(size, PEEK);
        let need = window.view(0, first(size)).err();
        if need.is_none() {
            window = Window::new(0, 0);
        }
        Self {
            window,
            need,
            phase: Phase::Start,
            at: 0,
            segment: (0, size),
            scale: 1_000_000,
            duration: None,
            about: About::default(),
            entries: Vec::new(),
            tracks: false,
            host,
            clusters: None,
            places: Vec::new(),
            read: Vec::new(),
            files: None,
            cues: None,
            walk: None,
            times: Vec::new(),
            speeds: Vec::new(),
            last: 0,
            is_open: false,
        }
    }

    /// Take in bytes and say what is next.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        loop {
            match self.step() {
                Ok(Some(true)) => {}
                Ok(Some(false)) => return Step::Done(self.finish()),
                Ok(None) => return Step::Done(None),
                Err(need) => {
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    // Nobody has to wait for the rest.
                    let is_rest = matches!(self.phase, Phase::Rest);
                    if is_rest && !std::mem::replace(&mut self.is_open, true) {
                        return Step::Done(self.finish());
                    }
                    return Step::Read { offset, count };
                }
            }
        }
    }

    /// See [`Opening::later`](crate::file::Opening::later).
    pub fn later(&self) -> Step<Option<File>> {
        match self.need {
            Some(Need { offset, count, .. }) => Step::Read { offset, count },
            None => Step::Done(None),
        }
    }

    /// See [`Opening::is_told`](crate::file::Opening::is_told).
    pub fn is_told(&self) -> bool {
        self.files.is_none() && LATER.iter().all(|name| self.read.contains(name))
    }

    // True to go on, false if everything is known, and nothing to decline.
    fn step(&mut self) -> Result<Option<bool>, Need> {
        if let Some(mut files) = self.files.take() {
            let done = self.attachments(&mut files);
            if !matches!(done, Ok(true)) {
                self.files = Some(files);
            }
            return done.map(|_| Some(true));
        }
        match &mut self.phase {
            Phase::Start => self.start(),
            Phase::Head => self.head(),
            Phase::Tracks => self.tracks(),
            Phase::Survey => self.survey(),
            Phase::Last(stretch) => {
                let first = self.clusters.unwrap_or(0);
                let found = walk::find(&self.window, &mut stretch.at, stretch.end)?;
                let is_real = match found {
                    Some(at) => walk::time(&self.window, at)?.is_some(),
                    None => false,
                };
                match found {
                    Some(at) if is_real => {
                        self.phase = Phase::Tail(Walk::new(at, self.segment.1));
                    }
                    // Its name in the middle of a picture.
                    Some(at) => stretch.at = at + 1,
                    None if stretch.from <= first => {
                        self.phase = Phase::Tail(Walk::new(first, self.segment.1));
                    }
                    // The clusters are long, so look in as much again before that.
                    None => {
                        let end = stretch.from;
                        let from = end.saturating_sub(self.segment.1 - end).max(first);
                        *stretch = Stretch {
                            from,
                            at: from,
                            end,
                        };
                    }
                }
                Ok(Some(true))
            }
            Phase::Tail(walk) => {
                let Some(block) = walk.next(&self.window)? else {
                    self.phase = Phase::Rest;
                    return Ok(Some(true));
                };
                let entry = self
                    .entries
                    .iter()
                    .find(|entry| entry.number == block.track);
                let frame = entry.map_or(0, |entry| entry.frame / self.scale);
                let length = block.duration.unwrap_or(frame);
                self.last = self.last.max(block.time.saturating_add_unsigned(length));
                Ok(Some(true))
            }
            Phase::Rest => self.rest(),
        }
    }

    fn start(&mut self) -> Result<Option<bool>, Need> {
        let data = self.window.view(0, first(self.window.size()))?;
        let mut parts = Elements(data);
        let Some((id::EBML, header)) = parts.next() else {
            return Ok(None);
        };
        let kind = Elements(header).find(|&(name, _)| name == id::DOC_TYPE);
        let known = |kind: String| matches!(&*kind, "matroska" | "webm");
        if !kind.is_some_and(|(_, body)| known(text(body))) {
            return Ok(None);
        }
        let mut at = data.len() - parts.0.len();
        // Fillers can come first.
        while let Some(head) = ebml::head(&data[at..]) {
            let start = (at + head.length) as u64;
            if head.id == id::SEGMENT {
                let end = head.size.and_then(|size| start.checked_add(size));
                let end = end.unwrap_or(u64::MAX).min(self.window.size());
                (self.segment, self.at) = ((start, end), start);
                self.phase = Phase::Head;
                return Ok(Some(true));
            }
            let Some(next) = head.size.map(|size| start.saturating_add(size)) else {
                break;
            };
            let next = usize::try_from(next).ok();
            let Some(next) = next.filter(|&next| next < data.len()) else {
                break;
            };
            at = next;
        }
        Ok(None)
    }

    fn head(&mut self) -> Result<Option<bool>, Need> {
        let end = self.segment.1;
        self.window.pin(self.at);
        let head = if self.at < end {
            ebml::head(self.window.view(self.at, HEAD)?)
        } else {
            None
        };
        let Some(head) = head.filter(|head| head.id != id::CLUSTER) else {
            // The media begin, or the file ends or is damaged.
            if head.is_some() {
                self.clusters = Some(self.at);
            }
            self.phase = Phase::Tracks;
            return Ok(Some(true));
        };
        let start = self.at + head.length as u64;
        let Some(size) = head.size else {
            return Ok(None);
        };
        let next = start.saturating_add(size);
        if next <= end && !self.take(head.id, start, size)? {
            return Ok(None);
        }
        self.at = next;
        Ok(Some(true))
    }

    fn tracks(&mut self) -> Result<Option<bool>, Need> {
        // Behind the media, as some recorders write them.
        if !self.tracks {
            return Ok(match self.visit(id::TRACKS)? {
                Some(true) if self.tracks => Some(true),
                _ => None,
            });
        }
        let Some(first) = self.clusters else {
            return Ok(None);
        };
        self.walk = Some(Walk::new(first, self.segment.1));
        self.times = vec![Vec::new(); self.entries.len()];
        self.phase = Phase::Survey;
        Ok(Some(true))
    }

    fn rest(&mut self) -> Result<Option<bool>, Need> {
        // The index is the last one, because whoever needs it before that reads it.
        let mut all = LATER.into_iter().chain([id::CUES]);
        let next = all.find(|name| !self.read.contains(name));
        if let Some(name) = next {
            self.visit(name)?;
        }
        Ok(Some(next.is_some()))
    }

    // Read a part where the table of contents says it is. Nothing if it is not there,
    // which only costs what it would have said.
    fn visit(&mut self, name: u32) -> Result<Option<bool>, Need> {
        let place = self.places.iter().find(|&&(known, _)| known == name);
        let place = place.map(|&(_, at)| at);
        let Some(at) = place.filter(|&at| at < self.segment.1) else {
            self.read.push(name);
            return Ok(None);
        };
        self.window.pin(at);
        let head = ebml::head(self.window.view(at, HEAD)?);
        let Some(head) = head.filter(|head| head.id == name) else {
            self.read.push(name);
            return Ok(None);
        };
        let start = at + head.length as u64;
        let size = head
            .size
            .filter(|&size| size <= self.segment.1 - start.min(self.segment.1));
        let Some(size) = size else {
            self.read.push(name);
            return Ok(None);
        };
        self.take(name, start, size).map(Some)
    }

    // Read one part. False to decline the file.
    fn take(&mut self, name: u32, start: u64, size: u64) -> Result<bool, Need> {
        let most = match name {
            id::TRACKS | id::INFO | id::SEEK_HEAD => MAX_HEADER,
            id::CUES => seek::MAX_CUES,
            id::TAGS | id::CHAPTERS => MAX_TAGS,
            id::ATTACHMENTS => {
                self.read.push(name);
                self.files = Some(Files {
                    at: start,
                    end: start + size,
                    file: Attachment::default(),
                });
                return Ok(true);
            }
            _ => return Ok(true),
        };
        if size > most {
            self.read.push(name);
            return Ok(!matches!(name, id::TRACKS | id::INFO));
        }
        let body = self.window.view(start, size as usize)?;
        match name {
            id::SEEK_HEAD => {
                for (_, seek) in Elements(body).filter(|&(name, _)| name == id::SEEK) {
                    let find = |name| Elements(seek).find(|&(id, _)| id == name);
                    if let (Some((_, name)), Some((_, at))) =
                        (find(id::SEEK_ID), find(id::SEEK_POSITION))
                    {
                        let at = self.segment.0.saturating_add(uint(at));
                        self.places.push((uint(name) as u32, at));
                    }
                }
            }
            id::INFO => {
                for (name, body) in Elements(body) {
                    match name {
                        id::TIMESTAMP_SCALE => self.scale = uint(body),
                        id::DURATION => self.duration = Some(float(body)),
                        id::TITLE => self.about.tags.push(Some("title"), body),
                        _ => {}
                    }
                }
                // A unit of more than ten seconds is damage.
                if !(1..=10_000_000_000).contains(&self.scale) {
                    return Ok(false);
                }
            }
            id::TRACKS => {
                if self.tracks {
                    return Ok(true);
                }
                for (_, body) in Elements(body).filter(|&(name, _)| name == id::TRACK_ENTRY) {
                    match track::read(body, self.scale, self.host) {
                        Ok(Some((entry, track))) => {
                            self.entries.push(entry);
                            self.about.tracks.push(track);
                        }
                        Ok(None) => {}
                        Err(()) => return Ok(false),
                    }
                }
                self.tracks = true;
            }
            id::CUES => {
                self.cues = Some(seek::cues(body, self.segment.0, self.scale as i64));
            }
            id::CHAPTERS => self.about.chapters = chapters(body),
            _ => {
                tags(body, &mut self.about);
                self.speeds.extend(speeds(body));
            }
        }
        self.read.push(name);
        Ok(true)
    }

    // One look at the attachments. True once all of them are known.
    fn attachments(&mut self, files: &mut Files) -> Result<bool, Need> {
        if files.at >= files.end {
            return Ok(true);
        }
        let Some(head) = ebml::head(self.window.view(files.at, HEAD)?) else {
            return Ok(true);
        };
        let start = files.at + head.length as u64;
        let Some(size) = head.size else {
            return Ok(true);
        };
        match head.id {
            id::ATTACHED_FILE => {
                files.file = Attachment::default();
                files.at = start;
                return Ok(false);
            }
            id::FILE_NAME | id::FILE_MEDIA_TYPE if size <= 1024 => {
                self.window.pin(files.at);
                let body = text(self.window.view(start, size as usize)?).to_ascii_lowercase();
                if head.id == id::FILE_NAME {
                    files.file.name = body;
                } else {
                    files.file.kind = body;
                }
            }
            id::FILE_DATA => {
                files.file.data = usize::try_from(size).ok().map(|size| Part {
                    offset: start,
                    size,
                });
            }
            _ => {}
        }
        files.at = start.saturating_add(size);
        // The three can come in any order.
        let Attachment { name, kind, data } = &files.file;
        let fonts = &mut self.about.fonts;
        match *data {
            Some(part) if matches!(&**kind, "image/jpeg" | "image/png") => {
                if part.size <= MAX_COVER && part.offset + part.size as u64 <= files.end {
                    self.about.cover.get_or_insert(part);
                }
            }
            Some(part)
                if is_font(name, kind)
                    && part.size <= MAX_FONT
                    && part.offset + part.size as u64 <= files.end
                    && fonts.len() < MAX_FONTS
                    && fonts.last() != Some(&part) =>
            {
                fonts.push(part);
            }
            _ => {}
        }
        Ok(false)
    }

    // The first block of each track tells when the film begins, and the first few
    // pictures how fast they come.
    fn survey(&mut self) -> Result<Option<bool>, Need> {
        let Some(walk) = &mut self.walk else {
            return Ok(None);
        };
        let kinds = self.about.tracks.iter().map(|track| track.kind);
        let unit = self.scale as f64 / 1e9;
        let long = |times: &[i64]| {
            let ends = times.first().zip(times.last());
            ends.is_some_and(|(first, last)| last.saturating_sub(*first) as f64 * unit >= SECONDS)
        };
        let enough = kinds
            .zip(&self.times)
            .zip(&self.entries)
            .all(|((kind, times), entry)| match kind {
                Kind::Video if entry.frame == 0 => times.len() >= PICTURES || long(times),
                Kind::Video | Kind::Audio => !times.is_empty(),
                _ => true,
            });
        let far = walk.reached() > self.clusters.unwrap_or(0).saturating_add(SURVEY);
        let block = if enough || far {
            None
        } else {
            walk.next(&self.window)?
        };
        if let Some(block) = block {
            let index = self
                .entries
                .iter()
                .position(|entry| entry.number == block.track);
            let Some(index) = index else {
                return Ok(Some(true));
            };
            let track = &mut self.about.tracks[index];
            if track.codec == "vp9" && self.times[index].is_empty() && track.profile < 0 {
                // Waiting for these bytes here would lose the block.
                let again = walk.again();
                let frame = block.frames(&self.window).and_then(|frames| {
                    let place = frames.first().cloned().unwrap_or(0..1);
                    let count = (place.end - place.start).min(track::VP9_HEAD as u64);
                    self.window.view(place.start, count as usize)
                });
                match frame {
                    Ok(frame) => track::describe_vp9(track, frame),
                    Err(need) => {
                        *walk = again;
                        return Err(need);
                    }
                }
            }
            self.times[index].push(block.time);
            return Ok(Some(true));
        }
        let known = self
            .duration
            .filter(|&units| units.is_finite() && units > 0.);
        if known.is_some() {
            self.phase = Phase::Rest;
            return Ok(Some(true));
        }
        let Some(first) = self.clusters else {
            return Ok(None);
        };
        // A recording that nobody finished.
        let end = self.segment.1;
        let from = end.saturating_sub(ENDING).max(first);
        self.phase = Phase::Last(Stretch {
            from,
            at: from,
            end,
        });
        Ok(Some(true))
    }

    fn finish(&self) -> Option<File> {
        let mut about = self.about.clone();
        let scale = self.scale as i64;
        let unit = scale as f64 / 1e9;
        let mut origin = None::<i64>;
        for (track, entry) in about.tracks.iter_mut().zip(&self.entries) {
            let mut speeds = self.speeds.iter().filter(|(uid, _)| *uid == entry.uid);
            track.bitrate = speeds.next().map_or(0, |&(_, speed)| speed);
        }
        for (track, times) in about.tracks.iter_mut().zip(&self.times) {
            if !matches!(track.kind, Kind::Video | Kind::Audio) {
                continue;
            }
            // Something that was announced and never came.
            let Some(first) = times.iter().min() else {
                continue;
            };
            // What an encoder put in front is not meant to be heard.
            let first = first.saturating_mul(scale);
            origin = Some(origin.map_or(first, |origin| origin.min(first)));
            if track.rate == 0. {
                track.rate = rate(times, unit);
            }
            track::level_vp9(track);
        }
        about.origin = origin? as f64 / 1e9;
        about.duration = match self
            .duration
            .filter(|&units| units.is_finite() && units > 0.)
        {
            Some(units) => units * unit,
            None => self.last as f64 * unit,
        };
        // Chapters without an end last until the next one.
        for i in 0..about.chapters.len() {
            let next = about.chapters.get(i + 1).map(|chapter| chapter.start);
            let chapter = &mut about.chapters[i];
            if chapter.end <= chapter.start {
                chapter.end = next.unwrap_or(about.duration + about.origin.max(0.));
            }
        }
        let first = self.clusters?;
        let length = self.duration.map(|units| (units * scale as f64) as i64);
        // One that was read and is not here is of no use.
        let mut places = self
            .places
            .iter()
            .filter(|_| !self.read.contains(&id::CUES));
        let index = places.find(|&&(name, _)| name == id::CUES);
        let cues = self.cues.clone().map(OnceLock::from);
        Some(File {
            about,
            format: Format::Matroska(Matroska {
                size: self.window.size(),
                first: (first, origin?),
                end: self.segment.1,
                length,
                scale,
                entries: self.entries.clone(),
                start: self.segment.0,
                index: index.map(|&(_, at)| at),
                cues: cues.unwrap_or_default(),
            }),
        })
    }
}

fn is_font(name: &str, kind: &str) -> bool {
    kind.contains("font")
        || kind.contains("truetype")
        || [".ttf", ".otf", ".ttc"]
            .iter()
            .any(|end| name.ends_with(end))
}

// How much of a file to look at first. All that is here of it counts, and this is enough.
fn first(size: u64) -> usize {
    usize::try_from(size).unwrap_or(PEEK).min(PEEK)
}

// Pictures per second, from the times of the first ones in any order.
fn rate(times: &[i64], unit: f64) -> f64 {
    let mut times = times.to_vec();
    sort_by_key(&mut times, |time| signed(*time));
    times.dedup();
    let (Some(first), Some(last)) = (times.first(), times.last()) else {
        return 0.;
    };
    let span = (last - first) as f64 * unit;
    let steps = (times.len() - 1) as f64;
    if span > 0. { steps / span } else { 0. }
}

// An ordered edition is safe to show as a list only when its times still refer to
// this file. Check atoms in their original order, including those hidden from the menu.
fn follows_file(edition: &[u8]) -> bool {
    let mut next = 0;
    for (_, atom) in Elements(edition).filter(|&(name, _)| name == id::CHAPTER_ATOM) {
        let (mut start, mut end) = (None, None);
        for (name, body) in Elements(atom) {
            match name {
                id::CHAPTER_TIME_START => start = Some(uint(body)),
                id::CHAPTER_TIME_END => end = Some(uint(body)),
                id::CHAPTER_SEGMENT_UUID => return false,
                id::CHAPTER_FLAG_ENABLED if uint(body) == 0 => return false,
                _ => {}
            }
        }
        let Some(until) = end else { return false };
        if start != Some(next) || until <= next {
            return false;
        }
        next = until;
    }
    true
}

// The chapters of the edition that is meant to be used.
fn chapters(body: &[u8]) -> Vec<Chapter> {
    let editions = || Elements(body).filter(|&(name, _)| name == id::EDITION_ENTRY);
    let flag = |edition, name| {
        let mut all = Elements(edition);
        all.find(|&(id, _)| id == name)
            .is_some_and(|(_, body)| uint(body) != 0)
    };
    let preferred = editions().find(|&(_, edition)| flag(edition, id::EDITION_FLAG_DEFAULT));
    let Some((_, edition)) = preferred.or_else(|| editions().next()) else {
        return Vec::new();
    };
    if flag(edition, id::EDITION_FLAG_ORDERED) && !follows_file(edition) {
        return Vec::new();
    }
    let atoms = Elements(edition).filter(|&(name, _)| name == id::CHAPTER_ATOM);
    let mut all: Vec<_> = atoms
        .filter(|&(_, atom)| !flag(atom, id::CHAPTER_FLAG_HIDDEN))
        .map(|(_, atom)| {
            let find = |name| {
                Elements(atom)
                    .find(|&(id, _)| id == name)
                    .map(|(_, body)| body)
            };
            let time = |name| find(name).map_or(0., |body| uint(body) as f64 / 1e9);
            let display = find(id::CHAPTER_DISPLAY).unwrap_or_default();
            let title = Elements(display).find(|&(name, _)| name == id::CHAP_STRING);
            Chapter {
                start: time(id::CHAPTER_TIME_START),
                end: time(id::CHAPTER_TIME_END),
                title: title.map(|(_, body)| text(body)).unwrap_or_default(),
            }
        })
        .take(1000)
        .collect();
    sort_by_key(&mut all, |chapter| rank(chapter.start));
    all
}

// The bits per second of single tracks. The most common writer counts them, and puts them
// into tags.
fn speeds(body: &[u8]) -> Vec<(u64, u32)> {
    let tags = Elements(body).filter(|&(name, _)| name == id::TAG);
    let speed = |(_, tag): (u32, &[u8])| {
        let (_, targets) = Elements(tag).find(|&(name, _)| name == id::TARGETS)?;
        let (_, uid) = Elements(targets).find(|&(name, _)| name == id::TARGET_TRACK)?;
        let mut simple = Elements(tag).filter(|&(name, _)| name == id::SIMPLE_TAG);
        simple
            .find_map(|(_, simple)| {
                let find = |name| Elements(simple).find(|&(id, _)| id == name);
                // Older versions add a language to the name.
                let name = text(find(id::TAG_NAME)?.1);
                let speed = text(find(id::TAG_STRING)?.1).parse().ok();
                speed.filter(|_| matches!(&*name, "BPS" | "BPS-eng"))
            })
            .map(|speed| (uint(uid), speed))
    };
    tags.filter_map(speed)
        .filter(|(uid, _)| *uid != 0)
        .collect()
}

// Tags of the whole file, in the names that Matroska recommends.
fn tags(body: &[u8], about: &mut About) {
    for (_, tag) in Elements(body).filter(|&(name, _)| name == id::TAG) {
        let targets = Elements(tag).find(|&(name, _)| name == id::TARGETS);
        let part =
            |&(name, body): &(u32, &[u8])| id::TARGET_PARTS.contains(&name) && uint(body) != 0;
        if targets.is_some_and(|(_, targets)| Elements(targets).any(|item| part(&item))) {
            continue;
        }
        for (_, simple) in Elements(tag).filter(|&(name, _)| name == id::SIMPLE_TAG) {
            let find = |name| {
                Elements(simple)
                    .find(|&(id, _)| id == name)
                    .map(|(_, body)| body)
            };
            let (Some(name), Some(value)) = (find(id::TAG_NAME), find(id::TAG_STRING)) else {
                continue;
            };
            let field = match &*text(name).to_ascii_uppercase() {
                "TITLE" => "title",
                "ARTIST" => "artist",
                "ALBUM" => "album",
                "ALBUM_ARTIST" => "album_artist",
                "COMPOSER" => "composer",
                "GENRE" => "genre",
                "DATE" | "DATE_RELEASED" => "date",
                "COPYRIGHT" => "copyright",
                "PART_NUMBER" | "TRACK" => "track",
                "DISC" => "disc",
                _ => continue,
            };
            about.tags.push(Some(field), value);
        }
    }
}
