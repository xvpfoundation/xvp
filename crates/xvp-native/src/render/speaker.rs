//! The sound of one player, from its packets to the device.
//!
//! A sound device plays by its own clock, and everything else has to follow it. So whenever
//! a player has sound, this half of it says how time goes. The other half shows the pictures,
//! and knows when to start and to stop. It sends a [`Cue`] for that, and gets a [`Word`] with
//! the clock whenever that has changed.
//!
//! When the system moves the sound from the speaker to a headset, any call to the device can
//! take a second. That is why the halves work on their own, and never wait for each other.
//!
//! There is only one way to start, whether it is the first time, after a seek, after a pause
//! or with another device: empty the device, give it the sound from the right position on,
//! and play. From then on it always has something to play until the next stop, and be it
//! silence.

use super::{
    clock::{Clock, Instant, Line},
    lane::{Complaint, Decoder, Fault, Lane, Message, Step, Wish},
    lasting,
    pace::Pace,
    post::BEAT,
    scaled,
    sound::{Block, Sound},
    tape::Shape,
};
use std::{collections::VecDeque, ops::Range, time::Duration};
use xvp_core::time::Time;

// How much sound there is, in the time that it takes to play it.

/// Playback starts with this much. The rest is decoded while it plays.
const ENOUGH: Time = Time::from_millis(80);
/// A device begins only when it has some sound, so it gets at least this much.
const LEAST: Time = Time::from_millis(60);
/// A device gets this much ahead.
const FULL: Time = Time::from_millis(400);
/// If it has less than this and there is no more, it gets silence.
const LOW: Time = Time::from_millis(60);
/// So much of it at a time.
const REST: Time = Time::from_millis(40);
/// A device takes its sound bit by bit, so it can be so far from where it should be. What it
/// has begun to play is kept for as long.
const KEEP: Time = Time::from_millis(100);
/// With this much room, there is enough to fill a device again, and to open the next one in
/// the meantime.
const ROOM: Time = Time::from_millis(1100);

/// Nobody waits longer than this for the sound.
const LIMIT: Duration = Duration::from_secs(4);
/// If a device does not say by then when it is heard, a guess has to do.
const GUESS: Duration = Duration::from_millis(300);
/// Expect this much as long as there is no device.
const USUAL: Duration = Duration::from_millis(60);
/// How often to ask a device that has not said it yet.
const ASK: Duration = Duration::from_millis(10);
/// A device that takes nothing right after it was emptied is still busy with that.
const BUSY: Duration = Duration::from_millis(5);
/// If a device does nothing for this long, it never will.
const STUCK: Duration = Duration::from_secs(1);
/// The next device begins this much before its sound, with silence.
const EARLY: Duration = Duration::from_millis(60);
/// If a device never says what is heard, it is what it took this long ago.
const MUTE: Duration = Duration::from_secs(3);
/// Nothing takes longer than this from a device to an ear.
const FAR: Time = Time::from_millis(1500);
/// If a device is further off than this, something has changed.
const JUMP: Time = Time::from_millis(30);
/// Up to here, the pictures make up for that without a jump.
const LITTLE: Time = Time::from_millis(200);
/// Nobody sees a jump as small as this, which is shorter than a refresh.
const TINY: Time = Time::from_millis(12);
/// It has to say so twice, because a device can be wrong once.
const AGREE: Time = Time::from_millis(10);
/// After so many devices that do not work, nobody waits for the next one.
const TRIES: u32 = 4;
/// It is opened after this time, and after twice as long each time.
const PAUSE: Duration = Duration::from_millis(100);

/// Something that plays sound, by its own clock.
pub trait Device {
    /// Take as many of these bytes as there is room for, and do not wait for more room.
    /// Something else can come the next time in the place of the rest. The memory is the same
    /// one almost every time. None if the device is gone.
    fn write(&mut self, memory: &[u8], range: Range<usize>) -> Option<usize>;

    /// Play what it has, and what it gets.
    fn play(&mut self);

    /// Stop, and forget everything that it has.
    fn clear(&mut self);

    /// Play so many times as fast, with the same pitch. False if it cannot do that.
    fn speed(&mut self, rate: f64) -> bool;

    /// How many frames were heard since it was empty, and when that was. None if it does not
    /// know, or not yet.
    fn heard(&mut self) -> Option<(u64, Instant)>;

    /// How many frames it has begun to play since it was empty. They are heard later.
    fn taken(&mut self) -> u64;
}

/// A block of decoded sound.
pub trait Samples {
    /// How it lies in memory.
    fn shape(&self) -> Shape;

    /// Its frames.
    fn bytes(&self) -> &[u8];
}

/// How long it takes from the start of a device until something is heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latency {
    /// What can be expected of a device of this kind.
    pub guess: Duration,
    /// What it was the last time that the sound went the same way.
    pub known: Option<Duration>,
}

impl Latency {
    fn expected(&self) -> Duration {
        self.known.unwrap_or(self.guess)
    }
}

/// Somebody has to open a device. That takes time, so do it somewhere else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    /// Tells it from the other ones.
    pub number: u32,
    /// What it has to play.
    pub shape: Shape,
}

/// What the half with the pictures wants from the sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    /// How many times the player had set the position when this was sent.
    pub place: u32,
    /// Counts the starts and the stops.
    pub turn: u32,
    /// What to do.
    pub ask: Ask,
}

/// What a [`Cue`] is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// Go on from this position as soon as the sound is there, at this speed. Playback
    /// stands still until the word comes.
    Start(Time, f64),
    /// Playback goes along this line already. Come in as soon as there is sound.
    Join(Line),
    /// Go on at another speed.
    Rate(f64),
    /// Playback stands still here.
    Stop(Time),
}

/// How time goes from now on.
#[derive(Clone, Debug)]
pub struct Word {
    /// The cue that this goes back to.
    pub turn: u32,
    /// The speed that was asked for. The clock can be a bit slower or faster, like the device.
    pub rate: f64,
    /// The clock.
    pub clock: Clock,
}

/// A device that is there.
#[derive(Debug)]
struct Open<V> {
    device: V,
    shape: Shape,
    rate: f64,
    /// It cannot play at this speed.
    unable: Option<f64>,
    /// It takes nothing, since this moment.
    busy: Option<Instant>,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    /// Playback stands still.
    Quiet,
    /// Playback waits for the sound, since this moment.
    Start(Instant),
    /// Playback goes on without sound.
    Along,
    /// The device plays.
    Sounding(Playing),
}

/// What a device has said since it plays.
#[derive(Clone, Copy, Debug)]
struct Playing {
    since: Instant,
    /// Where the pictures were then.
    from: Time,
    /// Whether the other half has the clock. If not, the pictures are still there.
    is_told: bool,
    /// Whether the device has said when it is heard.
    is_measured: bool,
    /// The speed has changed since then, and nobody knows the exact moment.
    is_bent: bool,
    last: Option<(u64, Instant)>,
    /// By how much it was off, if that was too much to believe at once.
    doubt: Option<Time>,
}

/// The half of a player that is heard.
#[derive(Debug)]
pub struct Speaker<D: Decoder, V> {
    lane: Lane<D>,
    sound: Sound,
    /// A block for which there is no room yet.
    block: Option<(Block, D::Output)>,
    /// What the decoder had was thrown away, and nothing new came since then.
    is_flushed: bool,

    /// The device for the sound on the tape. Outside of [`Phase::Sounding`] it is empty.
    device: Option<Open<V>>,
    /// The one for the next sound, which has another shape.
    spare: Option<Open<V>>,
    /// One that plays what it still has, until this moment.
    old: Option<(Open<V>, Instant)>,
    /// What somebody opens at the moment. There is only one at a time.
    asked: Option<Need>,
    /// How many it was so far.
    count: u32,
    /// How long it takes until something is heard, the way that the sound goes now.
    latency: Latency,
    /// No device says so, and the guess has to do.
    is_guessed: bool,
    /// Devices in a row that did not work.
    failures: u32,
    /// Do not try again before this.
    pause: Option<Instant>,

    clock: Clock,
    rate: f64,
    /// How fast the devices on this way are.
    pace: Pace,
    phase: Phase,
    place: u32,
    turn: u32,
    words: VecDeque<Word>,
}

impl<D: Decoder, V> Default for Speaker<D, V> {
    fn default() -> Self {
        Self {
            lane: Lane::default(),
            sound: Sound::new(ROOM),
            block: None,
            is_flushed: false,
            device: None,
            spare: None,
            old: None,
            asked: None,
            count: 0,
            latency: Latency {
                guess: USUAL,
                known: None,
            },
            is_guessed: false,
            failures: 0,
            pause: None,
            clock: Clock::default(),
            rate: 1.,
            pace: Pace::default(),
            phase: Phase::Quiet,
            place: 0,
            turn: 0,
            words: VecDeque::new(),
        }
    }
}

impl<D: Decoder<Output: Samples>, V: Device> Speaker<D, V> {
    // From and for the player.

    /// The player has something.
    pub fn take(&mut self, message: Message, now: Instant) {
        match message {
            Message::Flush => self.flush(),
            // Everything else about the clock comes from the other half.
            Message::Clock { at: None, .. } | Message::Release(_) => {}
            Message::Clock { at: Some(at), .. } => self.place(at, now),
            Message::Packet(packet) => self.lane.supply(packet),
            Message::Dry { ended } => self.lane.stop(ended),
        }
    }

    /// Whether the player should hand out more packets. It is asked only once.
    pub fn asks(&mut self, now: Instant) -> bool {
        self.lane.asks(self.clock.position(now))
    }

    /// What the player has to know now, once.
    pub fn complaint(&mut self) -> Option<Complaint> {
        self.lane.complaint()
    }

    /// What the device has is still heard.
    fn flush(&mut self) {
        self.lane.clear();
        self.block = None;
        self.sound.flush();
        self.is_flushed = true;
    }

    /// Playback goes on from another position.
    fn place(&mut self, at: Time, now: Instant) {
        self.place += 1;
        self.quiet(at, now);
        self.old = None;
        if self.is_flushed {
            self.sound.begin(at);
        } else {
            self.sound.skip(at);
        }
    }

    // From the system.

    /// The system had stopped the whole app from one moment until another one. The other half
    /// says where playback goes on.
    pub fn thaw(&mut self, since: Instant, now: Instant) {
        self.lane.thaw();
        match self.phase {
            Phase::Quiet => {}
            // Nobody has waited in the meantime.
            Phase::Start(_) => self.phase = Phase::Start(now),
            Phase::Along | Phase::Sounding(_) => {
                let at = self.clock.position(since);
                self.empty(at);
                self.clock.stand(at);
                // The other half can have come further than this one. Then nobody waits for
                // what lies behind that, see `Self::quiet`.
                self.phase = Phase::Along;
            }
        }
    }

    // From and for the other half.

    /// Do what the other half wants, unless it does not know the last position yet.
    pub fn cue(&mut self, cue: Cue, now: Instant) {
        if cue.place != self.place {
            return;
        }
        self.turn = cue.turn;
        match cue.ask {
            Ask::Start(at, rate) => {
                self.quiet(at, now);
                self.set(rate);
                // Try again if there was no device the last time, but do not wait for long.
                self.failures = self.failures.min(TRIES - 1);
                self.pause = None;
                self.phase = Phase::Start(now);
            }
            Ask::Join(line) => {
                // If it comes late, only its beginning is sure.
                self.quiet(line.at, now);
                self.set(line.rate);
                self.clock.run(line.at, line.from, line.rate, now);
                self.phase = Phase::Along;
            }
            Ask::Rate(rate) => self.bend(rate, now),
            Ask::Stop(at) => self.quiet(at, now),
        }
    }

    /// The next word for the other half.
    pub fn word(&mut self) -> Option<Word> {
        self.words.pop_front()
    }

    /// Tell the other half how time goes. If it waits for the sound and nobody knows how long
    /// that takes, it has to wait until the device says so.
    fn say(&mut self, now: Instant) {
        if let Phase::Sounding(playing) = &mut self.phase
            && !playing.is_told
        {
            // Nobody waits for this twice.
            self.is_guessed |= now >= playing.since + self.latency.expected() + GUESS;
            playing.is_told = self.is_guessed || self.latency.known.is_some();
            if !playing.is_told {
                return;
            }
        }
        // Only the last one counts.
        self.words.clear();
        self.words.push_back(Word {
            turn: self.turn,
            rate: self.rate,
            clock: self.clock.clone(),
        });
    }

    // For the decoder and the device.

    /// The decoder that somebody has to open now, once.
    pub fn wish(&mut self) -> Option<Wish> {
        self.lane.wish()
    }

    /// A decoder is there, or not.
    pub fn opened(&mut self, number: u32, decoder: Result<D, Fault>, now: Instant) {
        self.lane.opened(number, decoder, now);
    }

    #[cfg(test)]
    pub(super) fn left_out(&self) -> Vec<Time> {
        self.lane.left_out()
    }

    /// The decoder that works at the moment.
    pub fn decoder(&mut self) -> Option<&mut D> {
        self.lane.decoder()
    }

    /// The device that somebody has to open now, once.
    pub fn need(&mut self) -> Option<Need> {
        if self.asked.is_some() {
            return None;
        }
        let shape = self.missing()?;
        self.count += 1;
        let number = self.count;
        self.asked = Some(Need { number, shape });
        self.asked
    }

    /// A device is there, or it cannot be opened.
    pub fn installed(&mut self, number: u32, device: Option<(V, Latency)>, now: Instant) {
        let Some(Need { shape, .. }) = self.asked.take_if(|need| need.number == number) else {
            return;
        };
        let Some((device, latency)) = device else {
            return self.miss(now);
        };
        // What was measured counts more than what somebody remembers.
        let known = self.latency.known.or(latency.known);
        self.latency = Latency { known, ..latency };
        self.keep(Open {
            device,
            shape,
            rate: 1.,
            unable: None,
            busy: None,
        });
    }

    /// A device does not work, or could not be opened.
    fn miss(&mut self, now: Instant) {
        self.pause = Some(now + PAUSE * (1 << self.failures.min(10)));
        self.failures += 1;
    }

    /// All devices, to set their volume.
    pub fn devices(&mut self) -> impl Iterator<Item = &mut V> {
        let old = self.old.as_mut().map(|(open, _)| open);
        let all = [self.device.as_mut(), self.spare.as_mut(), old];
        all.into_iter().flatten().map(|open| &mut open.device)
    }

    /// How long it takes from the start of a device until something is heard, if that was
    /// measured. Remember it for the next time that the sound goes the same way.
    pub fn latency(&self) -> Option<Duration> {
        self.latency.known
    }

    /// Somebody else needs what this has. It gives everything back if the player has nothing
    /// to play. A pause can be over at any moment, so it does not count.
    pub fn rest(&mut self) {
        let is_quiet = matches!(self.phase, Phase::Quiet) && self.is_flushed;
        if is_quiet && !self.lane.is_awaited() {
            self.lane.close();
            self.sound = Sound::new(ROOM);
            // What comes next can still be for the last place.
            self.sound.begin(self.clock.line().at);
            (self.device, self.spare, self.old, self.asked) = (None, None, None, None);
        }
    }

    /// The system sends the sound somewhere else. The device can lose what it has, and it
    /// takes another time until something is heard.
    pub fn rerouted(&mut self, latency: Latency, now: Instant) {
        (self.latency, self.is_guessed) = (latency, false);
        (self.failures, self.pause) = (0, None);
        self.pace = Pace::default();
        if matches!(self.phase, Phase::Sounding(_)) {
            self.leave(now);
        }
    }

    /// The device is gone.
    fn died(&mut self, now: Instant) {
        self.device = None;
        self.miss(now);
        if matches!(self.phase, Phase::Sounding(_)) {
            self.leave(now);
        }
    }

    // What it does by itself.

    /// Do everything that there is to do at this moment.
    pub fn work(&mut self, now: Instant) {
        self.old.take_if(|(_, until)| *until <= now);
        self.pause.take_if(|until| *until <= now);
        self.decode(now);
        self.listen(now);
        if self.next_change(now).is_some_and(|at| at <= now) {
            self.change(now);
        }
        self.play(now);
        if matches!(self.phase, Phase::Along) {
            // Nobody hears what is over any more, and it takes the room of what comes.
            self.sound.skip(self.over(now));
        }
        // There can be more room now.
        self.decode(now);
        let all = [self.device.take(), self.spare.take()];
        all.into_iter().flatten().for_each(|open| self.keep(open));
        match self.phase {
            Phase::Start(since) => self.start(since, now),
            Phase::Along => {
                let next = self.next(now);
                let is_due = self.due().is_some_and(|due| due <= now);
                if is_due && self.is_ready(next) == Some(true) {
                    self.begin(next, now);
                }
            }
            Phase::Quiet | Phase::Sounding(_) => {}
        }
    }

    /// What the device begins to play at a moment, because it is heard at the right time
    /// then. That can still be behind the clock, which stands until the sound is there.
    fn next(&self, now: Instant) -> Time {
        self.clock.sound(now + self.latency.expected())
    }

    /// The sound before this is over. The pictures can be ahead of it for a moment, on their
    /// way to a device that is late.
    fn over(&self, now: Instant) -> Time {
        self.clock.position(now).min(self.next(now))
    }

    /// Where the sound ends that is there.
    fn until(&mut self) -> Time {
        self.sound.tape().map_or(Time::ZERO, |tape| tape.until())
    }

    fn set(&mut self, rate: f64) {
        self.rate = rate;
        self.sound.fit(self.much(ROOM));
    }

    /// Faster playback needs that much more sound. A slower one does not need less.
    fn much(&self, time: Time) -> Time {
        scaled(time, self.rate.max(1.))
    }

    /// Let the decoder work until it has to wait for something.
    fn decode(&mut self, now: Instant) {
        loop {
            if let Some((block, output)) = &mut self.block {
                let late = self.sound.wait(block, self.clock.position(now));
                let is_done = self.sound.put(block, output.bytes());
                if is_done {
                    self.block = None;
                }
                if let Some(late) = late {
                    self.wait(late, now);
                }
                if !is_done {
                    return;
                }
            }
            let sound = &self.sound;
            match self
                .lane
                .step(true, false, |packet| sound.follows(packet), now)
            {
                Step::Made(key, output) => {
                    self.is_flushed = false;
                    let (shape, size) = (output.shape(), output.bytes().len());
                    let block = self.sound.decoded(key, shape, size);
                    self.block = Some((block, output));
                }
                Step::End => self.sound.finish(self.lane.intake.front()),
                Step::Room => {
                    if let Some(packet) = self.lane.intake.front() {
                        let key = self.sound.feed(packet);
                        self.lane.feed(key, now);
                    }
                }
                Step::Idle => return,
            }
        }
    }

    /// What the device gets now is heard so much later than planned, and the pictures wait for
    /// it.
    fn wait(&mut self, late: Time, now: Instant) {
        let line = self.clock.line();
        let at = now.max(line.from);
        self.go(line.position(at) - late, at, line.from <= now, now);
        self.say(now);
    }

    /// The sound of a time is heard at a moment, and the clock has to go there. If nothing
    /// moves yet, it can as well wait for that.
    fn go(&mut self, time: Time, at: Instant, is_moving: bool, now: Instant) {
        let way = self.clock.way(time, at, now);
        let is_within = |most| way.is_near(Time::ZERO, scaled(most, self.rate));
        if (is_moving || way > Time::ZERO) && is_within(LITTLE) && !is_within(TINY) {
            self.clock.ease(time, at, now);
        } else {
            self.clock.adopt(time, at, now);
        }
    }

    /// Whether there is more sound for this device than what is on the tape.
    fn has_more(&mut self) -> bool {
        self.next_shape().is_none() && (self.block.is_some() || self.lane.is_awaited())
    }

    /// The shape of the next sound, if it needs another device than the one before.
    fn next_shape(&mut self) -> Option<Shape> {
        let shape = self.block.as_ref()?.0.shape;
        let tape = self.sound.tape()?;
        (tape.shape() != shape).then_some(shape)
    }

    /// There is one device for the sound on the tape, and one for what comes next. Every
    /// other one is closed.
    fn keep(&mut self, open: Open<V>) {
        let tape = self.sound.tape().map(|tape| tape.shape());
        // After a seek, nobody knows what comes next before it is there.
        let next = self.block.as_ref().map(|(block, _)| block.shape);
        if tape == Some(open.shape) {
            self.device = Some(open);
        } else if next.is_none_or(|next| next == open.shape) {
            self.spare.get_or_insert(open);
        }
    }

    /// The sound for which there is no device yet. They are opened one after the other.
    fn missing(&mut self) -> Option<Shape> {
        match (&self.device, &self.spare) {
            _ if self.pause.is_some() => None,
            (None, _) => {
                // After a seek, what comes next can have another shape than what was before.
                let tape = self.sound.tape().filter(|tape| !tape.is_over());
                tape.map(|tape| tape.shape())
            }
            (_, None) => self.next_shape(),
            _ => None,
        }
    }

    /// Where the sound begins that the device can get, as long as it has none.
    fn first(&mut self) -> Option<Time> {
        self.sound.tape().map(|tape| tape.given())
    }

    /// When a device has to begin with that, to be heard in time. The sound can begin later
    /// than playback does, and playback later than now.
    fn due(&mut self) -> Option<Instant> {
        let first = self.first()?;
        Some(self.clock.hears(first)? - self.latency.expected())
    }

    /// Whether the sound can begin with a position. None if there is nothing to wait for.
    fn is_ready(&mut self, from: Time) -> Option<bool> {
        let (ahead, has_more) = (self.until() - from, self.has_more());
        let is_enough = ahead >= self.much(ENOUGH) || (!has_more && ahead > Time::ZERO);
        if !is_enough {
            return has_more.then_some(false);
        }
        match &self.device {
            Some(open) => (open.unable != Some(self.rate)).then_some(true),
            None => (self.failures < TRIES).then_some(false),
        }
    }

    /// Whether the next sound still needs a device or a decoder. That can take longer than
    /// there is sound until then.
    fn is_opening(&mut self) -> bool {
        self.missing().is_some() || self.lane.intake.is_opening()
    }

    /// Stand still here, and stop the device, if it plays. What it has begun to play is still
    /// heard, so it is not played again.
    fn quiet(&mut self, at: Time, now: Instant) {
        let (here, next) = (self.clock.position(now).min(at), self.next(now));
        let keep = self.much(KEEP);
        match (self.phase, &mut self.device, self.sound.tape()) {
            (Phase::Sounding(_), Some(open), Some(tape)) => {
                // It knows best what that is, if it knows it at all. But it cannot have
                // played what it never got, however long nobody was here. If it has begun
                // with silence, the sound that belongs there can still come.
                let begun = tape.heard(open.device.taken());
                let begun = begun.filter(|begun| begun.is_near(next, keep));
                let got = tape.given().min(tape.until());
                let begun = begun.unwrap_or(next).min(got);
                // But not for a time that is over.
                self.empty(if got < here { here } else { begun });
            }
            // Nobody has heard what is over, and nobody will.
            (Phase::Along, ..) => self.sound.skip(at),
            _ => {}
        }
        self.clock.stand(at);
        self.phase = Phase::Quiet;
    }

    /// Playback goes on without the device. Whoever still waits for it has to know, and goes
    /// on from where it is.
    fn leave(&mut self, now: Instant) {
        if let Phase::Sounding(playing) = self.phase
            && !playing.is_told
        {
            self.clock.stand(playing.from);
            self.clock.run(playing.from, now, self.rate, now);
        }
        self.empty(self.over(now));
        self.phase = Phase::Along;
        self.say(now);
    }

    /// Let the device forget what it has. The next one gets everything from here on again.
    fn empty(&mut self, from: Time) {
        self.sound.skip(from);
        if let Some(open) = &mut self.device {
            open.device.clear();
            open.busy = None;
        }
    }

    /// Playback waits for the sound.
    fn start(&mut self, since: Instant, now: Instant) {
        let (at, latency) = (self.clock.position(now), self.latency.expected());
        // The sound goes on where it was at the last stop. It was behind the last picture
        // then, or ahead of it, so one of them has to wait for the other.
        let from = self.first().unwrap_or(at);
        let next = at + scaled(latency.into(), self.rate);
        // If it was very far ahead, nobody waits for it.
        let is_near = from <= next + self.much(KEEP);
        let is_ready = is_near.then(|| self.is_ready(from)).flatten();
        let is_waiting = is_ready == Some(false) || (is_ready.is_some() && self.is_opening());
        if is_waiting && now < since + LIMIT {
            return;
        }
        if is_ready == Some(true) && from <= next + self.much(JUMP) {
            if self.begin(from, now) {
                let rate = self.rate * self.pace.value();
                // The sound can be a bit early then, but the pictures make up for that.
                let when = now + latency - lasting(from - at, rate);
                self.clock.run(at.min(from), when.max(now), rate, now);
                self.say(now);
            }
        } else {
            // The device begins as soon as the pictures are where the sound is.
            self.clock.run(at, now, self.rate, now);
            self.phase = Phase::Along;
            self.say(now);
        }
    }

    /// Begin to play, with this position. False if it has to wait.
    fn begin(&mut self, from: Time, now: Instant) -> bool {
        let rate = self.rate;
        self.sound.skip(from);
        let (Some(open), Some(tape)) = (&mut self.device, self.sound.tape()) else {
            return false;
        };
        if open.rate != rate {
            if !open.device.speed(rate) {
                open.unable = Some(rate);
                return false;
            }
            open.rate = rate;
        }
        let missing = scaled(LEAST, rate.max(1.)) - tape.waiting();
        if missing > Time::ZERO {
            tape.rest(missing);
        }
        let took = self.write(from);
        let Some(open) = &mut self.device else {
            return false;
        };
        if took != Some(true) {
            // It still has to forget what it had.
            let since = *open.busy.get_or_insert(now);
            if took.is_none() || now >= since + STUCK {
                self.died(now);
            }
            return false;
        }
        open.busy = None;
        open.device.play();
        self.pace.begin(now);
        self.phase = Phase::Sounding(Playing {
            since: now,
            from: self.clock.position(now),
            // Whoever goes on without sound has it already.
            is_told: matches!(self.phase, Phase::Along),
            is_measured: false,
            is_bent: false,
            last: None,
            doubt: None,
        });
        true
    }

    /// Fill the device, which begins to play this position now. This tells whether it took
    /// anything, or None if it is gone.
    fn write(&mut self, next: Time) -> Option<bool> {
        let until = next + self.much(FULL);
        let (Some(open), Some(tape)) = (&mut self.device, self.sound.tape()) else {
            return Some(false);
        };
        let mut took = false;
        loop {
            let part = tape.next(until);
            if part.is_empty() {
                return Some(took);
            }
            let size = part.len();
            let count = open.device.write(tape.memory(), part)?;
            tape.gave(count);
            took |= count > 0;
            if count < size {
                return Some(took);
            }
        }
    }

    /// Go on playing.
    fn play(&mut self, now: Instant) {
        let (here, next) = (self.clock.position(now), self.next(now));
        let (keep, jump) = (self.much(KEEP), self.much(JUMP));
        let (Phase::Sounding(playing), Some(open), Some(tape)) =
            (self.phase, &mut self.device, self.sound.tape())
        else {
            return;
        };
        if next - tape.given() > jump {
            // It has nothing left, so it begins again where playback is. If it has not even
            // begun, the system can have something else to do, but not for long.
            if open.device.taken() > 0 {
                self.leave(now);
            } else if now >= playing.since + STUCK {
                self.died(now);
            }
            return;
        }
        tape.release(next - keep);
        let is_over = tape.waiting() == Time::ZERO && here >= tape.until();
        if is_over && self.block.is_none() && self.lane.intake.is_done() {
            return self.leave(now);
        }
        let mut is_alive = self.write(next).is_some();
        // It must never run empty, or nobody knows any more where it is.
        let (low, rest) = (next + self.much(LOW), self.much(REST));
        if let Some(tape) = self.sound.tape()
            && tape.waiting() == Time::ZERO
            && tape.given() < low
        {
            tape.rest(rest);
            is_alive &= self.write(next).is_some();
        }
        if !is_alive {
            self.died(now);
        }
    }

    /// When to go on with another device, because the next sound has another shape. It begins
    /// so early that it is heard when this one ends.
    fn next_change(&mut self, now: Instant) -> Option<Instant> {
        self.next_shape()?;
        let next = self.next(now);
        let tape = self.sound.tape()?;
        if self.device.is_some() && next.max(tape.given()) < tape.until() {
            // The device has to take all of this one before.
            return None;
        }
        let early = self.spare.as_ref().map(|_| self.latency.expected() + EARLY);
        Some(self.clock.hears(tape.until())? - early.unwrap_or_default())
    }

    /// Go on with another device. This one still plays what it has.
    fn change(&mut self, now: Instant) {
        let until = now + self.latency.expected() + PAUSE;
        self.old = self.device.take().map(|open| (open, until));
        if let Phase::Sounding(playing) = &mut self.phase {
            // It never gets to say when it is heard, so what was expected has to do.
            playing.is_told = true;
        }
        // There is silence until the next sound.
        let next = self.next(now).min(self.until());
        self.sound.begin(next);
        self.leave(now);
    }

    /// Hear what the device says.
    fn listen(&mut self, now: Instant) {
        let (rate, next) = (self.rate, self.next(now));
        let (Phase::Sounding(mut playing), Some(open), Some(tape)) =
            (self.phase, &mut self.device, self.sound.tape())
        else {
            return;
        };
        let word = open.device.heard().filter(|(frames, at)| {
            // Right after the start, some still have an old one.
            let is_new = playing.last.is_none_or(|(f, t)| *frames > f && *at > t);
            *frames > 0 && is_new && *at >= playing.since
        });
        let is_mute = word.is_none();
        let silent = playing.last.map_or(playing.since, |(_, at)| at);
        let word = word.or_else(|| {
            let taken = (now >= silent + MUTE).then(|| open.device.taken())?;
            let is_new = playing.last.is_none_or(|(frames, _)| taken > frames);
            is_new.then_some((taken, now + self.latency.expected()))
        });
        if let Some((frames, at)) = word {
            playing.last = Some((frames, at));
            if !is_mute {
                self.pace.hear(open.shape.rate.time(frames), at, rate);
            }
        }
        // The clock goes as fast as the device does. No line makes up for so much.
        let real = rate * self.pace.value();
        let is_other = self.clock.line().rate != real;
        if is_other {
            self.clock.pace(real, now);
        }
        let heard = word.and_then(|(frames, at)| {
            let time = tape.heard(frames)?;
            Some((time, at, self.clock.off(time, at)?))
        });
        if let Some((time, at, off)) = heard {
            let is_near = off.is_near(Time::ZERO, JUMP);
            let is_sure = playing.doubt.is_some_and(|doubt| doubt.is_near(off, AGREE));
            playing.doubt = None;
            if is_near && playing.is_measured {
                playing.is_bent = false;
                self.clock.follow(time, at, now);
            } else if is_near || is_sure {
                // The sound comes at another time than expected. It leads, so the clock goes
                // there. Either the device is further away than anybody knew, or it has not
                // begun to play what it should have by now, because it was interrupted.
                let begun = Some(open.device.taken()).filter(|taken| *taken > 0);
                let begun = begun.and_then(|taken| tape.heard(taken));
                let held = begun.map_or(Time::ZERO, |begun| next - begun);
                let latency = Time::from(self.latency.expected()) - scaled(off + held, 1. / rate);
                if playing.is_measured || latency <= FAR {
                    // Right after a change of the speed, it is not exact.
                    let is_better = !playing.is_bent || self.latency.known.is_none();
                    if !is_mute && is_better && latency <= FAR {
                        self.latency.known = Some(lasting(latency.max(Time::ZERO), 1.));
                    }
                    if !playing.is_told {
                        self.clock.stand(playing.from);
                        self.clock.run(playing.from, now, real, now);
                    }
                    self.go(time, at, playing.is_told, now);
                    playing.is_measured = true;
                    playing.is_bent = false;
                    self.failures = 0;
                }
            } else {
                playing.doubt = Some(off);
            }
        }
        self.phase = Phase::Sounding(playing);
        if heard.is_some() || is_other || !playing.is_told {
            self.say(now);
        }
    }

    /// Go on at another speed.
    fn bend(&mut self, rate: f64, now: Instant) {
        self.set(rate);
        match &mut self.phase {
            Phase::Quiet | Phase::Start(_) => return,
            Phase::Along => self.clock.bend(now, rate, now),
            Phase::Sounding(playing) => {
                let Some(open) = &mut self.device else {
                    return;
                };
                if open.device.speed(rate) {
                    // What it has begun to play is heard at the old speed.
                    playing.is_bent = true;
                    open.rate = rate;
                    let from = now + self.latency.expected();
                    self.clock.bend(from, rate * self.pace.value(), now);
                    self.pace.begin(from);
                } else {
                    open.unable = Some(rate);
                    self.leave(now);
                    self.clock.bend(now, rate, now);
                }
            }
        }
        self.say(now);
    }

    /// For how long to leave a decoder alone that does not call. It takes only a few packets
    /// at a time, so the less sound there is, the more often it is asked.
    fn calm(&mut self, next: Time) -> Duration {
        let spare = self.until() - next - self.much(ENOUGH);
        lasting(spare.max(Time::ZERO), self.rate) / 8
    }

    /// When to go on, if nothing else happens before.
    pub fn deadline(&mut self, now: Instant) -> Option<Instant> {
        let next = self.next(now);
        let beat = (!matches!(self.phase, Phase::Quiet)).then(|| now + BEAT);
        let is_busy = self.device.as_ref().is_some_and(|open| open.busy.is_some());
        let phase = match self.phase {
            Phase::Quiet => None,
            Phase::Start(_) | Phase::Along if is_busy => Some(now + BUSY),
            Phase::Start(since) => Some(since + LIMIT),
            Phase::Along => self.due().filter(|due| *due > now),
            Phase::Sounding(playing) if !playing.is_measured || playing.doubt.is_some() => {
                Some(now + ASK)
            }
            Phase::Sounding(_) => {
                let given = self.sound.tape().map_or(next, |tape| tape.given());
                let left = given - next;
                let left = left.half().min(left - self.much(LOW));
                Some(now + lasting(left, self.rate).max(BUSY))
            }
        };
        let old = self.old.as_ref().map(|(_, until)| *until);
        let calm = self.calm(next);
        let lane = self.lane.deadline(now, Some(calm));
        // The decoder has nothing to do as long as there is no room for its last block.
        let lane = lane.filter(|_| self.block.is_none());
        let all = [beat, phase, self.next_change(now), old, self.pause, lane];
        all.into_iter().flatten().min()
    }
}

#[cfg(test)]
mod tests;
