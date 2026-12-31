//! Find out what a file holds, and where its frames begin.

use super::frame::Info;
use super::last::Last;
use super::seek::Point;
use super::walk::Walk;
use super::{Clock, Flac, MARK, comments};
use crate::file::chapters::Chapters;
use crate::file::id3::{self, Id3};
use crate::file::labels::Labels;
use crate::file::movie::word;
use crate::file::track::{Kind, Track};
use crate::file::wave;
use crate::file::window::{Need, READ, Window};
use crate::file::{File, Format, Host, Only, Step, Tags};

/// Every block begins with its kind and its length.
const HEAD: usize = 4;
/// How much each read after the first one has at least.
const PEEK: usize = 32 * 1024;
/// More blocks than any file has, and tags in front of them.
const MAX_BLOCKS: usize = 1000;
/// The most tags to read. A picture can hide among them, and be much longer.
const MAX_COMMENTS: usize = 256 * 1024 - HEAD;
/// The longest index. That is one of 40 hours, with an entry for every ten seconds.
const MAX_INDEX: usize = 256 * 1024 - HEAD;
/// What comes before a picture is not longer than this.
const MAX_NOTE: usize = 4 * 1024;
/// How far to look for the first frame.
const MAX_SEARCH: u64 = 256 * 1024;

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

/// What to look at next.
enum Phase {
    /// What stands in front of the file.
    Mark,
    Tag(Id3),
    /// The blocks of the header, one after the other.
    Blocks,
    /// The first frame.
    First(Walk),
    /// The last one.
    Last(Last),
}

/// Reads what a file says about itself.
pub struct Opening {
    window: Window,
    need: Option<Need>,
    host: Host,
    phase: Phase,
    /// The next block, and how many came before it.
    at: u64,
    blocks: usize,
    info: Option<Info>,
    track: Track,
    index: Vec<Point>,
    tags: Tags,
    chapters: Chapters,
    /// Tags of the kind that does not belong into such a file, and all pictures.
    labels: Labels,
    /// What the first frame says.
    clock: Option<(Clock, Point)>,
    /// The end of the sound.
    end: Point,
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
            host,
            phase: Phase::Mark,
            at: 0,
            blocks: 0,
            info: None,
            track: Track::new(Kind::Audio, 1),
            index: Vec::new(),
            tags: Tags::default(),
            chapters: Chapters::default(),
            labels: Labels::default(),
            clock: None,
            end: Point { at: size, time: 0 },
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
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // False once everything is known.
    fn step(&mut self) -> Result<bool, Stop> {
        match &mut self.phase {
            Phase::Mark => {
                let head = self.window.view(self.at, id3::HEAD)?;
                if head.starts_with(MARK) {
                    self.at += MARK.len() as u64;
                    self.phase = Phase::Blocks;
                } else {
                    let tag = Id3::new(head, self.at);
                    let tag = tag.filter(|_| self.blocks < MAX_BLOCKS);
                    self.phase = Phase::Tag(tag.ok_or(Stop::Declined)?);
                }
            }
            Phase::Tag(tag) => {
                tag.whole(&self.window, &mut self.labels)?;
                self.at = tag.end;
                self.blocks += 1;
                self.phase = Phase::Mark;
            }
            Phase::Blocks => self.block()?,
            Phase::First(walk) => {
                let info = self.info.ok_or(Stop::Declined)?;
                let first = walk.next(&self.window, &info).or_else(|need| {
                    // All that the first frame can have, in one read.
                    let all = usize::try_from(info.longest(info.most)).unwrap_or(READ);
                    self.window.view(walk.at(), all.min(READ))?;
                    Err(need)
                });
                let first = first?.ok_or(Stop::Declined)?;
                let clock = Clock::new(&info, &first).ok_or(Stop::Declined)?;
                let time = clock.time(&first.head);
                let start = Point { at: first.at, time };
                self.clock = Some((clock, start));
                self.end.time = time + u64::from(first.head.samples);
                return Ok(self.look(&info, start));
            }
            Phase::Last(last) => {
                let info = self.info.ok_or(Stop::Declined)?;
                let (clock, _) = self.clock.ok_or(Stop::Declined)?;
                let end = last.find(&self.window, &info, clock)?;
                let time = if end.time > 0 { end.time } else { info.total };
                if time == 0 {
                    return Err(Stop::Declined);
                }
                self.end.at = end.at;
                self.end.time = self.end.time.max(time);
                return Ok(false);
            }
        }
        Ok(true)
    }

    // Look for the last frame if the header is no help. False if there is no need to.
    fn look(&mut self, info: &Info, first: Point) -> bool {
        let size = self.window.size();
        // Between nearly nothing and all of what the samples take without any packing.
        let plain = u128::from(info.total) * u128::from(info.channels * info.bits) / 8;
        let sound = u128::from(size - first.at);
        let likely = info.total > 0
            && sound < 2 * plain + u128::from(info.longest(info.most))
            && plain < 20 * sound;
        // A cut from another file still has the length of that one.
        if likely && first.time == 0 && !self.host.nearby {
            self.end.time = self.end.time.max(info.total);
            return false;
        }
        self.phase = Phase::Last(Last::new(first, size, info));
        true
    }

    // One block of the header.
    fn block(&mut self) -> Result<(), Stop> {
        let head = self.window.view(self.at, HEAD)?.first_chunk::<HEAD>();
        let &[kind, sizes @ ..] = head.ok_or(Stop::Declined)?;
        let size = sizes
            .iter()
            .fold(0, |sum, &byte| sum << 8 | usize::from(byte));
        let start = self.at + HEAD as u64;
        let body = |most: usize| {
            let view = self.window.view(self.at, HEAD + size.min(most))?;
            Ok::<_, Need>(view.get(HEAD..).unwrap_or_default())
        };
        // Nothing means anything before the first one.
        match (kind & 0x7f, &self.info) {
            (0, None) => {
                let data = body(Info::SIZE + 1)?;
                let info = Info::read(data).ok_or(Stop::Declined)?;
                self.track = Track::new(Kind::Audio, info.rate);
                self.track.codec = "flac";
                self.track.config = data.to_vec();
                (self.track.sample_rate, self.track.channels) = (info.rate, info.channels);
                self.info = Some(info);
            }
            (0 | 0x7f, _) | (_, None) => return Err(Stop::Declined),
            (3, _) if size <= MAX_INDEX => {
                let (entries, _) = body(size)?.as_chunks::<18>();
                // The places count from the first frame, which is not known yet.
                let entry = |entry: &[u8; 18]| {
                    let (time, rest) = entry.split_first_chunk()?;
                    let time = u64::from_be_bytes(*time);
                    let at = u64::from_be_bytes(*rest.first_chunk()?);
                    // Some are only there to be used later.
                    (time < u64::MAX).then_some(Point { at, time })
                };
                self.index = entries.iter().filter_map(entry).collect();
            }
            (4, _) => {
                let data = body(MAX_COMMENTS)?;
                comments::read(data, &mut self.tags);
                comments::chapters(data, &mut self.chapters);
                if let Some(speakers) = comments::speakers(data) {
                    wave::place(&mut self.track, speakers);
                }
            }
            (6, _) => {
                let data = body(MAX_NOTE)?;
                if let Some((shows, begin)) = picture(data) {
                    let from = start + begin as u64;
                    let end = from + word(data, begin - 4).map_or(0, u64::from);
                    let data = data.get(begin..).unwrap_or_default();
                    if end <= start + size as u64 {
                        self.labels.show(data, from, end, shows == 3);
                    }
                }
            }
            _ => {}
        }
        self.at = start + size as u64;
        self.blocks += 1;
        let (size, info) = (self.window.size(), self.info);
        if self.at >= size || self.blocks > MAX_BLOCKS {
            return Err(Stop::Declined);
        }
        if let Some(info) = info.filter(|_| kind & 0x80 != 0) {
            for point in &mut self.index {
                point.at = point.at.saturating_add(self.at);
            }
            // An index without an order is none.
            let orderly = |a: &Point, b: &Point| a.at < b.at && a.time < b.time;
            if !self.index.is_sorted_by(orderly) {
                self.index.clear();
            }
            let to = self.at + MAX_SEARCH + 2 * info.longest(info.most);
            self.phase = Phase::First(Walk::new(self.at, to.min(size), to >= size));
        }
        Ok(())
    }

    fn finish(&mut self) -> Option<File> {
        let (info, (clock, start)) = self.info.zip(self.clock)?;
        let duration = (self.end.time - start.time) as f64 / f64::from(info.rate);
        let mut about = std::mem::take(&mut self.labels).about(duration);
        let foreign = std::mem::replace(&mut about.tags, std::mem::take(&mut self.tags));
        for (field, text) in foreign.text {
            about.tags.push(Some(field), text.as_bytes());
        }
        about.origin = start.time as f64 / f64::from(info.rate);
        let chapters = std::mem::take(&mut self.chapters).in_order(about.origin + duration);
        // Those of a foreign tag only count if the file has none of its own.
        if !chapters.is_empty() {
            about.chapters = chapters;
        }
        about.tracks.push(self.track.clone());
        let samples = u128::from(self.end.time - start.time).max(info.most.into());
        let bytes = self.end.at.saturating_sub(start.at);
        let frame = u128::from(bytes) * u128::from(info.most) / samples;
        Some(File {
            about,
            format: Format::Flac(Only::new(Flac {
                info,
                clock,
                start,
                end: self.end,
                index: std::mem::take(&mut self.index),
                // No longer than it can be, or the length of the sound is wrong.
                frame: u64::try_from(frame).map_or(0, |frame| frame.min(info.longest(info.most))),
            })),
        })
    }
}

/// What a picture shows, by the numbers of ID3, and where it begins in its block: section
/// 8.8. Its length lies right before it.
fn picture(data: &[u8]) -> Option<(u32, usize)> {
    let mut at = 4_usize;
    // The name of its format, and a description.
    for _ in 0..2 {
        let size = usize::try_from(word(data, at)?).ok()?;
        at = size.checked_add(at + 4)?;
    }
    // Four facts that the picture itself knows as well.
    at = at.checked_add(4 * 4 + 4)?;
    (at <= data.len()).then_some((word(data, 0)?, at))
}
