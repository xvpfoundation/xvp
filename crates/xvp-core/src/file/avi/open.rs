//! Find out what a file holds, and where all its chunks are.

use super::frames::{self, Cutter, Frame, Place};
use super::index::{self, Chunk, LIST, List, Named, OLD};
use super::order::{self, Coding};
use super::riff::{self, Chunks, HEAD};
use super::track::{self, Form, Header};
use super::{Avi, MAX_HEAD, PEEK, Stream, mpeg4};
use crate::file::matroska::{VP9_HEAD, describe_vp9, level_vp9, vp9, vp9_profile};
use crate::file::track::ratio;
use crate::file::window::{Need, READ, Window};
use crate::file::{About, File, Format, Host, Kind, Step, Tags, Track};
use crate::transmux::{AvcLayout, avc_signal};

/// The longest header and list of tags worth reading.
const MAX_HEADER: u64 = 8 * 1024 * 1024;
const MAX_TAGS: u64 = 256 * 1024;
/// The longest old index. It lists more than a day.
const MAX_INDEX: u64 = 32 * 1024 * 1024;
/// As many chunks as that index can list.
const MAX_CHUNKS: usize = MAX_INDEX as usize / OLD;
/// Parts of a file next to each other. One has a few, and one more for each
/// gigabyte or so.
const MAX_PARTS: usize = 1000;
/// How many pictures at the end can turn out to be no start.
const MAX_FALSE: usize = 8;
/// How far to look for the first frame of sound.
const MAX_SEARCH: u64 = 64 * 1024;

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

/// A stream on its way to be known.
struct Draft {
    header: Header,
    /// The list from the header, and its entries.
    index: Option<(List, Vec<u8>)>,
    stream: Stream,
}

/// The way through all lists of OpenDML.
#[derive(Clone, Copy, Default)]
struct Row {
    stream: usize,
    /// The entry in the header.
    above: usize,
    /// The list that it names, once it is known, and the next entry there.
    list: Option<List>,
    below: u32,
}

/// What to look at next. A window shows one place at a time, so each of these looks at
/// one place only.
enum Phase {
    /// The parts of the file, one after the other.
    Parts,
    /// The first entry of the old index.
    Old,
    /// The chunk that it names, if places count from there.
    Base(Named, u64),
    /// All entries from here on, with places that count from there.
    Entries(u64, u64),
    Lists(Row),
    /// Whether the index tells the truth about the last chunk of a stream.
    Last(usize),
    /// The same for the first one, which also says more about the stream.
    First(usize),
    /// The first frame of sound.
    Frame(usize, Box<Cutter>),
    /// The last picture before this place where a decoder can start, and how many more
    /// of them to look at.
    Key(usize, usize, usize),
}

/// Reads what a file says about itself.
pub struct Opening {
    host: Host,
    window: Window,
    need: Option<Need>,
    phase: Phase,
    at: u64,
    /// How many parts came before.
    parts: usize,
    /// Where the media begin.
    media: Option<u64>,
    /// Where the old index begins and ends.
    old: Option<(u64, u64)>,
    /// Whether the file goes on beyond what the old index can reach.
    more: bool,
    about: About,
    drafts: Vec<Draft>,
}

impl Opening {
    /// Start with the length of the file.
    pub(in crate::file) fn new(size: u64, host: Host) -> Self {
        // The first read may already hold all of the header.
        let mut window = Window::new(size, PEEK);
        let need = window.view(0, READ).err();
        if need.is_none() {
            window = Window::new(0, 0);
        }
        Self {
            host,
            window,
            need,
            phase: Phase::Parts,
            at: 12,
            parts: 0,
            media: None,
            old: None,
            more: false,
            about: About::default(),
            drafts: Vec::new(),
        }
    }

    /// Take in bytes and say what is next.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        loop {
            match self.step() {
                Ok(false) => {}
                Ok(true) => return Step::Done(self.finish()),
                Err(Stop::Declined) => return Step::Done(None),
                Err(Stop::Need(need)) => {
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // True once everything is known.
    fn step(&mut self) -> Result<bool, Stop> {
        self.phase = match &mut self.phase {
            Phase::Parts => {
                if self.part()? {
                    return Ok(false);
                }
                self.choose()?
            }
            Phase::Old => self.first()?,
            Phase::Base(named, base) => {
                let Named::Media(entry) = named else {
                    return Err(Stop::Declined);
                };
                let place = *base + u64::from(entry.at);
                let head = riff::head(self.window.view(place, HEAD)?);
                match (head == Some((entry.name, entry.size)), self.old) {
                    (true, Some((at, _))) => Phase::Entries(at, *base),
                    (false, Some(_)) if *base > 0 => {
                        *base = 0;
                        return Ok(false);
                    }
                    _ => return Err(Stop::Declined),
                }
            }
            &mut Phase::Entries(at, base) => self.entries(at, base)?,
            Phase::Lists(row) => {
                let mut row = *row;
                let more = self.list(&mut row)?;
                if more {
                    Phase::Lists(row)
                } else {
                    Phase::Last(0)
                }
            }
            &mut Phase::Last(index) => {
                let Some(draft) = self.drafts.get(index) else {
                    return Ok(true);
                };
                let last = draft.stream.chunks.iter().rfind(|chunk| chunk.size > 0);
                self.verify(index, last)?;
                Phase::First(index)
            }
            &mut Phase::First(index) => self.look(index)?,
            Phase::Frame(index, cutter) => {
                let index = *index;
                if cutter.at() > MAX_SEARCH {
                    return Err(Stop::Declined);
                }
                let Draft { header, stream, .. } = &mut self.drafts[index];
                let first = cutter.next(&self.window, &stream.chunks)?;
                let (place, frame) = first.ok_or(Stop::Declined)?;
                (stream.alike, stream.head) = (cutter.alike(), frame.head);
                hear(&mut header.track, stream, place, frame).ok_or(Stop::Declined)?;
                Phase::Last(index + 1)
            }
            &mut Phase::Key(index, before, left) => {
                // An index also names pictures that need the headers from the start, or
                // that others after them look past. A few of them cost nothing, but
                // with many a seek would begin far away.
                let stream = &self.drafts[index].stream;
                let key = stream.key(before).filter(|_| left > 0);
                let key = key.ok_or(Stop::Declined)?;
                let coding = stream.coding.as_ref().ok_or(Stop::Declined)?;
                let head = stream.head(&self.window, key, coding)?;
                if head.is_some_and(|head| head.starts()) {
                    Phase::Last(index + 1)
                } else {
                    Phase::Key(index, key, left - 1)
                }
            }
        };
        Ok(false)
    }

    // One part of the file. False after the last one.
    fn part(&mut self) -> Result<bool, Stop> {
        let head = self.window.view(self.at, HEAD + 4)?;
        let part = riff::head(head).filter(|(name, _)| name != b"\0\0\0\0");
        let Some((name, size)) = part else {
            return Ok(false);
        };
        // One that is too short for its kind has none.
        let kind = riff::id(head, HEAD)
            .filter(|_| size >= 4)
            .unwrap_or_default();
        let start = self.at + HEAD as u64;
        let end = start.saturating_add(size.into());
        let whole = end <= self.window.size();
        match (&name, &kind) {
            // From here on everything repeats for each further gigabyte.
            (b"RIFF", _) => {
                self.more = true;
                return Ok(false);
            }
            (b"LIST", b"hdrl") if self.drafts.is_empty() && self.media.is_none() => {
                if !whole || u64::from(size) > MAX_HEADER {
                    return Err(Stop::Declined);
                }
                self.window.pin(self.at);
                let list = self.window.view(start, size as usize)?;
                let drafts = drafts(&list[4..], self.host.equipped);
                self.drafts = drafts.ok_or(Stop::Declined)?;
            }
            (b"LIST", b"INFO") if whole && u64::from(size) <= MAX_TAGS => {
                self.window.pin(self.at);
                let list = self.window.view(start, size as usize)?;
                tags(&list[4..], &mut self.about.tags);
            }
            (b"LIST", b"movi") => {
                self.media.get_or_insert(start);
            }
            (b"idx1", _) if whole => {
                self.old.get_or_insert((start, end));
            }
            // Media outside of their list, so its length is wrong.
            _ if self.media.is_some() && riff::stream(&name).is_some() => {
                return Err(Stop::Declined);
            }
            _ => {}
        }
        self.at = end.saturating_add(u64::from(size % 2));
        self.parts += 1;
        if self.parts > MAX_PARTS {
            return Err(Stop::Declined);
        }
        Ok(true)
    }

    // Decide which index to read.
    fn choose(&self) -> Result<Phase, Stop> {
        let used = |draft: &Draft| draft.index.as_ref().is_some_and(|(list, _)| list.count > 0);
        if self.drafts.is_empty() || self.media.is_none() {
            return Err(Stop::Declined);
        }
        if self.drafts.iter().all(used) {
            return Ok(Phase::Lists(Row::default()));
        }
        // The old one only reaches as far as the first gigabyte.
        let old = self
            .old
            .filter(|&(at, end)| end - at <= MAX_INDEX && !self.more);
        old.map(|_| Phase::Old).ok_or(Stop::Declined)
    }

    // Places count from the list of media, or from the start of the file. Only the
    // chunk that lies there can tell, so find one to look for.
    fn first(&self) -> Result<Phase, Stop> {
        let ((at, end), media) = self.old.zip(self.media).ok_or(Stop::Declined)?;
        let count = usize::try_from(end - at).unwrap_or(READ).min(READ);
        let (rows, _) = self.window.view(at, count)?.as_chunks();
        let first = rows
            .iter()
            .map(index::old)
            .find(|named| *named != Named::Nothing);
        first
            .map(|named| Phase::Base(named, media))
            .ok_or(Stop::Declined)
    }

    // Read a part of the old index.
    fn entries(&mut self, at: u64, base: u64) -> Result<Phase, Stop> {
        let (_, end) = self.old.ok_or(Stop::Declined)?;
        let count = usize::try_from(end - at).unwrap_or(READ).min(READ);
        // What is left at the end is less than an entry.
        let (rows, _) = self.window.view(at, count)?.as_chunks::<OLD>();
        for row in rows {
            let entry = match index::old(row) {
                Named::Media(entry) => entry,
                Named::Nothing => continue,
                Named::Damaged => return Err(Stop::Declined),
            };
            let chunk = Chunk {
                at: base + u64::from(entry.at) + HEAD as u64,
                size: entry.size,
                key: entry.key,
            };
            let draft = self.drafts.get_mut(entry.stream);
            let draft = draft.filter(|_| chunk.within(self.window.size()));
            draft.ok_or(Stop::Declined)?.stream.chunks.push(chunk);
        }
        let next = at + count as u64;
        Ok(if next < end {
            Phase::Entries(next, base)
        } else {
            Phase::Last(0)
        })
    }

    // Read a part of a list of OpenDML. False after the last one.
    fn list(&mut self, row: &mut Row) -> Result<bool, Stop> {
        let total: usize = self
            .drafts
            .iter()
            .map(|draft| draft.stream.chunks.len())
            .sum();
        let size = self.window.size();
        let Some(draft) = self.drafts.get_mut(row.stream) else {
            return Ok(false);
        };
        let (top, entries) = draft.index.as_ref().ok_or(Stop::Declined)?;
        let chunks = &mut draft.stream.chunks;
        let mut take = |list: &List, rows: &[u8]| {
            let rows = rows.chunks_exact(list.width);
            if total + rows.len() > MAX_CHUNKS {
                return Err(Stop::Declined);
            }
            for row in rows {
                let chunk = list.chunk(row).filter(|chunk| chunk.within(size));
                chunks.push(chunk.ok_or(Stop::Declined)?);
            }
            Ok(())
        };
        let next = Row {
            stream: row.stream + 1,
            ..Row::default()
        };
        if !top.above {
            take(top, entries)?;
            *row = next;
            return Ok(true);
        }
        let Some(entry) = entries.chunks_exact(top.width).nth(row.above) else {
            *row = next;
            return Ok(true);
        };
        let at = index::below(entry).filter(|&at| at < size);
        let at = at.ok_or(Stop::Declined)?;
        let Some(list) = row.list else {
            let head = self.window.view(at, HEAD + LIST)?;
            let (_, length) = riff::head(head).ok_or(Stop::Declined)?;
            let list = List::read(&head[HEAD..], row.stream).filter(|list| {
                let entries = u64::from(list.count) * list.width as u64;
                !list.above && entries + LIST as u64 <= length.into()
            });
            row.list = Some(list.ok_or(Stop::Declined)?);
            return Ok(true);
        };
        let count = (list.count - row.below).min((READ / list.width) as u32);
        let from = at + (HEAD + LIST) as u64 + u64::from(row.below) * list.width as u64;
        let bytes = count as usize * list.width;
        let rows = self.window.view(from, bytes)?;
        if rows.len() < bytes {
            return Err(Stop::Declined);
        }
        take(&list, rows)?;
        row.below += count;
        if row.below == list.count {
            (row.above, row.below, row.list) = (row.above + 1, 0, None);
        }
        Ok(true)
    }

    // See whether a chunk of a stream is where the index says. A stream needs one.
    fn verify(&self, index: usize, chunk: Option<&Chunk>) -> Result<(), Stop> {
        let chunk = chunk.ok_or(Stop::Declined)?;
        let at = chunk.at.checked_sub(HEAD as u64).ok_or(Stop::Declined)?;
        let (name, size) = riff::head(self.window.view(at, HEAD)?).ok_or(Stop::Declined)?;
        if riff::stream(&name) == Some(index) && size == chunk.size {
            Ok(())
        } else {
            Err(Stop::Declined)
        }
    }

    // Look at the first chunk of a stream, and learn from it what the header does not
    // say.
    fn look(&mut self, index: usize) -> Result<Phase, Stop> {
        let stream = &self.drafts[index].stream;
        let first = stream.full(0).ok_or(Stop::Declined)?;
        self.window
            .pin(stream.chunks[first].at.saturating_sub(HEAD as u64));
        let stream = &self.drafts[index].stream;
        self.verify(index, stream.chunks.get(first))?;
        let begin = |most| stream.view(&self.window, first, most);
        let form = stream.form;
        let track = &self.drafts[index].header.track;
        let mut coding = None;
        let mut track = track.clone();
        let frames = match form {
            Form::Frames(kind) => Some(kind),
            Form::Whole if track.codec == "aac" => {
                // Some writers leave the heads on, although the header says that there
                // are none.
                let kind = frames::Kind::Aac;
                frames::read(kind, begin(PEEK)?).map(|_| kind)
            }
            _ => None,
        };
        if let Some(kind) = frames {
            let cutter = Cutter::new(kind, None, Place::default());
            return Ok(Phase::Frame(index, Box::new(cutter)));
        }
        match form {
            Form::Mpeg4 => {
                // The headers are in one place or the other, and often in both.
                let config = match mpeg4::headers(&track.config) {
                    Some(config) => config.to_vec(),
                    None => mpeg4::headers(begin(PEEK)?).ok_or(Stop::Declined)?.to_vec(),
                };
                let shape = mpeg4::shape(&config).ok_or(Stop::Declined)?;
                (track.width, track.height) = (shape.width, shape.height);
                fit(&mut track, shape.aspect);
                track.config = config;
            }
            Form::Avc => {
                // Parts have start codes, or a length if the header has a record of
                // the kind that MP4 files have. One byte would be no length.
                let data = begin(MAX_HEAD)?;
                let record = track.config.first() == Some(&1) && !data.starts_with(&[0, 0, 0, 1]);
                let sequence;
                let prefix = if record {
                    sequence = &track.config[..];
                    usize::from(*sequence.get(4).ok_or(Stop::Declined)? & 3) + 1
                } else {
                    track.config = order::headers(data).ok_or(Stop::Declined)?.to_vec();
                    let mut units = order::units(&track.config);
                    sequence = units
                        .find(|unit| unit.first().is_some_and(|kind| kind & 31 == 7))
                        .ok_or(Stop::Declined)?;
                    0
                };
                let (profile, level) = (sequence.get(1), sequence.get(3));
                // Without these there is no way to tell when a picture is shown.
                let layout = AvcLayout::read(&track.config).filter(|layout| {
                    let held = layout.held;
                    held == Some(0) || held.is_some() && layout.low_bits.is_some()
                });
                let (Some(layout), Some(&profile), Some(&level)) = (layout, profile, level) else {
                    return Err(Stop::Declined);
                };
                (track.profile, track.level) = (profile.into(), level.into());
                (track.width, track.height) = layout.size;
                if let Some(signal) = avc_signal(&track.config) {
                    let (width, height) = signal.aspect.unwrap_or((1, 1));
                    fit(&mut track, ratio(width, height));
                    let color = [signal.primaries, signal.transfer, signal.matrix];
                    let [primaries, transfer, matrix] = color.map(|code| code as u16);
                    let range = signal.full.into();
                    track.color = Some([primaries, transfer, matrix, range]);
                }
                let found = Coding { layout, prefix };
                let head = order::Head::read(begin(MAX_HEAD)?, &found);
                head.filter(order::Head::starts).ok_or(Stop::Declined)?;
                coding = Some(found);
            }
            Form::Whole if track.codec == "vp9" => {
                let frame = begin(VP9_HEAD)?;
                vp9_profile(frame).ok_or(Stop::Declined)?;
                vp9(&mut track, &[], None, None);
                describe_vp9(&mut track, frame);
            }
            Form::Samples { size, count } => {
                // One that ends within a sample would turn all that follow into noise. A block of
                // ADPCM is smaller than its samples, and begins anew with every chunk.
                let sample = (size / count).max(1);
                let whole = |chunk: &Chunk| chunk.size.is_multiple_of(sample);
                if !stream.chunks.iter().all(whole) {
                    return Err(Stop::Declined);
                }
            }
            Form::Whole | Form::Frames(_) => {}
        }
        let draft = &mut self.drafts[index];
        if track.kind == Kind::Video && draft.stream.key(usize::MAX).is_none() {
            return Err(Stop::Declined);
        }
        draft.header.track = track;
        draft.stream.coding = coding;
        Ok(if form == Form::Avc {
            Phase::Key(index, usize::MAX, MAX_FALSE)
        } else {
            Phase::Last(index + 1)
        })
    }

    fn finish(&mut self) -> Option<File> {
        let mut about = std::mem::take(&mut self.about);
        let mut streams = Vec::new();
        let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
        for Draft {
            header: Header { mut track, .. },
            mut stream,
            ..
        } in std::mem::take(&mut self.drafts)
        {
            let (start, end) = stream.span()?;
            (from, to) = (from.min(track.seconds(start)), to.max(track.seconds(end)));
            if track.kind == Kind::Video {
                let pictures = f64::from(track.scale) / f64::from(stream.clock.step);
                track.rate = pictures / stream.pace() as f64;
                level_vp9(&mut track);
            }
            let bytes = stream.chunks.iter().map(|chunk| u64::from(chunk.size));
            track.weigh(bytes.sum(), track.seconds(end - start));
            // Sound can start anywhere, and not every writer says so.
            if track.kind == Kind::Audio {
                for chunk in &mut stream.chunks {
                    chunk.key = true;
                }
            }
            about.tracks.push(track);
            streams.push(stream);
        }
        (about.origin, about.duration) = (from, to - from);
        (about.duration > 0.).then(|| File {
            about,
            format: Format::Avi(Avi {
                size: self.window.size(),
                streams,
            }),
        })
    }
}

// Take the shape of a sample from the pictures. Some writers only tell the file, and
// some only the decoder.
fn fit(track: &mut Track, aspect: (u32, u32)) {
    if aspect != (1, 1) || track.aspect == (0, 0) {
        track.aspect = aspect;
    }
}

// Take what the first frame of a sound says. None if the header says something else.
fn hear(track: &mut Track, stream: &Stream, place: Place, frame: Frame) -> Option<()> {
    let mut samples = f64::from(frame.samples);
    if stream.clock.bytes {
        samples /= f64::from(frame.size);
    } else {
        // Each chunk has to be a frame of its own.
        let first = stream.chunks.get(stream.full(0)?)?;
        (place.before == 0 && first.size == frame.size).then_some(())?;
    }
    stream
        .clock
        .lasts(track, samples, frame.rate)
        .then_some(())?;
    track.codec = frame.codec;
    (track.sample_rate, track.channels) = (frame.rate, frame.channels);
    if let Some(config) = frame.config {
        track.describe_aac(&config)?;
        track.config = config.to_vec();
    }
    Some(())
}

// The streams that the header describes. None if it has any that this reader cannot
// play, since another player might.
fn drafts(list: &[u8], equipped: bool) -> Option<Vec<Draft>> {
    let mut drafts = Vec::new();
    let lists = Chunks(list).filter(|(name, _)| name == b"LIST");
    for list in lists.filter_map(|(_, body)| body.strip_prefix(b"strl")) {
        let header = track::read(list, equipped)?;
        let index = match Chunks(list).find(|(name, _)| name == b"indx") {
            None => None,
            Some((_, body)) => {
                let list = List::read(body, drafts.len())?;
                let length = list.width.checked_mul(list.count as usize)?;
                Some((list, body.get(LIST..)?.get(..length)?.to_vec()))
            }
        };
        let stream = Stream {
            chunks: Vec::new(),
            clock: header.clock,
            form: header.form,
            coding: None,
            alike: None,
            head: 0,
        };
        drafts.push(Draft {
            header,
            index,
            stream,
        });
    }
    Some(drafts).filter(|drafts| !drafts.is_empty())
}

/// Tags by the names that Microsoft gave them.
pub fn tags(list: &[u8], tags: &mut Tags) {
    for (name, body) in Chunks(list) {
        let field = match &name {
            b"INAM" => "title",
            b"IART" => "artist",
            b"IPRD" => "album",
            b"IGNR" => "genre",
            b"ICRD" => "date",
            b"ICOP" => "copyright",
            b"IPRT" | b"ITRK" => "track",
            _ => continue,
        };
        tags.push(Some(field), track::text(body).as_bytes());
    }
}
