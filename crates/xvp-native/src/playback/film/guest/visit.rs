//! A file that another reader reads, once it is open: what to read, what to give and when
//! the clock runs.
//!
//! This is what [`Playing`](super::super::playing::Playing) does with the same numbers. But
//! there the file has a list of its samples, and here nobody knows where one is before the
//! reader came by.

use super::{
    desk::Desk,
    scroll::Scroll,
    strand::{NEVER, SKEW, Strand},
    trail::Place,
};
use crate::playback::{
    Contents, Format, Lane, News, Offer, Piece, Preview, Sample, Status,
    film::{
        Stop, Wishes, names,
        playing::{BATCH, EARLY, Lists, MARGIN, NEWS, PACKETS, ROUNDING, Room, SOON, START},
        reads::Reads,
        reel::Here,
    },
    source::{Act, Outbox},
};
use std::{sync::Arc, time::Duration};
use xvp_core::{
    captions::pictures::Pictures,
    engine::Error,
    file::{Kind, Track},
    history::History,
    memory::Memory,
    start,
    time::Time,
};

/// Outputs play on across less than this.
const HOLE: Time = Time::from_millis(100);
/// A place that is no further behind what is here comes sooner without a jump.
const SHORT: Time = Time::from_millis(2_000);
/// Subtitles that are shown later than the picture are needed from before it, but no more of
/// them than this.
const LEAD: Time = Time::from_millis(10_000);
/// One that began before the place where a viewer goes can still be on the screen there. A
/// file on this device can be read from this much earlier.
const LINE: Time = Time::from_millis(5_000);
/// Subtitles for a viewer who goes back.
const PAST: Time = Time::from_millis(30_000);
/// A reader that computes for so long while nothing is left to play hangs.
const PATIENCE: Duration = Duration::from_secs(15);
/// A device decodes no more pictures than this for one on the timeline, and no more bytes.
const LOOKS: (usize, usize) = (90, 2 * 1024 * 1024);

/// See the [module](self).
pub struct Visit {
    nearby: bool,
    room: Room,
    tracks: Vec<Track>,
    lists: Lists,
    formats: Vec<Option<Arc<Format>>>,
    /// The chosen pictures and all sounds that play.
    strands: Vec<Strand>,
    /// The tracks that the outputs play.
    chosen: [Option<usize>; 2],
    scrolls: Vec<Scroll>,
    /// Position of the chosen subtitles in the offer.
    text: [Option<usize>; 2],
    /// How long the film is, as far as anybody knows, and what the application heard.
    length: Time,
    told: Time,
    /// Whether the file says how long it is.
    stated: bool,
    /// The latest time that the reader came by since its last jump.
    front: Time,
    /// A sample that seems to come long after all others. The next one tells whether that is a
    /// hole in the file or a damaged time.
    leap: Option<Sample>,
    /// Whether the reader was sent to the beginning because it finds no other place.
    through: bool,
    /// Whether the reader never went anywhere, so that it is at the beginning.
    untouched: bool,
    /// Whether it reads from the beginning since its last jump.
    begins: bool,
    /// Whether somebody computed how long the file could be.
    guessed: bool,
    position: Time,
    /// When the clock was there.
    since: Duration,
    /// Up to where the shelves let go of their media.
    released: Time,
    /// Whether the clock was sent to the position and is not there yet.
    skipped: bool,
    running: bool,
    /// Whether there was enough to play since the last seek.
    primed: bool,
    /// Whether the clock ran since then.
    begun: bool,
    status: Status,
    /// Where the outputs had nothing although they got it. It was given again.
    resynced: Option<Time>,
    /// Whether to read until everything is full. Otherwise the reader rests.
    filling: bool,
    /// What went wrong. It counts once there is nothing left to play.
    trouble: Option<Error>,
    /// How far the reader was when it last got ahead, and when.
    steps: u64,
    moved: Duration,
    /// Whether it computes, and whether there is too little to play.
    busy: bool,
    waits: bool,
}

const fn index(lane: Lane) -> usize {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}

impl Visit {
    /// Start a file at the place that the viewer wants. `nearby` tells that its bytes are on
    /// this device.
    pub fn new(
        contents: Contents,
        lists: Lists,
        nearby: bool,
        desk: &Desk,
        wishes: &Wishes,
        now: Duration,
        out: &mut Outbox,
    ) -> Self {
        let Contents {
            tracks,
            chapters,
            tags,
            cover,
            end,
        } = contents;
        let length = end.unwrap_or_default().max(Time::ZERO);
        let mut visit = Self {
            nearby,
            room: Room::new(wishes.preferences.memory, nearby),
            formats: vec![None; tracks.len()],
            tracks,
            lists,
            strands: Vec::new(),
            chosen: [None; 2],
            scrolls: Vec::new(),
            text: [None; 2],
            length,
            told: length,
            stated: end.is_some(),
            front: NEVER,
            leap: None,
            through: false,
            untouched: true,
            begins: true,
            guessed: false,
            position: Time::ZERO,
            since: now,
            released: Time::ZERO,
            skipped: false,
            running: false,
            primed: false,
            begun: false,
            status: Status::Loading,
            resynced: None,
            filling: true,
            trouble: None,
            steps: 0,
            moved: now,
            busy: false,
            waits: true,
        };
        out.push(Act::Tell(visit.timeline()));
        out.push(Act::Tell(News::Offer(visit.offer())));
        if !tags.is_empty() || !chapters.is_empty() {
            out.push(Act::Tell(News::About { tags, chapters }));
        }
        if let Some(cover) = cover.filter(|cover| !cover.is_empty()) {
            out.push(Act::Tell(News::Cover(Piece::all(cover))));
        }
        visit.position = visit.clamp(wishes.start);
        for lane in Lane::ALL {
            visit.choose(lane, wishes, out);
        }
        for track in visit.lists.texts.clone() {
            let format = visit.format(track, out);
            let film = visit.lists.lanes[0].first().map(|at| &visit.tracks[*at]);
            let pictures = Pictures::new(&format.track, film);
            visit.scrolls.push(Scroll::new(track, format, pictures));
        }
        visit.text = visit.reads(wishes);
        visit.jump(visit.position, wishes, desk, out);
        visit
    }

    /// What there is to choose from.
    fn offer(&self) -> Offer {
        let qualities = |list: &[usize]| {
            let qualities = list
                .iter()
                .map(|track| names::quality(&self.tracks[*track]));
            qualities.collect()
        };
        let is_missing = |track: &usize| {
            let is_media = matches!(self.tracks[*track].kind, Kind::Video | Kind::Audio);
            is_media && !self.lists.lanes.iter().any(|lane| lane.contains(track))
        };
        let missing: Vec<_> = (0..self.tracks.len()).filter(is_missing).collect();
        let texts = self.lists.texts.iter();
        Offer {
            pictures: qualities(&self.lists.lanes[0]),
            sounds: qualities(&self.lists.lanes[1]),
            two_subtitles: true,
            subtitles: texts
                .filter_map(|track| names::subtitle(&self.tracks[*track]))
                .collect(),
            missing: qualities(&missing),
        }
    }

    /// Where a viewer can go. Nobody knows more than what was read if the file says nothing.
    fn timeline(&self) -> News {
        News::Timeline {
            start: Time::ZERO,
            end: self.length,
            live: false,
            distance: Time::ZERO,
        }
    }

    fn clamp(&self, to: Time) -> Time {
        let to = to.max(Time::ZERO);
        if self.stated || self.is_done() {
            to.min(self.length)
        } else {
            to
        }
    }

    fn format(&mut self, track: usize, out: &mut Outbox) -> Arc<Format> {
        let about = &self.tracks[track];
        let format = self.formats[track].get_or_insert_with(|| out.format(about.clone()));
        Arc::clone(format)
    }

    /// Decide what an output plays. True if that is something new.
    fn choose(&mut self, lane: Lane, wishes: &Wishes, out: &mut Outbox) -> bool {
        let list = &self.lists.lanes[index(lane)];
        let chosen = wishes.choices[index(lane)].filter(|choice| *choice < list.len());
        let choice =
            chosen.unwrap_or_else(|| wishes.prefers(list.iter().map(|track| &self.tracks[*track])));
        let track = list.get(choice).copied();
        let before = std::mem::replace(&mut self.chosen[index(lane)], track);
        if track.is_none() || before == track {
            return false;
        }
        out.push(Act::Tell(News::Chosen { lane, choice }));
        true
    }

    /// The subtitles that the viewer wants, if there are such.
    fn reads(&self, wishes: &Wishes) -> [Option<usize>; 2] {
        let texts = &self.lists.texts;
        wishes
            .subtitle
            .map(|track| track.filter(|choice| *choice < texts.len()))
    }

    /// The tracks that the reader should give. Another language or other subtitles are here
    /// at once if they come along, and cost little beside the pictures.
    fn wanted(&self) -> Vec<usize> {
        let picture = self.chosen[0].into_iter();
        let sounds = self.lists.lanes[1].iter().copied();
        let texts = self.lists.texts.iter().copied();
        picture.chain(sounds).chain(texts).collect()
    }

    /// Send the reader somewhere else, and show that next. Nothing that is here goes on
    /// there.
    fn jump(&mut self, to: Time, wishes: &Wishes, desk: &Desk, out: &mut Outbox) {
        let media = self.chosen[0].into_iter();
        let media: Vec<_> = media.chain(self.lists.lanes[1].iter().copied()).collect();
        self.strands.clear();
        for track in media {
            let format = self.format(track, out);
            let mut strand = Strand::new(track, format, to);
            strand.media = out.number();
            self.strands.push(strand);
        }
        let line = if self.nearby { LINE } else { Time::ZERO };
        let lead = self
            .text
            .iter()
            .zip(wishes.delay)
            .filter_map(|(text, delay)| text.map(|_| line + delay.min(LEAD).max(Time::ZERO)))
            .max()
            .unwrap_or_default();
        let from = (to - lead).max(Time::ZERO);
        for scroll in &mut self.scrolls {
            scroll.restart(from);
        }
        (self.front, self.through, self.begins) = (NEVER, false, from == Time::ZERO);
        self.leap = None;
        (self.filling, self.trouble) = (true, None);
        let is_there = std::mem::take(&mut self.untouched) && from == Time::ZERO;
        desk.go(self.wanted(), (!is_there).then_some(from));
        self.released = to;
        out.push(Act::Flush { to, keep: None });
    }

    /// What an output plays.
    fn strand(&self, lane: Lane) -> Option<&Strand> {
        let track = self.chosen[index(lane)]?;
        self.strands.iter().find(|strand| strand.track == track)
    }

    fn playing(&self) -> impl Iterator<Item = &Strand> + Clone {
        let is_chosen = |strand: &&Strand| self.chosen.contains(&Some(strand.track));
        self.strands.iter().filter(is_chosen)
    }

    fn is_done(&self) -> bool {
        !self.strands.is_empty() && self.playing().all(Strand::is_done)
    }

    // What the reader does.

    /// Account for what the reader found.
    pub fn take(&mut self, samples: Vec<Sample>, ended: bool) {
        for sample in samples {
            let track = sample.track;
            if !self.strands.iter().any(|strand| strand.track == track) {
                self.add(sample);
                continue;
            }
            let leaps = self.leaps(&sample);
            if let Some(last) = self.leap.take() {
                let mut strands = self.strands.iter_mut();
                match strands.find(|strand| !leaps && strand.track == last.track) {
                    Some(strand) => strand.mend(last),
                    None => self.add(last),
                }
            } else if leaps {
                self.leap = Some(sample);
                continue;
            }
            self.add(sample);
        }
        if let Some(last) = self.leap.take_if(|_| ended) {
            self.add(last);
        }
        for strand in &mut self.strands {
            strand.pass(self.front);
            if ended {
                strand.finish();
            }
        }
    }

    /// Whether a sample seems to come long after everything that the reader came by.
    fn leaps(&self, sample: &Sample) -> bool {
        let mut strands = self.strands.iter();
        let strand = strands.find(|strand| strand.track == sample.track);
        let due = strand.and_then(|strand| strand.due(sample));
        self.front > NEVER && due.is_some_and(|due| due > self.front + SKEW)
    }

    fn add(&mut self, sample: Sample) {
        let track = sample.track;
        if let Some(strand) = self.strands.iter_mut().find(|s| s.track == track) {
            strand.add(sample);
            self.front = self.front.max(strand.edge());
        } else if let Some(scroll) = self.scrolls.iter_mut().find(|s| s.track == track) {
            scroll.add(sample);
        }
    }

    /// The reader cannot go where it was sent. It can still read all that lies before.
    pub fn lost(&mut self, desk: &Desk) {
        if std::mem::replace(&mut self.through, true) {
            self.trouble = Some(Error::Media("The file cannot be read from here."));
            return;
        }
        for scroll in &mut self.scrolls {
            scroll.restart(Time::ZERO);
        }
        desk.go(self.wanted(), Some(Time::ZERO));
    }

    /// The reader broke down, so nothing more comes.
    pub fn broken(&mut self) {
        let error = Error::Media("The reader of the file broke down.");
        self.trouble.get_or_insert(error);
    }

    /// Whether the reader computes, and how often it got ahead.
    pub fn watch(&mut self, busy: bool, steps: u64, now: Duration) {
        if !busy || self.steps != steps {
            self.moved = now;
        }
        (self.busy, self.steps) = (busy, steps);
    }

    /// When to give a reader up that does not get ahead.
    pub fn patience(&self) -> Option<Duration> {
        (self.busy && self.waits).then(|| self.moved + PATIENCE)
    }

    // What the viewer does.

    /// Play on from the beginning if the film is over.
    pub fn play(&mut self, wishes: &Wishes, desk: &Desk, out: &mut Outbox) {
        if self.status == Status::Ended {
            self.seek(Time::ZERO, wishes, desk, out);
        }
    }

    /// Where the clock is. At the end it can stand still a moment before that, and stays
    /// until the viewer goes somewhere else.
    pub fn at(&mut self, position: Time, now: Duration) {
        if self.status != Status::Ended {
            (self.position, self.since) = (self.clamp(position), now);
        }
        self.skipped = false;
    }

    /// Go somewhere else.
    pub fn seek(&mut self, to: Time, wishes: &Wishes, desk: &Desk, out: &mut Outbox) {
        self.position = self.clamp(to);
        let to = self.position;
        (self.primed, self.begun, self.skipped) = (false, false, false);
        self.resynced = None;
        self.run(false, out);
        let is_near = |strand: &Strand| strand.has(to - SHORT) && self.trouble.is_none();
        let is_here = |strand: &Strand| strand.has(to) || is_near(strand);
        if self.playing().all(is_here) {
            self.rewind(to, out);
        } else {
            self.jump(to, wishes, desk, out);
        }
    }

    /// Show another place with what is here.
    fn rewind(&mut self, to: Time, out: &mut Outbox) {
        for strand in &mut self.strands {
            strand.rewind(to);
            strand.media = out.number();
        }
        (self.filling, self.released) = (true, to);
        out.push(Act::Flush { to, keep: None });
    }

    /// The viewer wants another track, or leaves it to the film again.
    pub fn select(&mut self, lane: Lane, wishes: &Wishes, desk: &Desk, out: &mut Outbox) {
        if !self.choose(lane, wishes, out) {
            return;
        }
        let from = self.position;
        self.run(false, out);
        self.resynced = None;
        if lane == Lane::Picture {
            // Only the pictures that somebody sees are read.
            return self.jump(from, wishes, desk, out);
        }
        out.push(Act::Replace { lane, from });
        let track = self.chosen[index(lane)];
        if let Some(strand) = self.strands.iter_mut().find(|s| Some(s.track) == track) {
            strand.rewind(from);
            strand.media = out.number();
        }
        self.filling = true;
    }

    /// The viewer wants these subtitles, or none.
    pub fn read_texts(&mut self, wishes: &Wishes, desk: &Desk, out: &mut Outbox) {
        self.text = self.reads(wishes);
        for scroll in &mut self.scrolls {
            scroll.told = false;
        }
        // Those that come later than before can be some that nobody read.
        let lacks = self.text.iter().zip(wishes.delay).any(|(text, delay)| {
            let from = (self.position - delay).max(Time::ZERO);
            delay > Time::ZERO && text.is_some_and(|text| self.scrolls[text].from > from)
        });
        if lacks {
            self.run(false, out);
            self.jump(self.position, wishes, desk, out);
        }
    }

    /// The viewer points at a moment. Only what is here can be shown, because another place
    /// takes the reader away from what plays.
    pub fn preview(&self, at: Option<Time>, out: &mut Outbox) {
        let Some(at) = at else {
            return;
        };
        let at = self.clamp(at);
        let strand = self.strand(Lane::Picture).filter(|strand| strand.has(at));
        let packets = strand.map(|strand| strand.look(at, LOOKS.0, LOOKS.1));
        let packets = packets.filter(|packets| !packets.is_empty());
        out.push(Act::Tell(News::Preview(packets.map(Preview::Frames))));
    }

    /// The outputs have nothing to show at the position. `next` is where they could go on.
    pub fn starved(
        &mut self,
        next: Option<Time>,
        wishes: &Wishes,
        desk: &Desk,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        if self.skipped {
            return Ok(());
        }
        if let Some(to) = self.resumes(self.position + EARLY) {
            self.skip(to, out);
            return Ok(());
        }
        let done = self.is_done();
        let past = |to: &Time| {
            let mut strands = self.playing();
            *to > self.position && strands.all(|strand| strand.is_done() || strand.edge() >= *to)
        };
        if let Some(to) = next.filter(past) {
            self.skip(to, out);
            return Ok(());
        }
        let media = |strand: &Strand| strand.at(self.position + EARLY) == Here::Media;
        if self.playing().any(media) {
            // An output that is short of memory drops what it had. Give it again.
            if self.resynced.is_none_or(|at| at != self.position) {
                self.seek(self.position, wishes, desk, out);
                self.resynced = Some(self.position);
                return Ok(());
            }
            if self.is_full() {
                return Err(Error::Media("The times in the file make no sense.").into());
            }
        }
        self.run(false, out);
        // An output may stop just short of the end.
        if done {
            self.position = self.length;
        }
        Ok(())
    }

    // What follows from it.

    /// When the clock comes to a hole of the film, or has to wait if nothing comes before
    /// that.
    pub fn halts(&self, wishes: &Wishes) -> Option<Duration> {
        if !self.running || self.skipped {
            return None;
        }
        let pause = self
            .playing()
            .map(|strand| strand.lasts(self.position))
            .max();
        let pause = pause.filter(|pause| self.resumes(*pause).is_some());
        let open = self.playing().filter(|strand| !strand.is_done());
        let edge = open.map(Strand::edge).min();
        let edge = edge.map(|edge| edge - wishes.cushion(true));
        let at = pause.into_iter().chain(edge).min()?;
        let left = (at - self.position).as_seconds() / wishes.rate;
        Some(self.since + Duration::try_from_secs_f64(left).ok()? + SOON)
    }

    /// Take no more memory than this. What is here already can stay.
    pub fn limit(&mut self, memory: Option<Memory>) {
        self.room = Room::new(memory, self.nearby);
    }

    /// Go on with what is here. `place` is where the reader is.
    pub fn advance(
        &mut self,
        wishes: &Wishes,
        reads: &Reads,
        place: Option<Place>,
        now: Duration,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        if !self.running {
            self.since = now;
        }
        self.measure(out);
        if self.is_done() && self.position > self.length + ROUNDING {
            // Nobody knew that the file ends before the place where the viewer went.
            self.position = self.length;
            self.run(false, out);
            self.rewind(self.length, out);
        }
        self.give(out);
        self.show_texts(wishes, out);
        self.judge(wishes);
        self.release(out);
        if let Some(to) = self.resumes(self.position) {
            self.skip(to, out);
        }
        self.pace(wishes, reads, place, now, out)
    }

    /// Whether the reader should go on.
    pub fn is_filling(&self) -> bool {
        self.filling
    }

    /// Whether what comes next is needed soon.
    pub fn is_hurried(&self) -> bool {
        !self.holds(START + START)
    }

    /// Give the outputs what is here.
    fn give(&mut self, out: &mut Outbox) {
        for lane in Lane::ALL {
            let track = self.chosen[index(lane)];
            let Some(strand) = self.strands.iter_mut().find(|s| Some(s.track) == track) else {
                continue;
            };
            let packets = strand.give();
            let media = strand.media;
            if !packets.is_empty() {
                out.push(Act::Append {
                    lane,
                    media,
                    packets,
                });
            }
            if strand.is_done() && !std::mem::replace(&mut strand.told, true) {
                out.push(Act::End(lane));
            }
        }
    }

    /// Learn how long the film is from what there is of it.
    fn measure(&mut self, out: &mut Outbox) {
        let last = self.playing().filter_map(Strand::last).max();
        let done = self.is_done();
        // The header can promise more than there is, and the clock never gets there.
        if let Some(last) = last.filter(|last| done || *last > self.length) {
            self.length = last;
        }
        let change = if done { ROUNDING } else { NEWS };
        if !self.length.is_near(self.told, change) {
            self.told = self.length;
            out.push(Act::Tell(self.timeline()));
        }
    }

    /// Learn how long a film is that does not say so, from how much of it was read.
    pub fn guess(&mut self, place: u64, size: Option<u64>) {
        let known = self.stated || self.guessed || self.is_done();
        if known || !self.begins || self.front < LEAD || place == 0 {
            return;
        }
        if let Some(size) = size {
            let length = self.front.as_seconds() * size as f64 / place as f64;
            self.length = self
                .length
                .max(Time::from_seconds(length).unwrap_or_default());
            self.guessed = true;
        }
    }

    /// Give the player the chosen subtitles, if there are new ones.
    fn show_texts(&mut self, wishes: &Wishes, out: &mut Outbox) {
        let delay = self
            .text
            .iter()
            .zip(wishes.delay)
            .filter_map(|(text, delay)| text.map(|_| delay))
            .max()
            .unwrap_or_default();
        let known = if self.is_done() {
            self.length
        } else {
            self.front
        };
        for scroll in &mut self.scrolls {
            scroll.release(self.position - delay - PAST);
        }
        for (slot, text) in self.text.iter().enumerate() {
            let at = self.position - wishes.delay[slot];
            let chosen = text.and_then(|text| self.scrolls.get_mut(text));
            if let Some(act) = chosen.and_then(|scroll| scroll.show(at, known, slot == 1)) {
                out.push(act);
            }
        }
    }

    fn tempo(media: Time, wishes: &Wishes) -> Time {
        Time::from_seconds(media.as_seconds() * wishes.rate.max(1.)).unwrap_or(media)
    }

    /// Whether there is as much as there may be. All tracks share one limit, unless that
    /// would leave an output with too little to play.
    fn is_full(&self) -> bool {
        let loads = self.strands.iter().map(|strand| strand.load(self.position));
        let (bytes, packets) = loads.fold((0, 0), |sum, load| (sum.0 + load.0, sum.1 + load.1));
        let enough = |time| {
            let has = |strand: &Strand| strand.is_done() || strand.edge() >= self.position + time;
            self.playing().all(has)
        };
        bytes >= self.room.ahead && enough(MARGIN)
            || packets >= PACKETS && enough(START)
            || bytes >= 2 * self.room.ahead
            || packets >= 4 * PACKETS
    }

    /// Decide whether the reader goes on.
    fn judge(&mut self, wishes: &Wishes) {
        let goal = self.position + Self::tempo(self.room.goal, wishes);
        let low = self.position + Self::tempo(self.room.low, wishes);
        let open = self.playing().filter(|strand| !strand.is_done());
        let edge = open.map(Strand::edge).min().unwrap_or(Time::MAX);
        // One damaged time can lie far ahead, and then the reader seems to be there. It must
        // not rest while nobody knows what there is to show.
        let is_unknown = |strand: &Strand| strand.at(self.position) == Here::Unknown;
        let goes_on = edge < goal && (self.filling || edge < low);
        self.filling = (goes_on || self.playing().any(is_unknown)) && !self.is_full();
    }

    /// Let go of what the viewer has long seen.
    fn release(&mut self, out: &mut Outbox) {
        if self.is_done() {
            return;
        }
        let old = History::default().release(self.position, self.released);
        let picture = self.playing().next();
        let large = picture.and_then(|strand| strand.before(self.position, self.room.behind));
        let large = large.filter(|until| *until > self.released + BATCH);
        if let Some(until) = old.max(large) {
            self.released = until;
            out.push(Act::Release(until));
            for strand in &mut self.strands {
                strand.release(until);
            }
        }
    }

    /// Where the film goes on if there is nothing at a moment. One output plays on while
    /// the other one has nothing.
    fn resumes(&self, at: Time) -> Option<Time> {
        let mut next = None;
        for strand in self.playing() {
            match strand.at(at) {
                Here::Media | Here::Unknown => return None,
                Here::Until(at) => next = Some(next.map_or(at, |next: Time| next.min(at))),
                Here::Over => (),
            }
        }
        next.filter(|next| *next > at + HOLE)
    }

    fn skip(&mut self, to: Time, out: &mut Outbox) {
        self.position = to;
        // The file can say that it ends before that.
        self.length = self.length.max(to);
        self.skipped = true;
        out.push(Act::Skip(to));
    }

    /// Whether every output has this much, or all that it can get.
    pub fn holds(&self, least: Time) -> bool {
        let holds = |strand: &Strand| strand.is_done() || strand.edge() - self.position >= least;
        self.playing().all(holds) || self.is_full()
    }

    /// Whether the clock can start with what is here, because the rest comes in time. Only
    /// the reader knows where that lies, so the average of the file has to do, or that of
    /// the beginning if it takes more.
    fn can_begin(&self, wishes: &Wishes, reads: &Reads, place: u64, now: Duration) -> bool {
        let open = self.playing().filter(|strand| !strand.is_done());
        let edge = open.clone().map(Strand::edge).min();
        let (Some(edge), Some(size)) = (edge, reads.size()) else {
            return false;
        };
        let ready = edge - self.position;
        let begun: u64 = open.map(|strand| strand.load(self.position).0).sum();
        // Without a length nobody knows the average, and then this is no number.
        let pace = size as f64 / self.length.as_seconds();
        let pace = pace + (begun as f64 / ready.as_seconds() - pace).max(0.);
        let reserve = wishes.cushion(false);
        let bytes = Self::tempo(reserve, wishes).as_seconds() * pace;
        let here = reads.reach(place) - place;
        let missing = (bytes - here as f64).max(0.);
        let next = reads.takes(missing, now).filter(|_| bytes.is_finite());
        ready >= wishes.least() && start::can_begin(ready, reserve, wishes.rate, next)
    }

    /// Decide whether the clock runs.
    fn pace(
        &mut self,
        wishes: &Wishes,
        reads: &Reads,
        place: Option<Place>,
        now: Duration,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        let mut ready = self.holds(wishes.cushion(self.running));
        if let Some(place) = place.filter(|_| !self.begun) {
            // Whoever had to stop gets no credit.
            ready |= self.can_begin(wishes, reads, place.at, now);
        }
        self.waits = !ready;
        // What is here plays to its end even if no more comes.
        if !ready {
            if let Some(error) = self.trouble.as_ref().or(reads.trouble()) {
                return Err(error.clone().into());
            }
            if self.patience().is_some_and(|at| at <= now) {
                return Err(Error::Timeout.into());
            }
        }
        // A film that lasts a moment is not over before it began.
        let begun = self.position > Time::ZERO || self.length <= Time::ZERO;
        let over = self.is_done() && begun && self.position + ROUNDING >= self.length;
        self.primed |= ready;
        self.run(wishes.wanted && ready && !over, out);
        let status = match (over, self.running, wishes.wanted, self.primed) {
            (true, ..) => Status::Ended,
            (_, true, ..) => Status::Playing,
            (_, _, true, _) => Status::Buffering,
            (_, _, _, true) => Status::Paused,
            _ => Status::Loading,
        };
        if self.status != status {
            self.status = status;
            out.status(status);
        }
        Ok(())
    }

    /// Hold the clock or let it run.
    pub fn run(&mut self, running: bool, out: &mut Outbox) {
        if self.running != running {
            self.running = running;
            self.begun |= running;
            out.push(if running { Act::Run } else { Act::Hold });
        }
    }
}
