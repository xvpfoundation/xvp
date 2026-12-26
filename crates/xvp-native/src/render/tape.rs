//! Decoded sound that nobody has heard yet.
//!
//! A sound device takes some tenths of a second at a time, and plays them later. Until then
//! they stay on the tape. So if the device goes away, the next one goes on where it stopped,
//! and nobody has to decode anything again.

use std::collections::VecDeque;
use xvp_core::time::{Time, Timescale};

/// What one sample is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// A whole number of 16 bits.
    Short,
    /// A number of 32 bits with decimals, from -1 to 1.
    Float,
}

/// How sound lies in memory: one frame after the other, with a sample for each channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Frames in a second.
    pub rate: Timescale,
    /// Samples in a frame.
    pub channels: u32,
    /// Which speakers they are for, in the numbers of the platform.
    pub speakers: u32,
    /// What a sample is.
    pub depth: Depth,
}

impl Shape {
    /// Bytes in a frame.
    pub const fn frame(&self) -> usize {
        let sample = match self.depth {
            Depth::Short => 2,
            Depth::Float => 4,
        };
        self.channels as usize * sample
    }
}

/// From this frame on, the times are these.
#[derive(Clone, Copy, Debug)]
struct Mark {
    frame: u64,
    time: Time,
}

/// Sound in a row, without a gap. Frames are counted from its beginning.
#[derive(Debug)]
pub struct Tape {
    shape: Shape,
    /// The end of it goes on at its beginning.
    bytes: Box<[u8]>,
    /// Everything before this is over, and its memory is free.
    over: u64,
    /// The device has everything before this.
    given: u64,
    /// So much is there.
    end: u64,
    /// What comes behind this is only silence, because no sound was there in time.
    until: u64,
    /// The first frame that the device got since it was empty.
    first: u64,
    /// The first one is at or before what is over.
    marks: VecDeque<Mark>,
}

impl Tape {
    /// An empty tape that has room for this much, and begins at a position.
    pub fn new(shape: Shape, room: Time, at: Time) -> Self {
        let frames = usize::try_from(shape.rate.ceil(room)).unwrap_or(0).max(1);
        Self {
            shape,
            bytes: vec![0; frames * shape.frame()].into(),
            over: 0,
            given: 0,
            end: 0,
            until: 0,
            first: 0,
            marks: [Mark { frame: 0, time: at }].into(),
        }
    }

    /// How the sound lies in memory.
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// The memory of the tape. It stays where it is, unless the tape has to grow.
    pub fn memory(&self) -> &[u8] {
        &self.bytes
    }

    /// Make sure that there is room for this much.
    pub fn fit(&mut self, room: Time) {
        let size = self.shape.frame();
        let frames = usize::try_from(self.shape.rate.ceil(room)).unwrap_or(0);
        if frames * size <= self.bytes.len() {
            return;
        }
        let mut bytes = vec![0; frames * size].into_boxed_slice();
        let mut frame = self.over;
        while frame < self.end {
            let (from, count) = self.stretch(frame, self.end - frame);
            let to = (frame % frames as u64) as usize * size;
            let count = count.min(bytes.len() - to);
            bytes[to..to + count].copy_from_slice(&self.bytes[from..from + count]);
            frame += (count / size) as u64;
        }
        self.bytes = bytes;
    }

    /// Forget everything, and begin at another position.
    pub fn begin(&mut self, at: Time) {
        (self.over, self.given, self.end) = (0, 0, 0);
        (self.until, self.first) = (0, 0);
        self.marks.clear();
        self.marks.push_back(Mark { frame: 0, time: at });
    }

    /// Where the tape ends.
    pub fn end(&self) -> Time {
        self.time(self.end)
    }

    /// Where the sound on it ends. Only what [`Self::rest`] has added comes behind that.
    pub fn until(&self) -> Time {
        self.time(self.until)
    }

    /// How much the device can still get.
    pub fn waiting(&self) -> Time {
        self.shape.rate.time(self.end - self.given)
    }

    /// Where the sound ends that the device has.
    pub fn given(&self) -> Time {
        self.time(self.given)
    }

    /// Whether everything on the tape is over.
    pub fn is_over(&self) -> bool {
        self.over == self.end
    }

    /// What comes next goes on right here, although its times begin at this one. A file
    /// rounds its times, and a gap of a few samples would be a click.
    pub fn join(&mut self, at: Time) {
        while self.marks.back().is_some_and(|mark| mark.frame == self.end) {
            self.marks.pop_back();
        }
        let frame = self.end;
        self.marks.push_back(Mark { frame, time: at });
    }

    /// Add sound that begins at a time. A gap before it is filled with silence, and what is
    /// there already is left out. This tells how many bytes it used. If there is more, come
    /// back with the rest once the tape has room.
    pub fn put(&mut self, at: Time, sound: &[u8]) -> usize {
        let size = self.shape.frame();
        let gap = self.count(at - self.end());
        if gap > 0 {
            let silence = gap.unsigned_abs().min(self.room());
            self.fill(silence, |out| out.fill(0));
            if silence < gap.unsigned_abs() {
                return 0;
            }
        }
        let all = sound.len() / size;
        let known = usize::try_from(-gap.min(0)).unwrap_or(all).min(all);
        let mut rest = &sound[known * size..all * size];
        let new = u64::try_from(all - known).unwrap_or(0).min(self.room());
        self.fill(new, |out| {
            let (now, later) = rest.split_at(out.len());
            out.copy_from_slice(now);
            rest = later;
        });
        all * size - rest.len()
    }

    /// Add silence, because the device needs something. Sound that belongs there but comes
    /// later is left out.
    pub fn rest(&mut self, length: Time) {
        let frames = u64::try_from(self.shape.rate.ceil(length)).unwrap_or(0);
        let until = self.until;
        self.fill(frames.min(self.room()), |out| out.fill(0));
        self.until = until;
    }

    /// The sound that belongs behind the end is there now, but the device has got silence for
    /// its time. It takes the place of what the device does not have yet. Everything else is
    /// heard that much later than its times said, so they change. This tells by how much.
    pub fn wait(&mut self) -> Time {
        self.end = self.until.max(self.given);
        let late = self.shape.rate.time(self.end - self.until);
        for mark in &mut self.marks {
            mark.time -= late;
        }
        self.until = self.end;
        late
    }

    /// Take back everything from a time on, unless the device has it.
    pub fn cut(&mut self, to: Time) {
        let over = self.count(self.end() - to);
        let over = u64::try_from(over).unwrap_or(0);
        self.end = self.end.saturating_sub(over).max(self.given);
        self.until = self.until.min(self.end);
        while self.marks.len() > 1 && self.marks.back().is_some_and(|m| m.frame > self.end) {
            self.marks.pop_back();
        }
    }

    /// The device was made to forget what it had, or there is a new one. It goes on with
    /// this position, and everything before it is over. The silence at the end is taken back,
    /// because the sound that belongs there can still come.
    pub fn skip(&mut self, to: Time) {
        let until = self.until();
        if to >= until || self.over > self.until {
            return self.begin(to.max(until));
        }
        self.end = self.until;
        self.given = self.frame(to);
        self.first = self.given;
        self.forget(self.given);
    }

    /// Everything before a position is over, and nobody wants to hear it any more. What the
    /// device says must not decide that, because it can be wrong.
    pub fn release(&mut self, to: Time) {
        let frame = if to >= self.end() {
            self.end
        } else {
            self.frame(to)
        };
        self.forget(frame.min(self.given));
    }

    /// Where in the memory the next bytes for the device lie, if it should have everything
    /// up to a time. There can be more behind them.
    pub fn next(&self, until: Time) -> std::ops::Range<usize> {
        let wanted = u64::try_from(self.count(until - self.given())).unwrap_or(0);
        let (start, count) = self.stretch(self.given, wanted.min(self.end - self.given));
        start..start + count
    }

    /// The device took this many bytes of [`Self::next`].
    pub fn gave(&mut self, bytes: usize) {
        let frames = (bytes / self.shape.frame()) as u64;
        self.given = (self.given + frames).min(self.end);
    }

    /// The device has played so many frames since it was empty. This is the time of the
    /// next one. None if it never got so many.
    pub fn heard(&self, frames: u64) -> Option<Time> {
        let frame = self.first.checked_add(frames)?;
        (frame <= self.given).then(|| self.time(frame))
    }

    fn forget(&mut self, frame: u64) {
        self.over = self.over.max(frame);
        let is_past = |mark: &Mark| mark.frame <= self.over;
        while self.marks.get(1).is_some_and(is_past) {
            self.marks.pop_front();
        }
    }

    /// How many frames last this long. Times lie next to a frame, and not always on it.
    fn count(&self, time: Time) -> i64 {
        self.shape.rate.floor(time + self.shape.rate.time(1).half())
    }

    /// The first frame that is not before a time.
    fn frame(&self, time: Time) -> u64 {
        let next = self.marks.iter().take_while(|mark| mark.time <= time);
        let next = next.count();
        let until = self.marks.get(next).map_or(self.end, |mark| mark.frame);
        let mark = next.checked_sub(1).and_then(|last| self.marks.get(last));
        let frame = mark.map_or(0, |mark| {
            let distance = u64::try_from(self.count(time - mark.time));
            mark.frame + distance.unwrap_or(0)
        });
        frame.min(until).max(self.over)
    }

    fn time(&self, frame: u64) -> Time {
        let marks = self.marks.iter().rev();
        let mark = marks.clone().find(|mark| mark.frame <= frame);
        let mark = mark.or(self.marks.front());
        mark.map_or(Time::ZERO, |mark| {
            mark.time + self.shape.rate.time(frame.saturating_sub(mark.frame))
        })
    }

    /// Frames that still fit.
    fn room(&self) -> u64 {
        let all = self.bytes.len() / self.shape.frame();
        all as u64 - (self.end - self.over)
    }

    /// Where frames lie in the memory, up to the end of it. In bytes.
    fn stretch(&self, frame: u64, count: u64) -> (usize, usize) {
        let size = self.shape.frame();
        let all = self.bytes.len() / size;
        let start = (frame % all as u64) as usize;
        let count = usize::try_from(count).unwrap_or(all).min(all - start);
        (start * size, count * size)
    }

    /// Add frames, for which there is room.
    fn fill(&mut self, mut frames: u64, mut write: impl FnMut(&mut [u8])) {
        while frames > 0 {
            let (start, count) = self.stretch(self.end, frames);
            write(&mut self.bytes[start..start + count]);
            let count = (count / self.shape.frame()) as u64;
            self.end += count;
            frames -= count;
            self.until = self.end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: Timescale = Timescale::new(48_000).unwrap();
    const SHAPE: Shape = Shape {
        rate: RATE,
        channels: 2,
        speakers: 3,
        depth: Depth::Short,
    };

    fn ms(milliseconds: i64) -> Time {
        Time::from_millis(milliseconds)
    }

    /// Frames that say where they belong. Silence is zero, so they begin with one.
    fn sound(from: i64, count: i64) -> Vec<u8> {
        let frames = from..from + count;
        let frames = frames.map(|frame| u32::try_from(frame + 1).unwrap());
        frames.flat_map(u32::to_le_bytes).collect()
    }

    /// A device that takes all it can get.
    fn give(tape: &mut Tape) -> Vec<u32> {
        let mut all = Vec::new();
        loop {
            let next = tape.next(Time::MAX);
            if next.is_empty() {
                break;
            }
            let (frames, _) = tape.memory()[next.clone()].as_chunks::<4>();
            all.extend(frames.iter().copied().map(u32::from_le_bytes));
            tape.gave(next.len());
        }
        all
    }

    fn numbers(from: u32, until: u32) -> Vec<u32> {
        (from + 1..until + 1).collect()
    }

    #[test]
    fn sound_comes_out_as_it_went_in() {
        let mut tape = Tape::new(SHAPE, ms(10), ms(0));
        let (mut at, mut heard, mut got) = (0, 0u64, Vec::new());
        // Parts of all sizes, through many turns of the memory.
        for n in 0..500 {
            let count = 1 + n * 37 % 300;
            let part = sound(at, count);
            let used = tape.put(RATE.time(at), &part);
            assert_eq!(used % 4, 0);
            at += used as i64 / 4;
            got.extend(give(&mut tape));
            // The device plays some of it.
            heard += (got.len() as u64 - heard) / 2;
            assert_eq!(tape.heard(heard), Some(RATE.time(heard)));
            tape.release(RATE.time(heard));
            assert_eq!(tape.given(), RATE.time(got.len() as u64));
        }
        assert!(at > 5000, "{at}");
        assert_eq!(got, numbers(0, at as u32));
        assert_eq!(tape.end(), RATE.time(at));
        assert_eq!(tape.waiting(), Time::ZERO);
    }

    #[test]
    fn a_full_tape_takes_no_more_until_something_was_heard() {
        let mut tape = Tape::new(SHAPE, ms(10), ms(0));
        assert_eq!(tape.put(ms(0), &sound(0, 700)), 480 * 4);
        assert_eq!(tape.put(ms(10), &sound(480, 220)), 0);
        assert_eq!(give(&mut tape).len(), 480);
        // The device has it, but it can still go away.
        assert_eq!(tape.put(ms(10), &sound(480, 220)), 0);
        tape.release(RATE.time(100));
        assert_eq!(tape.put(ms(10), &sound(480, 220)), 400);
        // Half a frame is none.
        assert_eq!(tape.put(tape.end(), &[1, 2, 3]), 0);
    }

    #[test]
    fn gaps_become_silence_and_nothing_is_heard_twice() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(20));
        // The first 5 ms come before the beginning, and 5 ms are missing behind it.
        assert_eq!(tape.put(ms(15), &sound(720, 480)), 480 * 4);
        assert_eq!(tape.end(), ms(25));
        assert_eq!(tape.put(ms(30), &sound(1440, 480)), 480 * 4);
        // This was there already.
        assert_eq!(tape.put(ms(32), &sound(1536, 96)), 96 * 4);
        assert_eq!(tape.put(ms(35), &sound(1680, 480)), 480 * 4);
        let mut wanted = numbers(960, 1200);
        wanted.extend([0; 240]);
        wanted.extend(numbers(1440, 2160));
        assert_eq!(give(&mut tape), wanted);
        assert_eq!(tape.heard(480), Some(ms(30)));
    }

    #[test]
    fn sound_that_comes_too_late_makes_room_for_silence() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 480));
        tape.rest(ms(20));
        assert_eq!(tape.end(), ms(30));
        tape.put(ms(10), &sound(480, 1440));
        let mut wanted = numbers(0, 480);
        wanted.extend([0; 960]);
        wanted.extend(numbers(1440, 1920));
        assert_eq!(give(&mut tape), wanted);
        // There is never more than fits.
        tape.rest(ms(1000));
        assert_eq!(tape.end(), ms(100));
    }

    #[test]
    fn silence_is_taken_back_but_the_gaps_of_a_film_are_not() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(5), &sound(240, 240));
        tape.rest(ms(30));
        assert_eq!((tape.until(), tape.end()), (ms(10), ms(40)));
        // The device had a bit of the silence when it was stopped.
        tape.gave(RATE.floor(ms(15)) as usize * SHAPE.frame());
        tape.skip(ms(3));
        assert_eq!((tape.given(), tape.end()), (ms(3), ms(10)));
        // The sound that was late is heard now.
        assert_eq!(tape.put(ms(10), &sound(480, 48)), 48 * 4);
        let given = give(&mut tape);
        assert_eq!(given[..96], [0; 96]);
        assert_eq!(given[96..], numbers(240, 528));
        assert_eq!(tape.until(), ms(11));
    }

    #[test]
    fn sound_can_wait_for_the_silence_that_took_its_place() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 480));
        tape.rest(ms(20));
        // The device has 5 ms of the silence by now.
        tape.gave(720 * SHAPE.frame());
        assert_eq!(tape.wait(), ms(5));
        assert_eq!((tape.given(), tape.end()), (ms(10), ms(10)));
        assert_eq!(tape.put(ms(10), &sound(480, 480)), 480 * 4);
        assert_eq!(give(&mut tape), numbers(480, 960));
        // All of it is heard so much later.
        assert_eq!(tape.heard(720), Some(ms(10)));
        assert_eq!(tape.heard(1200), Some(ms(20)));
        assert_eq!(tape.wait(), ms(0));
    }

    #[test]
    fn a_long_gap_is_filled_bit_by_bit() {
        let mut tape = Tape::new(SHAPE, ms(10), ms(0));
        let part = sound(4800, 48);
        let mut got = Vec::new();
        let mut rounds = 0;
        while tape.put(ms(100), &part) == 0 {
            got.extend(give(&mut tape));
            tape.release(RATE.time(got.len() as u64));
            assert!(tape.is_over());
            rounds += 1;
        }
        got.extend(give(&mut tape));
        assert_eq!((rounds, got.len()), (10, 4848));
        assert!(got[..4800].iter().all(|&frame| frame == 0));
        assert_eq!(got[4800..], numbers(4800, 4848));
    }

    #[test]
    fn times_that_were_rounded_are_right_again_later() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 480));
        // The next recording says 11 ms, and follows without a gap.
        tape.join(ms(11));
        tape.put(ms(11), &sound(480, 480));
        assert_eq!(give(&mut tape), numbers(0, 960));
        assert_eq!(tape.end(), ms(21));
        assert_eq!(tape.heard(240), Some(ms(5)));
        assert_eq!(tape.heard(479), Some(RATE.time(479)));
        assert_eq!(tape.heard(480), Some(ms(11)));
        assert_eq!(tape.heard(720), Some(ms(16)));
        assert_eq!(tape.heard(960), Some(ms(21)));
        // More than there is cannot have been heard.
        assert_eq!(tape.heard(961), None);
        // The time between both belongs to the second one.
        tape.release(Time::from_micros(10_500));
        assert_eq!(tape.over, 480);
        tape.release(ms(16));
        assert_eq!(tape.over, 720);
        // Nothing comes back.
        tape.release(ms(2));
        assert_eq!(tape.over, 720);
        assert_eq!(tape.heard(720), Some(ms(16)));
    }

    #[test]
    fn what_the_device_did_not_get_is_never_over() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 960));
        tape.gave(480 * 4);
        tape.release(ms(50));
        assert!(!tape.is_over());
        assert_eq!(give(&mut tape), numbers(480, 960));
        tape.release(ms(50));
        assert!(tape.is_over());
    }

    #[test]
    fn the_end_can_be_taken_back_until_the_device_has_it() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 960));
        tape.cut(ms(15));
        assert_eq!(tape.end(), ms(15));
        tape.cut(ms(40));
        assert_eq!(tape.end(), ms(15));
        assert_eq!(give(&mut tape), numbers(0, 720));
        tape.put(ms(15), &sound(720, 240));
        tape.join(ms(21));
        tape.put(ms(21), &sound(1000, 48));
        tape.cut(ms(3));
        assert_eq!(tape.end(), ms(15));
        assert!(tape.next(Time::MAX).is_empty());
    }

    #[test]
    fn a_device_gets_only_as_much_as_it_should() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 4800));
        assert_eq!(tape.next(ms(30)), 0..30 * 48 * 4);
        tape.gave(20 * 48 * 4);
        assert_eq!(tape.next(ms(30)).len(), 10 * 48 * 4);
        assert!(tape.next(ms(20)).is_empty());
        assert!(tape.next(ms(5)).is_empty());
    }

    #[test]
    fn a_tape_can_grow_without_losing_anything() {
        let mut tape = Tape::new(SHAPE, ms(10), ms(0));
        tape.put(ms(0), &sound(0, 480));
        tape.gave(300 * 4);
        tape.release(RATE.time(200));
        // This part lies at the beginning of the memory.
        assert_eq!(tape.put(ms(10), &sound(480, 400)), 200 * 4);
        tape.fit(ms(5));
        assert_eq!(tape.memory().len(), 480 * 4);
        tape.fit(ms(15));
        assert_eq!(tape.memory().len(), 720 * 4);
        assert_eq!(tape.put(tape.end(), &sound(680, 400)), 240 * 4);
        assert_eq!(give(&mut tape), numbers(300, 920));
        tape.skip(RATE.time(200));
        assert_eq!(give(&mut tape), numbers(200, 920));
    }

    #[test]
    fn a_new_device_goes_on_where_the_old_one_stopped() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 2400));
        give(&mut tape);
        tape.release(RATE.time(1000));
        tape.skip(RATE.time(1200));
        assert_eq!(give(&mut tape), numbers(1200, 2400));
        // It counts from its own beginning.
        assert_eq!(tape.heard(0), Some(RATE.time(1200)));
        assert_eq!(tape.heard(500), Some(RATE.time(1700)));
        // What is over is over.
        tape.skip(ms(3));
        assert_eq!(give(&mut tape), numbers(1200, 2400));
    }

    #[test]
    fn a_skip_goes_on_with_what_is_there() {
        let mut tape = Tape::new(SHAPE, ms(100), ms(0));
        tape.put(ms(0), &sound(0, 480));
        // There is a hole until 40 ms.
        tape.put(ms(40), &sound(1920, 480));
        give(&mut tape);
        tape.release(ms(2));
        tape.skip(ms(40));
        assert_eq!(give(&mut tape), numbers(1920, 2400));
        assert_eq!(tape.heard(48), Some(ms(41)));
        // Nothing is there yet.
        tape.skip(ms(70));
        assert_eq!((tape.end(), tape.waiting()), (ms(70), Time::ZERO));
        tape.put(ms(65), &sound(3120, 480));
        assert_eq!(give(&mut tape), numbers(3360, 3600));
    }
}
