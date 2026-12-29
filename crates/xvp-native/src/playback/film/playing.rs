//! A file that is open: what to load, what to give and when the clock runs.

use super::{
    Stop, Wishes,
    look::{Look, Seen},
    names,
    reads::{FIRST, MOST, Reads, State},
    reel::{Here, Reach, Reel, Want},
    texts::{self, Texts},
};
use crate::playback::{
    Format, Lane, News, Offer, Packet, Piece, Reason, Status,
    source::{Act, Held, Outbox},
};
use std::{sync::Arc, time::Duration};
use xvp_core::{
    captions::{broadcast::FileCaptions, pictures::Pictures},
    engine::{Error, Inside, Making, Subtitle},
    file::{File, Kind, Opening, Packing, Part, Step},
    history::History,
    memory::Memory,
    order::sort_by_key,
    start,
    time::Time,
};

/// With this much the clock can always start, and often with less. See [`start`].
pub const START: Time = start::RESERVE;
/// Hold the clock when less than this remains, unless the outputs need more.
pub const EMPTY: Time = Time::from_millis(50);
/// Look at the clock this much later than necessary, because a moment too early is another
/// round.
pub const SOON: Duration = Duration::from_millis(5);
/// Load this far ahead of the position, and more for who watches faster.
const AHEAD: Time = Time::from_millis(30_000);
/// Then rest until less than this remains. Few large reads cost less than many.
const LOW: Time = Time::from_millis(20_000);
/// Do not ask for less than this while something is on its way. Subtitles have to be here
/// this much before they are shown.
pub const MARGIN: Time = Time::from_millis(5_000);
/// What is not urgent waits until this much is ready.
const CALM: Time = Time::from_millis(10_000);
/// The most that an output gets ahead of the position, in bytes and in packets.
const BYTES: u64 = 96 * 1024 * 1024;
pub const PACKETS: usize = 16 * 1024;
/// The most to keep behind the position.
const BEHIND: u64 = 64 * 1024 * 1024;
/// Behind the position, media goes in batches of at least this length.
pub const BATCH: Time = Time::from_millis(1_000);
/// Outputs play on across less than this.
const HOLE: Time = Time::from_millis(100);
/// An output that has nothing to show can be this far from the end of its media.
pub const EARLY: Time = Time::from_millis(60);
/// A stretch that a shelf holds can end this far from what the reel gave.
pub const ROUNDING: Time = Time::from_millis(5);
/// Read on across bytes of others that are no more than this.
const JOIN: u64 = 512 * 1024;
/// A request for less than this is not worth its way.
const LEAST: u64 = 64 * 1024;
/// Load no more than this for a subtitle that began before the position.
const DETOUR: u64 = 2 * 1024 * 1024;
/// Bytes that are this much further on in an answer are worth waiting for.
pub const NEAR: u64 = 1024 * 1024;
/// A film of this size stays in memory, so that a replay needs no server.
pub const SMALL: u64 = 16 * 1024 * 1024;
/// Keep what lies around the packets if they have no more bytes than this.
const AROUND: u64 = 32 * 1024 * 1024;
/// Look for more packets this often before others have their turn.
const ROUNDS: usize = 8;
/// Nobody can point more exactly than this at a timeline: a part of its length.
const POINTS: f64 = 1_000.;
/// Tell the application of a new length if it differs by this much.
pub const NEWS: Time = Time::from_millis(500);

/// The tracks to choose from, as positions in the list of the file.
#[derive(Default)]
pub struct Lists {
    pub lanes: [Vec<usize>; 2],
    pub texts: Vec<usize>,
}

/// See the [module](self).
pub struct Playing {
    /// It tells more about the file, until that is all.
    opening: Option<Box<Opening>>,
    file: File,
    nearby: bool,
    reach: Reach,
    lists: Lists,
    formats: Vec<Option<Arc<Format>>>,
    reels: [Option<Reel>; 2],
    text: [Option<Texts>; 2],
    requested_text: Option<usize>,
    missed_commands: bool,
    scan: Option<Box<Reel>>,
    carried: FileCaptions,
    look: Option<Look>,
    /// Where the viewer points while a picture is on its way. That one comes first, because
    /// somebody who moves on and on would never see any.
    next_look: Option<Time>,
    /// The key picture that the viewer sees for the timeline.
    seen: Option<Seen>,
    cover: Option<Part>,
    /// Next attached font, or none unless the app asked for fonts.
    font: Option<usize>,
    /// Whether outputs get copies of what the file has, because that is scattered there.
    copies: bool,
    /// How long the film is, as far as anybody knows, and what the application heard.
    length: Time,
    told: Time,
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
    /// Whether to load until everything is full. Otherwise it rests.
    filling: bool,
    /// How much to load next.
    amount: u64,
    room: Room,
    /// Whether there is more to do at once.
    busy: bool,
}

const fn index(lane: Lane) -> usize {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}

impl Playing {
    /// Start a film at the place that the viewer wants.
    pub fn new(
        opening: Box<Opening>,
        file: File,
        lists: Lists,
        nearby: bool,
        reads: &mut Reads,
        wishes: &Wishes,
        out: &mut Outbox,
    ) -> Self {
        let about = file.about();
        let length = Time::from_seconds(about.duration).unwrap_or_default();
        let length = length.max(Time::ZERO);
        let size = reads.size().unwrap_or_default();
        let pace = size as f64 / length.as_seconds();
        let sensible = pace.is_finite() && pace >= 1.;
        let cover = about.cover;
        let picture = about.picture.clone();
        let count = about.tracks.len();
        let copies = file.format().starts_with("mpeg");
        reads.scattered = copies;
        let mut playing = Self {
            opening: Some(opening),
            nearby,
            reach: Reach {
                size,
                pace: if sensible { pace } else { FIRST as f64 },
                walks: file.walks(),
            },
            file,
            lists,
            formats: vec![None; count],
            reels: [None, None],
            text: [None, None],
            requested_text: None,
            missed_commands: false,
            scan: None,
            carried: FileCaptions::default(),
            look: None,
            next_look: None,
            seen: None,
            cover,
            font: wishes.preferences.embedded_fonts.then_some(0),
            copies,
            length,
            told: length,
            position: Time::ZERO,
            since: Duration::ZERO,
            released: Time::ZERO,
            skipped: false,
            running: false,
            primed: false,
            begun: false,
            status: Status::Loading,
            resynced: None,
            filling: true,
            amount: FIRST,
            room: Room::new(wishes.preferences.memory, nearby),
            busy: false,
        };
        out.push(Act::Tell(playing.timeline()));
        out.push(Act::Tell(News::Offer(playing.offer())));
        playing.introduce(out);
        if let Some(picture) = picture {
            out.push(Act::Tell(News::Cover(Piece::all(picture))));
        }
        playing.show_attachments(reads, out);
        playing.position = playing.clamp(wishes.start);
        for lane in Lane::ALL {
            let choice = playing.choice(lane, wishes);
            playing.open(lane, choice, playing.position, out);
        }
        for slot in 0..2 {
            playing.select_text(slot, wishes, out);
        }
        playing.seek(playing.position, &[], wishes, reads, out);
        playing
    }

    /// Take in what the file says about itself behind its media, as far as it is here.
    fn learn(&mut self, reads: &Reads, out: &mut Outbox) {
        while let Some(opening) = &mut self.opening {
            let Step::Read { offset, count } = opening.later() else {
                self.opening = None;
                return;
            };
            let Some(view) = reads.view(offset, count) else {
                return;
            };
            let Step::Done(Some(file)) = opening.provide(view.bytes().unwrap_or_default()) else {
                continue;
            };
            let offer = self.offer();
            let before = std::mem::replace(&mut self.file, file);
            let (before, about) = (before.about(), self.file.about());
            if (&before.tags.text, &before.chapters) != (&about.tags.text, &about.chapters) {
                self.introduce(out);
            }
            if before.cover != about.cover {
                self.cover = about.cover;
            }
            // Tags can say how many bits a track takes.
            if self.offer() != offer {
                out.push(Act::Tell(News::Offer(self.offer())));
            }
        }
    }

    /// What there is to choose from.
    fn offer(&self) -> Offer {
        let tracks = &self.file.about().tracks;
        let qualities = |list: &Vec<usize>| {
            let qualities = list.iter().map(|track| names::quality(&tracks[*track]));
            qualities.collect()
        };
        let texts = self.lists.texts.iter();
        let is_missing = |track: &usize| {
            let is_media = matches!(tracks[*track].kind, Kind::Video | Kind::Audio);
            is_media && !self.lists.lanes.iter().any(|lane| lane.contains(track))
        };
        Offer {
            pictures: qualities(&self.lists.lanes[0]),
            sounds: qualities(&self.lists.lanes[1]),
            two_subtitles: true,
            subtitles: texts
                .filter_map(|track| names::subtitle(&tracks[*track]))
                .chain(self.carried.services().iter().map(|&service| Subtitle {
                    label: service.instream_id(),
                    language: String::new(),
                    codec: service.codec(),
                    forced: false,
                    making: Making::default(),
                    captions: true,
                    inside: Some(Inside { group: 0, service }),
                }))
                .collect(),
            missing: qualities(&(0..tracks.len()).filter(is_missing).collect()),
        }
    }

    /// Tell what the file says about itself.
    fn introduce(&self, out: &mut Outbox) {
        let about = self.file.about();
        let mut chapters = about.chapters.clone();
        for chapter in &mut chapters {
            // The timeline begins at zero.
            chapter.start = (chapter.start - about.origin).max(0.);
            chapter.end = (chapter.end - about.origin).max(chapter.start);
        }
        let tags = about.tags.text.clone();
        if !tags.is_empty() || !chapters.is_empty() {
            out.push(Act::Tell(News::About { tags, chapters }));
        }
    }

    fn clamp(&self, to: Time) -> Time {
        to.min(self.length).max(Time::ZERO)
    }

    fn format(&mut self, track: usize, out: &mut Outbox) -> Option<Arc<Format>> {
        let known = self.formats.get_mut(track)?;
        if known.is_none() {
            let mut track = self.file.about().tracks.get(track)?.clone();
            if track.packing.needs_unpacking() {
                // The reel does that.
                track.packing = Packing::Plain;
            }
            *known = Some(out.format(track));
        }
        known.clone()
    }

    /// How many seconds before a moment to look for its subtitles. The way from there
    /// must not take so long that those are late that begin now.
    fn lead(&self) -> f64 {
        if self.nearby {
            f64::MAX
        } else {
            DETOUR as f64 / self.reach.pace
        }
    }

    fn reel(&mut self, track: usize, from: Time, out: &mut Outbox) -> Option<Reel> {
        let format = self.format(track, out)?;
        let pauses = self.file.has_pauses() && !self.lists.lanes[1].is_empty();
        let (lead, length) = (self.lead(), self.length);
        Reel::new(&self.file, track, format, lead, pauses, from, length)
    }

    /// What an output gets if the viewer has no other wish.
    fn choice(&self, lane: Lane, wishes: &Wishes) -> usize {
        let list = &self.lists.lanes[index(lane)];
        let chosen = wishes.choices[index(lane)].filter(|choice| *choice < list.len());
        chosen.unwrap_or_else(|| {
            let tracks = &self.file.about().tracks;
            wishes.prefers(list.iter().map(|track| &tracks[*track]))
        })
    }

    /// Start the track of an output.
    fn open(&mut self, lane: Lane, choice: usize, from: Time, out: &mut Outbox) {
        let track = self.lists.lanes[index(lane)].get(choice).copied();
        let reel = track.and_then(|track| self.reel(track, from, out));
        self.reels[index(lane)] = reel.map(|mut reel| {
            reel.media = out.number();
            reel
        });
        if track.is_some() {
            out.push(Act::Tell(News::Chosen { lane, choice }));
        }
    }

    /// Take no more memory than this. What is here already can stay.
    pub fn limit(&mut self, memory: Option<Memory>) {
        self.room = Room::new(memory, self.nearby);
    }

    // What the viewer does.

    /// Play on from the beginning if the film is over.
    pub fn play(&mut self, wishes: &Wishes, reads: &mut Reads, out: &mut Outbox) {
        if self.status == Status::Ended {
            self.seek(Time::ZERO, &[], wishes, reads, out);
        }
    }

    /// Where the clock is. At the end it can stand still a moment before that, and stays
    /// until the viewer goes somewhere else.
    pub fn at(&mut self, position: Time, now: Duration) {
        if self.status != Status::Ended {
            (self.position, self.since) = (position.min(self.length), now);
        }
        self.skipped = false;
    }

    /// Go somewhere else. The shelves can have something of that.
    pub fn seek(
        &mut self,
        to: Time,
        held: &[Held],
        wishes: &Wishes,
        reads: &mut Reads,
        out: &mut Outbox,
    ) {
        self.position = self.clamp(to);
        let to = self.position;
        (self.primed, self.skipped, self.filling) = (false, false, true);
        (self.resynced, self.amount) = (None, FIRST);
        self.run(false, out);
        self.begun = false;
        let mut until = to;
        let mut lacking = Vec::new();
        let mut restart_picture = false;
        let selected = self.reads_captions(wishes);
        let cold = selected && !self.carried.covers(to.as_seconds());
        // A paint command stays in force until replaced or erased. Scan the
        // missing interval, even if it spans many groups of pictures.
        let resume =
            Time::from_seconds(self.carried.resume_at(to.as_seconds())).unwrap_or_default();
        for lane in Lane::ALL {
            let Some(reel) = &mut self.reels[index(lane)] else {
                continue;
            };
            let held = held.iter().filter(|held| held.lane == lane);
            let captions = (lane == Lane::Picture && cold).then_some(resume);
            let covered = if captions.is_some() {
                to
            } else {
                covered(reel, to, held)
            };
            if covered == to {
                lacking.push(lane);
            }
            until = until.max(covered);
            // The end of a film lies before the place where someone looked for more.
            let last = reel.last().filter(|_| reel.is_done());
            let edge = last.unwrap_or(reel.edge());
            if covered == to || edge > covered + ROUNDING {
                restart_picture |= lane == Lane::Picture;
                reel.restart(&self.file, covered, self.length, captions);
                if lane == Lane::Picture {
                    self.scan = None;
                    self.missed_commands = !selected
                        && to > Time::ZERO
                        && (self.missed_commands || !self.carried.covers(to.as_seconds()));
                    self.carried.revisit(captions.unwrap_or(to).as_seconds());
                }
                reel.media = out.number();
            } else {
                // What it gave from after its edge belongs to what comes next.
                until = until.max(reel.end());
                reel.show(to);
            }
            reel.told = false;
        }
        if restart_picture {
            for slot in 0..2 {
                self.show_carried(slot, wishes, out);
            }
        }
        let from = History::default().since(to).max(Time::ZERO);
        let keep = (until > to).then_some((from, until));
        self.released = keep.map_or(to, |keep| keep.0);
        out.push(Act::Flush { to, keep });
        // An output must not begin with what is only near the place.
        for lane in lacking.into_iter().filter(|_| keep.is_some()) {
            out.push(Act::Replace { lane, from: to });
        }
        for (text, delay) in self.text.iter_mut().zip(wishes.delay) {
            if let Some(text) = text {
                text.seek(&self.file, to - delay, self.length);
            }
        }
        self.look_ahead(reads, wishes);
        self.cancel(reads, out);
    }

    fn subtitle_reels(&self) -> impl Iterator<Item = &Reel> + Clone {
        let reels = self.text.iter().flatten().map(|text| &text.reel);
        reels.chain(self.scan.as_deref())
    }

    /// Give up what is on its way and of no use any more.
    fn cancel(&self, reads: &mut Reads, out: &mut Outbox) {
        let reels = self.reels.iter().flatten();
        let reels = reels.chain(self.subtitle_reels());
        // What follows on the first missing byte without a gap is good to have. Everything
        // else would only take a share of the network.
        let place = |reel: &Reel| {
            let at = reel.place(reads)?;
            Some((at, reads.frontier(at)))
        };
        let places: Vec<_> = reels.filter_map(place).collect();
        let look = self.look.as_ref().and_then(|look| place(&look.reel));
        reads.retain(out, |reason, from, end| {
            // What comes a little later is here sooner than with another request.
            let near = |(at, known): &(u64, u64)| *at < end && from < *known && *at < from + NEAR;
            if reason == Reason::Preview {
                look.as_ref().is_some_and(near)
            } else {
                places.iter().any(near)
            }
        });
    }

    /// Without an index, a reel looks here and there until it finds its moment. For sound,
    /// what follows on a place where that is not would only keep the network busy. Whoever
    /// looks for a picture goes back for a better start, and then needs all that follows.
    fn follow(&mut self, reads: &mut Reads, out: &mut Outbox) {
        let [None, Some(sound)] = &mut self.reels else {
            return;
        };
        if std::mem::take(&mut sound.jumped) {
            self.amount = FIRST;
            self.cancel(reads, out);
        }
    }

    /// The viewer wants another track, or leaves it to the film again.
    pub fn select(&mut self, lane: Lane, wishes: &Wishes, reads: &mut Reads, out: &mut Outbox) {
        let choice = self.choice(lane, wishes);
        let track = self.lists.lanes[index(lane)].get(choice);
        let now = self.reels[index(lane)].as_ref().map(|reel| reel.track);
        if track.copied() == now {
            return;
        }
        let from = self.position;
        self.run(false, out);
        out.push(Act::Replace { lane, from });
        self.open(lane, choice, from, out);
        (self.filling, self.resynced) = (true, None);
        self.look_ahead(reads, wishes);
        self.cancel(reads, out);
    }

    fn reads_captions(&self, wishes: &Wishes) -> bool {
        wishes.subtitle.iter().flatten().any(|&i| {
            i.checked_sub(self.lists.texts.len())
                .is_some_and(|n| n < self.carried.services().len())
        })
    }

    /// The viewer wants these subtitles, or none.
    pub fn select_text(&mut self, slot: usize, wishes: &Wishes, out: &mut Outbox) {
        let choice = wishes.subtitle[slot];
        // If captions were off during the jump, wait for a selection before
        // reading the missing commands. Both services share this scan.
        if !self.reads_captions(wishes) {
            if self.scan.take().is_some() {
                self.missed_commands = true;
                self.carried.seek();
            }
        } else if self.missed_commands
            && let Some(video) = &self.reels[0]
        {
            self.scan = self.reel(video.track, Time::ZERO, out).map(Box::new);
            self.missed_commands = false;
            self.carried.seek();
        }
        self.show_carried(slot, wishes, out);
        let choice = choice.filter(|choice| *choice < self.lists.texts.len());
        let from = (self.position - wishes.delay[slot]).max(Time::ZERO);
        if self.text[slot].as_ref().map(|text| text.choice) == choice {
            // Those that come later than before can be some that are over.
            if let Some(text) = &mut self.text[slot] {
                text.seek(&self.file, from, self.length);
            }
            return;
        }
        let from = texts::beginning(from);
        self.text[slot] = choice.and_then(|choice| {
            let track = self.lists.texts[choice];
            let reel = self.reel(track, from, out)?;
            let tracks = &self.file.about().tracks;
            let film = self.lists.lanes[0].first().and_then(|at| tracks.get(*at));
            let pictures = Pictures::new(tracks.get(track)?, film);
            Some(Texts::new(choice, reel, from, pictures))
        });
    }

    /// The viewer points at a moment, or no longer does.
    pub fn preview(&mut self, at: Option<Time>, reads: &mut Reads, out: &mut Outbox) {
        let is_waiting = self.look.as_ref().is_some_and(Look::is_waiting);
        if at.is_some() && is_waiting && reads.count(Reason::Preview) > 0 {
            self.next_look = at;
            return;
        }
        (self.look, self.next_look) = (None, None);
        if at.is_none() {
            self.seen = None;
        }
        if let Some(at) = at {
            let tolerance = self.length.as_seconds() / POINTS;
            let tolerance = Time::from_seconds(tolerance).unwrap_or_default();
            let seen = self.seen;
            self.look_at(at, reads, out, |reel, at| {
                Look::new(reel, at, tolerance, seen)
            });
        }
        self.drop_looks(reads, out);
    }

    /// Somebody wants exactly the picture at a moment.
    pub fn thumbnail(&mut self, at: Time, reads: &mut Reads, out: &mut Outbox) {
        self.next_look = None;
        self.look_at(at, reads, out, Look::exact);
        self.drop_looks(reads, out);
    }

    fn look_at(
        &mut self,
        at: Time,
        reads: &mut Reads,
        out: &mut Outbox,
        look: impl FnOnce(Reel, Time) -> Look,
    ) {
        let at = self.clamp(at);
        let track = self.reels[0].as_ref().map(|reel| reel.track);
        let reel = track.and_then(|track| self.reel(track, at, out));
        self.look = reel.map(|reel| look(reel, at));
        if let Some(look) = &mut self.look {
            look.find(&self.file, reads);
        } else {
            out.push(Act::Tell(News::Preview(None)));
        }
    }

    /// Nobody waits any more for what only an earlier look needs.
    fn drop_looks(&self, reads: &mut Reads, out: &mut Outbox) {
        let place = self.look.as_ref().and_then(|look| look.reel.place(reads));
        reads.retain(out, |reason, from, end| {
            let useful = place.is_some_and(|place| from <= place && place < end);
            reason != Reason::Preview || useful
        });
    }

    /// When the look at a moment goes on by itself.
    pub fn look_due(&self, now: Duration) -> Option<Duration> {
        self.look.as_ref()?.due(now)
    }

    /// The outputs have nothing to show at the position. `next` is where they could go on.
    pub fn starved(
        &mut self,
        next: Option<Time>,
        wishes: &Wishes,
        reads: &mut Reads,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        if self.skipped {
            return Ok(());
        }
        if let Some(to) = self.resumes(self.position + EARLY) {
            self.skip(to, out);
            return Ok(());
        }
        let mut reels = self.reels.iter().flatten();
        let done = reels.clone().all(Reel::is_done);
        let past = |to: &Time| {
            let mut reels = reels.clone();
            *to > self.position && reels.all(|reel| reel.is_done() || reel.edge() >= *to)
        };
        if let Some(to) = next.filter(past) {
            self.skip(to, out);
            return Ok(());
        }
        let media = |reel: &Reel| reel.at(self.position + EARLY) == Here::Media;
        if reels.any(media) {
            // An output that is short of memory drops what it had. Give it again.
            if self.resynced.is_none_or(|at| at != self.position) {
                self.seek(self.position, &[], wishes, reads, out);
                self.resynced = Some(self.position);
                return Ok(());
            }
            if self.fullness().iter().any(|load| load.full) {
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

    /// Whether there is more to do at once.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Up to where all samples have arrived, including pictures shown before one already here.
    pub fn edge(&self) -> Option<Time> {
        let reels = self.reels.iter().flatten();
        reels.filter(|reel| !reel.is_done()).map(Reel::edge).min()
    }

    /// When the clock comes to a hole of the film, or has to wait if nothing comes before
    /// that. The shelves know neither: a picture stays, and one that is still to come looks
    /// like a small gap.
    pub fn halts(&self, wishes: &Wishes) -> Option<Duration> {
        if !self.running || self.skipped {
            return None;
        }
        let reels = self.reels.iter().flatten();
        let pause = reels.clone().map(|reel| reel.lasts(self.position)).max();
        let pause = pause.filter(|pause| self.resumes(*pause).is_some());
        let edge = self.edge().map(|edge| edge - wishes.cushion(true));
        let at = pause.into_iter().chain(edge).min()?;
        let left = (at - self.position).as_seconds() / wishes.rate;
        Some(self.since + Duration::try_from_secs_f64(left).ok()? + SOON)
    }

    /// The positions in the file behind which something can go on.
    pub fn waiting(&self) -> Vec<u64> {
        // Without a hurry, larger pieces are better.
        let hurry = !self.holds(CALM);
        let reels = self.reels.iter().flatten().filter(|_| hurry);
        let look = self.look.iter().map(|look| &look.reel);
        let reels = reels.chain(self.subtitle_reels()).chain(look);
        reels.filter_map(Reel::waiting).collect()
    }

    /// Go on with what is here.
    pub fn advance(
        &mut self,
        wishes: &Wishes,
        reads: &mut Reads,
        now: Duration,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        if !self.running {
            self.since = now;
        }
        if let Some(size) = reads.size().filter(|size| *size < self.reach.size) {
            self.reach.size = size;
            let reels = self.reels.iter_mut().flatten();
            let text = self.text.iter_mut().flatten().map(|text| &mut text.reel);
            let look = self.look.iter_mut().map(|look| &mut look.reel);
            let all = reels
                .chain(text)
                .chain(self.scan.as_deref_mut())
                .chain(look);
            all.for_each(|reel| reel.cut(size));
        }
        self.learn(reads, out);
        self.give(wishes, reads, out);
        self.follow(reads, out);
        self.measure(out);
        self.read_text(wishes, reads, out);
        self.load(wishes, reads, now, out);
        self.release(out);
        if let Some(to) = self.resumes(self.position) {
            self.skip(to, out);
        }
        self.pace(wishes, reads, now, out)?;
        self.load_others(wishes, reads, now, out);
        self.let_go(reads);
        Ok(())
    }

    fn tempo(media: Time, wishes: &Wishes) -> Time {
        Time::from_seconds(media.as_seconds() * wishes.rate.max(1.)).unwrap_or(media)
    }

    /// Up to where to load.
    fn goal(&self, wishes: &Wishes) -> Time {
        self.position + Self::tempo(self.room.goal, wishes)
    }

    fn look_ahead(&mut self, reads: &Reads, wishes: &Wishes) {
        let goal = self.goal(wishes);
        for reel in self.reels.iter_mut().flatten() {
            reel.look(&self.file, reads, goal);
        }
    }

    /// How much each output has.
    fn fullness(&self) -> [Load; 2] {
        let load = |reel: &Option<Reel>| {
            let load = reel.as_ref().map(|reel| reel.load(self.position));
            let (bytes, packets) = load.unwrap_or_default();
            Load {
                bytes,
                packets,
                full: false,
            }
        };
        let mut loads = [load(&self.reels[0]), load(&self.reels[1])];
        self.judge(&mut loads);
        loads
    }

    /// Find out which outputs have all that they may have. They share the memory, unless
    /// that would leave one of them with too little to play.
    fn judge(&self, loads: &mut [Load; 2]) {
        let all = loads[0].bytes + loads[1].bytes;
        for (load, reel) in loads.iter_mut().zip(&self.reels) {
            let has = |time| {
                let mut reel = reel.iter();
                reel.all(|reel| reel.edge() >= self.position + time)
            };
            let full = load.bytes >= BYTES || load.packets >= PACKETS;
            let scarce = all >= BYTES && has(START) || all >= self.room.ahead && has(MARGIN);
            load.full = full || scarce;
        }
    }

    /// Have each packet in one piece, unless its parts are scattered anyway.
    fn settle(&self, reads: &mut Reads) {
        if self.copies {
            return;
        }
        let reels = self.reels.iter().flatten();
        reads.settle(|start, end| {
            let across = reels.clone().filter_map(|reel| reel.across(end)).min();
            let Some(at) = across else {
                // Bytes can be here before those in front of them. An index knows both.
                let passed = |reel: &Reel| !self.reach.walks || reel.has_passed(end);
                return reels.clone().all(passed).then_some(end);
            };
            // What leads to the first packet stays with it.
            let first = at >= start && !reels.clone().any(|reel| reel.uses(start, at));
            Some(if first { start } else { at })
        });
    }

    /// Give the outputs what is here, the one first that is further behind.
    fn give(&mut self, wishes: &Wishes, reads: &mut Reads, out: &mut Outbox) {
        let goal = self.goal(wishes);
        let mut loads = self.fullness();
        let mut packets: [Vec<Packet>; 2] = Default::default();
        let mut caption_only = 0;
        self.busy = false;
        for round in 0..=ROUNDS {
            reads.look(&self.waiting());
            self.look_ahead(reads, wishes);
            self.settle(reads);
            let mut stuck = [false; 2];
            let mut any = false;
            loop {
                let lanes = self.reels.iter().enumerate();
                let lanes = lanes.filter_map(|(at, reel)| Some((at, reel.as_ref()?.edge())));
                let open =
                    lanes.filter(|(at, edge)| !stuck[*at] && !loads[*at].full && *edge < goal);
                let Some((at, _)) = open.min_by_key(|(_, edge)| *edge) else {
                    break;
                };
                if let Some(reel) = self.reels[at].as_mut()
                    && let Some(packet) = reel.take(reads, out)
                {
                    if reel.caption_only_until.is_some() {
                        caption_only += 1;
                    }
                    loads[at].bytes += packet.data.size as u64;
                    loads[at].packets += 1;
                    packets[at].push(packet);
                    self.judge(&mut loads);
                    any = true;
                } else {
                    stuck[at] = true;
                }
            }
            let mut reels = self.reels.iter().flatten();
            let busy = reels.any(|reel| reel.busy);
            if !any && !busy {
                break;
            }
            self.busy = round == ROUNDS;
        }
        if self.scan.is_none() {
            self.captions(&packets[0], wishes, out);
        }
        packets[0].drain(..caption_only);
        for (lane, packets) in Lane::ALL.into_iter().zip(packets) {
            let Some(reel) = &mut self.reels[index(lane)] else {
                continue;
            };
            let media = reel.media;
            if !packets.is_empty() {
                out.push(Act::Append {
                    lane,
                    media,
                    packets,
                });
            }
            if reel.is_done() && !std::mem::replace(&mut reel.told, true) {
                out.push(Act::End(lane));
            }
        }
    }

    // A new menu entry needs an actual line of text, not just the presence of SEI.
    pub(super) fn captions(&mut self, pictures: &[Packet], wishes: &Wishes, out: &mut Outbox) {
        let known = self.carried.services().len();
        let mut reset = false;
        for packet in pictures {
            if packet.fresh {
                self.carried.seek();
                reset = true;
            }
            let track = &packet.format.track;
            if matches!(track.codec, "h264" | "hevc" | "mpeg2video")
                && let Some(data) = packet.data.bytes()
            {
                self.carried.push(
                    track.codec,
                    &track.config,
                    data,
                    packet.present.as_seconds(),
                );
            }
        }
        let done = self.scan.is_none() && self.reels[0].as_ref().is_some_and(Reel::is_done);
        let until = if done {
            f64::INFINITY
        } else if let Some(last) = pictures.last() {
            last.decode.as_seconds()
        } else {
            return;
        };
        if self.carried.advance(until) || reset {
            if self.carried.services().len() != known {
                out.push(Act::Tell(News::Offer(self.offer())));
            }
            for slot in 0..2 {
                self.show_carried(slot, wishes, out);
            }
        }
    }

    fn show_carried(&self, slot: usize, wishes: &Wishes, out: &mut Outbox) {
        if self.scan.is_some() {
            return;
        }
        let Some(index) = wishes.subtitle[slot].and_then(|i| i.checked_sub(self.lists.texts.len()))
        else {
            return;
        };
        let Some(&service) = self.carried.services().get(index) else {
            return;
        };
        out.push(Act::Cues {
            second: slot == 1,
            from: Time::ZERO,
            until: Time::MAX,
            cues: Some(self.carried.cues(service)),
        });
    }

    /// Learn how long the film is from what there is of it.
    fn measure(&mut self, out: &mut Outbox) {
        let reels = self.reels.iter().flatten();
        let last = reels.clone().filter_map(Reel::last).max();
        let done = reels.clone().all(Reel::is_done);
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

    /// Where a viewer can go.
    fn timeline(&self) -> News {
        News::Timeline {
            start: Time::ZERO,
            end: self.length,
            live: false,
            distance: Time::ZERO,
        }
    }

    /// Ask for the next bytes of the pictures and the sound.
    fn load(&mut self, wishes: &Wishes, reads: &mut Reads, now: Duration, out: &mut Outbox) {
        let goal = self.goal(wishes);
        let low = self.position + Self::tempo(self.room.low, wishes);
        let soon = self.position + Self::tempo(START, wishes);
        let margin = Self::tempo(MARGIN, wishes);
        let loads = self.fullness();
        let reels = self.reels.iter().zip(&loads);
        let reels = reels.filter(|(_, load)| !load.full);
        let reels = reels.filter_map(|(reel, _)| reel.as_ref());
        self.filling |= reels
            .clone()
            .any(|reel| !reel.is_done() && reel.edge() < low);
        // One request after the other gets as much as two that share the network.
        let calm = reels.clone().all(|reel| reel.edge() >= soon);
        for _ in reads.count(Reason::Media)..2 {
            if !self.filling || calm && !reads.is_nearly_done() {
                break;
            }
            let wants = reels.clone().filter_map(|reel| {
                let want = reel.wants(reads, goal, self.reach)?;
                Some((want.coming, reel.edge(), want))
            });
            let first = wants
                .clone()
                .min_by_key(|(coming, edge, _)| (*coming, *edge));
            let Some((_, _, mut want)) = first else {
                self.filling = false;
                break;
            };
            // What another one needs right before that comes with it.
            for (_, _, other) in wants {
                if other.at < want.at && want.at - other.at < self.amount {
                    want = other;
                }
            }
            if reads.count(Reason::Media) > 0 && want.present > goal - margin {
                self.filling = false;
                break;
            }
            // The clock can start with what comes, so nothing may slow that down.
            if !calm && want.coming && (want.present >= soon || !reads.is_ending(now)) {
                break;
            }
            let end = self.extent(reads, want, goal, soon);
            // A little that lies between two reads belongs to another track, and the viewer
            // can choose that.
            let before = reads.before(want.at);
            let before = before.filter(|before| want.at - before <= LEAST);
            let from = before.unwrap_or(want.at);
            reads.read(from, end, Reason::Media, now, out);
            if want.end.is_none() {
                // With little memory, a large read would be more than what it is for.
                let most = MOST.min(self.room.ahead / 4).max(FIRST);
                self.amount = (self.amount * 2).min(most);
            }
        }
    }

    /// Where a read ends that begins with what a reel wants. It gets the samples of all
    /// tracks that lie together, up to the goal.
    fn extent(&self, reads: &Reads, want: Want, goal: Time, soon: Time) -> u64 {
        if let Some(end) = want.end {
            return end;
        }
        let from = want.at;
        if self.reach.walks {
            let start = START.as_seconds() * self.reach.pace * 1.25;
            let amount = self.amount.max(start as u64).min(MOST);
            let rest = (goal - want.present).as_seconds() * self.reach.pace;
            let end = from + amount.min((rest as u64).max(LEAST));
            // The last bit comes with the rest.
            let last = self.reach.size.saturating_sub(end) < LEAST;
            return if last { self.reach.size } else { end };
        }
        let reels = self.reels.iter().flatten();
        let reels = reels.chain(self.subtitle_reels());
        let missing = reels
            .clone()
            .flat_map(|reel| reel.missing(reads, from, goal));
        let mut missing: Vec<_> = missing.collect();
        sort_by_key(&mut missing, |(start, _, _)| *start);
        let mut end = from;
        for (start, stop, present) in missing {
            let most = if present < soon { MOST } else { self.amount };
            if start > end + JOIN || end > from && stop.max(end) - from > most {
                break;
            }
            end = end.max(stop);
        }
        if end == from {
            // An index comes first.
            let needs = reels.filter_map(Reel::need);
            let need = needs.filter(|need| need.0 <= from && from < need.1);
            end = need.map(|need| need.1).max().unwrap_or(from + LEAST);
        }
        end
    }

    /// Let go of what the viewer has long seen.
    fn release(&mut self, out: &mut Outbox) {
        let mut reels = self.reels.iter().flatten();
        if reels.clone().all(Reel::is_done) {
            return;
        }
        // A shelf in memory lets go of a little as easily as of much.
        let old = History::default().since(self.position);
        let large = reels
            .next()
            .and_then(|reel| reel.before(self.position, self.room.behind))
            .map(|until| until.min(self.position - BATCH));
        let until = large.map_or(old, |large| large.max(old));
        if until > self.released + BATCH {
            self.released = until;
            out.push(Act::Release(until));
            for reel in self.reels.iter_mut().flatten() {
                reel.release(until);
            }
        }
    }

    /// Where the film goes on if there is nothing at a moment. One output plays on while
    /// the other one has nothing.
    fn resumes(&self, at: Time) -> Option<Time> {
        let mut next = None;
        for reel in self.reels.iter().flatten() {
            match reel.at(at) {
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
        let holds = |reel: &Option<Reel>| {
            let holds = |reel: &Reel| reel.is_done() || reel.edge() - self.position >= least;
            reel.as_ref().is_none_or(holds)
        };
        if self.reels.iter().all(holds) {
            return true;
        }
        let loads = self.fullness();
        let mut reels = self.reels.iter().zip(&loads);
        reels.all(|(reel, load)| load.full || holds(reel))
    }

    /// Whether the clock can start with what is here, because the rest comes in time.
    fn can_begin(&self, wishes: &Wishes, reads: &Reads, now: Duration) -> bool {
        let loads = self.fullness();
        let reels = self.reels.iter().zip(&loads);
        let reels = reels.filter(|(_, load)| !load.full);
        let reels = reels.filter_map(|(reel, _)| reel.as_ref().filter(|reel| !reel.is_done()));
        let Some(edge) = reels.clone().map(Reel::edge).min() else {
            return true;
        };
        let ready = edge - self.position;
        let reserve = wishes.cushion(false);
        let next = Self::tempo(reserve, wishes);
        let bytes = if self.reach.walks {
            // Such a film can begin with a scene that takes much more than the others, and
            // some do not say how long they are.
            let here: u64 = loads.iter().map(|load| load.bytes).sum();
            let pace = here as f64 / ready.as_seconds();
            next.as_seconds() * pace.max(self.reach.pace)
        } else {
            let samples = reels.flat_map(Reel::coming);
            let samples = samples.filter(|(_, _, at)| *at < edge + next);
            let missing = samples.map(|(start, end, _)| (reads.reach(start), end));
            let mut missing: Vec<_> = missing.filter(|(start, end)| start < end).collect();
            sort_by_key(&mut missing, |(start, _)| *start);
            // What lies between them comes as well.
            let mut last = None;
            let sizes = missing.into_iter().map(|(start, end)| {
                let from = last.filter(|last| start <= *last + JOIN).unwrap_or(start);
                last = Some(end.max(from));
                end.saturating_sub(from)
            });
            sizes.sum::<u64>() as f64
        };
        let next = reads.takes(bytes, now);
        ready >= wishes.least() && start::can_begin(ready, reserve, wishes.rate, next)
    }

    /// Decide whether the clock runs.
    fn pace(
        &mut self,
        wishes: &Wishes,
        reads: &Reads,
        now: Duration,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        // Whoever had to stop gets no credit.
        let ready = self.holds(wishes.cushion(self.running))
            || !self.begun && self.can_begin(wishes, reads, now);
        // What is here plays to its end even if no more comes.
        if let Some(error) = reads.trouble().filter(|_| !ready) {
            return Err(error.clone().into());
        }
        let done = self.reels.iter().flatten().all(Reel::is_done);
        // A film that lasts a moment is not over before it began.
        let begun = self.position > Time::ZERO || self.length <= Time::ZERO;
        let over = done && begun && self.position + ROUNDING >= self.length;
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

    /// Up to where to ask for subtitles. Those that lie
    /// between the pictures come with them, so there is no hurry.
    fn text_limit(&self, wishes: &Wishes, delay: Time) -> Time {
        let goal = self.goal(wishes) - delay;
        let reels = self.reels.iter().flatten();
        let edge = reels.filter(|reel| !reel.is_done()).map(Reel::edge).min();
        let soon = self.position - delay + MARGIN;
        edge.map_or(goal, |edge| goal.min(soon.max(edge - MARGIN)))
    }

    fn read_text(&mut self, wishes: &Wishes, reads: &mut Reads, out: &mut Outbox) {
        let goal = self.goal(wishes);
        if let (Some(scan), Some(video)) = (&mut self.scan, &self.reels[0]) {
            let last = video.last_offset();
            let mut packets = Vec::new();
            scan.look(&self.file, reads, Time::MAX);
            while let Some(packet) = scan.take(reads, out) {
                packets.push(packet);
                if scan.last_offset() == last {
                    break;
                }
            }
            let caught = scan.is_done() || last.is_some() && scan.last_offset() == last;
            self.busy |= !caught && (scan.busy || !packets.is_empty());
            scan.release(Time::MAX);
            if caught {
                self.scan = None;
            }
            self.captions(&packets, wishes, out);
            if caught {
                for slot in 0..2 {
                    self.show_carried(slot, wishes, out);
                }
            }
        }
        for (slot, text) in self.text.iter_mut().enumerate() {
            let Some(text) = text else { continue };
            let delay = wishes.delay[slot];
            let at = self.position - delay;
            let cues = text.read(&self.file, reads, goal - delay, at, slot == 1, out);
            self.busy |= text.reel.busy;
            cues.into_iter().for_each(|cues| out.push(cues));
        }
    }

    /// Ask for what the film plays without: subtitles, a picture for the timeline, the cover
    /// and what else the file says about itself.
    fn load_others(&mut self, wishes: &Wishes, reads: &mut Reads, now: Duration, out: &mut Outbox) {
        let dropped = reads.has_dropped(Reason::Text);
        if dropped && self.requested_text.is_none() && self.scan.take().is_some() {
            self.missed_commands = true;
            self.carried.seek();
        }
        if dropped
            && let Some(slot) = self.requested_text
            && let Some(text) = self.text[slot].take()
        {
            let goal = self.goal(wishes) - wishes.delay[slot];
            let from = text.reel.end();
            out.push(Act::Cues {
                second: slot == 1,
                from,
                until: goal.max(from),
                cues: None,
            });
        }
        if reads.has_dropped(Reason::Preview) {
            (self.cover, self.opening, self.font) = (None, None, None);
            if self.look.take().is_some() {
                self.seen = None;
                out.push(Act::Tell(News::Preview(None)));
            }
            if let Some(at) = self.next_look.take() {
                self.preview(Some(at), reads, out);
            }
        }
        let ready = self.holds(START);
        let tracks = self
            .text
            .iter()
            .enumerate()
            .filter_map(|(slot, text)| Some((Some(slot), &text.as_ref()?.reel)));
        let scan = self.scan.as_deref().map(|reel| (None, reel));
        for (slot, reel) in tracks.chain(scan) {
            if !ready || reads.count(Reason::Text) != 0 {
                break;
            }
            let limit = slot.map_or(Time::MAX, |slot| {
                self.text_limit(wishes, wishes.delay[slot])
            });
            let Some(want) = reel.wants(reads, limit, self.reach) else {
                continue;
            };
            let end = if self.reach.walks {
                want.at + DETOUR
            } else {
                let missing = reel.missing(reads, want.at, limit);
                missing.fold(want.at, |end, (start, stop, _)| {
                    let near = start <= end + LEAST && stop - want.at <= MOST;
                    if near { end.max(stop) } else { end }
                })
            };
            self.requested_text = slot;
            reads.read(want.at, end, Reason::Text, now, out);
        }
        while let Some(look) = &mut self.look
            && let Some(answer) = look.advance(&self.file, reads, self.nearby, now, out)
        {
            if answer.last {
                self.look = None;
            }
            if answer.exact || answer.preview.is_some() {
                self.seen = answer.seen;
                out.push(Act::Tell(News::Preview(answer.preview)));
            }
            if let Some(at) = self.next_look.take() {
                self.look = None;
                self.preview(Some(at), reads, out);
            }
        }
        // This is little, and the next seek needs the index.
        if ready
            && self.look.is_none()
            && reads.count(Reason::Preview) == 0
            && let Some((offset, end)) = self.lesson()
            && let State::Missing(at) = reads.state(offset, end)
        {
            // Such parts lie next to each other.
            reads.read(at, end.max(offset + FIRST), Reason::Preview, now, out);
        }
        // None of the rest may take anything away from playback.
        let calm = ready && (self.nearby || !self.filling || self.holds(CALM));
        if !calm || reads.count(Reason::Preview) > 0 {
            return;
        }
        if let Some(look) = &mut self.look {
            look.read(reads, self.reach, self.nearby, now, out);
        } else if let Some(part) = self.attachment() {
            let end = part.offset + part.size as u64;
            if let State::Missing(at) = reads.state(part.offset, end) {
                reads.read(at, end, Reason::Preview, now, out);
            } else {
                self.show_attachments(reads, out);
            }
        }
    }

    /// The next part of what the file says about itself behind its media.
    fn lesson(&self) -> Option<(u64, u64)> {
        match self.opening.as_ref()?.later() {
            Step::Read { offset, count } => Some((offset, offset + count as u64)),
            Step::Done(_) => None,
        }
    }

    fn attachment(&self) -> Option<Part> {
        self.cover
            .or_else(|| self.file.about().fonts.get(self.font?).copied())
    }

    fn show_attachments(&mut self, reads: &Reads, out: &mut Outbox) {
        while let Some(part) = self.attachment()
            && let Some(piece) = reads.view(part.offset, part.size)
        {
            if self.cover.take().is_some() {
                out.push(Act::Tell(News::Cover(piece)));
            } else if let Some(next) = &mut self.font {
                *next += 1;
                out.push(Act::Tell(News::Font(piece)));
            }
        }
    }

    /// Let go of the bytes that nobody waits for.
    fn let_go(&self, reads: &mut Reads) {
        if !self.nearby && self.reach.size <= SMALL {
            return;
        }
        let reels = self.reels.iter().flatten();
        let reels = reels.chain(self.subtitle_reels());
        let stretch = |(from, end)| (from, if self.reach.walks { u64::MAX } else { end });
        let reels = reels.filter_map(Reel::stretch).map(stretch);
        let look = self.look.as_ref().and_then(Look::stretch);
        // Another sound or a subtitle lies between what plays now, and so does what leads
        // from one sample to the next one. Whoever wants it finds it here. So does a preview,
        // which cannot use the copies that outputs have.
        let others = self.lists.lanes[1].len() > 1 || !self.lists.texts.is_empty() || self.copies;
        let ahead: u64 = self.fullness().iter().map(|load| load.bytes).sum();
        let recent = self.reels.iter().flatten();
        let recent = recent.filter_map(|reel| reel.since(self.position - MARGIN));
        let rest = recent.min().filter(|_| others || self.reach.walks);
        // If outputs have copies, that is all of it once more.
        let twice = self.copies.then_some(self.room.ahead / 2);
        let most = twice.map_or(AROUND, |twice| twice.min(AROUND));
        let around = rest.filter(|_| others && ahead <= most);
        let around = around.map(|from| (from, u64::MAX));
        let part = self
            .attachment()
            .map(|part| (part.offset, part.offset + part.size as u64));
        let rests = around.into_iter().chain(part).chain(self.lesson());
        let needs: Vec<_> = reels.chain(look).chain(rests).collect();
        reads.hold(&needs, rest);
    }
}

/// How much there is room for.
pub struct Room {
    /// Load this far ahead of the position,
    pub goal: Time,
    /// and then rest until less than this remains.
    pub low: Time,
    /// The most bytes ahead of the position, for all outputs together,
    pub ahead: u64,
    /// and behind it.
    pub behind: u64,
}

impl Room {
    /// Without a limit it is no matter how much memory a film on this device takes.
    pub fn new(memory: Option<Memory>, nearby: bool) -> Self {
        let most = Self {
            goal: AHEAD,
            low: LOW,
            ahead: BYTES,
            behind: BEHIND,
        };
        let Some(memory) = memory else {
            return most;
        };
        let (ahead, behind) = (memory.ahead().min(BYTES), memory.behind().min(BEHIND));
        if !nearby {
            return Self {
                ahead,
                behind,
                ..most
            };
        }
        // All of it is there at once, so little will do.
        Self {
            goal: Time::from_millis(10_000),
            low: Time::from_millis(6_000),
            ahead,
            behind: behind.min(8 * 1024 * 1024),
        }
    }
}

/// What an output has ahead of the position.
struct Load {
    bytes: u64,
    packets: usize,
    /// Whether that is all that it may have.
    full: bool,
}

/// The end of what a shelf holds from a position on. It goes on behind a hole of the
/// film itself.
fn covered<'a>(reel: &Reel, to: Time, held: impl Iterator<Item = &'a Held> + Clone) -> Time {
    let around = |held: &&Held| held.from <= to && to < held.until;
    let Some(first) = held.clone().find(around) else {
        return to;
    };
    let mut end = first.until;
    loop {
        // A shelf notices smaller gaps than a reel does.
        let next = match reel.at(end + ROUNDING) {
            Here::Until(next) => next + ROUNDING,
            Here::Media => end + HOLE,
            Here::Over | Here::Unknown => return end,
        };
        let follows = |held: &&Held| end < held.until && held.from <= next;
        let Some(later) = held.clone().find(follows) else {
            return end;
        };
        end = later.until;
    }
}
