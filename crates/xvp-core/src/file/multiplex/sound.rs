//! Cut a stream of sound into its frames, wherever the packets begin.
//!
//! Each frame begins with a few fixed bits and says how long it is. A packet states the
//! time of the first frame that begins in it, and the samples in the frames tell the others.

use super::{
    Packet, Piece, dts,
    plain::{self, Samples},
    spans::{self, Span, Spans},
    timeline::{SECOND, Stamps, Stated},
};
use crate::file::{
    Track,
    avi::frames::{self, Frame},
};
use crate::transmux::{ENOUGH_UNITS, LatmLayout, hidden_layers, read_latm};
use std::{borrow::Cow, collections::VecDeque, sync::Arc};

/// Something longer is no frame, whatever it says.
const MAX_FRAME: usize = 1 << 16;
/// A file states a time more often than after so many frames.
const MAX_WAITING: usize = 256;

/// The kinds of sound that can be read here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The same ones that AVI files have.
    Usual(frames::Kind),
    Dts,
    /// AAC in the framing of broadcasts.
    Latm,
    /// Samples as a Blu-ray disc has them.
    Bluray,
    /// Nothing but samples. The packets of a DVD say of which kind.
    Dvd(Samples),
}

impl Kind {
    /// As many bytes as it takes to know a frame.
    fn head(self) -> usize {
        match self {
            Self::Usual(_) => 8,
            Self::Dts => dts::HEAD,
            Self::Latm => 3,
            Self::Bluray => plain::HEAD,
            Self::Dvd(_) => 0,
        }
    }

    /// Read the head of a frame. None if no frame begins here. In broadcasts the frame itself
    /// tells the rest.
    fn read(self, data: &[u8]) -> Option<Frame> {
        match self {
            Self::Usual(kind) => frames::read(kind, data),
            Self::Dts => dts::read(data),
            Self::Bluray => plain::read(data),
            Self::Dvd(samples) => samples.frame(data),
            Self::Latm => {
                let &[0x56, high @ 0xe0..=0xff, low, ..] = data else {
                    return None;
                };
                let size = u32::from(high & 31) << 8 | u32::from(low);
                (size > 0).then(|| Frame {
                    codec: "aac",
                    size: size + 3,
                    ..Frame::default()
                })
            }
        }
    }

    /// Whether a stream that begins with these bytes has two frames of this kind in a row.
    pub fn fits(self, data: &[u8]) -> bool {
        let mut starts = 0..data.len().min(MAX_FRAME);
        starts.any(|at| {
            let rest = data.get(at..).unwrap_or_default();
            self.read(rest).is_some_and(|frame| {
                let behind = rest.get(frame.size as usize..).unwrap_or_default();
                let next = self.read(behind);
                next.is_some_and(|next| next.extra || next.alike == frame.alike)
            })
        })
    }
}

/// Counts samples from a time that the file states. Adding up rounded durations would add up
/// their errors, especially at 44.1 kHz.
#[derive(Clone, Copy, Debug)]
struct Clock {
    rate: u32,
    start: i64,
    count: u64,
}

impl Clock {
    fn new(rate: u32, start: i64) -> Self {
        Self {
            rate,
            start,
            count: 0,
        }
    }

    /// The time of the sample that comes next.
    fn time(&self) -> i64 {
        let rate = u64::from(self.rate.max(1));
        let ticks = (self.count * SECOND as u64 + rate / 2) / rate;
        self.start.saturating_add_unsigned(ticks)
    }
}

/// What comes of the bytes at a place.
enum Look {
    /// More has to come before anybody knows.
    Wait,
    /// No frame begins here.
    Slip,
    /// A frame of so many bytes with those that belong to it, and whether another one
    /// follows it.
    Take(usize, Frame, bool),
}

/// What a decoder has to know before its first frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    codec: &'static str,
    rate: u32,
    channels: u32,
    /// Empty where each frame says everything about itself.
    config: Vec<u8>,
}

impl Shape {
    /// Whether the same decoder reads the frames of both.
    fn suits(&self, other: &Self) -> bool {
        (self.codec, &self.config) == (other.codec, &other.config)
    }

    /// Say it in a track. None if no decoder can read such frames.
    pub fn describe(&self, track: &mut Track) -> Option<()> {
        track.codec = self.codec;
        (track.sample_rate, track.channels) = (self.rate, self.channels);
        match self.codec {
            plain::MIXED => return None,
            "aac" => {
                track.describe_aac(&self.config)?;
                track.config.clone_from(&self.config);
            }
            _ => {}
        }
        Some(())
    }
}

/// A frame of which nobody knows when it is heard, because it lies behind a hole or states a
/// time that is hard to believe. The next time in the file tells.
struct Waiting {
    packet: Packet,
    rate: u32,
    samples: u32,
}

/// See the [module](self).
pub struct Sound {
    kind: Kind,
    /// What came and belongs to no frame yet, and where it begins in the stream.
    bytes: Vec<u8>,
    from: u64,
    spans: Spans,
    stamps: Stamps,
    /// Whether the last frame ended where the next one should begin.
    sure: bool,
    clock: Option<Clock>,
    waiting: Vec<Waiting>,
    /// How far the sound reaches that was given out.
    until: Option<i64>,
    first: Option<Shape>,
    /// What the frames need that the decoder of the first one cannot read. A broadcast can
    /// change its sound when another film begins.
    other: Option<Arc<Shape>>,
    /// The first units of AAC, unless nobody has to look at them. They can hold more than
    /// they say.
    units: Option<Vec<Vec<u8>>>,
    /// What frames of broadcasts leave out if they had it before.
    layout: Option<LatmLayout>,
    ready: VecDeque<Packet>,
}

impl Sound {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            bytes: Vec::new(),
            from: 0,
            spans: Spans::default(),
            stamps: Stamps::default(),
            sure: false,
            clock: None,
            waiting: Vec::new(),
            until: None,
            first: None,
            other: None,
            units: Some(Vec::new()),
            layout: None,
            ready: VecDeque::new(),
        }
    }

    /// Know what another part of the stream has. Not every frame says it again, and frames
    /// that differ from it need another decoder.
    pub fn learn(&mut self, other: &Self) {
        (self.first, self.layout) = (other.first.clone(), other.layout.clone());
        self.units = None;
    }

    /// Take in the next piece of the stream with the times that it states.
    pub fn push(&mut self, piece: &Piece<'_>, stated: Option<Stated>) {
        if piece.torn {
            self.tear();
        }
        let from = self.from + self.bytes.len() as u64;
        if let Some(stated) = stated {
            self.stamps.push(from, stated);
        }
        self.spans.push(Span {
            from,
            at: piece.at,
            size: piece.data.len(),
            packet: None,
            run: None,
        });
        self.bytes.extend_from_slice(piece.data);
        self.cut(false);
    }

    /// Nothing follows.
    pub fn finish(&mut self) {
        self.cut(true);
        self.go_on();
    }

    /// The next frame.
    pub fn pop(&mut self) -> Option<Packet> {
        self.ready.pop_front()
    }

    /// The place in the file where the next frame begins, or can begin.
    pub fn since(&self) -> Option<u64> {
        let waiting = self.waiting.first().map(|frame| &frame.packet);
        let first = self.ready.front().or(waiting);
        let first = first.and_then(|packet| packet.parts.first());
        first.map(|part| part.offset).or(self.spans.first())
    }

    // Something is missing here, and nobody knows how much.
    fn tear(&mut self) {
        self.cut(true);
        self.from += self.bytes.len() as u64;
        self.bytes.clear();
        self.spans.clear();
        self.stamps.clear();
        self.waiting.clear();
        (self.sure, self.clock) = (false, None);
    }

    // Take all frames that are here. `last` tells that nothing follows.
    fn cut(&mut self, last: bool) {
        let mut at = 0;
        while at < self.bytes.len() {
            match self.look(at, last) {
                Look::Wait => break,
                Look::Take(size, frame, follows) if follows || self.sure => {
                    self.take(at, size, frame);
                    (at, self.sure) = (at + size, follows);
                }
                Look::Take(..) | Look::Slip => (at, self.sure) = (at + 1, false),
            }
        }
        self.bytes.drain(..at.min(self.bytes.len()));
        self.from += at as u64;
        self.spans.split(self.from);
    }

    fn look(&self, at: usize, last: bool) -> Look {
        let rest = self.bytes.get(at..).unwrap_or_default();
        let short = |bytes: &[u8]| bytes.len() < self.kind.head() && !last;
        if short(rest) {
            return Look::Wait;
        }
        let Some(frame) = self.kind.read(rest).filter(|frame| !frame.extra) else {
            return Look::Slip;
        };
        let mut size = frame.size as usize;
        while let Some(next) = rest.get(size..) {
            if short(next) {
                return Look::Wait;
            }
            match self.kind.read(next) {
                Some(more) if more.extra && size < MAX_FRAME => size += more.size as usize,
                next => {
                    let follows = next.is_some_and(|next| next.alike == frame.alike);
                    return Look::Take(size, frame, follows || size == rest.len());
                }
            }
        }
        if last || size > 2 * MAX_FRAME {
            Look::Slip
        } else {
            Look::Wait
        }
    }

    // Give out a frame that begins at a place in the bytes. None if it is of no use.
    fn take(&mut self, at: usize, size: usize, mut frame: Frame) -> Option<()> {
        let from = self.from + at as u64;
        let stated = self.stamps.take(from);
        if stated.doubt {
            self.clock = None;
        }
        let bytes = self.bytes.get(at..at + size)?;
        let mut unit = bytes.get(frame.head as usize..)?.into();
        let mut config = frame.config.map(Vec::from).unwrap_or_default();
        if self.kind == Kind::Latm {
            let (layout, inner) = read_latm(bytes)?;
            self.layout = layout.or(self.layout.take());
            let layout = self.layout.as_ref()?;
            (frame.rate, frame.samples) = (layout.rate, layout.unit);
            frame.channels = layout.channels.into();
            (unit, config) = (Cow::Owned(inner), layout.config.clone());
        }
        let shape = Shape {
            codec: frame.codec,
            rate: frame.rate,
            channels: frame.channels,
            config,
        };
        let first = self.first.get_or_insert_with(|| shape.clone());
        let usual = first.suits(&shape);
        if let Some(units) = &mut self.units
            && usual
            && units.len() < ENOUGH_UNITS
            && frame.codec == "aac"
        {
            units.push(unit.into_owned());
        }
        if !usual && self.other.as_ref().is_none_or(|other| !other.suits(&shape)) {
            self.other = Some(Arc::new(shape));
        }
        self.spans.split(from + u64::from(frame.head));
        let spans = self.spans.split(from + size as u64);
        let packet = Packet {
            parts: spans::parts(&spans),
            time: 0,
            duration: 0,
            decode: 0,
            ready: 0,
            key: true,
            open: false,
            needs: false,
            shape: self.other.clone().filter(|_| !usual),
        };
        match (self.clock, stated.moment.present) {
            (None, None) => self.wait(packet, &frame),
            (clock, stated) => {
                if let (None, Some(stated)) = (clock, stated) {
                    self.count_back(stated);
                }
                let (time, until) = self.time(&frame, stated)?;
                self.give(packet, time, until);
            }
        }
        Some(())
    }

    // Nobody knows yet when this frame is heard.
    fn wait(&mut self, packet: Packet, frame: &Frame) {
        let differs = |last: &Waiting| last.rate != frame.rate;
        if self.waiting.last().is_some_and(differs) {
            self.waiting.clear();
        }
        self.waiting.push(Waiting {
            packet,
            rate: frame.rate,
            samples: frame.samples,
        });
        if self.waiting.len() >= MAX_WAITING {
            self.go_on();
        }
    }

    // Nothing says when the frames that wait are heard, so they follow the last one.
    fn go_on(&mut self) {
        let waiting = std::mem::take(&mut self.waiting);
        if let (Some(until), Some(first)) = (self.until, waiting.first()) {
            let mut clock = Clock::new(first.rate, until);
            for Waiting {
                packet, samples, ..
            } in waiting
            {
                let time = clock.time();
                clock.count += u64::from(samples);
                self.give(packet, time, clock.time());
            }
            self.clock = Some(clock);
        }
    }

    // The frames that wait end where this one begins, and the file says when that is.
    fn count_back(&mut self, stated: i64) {
        let waiting = std::mem::take(&mut self.waiting);
        let Some(first) = waiting.first() else {
            return;
        };
        let mut clock = Clock::new(first.rate, 0);
        clock.count = waiting.iter().map(|one| u64::from(one.samples)).sum();
        for Waiting {
            packet, samples, ..
        } in waiting
        {
            let time = stated.saturating_sub(clock.time());
            clock.count -= u64::from(samples);
            let until = stated.saturating_sub(clock.time());
            if !self.is_over(time, until) {
                self.give(packet, time, until);
            }
        }
    }

    // Whether a frame was heard already. Some of the sound can be here twice.
    fn is_over(&self, time: i64, until: i64) -> bool {
        let middle = time + (until - time) / 2;
        self.until
            .is_some_and(|over| (1..SECOND).contains(&(over - middle)))
    }

    fn give(&mut self, packet: Packet, time: i64, until: i64) {
        self.until = Some(until);
        self.ready.push_back(Packet {
            time,
            duration: until.saturating_sub(time).unsigned_abs(),
            decode: time,
            ready: time,
            ..packet
        });
    }

    // When a frame begins and ends. None if it was heard already.
    fn time(&mut self, frame: &Frame, stated: Option<i64>) -> Option<(i64, i64)> {
        let mut clock = match (self.clock, stated) {
            (None, stated) => Clock::new(frame.rate, stated?),
            (Some(clock), _) if clock.rate != frame.rate => Clock::new(frame.rate, clock.time()),
            (Some(clock), _) => clock,
        };
        let lasts = i64::from(frame.samples) * SECOND / i64::from(frame.rate.max(1));
        if let Some(stated) = stated {
            // Half a frame is still an unsteady clock. More is a gap. For a DVD, FFmpeg states
            // the time of a later sample in the packet and does not say which one.
            let steady = match self.kind {
                Kind::Dvd(_) => -1..=lasts,
                _ => -lasts / 2..=lasts / 2,
            };
            let off = stated.saturating_sub(clock.time());
            if (-1..=1).contains(&off) || !steady.contains(&off) {
                clock = Clock::new(frame.rate, stated);
            }
        }
        let time = clock.time();
        clock.count += u64::from(frame.samples);
        self.clock = Some(clock);
        let until = clock.time();
        (!self.is_over(time, until)).then_some((time, until))
    }

    /// Whether more frames would tell nothing new about the track. Low rates can hide an
    /// upper band.
    pub fn is_known(&self) -> bool {
        let units = self.units.as_ref().map_or(ENOUGH_UNITS, Vec::len);
        self.first.as_ref().is_some_and(|first| {
            first.codec != "aac" || first.rate > 24_000 || units >= ENOUGH_UNITS
        })
    }

    /// Say what the frames so far tell about their track. None if there was none, or if no
    /// decoder can read them.
    pub fn describe(&self, track: &mut Track) -> Option<()> {
        let mut shape = self.first.clone()?;
        if shape.codec == "aac" {
            let units = self.units.as_deref().unwrap_or_default();
            shape.config.extend(hidden_layers(&shape.config, units));
        }
        shape.describe(track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::multiplex::tests::{BLOCK, aac, ac3, bits, mp2, pcm};
    use crate::file::multiplex::timeline::Moment;

    const AAC: Kind = Kind::Usual(frames::Kind::Aac);

    /// What a packet states about its time.
    fn at(present: i64) -> Option<Stated> {
        let moment = Moment {
            present: Some(present),
            decode: None,
        };
        Some(Stated {
            moment,
            ..Stated::default()
        })
    }

    /// Each has bytes, a time, and says whether something is missing in front of it.
    type Pieces<'a> = &'a [(&'a [u8], Option<Stated>, bool)];

    /// Feed pieces that lie apart in a file. The frames that came, and the bytes of each.
    fn follow(sound: &mut Sound, pieces: Pieces) -> Vec<(Packet, Vec<u8>)> {
        let mut file = Vec::new();
        for &(data, stated, torn) in pieces {
            file.push(b'|');
            let piece = Piece {
                stream: 0,
                at: file.len() as u64,
                data,
                stamp: None,
                rest: None,
                packet: None,
                run: None,
                torn,
            };
            file.extend(data);
            sound.push(&piece, stated);
        }
        sound.finish();
        let bytes = |packet: &Packet| {
            let parts = packet.parts.iter();
            parts
                .flat_map(|part| file[part.offset as usize..][..part.size].to_vec())
                .collect()
        };
        let packets = std::iter::from_fn(|| sound.pop());
        packets
            .map(|packet| {
                let bytes = bytes(&packet);
                (packet, bytes)
            })
            .collect()
    }

    /// The times, the durations and the bytes of the frames that came.
    fn play(sound: &mut Sound, pieces: Pieces) -> Vec<(i64, u64, Vec<u8>)> {
        let frames = follow(sound, pieces).into_iter();
        frames
            .map(|(packet, bytes)| (packet.time, packet.duration, bytes))
            .collect()
    }

    /// What a decoder has to know for each of the frames that came: the time, the codec with
    /// its rate, its channels and its configuration.
    type Needs = Vec<(i64, &'static str, u32, u32, Vec<u8>)>;

    /// The same for frames of which some may need another decoder than the first one.
    fn needs(sound: &mut Sound, pieces: Pieces) -> Needs {
        let frames = follow(sound, pieces).into_iter();
        frames
            .map(|(packet, _)| {
                let mut track = Track::new(crate::file::Kind::Audio, 90_000);
                sound.describe(&mut track);
                if let Some(shape) = &packet.shape {
                    shape.describe(&mut track);
                }
                (
                    packet.time,
                    track.codec,
                    track.sample_rate,
                    track.channels,
                    track.config,
                )
            })
            .collect()
    }

    fn times(kind: Kind, pieces: Pieces) -> Vec<i64> {
        let frames = play(&mut Sound::new(kind), pieces);
        frames.iter().map(|(time, ..)| *time).collect()
    }

    fn frames(numbers: std::ops::Range<u8>) -> Vec<u8> {
        numbers.flat_map(|number| aac(number, 100)).collect()
    }

    #[test]
    fn frames_without_a_time_end_where_the_next_one_begins() {
        let mut other = aac(9, 100);
        // This one has 44.1 kHz, and the ones before it have 48.
        other[2] = 0x50;
        let stream = [frames(0..3), other].concat();
        let start = stream.len() - 107;
        let pieces = [
            (&stream[..start], None, false),
            (&stream[start..], at(90_000), false),
        ];
        let expected = [3, 2, 1, 0].map(|count| 90_000 - count * BLOCK);
        assert_eq!(times(AAC, &pieces), expected);
        // Those before a change of the rate are lost, if nothing says when it was.
        let slow = (9..12).flat_map(|number| {
            let mut frame = aac(number, 100);
            frame[2] = 0x50;
            frame
        });
        let stream = [frames(0..3), slow.collect()].concat();
        let start = stream.len() - 107;
        let pieces = [
            (&stream[..start], None, false),
            (&stream[start..], at(90_000), false),
        ];
        assert_eq!(times(AAC, &pieces), [85_820, 87_910, 90_000]);
    }

    #[test]
    fn a_frame_is_whole_wherever_the_pieces_are_cut() {
        let sizes = 0..12_u8;
        let aac = sizes
            .clone()
            .map(|number| aac(number, 90 + 13 * usize::from(number)));
        let all: [(Kind, Vec<Vec<u8>>, usize, i64); 4] = [
            (AAC, aac.collect(), 7, BLOCK),
            (
                Kind::Usual(frames::Kind::Mpeg),
                sizes.clone().map(mp2).collect(),
                0,
                2160,
            ),
            (
                Kind::Usual(frames::Kind::Dolby),
                sizes.clone().map(ac3).collect(),
                0,
                2880,
            ),
            (Kind::Bluray, sizes.map(pcm).collect(), 4, 450),
        ];
        for (kind, frames, head, lasts) in all {
            let stream = frames.concat();
            for size in [1, 2, 7, 50, 184, 577, 5_000] {
                let mut pieces: Vec<_> = stream
                    .chunks(size)
                    .map(|piece| (piece, None, false))
                    .collect();
                pieces[0].1 = at(5_000);
                let found = play(&mut Sound::new(kind), &pieces);
                let expected = frames.iter().zip(0..).map(|(frame, index)| {
                    (5_000 + index * lasts, lasts as u64, frame[head..].to_vec())
                });
                assert!(
                    found.into_iter().eq(expected),
                    "{kind:?} in pieces of {size}"
                );
            }
        }
    }

    #[test]
    fn a_time_belongs_to_the_first_frame_that_begins_in_its_packet() {
        let stream = frames(0..3);
        let (first, second) = stream.split_at(150);
        let gap = 50_000;
        let pieces = [(first, at(1000), false), (second, at(gap), false)];
        assert_eq!(times(AAC, &pieces), [1000, 1000 + BLOCK, gap]);
        // No frame begins in the packet in the middle, so nobody has its time.
        let none = Some(Stated::default());
        let pieces = [
            (first, at(1000), false),
            (&second[..20], at(gap), false),
            (&second[20..], none, false),
        ];
        assert_eq!(times(AAC, &pieces), [1000, 1000 + BLOCK, 1000 + 2 * BLOCK]);
    }

    #[test]
    fn rounded_times_do_not_add_up() {
        let mut frame = aac(1, 100);
        // 44.1 kHz, where a frame lasts 2089.8 ticks.
        frame[2] = 0x50;
        let exact = |index: i64| (index * 1024 * 90_000 + 22_050) / 44_100;
        let mut pieces = vec![(&frame[..], None, false); 1000];
        pieces[0].1 = at(0);
        let expected = (0..1000).map(exact);
        assert!(times(AAC, &pieces).into_iter().eq(expected));
        // Others round down what they state. Their times count.
        let stated = |index: i64| index * 1024 * 90_000 / 44_100;
        for (piece, index) in pieces.iter_mut().zip(0..) {
            piece.1 = at(stated(index));
        }
        assert!(times(AAC, &pieces).into_iter().eq((0..1000).map(stated)));
    }

    #[test]
    fn an_unsteady_clock_does_not_matter_but_a_gap_does() {
        let frame = aac(1, 100);
        let play = |all: &[i64]| {
            let pieces: Vec<_> = all
                .iter()
                .map(|&time| (&frame[..], at(time), false))
                .collect();
            times(AAC, &pieces)
        };
        assert_eq!(play(&[0, 2400, 3300, 5760]), [0, 1920, 3840, 5760]);
        assert_eq!(play(&[0, 1920, 9000, 10_920]), [0, 1920, 9000, 10_920]);
    }

    #[test]
    fn a_dvd_can_state_the_time_of_a_later_sample() {
        // Each packet has 512 samples in stereo at 48 kHz, which last 960 ticks.
        let samples = Samples::read(&[0xa0, 7, 0, 4, 0, 1, 0x80]).unwrap();
        let play = |stated: &[i64]| {
            let pieces = stated.iter().map(|&time| (&[1; 2048][..], at(time), false));
            times(Kind::Dvd(samples), &pieces.collect::<Vec<_>>())
        };
        assert_eq!(play(&[0, 1900, 2300, 3800]), [0, 960, 1920, 2880]);
        // More than a packet is a gap.
        assert_eq!(play(&[0, 1930]), [0, 1930]);
        // For whoever begins in the middle, the earliest time is the best one.
        assert_eq!(play(&[700, 1260, 2500]), [700, 1260, 2220]);
    }

    #[test]
    fn frames_behind_a_hole_are_counted_back_from_the_next_time() {
        let stream = frames(0..9);
        // Half of the fourth frame is lost, and nobody knows whether that is all.
        let (first, rest) = stream.split_at(3 * 107 + 50);
        let (middle, last) = rest[30..].split_at(27 + 3 * 107);
        let pieces = [
            (first, at(0), false),
            (middle, None, true),
            (last, at(7 * BLOCK + 9_000), false),
        ];
        let later = |index: i64| index * BLOCK + 9_000;
        let expected = [0, BLOCK, 2 * BLOCK].into_iter().chain((4..9).map(later));
        assert_eq!(times(AAC, &pieces), expected.collect::<Vec<_>>());
        // Without a time at the start, the first ones are known as well.
        let pieces = [
            (&stream[..321], None, false),
            (&stream[321..], at(3 * BLOCK), false),
        ];
        assert_eq!(
            times(AAC, &pieces),
            (0..9).map(|index| index * BLOCK).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_time_that_is_hard_to_believe_does_not_count() {
        let stream = frames(0..6);
        let pieces: Vec<_> = stream.chunks(2 * 107).collect();
        let doubt = Some(Stated {
            doubt: true,
            ..Stated::default()
        });
        // The next one agrees with the first, or with the one in doubt. Either way it tells.
        for next in [4 * BLOCK, 100_000] {
            let pieces = [
                (pieces[0], at(0), false),
                (pieces[1], doubt, false),
                (pieces[2], at(next), false),
            ];
            let first = next - 2 * BLOCK;
            let expected = [0, 1].into_iter().map(|index| index * BLOCK);
            let expected = expected.chain((0..4).map(|index| first + index * BLOCK));
            assert_eq!(times(AAC, &pieces), expected.collect::<Vec<_>>());
        }
    }

    #[test]
    fn without_another_time_frames_follow_the_last_one() {
        let stream = frames(0..9);
        let (first, rest) = stream.split_at(3 * 107);
        // The fourth one is lost.
        let pieces = [(first, at(0), false), (&rest[107..], None, true)];
        let expected: Vec<_> = (0..8).map(|index| index * BLOCK).collect();
        assert_eq!(times(AAC, &pieces), expected);
        // A stream that never states another one does not go silent.
        let many = aac(1, 20).repeat(2 * MAX_WAITING);
        let pieces = [(first, at(0), false), (&many, None, true)];
        let expected = (0..3 + 2 * MAX_WAITING as i64).map(|index| index * BLOCK);
        assert!(times(AAC, &pieces).into_iter().eq(expected));
        assert!(times(AAC, &[(first, None, false)]).is_empty());
    }

    #[test]
    fn sound_that_is_there_twice_is_heard_once() {
        let stream = frames(0..3);
        let pieces = [
            (&stream[..], at(0), false),
            (&stream[107..], at(BLOCK), false),
            (&stream[..107], at(3 * BLOCK), false),
        ];
        let found = play(&mut Sound::new(AAC), &pieces);
        let expected = [&stream[..], &stream[..107]].concat();
        let expected = expected.chunks(107).zip(0..);
        let expected =
            expected.map(|(frame, index)| (index * BLOCK, BLOCK as u64, frame[7..].to_vec()));
        assert_eq!(found, expected.collect::<Vec<_>>());
    }

    #[test]
    fn frames_say_what_the_first_decoder_cannot_read() {
        let mut mono = aac(9, 100);
        mono[3] = 0x40 | mono[3] & 0x3f;
        mono[2] &= 0xfe;
        let stream = [frames(0..2), mono.repeat(2), frames(2..4)].concat();
        let mut sound = Sound::new(AAC);
        let found = needs(&mut sound, &[(&stream, at(0), false)]);
        let stereo = |turn: i64| (turn * BLOCK, "aac", 48_000, 2, vec![0x11, 0x90]);
        let single = |turn: i64| (turn * BLOCK, "aac", 48_000, 1, vec![0x11, 0x88]);
        let expected = [stereo(0), stereo(1), single(2), single(3)];
        let expected = [&expected[..], &[stereo(4), stereo(5)]].concat();
        assert_eq!(found, expected);
        // Who begins there finds out as well.
        let mut other = Sound::new(AAC);
        other.learn(&sound);
        let found = needs(&mut other, &[(&mono.repeat(2), at(0), false)]);
        assert_eq!(found, [single(0), single(1)]);
        // One alone is damage.
        let stream = [frames(0..2), mono, frames(2..4)].concat();
        let found = needs(&mut Sound::new(AAC), &[(&stream, at(0), false)]);
        assert_eq!(found, [0, 1, 2, 3].map(stereo));
    }

    #[test]
    fn another_codec_of_the_same_family_needs_another_decoder() {
        let mut enhanced = [7; 60];
        enhanced[..6].copy_from_slice(&[0x0b, 0x77, 0, 29, 0x3f, 0x80]);
        let stream = [ac3(0), ac3(1), enhanced.repeat(2)].concat();
        let kind = Kind::Usual(frames::Kind::Dolby);
        let found = needs(&mut Sound::new(kind), &[(&stream, at(0), false)]);
        let codecs: Vec<_> = found.iter().map(|frame| (frame.1, frame.3)).collect();
        assert_eq!(codecs, [("ac3", 1), ("ac3", 1), ("eac3", 6), ("eac3", 6)]);
    }

    #[test]
    fn dolby_goes_on_when_the_channels_change() {
        // Broadcasts turn from stereo to surround when a film begins. Each frame says what it
        // has, so the same decoder plays both.
        let surround = |number| {
            let mut frame = ac3(number);
            frame[6] = 0xe1;
            frame
        };
        let frames: Vec<_> = (0..3).map(ac3).chain((3..6).map(surround)).collect();
        let stream = [&frames[..], &frames[..2]].concat().concat();
        let mut sound = Sound::new(Kind::Usual(frames::Kind::Dolby));
        let found = play(&mut sound, &[(&stream, at(0), false)]);
        let expected = frames.iter().chain(&frames[..2]).zip(0..);
        let expected = expected.map(|(frame, index)| (index * 2880, 2880, frame.clone()));
        assert!(found.into_iter().eq(expected));
    }

    #[test]
    fn samples_can_change_their_rate() {
        // From 48 to 96 kHz and back.
        let mut fast = pcm(9);
        fast[2] = 0x34;
        let stream = [pcm(0), pcm(1), fast.repeat(2), pcm(2), pcm(3)].concat();
        let found = needs(&mut Sound::new(Kind::Bluray), &[(&stream, at(0), false)]);
        let slow = |time| (time, "pcm_s16be", 48_000, 2, Vec::new());
        let fast = |time| (time, "pcm_s16be", 96_000, 2, Vec::new());
        let expected = [slow(0), slow(450), fast(900), fast(1125)];
        let expected = [&expected[..], &[slow(1350), slow(1800)]].concat();
        assert_eq!(found, expected);
    }

    #[test]
    fn samples_that_nobody_can_play_as_they_are_make_no_track() {
        let mut stream = pcm(1);
        stream[2] = 0x71;
        let mut sound = Sound::new(Kind::Bluray);
        play(&mut sound, &[(&stream.repeat(3), at(0), false)]);
        assert!(sound.is_known());
        let mut track = Track::new(crate::file::Kind::Audio, 90_000);
        assert!(sound.describe(&mut track).is_none());
        assert_eq!((track.sample_rate, track.channels), (48_000, 4));
    }

    #[test]
    fn whatever_lies_between_frames_is_passed_over() {
        // Some of it looks like a frame.
        let noise = [1, 0xff, 0xf1, 0x4c, 0x80, 3, 0x1f, 0xfc, 2, 3, 0xff, 0xff];
        let stream = [&noise[..], &frames(0..2), &noise, &frames(2..5)].concat();
        let found = play(&mut Sound::new(AAC), &[(&stream, at(0), false)]);
        let first: Vec<_> = found.iter().map(|(_, _, bytes)| bytes[0]).collect();
        assert_eq!(first, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn an_extension_belongs_to_the_frame_before_it() {
        // Sound with more channels than a frame can have, at 48 kHz with six blocks each.
        let frame = |kind: u8, size: u8| {
            let mut frame = vec![7; size.into()];
            frame[..6].copy_from_slice(&[0x0b, 0x77, kind << 6, size / 2 - 1, 0x3f, 0x80]);
            frame
        };
        let both = [frame(0, 60), frame(1, 40)].concat();
        let kind = Kind::Usual(frames::Kind::Dolby);
        for size in [1, 33, 60, 100, 1000] {
            let stream = both.repeat(5);
            let mut pieces: Vec<_> = stream
                .chunks(size)
                .map(|piece| (piece, None, false))
                .collect();
            pieces[0].1 = at(0);
            let found = play(&mut Sound::new(kind), &pieces);
            let expected = (0..5).map(|index| (index * 2880, 2880, both.clone()));
            assert!(found.into_iter().eq(expected), "{size}");
        }
    }

    #[test]
    fn frames_of_broadcasts_rely_on_the_ones_before() {
        let unit = [(2, 8), (0x21, 8), (0x43, 8)];
        let framed = |fields: &[(u32, u32)]| {
            let body = bits(&[fields, &unit].concat());
            [&[0x56, 0xe0, body.len() as u8], &body[..]].concat()
        };
        let same = framed(&[(1, 1)]);
        // Low complexity at 48 kHz, in the first version of the syntax.
        let full = |channels: u32| {
            let mut full = vec![(0, 2), (1, 1), (0, 6), (0, 4), (0, 3)];
            full.extend([
                (2, 5),
                (3, 4),
                (channels, 4),
                (0, 3),
                (0, 3),
                (0xff, 8),
                (0, 2),
            ]);
            framed(&full)
        };
        let (single, full) = (full(1), full(2));
        let mut sound = Sound::new(Kind::Latm);
        let stream = [&full[..], &same, &same].concat();
        let found = play(
            &mut sound,
            &[(&same, at(0), false), (&stream, at(BLOCK), false)],
        );
        // Nobody can hear the first one.
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|(_, lasts, _)| *lasts == BLOCK as u64));
        let mut track = Track::new(crate::file::Kind::Audio, 90_000);
        sound.describe(&mut track).unwrap();
        assert_eq!((track.sample_rate, track.channels), (48_000, 2));
        assert_eq!(track.config, [0x11, 0x90]);
        // Whoever goes on from here knows the rest.
        let mut other = Sound::new(Kind::Latm);
        other.learn(&sound);
        assert_eq!(
            play(&mut other, &[(&same.repeat(2), at(0), false)]).len(),
            2
        );
        // That holds until another one comes.
        let stream = [&full[..], &same, &single, &same, &full].concat();
        let found = needs(&mut Sound::new(Kind::Latm), &[(&stream, at(0), false)]);
        let channels: Vec<_> = found.iter().map(|frame| frame.3).collect();
        assert_eq!(channels, [2, 2, 1, 1, 2]);
        assert_eq!(found[3].4, [0x11, 0x88]);
    }

    #[test]
    fn a_kind_fits_if_two_of_its_frames_follow_each_other() {
        let stream = [&[1, 2, 3][..], &frames(0..2)].concat();
        assert!(AAC.fits(&stream) && !Kind::Usual(frames::Kind::Mpeg).fits(&stream));
        assert!(!AAC.fits(&stream[..115]) && !AAC.fits(&[]));
        let stream = [mp2(1), mp2(2)].concat();
        assert!(Kind::Usual(frames::Kind::Mpeg).fits(&stream) && !AAC.fits(&stream));
    }

    #[test]
    fn a_reader_knows_where_the_next_frame_can_begin() {
        let mut sound = Sound::new(AAC);
        assert_eq!(sound.since(), None);
        let stream = frames(0..5);
        let mut push = |at_file: u64, data: &[u8], stated| {
            let piece = Piece {
                stream: 0,
                at: at_file,
                data,
                stamp: None,
                rest: None,
                packet: None,
                run: None,
                torn: false,
            };
            sound.push(&piece, stated);
            let before = sound.since();
            while sound.pop().is_some() {}
            [before, sound.since()]
        };
        // Without a time it waits.
        assert_eq!(push(1000, &stream[..120], None), [Some(1007); 2]);
        assert_eq!(push(2000, &stream[120..230], None), [Some(1007); 2]);
        assert_eq!(push(3000, &stream[230..], at(0)), [Some(1007), Some(3198)]);
    }
}
