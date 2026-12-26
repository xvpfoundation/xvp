//! The pictures of one player, from their packets to the display.
//!
//! This half also decides when playback starts and where it stops, because only it knows
//! whether there is something to see, and because what the display has cannot be taken back.
//! The other half plays the sound and says how time goes. The two talk by [`Cue`] and
//! [`Word`]. Each waits for the other, but never for long: any call to a device can take a
//! second, and some never return.
//!
//! A decoder takes a lot of memory, and a device has only a few of them. So this gives it
//! back when there is no window, or when nothing moves and somebody else needs it. The
//! picture on the display stays, and the player hands out the packets again when they are
//! needed.

use super::{
    clock::{Clock, Instant},
    grid::Grid,
    lane::{Complaint, Decoder, Fault, Lane, Message, Step, Wish},
    pictures::{Act, Counts, Pictures},
    post::BEAT,
    ran::Ran,
    scaled,
    speaker::{Ask, Cue, Word},
    strain::Strain,
};
use crate::playback::Packet;
use std::{collections::VecDeque, time::Duration};
use xvp_core::time::Time;

/// Playback waits for the first picture, but not longer than this.
const LIMIT: Duration = Duration::from_secs(4);
/// The other half waits for its sound just as long. If it says nothing after this time, it
/// is stuck.
const STUCK: Duration = Duration::from_secs(5);
/// Another speed is not worth such a long wait.
const SLOW: Duration = Duration::from_millis(1500);
/// Others can go by the clock until this half is so much later than it wanted to be. After
/// that, playback may not have come any further.
const GRACE: Duration = Duration::from_secs(1);
/// A window can go away for a moment, when the viewer turns the device. The decoder stays
/// for this long.
const LINGER: Duration = Duration::from_secs(2);
/// A new window is empty. If no picture comes by itself, the last one has to come again.
const EMPTY: Duration = Duration::from_millis(100);
/// A decoder that is so far behind leaves out what it can.
const BEHIND: Time = Time::from_millis(250);
/// It does not get further by leaving out more and more, so it has to show something in
/// between, or work for this long.
const BETWEEN: Duration = Duration::from_secs(1);
/// Above this speed, nobody expects to see every picture.
const NORMAL: f64 = 1.1;

/// A decoded picture. Once it is dropped, the decoder has it back and nobody sees it.
pub trait Picture {
    /// Give it to the display, which shows it from this moment on.
    fn show(self, at: Instant);
}

/// What the rest of the app knows about playback. The half with the pictures writes it down
/// whenever it has done something, so that nobody has to ask or to wait.
#[derive(Debug, Default)]
pub struct Report {
    clock: Clock,
    until: Option<Instant>,
    ran: Ran,
    /// How many orders for the clock it has carried out.
    pub orders: u32,
    /// How many that were when the display got a picture last.
    pub landed: u32,
    /// The time of the last picture that the display got.
    pub seen: Option<Time>,
}

impl Report {
    /// Where playback is. If the system stops the whole app, that is where it was then.
    pub fn position(&self, now: Instant) -> Time {
        let now = self.until.map_or(now, |until| now.min(until));
        self.clock.position(now)
    }

    /// How long playback has moved since there is this player, whatever it has played.
    pub fn ran(&self, now: Instant) -> Duration {
        self.ran.at(self.position(now), self.clock.line().rate)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Playback stands still.
    Stand,
    /// It waits for a picture since this moment.
    Wait(Instant),
    /// It waits for the sound since this moment.
    Asked(Instant),
    /// It runs.
    Run,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Window {
    There,
    /// There is none since this moment.
    Gone(Instant),
}

/// The half of a player that is seen.
#[derive(Debug)]
pub struct Projector<D: Decoder> {
    lane: Lane<D>,
    pictures: Pictures<D::Output>,
    grid: Grid,
    strain: Strain,
    /// The height of what the decoder gets, and of what was too much for it.
    height: u32,
    overload: Option<u32>,
    /// When it left something out, and how many pictures had been shown by then.
    jumped: Option<(Instant, u64)>,

    window: Window,
    /// Since when there is a window without the picture that belongs there.
    empty: Option<Instant>,
    /// There is no decoder, because nobody needed one.
    is_closed: bool,
    /// Whether the display got a picture for the position that the player has set.
    is_landed: bool,
    /// How many orders for the clock there had been when it got the last one.
    landed: u32,

    clock: Clock,
    ran: Ran,
    phase: Phase,
    /// The speed that the player wants. Zero stands still.
    wanted: f64,
    /// The speed that the other half was asked for.
    rate: f64,
    /// Since when it has not answered that.
    owed: Option<Instant>,
    /// The number of the last pause that the viewer wanted, and of the last one that is
    /// over.
    held: u32,
    released: u32,
    /// How many orders for the clock there were, and how many of them set the position.
    orders: u32,
    place: u32,
    turn: u32,
    cues: VecDeque<Cue>,
    /// When this half wants to wake up.
    planned: Option<Instant>,
}

impl<D: Decoder> Projector<D> {
    /// There is no window yet.
    pub fn new(now: Instant) -> Self {
        Self {
            lane: Lane::default(),
            pictures: Pictures::default(),
            grid: Grid::default(),
            strain: Strain::default(),
            height: 0,
            overload: None,
            jumped: None,
            window: Window::Gone(now),
            empty: None,
            is_closed: false,
            is_landed: false,
            landed: 0,
            clock: Clock::default(),
            ran: Ran::default(),
            phase: Phase::Stand,
            wanted: 0.,
            rate: 0.,
            owed: None,
            held: 0,
            released: 0,
            orders: 0,
            place: 0,
            turn: 0,
            cues: VecDeque::new(),
            planned: None,
        }
    }
}

impl<D: Decoder<Output: Picture>> Projector<D> {
    // From and for the player.

    /// The player has something.
    pub fn take(&mut self, message: Message, now: Instant) {
        match message {
            Message::Flush => self.flush(now),
            Message::Clock { rate, at } => self.set(rate, at, now),
            Message::Packet(packet) if self.is_closed => drop(packet),
            Message::Packet(packet) => self.lane.supply(packet),
            Message::Dry { ended } => self.lane.stop(ended),
            Message::Release(number) => {
                self.released = number;
                self.steer(now);
            }
        }
    }

    /// Whether the player should hand out more packets. It is asked only once.
    pub fn asks(&mut self, now: Instant) -> bool {
        !self.is_closed && self.lane.asks(self.clock.position(now))
    }

    /// What the player has to know now, once.
    pub fn complaint(&mut self) -> Option<Complaint> {
        self.lane.complaint()
    }

    /// Pictures of this height are too much for the device. It says so once for every few
    /// seconds in which that was true.
    pub fn overload(&mut self) -> Option<u32> {
        self.overload.take()
    }

    /// What the display has stays there.
    fn flush(&mut self, now: Instant) {
        self.lane.clear();
        let position = self.clock.position(now);
        self.pictures.flush(position).for_each(drop);
        self.grid.clear();
        self.strain.reset();
        self.jumped = None;
        self.empty = None;
        // It hands out everything again, and that needs a decoder.
        self.is_closed &= self.window != Window::There;
    }

    fn set(&mut self, rate: f64, at: Option<Time>, now: Instant) {
        self.count(now);
        self.orders += 1;
        self.wanted = rate;
        if let Some(at) = at {
            self.ran.jump(at);
            self.place += 1;
            // The other half knows this from the player, and stands still already.
            self.turn += 1;
            self.clock.stand(at);
            self.phase = Phase::Stand;
            self.owed = None;
            self.pictures.skip(at).for_each(drop);
            // The picture on the display can still be the right one.
            self.is_landed &= self.pictures.last().is_some();
            if self.pictures.is_gone(at) {
                self.lose();
            }
            self.strain.reset();
        }
        self.steer(now);
    }

    // From the viewer.

    /// Stand still at once, whatever the player says. It will hear of this later. Each
    /// pause has a higher number than the one before, and ends with [`Message::Release`].
    pub fn hold(&mut self, number: u32, now: Instant) {
        self.held = number;
        self.steer(now);
    }

    // From the system.

    /// This half has slept, and is awake now. Say so before anything else.
    pub fn woke(&mut self, now: Instant) {
        let seen = self.until().map_or(now, |until| until.min(now));
        self.clock.seen(seen);
        self.count(seen);
        let late = self.planned.map_or(0, |planned| now.since(planned));
        let late = Duration::from_nanos(late.max(0).unsigned_abs());
        if self.planned.is_some_and(|planned| planned <= now) && late < GRACE {
            self.pictures.overslept(late);
        }
    }

    /// The system had stopped the whole app until this moment. Playback goes on where it was
    /// then.
    pub fn thaw(&mut self, now: Instant) {
        self.lane.thaw();
        if let Window::Gone(since) = &mut self.window {
            *since = now;
        }
        match self.phase {
            Phase::Stand => {}
            // Nobody has waited in the meantime.
            Phase::Wait(_) => self.phase = Phase::Wait(now),
            Phase::Asked(_) | Phase::Run => {
                // Others can have told by now that it came this far.
                self.halt(self.until().unwrap_or(now));
                self.steer(now);
            }
        }
    }

    /// There is a new window for the pictures, or none any more.
    pub fn window(&mut self, is_there: bool, now: Instant) {
        self.grid.clear();
        self.strain.reset();
        if is_there {
            self.window = Window::There;
            self.empty = self.is_landed.then_some(now);
            self.pictures.appear(self.clock.position(now));
        } else if self.window == Window::There {
            self.window = Window::Gone(now);
            self.empty = None;
        }
    }

    /// The display begins a refresh at this moment, and does so again after each period.
    pub fn refresh(&mut self, at: Instant, period: Duration) {
        self.grid.observe(at, period);
    }

    /// Somebody else needs a decoder. This gives it back if nothing moves, or if the player
    /// has nothing for it.
    pub fn rest(&mut self) {
        let is_over = self.phase == Phase::Stand && !self.lane.is_awaited();
        if is_over || self.is_settled() {
            self.close();
        }
    }

    /// Whether playback stands, and the display has the picture that belongs there. Then a
    /// decoder has nothing to do.
    fn is_settled(&self) -> bool {
        let position = self.clock.line().at;
        self.phase == Phase::Stand && self.is_landed && self.pictures.is_there(position)
    }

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

    // From and for the other half.

    /// The other half says how time goes.
    pub fn hear(&mut self, word: Word, now: Instant) {
        if word.turn != self.turn {
            return;
        }
        if word.rate == self.rate {
            self.owed = None;
        }
        self.clock.take(word.clock, now);
        if matches!(self.phase, Phase::Asked(_)) {
            self.phase = Phase::Run;
            self.strain.reset();
        }
    }

    /// The next thing for the other half.
    pub fn cue(&mut self) -> Option<Cue> {
        self.cues.pop_front()
    }

    fn ask(&mut self, ask: Ask) {
        if !matches!(ask, Ask::Rate(_)) {
            self.turn += 1;
        }
        self.cues.push_back(Cue {
            place: self.place,
            turn: self.turn,
            ask,
        });
    }

    // For everybody who wants to know.

    /// Write down how things are. Do so after [`Self::deadline`], right before this half
    /// goes to sleep.
    pub fn report(&self, report: &mut Report) {
        report.clock.clone_from(&self.clock);
        report.until = self.until();
        report.ran = self.ran;
        report.orders = self.orders;
        report.landed = self.landed;
        report.seen = self.pictures.last();
    }

    /// Until when others can go by the clock. If nothing new comes by then, the system has
    /// stopped the app, and playback has not come further than this.
    fn until(&self) -> Option<Instant> {
        let planned = self.planned.filter(|_| self.clock.is_running())?;
        Some(planned + GRACE)
    }

    /// How many pictures there were.
    pub fn counts(&self) -> Counts {
        self.pictures.counts()
    }

    /// Add up how long the clock has run until a moment.
    fn count(&mut self, moment: Instant) {
        let position = self.clock.position(moment);
        self.ran.count(position, self.clock.line().rate);
    }

    // Start and stop.

    /// How fast playback should go.
    fn goal(&self) -> f64 {
        if self.held > self.released {
            0.
        } else {
            self.wanted
        }
    }

    /// Do what the player and the viewer want.
    fn steer(&mut self, now: Instant) {
        let rate = self.goal();
        match self.phase {
            Phase::Stand if rate > 0. => self.phase = Phase::Wait(now),
            Phase::Wait(_) if rate <= 0. => self.phase = Phase::Stand,
            Phase::Asked(_) | Phase::Run if rate <= 0. => self.halt(now),
            Phase::Asked(_) | Phase::Run if rate != self.rate => {
                self.rate = rate;
                self.owed = Some(now);
                self.strain.reset();
                self.ask(Ask::Rate(rate));
            }
            _ => {}
        }
    }

    /// Stop where playback was at a moment. What the display has got already will be seen,
    /// so it cannot be before that.
    fn halt(&mut self, moment: Instant) {
        self.count(moment);
        let at = self.clock.position(moment);
        let at = self.pictures.last().map_or(at, |last| last.max(at));
        self.ran.jump(at);
        self.clock.stand(at);
        self.phase = Phase::Stand;
        self.owed = None;
        self.strain.reset();
        self.ask(Ask::Stop(at));
    }

    /// Begin, as soon as there is something to see.
    fn start(&mut self, now: Instant) {
        let at = self.clock.position(now);
        match self.phase {
            Phase::Wait(since) => {
                let is_awaited = self.lane.is_awaited() || self.pictures.is_awaited(at);
                let is_ready =
                    self.window != Window::There || self.pictures.is_primed(at) || !is_awaited;
                if is_ready || now >= since + LIMIT {
                    self.rate = self.goal();
                    self.phase = Phase::Asked(now);
                    self.ask(Ask::Start(at, self.rate));
                }
            }
            Phase::Asked(since) if now >= since + STUCK => {
                self.clock.run(at, now, self.rate, now);
                self.go_alone();
            }
            Phase::Run if self.owed.is_some_and(|since| now >= since + SLOW) => {
                self.clock.bend(now, self.rate, now);
                self.go_alone();
            }
            _ => {}
        }
    }

    /// The other half does not answer. It can join in when it is back.
    fn go_alone(&mut self) {
        self.phase = Phase::Run;
        self.owed = None;
        self.ask(Ask::Join(self.clock.line()));
    }

    // What it does by itself.

    /// Do everything that there is to do at this moment.
    pub fn work(&mut self, now: Instant) {
        self.look_at_window(now);
        self.decode(now);
        self.start(now);
        // Each picture that is gone makes room for another one.
        while self.show(now) {
            self.decode(now);
        }
        self.catch_up(now);
        self.look_back(now);
    }

    fn look_at_window(&mut self, now: Instant) {
        let is_moving = self.phase != Phase::Stand;
        match self.window {
            Window::Gone(since) if !self.is_closed && now >= since + LINGER => self.close(),
            Window::There if self.is_closed => {
                if is_moving || self.empty.is_some() || !self.is_landed {
                    self.is_closed = false;
                    self.lose();
                }
            }
            Window::There => {
                let is_over = |since| !is_moving || now >= since + EMPTY;
                if self.empty.is_some_and(is_over) {
                    self.lose();
                }
            }
            Window::Gone(_) => {}
        }
    }

    /// Nobody needs the decoder for a while.
    fn close(&mut self) {
        self.lane.close();
        self.pictures.lose().for_each(drop);
        self.is_closed = true;
    }

    /// The window has to get a picture that the decoder does not have any more.
    fn lose(&mut self) {
        self.empty = None;
        self.is_landed = false;
        self.lane.lose();
    }

    /// Let the decoder work until it has to wait for something.
    fn decode(&mut self, now: Instant) {
        loop {
            let pictures = &self.pictures;
            let (is_used, is_missing) = (pictures.waiting() == 0, pictures.awaited().is_some());
            let follows = |next: &_| pictures.follows(next);
            match self.lane.step(is_used, is_missing, follows, now) {
                Step::Made(key, picture) => drop(self.pictures.decoded(key, picture)),
                Step::End => self.pictures.drained(),
                Step::Room => {
                    if let Some(packet) = self.lane.intake.front() {
                        let height = packet.format.track.height;
                        if height != self.height {
                            self.strain.reset();
                            self.height = height;
                        }
                        let key = self.pictures.feed(packet);
                        self.lane.feed(key, now);
                    }
                }
                Step::Idle => break,
            }
        }
        if self.lane.is_lost() {
            self.pictures.lose().for_each(drop);
            // Another decoder has time until playback goes on.
            if self.is_settled() {
                self.close();
            }
        }
    }

    /// Give pictures to the display. This tells whether any of them is gone.
    fn show(&mut self, now: Instant) -> bool {
        let mut is_gone = false;
        if self.window != Window::There {
            let position = self.clock.position(now);
            while let Some(picture) = self.pictures.pass(position) {
                drop(picture);
                is_gone = true;
            }
            return is_gone;
        }
        while let Some(act) = self.pictures.next(&self.clock, &mut self.grid, now) {
            is_gone = true;
            if let Act::Show(picture, at) = act {
                picture.show(at);
                self.empty = None;
                self.is_landed = true;
                self.landed = self.orders;
            }
        }
        is_gone
    }

    /// If the decoder is too slow, leave out what it can do without.
    fn catch_up(&mut self, now: Instant) {
        if self.phase != Phase::Run || self.window != Window::There {
            return;
        }
        let position = self.clock.position(now);
        let next = self.pictures.awaited();
        let next = next.or_else(|| self.lane.intake.awaited());
        let limit = position - scaled(BEHIND, self.rate.max(1.));
        let is_behind = self.pictures.waiting() == 0 && next.is_some_and(|next| next < limit);
        let shown = self.pictures.counts().shown;
        let is_time = |(at, before): (Instant, u64)| shown > before || now >= at + BETWEEN;
        if !is_behind || !self.jumped.is_none_or(is_time) {
            return;
        }
        let pictures = &self.pictures;
        let is_missed = |packet: &Packet| pictures.is_missed(packet.present, packet.duration);
        let is_due = |packet: &Packet| packet.present <= position;
        if let Some(left) = self.lane.intake.jump(is_due, is_missed) {
            self.pictures.leave(left).for_each(drop);
            self.jumped = Some((now, shown));
            self.decode(now);
        }
    }

    /// See whether that happens too often.
    fn look_back(&mut self, now: Instant) {
        let is_steady = self.phase == Phase::Run && self.window == Window::There;
        if !is_steady || self.rate > NORMAL {
            self.strain.reset();
        } else if self.strain.is_too_much(self.counts(), now) {
            self.overload = Some(self.height);
        }
    }

    /// For how long to leave a decoder alone that does not call. With enough pictures, it is
    /// asked whenever one of them goes to the display, and not at all while the clock stands.
    fn calm(&self, now: Instant) -> Option<Duration> {
        if self.pictures.waiting() == 0 {
            return Some(Duration::ZERO);
        }
        let last = self.pictures.lasts(&self.clock, &self.grid)?;
        let left = u64::try_from(last.since(now)).unwrap_or(0);
        Some(Duration::from_nanos(left / 2))
    }

    /// When to go on, if nothing else happens before.
    pub fn deadline(&mut self, now: Instant) -> Option<Instant> {
        let beat = (self.phase != Phase::Stand).then(|| now + BEAT);
        let phase = match self.phase {
            Phase::Wait(since) => Some(since + LIMIT),
            Phase::Asked(since) => Some(since + STUCK),
            Phase::Stand | Phase::Run => None,
        };
        // Before it runs, there is nothing to go on with at another speed.
        let owed = self.owed.filter(|_| self.phase == Phase::Run);
        let owed = owed.map(|since| since + SLOW);
        let (window, picture) = match self.window {
            Window::There => {
                let empty = self.empty.map(|since| since + EMPTY);
                (empty, self.pictures.deadline(&self.clock, &self.grid))
            }
            Window::Gone(since) => {
                let end = (!self.is_closed).then(|| since + LINGER);
                (end, self.pictures.passes(&self.clock))
            }
        };
        let lane = self.lane.deadline(now, self.calm(now));
        let all = [beat, phase, owed, window, picture, lane];
        self.planned = all.into_iter().flatten().min();
        self.planned
    }
}

#[cfg(test)]
mod tests;
