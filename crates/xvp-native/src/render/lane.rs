//! One decoder after the other, for the pictures or for the sound.
//!
//! Devices have few decoders, and they fail in many ways: they are busy, the system takes
//! them away, they break on a stream that others can play, or they go silent. And a stream
//! can have a packet that breaks all of them. So there is always a next step: wait, open it
//! again, leave that packet out, take another one, and only then give up.

use super::{
    clock::Instant,
    intake::{Intake, Join, Task},
    post::BEAT,
};
use crate::playback::{Format, Packet};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use xvp_core::time::Time;

/// When all decoders of a device are busy, one can be free after this time. Each pause is
/// twice as long as the one before.
const PAUSE: Duration = Duration::from_millis(100);
/// After so many pauses, another kind of decoder can do it, if there is one.
const PAUSES: u32 = 4;
/// If there is none, somebody else can still need the decoders for long. So ask them again
/// after this time, for as long as it takes.
const LAST_PAUSE: Duration = Duration::from_secs(1);
/// The system takes a decoder away because something else needs it. It does so for longer.
const LONG_PAUSE: Duration = Duration::from_millis(500);
/// A decoder that gives nothing for this long, although it has to, never will.
const PATIENCE: Duration = Duration::from_secs(3);
/// Not every decoder says that it has given out everything. If nothing more comes for this
/// long, that was it.
const LAST: Duration = Duration::from_millis(200);
/// Unless something is still missing. Then it is only slow.
const MISSING: Duration = Duration::from_secs(1);
/// So many packets for nothing are too many. The longest order that any codec has for its
/// pictures is 16, and some devices work on several at a time.
const HUNGER: u32 = 40;
/// A decoder that broke once can be opened again. If it breaks again within this time, it
/// is the wrong one for this stream, unless both of them broke at the same packet.
const AGAIN: Duration = Duration::from_secs(10);
/// What the decoders cannot do in one place says nothing about one that is further away.
const AROUND: Time = Time::from_millis(10_000);

/// What the player has for one lane, in this order.
#[derive(Clone, Debug)]
pub enum Message {
    /// It takes all packets back.
    Flush,
    /// Time goes on at this speed, or stands still if that is zero. If there is a position,
    /// it goes on from there.
    Clock {
        /// So many times as fast as usual.
        rate: f64,
        /// The new position.
        at: Option<Time>,
    },
    /// The next packet.
    Packet(Packet),
    /// It has no more packets for now, or none at all. It goes on by itself once it has.
    Dry {
        /// Whether nothing comes any more.
        ended: bool,
    },
    /// The viewer wants to play. The pause with this number is over, and so are the ones
    /// before it, see [`Projector::hold`](super::Projector::hold).
    Release(u32),
}

/// Something that turns packets into pictures or into sound.
///
/// What it gave out can outlive it. It is given back when it is dropped, and becomes void
/// when the decoder has to forget everything.
pub trait Decoder {
    /// A picture, or a block of sound.
    type Output;

    /// How a packet goes together with what the decoder got last.
    fn join(&self, last: &Format, next: &Packet) -> Join;

    /// Whether it can take a packet right now.
    fn has_room(&mut self) -> Result<bool, Fault>;

    /// Take a packet. What it makes of it has this time. It may ask for this only after it
    /// said that it has room.
    fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault>;

    /// No packet follows for now, so give out everything that is left. It has room for
    /// this word whenever it has room for a packet.
    fn drain(&mut self) -> Result<(), Fault>;

    /// Forget everything, and be ready for a key picture.
    fn flush(&mut self) -> Result<(), Fault>;

    /// The next thing that came out, if there is one.
    fn next(&mut self) -> Result<Option<Made<Self::Output>>, Fault>;

    /// How often to ask, if it cannot tell by itself that something has changed. As long as
    /// enough has come out of it, it is asked less often.
    fn interval(&self) -> Option<Duration> {
        None
    }
}

/// What comes out of a decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made<T> {
    /// A picture or a block of sound, with the time that its packet had.
    Output(i64, T),
    /// It has given out everything since [`Decoder::drain`].
    End,
}

/// Why there is no decoder, or not any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// There is none to spare at the moment, or this one was made too small. The same kind
    /// can do it a moment later.
    Busy,
    /// The system took it away.
    Taken,
    /// It cannot decode this, or it broke.
    Broken,
    /// There is no such decoder at all, nor any after it. Only an answer to a [`Wish`].
    Missing,
}

/// Somebody has to open a decoder. That takes time, so do it somewhere else.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    /// Tells it from the other wishes.
    pub number: u32,
    /// The first packet that it gets. It can say what its track leaves out.
    pub packet: Packet,
    /// How many decoders for this were tried already. The best one is number zero.
    pub choice: u32,
}

/// What went wrong.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// The decoder is gone, with everything that it had. Hand out the packets again.
    Lost,
    /// No decoder of this device can do this.
    Refused(Arc<Format>),
}

/// What the player has to know.
#[derive(Clone, Debug, PartialEq)]
pub struct Complaint {
    /// What went wrong.
    pub trouble: Trouble,
    /// How often the player had taken its packets back by then. If it did so again in the
    /// meantime, this does not matter any more.
    pub flushes: u32,
}

/// What happened in a lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<T> {
    /// A picture or a block of sound came out, with the time that its packet had.
    Made(i64, T),
    /// Everything came out. The next packet begins something new.
    End,
    /// The decoder takes the next packet. Give it with [`Lane::feed`].
    Room,
    /// There is nothing to do until something changes.
    Idle,
}

/// What tells a packet from all others, however often the player hands it out.
type Name = (u32, Time, usize);

/// The way of the packets of one lane through its decoders.
#[derive(Debug)]
pub struct Lane<D> {
    /// The packets that wait.
    pub intake: Intake,
    decoder: Option<D>,
    /// Counts the wishes.
    number: u32,
    wish: Option<Wish>,
    /// Which decoder to take, and what the last one was for: this kind of media, from here
    /// on. For anything else, the best one comes first.
    choice: u32,
    tried: Option<(Arc<Format>, Time)>,
    /// How often all decoders were busy.
    pauses: u32,
    /// Open none before this.
    pause: Option<Instant>,
    /// When a decoder broke last that had worked, and the packets that the last one had then.
    /// One of them can be the reason.
    broke: Option<Instant>,
    suspects: Vec<Name>,
    /// One of them broke when something else came than before, so they cannot change.
    is_rigid: bool,
    /// Each one that broke two decoders in a row. It is left out, and so is everything that
    /// needs it: whatever comes before the next key picture.
    poison: Vec<Name>,
    is_cut: bool,
    /// Whether anything came out of this one.
    works: bool,
    /// How many packets it took since then that are to be seen or heard.
    eaten: u32,
    /// The packets that it took after the last one that came out, and what that was.
    inside: VecDeque<(i64, Name, Arc<Format>)>,
    given: Option<Arc<Format>>,
    /// When it is given up, because nothing happens although it should, and when somebody
    /// looked at it last.
    due: Option<(Instant, Instant)>,
    /// What no decoder could do.
    refused: Option<Arc<Format>>,
    /// Packets that are still on their way are worth nothing, because the player begins
    /// again.
    is_lost: bool,
    trouble: Option<Trouble>,
    flushes: u32,
    /// The player knows that it should hand out packets.
    has_asked: bool,
}

impl<D> Default for Lane<D> {
    fn default() -> Self {
        Self {
            intake: Intake::default(),
            decoder: None,
            number: 0,
            wish: None,
            choice: 0,
            tried: None,
            pauses: 0,
            pause: None,
            broke: None,
            suspects: Vec::new(),
            is_rigid: false,
            poison: Vec::new(),
            is_cut: false,
            works: false,
            eaten: 0,
            inside: VecDeque::new(),
            given: None,
            due: None,
            refused: None,
            is_lost: false,
            trouble: None,
            flushes: 0,
            // It begins by itself.
            has_asked: true,
        }
    }
}

impl<D: Decoder> Lane<D> {
    /// The decoder that somebody has to open now, once.
    pub fn wish(&mut self) -> Option<Wish> {
        self.wish.take()
    }

    /// What the player has to know now, once.
    pub fn complaint(&mut self) -> Option<Complaint> {
        let flushes = self.flushes;
        let trouble = self.trouble.take()?;
        Some(Complaint { trouble, flushes })
    }

    /// Whether the player should hand out more packets than it did so far, when playback is
    /// at this position. It answers with packets, or says that there are none.
    pub fn asks(&mut self, position: Time) -> bool {
        let is_new = !self.has_asked && !self.is_lost && self.intake.is_hungry(position);
        self.has_asked |= is_new;
        is_new
    }

    /// The decoder that works at the moment.
    pub fn decoder(&mut self) -> Option<&mut D> {
        self.decoder.as_mut()
    }

    /// The player has handed out a packet.
    pub fn supply(&mut self, mut packet: Packet) {
        self.has_asked = false;
        if packet.key {
            // Nothing from before the gap matters any more.
            packet.fresh |= std::mem::take(&mut self.is_cut);
        }
        self.is_cut |= self.poison.contains(&name(&packet));
        // If nobody can decode it, it is not worth to try that again for each packet.
        let refused = self.refused.as_ref();
        let is_odd = self.is_cut || refused.is_some_and(|format| is_alike(format, &packet.format));
        if !self.is_lost && !is_odd {
            self.intake.supply(packet);
        }
    }

    /// The system had stopped the app until now, so nobody was slow in that time.
    pub fn thaw(&mut self) {
        self.due = None;
    }

    /// The player has no packets for now, or none at all.
    pub fn stop(&mut self, ended: bool) {
        self.has_asked = true;
        self.intake.stop(ended);
    }

    /// Whether something comes for which it is worth waiting.
    pub fn is_awaited(&self) -> bool {
        self.is_lost || self.intake.is_awaited() || (self.intake.is_fed() && self.eaten > 0)
    }

    /// Whether everything is thrown away until the player begins again.
    pub fn is_lost(&self) -> bool {
        self.is_lost
    }

    /// The player took everything back.
    pub fn clear(&mut self) {
        self.flushes += 1;
        self.empty();
        self.has_asked = true;
    }

    fn empty(&mut self) {
        self.intake.clear();
        self.due = None;
        self.eaten = 0;
        self.is_lost = false;
        self.is_cut = false;
        self.refused = None;
        self.trouble = None;
    }

    /// Nobody needs a decoder for a while.
    pub fn close(&mut self) {
        self.empty();
        self.decoder = None;
        if self.intake.is_opening() {
            self.number += 1;
            self.wish = None;
        }
        self.intake.closed();
    }

    /// A decoder that somebody wished for is there, or it is not. Nobody waits any more for
    /// one with another number.
    pub fn opened(&mut self, number: u32, decoder: Result<D, Fault>, now: Instant) {
        let is_awaited = self.intake.is_opening() && number == self.number;
        if !is_awaited {
            return;
        }
        self.due = None;
        match decoder {
            Ok(decoder) => {
                self.decoder = Some(decoder);
                self.works = false;
                self.eaten = 0;
                self.inside.clear();
                self.given = None;
                self.intake.opened();
            }
            Err(fault) => self.fail(fault, now),
        }
    }

    /// Close the decoder. If somebody still needs it, another one is opened, but not for
    /// this time.
    pub(super) fn fail(&mut self, fault: Fault, now: Instant) {
        // The packets that it had are gone with it.
        let is_lost = self.decoder.take().is_some() && self.intake.is_fed();
        if self.intake.is_opening() {
            // The one that comes is not wanted any more.
            self.number += 1;
            self.wish = None;
        }
        self.intake.closed();
        self.due = None;
        self.eaten = 0;
        let is_new = self.broke.is_none_or(|last| now - AGAIN > last);
        match fault {
            Fault::Busy => {
                if self.pauses < PAUSES {
                    self.pause = Some(now + PAUSE * (1 << self.pauses));
                } else {
                    self.choice += 1;
                }
                self.pauses += 1;
            }
            Fault::Taken => self.pause = Some(now + LONG_PAUSE),
            Fault::Broken => {
                let next = self.inside.back().map(|(.., format)| format);
                let change = self.given.as_ref().zip(next);
                self.is_rigid |= change.is_some_and(|(last, next)| !is_alike(last, next));
                let inside: Vec<_> = self.inside.drain(..).map(|(_, name, _)| name).collect();
                let both = inside.iter().find(|name| self.suspects.contains(name));
                // As long as none has ever worked, that says more about the decoders.
                if let Some(name) = both.filter(|_| self.broke.is_some()) {
                    // This was the reason, so nothing is wrong with the others.
                    self.poison.push(*name);
                    self.suspects.clear();
                    self.broke = Some(now);
                } else {
                    // One that got nothing says nothing about the packets.
                    if !inside.is_empty() {
                        self.suspects = inside;
                    }
                    if self.works && is_new {
                        self.broke = Some(now);
                    } else {
                        self.choice += 1;
                    }
                }
            }
            // That was the last one, and one of them was only busy.
            Fault::Missing if self.pauses > PAUSES => {
                (self.choice, self.pauses) = (0, PAUSES);
                self.pause = Some(now + LAST_PAUSE);
            }
            Fault::Missing => self.refuse(now),
        }
        if is_lost {
            self.lose();
        }
    }

    /// No decoder can do what the last one was for. If the player has gone on to something
    /// else in the meantime, nobody needs to know.
    fn refuse(&mut self, now: Instant) {
        let next = self.intake.front().filter(|next| self.has_tried(next));
        let is_suspect = next.is_some_and(|next| self.suspects.contains(&name(next)));
        if is_suspect && self.broke.is_none() {
            // None of them got beyond this packet, so it can be the reason. If the best one
            // breaks there again, they get another one.
            (self.choice, self.broke) = (0, Some(now));
            return;
        }
        let format = next.map(|next| next.format.clone());
        self.tried = None;
        if let Some(format) = format {
            self.intake.leave_out(|other| is_alike(&format, other));
            self.refused = Some(format.clone());
            self.trouble = Some(Trouble::Refused(format));
        }
    }

    /// When to decode the packets that are left out.
    #[cfg(test)]
    pub(super) fn left_out(&self) -> Vec<Time> {
        self.poison.iter().map(|(_, decode, _)| *decode).collect()
    }

    /// Something came out, so nothing is wrong with its packet, nor with those that went in
    /// before. Some devices change the times a little.
    fn acquit(&mut self, key: i64) {
        let inside = self.inside.iter().enumerate();
        let near = inside.min_by_key(|(_, (other, ..))| other.abs_diff(key));
        let Some((at, _)) = near else {
            return;
        };
        for (_, name, format) in self.inside.drain(..=at) {
            self.suspects.retain(|suspect| *suspect != name);
            self.given = Some(format);
        }
    }

    /// Whether the last decoder was for the same kind of media, and around the same place.
    fn has_tried(&self, packet: &Packet) -> bool {
        self.tried.as_ref().is_some_and(|(format, place)| {
            is_alike(format, &packet.format) && place.is_near(packet.present, AROUND)
        })
    }

    /// Pictures or sound are missing that the player has handed out already. It has to begin
    /// again.
    pub fn lose(&mut self) {
        self.intake.clear();
        self.is_lost = true;
        self.trouble = Some(Trouble::Lost);
    }

    /// Do the next thing. `is_used` tells whether nothing of what came out is still waiting
    /// for its moment, because it is worth nothing once the decoder has to forget.
    /// `is_missing` tells whether something that somebody wants to see or to hear did not
    /// come out yet. `follows` tells whether the decoder can go on with a packet, as far as
    /// that is not its own business.
    pub fn step(
        &mut self,
        is_used: bool,
        is_missing: bool,
        follows: impl Fn(&Packet) -> bool,
        now: Instant,
    ) -> Step<D::Output> {
        let step = self.work(is_used, is_missing, &follows, now);
        let step = step.and_then(|step| self.watch(step, is_used, is_missing, now));
        step.unwrap_or_else(|fault| {
            self.fail(fault, now);
            // Another one can be opened right away.
            let step = self.work(is_used, is_missing, &follows, now);
            step.unwrap_or(Step::Idle)
        })
    }

    fn work(
        &mut self,
        is_used: bool,
        is_missing: bool,
        follows: &impl Fn(&Packet) -> bool,
        now: Instant,
    ) -> Result<Step<D::Output>, Fault> {
        loop {
            let decoder = self.decoder.as_mut();
            let decoder = decoder.filter(|_| !self.intake.is_stale());
            match decoder.map(D::next).transpose()?.flatten() {
                Some(Made::Output(key, output)) => {
                    self.works = true;
                    self.eaten = 0;
                    self.acquit(key);
                    if self.pauses > PAUSES {
                        // The next time, the better one can be free again.
                        self.tried = None;
                    }
                    self.pauses = 0;
                    return Ok(Step::Made(key, output));
                }
                Some(Made::End) if self.intake.is_draining() => {
                    self.intake.drained();
                    return Ok(Step::End);
                }
                // Some say so more than once.
                Some(Made::End) | None => {}
            }
            let decoder = self.decoder.as_ref();
            // There is a better one for something else, or this one cannot change.
            let is_doubtful = self.choice > 0 || self.is_rigid;
            let task = self.intake.task(|last, next| {
                if is_doubtful && !is_alike(last, &next.format) {
                    return Join::Other;
                }
                let join = decoder.map_or(Join::On, |decoder| decoder.join(last, next));
                // If this one breaks as well, it has to be clear where it did.
                let is_suspect = next.key && self.suspects.contains(&name(next));
                match join {
                    Join::On if is_suspect || !follows(next) => Join::Anew,
                    join => join,
                }
            });
            let decoder = self.decoder.as_mut();
            match (task, decoder) {
                (Some(Task::Open), _) => {
                    if self.pause.is_none_or(|until| until <= now) {
                        self.open();
                    }
                    return Ok(Step::Idle);
                }
                (Some(Task::Feed), Some(decoder)) => {
                    let has_room = decoder.has_room()?;
                    return Ok(if has_room { Step::Room } else { Step::Idle });
                }
                (Some(Task::Drain), Some(decoder)) => {
                    if !decoder.has_room()? {
                        return Ok(Step::Idle);
                    }
                    decoder.drain()?;
                    self.intake.draining();
                }
                (Some(Task::Flush | Task::Close), Some(_)) if !is_used => {
                    return Ok(Step::Idle);
                }
                (Some(Task::Flush), Some(decoder)) => {
                    decoder.flush()?;
                    self.eaten = 0;
                    self.inside.clear();
                    self.intake.flushed(is_missing);
                }
                (Some(Task::Close), _) => {
                    self.decoder = None;
                    self.intake.closed();
                }
                _ => return Ok(Step::Idle),
            }
            // Whatever comes next has all of its time.
            self.due = None;
        }
    }

    fn open(&mut self) {
        let Some(packet) = self.intake.front().cloned() else {
            return;
        };
        if !self.has_tried(&packet) {
            (self.choice, self.pauses) = (0, 0);
        }
        let last = self.tried.replace((packet.format.clone(), packet.present));
        if last.is_none_or(|(last, _)| last.track.codec != packet.format.track.codec) {
            // Other decoders do this, and none of them broke yet.
            (self.broke, self.is_rigid) = (None, false);
        }
        self.pause = None;
        self.number += 1;
        self.wish = Some(Wish {
            number: self.number,
            packet,
            choice: self.choice,
        });
        self.intake.opening();
    }

    /// The decoder takes the next packet, which has this time. Only after [`Step::Room`].
    pub fn feed(&mut self, key: i64, now: Instant) {
        let (Some(decoder), Some(packet)) = (&mut self.decoder, self.intake.feed()) else {
            return;
        };
        self.eaten += u32::from(packet.shown);
        let inside = (key, name(&packet), packet.format.clone());
        self.inside.push_back(inside);
        self.due = None;
        if let Err(fault) = decoder.feed(&packet, key) {
            self.fail(fault, now);
        }
    }

    /// See whether something is stuck.
    fn watch(
        &mut self,
        step: Step<D::Output>,
        is_used: bool,
        is_missing: bool,
        now: Instant,
    ) -> Result<Step<D::Output>, Fault> {
        let is_draining = self.intake.is_draining();
        // It wants no packet although there is one, or it takes them for nothing.
        let is_owing = is_draining
            || (self.decoder.is_some() && self.intake.front().is_some())
            || self.eaten >= HUNGER;
        let is_due = self.intake.is_opening() || (is_used && is_owing);
        if !is_due || !matches!(step, Step::Idle) {
            self.due = None;
            return Ok(step);
        }
        // One that never gave anything has not come to an end.
        let is_over = is_draining && (self.works || !is_missing);
        let patience = match (is_over, is_missing) {
            (false, _) => PATIENCE,
            (true, true) => MISSING,
            (true, false) => LAST,
        };
        let (due, looked) = self.due.unwrap_or((now + patience, now));
        // Somebody looks at least once in a beat. If not, the system had stopped the app for a
        // moment, and nobody was slow in that time.
        let passed = Duration::from_nanos(now.since(looked).max(0).unsigned_abs());
        let due = due + passed.saturating_sub(BEAT);
        if now < due {
            self.due = Some((due, now));
            return Ok(step);
        }
        self.due = None;
        if is_over {
            self.eaten = 0;
            self.intake.drained();
            return Ok(Step::End);
        }
        // It works for others, or did a moment ago. But this one has to go, and nobody knows
        // whether that has to do with its packets.
        self.works = false;
        self.inside.clear();
        Err(Fault::Broken)
    }

    /// When to go on, if nothing else happens before. `calm` tells how long nobody misses
    /// what comes out next, or None if that is so until something happens. A decoder that
    /// calls by itself does so anyway.
    pub fn deadline(&self, now: Instant, calm: Option<Duration>) -> Option<Instant> {
        let is_more = self.intake.front().is_some();
        let decoder = self.decoder.as_ref();
        // The next decoder can only begin once this one has given out everything.
        let calm = if self.intake.is_draining() {
            Some(Duration::ZERO)
        } else {
            calm
        };
        // It has something to give, or did not have room for the next packet.
        let interval = decoder
            .and_then(D::interval)
            .filter(|_| self.intake.is_fed() || is_more);
        let interval = interval.zip(calm).map(|(often, calm)| often.max(calm));
        let pause = self.pause.filter(|_| is_more);
        // Whoever sleeps for longer takes that for a stop of the whole app.
        let due = self.due.map(|(due, _)| due.min(now + BEAT));
        let all = [interval.map(|interval| now + interval), pause, due];
        all.into_iter().flatten().min()
    }
}

fn name(packet: &Packet) -> Name {
    (packet.format.number, packet.decode, packet.data.size)
}

/// Whether the same decoders can do both.
pub(super) fn is_alike(one: &Format, other: &Format) -> bool {
    let kind = |format: &Format| {
        let track = &format.track;
        let size = (track.width, track.height);
        let sound = (track.sample_rate, track.channels);
        let special = (track.dolby, track.mirrored);
        (track.codec, track.profile, size, sound, special)
    };
    kind(one) == kind(other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{
        Lane as Kind,
        testing::{format, packet},
    };
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};
    use xvp_core::time::Time;

    const START: Instant = Instant::from_nanos(9_000_000_000);

    fn after(milliseconds: i64) -> Instant {
        START.shifted(milliseconds * 1_000_000)
    }

    /// What a decoder does wrong.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Flaw {
        /// It breaks with each of these packets.
        Breaks(&'static [i64]),
        /// It breaks after so many packets.
        Tires(u32),
        /// It takes no packet.
        Deaf,
        /// It takes packets for nothing.
        Mute,
        /// It never comes to an end.
        Endless,
        /// It has room for a packet only after it was asked so often, and does not say
        /// when.
        Slow(u32),
        /// It breaks when the size changes.
        Rigid,
    }

    /// A decoder that holds one packet back.
    struct Fake {
        flaw: Option<Flaw>,
        height: Option<u32>,
        held: VecDeque<Made<i64>>,
        log: Rc<RefCell<String>>,
    }

    impl Decoder for Fake {
        type Output = i64;

        fn join(&self, last: &Format, next: &Packet) -> Join {
            if last.track.codec != next.format.track.codec {
                Join::Other
            } else if next.fresh {
                Join::Anew
            } else {
                Join::On
            }
        }

        fn has_room(&mut self) -> Result<bool, Fault> {
            if let Some(Flaw::Slow(times @ 1..)) = &mut self.flaw {
                *times -= 1;
                return Ok(false);
            }
            Ok(self.flaw != Some(Flaw::Deaf))
        }

        fn interval(&self) -> Option<Duration> {
            matches!(self.flaw, Some(Flaw::Slow(_))).then_some(Duration::from_millis(2))
        }

        fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault> {
            let height = packet.format.track.height;
            let is_new = *self.height.get_or_insert(height) != height;
            let is_over = match &mut self.flaw {
                Some(Flaw::Tires(left)) => std::mem::replace(left, left.saturating_sub(1)) == 0,
                Some(Flaw::Breaks(odd)) => odd.contains(&key),
                flaw => is_new && *flaw == Some(Flaw::Rigid),
            };
            if is_over {
                return Err(Fault::Broken);
            }
            if self.flaw != Some(Flaw::Mute) && packet.shown {
                self.held.push_back(Made::Output(key, key));
            }
            Ok(())
        }

        fn drain(&mut self) -> Result<(), Fault> {
            if self.flaw != Some(Flaw::Endless) {
                self.held.push_back(Made::End);
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), Fault> {
            self.held.clear();
            self.log.borrow_mut().push_str("flush ");
            Ok(())
        }

        fn next(&mut self) -> Result<Option<Made<i64>>, Fault> {
            let is_more = self.held.len() > 1 || self.held.front() == Some(&Made::End);
            Ok(if is_more { self.held.pop_front() } else { None })
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.log.borrow_mut().push_str("close ");
        }
    }

    /// A device whose decoders come from a list, best one first.
    struct Device {
        lane: Lane<Fake>,
        /// Whether something shown did not come out yet, as far as anybody knows.
        is_missing: bool,
        all: Vec<Result<Option<Flaw>, Fault>>,
        log: Rc<RefCell<String>>,
        now: Instant,
    }

    impl Device {
        fn new(all: &[Result<Option<Flaw>, Fault>]) -> Self {
            Self {
                lane: Lane::default(),
                is_missing: false,
                all: all.to_vec(),
                log: Rc::default(),
                now: START,
            }
        }

        fn log(&self, word: &str) {
            self.log.borrow_mut().push_str(word);
        }

        fn complain(&mut self) {
            match self.lane.complaint().map(|complaint| complaint.trouble) {
                Some(Trouble::Lost) => self.log("lost "),
                Some(Trouble::Refused(format)) => {
                    let track = &format.track;
                    self.log(&format!("refused {}{} ", track.codec, track.height));
                }
                None => {}
            }
        }

        /// The player begins again.
        fn again(&mut self, codec: &'static str, times: std::ops::Range<i64>) {
            self.lane.clear();
            self.supply(codec, times);
        }

        fn supply(&mut self, codec: &'static str, times: std::ops::Range<i64>) {
            self.supply_with(codec, 720, times);
        }

        fn supply_with(&mut self, codec: &'static str, height: u32, times: std::ops::Range<i64>) {
            self.hand_out(codec, height, times, true);
        }

        /// It begins with a key picture, and is something new, or goes on with what was before.
        fn hand_out(
            &mut self,
            codec: &'static str,
            height: u32,
            times: std::ops::Range<i64>,
            is_new: bool,
        ) {
            let number = codec
                .bytes()
                .fold(height, |sum, byte| sum * 31 + u32::from(byte));
            let mut format = Arc::unwrap_or_clone(format(number, Kind::Picture));
            (format.track.codec, format.track.height) = (codec, height);
            let format = Arc::new(format);
            for time in times.clone() {
                let present = Time::from_millis(time * 40);
                let first = time == times.start;
                let mut packet = packet(&format, present, Time::from_millis(40), first);
                packet.fresh = first && is_new;
                self.lane.supply(packet);
            }
        }

        /// Work for some milliseconds, and tell what happened.
        fn work(&mut self, milliseconds: i64) -> String {
            let end = self.now.shifted(milliseconds * 1_000_000);
            loop {
                let step = self.lane.step(true, self.is_missing, |_| true, self.now);
                self.complain();
                match step {
                    Step::Made(key, output) => {
                        assert_eq!(key, output);
                        self.log(&format!("{key} "));
                    }
                    Step::End => self.log("end "),
                    Step::Room => {
                        let packet = self.lane.intake.front().unwrap();
                        let key = packet.present.units() / Time::from_millis(40).units();
                        self.lane.feed(key, self.now);
                        self.complain();
                    }
                    Step::Idle => {
                        if let Some(wish) = self.lane.wish() {
                            self.open(&wish);
                            continue;
                        }
                        match self.lane.deadline(self.now, Some(Duration::ZERO)) {
                            Some(at) if at < end => self.now = self.now.max(at),
                            _ => break,
                        }
                    }
                }
            }
            self.now = end;
            self.log.take()
        }

        fn open(&mut self, wish: &Wish) {
            let choice = wish.choice as usize;
            self.log(&format!("open{choice} "));
            let flaw = self.all.get(choice).copied().unwrap_or(Err(Fault::Missing));
            let decoder = flaw.map(|flaw| Fake {
                flaw,
                height: None,
                held: VecDeque::new(),
                log: self.log.clone(),
            });
            self.lane.opened(wish.number, decoder, self.now);
        }
    }

    #[test]
    fn packets_become_pictures() {
        let mut device = Device::new(&[Ok(None)]);
        device.supply("h264", 0..4);
        assert_eq!(device.work(10), "open0 0 1 2 ");
        // Another recording for the same decoder, and one for another.
        device.supply("h264", 10..12);
        assert_eq!(device.work(10), "3 end flush 10 ");
        device.supply("hevc", 20..22);
        assert_eq!(device.work(10), "11 end close open0 20 ");
        device.lane.intake.stop(true);
        assert_eq!(device.work(10), "21 end ");
        assert!(device.lane.intake.is_done());
    }

    #[test]
    fn a_decoder_that_says_nothing_is_asked_until_it_has_room() {
        let mut device = Device::new(&[Ok(Some(Flaw::Slow(4)))]);
        device.supply("h264", 0..4);
        assert_eq!(device.work(5), "open0 ");
        assert_eq!(device.work(5), "0 1 2 ");
    }

    #[test]
    fn a_busy_device_gets_all_the_time_it_needs() {
        let mut device = Device::new(&[Err(Fault::Busy)]);
        device.supply("h264", 0..3);
        // Each pause is twice as long as the one before.
        assert_eq!(device.work(650), "open0 open0 open0 ");
        assert_eq!(device.work(800), "open0 ");
        // Then it is asked once in a second, and nobody is told that it cannot do this.
        for _ in 0..60 {
            assert_eq!(device.work(1000), "open0 open1 ");
        }
        device.all[0] = Ok(None);
        assert_eq!(device.work(1000), "open0 0 1 ");
    }

    #[test]
    fn another_decoder_stands_in_for_a_busy_one() {
        let mut device = Device::new(&[Err(Fault::Busy), Ok(None)]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(1450), "open0 ".repeat(4));
        assert_eq!(device.work(100), "open0 open1 0 1 ");
        // The next time, the better one gets its chance again.
        device.supply_with("h264", 1080, 3..6);
        let busy = "open0 ".repeat(5);
        assert_eq!(device.work(1550), format!("2 end close {busy}open1 3 4 "));
        device.all[0] = Ok(None);
        device.lane.close();
        device.lane.clear();
        device.supply_with("h264", 1080, 3..6);
        assert_eq!(device.work(10), "close open0 3 4 ");
    }

    #[test]
    fn a_decoder_that_breaks_at_once_is_no_reason_to_give_up_a_busy_one() {
        let mut device = Device::new(&[Err(Fault::Busy), Ok(Some(Flaw::Tires(0)))]);
        device.supply("h264", 0..3);
        assert_eq!(
            device.work(1550),
            format!("{}open1 close lost ", "open0 ".repeat(5))
        );
        device.again("h264", 0..3);
        assert_eq!(device.work(10), "open2 ");
        assert_eq!(device.work(1000), "open0 open1 close lost ");
        // Now it is known that none of them can do it.
        device.all[0] = Err(Fault::Broken);
        device.again("h264", 0..3);
        assert_eq!(device.work(1100), "open2 open0 open1 close lost ");
        for expected in [
            "open2 open0 open1 close lost ",
            // Nor is it because of the first picture.
            "open1 close lost ",
            "open2 refused h264720 ",
        ] {
            device.again("h264", 0..3);
            device.supply("h264", 3..6);
            assert_eq!(device.work(10), expected);
        }
    }

    #[test]
    fn another_size_begins_with_the_best_decoder_again() {
        let mut device = Device::new(&[Ok(Some(Flaw::Tires(3))), Ok(None)]);
        for (from, expected) in [
            (0, "open0 0 1 close lost "),
            (10, "open0 10 11 close lost "),
            (20, "open1 20 21 22 23 24 "),
        ] {
            device.lane.clear();
            device.supply_with("h264", 2160, from..from + 6);
            assert_eq!(device.work(10), expected);
        }
        device.supply_with("h264", 1080, 30..33);
        assert_eq!(device.work(10), "25 end close open0 30 31 ");
    }

    #[test]
    fn what_other_decoders_do_better_is_another_kind() {
        let plain = format(1, Kind::Picture);
        let with = |change: fn(&mut xvp_core::file::Track)| {
            let mut format = Arc::unwrap_or_clone(format(2, Kind::Picture));
            change(&mut format.track);
            is_alike(&plain, &format)
        };
        assert!(with(|_| {}));
        assert!(with(|track| track.rate = 50.));
        // Few decoders can mirror, and few know the colors of Dolby.
        assert!(!with(|track| track.mirrored = true));
        assert!(!with(|track| track.dolby = true));
    }

    #[test]
    fn a_decoder_that_breaks_with_another_size_is_opened_again_for_it() {
        let mut device = Device::new(&[Ok(Some(Flaw::Rigid))]);
        device.supply_with("h264", 1080, 0..3);
        device.supply_with("h264", 2160, 3..6);
        assert_eq!(device.work(10), "open0 0 1 2 end flush close lost ");
        device.lane.clear();
        device.supply_with("h264", 1080, 0..3);
        device.supply_with("h264", 2160, 3..6);
        assert_eq!(device.work(10), "open0 0 1 2 end close open0 3 4 ");
    }

    #[test]
    fn a_decoder_is_not_blamed_for_the_one_of_another_codec() {
        let mut device = Device::new(&[Ok(Some(Flaw::Tires(3))), Ok(None)]);
        device.supply("h264", 0..6);
        assert_eq!(device.work(10), "open0 0 1 close lost ");
        for (from, expected) in [
            (0, "open0 0 1 close lost "),
            (10, "open0 10 11 close lost "),
            (20, "open1 20 21 22 23 24 "),
        ] {
            device.again("hevc", from..from + 6);
            assert_eq!(device.work(10), expected);
        }
    }

    #[test]
    fn only_what_nobody_can_decode_is_left_out() {
        let mut device = Device::new(&[]);
        device.supply("ac3", 0..3);
        device.supply("aac", 3..6);
        // Whoever opens it takes a while. The player begins somewhere else in the meantime.
        assert_eq!(device.lane.step(true, false, |_| true, START), Step::Idle);
        let odd = device.lane.wish().unwrap();
        device.again("aac", 6..9);
        device.lane.opened(odd.number, Err(Fault::Missing), START);
        device.all = vec![Ok(None)];
        assert_eq!(device.work(10), "open0 6 7 ");
        // It has got some of the next recording already.
        let mut device = Device::new(&[]);
        device.supply("ac3", 0..3);
        device.supply("aac", 3..6);
        assert_eq!(device.lane.step(true, false, |_| true, START), Step::Idle);
        let odd = device.lane.wish().unwrap();
        device.lane.opened(odd.number, Err(Fault::Missing), START);
        device.all = vec![Ok(None)];
        assert_eq!(device.work(10), "refused ac3720 open0 3 4 ");
    }

    #[test]
    fn a_decoder_gets_its_time_from_when_it_hears_of_the_end() {
        let mut device = Device::new(&[Ok(None)]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(10), "open0 0 1 ");
        // It is busy, so it hears of the end later.
        device.lane.decoder().unwrap().flaw = Some(Flaw::Deaf);
        device.supply("hevc", 3..6);
        assert_eq!(device.work(1000), "");
        device.lane.decoder().unwrap().flaw = Some(Flaw::Endless);
        assert_eq!(device.work(150), "");
        assert_eq!(device.work(100), "end close open0 3 4 ");
    }

    #[test]
    fn a_decoder_that_breaks_gets_a_second_chance_and_not_a_third() {
        let mut device = Device::new(&[Ok(Some(Flaw::Tires(3))), Ok(None)]);
        device.supply("h264", 0..6);
        assert_eq!(device.work(10), "open0 0 1 close lost ");
        // These were on their way, and there is no key picture before them.
        device.supply("h264", 6..9);
        assert_eq!(device.work(10), "");
        // The player begins with a key picture again.
        device.again("h264", 10..16);
        assert_eq!(device.work(10), "open0 10 11 close lost ");
        device.again("h264", 20..26);
        assert_eq!(device.work(10), "open1 20 21 22 23 24 ");
        // The next stream of this kind does not go through all of that again.
        device.supply("h264", 30..32);
        assert_eq!(device.work(10), "25 end flush 30 ");
    }

    #[test]
    fn a_packet_that_breaks_two_decoders_is_left_out_with_all_that_needs_it() {
        // In the middle of a group, and at its beginning. Nobody knows about a picture that
        // the decoder still had when it broke.
        for (odd, tries, expected) in [
            (&[3][..], ["0 1 ", "0 1 "], "0 1 end flush 6 7 8 9 10 "),
            (
                &[6],
                ["0 1 2 3 4 ", "0 1 2 3 4 5 end flush "],
                "0 1 2 3 4 5 end flush 9 10 ",
            ),
        ] {
            let mut device = Device::new(&[Ok(Some(Flaw::Breaks(odd))), Ok(None)]);
            let hand_out = |device: &mut Device| {
                device.again("h264", 0..6);
                for times in [6..9, 9..12] {
                    device.hand_out("h264", 720, times, false);
                }
            };
            for tried in tries {
                hand_out(&mut device);
                assert_eq!(device.work(10), format!("open0 {tried}close lost "));
            }
            // This is not a reason to take another kind of decoder.
            for _ in 0..3 {
                hand_out(&mut device);
                assert_eq!(device.work(10), format!("open0 {expected}"));
                device.lane.close();
                device.log.take();
            }
        }
    }

    #[test]
    fn a_packet_is_not_blamed_for_what_another_one_explains() {
        let mut device = Device::new(&[Ok(None), Ok(None)]);
        for (odd, expected) in [
            // It breaks with numbers 5 and 6.
            (&[6][..], "open0 0 1 2 3 4 close lost "),
            // Both of them had number 5, so nothing is wrong with number 6.
            (&[5], "open0 0 1 2 3 close lost "),
            (&[7], "open0 0 1 2 3 4 end flush close lost "),
            (&[], "open1 0 1 2 3 4 end flush 6 7 "),
        ] {
            device.all[0] = Ok(Some(Flaw::Breaks(odd)));
            device.again("h264", 0..6);
            device.hand_out("h264", 720, 6..9, false);
            assert_eq!(device.work(10), expected);
        }
    }

    #[test]
    fn two_packets_that_break_every_decoder_do_not_take_turns() {
        let broken = Ok(Some(Flaw::Breaks(&[2, 6])));
        let mut device = Device::new(&[broken, broken]);
        for expected in [
            "open0 0 close lost ",
            "open0 0 close lost ",
            "open0 0 end flush 4 close lost ",
            "open1 0 end flush 4 close lost ",
            "open1 0 end flush 4 end flush 8 9 10 ",
        ] {
            // The film stands, so all of it is always there.
            device.again("h264", 0..4);
            device.hand_out("h264", 720, 4..8, false);
            device.hand_out("h264", 720, 8..12, false);
            assert_eq!(device.work(10), expected);
        }
    }

    #[test]
    fn nobody_gives_up_a_film_because_of_its_first_picture() {
        let broken = Ok(Some(Flaw::Breaks(&[0])));
        let mut device = Device::new(&[broken, broken]);
        for expected in [
            "open0 close lost ",
            "open1 close lost ",
            "open2 open0 close lost ",
            "open0 3 4 ",
        ] {
            device.again("h264", 0..3);
            device.supply("h264", 3..6);
            assert_eq!(device.work(10), expected);
        }
    }

    #[test]
    fn another_place_begins_with_the_best_decoder_again() {
        let mut device = Device::new(&[Ok(Some(Flaw::Tires(3)))]);
        for (from, expected) in [
            (0, "open0 0 1 close lost "),
            (10, "open0 10 11 close lost "),
        ] {
            device.again("h264", from..from + 6);
            assert_eq!(device.work(10), expected);
        }
        // Whatever is wrong here, nobody has tried anything there.
        device.again("h264", 500..503);
        assert_eq!(device.work(10), "open0 500 501 ");
    }

    #[test]
    fn a_decoder_that_never_worked_gets_no_second_chance() {
        let mut device = Device::new(&[Ok(Some(Flaw::Breaks(&[0]))), Err(Fault::Broken), Ok(None)]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(10), "open0 close lost ");
        device.again("h264", 0..3);
        assert_eq!(device.work(10), "open1 open2 0 1 ");
    }

    #[test]
    fn without_any_decoder_the_player_has_to_know() {
        let mut device = Device::new(&[Err(Fault::Broken)]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(10), "open0 open1 refused h264720 ");
        // It is not asked for each packet.
        device.supply("h264", 3..9);
        assert_eq!(device.work(10), "");
        // Something else can still work.
        device.all[0] = Ok(None);
        device.supply("vp9", 3..5);
        assert_eq!(device.work(10), "open0 3 ");
    }

    #[test]
    fn a_decoder_that_goes_silent_is_replaced() {
        // This one takes nothing, so nothing is lost.
        let mut device = Device::new(&[Ok(Some(Flaw::Deaf)), Ok(None)]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(2900), "open0 ");
        assert_eq!(device.work(200), "close open1 0 1 ");
        let mut device = Device::new(&[Ok(Some(Flaw::Mute)), Ok(None)]);
        device.supply("h264", 0..100);
        assert_eq!(device.work(2900), "open0 ");
        assert_eq!(device.work(200), "close lost ");
        // One that only never comes to an end is good enough.
        let mut device = Device::new(&[Ok(Some(Flaw::Endless))]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(10), "open0 0 1 ");
        device.supply("h264", 5..7);
        assert_eq!(device.work(100), "");
        assert_eq!(device.work(200), "end flush 5 ");
    }

    #[test]
    fn nobody_waits_for_a_decoder_that_nobody_needs() {
        // All pictures wait for their time, and there is no room for more.
        let mut lane = Lane::default();
        let mut device = Device::new(&[]);
        device.supply("h264", 0..3);
        std::mem::swap(&mut lane, &mut device.lane);
        lane.step(false, false, |_| true, START);
        let number = lane.wish().unwrap().number;
        let deaf = Fake {
            flaw: Some(Flaw::Deaf),
            height: None,
            held: VecDeque::new(),
            log: Rc::default(),
        };
        lane.opened(number, Ok(deaf), START);
        for minute in 0..5 {
            let now = after(minute * 60_000);
            assert_eq!(lane.step(false, false, |_| true, now), Step::Idle);
            assert_eq!(lane.deadline(now, Some(Duration::ZERO)), None);
        }
        assert!(lane.decoder().is_some());
    }

    #[test]
    fn a_decoder_that_takes_forever_to_open_is_not_waited_for() {
        let mut lane = Lane::<Fake>::default();
        let mut device = Device::new(&[]);
        device.supply("h264", 0..3);
        std::mem::swap(&mut lane, &mut device.lane);
        lane.step(true, false, |_| true, START);
        let first = lane.wish().unwrap();
        for second in 0..3 {
            // Nobody sleeps for longer than a second in the meantime.
            let now = after(second * 1000);
            lane.step(true, false, |_| true, now);
            assert_eq!(
                lane.deadline(now, Some(Duration::ZERO)),
                Some(after(second * 1000 + 1000))
            );
        }
        lane.step(true, false, |_| true, after(3000));
        lane.step(true, false, |_| true, after(3000));
        let second = lane.wish().unwrap();
        assert_eq!((first.choice, second.choice), (0, 1));
        // The first one comes after all.
        let log = Rc::default();
        let late = Fake {
            flaw: None,
            height: None,
            held: VecDeque::new(),
            log: Rc::clone(&log),
        };
        lane.opened(first.number, Ok(late), after(3100));
        assert!(lane.decoder().is_none());
        assert_eq!(log.take(), "close ");
    }

    #[test]
    fn a_decoder_gets_all_of_its_time_to_open() {
        let mut device = Device::new(&[Ok(Some(Flaw::Endless))]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(10), "open0 0 1 ");
        // Nobody waits for the end of this one for longer than a moment. In the middle of
        // it, the lane is so late that the next packets are due.
        device.supply("hevc", 3..6);
        assert_eq!(device.work(150), "");
        assert_eq!(device.lane.intake.jump(|_| true, |_| true), Some(0));
        for milliseconds in [0, 1000, 2900] {
            let now = device.now + Duration::from_millis(milliseconds);
            assert_eq!(device.lane.step(true, false, |_| true, now), Step::Idle);
        }
        let wish = device.lane.wish().unwrap();
        let codec = wish.packet.format.track.codec;
        assert_eq!((codec, wish.choice), ("hevc", 0));
        // It is there in the last moment, and gets the same time to take something.
        device.now = device.now + Duration::from_millis(2900);
        device.all = vec![Ok(Some(Flaw::Deaf))];
        device.open(&wish);
        assert_eq!(device.work(2900), "close open0 ");
        device.lane.decoder().unwrap().flaw = None;
        assert_eq!(device.work(10), "3 4 ");
    }

    #[test]
    fn a_decoder_that_the_system_took_comes_back() {
        let mut device = Device::new(&[Ok(None)]);
        device.supply("h264", 0..3);
        assert_eq!(device.work(10), "open0 0 1 ");
        device.lane.fail(Fault::Taken, device.now);
        assert_eq!(device.work(10), "close lost ");
        device.again("h264", 0..3);
        assert_eq!(device.work(400), "");
        assert_eq!(device.work(200), "open0 0 1 ");
    }
}
