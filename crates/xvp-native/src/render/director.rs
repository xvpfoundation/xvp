//! Carries out what a player wants, with the two halves that show and play it.
//!
//! The player gives its orders at once, but the halves work on their own and get to them a
//! little later. Until then the position is still the old one, what they complain about can
//! be over already, and a viewer who goes from picture to picture can be faster than they
//! are. This knows what is still on its way, so that neither side has to think of it.

mod aside;
mod queue;

use super::{
    lane::{Complaint, Message, Trouble, is_alike},
    scaled,
};
use crate::playback::{Event, Fetch, Format, Lane, News, Order, Player, Readers, Source};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use xvp_core::{engine::Preferences, time::Time};

/// A half gets this much at a time. It asks again long before that is over.
const PORTION: Time = Time::from_millis(1000);
/// Not every file says how long a packet lasts, so they are counted too.
const MANY: usize = 500;
/// Pictures that were too much for the device are left out for this long.
const SPARED: Duration = Duration::from_mins(5);
/// As long as playback stands still, it is of no use to look at it more often.
const CALM: Duration = Duration::from_millis(20);
/// A step from picture to picture waits until the halves are where the last one went, but
/// not longer than this.
const STEP: Duration = Duration::from_millis(50);
/// It takes this long until everybody stands still who has to wait for more media.
const HALT: Duration = Duration::from_millis(100);

/// How things are when something happens.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// The time on a clock that never stops, not even while the device sleeps.
    pub now: Duration,
    /// Where playback is, from [`Report::position`](super::Report::position).
    pub position: Time,
    /// How many orders for the clock were carried out by then, from the same report.
    pub orders: u32,
}

/// What somebody else has to do for the player.
#[derive(Debug)]
pub enum Errand {
    /// Download this.
    Fetch(Fetch),
    /// Give a download up and say nothing more about it.
    Cancel(u32),
    /// Find out which of these MIME types the device decodes, and answer with
    /// [`Event::Inspected`].
    Inspect(Vec<String>),
    /// Tell the application.
    Tell(News),
    /// Tell it that no decoder of the device can do this sound. The pictures go on without.
    Mute(Arc<Format>),
}

/// How a player stands to the halves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// It talks to them, or will once it follows somebody.
    Front,
    /// Somebody else talks to them, and the player waits where the goal is. See
    /// [`Director::step_aside`].
    Aside,
    /// Somebody else says how time goes, and all of this comes behind the end of that. See
    /// [`Director::lead`].
    Behind {
        /// How often each half had forgotten everything when it got this. None if it did not.
        joined: [Option<u32>; 2],
        /// Which order had set the position last when it began.
        placed: u32,
    },
}

/// What goes on between the player and one half.
#[derive(Debug)]
struct Side {
    /// It wants packets, and gets them as soon as there are any.
    is_hungry: bool,
    /// It knows that there are none for now, or none at all if this is true.
    dry: Option<bool>,
    /// How often it was told to forget everything, and whether it got anything since.
    flushes: u32,
    has_some: bool,
    /// The sound that no decoder can do. Nobody hands it out any more.
    refused: Vec<Arc<Format>>,
}

impl Default for Side {
    fn default() -> Self {
        Self {
            // It begins by itself.
            is_hungry: true,
            dry: None,
            flushes: 0,
            has_some: false,
            refused: Vec::new(),
        }
    }
}

impl Side {
    /// Whether it is known that no decoder can do this.
    fn refuses(&self, format: &Format) -> bool {
        self.refused.iter().any(|other| is_alike(other, format))
    }
}

/// What the halves have heard until now. Whoever talks to them next has to know it, see
/// [`Director::follow`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Heard {
    orders: u32,
    flushes: [u32; 2],
    spared: Option<(u32, Duration)>,
    latency: Option<Duration>,
}

impl Heard {
    /// How many orders for the clock there were.
    pub const fn orders(self) -> u32 {
        self.orders
    }

    /// It takes this long until something is heard, see [`Director::latency`].
    pub const fn latency(&mut self, latency: Duration) {
        self.latency = Some(latency);
    }

    /// Nobody talks to them for a while, so they forget everything. The last picture stays.
    pub fn silence(&mut self) -> [(Lane, Message); 4] {
        self.begin(Time::ZERO)
    }

    /// The messages that end what was there. Until somebody says more, playback stands still
    /// here.
    fn begin(&mut self, at: Time) -> [(Lane, Message); 4] {
        self.orders += 1;
        self.flushes = self.flushes.map(|flushes| flushes + 1);
        let clock = || Message::Clock {
            rate: 0.,
            at: Some(at),
        };
        [
            (Lane::Sound, Message::Flush),
            (Lane::Picture, Message::Flush),
            // The sound has to know this before the other half wants something from it.
            (Lane::Sound, clock()),
            (Lane::Picture, clock()),
        ]
    }
}

const fn index(lane: Lane) -> usize {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}

/// A player, and what it has to know about its two halves.
pub struct Director {
    player: Player,
    preferences: Preferences,
    /// Pictures of this height are too much for the device, until this time.
    spared: Option<(u32, Duration)>,
    sides: [Side; 2],
    has_pictures: bool,
    /// How long it takes until something is heard, once that is known, and how fast media
    /// was played last.
    latency: Option<Duration>,
    pace: f64,
    /// The sound comes so much later than the pictures, or earlier if this is negative. That
    /// is `shift` in the media at the speed that the viewer has chosen.
    delay: Time,
    speed: f64,
    shift: Time,

    /// Where the application wants to begin, or zero.
    start: Time,
    /// How many orders for the clock there were, and which one set the position last.
    orders: u32,
    placed: u32,
    goal: Time,
    /// How fast it was told to run.
    rate: f64,
    role: Role,
    /// The halves have one timeline for all that they play without a gap. This player begins
    /// there so much later than on its own.
    offset: Time,
    /// Where the player says that it ends, unless it is live.
    end: Option<Time>,

    /// How many pictures the viewer wants to go on, or back if negative.
    steps: i32,
    patience: Option<Duration>,
    /// Where playback was the last time that somebody looked, and when to look again at the
    /// earliest.
    seen: Option<Time>,
    calm: Duration,

    messages: VecDeque<(Lane, Message)>,
    errands: VecDeque<Errand>,
}

impl Director {
    /// A player for this source. It opens the source with the first event, which can be any.
    pub fn new(source: Source, preferences: Preferences) -> Self {
        let start = source.start.unwrap_or_default();
        let mut player = Player::new(source, preferences.clone());
        player.alone();
        Self {
            player,
            preferences,
            spared: None,
            sides: Default::default(),
            has_pictures: false,
            latency: None,
            pace: 1.,
            delay: Time::ZERO,
            speed: 1.,
            shift: Time::ZERO,
            start,
            orders: 0,
            placed: 0,
            goal: start,
            rate: 0.,
            role: Role::Front,
            offset: Time::ZERO,
            end: None,
            steps: 0,
            patience: None,
            seen: None,
            calm: Duration::ZERO,
            messages: VecDeque::new(),
            errands: VecDeque::new(),
        }
    }

    /// There is another reader for files that those of the core do not understand, see
    /// [`Player::invite`]. Call this right after [`Self::new`].
    pub fn invite(&mut self, readers: Readers) {
        self.player.invite(readers);
    }

    /// Begin with what the player before this one knows about the connection, see
    /// [`Player::expect`]. Call this before the first event.
    pub fn expect(&mut self, before: &Self) {
        self.player.expect(&before.player);
    }

    /// What the halves have heard, once all messages are there.
    pub fn heard(&self) -> Heard {
        Heard {
            orders: self.orders,
            flushes: self.sides.each_ref().map(|side| side.flushes),
            spared: self.spared,
            latency: self.latency,
        }
    }

    /// Talk to the halves from now on, in the place of somebody else. They forget what they
    /// have, but the last picture stays on the display until there is another one. If this
    /// one has a source open already, its first packets come right behind. It does not play
    /// before somebody says so.
    pub fn follow(&mut self, mut before: Heard, moment: Moment) {
        for message in before.begin(self.start).into_iter().rev() {
            self.messages.push_front(message);
        }
        // They have counted what the others told them.
        self.orders += before.orders;
        self.placed += before.orders;
        for (side, flushes) in self.sides.iter_mut().zip(before.flushes) {
            side.flushes += flushes;
        }
        if let Some(latency) = before.latency {
            self.latency(latency);
        }
        self.spared = before.spared;
        if self.spared.is_some() {
            self.prefer(moment);
        }
    }

    /// The player, for everybody who wants to know how things are.
    pub const fn player(&self) -> &Player {
        &self.player
    }

    // What happens.

    /// Something happened, except for what the functions below are there for. Afterwards take
    /// all [messages](Self::message) and [errands](Self::errand).
    pub fn handle(&mut self, event: Event<'_>, moment: Moment) {
        match event {
            Event::Prefer(preferences) => {
                self.preferences = preferences;
                return self.prefer(moment);
            }
            Event::Rate(speed) => {
                self.tell(event, moment);
                self.speed = speed;
                return self.shift(moment);
            }
            Event::Play | Event::Seek(_) => self.steps = 0,
            _ => {}
        }
        self.tell(event, moment);
    }

    /// The viewer wants to play. This ends the pause with this number and all before it, see
    /// [`Projector::hold`](super::Projector::hold).
    pub fn play(&mut self, pause: u32, moment: Moment) {
        self.handle(Event::Play, moment);
        self.send(Lane::Picture, Message::Release(pause));
    }

    /// The viewer wants to see the next picture, or the one before.
    pub fn step(&mut self, forward: bool, moment: Moment) {
        self.steps += if forward { 1 } else { -1 };
        self.walk(moment);
    }

    /// A half wants more packets.
    pub fn supply(&mut self, lane: Lane) {
        let side = &mut self.sides[index(lane)];
        if side.dry != Some(true) {
            (side.is_hungry, side.dry) = (true, None);
            self.serve(lane);
        }
    }

    /// Something went wrong in a half.
    pub fn complain(&mut self, lane: Lane, complaint: Complaint, moment: Moment) {
        let side = &mut self.sides[index(lane)];
        if complaint.flushes != side.flushes {
            // It got everything anew in the meantime.
            return;
        }
        match complaint.trouble {
            Trouble::Lost => {
                self.flush(lane);
                self.tell(Event::Lost(lane), moment);
            }
            // Silence is better than nothing, and something else can follow.
            Trouble::Refused(format) if lane == Lane::Sound && self.has_pictures => {
                side.refused.push(format.clone());
                self.errands.push_back(Errand::Mute(format));
            }
            Trouble::Refused(_) => {
                // It gets nothing more before the player begins again.
                (side.is_hungry, side.dry) = (false, Some(true));
                self.send(lane, Message::Dry { ended: true });
                self.tell(Event::Refused(lane), moment);
            }
        }
    }

    /// Pictures of this height are too much for the device.
    pub fn spare(&mut self, height: u32, moment: Moment) {
        let least = self.spared.map_or(height, |(least, _)| least.min(height));
        self.spared = Some((least, moment.now + SPARED));
        self.prefer(moment);
    }

    /// It takes this long until something is heard, as [`Speaker::latency`] says. A device
    /// is so much ahead of the position, so a pause for more media has to begin that much
    /// before the end. Say so whenever it changes.
    ///
    /// [`Speaker::latency`]: super::Speaker::latency
    pub fn latency(&mut self, latency: Duration) {
        self.latency = Some(latency);
        self.reserve(self.pace);
    }

    /// Let the sound come so much later than the pictures, or earlier if this is negative.
    /// That makes up for speakers that take longer than the device knows. After a change,
    /// there is none for a moment.
    pub fn delay(&mut self, delay: Time, moment: Moment) {
        self.delay = delay;
        self.shift(moment);
    }

    fn shift(&mut self, moment: Moment) {
        let shift = scaled(self.delay, self.speed);
        if std::mem::replace(&mut self.shift, shift) == shift {
            return;
        }
        self.reserve(self.pace);
        if self.has_pictures {
            // What the half has already would come at the old time.
            self.flush(Lane::Sound);
            self.tell(Event::Lost(Lane::Sound), moment);
        }
    }

    /// Time went by: the [deadline](Self::deadline) is over, or a half has carried out more
    /// orders for the clock.
    pub fn look(&mut self, moment: Moment) {
        let position = self.position(moment);
        let stands = self.seen.replace(position) == Some(position);
        self.calm = if stands {
            moment.now + CALM
        } else {
            Duration::ZERO
        };
        if self.spared.is_some_and(|(_, until)| until <= moment.now) {
            self.spared = None;
            self.prefer(moment);
        }
        self.walk(moment);
        self.tell(Event::Tick, moment);
    }

    /// When to look, if nothing else happens before.
    pub fn deadline(&self) -> Option<Duration> {
        // A reader that waits for its bytes is no idle look.
        let calm = if self.player.is_called() {
            Duration::ZERO
        } else {
            self.calm
        };
        let player = self.player.deadline().map(|at| at.max(calm));
        let spared = self.spared.map(|(_, until)| until);
        let all = [player, spared, self.patience];
        all.into_iter().flatten().min()
    }

    // What follows.

    /// The next message for one of the halves. All of them have to arrive at once, or at
    /// least in this order.
    pub fn message(&mut self) -> Option<(Lane, Message)> {
        self.messages.pop_front()
    }

    /// The next thing for somebody else to do.
    pub fn errand(&mut self) -> Option<Errand> {
        self.errands.pop_front()
    }

    /// Whether the display has got the picture of the last place where the player went, with
    /// this many orders carried out by then.
    pub const fn is_there(&self, landed: u32) -> bool {
        self.steps == 0 && landed >= self.placed
    }

    /// Which order for the clock set the position last. A report that has carried out fewer
    /// still tells the old one.
    pub const fn placed(&self) -> u32 {
        self.placed
    }

    /// Where that order goes.
    pub const fn goal(&self) -> Time {
        self.goal
    }

    /// How many orders for the clock there were.
    pub const fn orders(&self) -> u32 {
        self.orders
    }

    /// Whether the source has pictures, as far as anybody knows.
    pub const fn has_pictures(&self) -> bool {
        self.has_pictures
    }

    /// What the halves call the start of this player.
    pub const fn offset(&self) -> Time {
        self.offset
    }

    fn send(&mut self, lane: Lane, message: Message) {
        if self.role == Role::Front {
            self.messages.push_back((lane, message));
        }
    }

    /// Where playback is, or will be once the half with the pictures has heard of it.
    pub fn position(&self, moment: Moment) -> Time {
        if self.role != Role::Front || moment.orders < self.placed {
            self.goal
        } else {
            (moment.position - self.offset).max(Time::ZERO)
        }
    }

    fn tell(&mut self, event: Event<'_>, moment: Moment) {
        let position = self.position(moment);
        self.player.handle(event, moment.now, position);
        self.carry_out();
    }

    /// What the application wants, without the pictures that are too much for the device.
    fn wishes(&self) -> Preferences {
        let mut preferences = self.preferences.clone();
        let spared = self.spared.map(|(height, _)| height);
        preferences.overload = preferences.overload.into_iter().chain(spared).min();
        preferences
    }

    fn prefer(&mut self, moment: Moment) {
        self.tell(Event::Prefer(self.wishes()), moment);
    }

    /// Faster playback takes that much more media in the same time, and so does sound that
    /// comes earlier.
    fn reserve(&mut self, pace: f64) {
        self.pace = pace;
        let early = (Time::ZERO - self.shift).max(Time::ZERO);
        if self.latency.is_some() || early > Time::ZERO {
            let latency = self.latency.unwrap_or_default();
            let reserve = scaled((latency + HALT).into(), pace.max(1.));
            self.player.set_reserve(reserve + early);
        }
    }

    /// An order for the clock.
    fn order(&mut self, rate: f64, at: Option<Time>) {
        self.orders += 1;
        self.rate = rate;
        if rate > 0. && rate != self.pace {
            self.reserve(rate);
        }
        if let Some(goal) = at {
            (self.placed, self.goal) = (self.orders, goal);
        }
        let at = at.map(|at| at + self.offset);
        if at.is_some() {
            // It has to know this before the other half wants something from it.
            self.send(Lane::Sound, Message::Clock { rate, at });
        }
        self.send(Lane::Picture, Message::Clock { rate, at });
    }

    fn walk(&mut self, moment: Moment) {
        if self.steps == 0 {
            self.patience = None;
            return;
        }
        let is_there = moment.orders >= self.orders;
        let until = *self.patience.get_or_insert(moment.now + STEP);
        if !is_there && moment.now < until {
            return;
        }
        let position = self.position(moment);
        let step = self.player.step(self.steps > 0, moment.now, position);
        self.steps = step.map_or(0, |_| self.steps - self.steps.signum());
        self.patience = (self.steps != 0).then(|| moment.now + STEP);
        self.carry_out();
    }

    fn carry_out(&mut self) {
        while let Some(order) = self.player.poll() {
            match order {
                Order::Flush(lane) => self.flush(lane),
                Order::Supply(lane) => self.serve(lane),
                Order::Clock { rate, at } => self.order(rate, at),
                Order::Fetch(fetch) => self.errands.push_back(Errand::Fetch(fetch)),
                Order::Cancel(id) => self.errands.push_back(Errand::Cancel(id)),
                Order::Inspect(formats) => self.errands.push_back(Errand::Inspect(formats)),
                Order::Tell(news) => {
                    match &news {
                        News::Offer(offer) => self.has_pictures = !offer.pictures.is_empty(),
                        News::Timeline { end, live, .. } => self.end = (!live).then_some(*end),
                        _ => {}
                    }
                    self.errands.push_back(Errand::Tell(news));
                }
            }
        }
        for lane in Lane::ALL {
            self.serve(lane);
        }
    }

    /// A half has to forget everything, and gets it again.
    fn flush(&mut self, lane: Lane) {
        let side = &mut self.sides[index(lane)];
        side.flushes += 1;
        side.has_some = false;
        (side.is_hungry, side.dry) = (true, None);
        self.send(lane, Message::Flush);
    }

    /// Hand out packets if the half wants some. If there are none, it hears that once, and
    /// need not ask again.
    fn serve(&mut self, lane: Lane) {
        let is_open = self.role == Role::Front || self.has_joined(lane);
        let side = &mut self.sides[index(lane)];
        if !side.is_hungry || !is_open {
            return;
        }
        let mut given = Time::ZERO;
        for _ in 0..MANY {
            let mut all = std::iter::from_fn(|| self.player.next(lane));
            let Some(mut packet) = all.find(|packet| !side.refuses(&packet.format)) else {
                let ended = self.player.is_through(lane);
                if side.dry.is_none_or(|told| ended && !told) {
                    side.dry = Some(ended);
                    self.messages.push_back((lane, Message::Dry { ended }));
                }
                return;
            };
            if lane == Lane::Sound && self.has_pictures {
                packet.present += self.shift;
            }
            packet.decode += self.offset;
            packet.present += self.offset;
            if self.role != Role::Front {
                // The decoder begins anew, and nobody waits for the first picture before it is
                // due.
                packet.fresh |= !side.has_some;
                packet.at_once = false;
            }
            given += packet.duration;
            (side.has_some, side.dry) = (true, None);
            self.messages.push_back((lane, Message::Packet(packet)));
            if given >= PORTION {
                break;
            }
        }
        side.is_hungry = false;
    }
}

#[cfg(test)]
mod tests;
