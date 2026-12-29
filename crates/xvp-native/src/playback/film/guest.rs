//! Plays a file that somebody else's [`Reader`] reads.
//!
//! A [`Film`] passes a file on that no reader of the core understands, with all that it
//! loaded and all that the viewer wanted until then. The reader works on a thread of its
//! own, see [`desk`], and gets its bytes from the downloads of the player like everybody
//! else. If it does not understand the file either, the film has it back, and then plays as
//! much of it as it can.

mod desk;
mod scroll;
mod strand;
mod trail;
mod visit;

use super::{
    Film, Stage as Opening, Stop, Wishes, names,
    playing::{Lists, SOON, START},
    reads::{FIRST, Reads},
};
use crate::playback::{
    Contents, Lane, News, Reader, Reason, Status,
    readers::Readers,
    source::{Act, Feed, Input, Outbox},
};
#[cfg(test)]
pub use desk::hang;
use desk::{Desk, Failure};
use std::time::Duration;
use trail::Trail;
use visit::Visit;
use xvp_core::{
    engine::{Error, Missing},
    file::Kind,
    order::sort_by_key,
    time::Time,
};

/// A reader that waits goes on with this much, even if it wants more.
const SOME: usize = 16 * 1024;

enum Stage {
    /// The reader has no thread yet. The first answer tells how large the file is.
    Sizing(Box<dyn Reader>, Readers),
    /// The reader finds out what is in the file.
    Opening,
    /// The device has to say what it decodes.
    Asking {
        contents: Contents,
        tracks: Vec<usize>,
    },
    Playing(Box<Visit>),
    Over,
}

/// See the [module](self).
pub(in crate::playback) struct Guest {
    nearby: bool,
    reads: Reads,
    trail: Trail,
    /// The end of the bytes that the reader waits for, if somebody waits for the reader.
    lacks: Option<u64>,
    desk: Option<Desk>,
    stage: Stage,
    wishes: Wishes,
    /// The picture that the viewer points at before there is one.
    preview: Option<(Time, bool)>,
    now: Duration,
}

impl Guest {
    /// Go on with a file where a film left it.
    pub fn new(film: Film, reader: Box<dyn Reader>, readers: &Readers) -> Self {
        Self {
            nearby: film.nearby,
            reads: film.reads,
            trail: Trail::new(film.wishes.preferences.memory),
            lacks: None,
            desk: None,
            stage: Stage::Sizing(reader, readers.clone()),
            wishes: film.wishes,
            preview: film.preview,
            now: film.now,
        }
    }

    /// Give the file back. Nobody else can have it any more.
    pub fn leave(self) -> Film {
        Film {
            nearby: self.nearby,
            alone: true,
            music: false,
            yields: false,
            reads: self.reads,
            stage: Opening::Sizing,
            wishes: self.wishes,
            preview: self.preview,
            doubt: None,
            station: None,
            interval: None,
            endless: None,
            now: self.now,
        }
    }

    /// How many bytes of the file it holds on to, without those that are in packets.
    #[cfg(test)]
    pub fn kept(&self) -> u64 {
        let blocks = self.reads.blocks().into_iter();
        blocks.map(|(_, block)| block.len() as u64).sum()
    }

    /// Whether the reader has something new, or waits for something.
    pub fn is_called(&self) -> bool {
        self.desk.as_ref().is_some_and(Desk::has_news)
    }

    fn apply(&mut self, input: Input<'_>, out: &mut Outbox) -> Result<(), Stop> {
        let now = self.now;
        let (wishes, reads) = (&mut self.wishes, &mut self.reads);
        let mut playing = match (&mut self.stage, &self.desk) {
            (Stage::Playing(visit), Some(desk)) => Some((visit, desk)),
            _ => None,
        };
        match input {
            Input::Play => {
                wishes.wanted = true;
                if let Some((visit, desk)) = playing {
                    visit.play(wishes, desk, out);
                }
            }
            Input::Pause => wishes.wanted = false,
            // All that was read is still here, so it does not matter what the shelves hold.
            Input::Seek { to, held: _ } => {
                wishes.start = to;
                if let Some((visit, desk)) = playing {
                    visit.seek(to, wishes, desk, out);
                }
            }
            Input::Position(at) => {
                if let Some((visit, _)) = playing {
                    visit.at(at, now);
                }
            }
            Input::Starved { next } => {
                if let Some((visit, desk)) = playing {
                    visit.starved(next, wishes, desk, out)?;
                }
            }
            Input::Rate(rate) => {
                if rate.is_finite() && rate > 0. {
                    wishes.rate = rate.clamp(0.25, 4.);
                }
            }
            Input::Reserve(reserve) => {
                wishes.reserve = reserve;
                return Ok(());
            }
            Input::Select { lane, choice } => {
                wishes.choices[lane as usize] = choice;
                if let Some((visit, desk)) = playing {
                    visit.select(lane, wishes, desk, out);
                }
            }
            Input::Subtitle { choice, delay } | Input::SecondSubtitle { choice, delay } => {
                let slot = usize::from(matches!(input, Input::SecondSubtitle { .. }));
                (wishes.subtitle[slot], wishes.delay[slot]) = (choice, delay);
                if let Some((visit, desk)) = playing {
                    visit.read_texts(wishes, desk, out);
                }
            }
            Input::Preview(at) => match &mut playing {
                Some((visit, _)) => visit.preview(at, out),
                None => self.preview = at.map(|at| (at, false)),
            },
            Input::Thumbnail(at) => match &mut playing {
                Some((visit, _)) => visit.preview(Some(at), out),
                None => self.preview = Some((at, true)),
            },
            Input::Prefer(preferences) => {
                wishes.preferences = preferences;
                self.trail.limit(wishes.preferences.memory);
                if let Some((visit, desk)) = playing {
                    visit.limit(wishes.preferences.memory);
                    visit.select(Lane::Sound, wishes, desk, out);
                }
            }
            Input::Inspected(answers) => self.inspected(answers, out)?,
            Input::Responded { id, response } => reads.responded(id, &response, now, out)?,
            Input::Received { id, bytes } => {
                reads.measure(id, bytes.len(), now);
                if !reads.received(id, bytes, self.lacks.as_slice())? {
                    return Ok(());
                }
            }
            Input::Finished(id) => reads.finished(id, now, out)?,
            Input::Broke { id, cause } => reads.broke(id, cause, now, out)?,
            Input::Tick => {
                if reads.size().is_none() && reads.count(Reason::Media) == 0 {
                    reads.read(0, FIRST, Reason::Media, now, out);
                }
            }
        }
        self.advance(out)
    }

    /// Go on with what is here.
    fn advance(&mut self, out: &mut Outbox) -> Result<(), Stop> {
        let now = self.now;
        let holds = matches!(&self.stage, Stage::Playing(visit) if visit.holds(START));
        self.reads.rest(holds && !self.wishes.wanted);
        self.reads.send(now, out);
        if let Stage::Sizing(..) = self.stage
            && !self.begin()?
        {
            return Ok(());
        }
        let Some(desk) = &self.desk else {
            return Ok(());
        };
        let report = desk.collect();
        if report.failure == Some(Failure::Unread) {
            return Err(Stop::Unread("a format that no reader here understands"));
        }
        if let Stage::Playing(visit) = &mut self.stage {
            visit.watch(report.busy, report.steps, now);
            match report.failure {
                Some(Failure::Lost) => visit.lost(desk),
                Some(_) => visit.broken(),
                None => (),
            }
            visit.take(report.samples, report.ended);
            if let Some(place) = desk.place() {
                visit.guess(place.at, self.reads.size());
            }
            visit.advance(&self.wishes, &self.reads, desk.place(), now, out)?;
        } else if let Some(contents) = report.contents {
            self.ask_device(contents, out)?;
        } else if let Some(error) = self.reads.trouble() {
            return Err(error.clone().into());
        }
        self.load(out);
        Ok(())
    }

    /// Start the thread, once it is clear how large the file is or that nobody knows.
    fn begin(&mut self) -> Result<bool, Stop> {
        if self.reads.size().is_none() && !self.reads.is_in_order() {
            return Ok(false);
        }
        if let Stage::Sizing(reader, readers) = std::mem::replace(&mut self.stage, Stage::Opening) {
            let (size, in_order) = (self.reads.size(), self.reads.is_in_order());
            self.desk = Desk::new(reader, &readers, size, in_order);
        }
        if self.desk.is_none() {
            return Err(Stop::Unread("a device without a free thread"));
        }
        Ok(true)
    }

    /// Get the bytes that the reader needs, and give it those that are here.
    fn load(&mut self, out: &mut Outbox) {
        let Some(desk) = &self.desk else {
            return;
        };
        let (filling, opens, hurry) = match &self.stage {
            Stage::Playing(visit) => (visit.is_filling(), false, visit.is_hurried()),
            Stage::Opening => (true, true, true),
            _ => (false, true, true),
        };
        let mut mark = u64::MAX;
        let place = desk.place();
        if let Some(place) = place {
            let goals = (filling, opens);
            let reads = &mut self.reads;
            mark = self.trail.follow(place, goals, reads, self.now, out);
            self.trail.let_go(self.nearby, reads);
        }
        let size = self.reads.size();
        // Without a hurry, larger pieces are better.
        self.lacks = place.filter(|_| hurry).and_then(|place| {
            let end = place.at + place.lacks?.min(SOME) as u64;
            Some(end.min(size.unwrap_or(end)))
        });
        self.reads.look(self.lacks.as_slice());
        desk.lend(self.reads.blocks(), size, filling, mark);
    }

    /// Ask what the device decodes of a file.
    fn ask_device(&mut self, contents: Contents, out: &mut Outbox) -> Result<(), Stop> {
        let tracks = contents.tracks.iter().enumerate();
        let known = tracks.filter_map(|(at, track)| Some((at, names::mime(track)?)));
        let (tracks, formats): (Vec<_>, Vec<_>) = known.unzip();
        if tracks.is_empty() {
            return Err(Stop::Unread("no pictures and no sound"));
        }
        self.stage = Stage::Asking { contents, tracks };
        out.push(Act::Inspect(formats));
        Ok(())
    }

    /// Begin to play, unless the device lacks something.
    fn inspected(&mut self, answers: &[bool], out: &mut Outbox) -> Result<(), Stop> {
        let (contents, tracks) = match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Asking { contents, tracks } => (contents, tracks),
            stage => {
                self.stage = stage;
                return Ok(());
            }
        };
        let all = &contents.tracks;
        let tracks = tracks.into_iter().zip(answers);
        let playable: Vec<_> = tracks
            .filter_map(|(at, plays)| plays.then_some(at))
            .collect();
        let of = |kind| {
            let list = playable.iter().copied();
            let list: Vec<_> = list.filter(|track| all[*track].kind == kind).collect();
            (all.iter().any(|track| track.kind == kind), list)
        };
        let (has_pictures, mut pictures) = of(Kind::Video);
        let (_, sounds) = of(Kind::Audio);
        // A silent film is better than none, but nobody wants to hear one without seeing it.
        if pictures.is_empty() && (has_pictures || sounds.is_empty()) {
            return Err(Stop::Declined("a codec that this device lacks"));
        }
        let size = |track: &usize| u64::from(all[*track].width) * u64::from(all[*track].height);
        sort_by_key(&mut pictures, size);
        let texts = all.iter().enumerate();
        let texts = texts.filter(|(_, track)| names::subtitle(track).is_some());
        let lists = Lists {
            texts: texts.map(|(at, _)| at).collect(),
            lanes: [pictures, sounds],
        };
        let Some(desk) = &self.desk else {
            return Ok(());
        };
        let (nearby, wishes) = (self.nearby, &self.wishes);
        let visit = Visit::new(contents, lists, nearby, desk, wishes, self.now, out);
        if let Some((at, _)) = self.preview.take() {
            visit.preview(Some(at), out);
        }
        self.stage = Stage::Playing(Box::new(visit));
        Ok(())
    }

    fn stop(&mut self, stop: Stop, out: &mut Outbox) {
        // The thread leaves as soon as it can.
        self.desk = None;
        let stage = std::mem::replace(&mut self.stage, Stage::Over);
        let mut playing = match stage {
            Stage::Playing(visit) => Some(visit),
            _ => None,
        };
        let error = match stop {
            Stop::Unread(_) if playing.is_none() => return out.push(Act::Pass),
            Stop::Declined(reason) if playing.is_none() => {
                return out.push(Act::Tell(News::Declined(reason)));
            }
            Stop::Is(kind) => return out.push(Act::Is(kind)),
            Stop::Failed(error) => error,
            Stop::Unread(reason) | Stop::Declined(reason) => {
                Error::Unsupported(Missing::Feature(reason))
            }
            // Only the readers of the core look for broadcasts.
            Stop::Endless => Error::Unsupported(Missing::Feature("a broadcast")),
        };
        if let Some(visit) = &mut playing {
            visit.run(false, out);
        }
        out.status(Status::Failed);
        out.push(Act::Fail(error));
    }
}

impl Feed for Guest {
    fn handle(&mut self, input: Input<'_>, now: Duration, out: &mut Outbox) {
        self.now = now;
        if let Stage::Over = self.stage {
            return;
        }
        if let Err(stop) = self.apply(input, out) {
            self.stop(stop, out);
        }
    }

    fn deadline(&self) -> Option<Duration> {
        if let Stage::Over = self.stage {
            return None;
        }
        if self.is_called() {
            return Some(self.now);
        }
        let (mut halts, mut patience) = (None, None);
        if let Stage::Playing(visit) = &self.stage {
            // Nobody knows where the clock is while the platform sets it.
            halts = visit.halts(&self.wishes);
            halts = halts.map(|at| at.max(self.now + SOON));
            patience = visit.patience();
        }
        [self.reads.due(), halts, patience]
            .into_iter()
            .flatten()
            .min()
    }

    fn speed(&self) -> f64 {
        self.reads.speed()
    }
}
