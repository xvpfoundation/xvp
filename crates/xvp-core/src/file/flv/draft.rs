//! Put together what the first tags of a track say about it.

use super::notes::{self, Notes};
use super::seek::Cue;
use super::sound::{Form, MAX_FRAMES};
use super::tag::{MILLI, OPUS, Tag, What, nanos};
use super::{Entry, config, picture, track};
use crate::file::matroska::level_vp9;
use crate::file::{Kind, Track};

/// How long a picture lasts if nobody knows, in nanoseconds.
const LASTS: i64 = 40 * MILLI;
/// With fewer pictures than this, the notes know better how many make a second.
const FEW: u32 = 10;
/// No film has more pictures in a second.
const FAST: f64 = 300.;

/// A track of which some tags were seen.
pub struct Draft {
    /// The first of them.
    tag: Tag,
    config: Vec<u8>,
    colors: Vec<u8>,
    known: Option<(Track, Form)>,
    /// The first tag to play, and when that is seen or heard, in nanoseconds.
    first: Option<(Cue, i64)>,
    /// The time of the last one in milliseconds, and how many came before it at others.
    last: i64,
    steps: u32,
    /// The last independent picture, and how far they are apart at most.
    key: i64,
    interval: i64,
    /// When the last one of all is seen or heard, in nanoseconds.
    shown: i64,
    /// How long the last one lasts, if it tells.
    lasts: Option<i64>,
}

impl Draft {
    /// Start with any tag of the track.
    pub fn new(tag: &Tag) -> Self {
        Self {
            tag: *tag,
            config: Vec::new(),
            colors: Vec::new(),
            known: None,
            first: None,
            last: 0,
            steps: 0,
            key: 0,
            interval: 0,
            shown: 0,
            lasts: None,
        }
    }

    /// What it holds, and its number among those that hold the same.
    pub fn place(&self) -> (Kind, u8) {
        (self.tag.kind, self.tag.track)
    }

    /// Whether a tag with the same place goes on with it. Another codec needs another
    /// decoder.
    pub fn has(&self, tag: &Tag) -> bool {
        self.tag.codec == tag.codec
    }

    /// Whether a tag to play was among them, which tells the rest of its description.
    pub fn has_begun(&self) -> bool {
        self.first.is_some()
    }

    /// The first tag to play, and when that is seen or heard, in nanoseconds.
    pub fn first(&self) -> Option<(Cue, i64)> {
        self.first
    }

    /// How many bytes of a tag it wants to see.
    pub fn head(&self, tag: &Tag) -> usize {
        let most = match (tag.what, &self.known) {
            (What::Media, _) if tag.kind == Kind::Video => picture::HEAD as u32,
            (What::Media, Some((_, form))) => return form.head(tag.size),
            (What::Media, None) => MAX_FRAMES,
            _ => config::LONGEST,
        };
        tag.size.min(most) as usize
    }

    /// Add a tag, its time in milliseconds, and as much of its data as it wants to see.
    pub fn add(&mut self, tag: &Tag, time: i64, data: &[u8], notes: &Notes) {
        match tag.what {
            What::Media => {}
            // Later ones are for a decoder that runs already.
            What::Config if self.first.is_none() && data.len() == tag.size as usize => {
                self.config = data.to_vec();
                // Its sound can begin much later, and this says enough.
                if tag.kind == Kind::Audio {
                    self.known = track::sound(tag, data, &[], notes);
                }
                return;
            }
            What::Colors if self.colors.is_empty() => {
                self.colors = data.to_vec();
                return;
            }
            _ => return,
        }
        if self.known.is_none() {
            self.known = if tag.kind == Kind::Audio {
                track::sound(tag, &self.config, data, notes)
            } else if tag.key {
                let track = track::pictures(tag, &self.config, data, notes);
                track.map(|track| (track, Form::Unknown))
            } else {
                None
            };
        }
        let Some((_, form)) = self.known else {
            return;
        };
        let mut shown = nanos(time).saturating_add(tag.later);
        if self.first.is_none() {
            // What a decoder of Opus throws away at the start is not heard.
            let skip = self.config.get(10..12).filter(|_| tag.codec == OPUS);
            let skip = skip.map_or(0, |skip| {
                skip.iter()
                    .rev()
                    .fold(0, |all, &byte| all << 8 | i64::from(byte))
            });
            let cue = Cue { time, at: tag.at };
            self.first = Some((cue, shown.saturating_add(skip * MILLI / 48)));
            (self.last, self.key) = (time, time);
        }
        if time > self.last {
            self.last = time;
            self.steps += 1;
        }
        if tag.key {
            self.interval = self.interval.max(time - self.key);
            self.key = time;
        }
        if tag.kind == Kind::Audio {
            let pieces = form.pieces(tag.size, data).into_iter();
            let lasts = pieces.map(|piece| piece.nanos()).sum();
            self.lasts = (lasts > 0).then_some(lasts);
        } else {
            shown = shown.max(self.shown);
        }
        self.shown = shown;
    }

    /// How long one tag lasts, in nanoseconds.
    pub fn lasts(&self) -> i64 {
        let span = self.first.map_or(0, |(cue, _)| self.last - cue.time);
        let usual = nanos(span).checked_div(self.steps.into());
        self.lasts.or(usual).unwrap_or(LASTS)
    }

    /// When the last tag ends, in nanoseconds.
    pub fn end(&self) -> Option<i64> {
        self.first?;
        Some(self.shown.saturating_add(self.lasts()))
    }

    /// How far independent pictures are apart at least, in milliseconds. One that the
    /// first tags do not have does not come before their end.
    pub fn interval(&self) -> i64 {
        self.interval.max(self.last - self.key)
    }

    /// How much later than it is decoded an independent picture is shown, in milliseconds
    /// and rounded up.
    pub fn lag(&self) -> i64 {
        let lag = self
            .first
            .map_or(0, |(cue, shown)| shown.saturating_sub(nanos(cue.time)));
        lag.saturating_add(MILLI - 1).div_euclid(MILLI)
    }

    /// Finish the description with what all tags together tell. None if nobody can decode
    /// the pictures. Sound that nobody knows is listed without a codec.
    pub fn settle(mut self, notes: &Notes) -> Option<(Track, Entry)> {
        let known = self.known.is_some();
        let (mut track, form) = match self.known.take() {
            Some(known) => known,
            None if self.tag.kind == Kind::Audio => (track::unknown(&self.tag), Form::Unknown),
            // Its configuration can say enough.
            None => (
                track::pictures(&self.tag, &self.config, &[], notes)?,
                Form::Unknown,
            ),
        };
        if self.tag.kind == Kind::Video {
            track.rate = self.rate(notes);
            level_vp9(&mut track);
            notes::colors(&mut track, &self.colors);
        }
        let entry = Entry {
            kind: self.tag.kind,
            number: self.tag.track,
            codec: self.tag.codec,
            stated: track::stated(&self.tag),
            form,
            first: self.first.map(|(cue, _)| cue),
            lasts: self.lasts(),
            known: known || self.tag.kind == Kind::Video,
            config: self.config,
        };
        Some((track, entry))
    }

    // Pictures per second. The notes are more exact than times in milliseconds, if they
    // mean the same.
    fn rate(&self, notes: &Notes) -> f64 {
        let span = self.first.map_or(0, |(cue, _)| self.last - cue.time);
        let measured = if span > 0 {
            f64::from(self.steps) * 1e3 / span as f64
        } else {
            0.
        };
        let same = (notes.rate / measured - 1.).abs() < 0.02;
        if same || (self.steps < FEW && notes.rate > 0. && notes.rate < FAST) {
            notes.rate
        } else {
            measured
        }
    }
}
