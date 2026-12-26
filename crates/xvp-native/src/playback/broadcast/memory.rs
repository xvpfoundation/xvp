//! The last minutes of a broadcast, on a timeline of their own.
//!
//! The clock of a sender jumps, wraps around and begins anew. Whatever it does, the next
//! media lies right behind the last here, unless the sender itself leaves a gap.

use super::intake::Batch;
use crate::playback::{Lane, Packet, index};
use std::collections::VecDeque;
use xvp_core::time::Time;

/// How much to remember.
const LENGTH: Time = Time::from_millis(300_000);
pub const BYTES: u64 = 32 * 1024 * 1024;
/// While nobody plays it, this is enough. Then there is room for what comes afterwards.
pub const ENOUGH: u64 = 24 * 1024 * 1024;
/// A clock that is off by no more than this goes on.
const GOES_ON: Time = Time::from_millis(1_000);
/// A new connection can begin with media that is here already, this long at most.
const AGAIN: Time = Time::from_millis(60_000);
/// When the clock of a transport stream begins anew, in seconds.
const WRAP: f64 = 8_589_934_592. / 90_000.;
const ROUNDING: Time = Time::from_millis(2);
/// How many frames in a row have to be the same to be the same place, and how many of the
/// last ones to compare with.
const SAME: usize = 3;
const COMPARE: usize = 4096;
/// A decoder of sound gets this much before the place where it is heard.
pub const LEAD: Time = Time::from_millis(100);

/// Media that arrived together.
pub struct Chunk {
    pub from: Time,
    pub until: Time,
    bytes: u64,
    pub packets: [Vec<Packet>; 2],
}

/// Where the last media of an output ends: for the decoder, and for the viewer.
#[derive(Clone, Copy)]
struct End {
    decode: Time,
    present: Time,
}

/// See the [module](self).
#[derive(Default)]
pub struct Memory {
    chunks: VecDeque<Chunk>,
    /// How many were here before the first one.
    gone: usize,
    bytes: u64,
    ends: [Option<End>; 2],
    /// Added to the times of the sender.
    shift: Option<Time>,
    /// Whether a new connection has begun, and nothing of it is here yet.
    joins: bool,
    /// The output and the time that the last media of it began with, which was here already.
    passed: Option<(usize, Time)>,
    /// Whether the pictures wait for one that a decoder can begin with.
    blind: bool,
    /// Media that waits for more, to see where it belongs.
    waiting: Option<Batch>,
    /// The marks of the frames that are here already and come again next.
    again: VecDeque<u64>,
}

/// Something that tells one frame from another.
fn mark(packet: &Packet) -> u64 {
    let bytes = packet.data.bytes().unwrap_or_default();
    let start = 0xcbf2_9ce4_8422_2325_u64;
    bytes.iter().fold(start, |mark, byte| {
        (mark ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    })
}

impl Memory {
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Where it begins, and where the last media ends.
    pub fn start(&self) -> Time {
        let first = self.chunks.front().map(|first| first.from);
        first.unwrap_or_default().max(Time::ZERO)
    }

    pub fn end(&self) -> Time {
        let ends = self.ends.iter().flatten().map(|end| end.present);
        ends.max().unwrap_or_default()
    }

    /// Up to where there is something for every output that still gets something.
    pub fn edge(&self) -> Time {
        let end = self.end();
        let ends = self.ends.iter().flatten().map(|end| end.present);
        let alive = ends.filter(|at| *at + GOES_ON + GOES_ON > end);
        alive.min().unwrap_or_default()
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The last packet of an output.
    pub fn last(&self, lane: Lane) -> Option<&Packet> {
        let mut chunks = self.chunks.iter().rev();
        chunks.find_map(|chunk| chunk.packets[index(lane)].last())
    }

    /// Another connection begins.
    pub fn join(&mut self) {
        (self.joins, self.waiting) = (!self.is_empty(), None);
        self.passed = None;
        self.again.clear();
        self.blind = true;
    }

    /// Put media behind the last.
    pub fn add(&mut self, mut batch: Batch) {
        if batch.timed {
            self.place(&mut batch.packets);
        } else if let Some(more) = self.append(batch) {
            batch = more;
        } else {
            return;
        }
        self.store(batch.packets);
    }

    /// Put frames without a time behind the last. After a new connection, some of them can
    /// be here already.
    fn append(&mut self, batch: Batch) -> Option<Batch> {
        let mut batch = match self.waiting.take() {
            Some(mut waiting) => {
                let [_, sound] = batch.packets;
                waiting.packets[1].extend(sound);
                waiting
            }
            None => batch,
        };
        let sound = &mut batch.packets[1];
        if self.joins {
            if sound.len() < SAME {
                self.waiting = Some(batch);
                return None;
            }
            self.joins = false;
            self.again = self.known(sound);
        }
        let pairs = sound.iter().zip(&self.again);
        let again = pairs.take_while(|(new, known)| mark(new) == **known);
        let again = again.count();
        sound.drain(..again);
        self.again.drain(..again);
        if sound.is_empty() {
            return None;
        }
        self.again.clear();
        let mut at = self.end();
        for packet in sound {
            (packet.decode, packet.present) = (at, at);
            at += packet.duration;
        }
        Some(batch)
    }

    /// The marks of the last frames from the place on where these begin, if they are here
    /// already.
    fn known(&self, sound: &[Packet]) -> VecDeque<u64> {
        let last = self.chunks.iter().rev();
        let last = last.flat_map(|chunk| chunk.packets[1].iter().rev());
        let mut last: Vec<_> = last.take(COMPARE).map(mark).collect();
        last.reverse();
        let new: Vec<_> = sound.iter().map(mark).collect();
        let same = |from: &usize| {
            let known = &last[*from..];
            let known = &known[..known.len().min(new.len())];
            // Silence is the same everywhere.
            let tells = known.iter().any(|mark| *mark != known[0]);
            known.len() >= SAME && tells && new.starts_with(known)
        };
        // Of something that repeats itself, the last place loses the least.
        let from = (0..last.len()).rev().find(same);
        from.map_or_else(VecDeque::new, |from| last.split_off(from).into())
    }

    /// Whether some of these packets are here already, at the same time.
    fn has(&self, packets: &[Vec<Packet>; 2], shift: Time) -> bool {
        let is_here = |lane: usize, new: &Packet| {
            let at = new.decode + shift;
            let near = |chunk: &&Chunk| chunk.from - GOES_ON <= at && at <= chunk.until;
            let mut old = self.chunks.iter().filter(near);
            old.any(|chunk| {
                let mut old = chunk.packets[lane].iter();
                old.any(|old| old.decode.is_near(at, ROUNDING) && mark(old) == mark(new))
            })
        };
        let mut lanes = packets.iter().enumerate();
        lanes.any(|(lane, packets)| packets.iter().any(|new| is_here(lane, new)))
    }

    /// Bring media with times of its own to where it belongs.
    fn place(&mut self, packets: &mut [Vec<Packet>; 2]) {
        let mut found = self.follow(packets);
        let again = found.is_some_and(|(shift, start, end)| start + shift < end);
        // What goes on where something of it is here already needs no key picture.
        if (self.blind || self.is_empty()) && !(self.joins && again) {
            begin_with_a_picture(packets);
            found = self.follow(packets);
        }
        let Some((mut shift, start, end)) = found else {
            return;
        };
        if self.joins && start + shift > end {
            // This gap is none of the sender.
            shift = end - start;
        }
        self.shift = Some(shift);
        let lead = packets.iter().position(|packets| !packets.is_empty());
        self.passed = lead.map(|lead| (lead, start + shift));
        for (lane, packets) in packets.iter_mut().enumerate() {
            for packet in &mut *packets {
                packet.decode += shift;
                packet.present += shift;
            }
            if let Some(end) = self.ends[lane] {
                packets.retain(|packet| packet.decode >= end.decode - ROUNDING);
            }
        }
        if self.is_empty() {
            packets[1].retain(|packet| packet.present + packet.duration > Time::ZERO);
        }
    }

    /// What to add to the times of these packets, where the first of them lies, and where
    /// the last media ends. The pictures tell, if there are some.
    fn follow(&self, packets: &[Vec<Packet>; 2]) -> Option<(Time, Time, Time)> {
        let lead = packets.iter().position(|packets| !packets.is_empty())?;
        let start = packets[lead].first()?.decode;
        // Pictures that come back after a while say nothing about where the sound is by now.
        let latest = self.end();
        let mut ends = [self.ends[lead], self.ends[1 - lead]].into_iter().flatten();
        let alive = ends.find(|end| end.present + GOES_ON + GOES_ON > latest);
        let known = self.shift.zip(alive);
        let Some((shift, end)) = known else {
            let shown = packets[lead].iter().map(|packet| packet.present);
            let shift = -shown.min().unwrap_or(start);
            return Some((shift, start, start + shift));
        };
        let end = end.decode;
        let wrap = Time::from_seconds(WRAP).unwrap_or_default();
        let goes_on = |shift: &Time| {
            let offset = start + *shift - end;
            // Some senders have a clock for each connection. It can say the same again
            // about something new.
            let again = || self.joins && offset > -AGAIN && self.has(packets, *shift);
            offset < GOES_ON && (offset > -GOES_ON || again())
        };
        let known = [shift, shift + wrap].into_iter().find(goes_on);
        // A clock can go round in circles. Only the first round of a connection repeats what
        // is here, and all others are new, or nothing would ever come again.
        let is_later = |shift: Time| {
            let is_after = |(lane, at)| lane != lead || start + shift > at;
            self.passed.is_none_or(is_after)
        };
        let known =
            known.filter(|shift| self.is_more(packets, *shift) || self.joins && is_later(*shift));
        Some((known.unwrap_or(end - start), start, end))
    }

    /// Whether some of these packets lie behind the last ones.
    fn is_more(&self, packets: &[Vec<Packet>; 2], shift: Time) -> bool {
        let mut lanes = packets.iter().zip(self.ends);
        lanes.any(|(packets, end)| {
            let is_new =
                |new: &Packet| end.is_none_or(|end| new.decode + shift >= end.decode - ROUNDING);
            packets.iter().any(is_new)
        })
    }

    fn store(&mut self, packets: [Vec<Packet>; 2]) {
        let all = || packets.iter().flatten();
        let Some(from) = all().map(|packet| packet.present).min() else {
            return;
        };
        (self.joins, self.blind) = (false, false);
        let end = |packet: &Packet| packet.present + packet.duration;
        let until = all().map(end).max().unwrap_or(from);
        let bytes = all().map(|packet| packet.data.size as u64).sum();
        for (lane, packets) in packets.iter().enumerate() {
            if let Some(last) = packets.last() {
                let present = packets.iter().map(end).max().unwrap_or(until);
                self.ends[lane] = Some(End {
                    decode: last.decode + last.duration,
                    present: present.max(self.ends[lane].map_or(present, |end| end.present)),
                });
            }
        }
        self.bytes += bytes;
        self.chunks.push_back(Chunk {
            from,
            until,
            bytes,
            packets,
        });
    }

    /// Forget what is too long ago, or more than that if it takes more bytes than these. What
    /// is still to be shown at a position stays.
    pub fn trim(&mut self, position: Time, most: u64) {
        while let Some(first) = self.chunks.front()
            && (self.bytes > most || self.end() - first.until > LENGTH)
            && first.until < position - GOES_ON
        {
            self.bytes -= first.bytes;
            self.gone += 1;
            self.chunks.pop_front();
        }
    }

    /// Whether somebody who paused at a position needs no more.
    pub fn is_enough(&self, position: Time) -> bool {
        self.end() - position >= LENGTH || self.bytes > ENOUGH
    }

    /// The chunk with a number, counted from the first one that ever was.
    pub fn chunk(&self, number: usize) -> Option<&Chunk> {
        self.chunks.get(number.checked_sub(self.gone)?)
    }

    /// Where to begin for a viewer at a position: the number of the first chunk, and when
    /// the decoder gets the first picture.
    pub fn find(&self, position: Time) -> (usize, Option<Time>) {
        let chunks = || self.chunks.iter().enumerate();
        let keys = || {
            chunks().flat_map(|(at, chunk)| {
                let keys = chunk.packets[0].iter().filter(|packet| packet.key);
                keys.map(move |key| (at, key))
            })
        };
        let is_before = |(_, key): &(usize, &Packet)| key.present <= position + ROUNDING;
        let key = keys()
            .take_while(is_before)
            .last()
            .or_else(|| keys().next());
        let sound = chunks().find(|(_, chunk)| chunk.until > position - LEAD);
        let sound = sound.map(|(at, _)| at);
        let first = key.map(|(at, _)| at).into_iter().chain(sound).min();
        let first = first.unwrap_or(self.chunks.len());
        (self.gone + first, key.map(|(_, key)| key.decode))
    }
}

/// A viewer sees nothing before the first picture that needs no other, so the sound before
/// it does not count.
fn begin_with_a_picture(packets: &mut [Vec<Packet>; 2]) {
    let [pictures, sound] = packets;
    if pictures.is_empty() {
        return;
    }
    let key = pictures.iter().position(|packet| packet.key);
    pictures.drain(..key.unwrap_or(pictures.len()));
    if let Some(first) = pictures.first_mut() {
        first.fresh = true;
        let from = first.present;
        sound.retain(|packet| packet.present + packet.duration > from);
    } else {
        sound.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{Piece, testing};
    use std::sync::Arc;

    /// A second of media that takes so many bytes.
    fn second(size: usize) -> Batch {
        let packet = Packet {
            format: testing::format(1, Lane::Sound),
            data: Piece {
                whole: Arc::default(),
                offset: 0,
                size,
            },
            decode: Time::ZERO,
            present: Time::ZERO,
            duration: Time::from_millis(1_000),
            key: true,
            shown: true,
            fresh: false,
            at_once: false,
        };
        Batch {
            packets: [Vec::new(), vec![packet]],
            timed: false,
        }
    }

    #[test]
    fn it_keeps_five_minutes_or_as_much_as_fits() {
        // A radio station, and television with 40 megabits per second.
        for (size, seconds) in [(16_000, 300), (5_000_000, 6)] {
            let mut memory = Memory::default();
            for number in 0..4_000 {
                memory.add(second(size));
                memory.trim(Time::from_millis(number * 1_000), BYTES);
                assert!(memory.bytes() <= BYTES);
            }
            let kept = (memory.end() - memory.start()).as_seconds();
            assert!((kept - f64::from(seconds)).abs() < 1.5, "{kept}");
        }
    }

    /// Frames of sound without a time, in batches of so many.
    fn sound(numbers: std::ops::Range<u32>, count: usize) -> Vec<Batch> {
        let packet = |number: u32| Packet {
            data: Piece {
                whole: Arc::new(number.to_be_bytes().repeat(8)),
                offset: 0,
                size: 32,
            },
            duration: Time::from_millis(24),
            ..second(0).packets[1][0].clone()
        };
        let all: Vec<_> = numbers.map(packet).collect();
        let batch = |packets: &[Packet]| Batch {
            packets: [Vec::new(), packets.to_vec()],
            timed: false,
        };
        all.chunks(count).map(batch).collect()
    }

    #[test]
    fn a_new_connection_goes_on_with_the_next_frame_however_its_bytes_come() {
        for count in 1..8 {
            for again in [0, 3, 4, 7, 50, 100] {
                let mut memory = Memory::default();
                for batch in sound(0..100, 100) {
                    memory.add(batch);
                }
                memory.join();
                for batch in sound(100 - again..200, count) {
                    memory.add(batch);
                }
                let packets = memory.chunks.iter().flat_map(|chunk| &chunk.packets[1]);
                let marks: Vec<_> = packets
                    .map(|packet| packet.data.bytes().unwrap()[3])
                    .collect();
                assert!(
                    marks.iter().copied().eq(0..200),
                    "{count} {again} {marks:?}"
                );
            }
        }
    }

    #[test]
    fn a_clock_that_goes_round_in_circles_never_stops_the_media() {
        // Batches of 0.4 seconds, and this many of them until the clock begins anew.
        for circle in [1, 2, 5, 12] {
            let batch = |number: u32| {
                let at = Time::from_millis(i64::from(number % circle) * 400);
                let frame = |frame: u32| Packet {
                    decode: at + Time::from_millis(i64::from(frame) * 40),
                    present: at + Time::from_millis(i64::from(frame) * 40),
                    duration: Time::from_millis(40),
                    ..sound(
                        number % circle * 10 + frame..number % circle * 10 + frame + 1,
                        1,
                    )[0]
                    .packets[1][0]
                        .clone()
                };
                Batch {
                    packets: [Vec::new(), (0..10).map(frame).collect()],
                    timed: true,
                }
            };
            for broken in 1..2 * circle + 2 {
                for again in 0..circle.min(broken) {
                    let mut memory = Memory::default();
                    (0..broken).for_each(|number| memory.add(batch(number)));
                    memory.join();
                    let before = memory.end();
                    let from = broken - again;
                    (from..from + 40).for_each(|number| memory.add(batch(number)));
                    let grown = (memory.end() - before).as_seconds();
                    let least = f64::from(40 - 2 * circle) * 0.4;
                    assert!(grown > least - 0.01, "{circle} {broken} {again} {grown}");
                }
            }
        }
    }

    #[test]
    fn whoever_paused_loses_nothing_and_needs_no_more_than_fits() {
        let mut memory = Memory::default();
        let paused = Time::from_millis(2_000);
        while !memory.is_enough(paused) {
            memory.add(second(1_000_000));
            memory.trim(paused, ENOUGH);
        }
        assert!(memory.start() <= paused);
        assert!(memory.bytes() <= BYTES);
    }
}
