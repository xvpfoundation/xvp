//! Find out what a file holds from its first tags, and how long it is.

use super::clock::LEAD;
use super::draft::Draft;
use super::end::End;
use super::notes::Notes;
use super::seek::Cue;
use super::tag::{MILLI, TAIL, Tag, What, nanos};
use super::walk::Walk;
use super::{Flv, WRONG, config, track};
use crate::file::window::{Need, READ, Window};
use crate::file::{About, File, Format, Host, Kind, Only, Step};
use crate::order::sort_by_key;

/// How far to look for what the first tags do not have: in bytes, and in milliseconds.
/// What the notes announce is there, and can begin late.
const SURVEY: u64 = 8 * 1024 * 1024;
const LONG: i64 = 3000;
const LATE: i64 = 30_000;
/// The longest notes worth reading. With a place in every second, a whole day is shorter.
const NOTES: u32 = 2 * 1024 * 1024;
/// More tracks than any file has.
const TRACKS: usize = 32;
/// Every read that this makes at the end of the file is at least as long.
const PEEK: usize = 16 * 1024;
/// How far independent pictures are apart if nobody knows, in milliseconds.
const APART: i64 = 2000;
/// The start of a film can need this many times more or fewer bytes than the rest.
const UNEVEN: f64 = 8.;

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

/// Reads what the start and the end of a file say about it.
pub struct Opening {
    host: Host,
    window: Window,
    need: Option<Need>,
    file: Flv,
    about: About,
    /// When the film ends, in nanoseconds.
    over: i64,
    /// Whether the header says that there is sound, and that there are pictures.
    flags: u8,
    notes: Notes,
    walk: Walk,
    /// A tag whose data were not here yet, and its time in milliseconds.
    next: Option<(Tag, i64)>,
    drafts: Vec<Draft>,
    /// The time of the last tag with sound or a picture, and of the last with sound.
    seen: Option<i64>,
    heard: Option<i64>,
    /// Set once the start is known.
    end: Option<End>,
}

impl Opening {
    /// Start with the length of the file.
    pub(in crate::file) fn new(size: u64, host: Host) -> Self {
        // The first read may already hold all there is.
        let mut window = Window::new(size, PEEK);
        let need = window.view(0, READ).err();
        if need.is_none() {
            window = Window::new(0, 0);
        }
        let file = Flv {
            size,
            ..Flv::default()
        };
        Self {
            host,
            window,
            need,
            file,
            about: About::default(),
            over: 0,
            flags: 0,
            notes: Notes::default(),
            walk: Walk::first(0),
            next: None,
            drafts: Vec::new(),
            seen: None,
            heard: None,
            end: None,
        }
    }

    /// Take in bytes and say what is next.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        if self.walk.reached() == 0
            && let Some(&[_, _, _, _, flags, a, b, c, d]) = bytes.first_chunk()
        {
            self.flags = flags;
            let start = u64::from(u32::from_be_bytes([a, b, c, d])) + TAIL;
            self.walk = Walk::first(start);
        }
        loop {
            match self.step() {
                Ok(false) => {}
                Ok(true) => return Step::Done(self.finish()),
                Err(Stop::Declined) => return Step::Done(None),
                Err(Stop::Need(mut need)) => {
                    // Tags to look at follow each other.
                    let ahead = self.end.as_ref().map_or(READ, End::ahead);
                    let left = usize::try_from(self.file.size - need.offset).unwrap_or(READ);
                    need.count = need.count.max(ahead.min(left));
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // One step. True if everything is known.
    fn step(&mut self) -> Result<bool, Stop> {
        if let Some(end) = &mut self.end {
            let end = end.run(&self.window, &self.file)?;
            self.over = self.believe(end);
            return Ok(true);
        }
        match self.survey() {
            // The bytes that are here cost nothing, but others only come for a reason.
            Err(Stop::Need(_)) if self.is_enough() => self.conclude(false),
            Ok(true) => self.conclude(true),
            step => step,
        }
    }

    // Look at the next tag. True if there is none.
    fn survey(&mut self) -> Result<bool, Stop> {
        if self.next.is_none() {
            self.next = self.walk.next(&self.window, &self.file)?;
        }
        let Some((tag, time)) = self.next else {
            return Ok(true);
        };
        self.look(&tag, time)?;
        self.next = None;
        Ok(false)
    }

    // Whether everything is known that the start tells, or nothing more will come.
    fn is_enough(&self) -> bool {
        let mut wait = if self.drafts.is_empty() || !self.drafts.iter().all(Draft::has_begun) {
            LONG
        } else {
            0
        };
        for (kind, flag) in [(Kind::Audio, 4), (Kind::Video, 1)] {
            if self.drafts.iter().any(|draft| draft.place().0 == kind) {
                continue;
            }
            wait = wait.max(match self.notes.has(kind) {
                Some(true) => LATE,
                None if self.flags & flag != 0 => LONG,
                _ => 0,
            });
        }
        let long = |seen| seen - self.file.first.time > wait;
        wait == 0 || self.seen.is_some_and(long) || self.walk.reached() > SURVEY
    }

    // Look at the data of a tag.
    fn look(&mut self, tag: &Tag, time: i64) -> Result<(), Stop> {
        if tag.kind == Kind::Other {
            if tag.what == What::Notes && tag.size <= NOTES {
                let note = self.window.view(tag.offset, tag.size as usize)?;
                self.notes.read(note);
            }
            return Ok(());
        }
        if tag.locked {
            return Err(Stop::Declined);
        }
        if tag.what == What::Nothing {
            return Ok(());
        }
        if tag.kind == Kind::Video && track::name(tag.kind, tag.codec).is_none() {
            return Err(Stop::Declined);
        }
        let place = (tag.kind, tag.track);
        let index = match self.drafts.iter().position(|draft| draft.place() == place) {
            Some(index) => index,
            None if self.drafts.len() < TRACKS => {
                self.drafts.push(Draft::new(tag));
                self.drafts.len() - 1
            }
            None => return Ok(()),
        };
        let draft = self.drafts.get_mut(index);
        let Some(draft) = draft.filter(|draft| draft.has(tag)) else {
            return Ok(());
        };
        let data = self.window.view(tag.offset, draft.head(tag))?;
        draft.add(tag, time, data, &self.notes);
        if !tag.is_media() {
            return Ok(());
        }
        if self.seen.is_none() {
            self.file.stream = Some(tag.stream);
            self.file.first = Cue { time, at: tag.at };
        }
        self.seen = self.seen.max(Some(time));
        if tag.kind == Kind::Audio {
            self.heard = Some(time);
        } else if let Some(heard) = self.heard {
            self.file.lead = self.file.lead.max(heard - time).min(LEAD);
        }
        Ok(())
    }

    // Make tracks of what was seen, and choose how to find the end. True if it is known.
    fn conclude(&mut self, whole: bool) -> Result<bool, Stop> {
        // Pictures come first, and tracks by their number.
        sort_by_key(&mut self.drafts, |draft| {
            let (kind, number) = draft.place();
            u64::from(kind == Kind::Audio) << 8 | u64::from(number)
        });
        let firsts = self.drafts.iter().filter_map(Draft::first);
        // Something has to be there that can be played.
        let origin = firsts.map(|(_, heard)| heard).min().ok_or(Stop::Declined)?;
        self.about.origin = origin as f64 / 1e9;
        let ends = self.drafts.iter().filter_map(Draft::end);
        self.over = ends.max().unwrap_or(origin);
        let pictures = self
            .drafts
            .iter()
            .find(|draft| draft.place().0 == Kind::Video);
        let sound = self
            .drafts
            .iter()
            .find(|draft| draft.place().0 == Kind::Audio);
        // It can begin at the start of a packet.
        self.file.lead += sound.map_or(0, |sound| sound.lasts().div_euclid(MILLI) + 1);
        if let Some(pictures) = pictures {
            self.file.lag = pictures.lag().max(0);
            self.file.interval = pictures.interval().max(APART);
            let cues = self.notes.index(TAIL, self.file.size);
            let first = pictures.first().map(|(cue, _)| cue);
            self.file.cues = first.map_or_else(Vec::new, |first| corrected(cues, first));
        }
        for draft in std::mem::take(&mut self.drafts) {
            let (track, entry) = draft.settle(&self.notes).ok_or(Stop::Declined)?;
            self.about.tracks.push(track);
            self.file.entries.push(entry);
        }
        if whole {
            return Ok(true);
        }
        if let Some(end) = self.stated().filter(|&end| self.is_likely(end)) {
            self.over = end;
            return Ok(true);
        }
        if self.host.in_order {
            // The end is the last to arrive. The first tags tell about how far away it is,
            // and the rest follows as the film plays.
            self.over = self.believe(None);
            return Ok(true);
        }
        self.end = Some(End::new(&self.file));
        Ok(false)
    }

    // When the film ends by its notes, in nanoseconds.
    fn stated(&self) -> Option<i64> {
        self.notes.duration.map(|end| (end * 1e9) as i64)
    }

    // Whether there is no need to look for the end that the notes state.
    fn is_likely(&self, end: i64) -> bool {
        let first = self.file.first;
        let (all, start) = (self.file.size - first.at, self.walk.reached() - first.at);
        let span = |end: i64| (end - nanos(first.time)).max(1) as f64;
        let share = all as f64 / start.max(1) as f64 * span(self.over) / span(end);
        // Nothing was cut off since, the notes count from the same zero as the tags, and
        // the first tags say about how many bytes a second takes.
        self.notes.is_whole(self.file.size)
            && first.time.abs() < WRONG
            && end >= self.over
            && (1. / UNEVEN..UNEVEN).contains(&share)
    }

    // The end of the film by its last tag, or by whatever else there is.
    fn believe(&self, end: Option<i64>) -> i64 {
        let seen = self.over;
        // The clock can be set anew on the way, and then the last tag says little.
        if let Some(end) = end.filter(|&end| end >= seen) {
            return end;
        }
        if let Some(end) = self.stated().filter(|&end| end >= seen) {
            return end;
        }
        let first = self.file.first;
        let (all, start) = (self.file.size - first.at, self.walk.reached() - first.at);
        let share = (all as f64 / start.max(1) as f64).max(1.);
        let start = nanos(first.time);
        start.saturating_add(((seen - start) as f64 * share) as i64)
    }

    fn finish(&mut self) -> Option<File> {
        self.file.end = self.over.div_euclid(MILLI);
        let mut about = std::mem::take(&mut self.about);
        about.tags = std::mem::take(&mut self.notes.tags);
        about.duration = self.over as f64 / 1e9 - about.origin;
        (about.duration > 0.).then(|| File {
            about,
            format: Format::Flv(Only::new(std::mem::take(&mut self.file))),
        })
    }
}

// Some tools name the times in an index from another zero than those of the tags. The
// place of the first picture tells.
fn corrected(mut cues: Vec<Cue>, first: Cue) -> Vec<Cue> {
    let next = cues.partition_point(|cue| cue.at <= first.at);
    // The configuration right before it can stand for it.
    let near = first.at.saturating_sub(config::LONGEST.into());
    let own = next.checked_sub(1).and_then(|last| cues.get(last));
    if let Some(own) = own.filter(|cue| cue.at >= near) {
        let off = first.time - own.time;
        if off.abs() > WRONG {
            cues.iter_mut().for_each(|cue| cue.time += off);
        }
    }
    cues
}
