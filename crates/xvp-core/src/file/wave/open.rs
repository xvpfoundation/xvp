//! Find out what a file holds, and where its sound lies.

use super::form::{self, Form};
use super::frames::{Row, Search};
use super::{Family, Grid, Sound, Wave};
use crate::file::avi::{self, riff};
use crate::file::id3::{self, Id3};
use crate::file::labels::Labels;
use crate::file::movie;
use crate::file::window::{Need, READ, Window};
use crate::file::{About, File, Format, Host, Only, Step, Track};

/// Every chunk begins with its name and its length.
const HEAD: usize = riff::HEAD;
/// How much each read after the first one has at least.
const PEEK: usize = 16 * 1024;
/// More chunks than any file has.
const MAX_CHUNKS: usize = 1000;
/// The longest description of the sound, and the longest list of tags.
const MAX_FORMAT: usize = 4 * 1024;
const MAX_TAGS: u32 = 256 * 1024;
/// How often to read on for tags behind the sound.
const MAX_LOOKS: usize = 8;
/// A packet of plain samples is one part in this many of a second.
const SHARE: u32 = 40;
/// The longest packet of plain samples.
const MAX_PACKET: u32 = 1024 * 1024;

/// Why a step did not end.
enum Stop {
    /// It has to see these bytes first.
    Need(Need),
    /// The file is not one that this reader can play right.
    Declined,
}

impl From<Need> for Stop {
    fn from(need: Need) -> Self {
        Self::Need(need)
    }
}

/// Where the sound lies, as far as the file goes.
#[derive(Clone, Copy)]
struct Place {
    from: u64,
    to: u64,
    /// How long it is by its own account, if it has one.
    stated: Option<u64>,
}

/// What to look at next.
enum Phase {
    /// The chunks of the file, one after the other.
    Chunks,
    /// A tag in one of them.
    Tag(Id3),
    /// The first frame of MPEG audio, which takes so many bytes a second.
    Frame(Box<Search>, u32),
}

/// Reads what a file says about itself.
pub struct Opening {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    family: Option<Family>,
    /// The next chunk, and how many came before it.
    at: u64,
    chunks: usize,
    /// Where the file ends by its own account.
    end: u64,
    /// How many bytes of sound a long file has.
    long: Option<u64>,
    format: Option<(Track, Form)>,
    /// How many samples each channel has by the account of the file.
    count: Option<u64>,
    /// Which speakers the channels are for.
    speakers: Vec<u8>,
    place: Option<Place>,
    row: Option<Row>,
    /// How often to read on for tags once the file plays.
    looks: usize,
    labels: Labels,
}

impl Opening {
    /// Start with the length of the file.
    pub fn new(size: u64, host: Host) -> Self {
        // The first read may already hold all of the header.
        let mut window = Window::new(size, PEEK);
        let need = window.view(0, READ).err();
        if need.is_none() {
            window = Window::new(0, 0);
        }
        Self {
            window,
            need,
            phase: Phase::Chunks,
            family: None,
            at: 0,
            chunks: 0,
            end: 0,
            long: None,
            format: None,
            count: None,
            speakers: Vec::new(),
            place: None,
            row: None,
            looks: if host.in_order { 0 } else { MAX_LOOKS },
            labels: Labels::default(),
        }
    }

    /// Take in bytes and say what is next.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        loop {
            match self.step() {
                Ok(true) => {}
                Ok(false) => return Step::Done(self.finish()),
                Err(Stop::Declined) => return Step::Done(None),
                Err(Stop::Need(need)) => {
                    if self.is_known() && !matches!(self.phase, Phase::Frame(..)) {
                        let Some(looks) = self.looks.checked_sub(1) else {
                            return Step::Done(self.finish());
                        };
                        self.looks = looks;
                    }
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // False once everything is known.
    fn step(&mut self) -> Result<bool, Stop> {
        let Some(family) = self.family else {
            let head = self.window.view(0, 12)?;
            let family = Family::of(head).ok_or(Stop::Declined)?;
            let (_, size) = Self::head(family, head).ok_or(Stop::Declined)?;
            (self.family, self.at) = (Some(family), 12);
            self.end = HEAD as u64 + u64::from(size);
            return Ok(true);
        };
        match &mut self.phase {
            Phase::Chunks => return self.chunk(family),
            Phase::Tag(tag) => {
                tag.whole(&self.window, &mut self.labels)?;
                self.phase = Phase::Chunks;
            }
            Phase::Frame(search, speed) => {
                let stated = self.place.and_then(|place| place.stated);
                let found = search.run(&self.window, *speed, stated.zip(self.count))?;
                let (first, row) = found.ok_or(Stop::Declined)?;
                let (track, _) = self.format.as_mut().ok_or(Stop::Declined)?;
                (track.codec, track.scale) = (first.codec, first.rate);
                (track.sample_rate, track.channels) = (first.rate, first.channels);
                (self.row, self.phase) = (Some(row), Phase::Chunks);
            }
        }
        Ok(true)
    }

    // Whether the file plays, whatever else it says.
    fn is_known(&self) -> bool {
        self.format.is_some() && self.place.is_some()
    }

    fn head(family: Family, data: &[u8]) -> Option<([u8; 4], u32)> {
        let (name, size) = riff::head(data)?;
        let first = matches!(family, Family::Aiff { .. });
        Some((name, if first { size.swap_bytes() } else { size }))
    }

    // The first bytes of the chunk that is next.
    fn body(&self, size: u32, most: usize) -> Result<&[u8], Need> {
        let count = usize::try_from(size).unwrap_or(most).min(most);
        let view = self.window.view(self.at, HEAD + count)?;
        Ok(view.get(HEAD..).unwrap_or_default())
    }

    // One chunk of the file. False after the last one.
    fn chunk(&mut self, family: Family) -> Result<bool, Stop> {
        let head = Self::head(family, self.window.view(self.at, HEAD)?);
        let Some((name, size)) = head.filter(|(name, _)| self.chunks < MAX_CHUNKS && spelled(name))
        else {
            return Ok(false);
        };
        let start = self.at + HEAD as u64;
        let mut end = start.saturating_add(size.into());
        match (family, &name) {
            // Nothing behind the sound tells what it is.
            (_, b"fmt " | b"data" | b"COMM" | b"SSND") if self.is_known() => {}
            (Family::Wav { .. }, b"fmt ") => {
                let format = form::wav(self.body(size, MAX_FORMAT)?);
                self.know(format.ok_or(Stop::Declined)?)?;
            }
            (Family::Aiff { named }, b"COMM") => {
                let format = form::aiff(self.body(size, MAX_FORMAT)?, named);
                let (track, form, count) = format.ok_or(Stop::Declined)?;
                self.know((track, form))?;
                self.count = Some(count.into()).filter(|&count| count > 0);
            }
            (Family::Wav { long: true }, b"ds64") => {
                let sizes = self.body(size, 24)?;
                let known = |at| riff::long(sizes, at).filter(|&number| number > 0);
                let [all, sound, count] = [0, 8, 16].map(known);
                self.end = all.unwrap_or_default().saturating_add(HEAD as u64);
                (self.long, self.count) = (sound, count);
            }
            (Family::Wav { .. }, b"fact") => {
                let count = riff::word(self.body(size, 4)?, 0);
                // Long files have it elsewhere, and others do not know it.
                let count = count.filter(|&count| !matches!(count, 0 | u32::MAX));
                self.count = count.map(u64::from).or(self.count);
            }
            (Family::Wav { .. }, b"data") => end = self.listen(start, start, size)?,
            (Family::Aiff { .. }, b"SSND") => {
                // The first sample can lie further on, so that it begins a block of a disk.
                let body = self.window.view(self.at, HEAD + 8)?;
                let skip = movie::word(body, HEAD).ok_or(Stop::Declined)?;
                let from = start + 8 + u64::from(skip);
                end = self.listen(start, from, size)?;
            }
            (Family::Aiff { .. }, b"CHAN") => {
                // QuickTime has the same behind four bytes for a version.
                self.speakers = [&[0; 4], self.body(size, MAX_FORMAT)?].concat();
            }
            (Family::Wav { .. }, b"LIST") if size <= MAX_TAGS => {
                let list = self.window.view(self.at, HEAD + size as usize)?;
                if let Some(list) = list.get(HEAD..).and_then(|list| list.strip_prefix(b"INFO")) {
                    avi::tags(list, &mut self.labels.tags);
                }
            }
            (Family::Aiff { .. }, b"NAME" | b"AUTH" | b"(c) ") => {
                let field = match &name {
                    b"NAME" => "title",
                    b"AUTH" => "artist",
                    _ => "copyright",
                };
                let text = avi::text(self.body(size, MAX_FORMAT)?);
                self.labels.tags.push(Some(field), text.as_bytes());
            }
            (_, b"id3 " | b"ID3 ") => {
                if let Some(mut tag) = Id3::new(self.body(size, id3::HEAD)?, start) {
                    tag.end = tag.end.min(end);
                    self.phase = Phase::Tag(tag);
                }
            }
            _ => {}
        }
        self.at = end.saturating_add(end % 2);
        self.chunks += 1;
        Ok(true)
    }

    // Take the description of the sound. A second one would leave open which one counts.
    fn know(&mut self, format: (Track, Form)) -> Result<(), Stop> {
        if self.format.is_some() {
            return Err(Stop::Declined);
        }
        self.format = Some(format);
        Ok(())
    }

    // Find out where the sound ends, which lies in a chunk that has `size` bytes from
    // `start` on. The place where the next chunk begins.
    fn listen(&mut self, start: u64, from: u64, size: u32) -> Result<u64, Stop> {
        let file = self.window.size();
        let size = match (self.long, size) {
            // The chunk itself has no room for it.
            (Some(long), _) => Some(long),
            // Nobody knew it when the file was written.
            (None, u32::MAX) => None,
            (None, 0) => {
                // Behind a chunk of nothing, the file goes on with another one.
                let next = self.window.view(self.at, 2 * HEAD)?;
                let next = next.get(HEAD..).and_then(riff::head);
                let empty = next.is_none_or(|(name, _)| spelled(&name));
                if empty && self.end > start && self.end <= file {
                    return Ok(start);
                }
                None
            }
            (None, size) => Some(size.into()),
        };
        let end = size.map_or(file, |size| start.saturating_add(size));
        let to = end.min(file);
        if self.place.is_some() || from >= to {
            return Err(Stop::Declined);
        }
        if let Some((track, _)) = &self.format
            && form::disguised(track.codec, self.window.view(self.at, PEEK)?)
        {
            return Err(Stop::Declined);
        }
        self.place = Some(Place {
            from,
            to,
            stated: size.map(|_| end - from),
        });
        if let Some((_, Form::Frames { speed })) = self.format {
            self.phase = Phase::Frame(Box::new(Search::new(from, to)), speed);
        }
        Ok(end)
    }

    fn finish(&mut self) -> Option<File> {
        let ((mut track, form), place) = self.format.take().zip(self.place)?;
        let family = self.family?;
        let bytes = place.to - place.from;
        let grid = |size: u32, samples: u32, group: u32| Grid {
            at: place.from,
            size,
            samples,
            group,
            parts: bytes / u64::from(size),
            total: 0,
        };
        let (sound, total) = match form {
            Form::Plain(size) => {
                let group = track.sample_rate / SHARE;
                let mut grid = grid(size, 1, group.min(MAX_PACKET / size).max(1));
                // Only AIFF counts them itself. Else the number is about something packed.
                if let (Family::Aiff { .. }, Some(count)) = (family, self.count) {
                    grid.parts = grid.parts.min(count);
                }
                grid.total = grid.parts;
                (Sound::Grid(grid), grid.total)
            }
            Form::Blocks { size, samples } => {
                let mut grid = grid(size, samples, 1);
                grid.total = grid.parts.checked_mul(samples.into())?;
                // The last block is full, whether or not there was enough for it.
                let count = self.count.filter(|count| {
                    let less = grid.total.checked_sub(*count);
                    less.is_some_and(|less| less < samples.into())
                });
                grid.total = count.unwrap_or(grid.total);
                (Sound::Grid(grid), grid.total)
            }
            Form::Frames { .. } => {
                let row = self.row.take()?;
                let total = row.total;
                (Sound::Frames(row), total)
            }
        };
        if !self.speakers.is_empty() {
            track.record(*b"chan", &self.speakers);
        }
        let duration = total as f64 / f64::from(track.scale);
        (total > 0).then(|| File {
            about: About {
                tracks: vec![track],
                ..std::mem::take(&mut self.labels).about(duration)
            },
            format: Format::Wave(Only::new(Wave {
                family,
                size: self.window.size(),
                sound,
            })),
        })
    }
}

/// Whether these can be the letters of a name.
fn spelled(name: &[u8; 4]) -> bool {
    name.iter().all(|letter| (b' '..=b'~').contains(letter))
}
