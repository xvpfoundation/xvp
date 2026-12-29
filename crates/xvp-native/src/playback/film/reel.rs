//! One track of a film, on its way from the file to an output.

use super::{
    decoding::{DEPTH, Decoding},
    reads::{Reads, State},
};
use crate::playback::{Format, Packet, Piece, source::Outbox};
use std::{collections::VecDeque, iter, sync::Arc};
use xvp_core::{
    captions::pictures::build_up,
    file::{Cursor, File, Kind, Packing, Sample, Step, Track},
    time::{Time, Timescale},
};

/// Outputs play on across less than this.
const HOLE: Time = Time::from_millis(100);
/// What ends no later than this behind the start does not count as something to show.
const ROUNDING: Time = Time::from_millis(1);
/// So close to the end of the film, the start can be behind its last picture.
const LAST: Time = Time::from_millis(1_000);
/// Sound without a stated length does not last longer than this.
const LASTING: Time = Time::from_millis(500);
/// How many samples to know ahead of those that are loaded. None has more parts than this.
const KNOWN: usize = 4096;
/// The same for all of their parts. It is enough for more pictures than a decoder holds back.
const PARTS: usize = 64 * KNOWN;
/// How many samples to look at before others have their turn.
const TURN: usize = 4 * KNOWN;
/// No picture is this large. The numbers in the file are wrong.
const LARGEST: u64 = 128 * 1024 * 1024;
/// More stretches of media than this are not worth remembering.
const STRETCHES: usize = 256;
/// How much of a sample can be here before anybody knows where it ends.
const BEGUN: u64 = 1024 * 1024;
/// Nor are more formats of one track.
const FORMATS: usize = 8;

/// What there is of a track at a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Here {
    /// Something to show or to hear.
    Media,
    /// Nothing until a later moment.
    Until(Time),
    /// Nothing any more.
    Over,
    /// Nobody can tell yet.
    Unknown,
}

/// See the [module](self).
pub struct Reel {
    /// Position in the list of the file.
    pub track: usize,
    /// The number of what it gives. It is the same until the reel starts elsewhere.
    pub media: u32,
    /// Whether the output knows that there is no more.
    pub told: bool,
    /// What the file says about the track.
    format: Arc<Format>,
    /// What the packets have now, and everything else that they had before. A broadcast can
    /// change its sound when another film begins.
    current: Arc<Format>,
    others: Vec<Arc<Format>>,
    /// Where samples of the queue begin that need something else, and what that is.
    changes: VecDeque<(u64, Track)>,
    /// How to get at what the output wants, if that is not what the file has.
    packing: Option<Packing>,
    clock: Timescale,
    /// Where the timeline starts on the clock of the file.
    origin: Time,
    /// How many seconds before a moment to look for subtitles.
    lead: f64,
    /// Whether the film pauses where the file has nothing for a while. The last picture
    /// stays on the screen, and that can be all there is to see.
    pauses: bool,
    cursor: Cursor,
    /// Offset of the key frame where the picture decoder needs to start.
    pub caption_only_until: Option<u64>,
    /// Samples that were found and are not loaded or given yet, in decoding order.
    queue: VecDeque<Sample>,
    /// Where those of them lie that begin another recording.
    starts: VecDeque<u64>,
    /// The bytes that it takes to find more.
    need: Option<(u64, u64)>,
    /// The bytes that it saw last, without those of samples that it found. The next one
    /// can begin there, if the file does not say how long they are.
    seen: (u64, u64),
    /// The first place where it looked, until there is a sample. Who walks to a moment only
    /// knows on arrival which picture to begin with, and that can lie far behind.
    looked: Option<u64>,
    /// Whether it looks elsewhere in the file for its next sample. What it needed before is
    /// of no use then.
    pub jumped: bool,
    /// Whether there are no more to find.
    over: bool,
    /// Whether it had to stop although it could have found more.
    pub busy: bool,
    /// What ends before this is for the decoder only.
    from: Time,
    /// Whether it is clear which one is the first to show.
    begun: bool,
    decoding: Decoding,
    /// The end of the last packet in presentation.
    end: Time,
    /// The stretches with media, without small holes.
    spans: Vec<(Time, Time)>,
    /// They say nothing about what comes before this.
    known: Time,
    /// The packets that were given: when they end, their size and their place in the
    /// file.
    given: VecDeque<(Time, u64, u64)>,
}

/// Bytes that a reel needs and nobody asked for.
#[derive(Clone, Copy)]
pub struct Want {
    /// The first of them.
    pub at: u64,
    /// Whether others before them are on their way.
    pub coming: bool,
    /// About when the first thing is presented that needs them.
    pub present: Time,
    /// Where they end, if nobody wants what follows.
    pub end: Option<u64>,
}

/// What every reel of a film needs to know of it.
#[derive(Clone, Copy)]
pub struct Reach {
    /// The size of the file.
    pub size: u64,
    /// Bytes per second, on average.
    pub pace: f64,
    /// Whether the samples are only found by walking through the file.
    pub walks: bool,
}

impl Reel {
    /// Start a track so that a moment can be shown. None if the track has nothing.
    pub fn new(
        file: &File,
        track: usize,
        format: Arc<Format>,
        lead: f64,
        pauses: bool,
        from: Time,
        length: Time,
    ) -> Option<Self> {
        let origin = Time::from_seconds(file.about().origin)?;
        let clock = Timescale::new(format.track.scale)?;
        let about = file.about().tracks.get(track)?;
        let packing = Some(&about.packing).filter(|packing| packing.needs_unpacking());
        // A QuickTime caption sample may only update part of the screen.
        // Rebuild it from the commands in this track, independently of video.
        let start = if about.codec == "eia_608" {
            Time::ZERO
        } else {
            from
        };
        let mut cursor = file.seek(track, (start + origin).as_seconds())?;
        cursor.lead(lead);
        if build_up(format.track.codec) {
            cursor.build_up();
        }
        Some(Self {
            track,
            media: 0,
            told: false,
            clock,
            origin,
            lead,
            pauses,
            cursor,
            caption_only_until: None,
            queue: VecDeque::new(),
            starts: VecDeque::new(),
            need: None,
            seen: (0, 0),
            looked: Some(u64::MAX),
            jumped: false,
            over: false,
            busy: false,
            from,
            known: from,
            begun: from + LAST < length,
            decoding: Decoding::new(about.held()),
            end: from,
            spans: Vec::new(),
            given: VecDeque::new(),
            packing: packing.cloned(),
            current: Arc::clone(&format),
            others: Vec::new(),
            changes: VecDeque::new(),
            format,
        })
    }

    /// Start again at another moment. Media until then stays where it is.
    pub fn restart(&mut self, file: &File, from: Time, length: Time, captions: Option<Time>) {
        let format = Arc::clone(&self.format);
        let (track, lead, pauses) = (self.track, self.lead, self.pauses);
        if let Some(mut reel) = Self::new(file, track, format, lead, pauses, from, length) {
            // An index can tell us where to start decoding pictures even
            // when we read earlier ones for caption commands.
            if let Some(cursor) = captions
                .filter(|&at| at < from)
                .and_then(|at| file.seek(track, (at + reel.origin).as_seconds()))
            {
                if let Step::Done(Some(first)) = file.next(&mut reel.cursor) {
                    reel.caption_only_until = Some(first.offset);
                }
                reel.cursor = cursor;
                reel.cursor.lead(lead);
            }
            let mut before = std::mem::replace(self, reel);
            // What nobody read in between is no hole of the film.
            let joins = before.is_done() || from <= before.edge() + ROUNDING;
            if joins && before.known <= from {
                before.spans.retain(|span| span.0 < from);
                for span in &mut before.spans {
                    span.1 = span.1.min(from);
                }
                (self.spans, self.known) = (before.spans, before.known);
            }
            before.given.retain(|given| given.0 <= from);
            (self.given, self.others) = (before.given, before.others);
        } else {
            self.over = true;
            self.queue.clear();
        }
    }

    /// Go on as before, but show everything from an earlier moment on.
    pub fn show(&mut self, from: Time) {
        self.from = self.from.min(from);
    }

    /// What it plays.
    pub fn kind(&self) -> Kind {
        self.format.track.kind
    }

    fn present(&self, sample: &Sample) -> Time {
        self.clock.time(sample.time) - self.origin
    }

    /// Find the samples until a moment, as far as the bytes are here.
    pub fn look(&mut self, file: &File, reads: &Reads, until: Time) {
        let before = self.need.take();
        self.busy = false;
        let mut known = self.queue.iter().filter(|sample| !sample.more).count();
        for _ in 0..TURN {
            let last = self.queue.back();
            let far = last.is_some_and(|last| self.present(last) >= until);
            let far = far && self.knows(until);
            if self.over || far || known >= KNOWN || self.is_full() {
                return;
            }
            match file.next(&mut self.cursor) {
                Step::Read { offset, count } => {
                    // The file can end sooner than it said.
                    let size = reads.size().unwrap_or(u64::MAX);
                    let rest = usize::try_from(size.saturating_sub(offset)).unwrap_or(count);
                    if rest == 0 {
                        self.over = true;
                        return;
                    }
                    let count = rest.min(count);
                    self.looked = self.looked.map(|at| at.min(offset));
                    let Some(view) = reads.view(offset, count) else {
                        let follows = |from| (from..=reads.frontier(from)).contains(&offset);
                        let jumps = before.is_some_and(|(from, _)| !follows(from));
                        self.jumped |= jumps && self.queue.is_empty();
                        self.need = Some((offset, offset + count as u64));
                        return;
                    };
                    self.cursor.provide(view.bytes().unwrap_or_default());
                    if offset != self.seen.1 {
                        self.seen.0 = offset;
                    }
                    self.seen.1 = offset + count as u64;
                }
                Step::Done(Some(sample)) => {
                    self.looked = None;
                    let end = sample.offset.checked_add(sample.size.into());
                    let size = reads.size().unwrap_or(u64::MAX);
                    if end.is_none_or(|end| end > size) || u64::from(sample.size) > LARGEST {
                        // The file was cut off here, or the rest makes no sense.
                        self.over = true;
                    } else if sample.size > 0 {
                        let track = self.cursor.changed().cloned();
                        let change = track.map(|track| (sample.offset, track));
                        self.changes.extend(change);
                        self.queue.push_back(sample);
                        self.seen.0 = self.seen.0.max(end.unwrap_or_default());
                        if self.cursor.begins() {
                            self.starts.push_back(sample.offset);
                        }
                        known += usize::from(!sample.more);
                    }
                }
                Step::Done(None) => self.over = true,
            }
        }
        self.busy = true;
    }

    /// Whether nobody may look for more until some of it is given.
    fn is_full(&self) -> bool {
        self.queue.len() >= PARTS
    }

    /// The next packet, if it is here.
    pub fn take(&mut self, reads: &mut Reads, out: &mut Outbox) -> Option<Packet> {
        self.settle();
        if !self.begun {
            return None;
        }
        let (sample, duration, data) = self.pull(reads, out)?;
        let present = self.present(&sample);
        let begins = self.starts.pop_front_if(|start| *start == sample.offset);
        if begins.is_some() {
            // The first sound of a recording can only be there for the decoder, and lies where
            // the one before it still plays.
            self.decoding = Decoding::new(self.format.track.held());
        }
        let end = present + duration;
        if self.caption_only_until == Some(sample.offset) || end > self.from {
            self.caption_only_until = None;
        }
        let decode = if self.kind() == Kind::Video {
            let next = self.queue.iter().filter(|next| !next.more);
            let next = next.map(|next| next.time);
            let next = next.map(|time| self.clock.time(time) - self.origin);
            self.decoding.time((present, end), next, self.over)
        } else {
            let none = std::iter::empty();
            self.decoding.time((present, end), none, true)
        };
        self.end = self.end.max(end);
        let stated = Some(sample.duration).filter(|stated| *stated > 0 && self.pauses);
        let lasts = stated.map(|stated| self.clock.time(stated).min(duration));
        self.cover(present, present + lasts.unwrap_or(duration));
        self.given.push_back((end, data.size as u64, sample.offset));
        Some(Packet {
            format: Arc::clone(&self.current),
            data,
            decode,
            present,
            duration,
            key: sample.key,
            shown: end > self.from + ROUNDING || present >= self.from,
            fresh: begins.is_some(),
            at_once: false,
        })
    }

    /// Take the first sample off the queue, with how long it lasts and what is in it.
    fn pull(&mut self, reads: &mut Reads, out: &mut Outbox) -> Option<(Sample, Time, Piece)> {
        loop {
            let sample = *self.queue.front()?;
            let parts = 1 + self.queue.iter().take_while(|part| part.more).count();
            if parts > self.queue.len() {
                // Nothing has so many parts, and no last one can lack its end.
                if self.over || parts > KNOWN {
                    self.over = true;
                    self.queue.clear();
                }
                return None;
            }
            let duration = self.duration(&sample, parts)?;
            let data = self.bytes(reads, parts)?;
            self.queue.drain(..parts);
            if let Some((_, track)) = self.changes.pop_front_if(|(at, _)| *at == sample.offset) {
                self.change(track, out);
            }
            // Damage can leave nothing of one.
            if data.size > 0 {
                return Some((sample, duration, data));
            }
        }
    }

    /// From here on the packets need this. An output keeps its decoder if it is the same as
    /// before a seek.
    fn change(&mut self, mut track: Track, out: &mut Outbox) {
        track.packing = self.format.track.packing.clone();
        let mut known = iter::once(&self.format).chain(&self.others);
        let known = known.find(|format| format.track == track).cloned();
        self.current = known.unwrap_or_else(|| {
            let format = out.format(track);
            if self.others.len() >= FORMATS {
                self.others.clear();
            }
            self.others.push(Arc::clone(&format));
            format
        });
    }

    /// What an output gets of the first sample, which has so many parts.
    fn bytes(&self, reads: &mut Reads, parts: usize) -> Option<Piece> {
        let places = self.queue.iter().take(parts);
        let places: Vec<_> = places.map(|s| (s.offset, s.size as usize)).collect();
        let Some(packing) = &self.packing else {
            return reads.join(&places);
        };
        let parts = places.iter().map(|part| reads.view(part.0, part.1));
        let parts: Vec<_> = parts.collect::<Option<_>>()?;
        let bytes = packing.unpack(parts.iter().filter_map(Piece::bytes));
        Some(Piece::all(bytes.unwrap_or_default()))
    }

    /// Find out what is the first to show. At the end of a film that is its last picture,
    /// even if it is over by then.
    fn settle(&mut self) {
        let shown = |sample: &Sample| {
            let present = self.present(sample);
            let end = present + self.clock.time(sample.duration);
            present >= self.from || end > self.from + ROUNDING
        };
        if self.begun || self.is_full() || self.queue.iter().any(shown) {
            self.begun = true;
        } else if self.over {
            self.begun = true;
            let last = self.queue.iter().map(|sample| self.present(sample)).max();
            if let Some(last) = last.filter(|_| self.kind() == Kind::Video) {
                self.from = self.from.min(last);
            }
        }
    }

    /// How long the first sample of the queue lasts. None if that takes the next one.
    fn duration(&self, sample: &Sample, parts: usize) -> Option<Time> {
        let stated = self.clock.time(sample.duration);
        let is_picture = self.kind() == Kind::Video;
        if self.kind() == Kind::Text || !is_picture && stated > Time::ZERO {
            return Some(stated);
        }
        // The next one takes its place. In decoding order, that can come before it or some
        // pictures later. MP4 states how far apart they are decoded, which is something
        // else if the pictures are not evenly spaced.
        let present = self.present(sample);
        let coming = self.queue.iter().skip(parts).map(|next| self.present(next));
        let next = coming.chain(self.decoding.after(present));
        let next = next.filter(|next| *next > present).min();
        let step = next.map(|next| next - present);
        if step.is_some_and(|step| step.is_near(stated, ROUNDING)) {
            return Some(stated);
        }
        if !self.over && next.is_none_or(|next| next > self.settled()) {
            return None;
        }
        if stated > Time::ZERO {
            return Some(step.unwrap_or(stated));
        }
        let rate = self.format.track.rate;
        let usual = if rate > 0. { rate.recip() } else { 0.02 };
        let usual = Time::from_seconds(usual).unwrap_or_default();
        step.filter(|step| is_picture || *step <= LASTING)
            .or(Some(usual))
    }

    /// No sample that nobody knows yet is presented before this. The last pictures of the
    /// queue can need more that come later.
    fn settled(&self) -> Time {
        if self.over || self.kind() != Kind::Video {
            return Time::MAX;
        }
        let last = self.queue.iter().rev().filter(|next| !next.more);
        let last = last.take(2 * DEPTH);
        self.decoding.settled(last.map(|next| self.present(next)))
    }

    /// Whether enough samples are known to give those until a moment. How long the first
    /// one lasts takes the next one, and that can be much later.
    fn knows(&self, until: Time) -> bool {
        let settled = self.settled();
        let mut all = self.queue.iter().map(|sample| self.present(sample));
        let needed = all.clone().any(|present| present < until);
        let first = all.next().filter(|_| needed);
        settled >= until && first.is_none_or(|first| first < settled)
    }

    /// Remember a stretch that has media.
    fn cover(&mut self, mut from: Time, mut until: Time) {
        let first = self.spans.partition_point(|span| span.1 + HOLE < from);
        let mut last = first;
        while let Some(span) = self.spans.get(last)
            && span.0 <= until + HOLE
        {
            (from, until) = (from.min(span.0), until.max(span.1));
            last += 1;
        }
        self.spans.splice(first..last, [(from, until)]);
        if self.spans.len() > STRETCHES {
            self.spans.remove(0);
        }
    }

    /// Everything before this was given. Pictures come in another order than they are
    /// shown in.
    pub fn edge(&self) -> Time {
        let next = self.next().unwrap_or(self.end);
        // A reel that finds its samples on the way does not know what comes. But nothing
        // comes between those that touch.
        let gap = self.decoding.gap().unwrap_or(self.end).min(self.end);
        next.min(gap.max(self.settled()))
    }

    /// When the next one is presented that was not given yet.
    fn next(&self) -> Option<Time> {
        let mut count = 0;
        let coming = self.queue.iter().take_while(|sample| {
            let near = count < DEPTH;
            count += usize::from(!sample.more);
            near
        });
        coming.map(|sample| self.present(sample)).min()
    }

    /// Match a caption scan to playback in decoding order, even with B pictures.
    pub fn last_offset(&self) -> Option<u64> {
        self.given.back().map(|sample| sample.2)
    }

    /// The end of the last media that was given.
    pub fn end(&self) -> Time {
        self.end
    }

    /// Whether everything was given.
    pub fn is_done(&self) -> bool {
        self.over && self.queue.is_empty()
    }

    /// What there is at a moment.
    pub fn at(&self, moment: Time) -> Here {
        let after = self.spans.partition_point(|span| span.1 <= moment);
        match self.spans.get(after) {
            Some(span) if span.0 <= moment => Here::Media,
            _ if moment < self.known => Here::Unknown,
            Some(span) if span.0 <= self.edge() => Here::Until(span.0),
            None if self.is_done() => Here::Over,
            None => match self.next().filter(|next| *next <= self.settled()) {
                Some(next) if moment < next => Here::Until(next),
                _ => Here::Unknown,
            },
            _ => Here::Unknown,
        }
    }

    /// The end of the media that there is at a moment, or that moment.
    pub fn lasts(&self, moment: Time) -> Time {
        let mut spans = self.spans.iter();
        let here = spans.find(|span| span.0 <= moment && moment < span.1);
        here.map_or(moment, |span| span.1)
    }

    /// How many bytes and packets were given that end after a moment.
    pub fn load(&self, moment: Time) -> (u64, usize) {
        let given = self.given.iter().filter(|given| given.0 > moment);
        given.fold((0, 0), |sum, given| (sum.0 + given.1, sum.1 + 1))
    }

    /// Where the bytes start that were given for a moment and what follows it.
    pub fn since(&self, moment: Time) -> Option<u64> {
        let given = self.given.iter().filter(|given| given.0 > moment);
        given.map(|given| given.2).min()
    }

    /// The end of the last stretch that has media.
    pub fn last(&self) -> Option<Time> {
        self.spans.last().map(|span| span.1)
    }

    /// The moment from which on no more than this many bytes were given until another
    /// moment.
    pub fn before(&self, moment: Time, mut bytes: u64) -> Option<Time> {
        let given = self.given.iter().rev().filter(|given| given.0 <= moment);
        for (end, size, _) in given {
            let Some(left) = bytes.checked_sub(*size) else {
                return Some(*end);
            };
            bytes = left;
        }
        None
    }

    /// What was given and is over before this does not count any more.
    pub fn release(&mut self, until: Time) {
        self.given.retain(|given| given.0 > until);
        self.spans.retain(|span| span.1 > until);
    }

    /// The first byte that it waits for.
    pub fn place(&self, reads: &Reads) -> Option<u64> {
        let front = self.queue.front().map(|sample| sample.offset);
        let at = front.or(self.need.map(|need| need.0))?;
        Some(reads.reach(at))
    }

    /// Where the bytes start that it still needs, and where it will be done with them.
    pub fn stretch(&self) -> Option<(u64, u64)> {
        let queue = self.queue.iter();
        let samples = queue.map(|sample| (sample.offset, sample.offset + u64::from(sample.size)));
        let need = self.need.map(|(from, end)| {
            let begun = self.seen.0.max(from.saturating_sub(BEGUN)).min(from);
            let begun = if self.seen.1 == from { begun } else { from };
            (self.looked.map_or(begun, |at| at.min(begun)), end)
        });
        let pending = self.cursor.pending().map(|from| (from, from));
        let all = samples.chain(need).chain(pending);
        all.reduce(|all, one| (all.0.min(one.0), all.1.max(one.1)))
    }

    /// Where something begins that lies across a position in the file: a sample, or the bytes
    /// in which the next one can begin.
    pub fn across(&self, at: u64) -> Option<u64> {
        let samples = self.queue.iter();
        let samples = samples.map(|sample| (sample.offset, sample.offset + u64::from(sample.size)));
        let mut all = samples.chain(self.need);
        let across = all.find(|(from, end)| *from < at && at < *end);
        across.map(|(from, _)| from)
    }

    /// Whether it gives something soon that begins in a stretch of the file.
    pub fn uses(&self, from: u64, end: u64) -> bool {
        let mut queue = self.queue.iter();
        queue.any(|sample| (from..end).contains(&sample.offset))
    }

    /// Whether it has found all samples that begin before a position, on its walk through the
    /// file.
    pub fn has_passed(&self, at: u64) -> bool {
        let last = self.queue.back();
        let last = last.map(|sample| sample.offset + u64::from(sample.size));
        let place = self.need.map(|need| need.0).or(last);
        self.over || place.is_some_and(|place| place >= at)
    }

    /// The samples that it takes to get to a moment, if bytes from a position on are
    /// missing: where they start and end, and when they are needed.
    pub fn missing<'a>(
        &'a self,
        reads: &'a Reads,
        from: u64,
        limit: Time,
    ) -> impl Iterator<Item = (u64, u64, Time)> + 'a {
        let samples = self.coming();
        let samples = samples.map(move |(start, end, at)| (start.max(from), end, at));
        let wanted = samples.filter(move |(start, end, at)| start < end && *at < limit);
        wanted.filter(|(start, end, _)| matches!(reads.state(*start, *end), State::Missing(_)))
    }

    /// What it takes to find more samples.
    pub fn need(&self) -> Option<(u64, u64)> {
        self.need
    }

    /// The end of the first thing that it waits for.
    pub fn waiting(&self) -> Option<u64> {
        let front = self.queue.front();
        let front = front.map(|sample| sample.offset + u64::from(sample.size));
        front.or(self.need.map(|need| need.1))
    }

    /// What to ask for next to get to a moment.
    pub fn wants(&self, reads: &Reads, limit: Time, reach: Reach) -> Option<Want> {
        let mut coming = false;
        // Most samples lie next to each other. So one look at the bytes is good for many.
        let (mut here, mut asked) = (0..0, 0..0);
        // Those that nobody needs yet can tell something about the ones before.
        let known = self.knows(limit);
        for (start, end, present) in self.coming() {
            if present >= limit && (known || coming) {
                return None;
            }
            if here.contains(&start) && end <= here.end {
                continue;
            }
            if !asked.contains(&start) || end > asked.end {
                here = start..reads.reach(start);
                asked = start..reads.frontier(start);
            }
            if end > asked.end {
                return Some(Want {
                    at: asked.end,
                    coming,
                    present,
                    end: None,
                });
            }
            coming |= end > here.end;
        }
        let (from, end) = self.need?;
        let hunts = self.cursor.is_hunting();
        if !reach.walks || hunts {
            let State::Missing(at) = reads.state(from, end) else {
                return None;
            };
            let present = self.edge();
            return Some(Want {
                at,
                coming,
                present,
                end: hunts.then_some(end),
            });
        }
        // It walks through the file, so it needs what follows as well.
        let at = reads.frontier(from);
        let coming = coming || at > reads.reach(from);
        let present = self.arrives(at, reach);
        let wanted = at < reach.size && (present < limit || !known && !coming);
        wanted.then_some(Want {
            at,
            coming,
            present,
            end: None,
        })
    }

    /// About which moment a position in the file belongs to, for a reel that walks.
    pub fn arrives(&self, at: u64, reach: Reach) -> Time {
        let last = if self.kind() == Kind::Text {
            self.reached()
        } else {
            let last = self.queue.back().map(|sample| self.present(sample));
            last.unwrap_or(self.edge())
        };
        let from = self.need.map_or(at, |need| need.0);
        let seconds = at.saturating_sub(from) as f64 / reach.pace;
        last + Time::from_seconds(seconds).unwrap_or(Time::MAX)
    }

    /// How far a reel of subtitles has come. They can be minutes apart.
    pub fn reached(&self) -> Time {
        if let Some(next) = self.queue.front() {
            return self.present(next);
        }
        if self.over {
            return Time::MAX;
        }
        let reached = self.cursor.reached();
        reached.map_or(self.end, |ticks| self.clock.time(ticks) - self.origin)
    }

    /// The samples in decoding order that are not given yet: where they start and end in
    /// the file, and when the first one is presented that cannot come without them.
    pub fn coming(&self) -> impl Iterator<Item = (u64, u64, Time)> {
        let firsts = self.queue.iter().rev().scan(i64::MAX, |first, sample| {
            *first = sample.time.min(*first);
            Some(*first)
        });
        let firsts: Vec<_> = firsts.collect();
        let queue = self.queue.iter().zip(firsts.into_iter().rev());
        queue.map(|(sample, first)| {
            let end = sample.offset + u64::from(sample.size);
            (sample.offset, end, self.clock.time(first) - self.origin)
        })
    }

    /// The file ends here, which is sooner than it said.
    pub fn cut(&mut self, size: u64) {
        let beyond = |sample: &Sample| sample.offset + u64::from(sample.size) > size;
        if let Some(at) = self.queue.iter().position(beyond) {
            self.queue.truncate(at);
            self.over = true;
        }
    }
}
