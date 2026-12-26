//! Read one track of a file from any moment on.

use super::gate::Gate;
use super::hunt::{Hunt, Place};
use super::sound::Shape;
use super::timeline::{Clocks, SECOND, Timeline};
use super::{Found, Lane, Packet, Walk};
use crate::file::window::{Need, READ, Window};
use crate::file::{Sample, Step, Track};
use std::{collections::VecDeque, sync::Arc};

/// How much a cursor reads at once while it hands out packets.
const PEEK: usize = 16 * 1024;
/// The same while it looks for a place before the moment, in seconds of the film: one picture
/// states a time there, or a few do.
const GLANCE: f64 = 0.1;
/// And while it goes from there to the moment. It needs all of that, and if that is not
/// enough, much more.
const APPROACH: f64 = 3.;
/// Sound before the wanted moment, for decoders that build on what came before.
const SETTLE: i64 = SECOND / 10;
/// How long before the wanted moment a subtitle can begin.
const LASTING: i64 = 10 * SECOND;
/// How far to go back at least if there is nothing to begin with, unless a second of the film
/// has more.
const BACK: u64 = 64 * 1024;
/// How often to do so for sound. It never begins far from the pictures.
const MAX_BACK: u32 = 3;
/// With more pictures than this from one that a decoder can start with, no other one is worth
/// the wait.
const MAX_HELD: usize = 4096;

/// A file as far as reading its packets takes.
pub struct Multiplex {
    pub(super) size: u64,
    /// A walk that stands at the first packet.
    pub(super) walk: Walk,
    pub(super) timeline: Timeline,
    /// The stream whose times say how far a place is.
    pub(super) guide: usize,
    /// By track, the number of its stream and how to read it, if somebody here can.
    pub(super) lanes: Vec<(usize, Option<Lane>)>,
    /// Where the file starts and ends.
    pub(super) start: Place,
    pub(super) end: Place,
    /// Whether the time of the end is only a guess.
    pub(super) guessed: bool,
}

enum Phase {
    /// Look for a place before the moment.
    Hunt(Hunt),
    /// Find the packet to begin with, from this place on.
    Settle(u64),
    /// Read on.
    Run,
    /// Nothing is left.
    End,
}

/// A position in one track.
pub struct Cursor {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    walk: Walk,
    clocks: Clocks,
    stream: usize,
    lane: Lane,
    gate: Gate,
    /// Whether the track has pictures.
    pictures: bool,
    /// The moment to show or to hear.
    goal: i64,
    /// Bytes in a second of the film.
    pace: f64,
    /// How often it went back.
    back: u32,
    /// Whether sound came from before the moment.
    before: bool,
    /// The pictures from the best one to begin with so far.
    held: Vec<Packet>,
    /// What comes next. The first sample that needs another configuration has the track with
    /// it.
    samples: VecDeque<(Sample, Option<Box<Track>>)>,
    /// What the last packet of those needs, if the track does not say it.
    shape: Option<Arc<Shape>>,
    /// Set if the sample that came last is such a first one.
    changed: Option<Box<Track>>,
}

impl Multiplex {
    /// The short name of the format.
    pub fn name(&self) -> &'static str {
        match self.walk {
            Walk::Transport(_) => "mpegts",
            Walk::Program(_) => "mpeg",
        }
    }

    /// Start reading a track so that this second can be shown or heard.
    pub fn cursor(&self, track: &Track, index: usize, seconds: f64) -> Option<Cursor> {
        let (stream, lane) = self.lanes.get(index)?;
        let lane = lane.as_ref()?.again(track);
        // Seconds come from the times of samples in whole microseconds, and a float can miss
        // those by a hair. A tick is longer than the next microsecond.
        let goal = ((seconds + 1e-6) * SECOND as f64) as i64;
        // The end can be later than anybody could tell when the file was opened.
        let goal = goal.clamp(self.start.1 - SECOND, self.end.1 + Timeline::LAP);
        let ticks = (self.end.1 - self.start.1).max(1) as f64;
        let pace = self.size as f64 / ticks * SECOND as f64;
        let glance = ((GLANCE * pace) as usize).clamp(2 * PEEK, READ);
        Some(Cursor {
            window: Window::new(self.size, glance),
            need: None,
            phase: Phase::Hunt(Hunt::new(goal, self.start, self.end, self.guessed)),
            walk: self.walk.clone(),
            clocks: Clocks::new(self.timeline.clone(), self.guide),
            stream: *stream,
            pictures: matches!(lane, Lane::Pictures(..)),
            lane,
            gate: Gate::default(),
            goal,
            pace,
            back: 0,
            before: false,
            held: Vec::new(),
            samples: VecDeque::new(),
            shape: None,
            changed: None,
        })
    }

    /// The next sample in decoding order, or nothing at the end of the track.
    pub fn next(&self, track: &Track, cursor: &mut Cursor) -> Step<Option<Sample>> {
        cursor.changed = None;
        loop {
            if let Some((sample, changed)) = cursor.samples.pop_front() {
                cursor.changed = changed;
                return Step::Done(Some(sample));
            }
            match self.advance(track, cursor) {
                Ok(true) => {}
                Ok(false) => return Step::Done(None),
                Err(need) => {
                    let Need { offset, count, .. } = need;
                    cursor.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // One step further. False at the end of the track.
    fn advance(&self, track: &Track, cursor: &mut Cursor) -> Result<bool, Need> {
        match &mut cursor.phase {
            Phase::Hunt(hunt) => {
                let Cursor { walk, window, .. } = cursor;
                let from = hunt.run(walk, window, &self.timeline, self.guide)?;
                self.begin(track, cursor, from);
            }
            &mut Phase::Settle(from) => {
                let ended = cursor.read()?;
                if !cursor.settle(track, ended, from == self.start.0) {
                    // Twice as far each time, so that it never takes many attempts.
                    let passed = cursor.walk.at().saturating_sub(from);
                    let step = passed.max(cursor.pace as u64).max(BACK);
                    cursor.back += 1;
                    let from = from.saturating_sub(step).max(self.start.0);
                    self.begin(track, cursor, from);
                }
            }
            Phase::Run => {
                if cursor.read()? {
                    cursor.phase = Phase::End;
                }
                while let Some(packet) = cursor.lane.pop() {
                    if !cursor.pictures || cursor.gate.admits(&packet) {
                        cursor.give(track, &packet);
                    }
                }
            }
            Phase::End => return Ok(false),
        }
        Ok(true)
    }

    // Read from a place on, to find the packet to begin with.
    fn begin(&self, track: &Track, cursor: &mut Cursor, from: u64) {
        cursor.walk.jump(from);
        if cursor.back == 0 {
            let approach = (APPROACH * cursor.pace) as usize;
            cursor.window.stride(approach.clamp(PEEK, READ));
        }
        cursor.clocks.jump();
        cursor.lane = cursor.lane.again(track);
        cursor.gate = Gate::default();
        cursor.held.clear();
        cursor.before = false;
        cursor.phase = Phase::Settle(from);
        if let Lane::Signs(_) = cursor.lane {
            // Later ones can need those from before, so all of them count.
            cursor.window.stride(PEEK);
            cursor.phase = Phase::Run;
        }
    }
}

impl Cursor {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        if let Phase::Settle(_) = self.phase {
            self.window.stride(2 * bytes.len());
        }
    }

    /// Give subtitles from this many seconds before the moment on. They can still be on the
    /// screen. Say so before the first step.
    pub fn lead(&mut self, seconds: f64) {
        if let (Lane::Signs(_), Phase::Hunt(hunt)) = (&self.lane, &mut self.phase) {
            hunt.lead(((seconds * SECOND as f64) as i64).clamp(0, LASTING));
        }
    }

    /// How far the file has been read, in ticks.
    pub fn reached(&self) -> Option<i64> {
        self.clocks.reached()
    }

    /// The first byte that a coming sample can have, of those that it has seen.
    pub fn pending(&self) -> Option<u64> {
        let next = self.samples.front().map(|(sample, _)| sample.offset);
        match self.phase {
            // It can go back to any place where it was.
            Phase::Hunt(_) => Some(0),
            Phase::Settle(from) => Some(from),
            Phase::Run => next.or(self.lane.since()),
            Phase::End => next,
        }
    }

    /// Whether it still looks for its place.
    pub fn is_hunting(&self) -> bool {
        matches!(self.phase, Phase::Hunt(_))
    }

    /// The track as the last sample needs it, if the one before it needed something else.
    pub fn changed(&self) -> Option<&Track> {
        self.changed.as_deref()
    }

    // Look at the next packet of the file. True at its end.
    fn read(&mut self) -> Result<bool, Need> {
        match self.walk.next(&self.window)? {
            Found::Nothing => {}
            Found::End => {
                self.lane.finish();
                return Ok(true);
            }
            Found::Piece(piece) => {
                let is_own = piece.stream == self.stream;
                let is_rare = is_own && matches!(self.lane, Lane::Signs(_));
                let clocks = &mut self.clocks;
                let stated = piece.stamp.map(|stamp| {
                    if is_rare {
                        clocks.beside(piece.at, stamp)
                    } else {
                        clocks.read(piece.stream, piece.at, stamp)
                    }
                });
                if is_own {
                    self.lane.push(&piece, stated);
                }
            }
        }
        Ok(false)
    }

    // Take in the packets that came, until the one to begin with is certain. `whole` says
    // that there are none before this place. False if the search has to go back.
    fn settle(&mut self, track: &Track, ended: bool, whole: bool) -> bool {
        while let Some(packet) = self.lane.pop() {
            let enough = if self.pictures {
                self.weigh(packet, whole)
            } else {
                self.listen(packet, whole)
            };
            match enough {
                Some(true) => {}
                Some(false) => return false,
                None => continue,
            }
            self.run(track);
            return true;
        }
        if !ended {
            // Without anything to begin with, nobody needs what lies behind a hole.
            let hopeless = self.walk.hole().is_some() && self.held.is_empty() && !self.before;
            let last = whole || !self.pictures && self.back >= MAX_BACK;
            return last || !hopeless;
        }
        // Sound can be over before the pictures are.
        let found = !self.held.is_empty() || !self.pictures || whole;
        if found {
            self.run(track);
            self.phase = Phase::End;
        }
        found
    }

    // Hand out what was held back, and from now on everything at once.
    fn run(&mut self, track: &Track) {
        for packet in std::mem::take(&mut self.held) {
            self.give(track, &packet);
        }
        self.window.stride(PEEK);
        self.phase = Phase::Run;
    }

    // Look at the next picture. The result is whether the one to begin with is certain, or
    // whether there is none here.
    fn weigh(&mut self, packet: Packet, whole: bool) -> Option<bool> {
        // Whatever is decoded later is also shown later.
        let late = packet.decode > self.goal;
        let first = self.held.is_empty();
        if packet.key && (packet.ready <= self.goal || first && whole) {
            self.held.clear();
            self.gate = Gate::default();
        } else if first {
            return (late && !whole).then_some(false);
        }
        if self.gate.admits(&packet) {
            self.held.push(packet);
        }
        (late || self.held.len() >= MAX_HELD).then_some(true)
    }

    // The same for sound.
    fn listen(&mut self, packet: Packet, whole: bool) -> Option<bool> {
        let from = self.goal - SETTLE;
        let until = packet.time.saturating_add_unsigned(packet.duration);
        if until <= from {
            self.before = true;
            return None;
        }
        // What it takes to hear the moment can lie in front of this place.
        if packet.time > from && !self.before && !whole && self.back < MAX_BACK {
            return Some(false);
        }
        self.held.push(packet);
        Some(true)
    }

    // Hand out a packet, unless no decoder can read it.
    fn give(&mut self, track: &Track, packet: &Packet) {
        let mut changed = None;
        if packet.shape != self.shape {
            let mut track = Box::new(track.clone());
            let shape = packet.shape.as_ref();
            if shape.is_some_and(|shape| shape.describe(&mut track).is_none()) {
                return;
            }
            self.shape = packet.shape.clone();
            changed = Some(track);
        }
        let last = packet.parts.len().saturating_sub(1);
        for (index, part) in packet.parts.iter().enumerate() {
            let sample = Sample {
                offset: part.offset,
                size: u32::try_from(part.size).unwrap_or(0),
                time: packet.time,
                duration: packet.duration,
                key: packet.key,
                more: index < last,
            };
            self.samples.push_back((sample, changed.take()));
        }
    }
}
