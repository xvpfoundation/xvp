//! Somebody who watches a film all the time, and knows what was promised.
//!
//! This does not look into the renderer. It knows what the player and the viewer have said,
//! what was opened and what broke, and what is seen and heard. A promise counts as long as
//! nothing outside is wrong, so whatever takes its time gives everybody a new start.

use super::{Note, Theater, index, time};
use crate::{
    playback::{Format, Lane},
    render::{
        Complaint, Fault, Instant, Message, Trouble, Wish,
        lane::is_alike,
        scaled,
        testing::{Heard, RATE, Skill},
    },
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::Duration,
};
use xvp_core::time::Time;

/// The picture of a place is on the display after this time, if the film stands there.
const SOON: Duration = Duration::from_millis(1000);
/// The same with a decoder that is still busy, or does not work.
const LATE: Duration = Duration::from_millis(6000);
/// The clock never stands for longer than this. A slow decoder needs so long if it has to begin
/// twice, because it cannot get what comes between two key pictures.
const PATIENCE: Duration = Duration::from_millis(2500);
/// The same if a device is stuck. One half waits 4 s for its picture, and 5 s for the other.
const LIMIT: Duration = Duration::from_millis(9500);
/// A half that has waited so long goes on without what is missing.
const WAITED: Duration = Duration::from_millis(3900);
/// Between the end of a pause of a busy decoder and the next answer.
const BUSY: Duration = Duration::from_millis(1500);
/// What a device has already is heard for so long after a seek.
const ECHO: Duration = Duration::from_millis(600);
/// The sound needs so long to join in when it was away.
const AWAY: Duration = Duration::from_millis(3000);
/// If it takes longer than this to open something for the sound, the next recording can
/// begin too late. There is only so much of the one before.
const STORE: Time = Time::from_millis(150);
/// When one device follows another one, both of them can be heard for a moment.
const TOGETHER: Duration = Duration::from_millis(100);
/// If a decoder is behind when somebody pauses, the picture can be this old.
const BEHIND: Time = Time::from_millis(250);
/// A decoder can hold back so much until more packets come.
const HELD: Time = Time::from_millis(400);
/// What broke in one place says nothing about another one that is so far away.
const ELSEWHERE: Time = Time::from_millis(13_000);
/// The display gets a picture so long before anybody sees it.
const AHEAD: Duration = Duration::from_millis(52);
/// Files round their times.
const SLIP: Time = Time::from_millis(1);
/// Nobody hears it if so little of the sound is missing where two pieces of it meet.
const LITTLE: Time = Time::from_millis(2);
/// So much of the sound can be missing at the start of a place.
const MISSING: Time = Time::from_millis(15);
/// Once playback has come so far one can tell. Nobody may know how late a device is.
const BEGUN: Time = Time::from_millis(800);

#[derive(Debug)]
pub struct Judge {
    /// When something happened last that takes its time, and when somebody wanted something.
    event: Instant,
    order: Instant,
    /// When the picture decoder had something to do, and whether that works.
    busy: Instant,
    is_well: bool,

    /// How fast playback should go, the last pause, and the last one that is over.
    pub rate: f64,
    held: u32,
    released: u32,
    /// Since when it should go on from here.
    wanted: Option<Instant>,
    /// How many orders for the clock there were, and the last one with a place.
    orders: u32,
    placed: u32,
    goal: Time,
    since: Instant,
    /// The picture that the player wants to have seen first.
    choice: Option<Time>,
    /// The viewer went there. Otherwise playback goes on behind a hole of the film.
    is_elsewhere: bool,

    /// The place that was carried out, where playback is, and since when.
    place: u32,
    told: Time,
    moved: Instant,
    /// When playback has left the place, and whether the display has got a picture there.
    left: Option<Instant>,
    is_landed: bool,
    /// The first picture there can be another one, because something was wrong.
    is_excused: bool,

    /// What was handed out since the last flush, with its end.
    media: [BTreeMap<Time, Time>; 2],
    /// The packets of each lane that broke two decoders in a row, by the time to decode them,
    /// and whether what comes now needs one. Nobody gets to see or to hear any of that.
    pub odd: [Vec<Time>; 2],
    is_cut: [bool; 2],
    /// How many decoders were opened since the last one was found.
    opened: [usize; 2],
    is_dry: [bool; 2],
    has_ended: bool,
    is_refused: bool,

    /// How many pictures and how much sound was judged already.
    given: usize,
    heard: usize,
    /// The last samples in their order, and the one before them.
    recent: VecDeque<Heard>,
    last: Option<u32>,
    /// Other samples than the next ones can follow until this moment.
    jumps: Instant,
    /// When the sound was in trouble last, and when it was heard.
    trouble: Instant,
    loud: Instant,
    /// How much was heard before the last seek, and whether the first sound of the place was
    /// not judged yet.
    first: usize,
    is_silent: bool,

    /// How many decoders of each lane and how many sound devices the halves can still ask
    /// for: one for each format since the last place, and one for each that died.
    credit: [usize; 3],
    formats: [Option<Arc<Format>>; 2],
    /// What they wanted to decode last.
    tried: [Option<Arc<Format>>; 2],
    /// Whether they gave everything back, and got nothing since then.
    is_empty: [bool; 2],
    /// How many sound devices died and were not replaced. Nobody may have noticed yet.
    dead: usize,
    /// Where decoders of each lane broke since somebody gave up. Some can break anywhere.
    broken: [Vec<Option<Time>>; 2],
}

impl Default for Judge {
    fn default() -> Self {
        let start = Instant::from_nanos(0);
        Self {
            event: start,
            order: start,
            busy: start,
            is_well: true,
            rate: 0.,
            held: 0,
            released: 0,
            wanted: None,
            orders: 0,
            placed: 0,
            goal: Time::ZERO,
            since: start,
            choice: None,
            is_elsewhere: false,
            place: 0,
            told: Time::ZERO,
            moved: start,
            left: None,
            is_landed: false,
            is_excused: false,
            media: Default::default(),
            odd: Default::default(),
            is_cut: [false; 2],
            opened: [0; 2],
            is_dry: [true; 2],
            has_ended: false,
            is_refused: false,
            given: 0,
            heard: 0,
            recent: VecDeque::new(),
            last: None,
            jumps: start,
            trouble: start,
            loud: start,
            first: 0,
            is_silent: false,
            credit: [0; 3],
            formats: Default::default(),
            tried: Default::default(),
            is_empty: [true; 2],
            dead: 0,
            broken: Default::default(),
        }
    }
}

impl Judge {
    /// Somebody outside says something to one half.
    pub fn hear(&mut self, lane: Lane, note: &Note, missing: &[&str], now: Instant) {
        let at = index(lane);
        match note {
            Note::Player(Message::Packet(packet)) => {
                // Nothing lasts longer than until the next one begins.
                let mut before = self.media[at].range_mut(..packet.present);
                if let Some((_, end)) = before.next_back() {
                    *end = packet.present.min(*end);
                }
                self.is_cut[at] &= !packet.key;
                self.is_cut[at] |= self.odd[at].contains(&packet.decode);
                let is_missing = missing.contains(&packet.format.track.codec) || self.is_cut[at];
                if packet.shown && !is_missing && !(self.is_refused && lane == Lane::Picture) {
                    let end = packet.present + packet.duration;
                    self.media[at].insert(packet.present, end);
                }
                if packet.at_once {
                    self.choice = Some(packet.present);
                }
                if std::mem::take(&mut self.is_dry[at]) {
                    self.event = self.event.max(now);
                }
                return;
            }
            Note::Player(Message::Dry { ended }) => {
                self.is_dry[at] = true;
                self.has_ended = *ended;
                return;
            }
            Note::Player(Message::Flush) => {
                self.media[at].clear();
                (self.is_dry[at], self.is_cut[at]) = (true, false);
                match lane {
                    Lane::Picture => (self.is_refused, self.choice) = (false, None),
                    Lane::Sound => {
                        self.jumps = self.jumps.max(now + AWAY);
                        // Nor does anybody hear it who then chooses other sound.
                        self.is_silent = false;
                    }
                }
            }
            // The other half gets the same.
            Note::Player(Message::Clock { .. }) if lane == Lane::Sound => return,
            Note::Player(Message::Clock { rate, at }) => {
                let is_other = *rate > 0. && self.rate > 0. && *rate != self.rate;
                if is_other && now > self.loud + TOGETHER {
                    // Sound that is about to join in has another place now.
                    self.miss(now);
                }
                self.rate = *rate;
                self.orders += 1;
                if let Some(goal) = at {
                    (self.placed, self.goal, self.since) = (self.orders, *goal, now);
                    self.wanted = None;
                    self.is_excused = false;
                }
            }
            Note::Player(Message::Release(number)) => self.released = *number,
            Note::Hold(number) => self.held = *number,
            Note::Window(_) => self.credit[0] += 1,
            Note::Rest => self.credit[0] += 1,
            Note::Route(_) => self.miss(now),
            Note::Cue(_) | Note::Word(_) | Note::Decoder(_) | Note::Device(_) => return,
        }
        (self.event, self.order) = (self.event.max(now), now);
        let since = self.is_wanted().then_some(now);
        self.wanted = since.map(|now| self.wanted.unwrap_or(now));
    }

    /// A half hears something from the player.
    pub fn take(&mut self, lane: Lane, message: &Message) {
        let at = index(lane);
        match message {
            Message::Flush => self.is_empty[at] = true,
            Message::Packet(packet) => {
                self.is_empty[at] = false;
                let last = self.formats[at].replace(packet.format.clone());
                if last.is_none_or(|last| last.track != packet.format.track) {
                    // It needs another decoder, and perhaps another device.
                    self.credit[at] += 1;
                    self.credit[2] += at;
                }
            }
            Message::Clock { at: Some(_), .. } if self.is_empty[at] => {
                // The viewer goes somewhere else. What broke before is still to be replaced.
                self.formats[at] = None;
                if lane == Lane::Picture {
                    self.is_elsewhere = true;
                    self.credit[0] = usize::from(!self.is_well);
                } else {
                    self.dead = self.dead.min(1);
                    (self.credit[1], self.credit[2]) = (0, self.dead);
                }
            }
            _ => {}
        }
    }

    /// A half asks for a decoder. One that is not the best is only for what the one before
    /// could not do.
    pub fn wish(&mut self, lane: Lane, wish: &Wish) {
        let last = self.tried[index(lane)].replace(wish.packet.format.clone());
        let is_same = last.is_some_and(|last| is_alike(&last, &wish.packet.format));
        let codec = wish.packet.format.track.codec;
        assert!(
            wish.choice == 0 || is_same,
            "{codec} begins with a worse decoder"
        );
        self.need(index(lane));
    }

    /// A half asks for a decoder of its lane, or for a sound device, which is number two.
    pub fn need(&mut self, at: usize) {
        let what = ["picture decoder", "sound decoder", "sound device"][at];
        assert!(self.credit[at] > 0, "nobody needs another {what}");
        self.credit[at] -= 1;
    }

    /// Nobody can do anything until this moment.
    pub fn wait(&mut self, until: Instant) {
        (self.event, self.order) = (self.event.max(until), self.order.max(until));
    }

    /// The sound has a reason to be missing.
    pub fn miss(&mut self, now: Instant) {
        self.trouble = now;
        self.jumps = self.jumps.max(now + AWAY);
    }

    /// Somebody opens something for the sound until this moment.
    pub fn open(&mut self, until: Instant, now: Instant) {
        let time = Time::from_micros(until.since(now) / 1000);
        if scaled(time, self.rate.max(1.)) > STORE {
            self.jumps = self.jumps.max(until + AWAY);
        }
    }

    /// So many sound devices died. One can be there already for what comes next.
    pub fn lost_devices(&mut self, count: usize, now: Instant) {
        self.dead += count;
        self.credit[2] += count;
        self.miss(now);
    }

    /// The decoder of a lane goes away, and nobody inside is to blame.
    pub fn lost_decoder(&mut self, lane: Lane, now: Instant) {
        self.credit[index(lane)] += 1;
        self.broken[index(lane)].push(Some(self.told));
        self.event = self.event.max(now + BUSY);
        // The first picture can have been in it when playback began.
        self.is_excused |= lane == Lane::Picture;
    }

    /// The next picture decoder has these habits.
    pub fn trust(&mut self, skill: &Skill) {
        if skill.is_stuck || skill.breaks.is_some() || skill.poison.is_some() {
            self.credit[0] += 1;
            self.broken[0].push(None);
        }
    }

    /// Somebody has tried to open a decoder.
    pub fn opened(&mut self, lane: Lane, fault: Option<Fault>, now: Instant) {
        let at = index(lane);
        self.event = self.event.max(now);
        let Some(fault) = fault else {
            self.opened[at] += 1;
            return;
        };
        if fault != Fault::Busy {
            self.broken[at].push(Some(self.told));
        }
        if matches!(fault, Fault::Busy | Fault::Missing) {
            // The next try comes after a pause.
            self.event = self.event.max(now + BUSY);
        }
        self.credit[at] += 1;
        if lane == Lane::Sound {
            self.miss(now);
        }
    }

    pub fn installed(&mut self, is_there: bool, now: Instant) {
        self.event = self.event.max(now);
        if is_there {
            self.dead = self.dead.saturating_sub(1);
        } else {
            self.credit[2] += 1;
            self.miss(now);
        }
    }

    /// The half with the sound gave everything back. It needs its time to get that again.
    pub fn rested(&mut self, now: Instant) {
        self.event = self.event.max(now + BUSY);
        (self.credit[1], self.credit[2]) = (self.credit[1] + 1, self.credit[2] + 1);
    }

    /// A half goes on without these packets. It takes two decoders to find each one.
    pub fn leave_out(&mut self, lane: Lane, odd: Vec<Time>) {
        let at = index(lane);
        if odd != self.odd[at] {
            assert!(self.opened[at] >= 2, "{odd:?} are left out for nothing");
            (self.odd[at], self.opened[at]) = (odd, 0);
        }
    }

    /// What a half says went wrong.
    pub fn complain(&mut self, lane: Lane, complaint: &Complaint, choices: u32, missing: &[&str]) {
        let Trouble::Refused(format) = &complaint.trouble else {
            return;
        };
        let broken = std::mem::take(&mut self.broken[index(lane)]).into_iter();
        let is_here = |at: &Option<Time>| at.is_none_or(|at| at.is_near(self.told, ELSEWHERE));
        let broken = broken.filter(is_here).count();
        let codec = format.track.codec;
        assert!(
            missing.contains(&codec) || broken >= choices as usize,
            "{codec} is refused after {broken} decoders broke"
        );
        // Nobody gets to see or to hear what was handed out of it.
        self.media[index(lane)].clear();
        if lane == Lane::Picture {
            (self.is_refused, self.is_excused) = (true, true);
        }
    }

    /// Whether some media belongs to a position.
    fn has(&self, lane: Lane, position: Time) -> bool {
        let mut before = self.media[index(lane)].range(..=position);
        before.next_back().is_some_and(|(_, end)| *end > position)
    }

    /// Whether the decoder can still hold back the picture of a position.
    fn is_held(&self, position: Time) -> bool {
        let last = self.media[0].last_key_value().map(|(_, end)| *end);
        let has_more = last.is_some_and(|end| end > position + HELD);
        self.is_dry[0] && !self.has_ended && !has_more
    }

    /// Whether a picture belongs to a position.
    fn fits(&self, picture: Time, position: Time) -> bool {
        let end = self.media[0].get(&picture);
        picture <= position + SLIP && end.is_some_and(|end| *end > position)
    }

    /// Whether some sound between two samples was handed out.
    fn is_missing(&self, from: Time, to: Time) -> bool {
        let before = self.media[1].range(..to - LITTLE).next_back();
        before.is_some_and(|(_, end)| *end > from + LITTLE)
    }

    /// Whether playback should go on.
    fn is_wanted(&self) -> bool {
        self.rate > 0. && self.held <= self.released
    }

    /// For how long playback has stood still since a moment.
    fn stands(&self, since: Instant, now: Instant) -> Duration {
        let stands = now.since(since.max(self.moved));
        Duration::from_nanos(stands.max(0).unsigned_abs())
    }

    /// The half with the pictures has carried out so many orders.
    fn arrive(&mut self, orders: u32, now: Instant) {
        if orders >= self.placed && self.place != self.placed {
            let is_elsewhere = std::mem::take(&mut self.is_elsewhere);
            if is_elsewhere {
                // Playback does not begin here before the sound is there.
                self.jumps = self.trouble + AWAY;
                (self.first, self.is_silent) = (self.heard, true);
            } else if self.left.is_some() {
                // Sound that was about to join in before the hole still is.
                self.is_silent = self.moved >= self.jumps;
            }
            (self.place, self.told, self.moved) = (self.placed, self.goal, now);
            // The picture of the place before is still a good one behind a hole.
            (self.left, self.is_landed) = (None, !is_elsewhere);
        }
    }

    /// Playback has come this far within its place.
    fn follow(&mut self, position: Time, now: Instant) {
        let told = self.told;
        assert!(
            position >= told,
            "playback goes from {told:?} to {position:?}"
        );
        if position > told {
            if self.left.is_none() {
                self.left = Some(now);
                let has_waited = self.wanted.is_some_and(|since| now >= since + WAITED);
                self.is_excused |= has_waited || !self.has(Lane::Picture, self.goal);
                if has_waited {
                    self.miss(now);
                }
            }
            (self.told, self.moved) = (position, now);
        }
    }
}

impl Theater {
    /// See how everything is after something has happened.
    pub(super) fn look(&mut self) {
        let now = self.now;
        let is_blocked = self.threads.iter().any(|thread| thread.busy > now);
        let has_window = self.screen().is_open();
        let eye = self.projector.decoder();
        let is_well = eye.as_ref().map(|eye| eye.skill.is_well());
        let has_work = eye.is_some_and(|eye| eye.next_change().is_some());
        let (orders, position) = (self.report().orders, self.position());
        // Nobody can know that before it has to play.
        let mut tracks = self.room.tracks().into_iter();
        let is_dead = tracks.any(|track| track.borrow().is_dead);
        let judge = &mut self.judge;
        judge.arrive(orders, now);
        if is_blocked {
            judge.wait(now);
        }
        if self.threads[index(Lane::Sound)].busy > now || judge.dead > 0 || is_dead {
            judge.miss(now);
        }
        judge.is_well = is_well.unwrap_or(judge.is_well);
        if has_work || !judge.is_well {
            judge.busy = now;
        }
        judge.is_excused |= is_blocked || !has_window;
        let is_there = judge.place == judge.placed;
        if is_there {
            judge.follow(position, now);
        }
        if judge.is_wanted() {
            let (quiet, all) = (
                judge.stands(judge.event, now),
                judge.stands(judge.order, now),
            );
            // The decoder can wait for the next packet with the first picture.
            let is_held = judge.left.is_none() && judge.is_held(position);
            let is_right = (quiet < PATIENCE || !judge.is_well || is_held) && all < LIMIT;
            assert!(is_right, "the clock stands at {position:?} for {quiet:?}");
        }
        let quiet = judge.stands(judge.event, now);
        let is_idle = judge.stands(judge.busy, now) > SOON;
        let is_late = quiet > LATE || (quiet > SOON && is_idle);
        let is_out = judge.has(Lane::Picture, position) && !judge.is_held(position);
        if is_late && is_there && has_window && is_out {
            let seen = self
                .bulb
                .screen
                .borrow()
                .seen
                .last()
                .and_then(|seen| seen.1);
            let is_right = seen.is_some_and(|seen| {
                let is_near = seen.present <= position && seen.present + BEHIND >= position;
                judge.fits(seen.present, position) || (judge.left.is_some() && is_near)
            });
            assert!(is_right, "{seen:?} is seen for {quiet:?} at {position:?}");
        }
        self.listen();
    }

    /// The half with the pictures has done something. The first one that the display gets
    /// after a seek is the one of the place.
    pub(super) fn look_at_first(&mut self) {
        let (orders, soon) = (self.report().orders, self.position_at(self.now + AHEAD));
        let screen = self.bulb.screen.borrow();
        let judge = &mut self.judge;
        judge.arrive(orders, self.now);
        let first = screen.given.get(judge.given).copied();
        judge.given = screen.given.len();
        let is_there = judge.place == judge.placed && !judge.is_landed;
        if let Some(first) = first.filter(|_| is_there) {
            judge.is_landed = true;
            let goal = judge.goal;
            let is_excused = !judge.has(Lane::Picture, goal);
            let is_excused = is_excused || (judge.is_excused && soon > goal);
            let is_choice = judge.choice == Some(first.present);
            // The picture of the place before can be the right one here, too.
            let seen = screen.seen.last().and_then(|(_, sight)| *sight);
            let has_it = seen.is_some_and(|seen| judge.fits(seen.present, goal));
            let is_right = has_it || is_choice || judge.fits(first.present, goal) || is_excused;
            assert!(is_right, "{first:?} is the first picture at {goal:?}");
        }
    }

    /// Each sample is heard once.
    fn listen(&mut self) {
        let judge = &mut self.judge;
        while let Some(heard) = self.room.heard.get(judge.heard)
            && heard.at <= self.now
        {
            judge.heard += 1;
            // Zero is silence.
            if heard.frame > 0 {
                judge.loud = heard.at;
                let recent = &mut judge.recent;
                let place = recent.partition_point(|other| other.frame < heard.frame);
                recent.insert(place, *heard);
            }
        }
        let is_echo = judge.left.is_none_or(|left| self.now < left + ECHO);
        if is_echo || self.now < judge.jumps {
            judge.recent.clear();
            judge.last = None;
        }
        let is_settled = |heard: &mut Heard| heard.at + TOGETHER <= self.now;
        while let Some(heard) = judge.recent.pop_front_if(is_settled) {
            let Some(last) = judge.last.replace(heard.frame) else {
                continue;
            };
            let (last, at) = (time(last), time(heard.frame));
            let is_next = last.zip(at).is_some_and(|(last, at)| {
                // The last sample lasts, too.
                let end = last + RATE.time(1);
                at > last && (at <= end + LITTLE || !judge.is_missing(last, at))
            });
            assert!(is_next, "{at:?} is heard after {last:?}");
        }
        // And the first one is that of the place.
        let begun = judge.goal + scaled(BEGUN, judge.rate.max(1.));
        let is_time = judge.place == judge.placed && judge.told >= begun;
        if judge.is_silent && is_time {
            judge.is_silent = false;
            let heard = &self.room.heard[judge.first.min(judge.heard)..judge.heard];
            let heard = heard.iter().filter_map(|heard| time(heard.frame));
            let goal = judge.goal;
            let own = heard.filter(|at| *at >= goal - SLIP);
            let first = own.fold(judge.told, Time::min);
            let is_whole = first <= goal + MISSING || !judge.is_missing(goal, first);
            // Or it was not here when playback began, and joined in.
            let mut own = judge.media[1].range(..first);
            let own = own.find(|(_, end)| **end > goal).map(|(from, _)| *from);
            let has_joined = own.is_some_and(|from| from > goal + STORE);
            let is_excused = has_joined || judge.trouble + SOON >= judge.since;
            assert!(
                is_whole || is_excused,
                "the sound at {goal:?} begins at {first:?}"
            );
        }
    }
}
