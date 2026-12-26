//! FLV, with the later form that is called enhanced RTMP.
//!
//! Such a file is a row of tags, and each has a picture, a little sound or some notes.
//! They come in the order in which they were recorded, and nothing lists them. So a
//! cursor walks from tag to tag. Notes at the start often name places with independent
//! pictures, but tools changed many files without them. Every such place is checked, and
//! without good ones the cursor looks for the right place itself.
//!
//! - A tag states when it is decoded, in milliseconds on a clock that can start anywhere,
//!   and that a second recording starts anew. `clock` makes one line of time out of it.
//! - No frame of sound lasts a whole number of milliseconds. So `sound` puts its packets in
//!   a row, by the length that they state themselves.
//! - A picture has no length. It stays until the next one.
//! - What a cursor finds out on its way, about the clock and about new configurations,
//!   helps those that start behind it.
//!
//! Damage costs the tags that it hit. Encrypted files are declined, and of several tracks
//! in one tag only the first is read.

mod amf;
mod clock;
mod config;
mod draft;
mod end;
mod notes;
mod open;
mod picture;
mod seek;
mod sound;
mod tag;
#[cfg(test)]
mod tests;
mod track;
mod walk;

use super::window::{Need, Window};
use super::{Kind, Sample, Step};
use clock::{Clock, Restart};
pub use open::Opening;
use seek::{Cue, Hunt};
use sound::{Form, Row};
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tag::{HEAD, LOOK, MILLI, TAIL, Tag, What, nanos};
use walk::Walk;

/// How much a cursor reads at once, mostly to see the heads of tags.
const PEEK: usize = 16 * 1024;
/// Sound before the wanted moment, for decoders that build on what came before. In
/// milliseconds, as all times here except those of samples.
const SETTLE: i64 = 100;
/// A tag of another track that comes this much later says that nothing else will come.
const LATE: i64 = 5000;
/// Further from an entry of the index, it is worth looking for a nearer place.
const SPARSE: i64 = 30_000;
/// A time that is further off is wrong.
const WRONG: i64 = 1000;
/// Between pictures that are further apart, the film pauses.
const PAUSE: i64 = 1000;
/// How far to go back for an earlier picture the first time.
const BACK: i64 = 10_000;
/// As much as cursors remember of a file.
const MEMORY: usize = 4096;

/// Whether a file starts like one.
pub(super) fn is(bytes: &[u8]) -> bool {
    // The version, what there is, and where the tags begin. Nobody put much before them.
    matches!(*bytes, [b'F', b'L', b'V', ..5, _, 0, 0, high, low, ..]
        if usize::from(u16::from_be_bytes([high, low])) >= 9)
}

/// What it takes to read a track.
struct Entry {
    kind: Kind,
    /// Its number among those of its kind.
    number: u8,
    codec: u32,
    /// How plain sound is stored, which all tags of the track repeat.
    stated: Option<u8>,
    /// How to tell the length of its sound.
    form: Form,
    /// The configuration that the description of the track has.
    config: Vec<u8>,
    /// The first tag to play, unless it comes much later than the start.
    first: Option<Cue>,
    /// How long a tag lasts, in nanoseconds.
    lasts: i64,
    /// Whether a decoder can do anything with it.
    known: bool,
}

impl Entry {
    /// Whether a tag belongs to the track.
    fn has(&self, tag: &Tag) -> bool {
        (self.kind, self.number, self.codec) == (tag.kind, tag.track, tag.codec)
            && self.stated.is_none_or(|stated| stated == tag.form)
    }
}

/// What cursors found on their way, for others that start behind it.
#[derive(Default)]
struct Learned {
    /// Where the clock was set anew, in order.
    restarts: Vec<Restart>,
    /// Configurations that differ from what came before, in order.
    configs: Vec<Tag>,
    /// How far independent pictures are apart at least.
    interval: i64,
    /// Whether the index does not fit to the file.
    lost: bool,
}

/// A file as far as reading its tags takes.
#[derive(Default)]
pub(super) struct Flv {
    size: u64,
    /// The number of the stream that all tags have.
    stream: Option<[u8; 3]>,
    entries: Vec<Entry>,
    /// The first tag with sound or a picture.
    first: Cue,
    /// When the last one ends.
    end: i64,
    /// The index that the notes have.
    cues: Vec<Cue>,
    /// How much later than it is decoded an independent picture is shown.
    lag: i64,
    /// How much later the pictures of a moment can come than the packet with its sound.
    lead: i64,
    /// How far independent pictures are apart, by the first of them.
    interval: i64,
    learned: Mutex<Learned>,
}

impl Flv {
    fn learned(&self) -> MutexGuard<'_, Learned> {
        self.learned.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The part of the file that a place belongs to, by the last start of its clock.
    fn part(&self, at: u64) -> Restart {
        let learned = self.learned();
        let next = learned.restarts.partition_point(|part| part.at <= at);
        let last = next
            .checked_sub(1)
            .and_then(|last| learned.restarts.get(last));
        last.copied().unwrap_or(Restart {
            at: self.first.at,
            time: self.first.time,
            shift: 0,
        })
    }

    /// Whether the clock is known to start anew with the tag at this place.
    fn starts(&self, at: u64) -> Option<Restart> {
        Some(self.part(at)).filter(|part| part.at == at && at != self.first.at)
    }

    /// The part of the file that has a time, and where the next one begins.
    fn stretch(&self, time: i64) -> (Cue, Cue) {
        let learned = self.learned();
        let cue = |part: &Restart| Cue {
            time: part.time,
            at: part.at,
        };
        let mut parts = learned.restarts.iter().map(cue);
        let next = parts.clone().find(|part| part.time > time);
        let last = parts.rfind(|part| part.time <= time);
        (last.unwrap_or(self.first), next.unwrap_or(self.over()))
    }

    /// How far independent pictures are apart, as far as anyone knows.
    fn interval(&self) -> i64 {
        self.learned().interval.max(self.interval)
    }

    /// The end as a place.
    fn over(&self) -> Cue {
        Cue {
            time: self.end,
            at: self.size,
        }
    }

    /// Remember where the clock was set anew.
    fn learn(&self, part: Restart) {
        let restarts = &mut self.learned().restarts;
        let place = restarts.partition_point(|known| known.at < part.at);
        // Whoever found the later ones did not know about this one, so their times are wrong.
        restarts.truncate(place);
        if place < MEMORY {
            restarts.push(part);
        }
    }

    /// The last configuration of a track before a place, unless it is the first one.
    fn config(&self, entry: &Entry, at: u64) -> Option<Tag> {
        let learned = self.learned();
        let mut last = learned.configs.iter().rev();
        last.find(|tag| tag.at <= at && entry.has(tag)).copied()
    }

    /// Remember a configuration.
    fn configure(&self, tag: Tag) {
        let configs = &mut self.learned().configs;
        let place = configs.partition_point(|known| known.at < tag.at);
        let known = configs.get(place).is_some_and(|known| known.at == tag.at);
        if !known && configs.len() < MEMORY {
            configs.insert(place, tag);
        }
    }

    /// Whether something that lies anywhere in the file can be one of its tags. `bytes`
    /// begin with it.
    fn knows(&self, tag: &Tag, bytes: &[u8]) -> bool {
        let fits =
            tag.next - TAIL <= self.size && self.stream.is_none_or(|stream| stream == tag.stream);
        let mut own = self.entries.iter().filter(|entry| entry.kind == tag.kind);
        fits && match tag.what {
            // Without any of its kind, every codec will do.
            What::Media | What::Config if own.clone().next().is_none() => {
                track::name(tag.kind, tag.codec).is_some()
            }
            What::Media | What::Config => own.any(|entry| entry.has(tag)),
            // A note begins with a text.
            What::Notes => bytes.get(HEAD) == Some(&2),
            What::Colors | What::Nothing => false,
        }
    }

    /// Start reading a track so that this second can be shown or heard.
    pub fn cursor(&self, index: usize, seconds: f64) -> Option<Cursor> {
        let entry = self.entries.get(index).filter(|entry| entry.known)?;
        Some(Cursor {
            window: Window::new(self.size, PEEK),
            need: None,
            phase: Phase::Approach,
            // Seconds come from the times of samples in whole microseconds, and a float
            // can miss those by a hair. The next microsecond is another moment.
            goal: (seconds * 1e9 + 999.) as i64,
            until: None,
            back: 0,
            misses: 0,
            config: None,
            known: entry.config.clone(),
            mute: false,
            row: Row::default(),
            ready: VecDeque::new(),
        })
    }

    /// The next sample of a track.
    pub fn next(&self, index: usize, cursor: &mut Cursor) -> Step<Option<Sample>> {
        let Some(entry) = self.entries.get(index) else {
            return Step::Done(None);
        };
        loop {
            if let Some(sample) = cursor.ready.pop_front() {
                return Step::Done(Some(sample));
            }
            match self.step(entry, cursor) {
                Ok(true) => {}
                Ok(false) => return Step::Done(None),
                Err(need) => {
                    cursor.need = Some(need);
                    let Need { offset, count, .. } = need;
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // One step of a cursor. False at the end of the track.
    fn step(&self, entry: &Entry, cursor: &mut Cursor) -> Result<bool, Need> {
        let window = &cursor.window;
        cursor.phase = match &mut cursor.phase {
            Phase::Approach => self.approach(entry, cursor),
            &mut Phase::Check(cue, after) => {
                let tag = Tag::read(cue.at, window.view(cue.at, LOOK)?);
                let tag = tag.filter(|tag| tag.kind == Kind::Video && tag.key);
                let time = tag.map(|tag| match tag.what {
                    // Some writers give it no time.
                    What::Config => cue.time,
                    _ => Clock::new(self.part(tag.at)).read(tag.stamp),
                });
                match time.filter(|time| (time - cue.time).abs() <= WRONG) {
                    Some(time) => self.follow(entry, cursor, Cue { time, ..cue }, after),
                    None => {
                        self.learned().lost = true;
                        Phase::Approach
                    }
                }
            }
            Phase::Hunt(hunt, listed) => {
                let found = hunt.run(window, self)?;
                match *listed {
                    // Nothing nearer is there, so this has to be true.
                    Some(cue) if cue == found => Phase::Check(cue, hunt.high()),
                    Some(cue) if found.time < cue.time - WRONG => {
                        self.learned().lost = true;
                        Phase::Approach
                    }
                    _ => Phase::Begin(found),
                }
            }
            &mut Phase::Begin(from) => {
                let first = entry.first.unwrap_or(self.first);
                let from = if from.at < first.at { first } else { from };
                // Not every index has all independent pictures. This one can miss some if
                // they are otherwise closer to each other.
                let listed = seek::around(&self.cues, from.time).0 == Some(from);
                let late = self.moments(cursor).1 - from.time;
                let enough = listed && late < self.interval();
                let walk = Walk::new(from.at, self);
                let config = self.config(entry, from.at);
                if entry.kind == Kind::Audio {
                    cursor.config = config;
                    let whole = from.at == first.at || cursor.misses > 0;
                    Phase::Run(walk, None, whole)
                } else {
                    Phase::Scan(Box::new(Scan {
                        walk,
                        from,
                        until: cursor.until.map_or(self.size, |until| until.at),
                        goal: cursor.goal,
                        whole: from.at == first.at,
                        enough,
                        config,
                        last: from.time,
                        first: None,
                        best: None,
                    }))
                }
            }
            Phase::Scan(scan) => {
                scan.run(window, self, entry)?;
                let first = scan.first.filter(|_| scan.whole);
                if let Some(start) = scan.best.or(first) {
                    cursor.config = start.config;
                    Phase::Run(start.walk, Some(start.tag), true)
                } else if scan.whole {
                    return Ok(false);
                } else {
                    cursor.until = Some(scan.from);
                    cursor.back = cursor.back.saturating_mul(2).max(BACK);
                    cursor.misses += 1;
                    Phase::Approach
                }
            }
            Phase::Run(walk, next, whole) => {
                if next.is_none() {
                    *next = walk.next(window, self)?;
                }
                let Some((tag, time)) = *next else {
                    return Ok(false);
                };
                if entry.has(&tag) {
                    let late = cursor.goal.div_euclid(MILLI) - SETTLE / 2;
                    match tag.what {
                        What::Config => cursor.config = Some(tag),
                        What::Media if !*whole && time > late => {
                            // The sound for the moment comes earlier here than elsewhere.
                            // If there is a pause, looking once more does no harm.
                            cursor.back = time - late + SETTLE;
                            cursor.misses += 1;
                            cursor.phase = Phase::Approach;
                            return Ok(true);
                        }
                        What::Media => {
                            *whole = true;
                            cursor.row.follow(walk.shift());
                            cursor.take(self, entry, &tag, time)?;
                        }
                        _ => {}
                    }
                }
                if let Phase::Run(_, next, _) = &mut cursor.phase {
                    *next = None;
                }
                return Ok(true);
            }
        };
        Ok(true)
    }

    // Choose where to begin.
    fn approach(&self, entry: &Entry, cursor: &Cursor) -> Phase {
        let (heard, decoded) = self.moments(cursor);
        let sound = entry.kind == Kind::Audio;
        let first = entry.first.unwrap_or(self.first);
        if (if sound { heard } else { decoded }) <= first.time {
            return Phase::Begin(first);
        }
        let until = cursor.until.unwrap_or(self.over());
        let moment = cursor
            .until
            .map_or(decoded, |until| decoded.min(until.time - 1));
        let (cue, after) = seek::around(&self.cues, moment);
        let trust = !self.learned().lost && (sound || cursor.misses < 2);
        if let Some(cue) = cue.filter(|_| trust) {
            return if sound && heard < cue.time {
                self.before(cue, heard)
            } else {
                Phase::Check(cue, after.unwrap_or(self.over()))
            };
        }
        let time = self.together(cursor);
        let (low, high) = self.stretch(time);
        if time <= low.time {
            return Phase::Begin(low);
        }
        let high = if until.at < high.at { until } else { high };
        Phase::Hunt(Hunt::new(time, low, high), None)
    }

    // Go on from a place in the index, which is followed by another one.
    fn follow(&self, entry: &Entry, cursor: &Cursor, cue: Cue, after: Cue) -> Phase {
        let (heard, decoded) = self.moments(cursor);
        if decoded - cue.time > SPARSE {
            Phase::Hunt(Hunt::new(self.together(cursor), cue, after), None)
        } else if entry.kind == Kind::Audio && heard < cue.time {
            self.before(cue, heard)
        } else {
            Phase::Begin(cue)
        }
    }

    // Sound can begin shortly before the place in the index where the pictures do. Whoever
    // looks there at once needs no second request for it.
    fn before(&self, cue: Cue, heard: i64) -> Phase {
        // The tag there can be later than the index says. So this always goes further back.
        let fits = |known: &Cue| known.at < cue.at && known.time <= heard;
        let next = self.cues.partition_point(fits);
        let before = next.checked_sub(1).and_then(|last| self.cues.get(last));
        let low = before.copied().unwrap_or(self.first);
        Phase::Hunt(Hunt::close(heard, low, cue), before.copied())
    }

    // The times behind which all sound and an independent picture for the moment come.
    fn moments(&self, cursor: &Cursor) -> (i64, i64) {
        let goal = cursor.goal.div_euclid(MILLI);
        let heard = goal.saturating_sub(SETTLE + self.lead);
        (
            heard.saturating_sub(cursor.back),
            goal.saturating_sub(self.lag),
        )
    }

    // The time to look for without an index. It is the same for sound and for pictures, so
    // that both take the same way and need the same bytes.
    fn together(&self, cursor: &Cursor) -> i64 {
        let (heard, decoded) = self.moments(cursor);
        let time = heard.min(decoded.saturating_sub(cursor.back));
        time.saturating_sub(self.interval())
    }
}

enum Phase {
    /// Choose where to begin.
    Approach,
    /// See whether the index tells the truth about a place. Another one follows it.
    Check(Cue, Cue),
    /// Find a place without it, or behind one of its places that nobody has checked.
    Hunt(Hunt, Option<Cue>),
    /// Begin at a place.
    Begin(Cue),
    /// Find the picture to begin with.
    Scan(Box<Scan>),
    /// Read on, from this tag if there is one. Nothing earlier is of use if the last field
    /// says so.
    Run(Walk, Option<(Tag, i64)>, bool),
}

/// A tag to begin with, and the way on from there.
#[derive(Clone, Copy)]
struct Start {
    walk: Walk,
    tag: (Tag, i64),
    /// The last configuration before it, if that can be another one.
    config: Option<Tag>,
}

/// A search for the last independent picture until a moment.
struct Scan {
    walk: Walk,
    from: Cue,
    /// Behind this place, all others come too late as well.
    until: u64,
    goal: i64,
    /// It began with the first picture, so there is nothing before.
    whole: bool,
    /// No better one comes behind the first that is early enough, says the index.
    enough: bool,
    config: Option<Tag>,
    /// When the last picture came.
    last: i64,
    /// The first one, and the best one to begin with.
    first: Option<Start>,
    best: Option<Start>,
}

impl Scan {
    fn run(&mut self, window: &Window, file: &Flv, entry: &Entry) -> Result<(), Need> {
        while let Some((tag, time)) = self.walk.next(window, file)?
            && tag.at < self.until
        {
            let own = entry.has(&tag);
            if own && tag.what == What::Config {
                self.config = Some(tag);
            }
            if !tag.is_media() {
                continue;
            }
            // Pictures are stored in decoding order, and none is shown before that.
            let late = if own { 0 } else { LATE };
            let past = nanos(time.saturating_sub(late)) > self.goal;
            if past && (self.first.is_some() || !self.whole) {
                break;
            }
            if !own {
                continue;
            }
            let start = Start {
                walk: self.walk,
                tag: (tag, time),
                config: self.config,
            };
            self.first.get_or_insert(start);
            // No independent one came since the best. A pause says nothing about that.
            if let Some((_, key)) = self.best.map(|best| best.tag)
                && time - self.last <= PAUSE
            {
                let interval = &mut file.learned().interval;
                *interval = (time - key).max(*interval);
            }
            self.last = time;
            if tag.key && nanos(time).saturating_add(tag.later) <= self.goal {
                self.best = Some(start);
                if self.enough {
                    break;
                }
            }
        }
        Ok(())
    }
}

/// A position in one track.
pub(super) struct Cursor {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    /// The moment to show or to hear, in nanoseconds.
    goal: i64,
    /// From here on, no picture to begin with comes before that moment.
    until: Option<Cue>,
    /// How much further back to look.
    back: i64,
    /// How often a place turned out to be none to begin with.
    misses: u32,
    /// A configuration that the next independent picture or packet may need.
    config: Option<Tag>,
    /// The one that the decoder has.
    known: Vec<u8>,
    /// What comes needs another one, which the decoder cannot get.
    mute: bool,
    row: Row,
    /// The parts of a tag.
    ready: VecDeque<Sample>,
}

impl Cursor {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
    }

    // Take a tag of the track apart.
    fn take(&mut self, file: &Flv, entry: &Entry, tag: &Tag, time: i64) -> Result<(), Need> {
        let time = nanos(time).saturating_add(tag.later);
        if let Some(config) = self.config.filter(|_| tag.key) {
            let size = config.size.min(config::LONGEST) as usize;
            let record = self.window.view(config.offset, size)?;
            if record != self.known {
                let parts = if entry.kind == Kind::Video {
                    config::parts(&config, &entry.config, record)
                } else {
                    config::is_alike(entry.codec, &entry.config, record).then(Vec::new)
                };
                self.mute = parts.is_none();
                for (offset, size) in parts.unwrap_or_default() {
                    self.ready.push_back(Sample {
                        offset,
                        size,
                        time,
                        duration: 0,
                        key: true,
                        more: true,
                    });
                }
                self.known = record.to_vec();
                file.configure(config);
            }
            self.config = None;
        }
        if self.mute {
            return Ok(());
        }
        if entry.kind == Kind::Video {
            self.ready.push_back(Sample {
                offset: tag.offset,
                size: tag.size,
                time,
                duration: 0,
                key: tag.key,
                more: false,
            });
            return Ok(());
        }
        // What ends long before the moment is not even for the decoder.
        let from = self.goal.saturating_sub(nanos(SETTLE));
        let head = self.window.view(tag.offset, entry.form.head(tag.size))?;
        let (mut offset, mut stated) = (tag.offset, Some(time));
        for piece in entry.form.pieces(tag.size, head) {
            let (time, duration) = self.row.push(piece, stated.take());
            let lasts = if duration == 0 {
                entry.lasts.unsigned_abs()
            } else {
                duration
            };
            if time.saturating_add_unsigned(lasts) > from {
                self.ready.push_back(Sample {
                    offset,
                    size: piece.size,
                    time,
                    duration,
                    key: true,
                    more: false,
                });
            }
            offset += u64::from(piece.size);
        }
        Ok(())
    }
}
