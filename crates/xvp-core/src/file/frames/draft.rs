//! What the first frames say about a file, and how long all of them last.

use super::guide::Guide;
use super::head::Sound;
use super::table::Table;
use super::walk::{Ground, Mark, Pace, Walk, begins};
use super::{AWAY, Frames, Known, NEARBY, PEEK};
use crate::file::window::{Need, Window};
use crate::file::{Kind, Track};
use crate::order::{signed, sort_by_key};
use crate::transmux::{aac_layers, eac3_channels};

/// How many frames to go through.
const MAX_FRAMES: usize = 16 * 1024;
/// How many units of AAC show what its layers are.
const UNITS: usize = 16;
/// In how many parts of a file to look at its speed, and what share of its bytes to read for
/// that at most.
const PARTS: u64 = 32;
const SHARE: u64 = 4;
/// How long a frame can be on average.
const LENGTHS: std::ops::Range<u64> = 16..8 * 1024;
/// What comes out of a decoder of MP3 is so many samples late.
const LATE: u32 = 529;

/// The sound on its way to be known.
pub struct Draft {
    track: Track,
    pub ground: Ground,
    /// The mean speed of the frames that were seen.
    pace: Pace,
    /// Where the frames begin that were seen, and where the last of them ends.
    marks: Vec<Mark>,
    /// Whether these are all frames of the file.
    pub whole: bool,
    /// Where the sound ends by the table, and when.
    pub stop: Option<u64>,
    pub end: Option<i64>,
    pub guide: Guide,
    /// How many samples of silence come last.
    silence: u32,
    /// How long parts of the file last by what was read of them, in ticks.
    parts: Vec<i64>,
}

impl Draft {
    /// Go through the frames that are here. The first one begins at this place.
    pub fn new(window: &Window, at: u64, sound: Sound) -> Option<Self> {
        let data = window.here(at);
        let frame = sound.read(data)?;
        let whole = data.get(..frame.size as usize);
        let table = whole.filter(|_| sound.codec == "mp3");
        let table = table.and_then(|data| Table::read(data, &frame));
        let mut first = Mark { at, time: 0 };
        if table.is_some() {
            first.at += u64::from(frame.size);
        }
        let mut draft = Self {
            track: Track::new(Kind::Audio, sound.rate),
            ground: Ground {
                sound,
                stop: window.size(),
                end: window.size(),
            },
            pace: Pace {
                bytes: frame.size.into(),
                ticks: frame.samples.into(),
            },
            marks: vec![first],
            whole: false,
            stop: None,
            end: None,
            guide: Guide::new(first, sound.samples),
            silence: 0,
            parts: Vec::new(),
        };
        let table = table.filter(|table| draft.state(table, at));
        draft.walk(window);
        if draft.stop.is_some_and(|stop| stop < draft.last().at) {
            draft.forget();
        }
        draft.describe(window)?;
        if let Some(table) = table.filter(|_| !draft.whole && draft.end.is_some()) {
            draft.follow(&table, at);
        }
        Some(draft)
    }

    /// The first frame.
    fn first(&self) -> Mark {
        self.guide.first()
    }

    /// The end of the last frame that was seen.
    pub fn last(&self) -> Mark {
        self.marks.last().copied().unwrap_or(self.first())
    }

    /// Take the numbers of a table that lies at a place in the file. False if they make no
    /// sense.
    fn state(&mut self, table: &Table, at: u64) -> bool {
        let samples = u64::from(self.ground.sound.samples);
        let (frames, bytes) = (u64::from(table.frames), u64::from(table.bytes));
        let stop = (bytes > 0).then_some(at.saturating_add(bytes));
        let mut first = self.first();
        let length = stop.unwrap_or(self.ground.end).saturating_sub(first.at) / frames.max(1);
        if frames > 0 && !LENGTHS.contains(&length) {
            return false;
        }
        // More silence than there is sound makes no sense.
        let sensible = |&(front, back): &(u32, u32)| {
            frames == 0 || frames * samples > u64::from(front) + u64::from(back)
        };
        if let Some((front, back)) = table.silence.filter(sensible) {
            first.time = -i64::from(front + LATE);
            self.silence = back.saturating_sub(LATE);
        }
        self.marks = vec![first];
        self.guide = Guide::new(first, self.ground.sound.samples);
        self.end = (frames > 0).then(|| first.time.saturating_add_unsigned(frames * samples));
        self.stop = stop;
        self.ground.stop = self.ground.stop.min(stop.unwrap_or(u64::MAX));
        true
    }

    /// Do without those numbers. They only know a part of the file.
    pub fn forget(&mut self) {
        (self.stop, self.end, self.silence) = (None, None, 0);
        self.ground.stop = self.ground.end;
        self.guide = Guide::new(self.first(), self.ground.sound.samples);
        self.guide.push(self.last());
    }

    /// Go on through all frames that are here.
    pub fn walk(&mut self, window: &Window) {
        let mut walk = Walk::new(self.last());
        while self.marks.len() < MAX_FRAMES {
            match walk.next(window, &self.ground) {
                Ok(Some(found)) => {
                    // Something else can lie between two of them.
                    self.marks.pop();
                    self.marks.extend([found.start, found.end]);
                }
                Ok(None) => {
                    self.whole = true;
                    break;
                }
                Err(_) => break,
            }
        }
        let (first, last) = (self.first(), self.last());
        self.guide.push(last);
        if last.time > first.time {
            self.pace = Pace {
                bytes: last.at - first.at,
                ticks: last.time.abs_diff(first.time),
            };
        }
    }

    /// Say what the decoder has to know. None if there is nothing to play.
    fn describe(&mut self, window: &Window) -> Option<()> {
        let [first, second, ..] = self.marks[..] else {
            return None;
        };
        let sound = &self.ground.sound;
        let data = window.here(first.at);
        let track = &mut self.track;
        (track.codec, track.sample_rate) = (sound.codec, sound.rate);
        track.channels = sound.read(data)?.channels;
        if let Some(config) = sound.config {
            let units = self.marks.iter().take(UNITS).filter_map(|mark| {
                let data = window.here(mark.at);
                let frame = sound.read(data)?;
                data.get(frame.head as usize..frame.size as usize)
            });
            let units: Vec<_> = units.collect();
            let layers = aac_layers(&config, &units);
            track.config = [&config[..], &layers].concat();
            let config = track.config.clone();
            track.describe_aac(&config)?;
        }
        if sound.codec == "eac3" {
            let packet = data.get(..(second.at - first.at) as usize)?;
            track.channels = eac3_channels(packet).unwrap_or(track.channels);
        }
        Some(())
    }

    /// Take the marks of a table. It knows more than the frames that were seen.
    fn follow(&mut self, table: &Table, at: u64) {
        let mut marks = table.marks(at, self.first().time, self.ground.sound.samples);
        self.guide.sharp = table.is_sharp();
        if let Some(&first) = marks.first()
            && self.guide.sharp
            && first.at < self.last().at
        {
            // Nobody wrote down whether the frame with the table counts. So see which frame
            // is at the first mark.
            let own = self.first().at - at;
            let found = [0, own].into_iter().filter_map(|more| {
                let away = |mark: &&Mark| mark.at.abs_diff(first.at + more);
                let mark = self.marks.iter().min_by_key(away)?;
                Some((away(&mark), more, mark.time.saturating_sub(first.time)))
            });
            let (_, more, late) = found.min().unwrap_or_default();
            for mark in &mut marks {
                mark.at = mark.at.saturating_add(more);
                mark.time = mark.time.saturating_add(late);
            }
        }
        for mark in marks {
            self.guide.push(mark);
        }
        if let Some((at, time)) = self.stop.zip(self.end) {
            self.guide.push(Mark { at, time });
        }
    }

    /// How the bytes are spread, if the frames that were seen all have the same speed.
    pub fn even(&self) -> Option<Pace> {
        let (first, last) = (self.first(), self.last());
        let (bytes, ticks) = (last.at - first.at, last.time.abs_diff(first.time));
        // A speed is a whole number of thousands of bits per second. Where a frame would not
        // have a whole number of bytes then, some are longer than others.
        let rate = u64::from(self.ground.sound.rate);
        let speed = (bytes * 8 * rate / ticks.max(1) + 500) / 1000 * 1000;
        let speed = Pace {
            bytes: speed,
            ticks: 8 * rate,
        };
        // Or all have the same length.
        let second = self.marks.get(1)?;
        let same = Pace {
            bytes: second.at - first.at,
            ticks: second.time.abs_diff(first.time),
        };
        // Or the table tells.
        let stated = self.stop.zip(self.end).map(|(at, time)| Pace {
            bytes: at.saturating_sub(first.at),
            ticks: time.abs_diff(first.time),
        });
        let mut paces = [speed, same].into_iter().chain(stated);
        paces.find(|pace| {
            let sensible = pace.bytes > 0 && pace.ticks > 0;
            let mut marks = self.marks.iter();
            sensible && marks.all(|mark| self.is_near(*pace, *mark))
        })
    }

    /// Whether a mark lies where it should if the bytes are spread like this.
    fn is_near(&self, pace: Pace, mark: Mark) -> bool {
        let first = self.first();
        let bytes = pace.bytes(mark.time.saturating_sub(first.time));
        first.at.saturating_add(bytes).abs_diff(mark.at) <= self.ground.sound.step()
    }

    /// Spread the bytes like this if a whole number of frames then reaches up to this place,
    /// and as many as the table says.
    pub fn fits(&mut self, pace: Pace, end: u64) -> bool {
        let (first, samples) = (self.first(), self.ground.sound.samples);
        let ticks = pace.time(end.saturating_sub(first.at), samples);
        let time = first.time.saturating_add(ticks);
        // Some encoders also count the frame with the table.
        let off = self.end.map_or(0, |stated| stated.abs_diff(time));
        let fits = off <= samples.into() && self.is_near(pace, Mark { at: end, time });
        if fits {
            self.end = Some(time);
            self.guide.even = Some(pace);
        }
        fits
    }

    /// About how long the last frames are that show whether the bytes are spread evenly.
    pub fn last_frames(&self) -> u64 {
        self.pace.bytes(2 * self.behind())
    }

    /// How long it takes to see for certain that there are frames, with some to spare.
    fn behind(&self) -> i64 {
        (self.ground.sound.proof() as i64 + 2) * i64::from(self.ground.sound.samples)
    }

    /// The same if the last frame lacks its end, or something else follows. Then the frames
    /// before it have to lie where they should.
    pub fn leads(&mut self, pace: Pace, window: &Window) -> Result<bool, Need> {
        let Ground { sound, end, .. } = &self.ground;
        let first = self.first();
        let part = pace.bytes(i64::from(sound.samples / 2));
        let ticks = pace.time((end - first.at).saturating_sub(part), sound.samples);
        let from = first.at.saturating_add(pace.bytes(ticks - self.behind()));
        let from = from.saturating_sub(sound.step());
        let mut leads = false;
        for within in 0..=2 * sound.step() as usize {
            leads = leads || begins(window, &self.ground, from, within)?;
        }
        if leads {
            self.end = Some(first.time.saturating_add(ticks));
            self.guide.even = Some(pace);
        }
        Ok(leads)
    }

    /// Look at the speed in the middle of the next part of what nobody has seen. False if it
    /// was the last one.
    pub fn part(&mut self, window: &Window) -> Result<bool, Need> {
        let last = self.last();
        let rest = self.ground.end.saturating_sub(last.at);
        let parts = (rest / (PEEK as u64 * SHARE)).clamp(1, PARTS);
        let length = rest / parts;
        let at = last.at + self.parts.len() as u64 * length;
        let middle = at + length.saturating_sub(PEEK as u64) / 2;
        window.view(middle, PEEK)?;
        let mut pace = self.pace;
        let mut walk = Walk::new(Mark {
            at: middle,
            time: 0,
        });
        if let Ok(true) = walk.find(window, &self.ground, middle) {
            let start = walk.next;
            let mut end = start;
            while let Ok(Some(found)) = walk.next(window, &self.ground) {
                end = found.end;
            }
            if end.time > start.time {
                pace = Pace {
                    bytes: end.at - start.at,
                    ticks: end.time.abs_diff(start.time),
                };
            }
        }
        self.parts.push(pace.time(length, 1));
        if (self.parts.len() as u64) < parts {
            return Ok(true);
        }
        // Silence takes hardly any bytes. If it fills what was read of a part, it still does
        // not last for all of it.
        let mut usual = self.parts.clone();
        sort_by_key(&mut usual, |time| signed(*time));
        let most = usual.get(usual.len() / 2).copied().unwrap_or(0);
        let most = most.saturating_mul(2);
        let mut mark = self.guide.last();
        for time in &self.parts {
            mark.at += length;
            mark.time = mark.time.saturating_add(*time.min(&most));
            self.guide.push(mark);
        }
        Ok(false)
    }

    /// The track, and how to read it.
    pub fn finish(mut self, size: u64, nearby: bool) -> (Track, Frames) {
        let (last, sound) = (self.guide.last(), self.ground.sound);
        if self.whole {
            // The table of a file that somebody cut tells of another end.
            if self.stop != Some(last.at) && self.end != Some(last.time) {
                self.silence = 0;
            }
            self.stop = Some(last.at);
        } else {
            let end = self.stop.unwrap_or(self.ground.end);
            if end > size {
                self.silence = 0;
            }
            let rest = end.saturating_sub(last.at);
            let rest = self.pace.time(rest, sound.samples);
            self.guide.push(Mark {
                at: end,
                time: self.end.unwrap_or(last.time.saturating_add(rest)),
            });
        }
        self.ground.stop = self.stop.unwrap_or(self.ground.end);
        let ends = self.marks.iter().skip(1);
        let lengths = ends.zip(&self.marks).map(|(end, start)| end.at - start.at);
        let least = u32::try_from(lengths.min().unwrap_or(0)).unwrap_or(u32::MAX);
        let frames = Frames {
            size,
            most: if nearby { NEARBY } else { AWAY },
            settle: sound.settles(least),
            known: Known::new(&self.marks),
            ground: self.ground,
            pace: self.pace,
            guide: self.guide,
            silence: self.silence.into(),
        };
        (self.track, frames)
    }
}
