//! One track of a file that another reader reads, on its way to an output.
//!
//! Nobody has a list of its packets, so all that was read stays here while a viewer can
//! still want it: for a seek, another language or an output that lost what it had. The
//! shelves share the bytes.

use crate::playback::{
    Format, Packet, Piece, Sample,
    film::{
        decoding::{DEPTH, Decoding},
        reel::Here,
    },
};
use std::{collections::VecDeque, sync::Arc};
use xvp_core::{file::Kind, history::History, time::Time};

/// Outputs play on across less than this.
const HOLE: Time = Time::from_millis(100);
/// What ends no later than this behind the start does not count as something to show.
const ROUNDING: Time = Time::from_millis(1);
/// Sound without a stated length does not last longer than this.
const LASTING: Time = Time::from_millis(500);
/// Nothing lasts longer than this, whatever the file says.
const LONGEST: Time = Time::from_millis(60_000);
/// No picture is this large. The numbers in the file are wrong.
const LARGEST: usize = 128 * 1024 * 1024;
/// More stretches of media than this are not worth remembering.
const STRETCHES: usize = 256;
/// A decoder of sound is right after this much of it.
const SETTLE: Time = Time::from_millis(100);
/// Files mark the pictures where decoding can start. If so many of them have no mark, this
/// one has none at all.
const UNMARKED: usize = 250;
/// Times that go back by more than this, or forward by more than that, belong to another
/// clock. Broadcasts and cameras begin a new one in the middle of a file.
const BACK: Time = Time::from_millis(10_000);
const LEAP: Time = Time::from_millis(1_800_000);
/// Tracks of one moment lie no further apart in a file than this.
pub const SKEW: Time = Time::from_millis(10_000);
/// Earlier than everything in a file.
pub const NEVER: Time = Time::from_millis(i64::MIN);

/// A sample whose length is not clear yet.
struct Draft {
    data: Piece,
    present: Time,
    decode: Option<Time>,
    /// How long it lasts, or zero if the file does not say so.
    stated: Time,
    key: bool,
    /// Whether somebody knows when to show it.
    shown: bool,
}

/// See the [module](self).
pub struct Strand {
    /// Position in the list of the file.
    pub track: usize,
    /// The number of what the output gets. It is the same until that starts elsewhere.
    pub media: u32,
    /// Whether the output knows that there is no more.
    pub told: bool,
    format: Arc<Format>,
    queue: VecDeque<Draft>,
    /// All that is here, in decoding order. Pictures begin with one that needs no other.
    packets: VecDeque<Packet>,
    /// How many of them the output has.
    given: usize,
    /// Whether there are no more to come.
    over: bool,
    /// What ends before this is for the decoder only.
    from: Time,
    /// Whether it is clear with which one the output begins.
    begun: bool,
    decoding: Decoding,
    /// When to decode the last packet.
    last: Time,
    /// When the file decodes its last sample, if it says so and that makes sense.
    stamp: Option<Time>,
    /// The end of the last packet in presentation.
    end: Time,
    /// The stretches with media, without small holes.
    spans: Vec<(Time, Time)>,
    /// They say nothing about what comes before this.
    known: Time,
    /// The latest time that the reader came by, on any track.
    front: Time,
    /// The end of all that the reader gave.
    next: Option<Time>,
    /// What brings the times of the file to the timeline.
    shift: Time,
    /// Pictures that nobody can decode, because none before them stands alone.
    unmarked: usize,
}

impl Strand {
    /// A track that the reader gives from a moment on.
    pub fn new(track: usize, format: Arc<Format>, from: Time) -> Self {
        Self {
            track,
            media: 0,
            told: false,
            queue: VecDeque::new(),
            packets: VecDeque::new(),
            given: 0,
            over: false,
            from,
            begun: false,
            decoding: Decoding::new(format.track.held()),
            last: NEVER,
            stamp: None,
            end: from,
            spans: Vec::new(),
            known: from,
            front: NEVER,
            next: None,
            shift: Time::ZERO,
            unmarked: 0,
            format,
        }
    }

    fn is_picture(&self) -> bool {
        self.format.track.kind == Kind::Video
    }

    /// Account for a sample whose time is damaged. Sound goes on where the last one ended.
    /// Others need the picture, but nobody knows when to show it.
    pub fn mend(&mut self, mut sample: Sample) {
        (sample.present, sample.decode) = (None, None);
        self.accept(sample, !self.is_picture());
    }

    /// Account for a sample that the reader found.
    pub fn add(&mut self, sample: Sample) {
        self.accept(sample, true);
    }

    fn accept(&mut self, sample: Sample, shown: bool) {
        let size = sample.bytes.len();
        if self.over || size == 0 || size > LARGEST {
            return;
        }
        let is_picture = self.is_picture();
        if is_picture && !sample.key && self.queue.is_empty() && self.packets.is_empty() {
            self.unmarked += 1;
            if self.unmarked <= UNMARKED {
                return;
            }
        }
        let stated = sample.duration.max(Time::ZERO).min(LONGEST);
        let (present, decode) = self.place(sample.present, sample.decode);
        // Sound that came already would be heard twice.
        let heard = self.queue.back().map(|last| last.present);
        let heard = heard.or(self.packets.back().map(|last| last.present));
        if !is_picture && heard.is_some_and(|heard| present <= heard) {
            return;
        }
        let end = present
            + if stated > Time::ZERO {
                stated
            } else {
                self.usual()
            };
        self.next = Some(self.next.map_or(end, |next| next.max(end)));
        let sensible = decode.filter(|decode| *decode <= present);
        self.stamp = match (self.stamp, sensible) {
            (Some(before), Some(now)) if now >= before => Some(now),
            (None, Some(now)) if self.queue.is_empty() && self.packets.is_empty() => Some(now),
            _ => None,
        };
        self.queue.push_back(Draft {
            data: Piece::all(sample.bytes),
            present,
            decode: sensible,
            stated,
            // Every block of sound stands alone, whatever the file says about it.
            key: sample.key || !is_picture || self.unmarked > UNMARKED && self.queue.is_empty(),
            shown,
        });
        self.settle();
    }

    /// When a sample is due if the clock of the file goes on as before.
    pub fn due(&self, sample: &Sample) -> Option<Time> {
        let at = sample.present.or(sample.decode)?;
        Some(at + self.shift)
    }

    /// When to present a sample and when to decode it, as far as anybody can tell.
    fn place(&mut self, present: Option<Time>, decode: Option<Time>) -> (Time, Option<Time>) {
        let next = self.next.unwrap_or(self.from);
        let Some(raw) = present.or(decode) else {
            return (next, None);
        };
        let at = raw + self.shift;
        if self.next.is_some() && (at < next - BACK || at > next + LEAP) {
            self.shift = next - raw;
        }
        (raw + self.shift, decode.map(|decode| decode + self.shift))
    }

    /// How long a picture or a block of sound lasts in a file like this.
    fn usual(&self) -> Time {
        let rate = self.format.track.rate;
        let usual = if rate > 0. { rate.recip() } else { 0.02 };
        Time::from_seconds(usual).unwrap_or_default().min(LONGEST)
    }

    /// There is no more.
    pub fn finish(&mut self) {
        if !std::mem::replace(&mut self.over, true) {
            self.settle();
        }
    }

    /// The reader came by a moment, on any track.
    pub fn pass(&mut self, moment: Time) {
        self.front = self.front.max(moment);
    }

    /// Turn samples into packets, as far as it is clear how long they last.
    fn settle(&mut self) {
        while let Some(packet) = self.take() {
            // On the way to a place that is far, nothing before it is of any use.
            if packet.key && !self.begun && packet.present <= self.from {
                self.release(History::default().since(self.from));
            }
            if self.packets.is_empty() {
                self.known = self.known.min(packet.present);
            }
            self.packets.push_back(packet);
        }
    }

    fn take(&mut self) -> Option<Packet> {
        let duration = self.duration(self.queue.front()?)?;
        let draft = self.queue.pop_front()?;
        let end = draft.present + duration;
        let next = self.queue.iter().map(|next| next.present);
        let made = self
            .decoding
            .time((draft.present, end), next, self.over || !self.is_picture());
        self.last = self.last.max(draft.decode.unwrap_or(made));
        // The reader can begin long before the place where it was sent.
        self.end = if self.packets.is_empty() {
            end
        } else {
            self.end.max(end)
        };
        self.cover(draft.present, end);
        Some(Packet {
            format: Arc::clone(&self.format),
            data: draft.data,
            decode: self.last,
            present: draft.present,
            duration,
            key: draft.key,
            shown: draft.shown,
            fresh: false,
            at_once: false,
        })
    }

    /// How long the first sample of the queue lasts. None if that takes the next one.
    fn duration(&self, draft: &Draft) -> Option<Time> {
        let stated = draft.stated;
        let is_picture = self.is_picture();
        if !is_picture && stated > Time::ZERO {
            return Some(stated);
        }
        // The next one takes its place. In decoding order, that can come before it or some
        // pictures later.
        let coming = self.queue.iter().skip(1).map(|next| next.present);
        let next = coming.chain(self.decoding.after(draft.present));
        let next = next.filter(|next| *next > draft.present).min();
        let step = next.map(|next| next - draft.present);
        if step.is_some_and(|step| step.is_near(stated, ROUNDING)) {
            return Some(stated);
        }
        if !self.over && next.is_none_or(|next| next > self.settled()) {
            return None;
        }
        if stated > Time::ZERO {
            return Some(step.unwrap_or(stated));
        }
        step.filter(|step| is_picture || *step <= LASTING)
            .or(Some(self.usual()))
            .map(|step| step.min(LONGEST))
    }

    /// No sample that nobody knows yet is presented before this.
    fn settled(&self) -> Time {
        if self.over || !self.is_picture() {
            return Time::MAX;
        }
        let last = self.queue.iter().rev().take(2 * DEPTH);
        let known = self.decoding.settled(last.map(|next| next.present));
        // Nothing is presented before it is decoded, and those that follow are decoded later.
        self.stamp.map_or(known, |stamp| known.max(stamp))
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

    /// Where a decoder has to begin to show a moment, as a position in the packets.
    fn start(&self, moment: Time) -> usize {
        let packets = self.packets.iter();
        if self.is_picture() {
            let mut packets = packets.enumerate().rev();
            let key = packets.find(|(_, packet)| packet.key && packet.present <= moment);
            return key.map_or(0, |(at, _)| at);
        }
        let first = moment - SETTLE;
        let before = |packet: &&Packet| packet.present + packet.duration <= first;
        packets.take_while(before).count()
    }

    /// Start again at another moment, with what is here.
    pub fn rewind(&mut self, to: Time) {
        (self.from, self.begun, self.told) = (to, false, false);
        self.given = 0;
    }

    /// Whether a moment can be shown with what is here, or with what comes next.
    pub fn has(&self, moment: Time) -> bool {
        self.known <= moment && (self.is_done() || moment <= self.edge())
    }

    /// What the output does not have yet. Nothing before it is clear where it begins.
    pub fn give(&mut self) -> Vec<Packet> {
        if !self.begun {
            let from = self.from;
            if !self.packets.iter().any(|packet| shows(packet, from)) {
                if !self.is_done() {
                    return Vec::new();
                }
                // At the end of a film that is its last picture, even if it is over by then.
                let last = self.packets.iter().map(|packet| packet.present).max();
                if let Some(last) = last.filter(|_| self.is_picture()) {
                    self.from = self.from.min(last);
                }
            }
            self.begun = true;
            self.given = self.start(self.from);
        }
        let from = self.from;
        let packets = self.packets.range(self.given..).cloned();
        let packets = packets.map(|packet| Packet {
            shown: packet.shown && shows(&packet, from),
            ..packet
        });
        let packets = packets.collect();
        self.given = self.packets.len();
        packets
    }

    /// The packets that it takes to show a moment, no more of them than this and with no
    /// more bytes. The last one is as near as that allows.
    pub fn look(&self, moment: Time, most: usize, large: usize) -> Vec<Packet> {
        let mut size = 0;
        let mut packets = Vec::new();
        for packet in self.packets.range(self.start(moment)..) {
            let shows = packet.present <= moment && moment < packet.present + packet.duration;
            size += packet.data.size;
            packets.push(packet.clone());
            if shows || packets.len() >= most || size >= large || packet.decode > moment {
                break;
            }
        }
        let near = |present: Time| {
            if present <= moment {
                (true, present)
            } else {
                (false, Time::ZERO - present)
            }
        };
        let all = packets.iter().enumerate();
        let last = all.max_by_key(|(_, packet)| near(packet.present));
        let count = last.map_or(0, |(at, _)| at + 1);
        packets.truncate(count);
        if let Some(first) = packets.first_mut() {
            first.fresh = true;
        }
        packets
    }

    /// Everything before this is here. Pictures come in another order than they are shown
    /// in.
    pub fn edge(&self) -> Time {
        // What did not come for so long is not in the file.
        self.own_edge().max(self.front - SKEW)
    }

    fn own_edge(&self) -> Time {
        let next = self.coming().unwrap_or(self.end);
        let gap = self.decoding.gap().unwrap_or(self.end).min(self.end);
        next.min(gap.max(self.settled()))
    }

    /// When the next one is presented that is no packet yet.
    fn coming(&self) -> Option<Time> {
        self.queue.iter().map(|draft| draft.present).min()
    }

    /// Whether everything is here.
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
            None => match self.coming().filter(|next| *next <= self.settled()) {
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

    /// How many bytes and packets there are that end after a moment.
    pub fn load(&self, moment: Time) -> (u64, usize) {
        let ahead = self.packets.iter().rev();
        // Pictures lie no further from their place than a decoder can hold back.
        let ahead = ahead.take_while(|packet| packet.present + packet.duration + HOLE > moment);
        ahead.fold((0, 0), |sum, packet| {
            (sum.0 + packet.data.size as u64, sum.1 + 1)
        })
    }

    /// The end of the last stretch that has media.
    pub fn last(&self) -> Option<Time> {
        self.spans.last().map(|span| span.1)
    }

    /// The moment from which on there are no more than this many bytes until another moment.
    pub fn before(&self, moment: Time, mut bytes: u64) -> Option<Time> {
        for packet in self.packets.iter().rev() {
            let end = packet.present + packet.duration;
            if end > moment {
                continue;
            }
            let Some(left) = bytes.checked_sub(packet.data.size as u64) else {
                return Some(end);
            };
            bytes = left;
        }
        None
    }

    /// Let go of what nobody needs to show this moment and what follows it.
    pub fn release(&mut self, until: Time) {
        let first = self.start(until);
        let first = if self.begun {
            first.min(self.given)
        } else {
            first
        };
        if first == 0 {
            return;
        }
        self.packets.drain(..first);
        self.given = self.given.saturating_sub(first);
        self.spans.retain(|span| span.1 > until);
        let front = self.packets.front().map(|packet| packet.present);
        self.known = self.known.max(front.unwrap_or(until).min(until));
    }
}

/// Whether a viewer who goes on at a moment sees or hears something of a packet.
fn shows(packet: &Packet, from: Time) -> bool {
    packet.present >= from || packet.present + packet.duration > from + ROUNDING
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{Lane, testing::format};

    fn sample(present: i64) -> Sample {
        Sample {
            track: 0,
            bytes: vec![0; 10],
            present: Some(Time::from_millis(present)),
            decode: None,
            duration: Time::from_millis(20),
            key: true,
        }
    }

    #[test]
    fn nothing_is_here_before_the_reader_came_by() {
        let ms = Time::from_millis;
        // It was sent to one place, and began far before it.
        let mut strand = Strand::new(0, format(1, Lane::Sound), ms(35_000));
        for present in [0, 20] {
            strand.add(sample(present));
            strand.pass(strand.edge());
        }
        assert_eq!(strand.edge(), ms(40));
        assert!(strand.has(ms(30)) && !strand.has(ms(5_000)));
        assert!(!strand.has(ms(35_000)) && strand.give().is_empty());
    }

    #[test]
    fn a_new_clock_goes_on_where_the_old_one_was() {
        let ms = Time::from_millis;
        let mut strand = Strand::new(0, format(1, Lane::Sound), ms(0));
        for present in [500_000, 500_020, 40, 60, 9_000_000, 9_000_020] {
            strand.add(sample(present));
        }
        let times: Vec<_> = strand.give().iter().map(|it| it.present).collect();
        let first = 500_000;
        assert_eq!(times, [0, 20, 40, 60, 80, 100].map(|at| ms(first + at)));
    }
}
