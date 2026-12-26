//! Both halves of a renderer with all that is around them: devices, a display, and threads
//! that wake up late or get stuck.
//!
//! Nobody here does anything without a reason. A half works when a note comes, when its own
//! deadline is over, or when its decoder calls. So whoever forgets a deadline fails here.
//! All the time, a [`Judge`] sees whether the viewer gets what was promised.

mod judge;

use self::judge::Judge;
use super::{Bulb, Eye, Manner, Room, Screen, Sight, Sink, Skill, Voice, millis, time};
use crate::{
    playback::{Lane, testing::Dice},
    render::{
        Complaint, Cue, Fault, Instant, Latency, Mail, Message, Need, Post, Projector, Report,
        Speaker, Wish, Word,
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Duration,
};
use xvp_core::time::Time;

pub const START: Instant = Instant::from_nanos(9_000_000_000);

/// Something that one half hears.
#[derive(Clone, Debug)]
pub enum Note {
    Player(Message),
    Cue(Cue),
    Word(Word),
    Window(bool),
    Hold(u32),
    Rest,
    Route(Latency),
    /// Somebody has opened something.
    Decoder(Wish),
    Device(Need),
}

/// One half has a thread for itself.
#[derive(Debug)]
struct Thread {
    /// What is still on its way.
    way: VecDeque<(Instant, Note)>,
    /// It does nothing before this moment.
    busy: Instant,
    /// When its deadline is over.
    wake: Option<Instant>,
    /// How often it has worked, and how often in a row without any time going by or any
    /// packet coming in.
    rounds: usize,
    spins: usize,
    last: Instant,
}

impl Thread {
    fn new() -> Self {
        Self {
            way: VecDeque::new(),
            busy: START,
            wake: Some(START),
            rounds: 0,
            spins: 0,
            last: START,
        }
    }

    /// When it can go on, if its decoder does not call.
    fn next(&self, has_mail: bool) -> Option<Instant> {
        let mail = has_mail.then_some(self.busy);
        let next = mail.into_iter().chain(self.wake).min();
        next.map(|at| at.max(self.busy))
    }
}

pub struct Theater {
    pub now: Instant,
    pub projector: Projector<Eye>,
    pub speaker: Speaker<Voice, Sink>,
    pub room: Room,
    bulb: Bulb,
    /// How the next decoders are, and the next sound device. None if there is none.
    pub skill: Skill,
    pub voice: Voice,
    pub manner: Option<Manner>,
    /// What was measured since the sound goes where it does.
    latency: Option<Duration>,
    /// Codecs that nobody can decode. For the others there are so many decoders.
    pub missing: Vec<&'static str>,
    pub choices: u32,
    /// Another app has the best decoder of each lane until this moment.
    pub taken: [Instant; 2],
    /// So many decoders of each lane will not even open.
    pub broken: [u32; 2],
    /// How many there were.
    pub decoders: [usize; 2],
    /// How long it takes to open something, at least and at most. Each half has somebody who
    /// does that, one thing after the other.
    pub delay: [Duration; 2],
    workers: [Instant; 2],
    /// How long a note is on its way.
    pub travel: Duration,
    /// Threads oversleep by so much at most.
    pub laziness: Duration,
    pub dice: Dice,
    threads: [Thread; 2],
    post: Post<Note>,
    /// When the display said last where its refreshes are.
    observed: Instant,

    /// What the player should hear: who wants more packets, and what went wrong.
    pub asks: [bool; 2],
    pub complaints: Vec<(Lane, Complaint)>,
    pub overload: Vec<u32>,
    /// What everybody else knew, from each moment on.
    history: Vec<(Instant, Report)>,
    pub judge: Judge,
}

const fn index(lane: Lane) -> usize {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}

impl Theater {
    pub fn new(manner: Manner, skill: Skill, screen: Screen) -> Self {
        Self {
            now: START,
            projector: Projector::new(START),
            speaker: Speaker::default(),
            room: Room::default(),
            bulb: Bulb {
                now: Rc::new(Cell::new(START)),
                screen: Rc::new(RefCell::new(screen)),
            },
            skill,
            voice: Voice::default(),
            manner: Some(manner),
            latency: None,
            missing: Vec::new(),
            choices: 2,
            taken: [START; 2],
            broken: [0; 2],
            decoders: [0; 2],
            delay: [millis(20); 2],
            workers: [START; 2],
            travel: Duration::from_micros(200),
            laziness: millis(1),
            dice: Dice(7),
            threads: [Thread::new(), Thread::new()],
            post: Post::default(),
            observed: START - Duration::from_secs(9),
            asks: [false; 2],
            complaints: Vec::new(),
            overload: Vec::new(),
            history: vec![(START, Report::default())],
            judge: Judge::default(),
        }
    }

    pub fn screen(&self) -> std::cell::RefMut<'_, Screen> {
        self.bulb.screen.borrow_mut()
    }

    /// Send something to one half.
    pub fn send(&mut self, lane: Lane, note: Note) {
        self.judge.hear(lane, &note, &self.missing, self.now);
        self.send_at(lane, note, self.now);
    }

    fn send_at(&mut self, lane: Lane, note: Note, at: Instant) {
        let way = &mut self.threads[index(lane)].way;
        let place = way.partition_point(|(other, _)| *other <= at);
        way.insert(place, (at, note));
    }

    fn next(&self, lane: Lane) -> Option<Instant> {
        self.threads[index(lane)].next(self.post.has_mail(lane))
    }

    /// Open a window, or close it.
    pub fn window(&mut self, is_there: bool) {
        self.screen().open(is_there);
        self.send(Lane::Picture, Note::Window(is_there));
    }

    /// A call to a device takes this long.
    pub fn block(&mut self, lane: Lane, time: Duration) {
        self.threads[index(lane)].busy = self.now + time;
    }

    /// All sound devices die.
    pub fn kill(&mut self) {
        let tracks = self.room.tracks().into_iter();
        let died = tracks.filter(|track| !std::mem::replace(&mut track.borrow_mut().is_dead, true));
        self.judge.lost_devices(died.count(), self.now);
    }

    /// The system moves the sound to another device.
    pub fn move_to(&mut self, manner: Manner) {
        for track in self.room.tracks() {
            track.borrow_mut().move_to(manner.latency);
        }
        self.send(Lane::Sound, Note::Route(manner.promise));
        self.manner = Some(manner);
    }

    /// The system stops the whole app for a while. Whoever opens something is stopped too.
    pub fn freeze(&mut self, time: Duration) {
        for lane in [Lane::Picture, Lane::Sound] {
            self.block(lane, time);
            for (at, _) in &mut self.threads[index(lane)].way {
                *at = *at + time;
            }
        }
        self.workers = self.workers.map(|at| at + time);
    }

    /// Go on to the next thing that happens, or to this moment.
    pub fn step(&mut self, end: Instant) {
        let [picture, sound] = [Lane::Picture, Lane::Sound].map(|lane| self.next(lane));
        let notes = self.threads.iter().filter_map(|thread| thread.way.front());
        let note = notes.map(|(at, _)| *at).min();
        let decoder = self.projector.decoder().and_then(|eye| eye.next_change());
        let refresh = Some(self.screen().refresh(self.now));
        let events = [picture, sound, note, decoder, refresh, Some(end)];
        let next = events.into_iter().flatten().min().unwrap_or(end);
        self.now = self.now.max(next);
        self.bulb.now.set(self.now);
        let now = self.now;
        self.screen().advance(now);
        self.room.advance(now);
        for lane in [Lane::Sound, Lane::Picture] {
            let way = &mut self.threads[index(lane)].way;
            while let Some((_, note)) = way.pop_front_if(|(at, _)| *at <= now) {
                self.post.send(lane, note);
            }
        }
        // Nobody knows which of them is first.
        let mut lanes = [Lane::Sound, Lane::Picture];
        if self.dice.roll(2) == 0 {
            lanes.reverse();
        }
        for lane in lanes {
            let calls = lane == Lane::Picture
                && self.threads[0].busy <= now
                && self.projector.decoder().is_some_and(|eye| eye.calls());
            if !calls && self.next(lane).is_none_or(|at| at > now) {
                continue;
            }
            let thread = &mut self.threads[index(lane)];
            thread.rounds += 1;
            thread.spins = if thread.last == now {
                thread.spins + 1
            } else {
                0
            };
            thread.last = now;
            assert!(thread.spins < 60, "the {lane:?} half works for nothing");
            self.work(lane);
        }
        self.look();
    }

    fn work(&mut self, lane: Lane) {
        let now = self.now;
        if lane == Lane::Picture {
            self.projector.woke(now);
        }
        let mut mail = Vec::new();
        self.post.collect(lane, now, &mut mail);
        for (moment, letter) in mail {
            match (letter, lane) {
                (Mail::Note(note), _) => self.hear(lane, note, moment),
                (Mail::Stopped, Lane::Picture) => self.projector.thaw(now),
                (Mail::Stopped, Lane::Sound) => self.speaker.thaw(moment, now),
            }
        }
        let wake = match lane {
            Lane::Picture => self.show(),
            Lane::Sound => self.play(),
        };
        let lazy = self.dice.roll(self.laziness.as_nanos() as u64 + 1);
        let wake = wake.map(|at| at.max(now) + Duration::from_nanos(lazy));
        self.threads[index(lane)].wake = wake;
    }

    fn show(&mut self) -> Option<Instant> {
        let now = self.now;
        if now.since(self.observed) > 500_000_000 {
            self.observed = now;
            let screen = self.screen();
            let (at, period) = (screen.refresh(now), screen.period.unsigned_abs());
            drop(screen);
            self.projector.refresh(at, Duration::from_nanos(period));
        }
        self.projector.work(now);
        while let Some(cue) = self.projector.cue() {
            self.send_at(Lane::Sound, Note::Cue(cue), now + self.travel);
        }
        if let Some(wish) = self.projector.wish() {
            self.judge.wish(Lane::Picture, &wish);
            let at = self.later(Lane::Picture);
            self.send_at(Lane::Picture, Note::Decoder(wish), at);
        }
        self.asks[0] |= self.projector.asks(now);
        self.judge
            .leave_out(Lane::Picture, self.projector.left_out());
        if let Some(complaint) = self.projector.complaint() {
            self.judge
                .complain(Lane::Picture, &complaint, self.choices, &self.missing);
            self.complaints.push((Lane::Picture, complaint));
        }
        self.overload.extend(self.projector.overload());
        let wake = self.projector.deadline(now);
        let mut report = Report::default();
        self.projector.report(&mut report);
        self.history.push((now, report));
        self.look_at_first();
        wake
    }

    fn play(&mut self) -> Option<Instant> {
        let now = self.now;
        self.speaker.work(now);
        while let Some(word) = self.speaker.word() {
            self.send_at(Lane::Picture, Note::Word(word), now + self.travel);
        }
        if let Some(wish) = self.speaker.wish() {
            self.judge.wish(Lane::Sound, &wish);
            let at = self.later(Lane::Sound);
            self.send_at(Lane::Sound, Note::Decoder(wish), at);
        }
        if let Some(need) = self.speaker.need() {
            self.judge.need(2);
            let at = self.later(Lane::Sound);
            self.send_at(Lane::Sound, Note::Device(need), at);
        }
        self.latency = self.speaker.latency().or(self.latency);
        self.asks[1] |= self.speaker.asks(now);
        self.judge.leave_out(Lane::Sound, self.speaker.left_out());
        if let Some(complaint) = self.speaker.complaint() {
            self.judge
                .complain(Lane::Sound, &complaint, self.choices, &self.missing);
            self.complaints.push((Lane::Sound, complaint));
        }
        self.speaker.deadline(now)
    }

    /// When something is open that a half has asked for now.
    fn later(&mut self, lane: Lane) -> Instant {
        let [least, most] = self.delay;
        let time = self.dice.roll((most - least).as_nanos() as u64 + 1);
        let worker = &mut self.workers[index(lane)];
        *worker = self.now.max(*worker) + least + Duration::from_nanos(time);
        if lane == Lane::Sound {
            self.judge.open(*worker, self.now);
        }
        *worker
    }

    /// Open a decoder, if that is possible.
    fn open<T>(&mut self, lane: Lane, wish: &Wish, decoder: T) -> Result<T, Fault> {
        let at = index(lane);
        let is_missing = self.missing.contains(&wish.packet.format.track.codec);
        let fault = if is_missing || wish.choice >= self.choices {
            Some(Fault::Missing)
        } else if wish.choice == 0 && self.now < self.taken[at] {
            Some(Fault::Busy)
        } else if self.broken[at] > 0 {
            self.broken[at] -= 1;
            Some(Fault::Broken)
        } else {
            None
        };
        self.decoders[at] += usize::from(fault.is_none());
        self.judge.opened(lane, fault, self.now);
        fault.map_or(Ok(decoder), Err)
    }

    fn hear(&mut self, lane: Lane, note: Note, now: Instant) {
        if let Note::Player(message) = &note {
            self.judge.take(lane, message);
            if let Message::Packet(_) = message {
                self.threads[index(lane)].spins = 0;
            }
        }
        match (lane, note) {
            (Lane::Picture, Note::Player(message)) => self.projector.take(message, now),
            (Lane::Sound, Note::Player(message)) => self.speaker.take(message, now),
            (_, Note::Cue(cue)) => self.speaker.cue(cue, now),
            (_, Note::Word(word)) => self.projector.hear(word, now),
            (_, Note::Window(is_there)) => self.projector.window(is_there, now),
            (_, Note::Hold(number)) => self.projector.hold(number, now),
            (Lane::Picture, Note::Rest) => self.projector.rest(),
            (Lane::Sound, Note::Rest) => {
                let is_opening = self.workers[index(lane)] > self.now;
                let had = is_opening || self.speaker.decoder().is_some();
                self.speaker.rest();
                if had && self.speaker.decoder().is_none() {
                    self.judge.rested(self.now);
                }
            }
            (_, Note::Route(latency)) => {
                self.latency = None;
                self.speaker.rerouted(latency, now);
            }
            (Lane::Picture, Note::Decoder(wish)) => {
                let eye = Eye::new(self.bulb.clone(), self.skill.clone());
                let eye = self.open(lane, &wish, eye);
                if let Ok(eye) = &eye {
                    self.judge.trust(&eye.skill);
                }
                self.projector.opened(wish.number, eye, now);
            }
            (Lane::Sound, Note::Decoder(wish)) => {
                if self.voice.poison.is_some() {
                    self.judge.lost_decoder(lane, self.now);
                }
                let voice = self.open(lane, &wish, self.voice.clone());
                self.speaker.opened(wish.number, voice, now);
            }
            (_, Note::Device(need)) => {
                let device = self.manner.clone().map(|manner| {
                    let mut promise = manner.promise;
                    promise.known = promise.known.or(self.latency);
                    (self.room.open(need.shape, manner, self.now), promise)
                });
                self.judge.installed(device.is_some(), self.now);
                self.speaker.installed(need.number, device, now);
            }
        }
    }

    // What a viewer sees and hears.

    /// How often each half has worked: the one with the pictures first.
    pub fn rounds(&self) -> [usize; 2] {
        [self.threads[0].rounds, self.threads[1].rounds]
    }

    /// What the rest of the app knows about playback.
    pub fn report(&self) -> &Report {
        self.report_at(self.now)
    }

    fn report_at(&self, at: Instant) -> &Report {
        let next = self.history.partition_point(|(from, _)| *from <= at);
        &self.history[next.max(1) - 1].1
    }

    /// Where playback is, for the rest of the app.
    pub fn position(&self) -> Time {
        self.position_at(self.now)
    }

    /// Where the rest of the app thought that playback was at a moment.
    pub fn position_at(&self, at: Instant) -> Time {
        self.report_at(at).position(at)
    }

    /// What somebody heard at a moment.
    pub fn heard_at(&self, at: Instant) -> Option<Time> {
        let heard = &self.room.heard;
        let next = heard.partition_point(|heard| heard.at <= at);
        let last = heard.get(next.checked_sub(1)?)?;
        let is_now = at.since(last.at) < 3_000_000;
        time(last.frame).filter(|_| is_now)
    }

    /// Whether anything was heard between two moments.
    pub fn is_heard(&self, from: Instant, to: Instant) -> bool {
        let heard = &self.room.heard;
        let first = heard.partition_point(|heard| heard.at < from);
        let mut heard = heard[first..].iter().take_while(|heard| heard.at < to);
        heard.any(|heard| heard.frame > 0)
    }

    /// What was seen between two moments, with the moments of the refreshes.
    pub fn seen(&self, from: Instant, to: Instant) -> Vec<(Instant, Option<Sight>)> {
        let screen = self.bulb.screen.borrow();
        let first = screen.seen.partition_point(|(at, _)| *at < from);
        let seen = screen.seen[first..].iter();
        seen.take_while(|(at, _)| *at < to).copied().collect()
    }

    /// How far a picture was from what was heard with it, at most. Each one lasts so long.
    /// If there was no sound, the clock counts.
    pub fn worst(&self, from: Instant, to: Instant, lasting: Time) -> Time {
        let to = to.min(self.now);
        let off = self.seen(from, to).into_iter().map(|(at, sight)| {
            let position = self.heard_at(at).unwrap_or_else(|| self.position_at(at));
            let Some(Sight { present, .. }) = sight else {
                return Time::MAX;
            };
            (present - position).max(position - present - lasting)
        });
        off.max().unwrap_or(Time::MAX).max(Time::ZERO)
    }
}
