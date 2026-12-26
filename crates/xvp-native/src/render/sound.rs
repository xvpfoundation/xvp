//! Which decoded samples are heard, and when.
//!
//! The times of packets are rounded, and decoders are not exact either: some leave samples
//! out at the start, some count the time by themselves, some give nothing for the first
//! packet. So only the first packet of a recording says when it is heard. From there on, the
//! samples are counted.

use super::{
    stamp,
    tape::{Shape, Tape},
};
use crate::playback::Packet;
use std::collections::VecDeque;
use xvp_core::time::{Time, Timescale};

/// Packets in a row can state times that are this far apart. No ear hears it, but a gap of
/// that size it does.
const NEAR: Time = Time::from_millis(2);
/// The same for files that count coarsely.
const COARSE: Time = Time::from_millis(20);
/// A packet that does not say how long it lasts is not longer than this.
const LASTING: Time = Time::from_millis(500);
/// A decoder can be off by this much without having lost a packet.
const SLACK: Time = Time::from_millis(5);

/// Sound on its way from the packets to the device.
#[derive(Debug)]
pub struct Sound {
    /// How much to have ready.
    room: Time,
    /// Where the sound begins that the next tape has.
    start: Time,
    tape: Option<Tape>,
    run: Run,
}

/// A block of samples from the decoder, or what is left of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// How its samples lie in memory.
    pub shape: Shape,
    /// When it begins.
    at: Time,
    /// How many of its bytes were used.
    pub used: usize,
}

/// Packets that follow each other without a gap. The decoder has only one such run at a time.
#[derive(Debug, Default)]
struct Run {
    /// Those that are in the decoder, and the one of the last block.
    packets: VecDeque<Fed>,
    /// The last two that the decoder got.
    last: Option<Fed>,
    before: Option<Fed>,
    /// Where the first one begins that is heard.
    from: Option<Time>,
    /// Where the next sample belongs, and the packet of the last one.
    place: Option<(Time, i64)>,
    /// So much is missing at the start.
    missing: Time,
    /// Whether some of it is on the tape.
    is_joined: bool,
}

/// A packet, without its bytes.
#[derive(Clone, Copy, Debug)]
struct Fed {
    key: i64,
    present: Time,
    duration: Time,
    shown: bool,
    codec: &'static str,
    /// Times can be off by this much, and so far apart in a row.
    rounding: Time,
    tolerance: Time,
}

impl Fed {
    fn new(packet: &Packet) -> Self {
        let rounding = packet.format.track.rounding();
        Self {
            key: stamp(packet.present),
            present: packet.present,
            duration: packet.duration,
            shown: packet.shown,
            codec: packet.format.track.codec,
            rounding: Time::from_micros((2. * rounding).ceil() as i64),
            tolerance: Time::from_micros((2. * rounding) as i64).clamp(NEAR, COARSE),
        }
    }

    fn end(&self) -> Time {
        self.present + self.duration
    }

    /// Where a recording is heard from that begins with this packet, after what is on the
    /// tape. The start of the packet can be there for the decoder alone, and then the
    /// recording before it plays on until its end. One that goes on for longer than the
    /// packet has to make room.
    fn begins(&self, tape: &Tape) -> Time {
        let before = tape.end();
        let is_within = self.present + self.tolerance < before && before < self.end();
        if is_within { before } else { self.present }
    }
}

impl Sound {
    /// Nothing yet. There will be so much decoded sound, for the device to take.
    pub fn new(room: Time) -> Self {
        Self {
            room,
            start: Time::ZERO,
            tape: None,
            run: Run::default(),
        }
    }

    /// The sound that is ready. None before the first block.
    pub fn tape(&mut self) -> Option<&mut Tape> {
        self.tape.as_mut()
    }

    /// Whether the decoder can take this packet as it is. If not, tell it that this is the
    /// end, take the rest of its blocks, empty it, and call [`Self::finish`].
    pub fn follows(&self, packet: &Packet) -> bool {
        let Some(last) = &self.run.last else {
            return true;
        };
        let next = Fed::new(packet);
        let is_near = if last.duration > Time::ZERO {
            last.end().is_near(next.present, next.tolerance)
        } else {
            next.present > last.present && next.present <= last.present + LASTING
        };
        // A shorter packet than usual is the end of a recording. The ones of Vorbis and FLAC
        // can differ all the time.
        let varies = matches!(last.codec, "vorbis" | "flac");
        let usual = self.run.before.filter(|_| !varies);
        let is_short = usual.is_some_and(|before| {
            last.duration > Time::ZERO && last.duration + last.tolerance < before.duration
        });
        is_near && !is_short && !packet.fresh && (next.shown || !last.shown)
    }

    /// A packet goes to the decoder. This is the time to give it, in microseconds.
    pub fn feed(&mut self, packet: &Packet) -> i64 {
        let run = &mut self.run;
        let mut fed = Fed::new(packet);
        if let Some(last) = &run.last {
            fed.key = fed.key.max(last.key + 1);
        }
        if fed.shown && run.from.is_none() {
            let tape = self.tape.as_ref();
            run.from = Some(tape.map_or(fed.present, |tape| fed.begins(tape)));
        }
        run.before = run.last.replace(fed);
        run.packets.push_back(fed);
        fed.key
    }

    /// The decoder gave out so many bytes, with this time. Pass the block to [`Self::put`]
    /// until all of it is used.
    pub fn decoded(&mut self, key: i64, shape: Shape, bytes: usize) -> Block {
        let run = &mut self.run;
        let frames = (bytes / shape.frame()) as u64;
        let distance = |packet: &Fed| packet.key.abs_diff(key);
        while let [first, second, ..] = run.packets.make_contiguous()
            && distance(second) <= distance(first)
        {
            run.packets.pop_front();
        }
        let packet = run.packets.front();
        let at = match (run.place, packet) {
            (None, Some(packet)) => {
                run.missing = missing(packet.codec, shape.rate, frames);
                packet.present + run.missing
            }
            (Some((place, last)), Some(packet)) => {
                let slack = packet.tolerance.max(packet.duration.half()).max(SLACK);
                // A decoder that counts by itself may not know what it left out.
                let stated = [packet.present, packet.present + run.missing];
                let is_near = stated.iter().any(|at| place.is_near(*at, slack));
                // Several blocks of one packet can all have its time.
                if packet.key == last || is_near {
                    place
                } else {
                    packet.present
                }
            }
            (Some((place, _)), None) => place,
            (None, None) => self.start,
        };
        let packet = packet.map_or(key, |packet| packet.key);
        run.place = Some((at + shape.rate.time(frames), packet));
        Block { shape, at, used: 0 }
    }

    /// Whether the device had to get silence for the time of a block, because it comes only
    /// now. If nobody at this position has missed it yet, nothing is left out. Then all sound
    /// is heard so much later.
    pub fn wait(&mut self, block: &Block, here: Time) -> Option<Time> {
        let tolerance = self.run.last.map_or(NEAR, |last| last.tolerance);
        let tape = self.tape.as_mut()?;
        let until = tape.until();
        let goes_on = tape.shape() == block.shape && block.at.is_near(until, tolerance);
        let is_late = goes_on && until >= here && tape.end() > until;
        is_late
            .then(|| tape.wait())
            .filter(|late| *late > Time::ZERO)
    }

    /// Put a block on the tape. If this gives false, there was no room for all of it. Come
    /// back when the device has played something.
    pub fn put(&mut self, block: &mut Block, sound: &[u8]) -> bool {
        let Block { shape, at, used } = block;
        let size = shape.frame();
        let all = sound.len() / size * size;
        // What only the decoder needs is not heard.
        let run = &mut self.run;
        let from = run.from.or(run.last.map(|last| last.end()));
        if let Some(from) = from.filter(|from| *from > *at) {
            let frames = shape.rate.ceil(from - *at);
            let bytes = usize::try_from(frames).map_or(all, |frames| frames * size);
            let bytes = bytes.min(all - *used);
            *used += bytes;
            *at += shape.rate.time((bytes / size) as u64);
        }
        if *used == all {
            return true;
        }
        let tape = match &mut self.tape {
            Some(tape) if tape.shape() == *shape => tape,
            // This needs another device, but the last one is not done yet. If another
            // language begins here, that one can even have the sound of this time.
            Some(tape) if !tape.is_over() => {
                tape.cut(*at);
                let left = shape.rate.time(((all - *used) / size) as u64);
                return *at + left <= tape.until();
            }
            tape => {
                let start = tape.as_ref().map_or(self.start, Tape::end);
                tape.insert(Tape::new(*shape, self.room, start))
            }
        };
        if !std::mem::replace(&mut run.is_joined, true) {
            let tolerance = run.last.map_or(NEAR, |last| last.tolerance);
            if tape.end() != self.start && tape.end().is_near(*at, tolerance) {
                tape.join(*at);
            } else {
                // The end of the last recording can be longer than it should be.
                tape.cut(*at);
            }
        }
        let count = tape.put(*at, &sound[*used..all]);
        *used += count;
        *at += shape.rate.time((count / size) as u64);
        *used == all
    }

    /// The decoder has given everything that it had, and was emptied. If something follows,
    /// this is its first packet.
    pub fn finish(&mut self, next: Option<&Packet>) {
        let run = std::mem::take(&mut self.run);
        if let (Some(tape), Some(last)) = (&mut self.tape, run.last)
            && run.is_joined
            && last.duration > Time::ZERO
        {
            // A recording can end within a packet. If that says nothing of it, so little more
            // comes from the times, which are rounded.
            let is_short = |before: Fed| last.duration + last.rounding < before.duration;
            if run.before.is_some_and(is_short) || tape.end() > last.end() + last.tolerance {
                tape.cut(last.end());
            }
        }
        if let (Some(tape), Some(next)) = (&mut self.tape, next.filter(|next| next.shown)) {
            let next = Fed::new(next);
            let begins = next.begins(tape);
            if !tape.end().is_near(begins, next.tolerance) {
                tape.cut(begins);
            }
        }
    }

    /// Forget everything, as the decoder does. Only what the device has is still heard.
    pub fn flush(&mut self) {
        self.run = Run::default();
        if let Some(tape) = &mut self.tape {
            tape.cut(tape.given());
        }
    }

    /// Have more ready from now on, because it is played faster.
    pub fn fit(&mut self, room: Time) {
        self.room = self.room.max(room);
        if let Some(tape) = &mut self.tape {
            tape.fit(room);
        }
    }

    /// Nothing on the tape is heard any more. The next sound is for this position.
    pub fn begin(&mut self, at: Time) {
        self.start = at;
        if let Some(tape) = &mut self.tape {
            tape.begin(at);
        }
    }

    /// Nothing before this position is heard. The device was made to forget what it had.
    pub fn skip(&mut self, to: Time) {
        self.start = to;
        if let Some(tape) = &mut self.tape {
            tape.skip(to);
        }
    }
}

/// How much sound is missing in front of the first block of a run.
fn missing(codec: &str, rate: Timescale, frames: u64) -> Time {
    // Every block of these codecs comes out late by some samples. Some decoders leave them
    // out at the start, and state the times of the packets as if nothing were missing.
    let all = match codec {
        "mp3" if rate.get() < 32_000 => 576,
        "mp3" | "mp2" => 1152,
        "mp1" => 384,
        _ => 0,
    };
    rate.time(all.max(frames) - frames)
}

#[cfg(test)]
mod tests;
