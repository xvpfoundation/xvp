//! Devices that exist only in tests. They have the habits of the real ones.

pub mod network;
pub mod theater;

use super::{Decoder, Depth, Device, Fault, Instant, Join, Latency, Made, Picture, Samples, Shape};
use crate::playback::{Format, Packet, testing::Dice};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ops::{Range, RangeInclusive},
    rc::{Rc, Weak},
    time::Duration,
};
use xvp_core::time::{Time, Timescale};

/// Frames in a millisecond. It is not many, so that a test can play for hours.
pub const MILLI: usize = 8;
pub const RATE: Timescale = Timescale::new(1000 * MILLI as u32).unwrap();
pub const STEREO: Shape = Shape {
    rate: RATE,
    channels: 2,
    speakers: 3,
    depth: Depth::Short,
};

pub fn ms(milliseconds: i64) -> Time {
    Time::from_millis(milliseconds)
}

/// The seeds of a random test. `XVP_SEED` has others, like `7` or `100-900`. If one fails,
/// the last one that this has printed is the one.
pub fn seeds(usual: RangeInclusive<u64>) -> impl Iterator<Item = u64> {
    let wanted = std::env::var("XVP_SEED").ok();
    let wanted = wanted.and_then(|wanted| {
        let (first, last) = wanted.split_once('-').unwrap_or((&wanted, &wanted));
        Some(first.parse().ok()?..=last.parse().ok()?)
    });
    wanted
        .unwrap_or(usual)
        .inspect(|seed| println!("seed {seed}"))
}

pub fn millis(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

/// How a sound device of these tests behaves.
#[derive(Clone, Debug)]
pub struct Manner {
    /// From the mixer to the ear.
    pub latency: Duration,
    /// What is expected of it.
    pub promise: Latency,
    /// It counts this much faster than it should, in millionths.
    pub drift: i64,
    /// It begins only when it has this much.
    pub threshold: Duration,
    /// It has room for this much.
    pub capacity: Duration,
    /// After it was emptied, it takes nothing for this long.
    pub pause: Duration,
    /// It cannot play faster than this.
    pub limit: f64,
    /// It takes sound, and never plays.
    pub is_stuck: bool,
    /// It never tells what is heard.
    pub is_mute: bool,
}

impl Manner {
    /// One with this latency. Of half of them, nobody knows it.
    pub fn any(dice: &mut Dice) -> Self {
        let latency = millis(5 + dice.roll(400));
        let known = (dice.roll(2) == 0).then_some(latency + millis(10));
        Self {
            latency,
            promise: Latency {
                guess: millis(60),
                known,
            },
            ..Self::default()
        }
    }
}

impl Default for Manner {
    fn default() -> Self {
        Self {
            latency: millis(50),
            promise: Latency {
                guess: millis(60),
                known: Some(millis(60)),
            },
            drift: 0,
            threshold: millis(50),
            capacity: millis(500),
            pause: millis(10),
            limit: 8.,
            is_stuck: false,
            is_mute: false,
        }
    }
}

/// Something that was heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// When.
    pub at: Instant,
    /// The frame, as the decoder has numbered it. Zero is silence.
    pub frame: u32,
}

/// All sound devices, and the air between them and the ear.
#[derive(Debug, Default)]
pub struct Room {
    tracks: Vec<Weak<RefCell<Track>>>,
    /// The first and the last frame of each part that was mixed.
    pub heard: Vec<Heard>,
    /// How many devices there were.
    pub count: usize,
}

/// A sound device that mixes 20 ms at a time.
#[derive(Debug)]
pub struct Track {
    pub manner: Manner,
    shape: Shape,
    queue: VecDeque<u32>,
    is_playing: bool,
    has_begun: bool,
    rate: f64,
    /// When the mixer comes the next time.
    round: Instant,
    /// Takes nothing before this.
    pause: Instant,
    /// Frames that the mixer took since it was emptied.
    pub taken: u64,
    /// Parts of the sound with the time at which they are heard, how many frames came before,
    /// how many they have, and how long they last.
    parts: VecDeque<(Instant, u64, u64, i64)>,
    word: Option<(u64, Instant)>,
    /// The next words are wrong by so many frames.
    pub lies: VecDeque<i64>,
    pub is_dead: bool,
    now: Instant,
}

const ROUND: i64 = 20_000_000;

impl Room {
    pub fn open(&mut self, shape: Shape, manner: Manner, now: Instant) -> Sink {
        let track = Track {
            manner,
            shape,
            queue: VecDeque::new(),
            is_playing: false,
            has_begun: false,
            rate: 1.,
            // The mixer runs all the time, and does not begin with this device.
            round: Instant::from_nanos(now.nanos() / ROUND * ROUND + ROUND),
            pause: now,
            taken: 0,
            parts: VecDeque::new(),
            word: None,
            lies: VecDeque::new(),
            is_dead: false,
            now,
        };
        let track = Rc::new(RefCell::new(track));
        self.tracks.push(Rc::downgrade(&track));
        self.count += 1;
        Sink(track)
    }

    /// Those that are open.
    pub fn tracks(&self) -> Vec<Rc<RefCell<Track>>> {
        self.tracks.iter().filter_map(Weak::upgrade).collect()
    }

    /// Time goes by.
    pub fn advance(&mut self, now: Instant) {
        self.tracks.retain(|track| track.strong_count() > 0);
        let known = self.heard.len();
        for track in self.tracks() {
            track.borrow_mut().advance(now, &mut self.heard);
        }
        // Two devices can be heard at the same time. Only the last ones can be out of order.
        if let Some(first) = self.heard[known..].iter().map(|heard| heard.at).min() {
            let from = self.heard.partition_point(|heard| heard.at <= first);
            self.heard[from.min(known)..].sort_by_key(|heard| heard.at);
        }
    }
}

impl Track {
    fn frames(&self, duration: Duration) -> usize {
        self.shape.rate.floor(duration.into()) as usize
    }

    fn advance(&mut self, now: Instant, heard: &mut Vec<Heard>) {
        while self.round <= now {
            self.mix(self.round, heard);
            self.round = self.round.shifted(self.period());
        }
        self.now = now;
    }

    /// How long 20 ms are for this device.
    fn period(&self) -> i64 {
        ROUND - ROUND * self.manner.drift / 1_000_000
    }

    fn mix(&mut self, now: Instant, heard: &mut Vec<Heard>) {
        let threshold = self.frames(self.manner.threshold);
        if !self.is_playing || self.manner.is_stuck {
            return;
        }
        if !self.has_begun && self.queue.len() < threshold {
            return;
        }
        self.has_begun = true;
        let wanted = (self.frames(Duration::from_nanos(ROUND as u64)) as f64 * self.rate) as usize;
        let count = wanted.min(self.queue.len());
        let at = now + self.manner.latency;
        let lasting = (self.period() as f64 * count as f64 / wanted as f64) as i64;
        if count > 0 {
            let part: Vec<_> = self.queue.drain(..count).collect();
            for (place, frame) in part.iter().enumerate().step_by(MILLI) {
                let at = at.shifted(lasting * place as i64 / count as i64);
                heard.push(Heard { at, frame: *frame });
            }
            self.parts
                .push_back((at, self.taken, count as u64, lasting));
            self.taken += count as u64;
        }
        while self.parts.get(1).is_some_and(|part| part.0 <= now) {
            self.parts.pop_front();
        }
        if let Some((at, before, count, lasting)) = self.parts.front() {
            let passed = now.since(*at).clamp(0, *lasting);
            let frames = before + (*count as i64 * passed / lasting.max(&1)) as u64;
            if now >= *at {
                self.word = Some((frames, now));
            }
        }
    }

    /// The system has something else to do, and the device plays nothing for so long.
    pub fn interrupt(&mut self, duration: Duration) {
        self.round = self.round + duration;
    }

    /// The system moves the sound to another device. What was in this one is lost, but it
    /// counts as played.
    pub fn move_to(&mut self, latency: Duration) {
        self.taken += self.queue.len() as u64;
        self.queue.clear();
        self.parts.clear();
        self.manner.latency = latency;
    }
}

/// What the player has of a sound device.
#[derive(Debug)]
pub struct Sink(pub Rc<RefCell<Track>>);

impl Device for Sink {
    fn write(&mut self, memory: &[u8], range: Range<usize>) -> Option<usize> {
        let mut track = self.0.borrow_mut();
        if track.is_dead {
            return None;
        }
        if track.now < track.pause {
            return Some(0);
        }
        let size = track.shape.frame();
        assert_eq!(range.len() % size, 0);
        let room = track.frames(track.manner.capacity) - track.queue.len();
        let count = room.min(range.len() / size);
        for frame in memory[range].chunks(size).take(count) {
            let number = frame.first_chunk::<4>().copied().map(u32::from_le_bytes);
            track.queue.push_back(number.unwrap());
        }
        Some(count * size)
    }

    fn play(&mut self) {
        self.0.borrow_mut().is_playing = true;
    }

    fn clear(&mut self) {
        let mut track = self.0.borrow_mut();
        track.is_playing = false;
        track.has_begun = false;
        track.queue.clear();
        track.parts.clear();
        track.word = None;
        track.taken = 0;
        track.pause = track.now + track.manner.pause;
    }

    fn speed(&mut self, rate: f64) -> bool {
        let mut track = self.0.borrow_mut();
        let can = rate <= track.manner.limit;
        if can {
            track.rate = rate;
        }
        can
    }

    fn heard(&mut self) -> Option<(u64, Instant)> {
        let mut track = self.0.borrow_mut();
        let (frames, at) = track.word.filter(|_| !track.manner.is_mute)?;
        let lie = track.lies.pop_front().unwrap_or(0);
        Some((frames.saturating_add_signed(lie), at))
    }

    fn taken(&mut self) -> u64 {
        self.0.borrow().taken
    }
}

/// Decoded sound whose frames say where they belong.
#[derive(Clone, Debug)]
pub struct Pcm {
    pub shape: Shape,
    pub bytes: Vec<u8>,
}

impl Samples for Pcm {
    fn shape(&self) -> Shape {
        self.shape
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// The time of a frame, or None if it is silence.
pub fn time(frame: u32) -> Option<Time> {
    (frame > 0).then(|| RATE.time(i64::from(frame) - 1))
}

/// A decoder for sound. The channels of a format say how many there are.
#[derive(Clone, Debug, Default)]
pub struct Voice {
    fed: VecDeque<(i64, Packet)>,
    /// It keeps so many packets back until more come.
    pub delay: usize,
    is_draining: bool,
    /// It breaks after so many packets.
    pub breaks: Option<usize>,
    /// It breaks with the packet that has this time, and with all that it still has.
    pub poison: Option<Time>,
    /// It does not say when something has changed. What comes in is done when somebody asks
    /// the next time, and until then it has room for four packets.
    pub is_silent: bool,
    done: usize,
}

impl Voice {
    fn check(&self) -> Result<(), Fault> {
        let is_odd = |(_, packet): &(i64, Packet)| Some(packet.present) == self.poison;
        let is_broken = self.fed.iter().any(is_odd);
        (!is_broken).then_some(()).ok_or(Fault::Broken)
    }

    fn shape(format: &Format) -> Shape {
        Shape {
            channels: format.track.channels.max(2),
            ..STEREO
        }
    }
}

impl Decoder for Voice {
    type Output = Pcm;

    fn join(&self, last: &Format, next: &Packet) -> Join {
        if last.track == next.format.track {
            Join::On
        } else {
            Join::Other
        }
    }

    fn has_room(&mut self) -> Result<bool, Fault> {
        self.check()?;
        Ok(self.fed.len() < if self.is_silent { 4 + self.delay } else { 8 })
    }

    fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault> {
        assert!(!self.is_draining);
        if let Some(left) = &mut self.breaks {
            *left = left.checked_sub(1).ok_or(Fault::Broken)?;
        }
        self.fed.push_back((key, packet.clone()));
        Ok(())
    }

    fn drain(&mut self) -> Result<(), Fault> {
        self.is_draining = true;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Fault> {
        self.fed.clear();
        self.is_draining = false;
        self.done = 0;
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Made<Pcm>>, Fault> {
        self.check()?;
        if self.fed.len() <= self.delay && !self.is_draining {
            return Ok(None);
        }
        if self.is_silent && self.done == 0 {
            self.done = self.fed.len().max(1);
            return Ok(None);
        }
        self.done = self.done.saturating_sub(1);
        let Some((key, packet)) = self.fed.pop_front() else {
            return Ok(Some(Made::End));
        };
        let shape = Self::shape(&packet.format);
        let first = RATE.floor(packet.present);
        let count = RATE.floor(packet.present + packet.duration) - first;
        let frames = (first..first + count).map(|frame| u32::try_from(frame + 1).unwrap_or(0));
        let size = shape.frame();
        let bytes = frames.flat_map(|frame| {
            let mut bytes = vec![0; size];
            bytes[..4].copy_from_slice(&frame.to_le_bytes());
            bytes
        });
        let bytes = bytes.collect();
        Ok(Some(Made::Output(key, Pcm { shape, bytes })))
    }

    fn interval(&self) -> Option<Duration> {
        self.is_silent.then_some(millis(2))
    }
}

/// What somebody sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sight {
    /// When the picture begins in the film.
    pub present: Time,
    /// Which picture it is, if the times do not tell.
    pub number: u32,
}

/// A display as Android has it. It takes pictures in their order, and shows one from the
/// first refresh after the moment that comes with it. Of several, only the last one is
/// seen.
#[derive(Debug)]
pub struct Screen {
    /// Nanoseconds between two refreshes.
    pub period: i64,
    /// The moment of the first one.
    origin: i64,
    /// The next refresh.
    next: i64,
    /// Pictures with the moments at which they came and from which they are to be seen.
    queue: VecDeque<(i64, i64, Sight, Rc<()>)>,
    /// The memory of the picture that is seen, and of the one before.
    held: VecDeque<Rc<()>>,
    /// What was seen at each refresh.
    pub seen: Vec<(Instant, Option<Sight>)>,
    /// Every picture that it got.
    pub given: Vec<Sight>,
    /// Pictures that nobody saw, because another one came with them.
    pub lost: usize,
    /// How many windows there were. Pictures for another one than the last are gone.
    window: Option<u32>,
    windows: u32,
}

impl Screen {
    /// The refreshes lie at this part of a period after the start.
    pub fn new(hertz: f64, phase: f64, start: Instant) -> Self {
        let period = (1e9 / hertz) as i64;
        Self {
            period,
            origin: start.nanos() + (phase * period as f64) as i64,
            next: 0,
            queue: VecDeque::new(),
            held: VecDeque::new(),
            seen: Vec::new(),
            given: Vec::new(),
            lost: 0,
            window: None,
            windows: 0,
        }
    }

    fn at(&self, refresh: i64) -> i64 {
        self.origin + refresh * self.period
    }

    /// The first refresh that is still to come.
    pub fn refresh(&self, now: Instant) -> Instant {
        let refresh = (now.nanos() - self.origin).div_euclid(self.period) + 1;
        Instant::from_nanos(self.at(refresh))
    }

    pub fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// Open another window, or close the one that is there.
    pub fn open(&mut self, is_there: bool) {
        self.windows += u32::from(is_there);
        self.window = is_there.then_some(self.windows);
        self.queue.clear();
        self.held.clear();
        // An empty window is black.
        if let Some((_, sight)) = self.seen.last().copied()
            && sight.is_some()
        {
            self.seen
                .push((Instant::from_nanos(self.at(self.next) - 1), None));
        }
    }

    /// A picture comes.
    pub fn give(&mut self, sight: Sight, memory: Rc<()>, at: Instant, now: Instant) {
        if self.window.is_some() {
            let picture = (now.nanos(), at.nanos(), sight, memory);
            self.queue.push_back(picture);
            self.given.push(sight);
        }
    }

    /// Go on until this moment.
    pub fn advance(&mut self, now: Instant) {
        // It puts a picture together one refresh before it is seen.
        while self.at(self.next) - self.period <= now.nanos() {
            let visible = self.at(self.next);
            let made = visible - self.period;
            let mut new = None;
            while let Some((came, from, ..)) = self.queue.front() {
                if *came > made || *from >= visible {
                    break;
                }
                let (_, _, sight, memory) = self.queue.pop_front().unwrap();
                self.lost += usize::from(new.replace(sight).is_some());
                self.held.push_back(memory);
            }
            while self.held.len() > 2 {
                self.held.pop_front();
            }
            let before = self.seen.last().and_then(|(_, sight)| *sight);
            self.seen
                .push((Instant::from_nanos(visible), new.or(before)));
            self.next += 1;
        }
    }

    /// For how many refreshes each picture was seen, without the first and the last.
    pub fn turns(&self) -> Vec<usize> {
        let seen: Vec<_> = self.seen.iter().filter_map(|(_, sight)| *sight).collect();
        let turns = seen.chunk_by(|a, b| a == b).map(<[_]>::len);
        let turns: Vec<_> = turns.collect();
        turns[1..turns.len() - 1].to_vec()
    }
}

/// What all picture decoders of a test share.
#[derive(Clone)]
pub struct Bulb {
    pub now: Rc<Cell<Instant>>,
    pub screen: Rc<RefCell<Screen>>,
}

impl std::fmt::Debug for Bulb {
    /// The display is not a part of what has this.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bulb")
    }
}

/// How a picture decoder of these tests behaves.
#[derive(Clone, Debug)]
pub struct Skill {
    /// How long a picture takes, and a key picture.
    pub times: (Duration, Duration),
    /// The first one after it was opened or flushed takes so much longer.
    pub start: Duration,
    /// It holds so many pictures back until more come.
    pub depth: usize,
    /// It takes so many packets that it has not decoded yet.
    pub inputs: usize,
    /// It has room for so many pictures, with those on the display.
    pub buffers: usize,
    /// It does not say when something has changed.
    pub is_silent: bool,
    /// It gives out nothing of what only it needs.
    pub is_frugal: bool,
    /// It never says that it has given out everything.
    pub is_endless: bool,
    /// It cannot go on with another size, or anything else that is new.
    pub is_rigid: bool,
    /// After so many pictures, one comes out that nobody knows, so much later than it is.
    pub stray: Option<(usize, Duration)>,
    /// It breaks after so many packets.
    pub breaks: Option<usize>,
    /// It breaks when it comes to the packet that has this time, and nothing more comes out.
    pub poison: Option<Time>,
    /// It takes packets and never gives anything.
    pub is_stuck: bool,
    /// One of so many pictures comes out twice.
    pub twice: usize,
}

impl Skill {
    /// A decoder that works, with habits of its own.
    pub fn any(dice: &mut Dice) -> Self {
        Self {
            times: (millis(1 + dice.roll(10)), millis(1 + dice.roll(25))),
            start: millis([0, dice.roll(800)][dice.roll(2) as usize]),
            depth: dice.roll(3) as usize,
            inputs: 2 + dice.roll(8) as usize,
            buffers: 7 + dice.roll(8) as usize,
            is_silent: dice.roll(4) == 0,
            is_frugal: dice.roll(3) == 0,
            is_endless: dice.roll(3) == 0,
            is_rigid: dice.roll(3) == 0,
            stray: (dice.roll(4) == 0).then(|| {
                let ahead = millis(100 + dice.roll(20_000));
                (dice.roll(200) as usize, ahead)
            }),
            twice: [0, 0, 0, 1 + dice.roll(8)][dice.roll(4) as usize] as usize,
            ..Self::default()
        }
    }

    /// One that does not work.
    pub fn bad(dice: &mut Dice) -> Self {
        let good = Self::any(dice);
        match dice.roll(3) {
            0 => Self {
                breaks: Some(1 + dice.roll(200) as usize),
                ..good
            },
            1 => Self {
                is_stuck: true,
                ..good
            },
            _ => Self {
                times: (millis(20 + dice.roll(50)), millis(20 + dice.roll(100))),
                ..good
            },
        }
    }

    /// Whether it does what it should, and in time.
    pub fn is_well(&self) -> bool {
        self.times.0 <= millis(12) && self.times.1 <= millis(30) && !self.is_stuck
    }
}

impl Default for Skill {
    fn default() -> Self {
        Self {
            times: (millis(5), millis(12)),
            start: Duration::ZERO,
            depth: 0,
            inputs: 6,
            buffers: 9,
            is_silent: false,
            is_frugal: false,
            is_endless: false,
            is_rigid: false,
            stray: None,
            breaks: None,
            poison: None,
            is_stuck: false,
            twice: 0,
        }
    }
}

/// A decoder for pictures.
#[derive(Debug)]
pub struct Eye {
    bulb: Bulb,
    pub skill: Skill,
    fed: VecDeque<(i64, Packet, Instant)>,
    /// When it has decoded all that it got.
    busy: Instant,
    /// Whoever has a part of this has the memory of a picture.
    memory: Rc<()>,
    /// Counts how often it had to forget. Pictures from before are void.
    epoch: Rc<Cell<u32>>,
    is_draining: bool,
    /// Whether somebody asked for a picture or for room, and there was none.
    is_asked: [bool; 2],
    taken: u32,
    latest: Option<i64>,
    /// How many pictures came out, and whether the last one comes again.
    given: usize,
    is_second: bool,
}

impl Eye {
    pub fn new(bulb: Bulb, skill: Skill) -> Self {
        Self {
            busy: bulb.now.get(),
            bulb,
            skill,
            fed: VecDeque::new(),
            memory: Rc::new(()),
            epoch: Rc::new(Cell::new(0)),
            is_draining: false,
            is_asked: [false; 2],
            taken: 0,
            latest: None,
            given: 0,
            is_second: false,
        }
    }

    fn is_done(&self, at: Instant) -> bool {
        at <= self.bulb.now.get() && !self.skill.is_stuck
    }

    fn is_broken(&self) -> bool {
        let is_odd = |packet: &Packet| Some(packet.present) == self.skill.poison;
        let mut fed = self.fed.iter();
        fed.any(|(_, packet, at)| is_odd(packet) && self.is_done(*at))
    }

    /// What it still has: packets to decode, and pictures to give out.
    fn kept(&self) -> impl Iterator<Item = &(i64, Packet, Instant)> {
        let is_kept = |(_, packet, at): &&(i64, Packet, Instant)| {
            packet.shown || !self.skill.is_frugal || !self.is_done(*at)
        };
        self.fed.iter().filter(is_kept)
    }

    /// The key of the picture that comes out next.
    fn first(&self) -> Option<i64> {
        let done = || self.kept().filter(|(.., at)| self.is_done(*at));
        let count = done().count();
        let is_all = self.is_draining && count == self.kept().count();
        let has_memory = Rc::strong_count(&self.memory) <= self.skill.buffers;
        let first = done().min_by_key(|(_, packet, _)| packet.present);
        let first = first.filter(|_| has_memory && (is_all || count > self.skill.depth));
        first.map(|(key, ..)| *key)
    }

    fn has_space(&self) -> bool {
        let Skill { inputs, depth, .. } = self.skill;
        let waiting = self.kept().filter(|(.., at)| !self.is_done(*at));
        waiting.count() < inputs && self.kept().count() < inputs + depth
    }

    /// Whether it says that it has given out everything.
    fn is_over(&self) -> bool {
        self.is_draining && !self.skill.is_endless && self.kept().next().is_none()
    }

    /// Whether it calls whoever uses it, because something has changed for them.
    pub fn calls(&self) -> bool {
        let [picture, room] = self.is_asked;
        let has_news =
            (picture && (self.first().is_some() || self.is_over())) || (room && self.has_space());
        (has_news || self.is_broken()) && !self.skill.is_silent
    }

    /// When something can change by itself.
    pub fn next_change(&self) -> Option<Instant> {
        let waiting = self.fed.iter().map(|(.., at)| *at);
        waiting.filter(|at| *at > self.bulb.now.get()).min()
    }
}

impl Decoder for Eye {
    type Output = Frame;

    fn join(&self, last: &Format, next: &Packet) -> Join {
        let (last, track) = (&last.track, &next.format.track);
        if last.codec != track.codec || (last != track && self.skill.is_rigid) {
            Join::Other
        } else if last.config != track.config && next.fresh {
            Join::Anew
        } else {
            Join::On
        }
    }

    fn has_room(&mut self) -> Result<bool, Fault> {
        if self.is_broken() {
            return Err(Fault::Broken);
        }
        let has_room = self.has_space();
        self.is_asked[1] = !has_room;
        Ok(has_room)
    }

    fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault> {
        assert!(!self.is_draining && self.has_space());
        assert!(self.taken > 0 || packet.key, "it begins with a key picture");
        // Some devices sort the times by themselves.
        let goes_on = !packet.key || self.latest.is_none_or(|latest| key > latest);
        assert!(goes_on, "time goes back");
        self.latest = self.latest.max(Some(key));
        if let Some(left) = &mut self.skill.breaks {
            *left = left.checked_sub(1).ok_or(Fault::Broken)?;
        }
        let (usual, long) = self.skill.times;
        let mut time = if packet.key { long } else { usual };
        if self.taken == 0 {
            time += self.skill.start;
        }
        self.taken += 1;
        self.busy = self.busy.max(self.bulb.now.get()) + time;
        self.fed.push_back((key, packet.clone(), self.busy));
        Ok(())
    }

    fn drain(&mut self) -> Result<(), Fault> {
        self.is_draining = true;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Fault> {
        self.epoch.set(self.epoch.get() + 1);
        self.fed.clear();
        self.busy = self.bulb.now.get();
        self.is_draining = false;
        self.taken = 0;
        self.latest = None;
        self.memory = Rc::new(());
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Made<Frame>>, Fault> {
        if self.is_broken() {
            return Err(Fault::Broken);
        }
        let first = self.first();
        self.is_asked[0] = first.is_none();
        if let Some(mut key) = first {
            let at = self.fed.iter().position(|(other, ..)| *other == key);
            let at = at.unwrap();
            let packet = self.fed[at].1.clone();
            let mut present = packet.present;
            if let Some((_, ahead)) = self.skill.stray.take_if(|(left, _)| *left == 0) {
                key += ahead.as_micros() as i64;
                present += ahead.into();
            } else if self.skill.twice > 0
                && !self.is_second
                && self.given.is_multiple_of(self.skill.twice)
            {
                self.is_second = true;
            } else {
                self.fed.remove(at);
                (self.is_second, self.given) = (false, self.given + 1);
                if let Some((left, _)) = &mut self.skill.stray {
                    *left -= 1;
                }
            }
            let frame = Frame {
                sight: Sight {
                    present,
                    number: packet.format.number,
                },
                bulb: self.bulb.clone(),
                memory: self.memory.clone(),
                epoch: (self.epoch.clone(), self.epoch.get()),
            };
            return Ok(Some(Made::Output(key, frame)));
        }
        Ok(self.is_over().then_some(Made::End))
    }

    fn interval(&self) -> Option<Duration> {
        self.skill.is_silent.then_some(millis(5))
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        self.epoch.set(u32::MAX);
    }
}

/// A decoded picture.
#[derive(Debug)]
pub struct Frame {
    pub sight: Sight,
    bulb: Bulb,
    memory: Rc<()>,
    epoch: (Rc<Cell<u32>>, u32),
}

impl Picture for Frame {
    fn show(self, at: Instant) {
        // The decoder has forgotten it, and has something else in its place.
        assert_eq!(self.epoch.0.get(), self.epoch.1, "a void picture is shown");
        let now = self.bulb.now.get();
        let mut screen = self.bulb.screen.borrow_mut();
        screen.give(self.sight, self.memory, at, now);
    }
}
