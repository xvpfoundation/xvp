//! What a stream says about the world around it: when it was recorded, which
//! stretches the service marks, such as an ad, and what else it announces.

use super::{
    Command, DateRange, Message, Outbox,
    list::{ROUNDING, Rendition},
};
use crate::time::Time;
use std::time::Duration;

/// What ended this long ago no longer matters.
const PAST: Time = Time::from_millis(60_000);
/// How much to tell at once. The rest follows as playback comes closer.
const MOST: usize = 64;
/// Look for more after this much playback.
const STEP: Time = Time::from_millis(30_000);
/// The same for messages, of which a manifest can have several in a second.
const SOON: Time = Time::from_millis(5_000);

/// Whether this belongs before or after all of the stream. Its date says nothing then.
fn surrounds(range: &DateRange) -> bool {
    let cue = range.fields().find(|(name, _)| *name == "CUE");
    let mut words = cue.map_or("", |(_, words)| words).split(',');
    words.any(|word| matches!(word.trim(), "PRE" | "POST"))
}

/// The snapshot of a playlist: its quality, when it was read and where it lies.
type Snapshot = (usize, Duration, Time);

/// What the host was told.
#[derive(Default)]
pub(super) struct Dates {
    zero: Option<Time>,
    ranges: Vec<(Time, DateRange)>,
    /// The playlist and the position when the ranges were last looked at.
    seen: Option<(Snapshot, Time)>,
    /// What the newest manifest announces, in order of time.
    messages: Vec<Message>,
    /// The messages that the host knows and that still matter.
    told: Vec<Message>,
    /// The position when the messages were last looked at.
    looked: Option<Time>,
}

fn is_over(message: &Message, position: Time) -> bool {
    message.start + message.duration.unwrap_or_default() < position
}

impl Dates {
    /// The host forgot the ranges and the messages.
    pub fn restart(&mut self) {
        self.ranges.clear();
        self.seen = None;
        self.told.clear();
        self.looked = None;
    }

    /// Take the messages of a manifest in place of those of an earlier one. The next
    /// period can repeat what goes on in it.
    pub fn list(&mut self, messages: impl Iterator<Item = Message>) {
        self.messages.clear();
        for message in messages {
            let known = |other: &Message| other.is_same(&message, ROUNDING);
            if !self.messages.iter().rev().take(MOST).any(known) {
                self.messages.push(message);
            }
        }
        self.looked = None;
    }

    /// Tell the messages that are new or say something else than before.
    fn announce(&mut self, position: Time, out: &mut Outbox) {
        if (self.looked).is_some_and(|at| position.is_near(at, SOON)) {
            return;
        }
        self.looked = Some(position);
        self.told.retain(|told| !is_over(told, position - PAST));
        let mut room = MOST;
        for message in &self.messages {
            if is_over(message, position - PAST) {
                continue;
            }
            // A host has little room, which is for what comes next.
            if message.start >= position {
                if room == 0 {
                    break;
                }
                room -= 1;
            }
            let known = |told: &&mut Message| told.is_same(message, ROUNDING);
            match self.told.iter_mut().find(known) {
                Some(told) if told.duration == message.duration && told.data == message.data => {
                    continue;
                }
                Some(told) => told.clone_from(message),
                None => self.told.push(message.clone()),
            }
            out.push(Command::Message(message.clone()));
        }
    }

    /// Tell what is new. `began` is the date at position zero as a manifest says
    /// it, and `quality` the number of the picture.
    pub fn tell(
        &mut self,
        (quality, picture): (usize, &Rendition),
        began: Option<Time>,
        position: Time,
        out: &mut Outbox,
    ) {
        self.announce(position, out);
        let zero = picture.zero(position).or(began);
        let same = match (zero, self.zero) {
            (Some(new), Some(old)) => new.is_near(old, ROUNDING),
            (new, old) => new == old,
        };
        if !same {
            self.zero = zero;
            out.push(Command::Date(zero));
        }
        let Some((read, start)) = picture.snapshot() else {
            return;
        };
        let snapshot = (quality, read, start);
        let near = |at: Time| position.is_near(at, STEP);
        if (self.seen).is_some_and(|(seen, at)| seen == snapshot && near(at)) {
            return;
        }
        self.seen = Some((snapshot, position));
        let ranges = picture.ranges().filter(|(start, range)| {
            let length = range.duration.unwrap_or_default();
            *start + length >= position - PAST || surrounds(range)
        });
        let ranges: Vec<_> = ranges.take(MOST).collect();
        for (start, range) in &ranges {
            let known = self.ranges.iter().any(|(at, told)| {
                // Playlists round, so the place of a date moves a little.
                told == *range && at.is_near(*start, ROUNDING)
            });
            if !known {
                let (start, range) = (*start, (*range).clone());
                out.push(Command::Range { start, range });
            }
        }
        let ranges = ranges.into_iter();
        self.ranges = ranges.map(|(at, range)| (at, range.clone())).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::seconds;

    fn message(id: u32, start: f64, duration: f64) -> Message {
        Message {
            start: seconds(start),
            duration: Some(seconds(duration)),
            scheme: "urn:a".to_owned(),
            value: String::new(),
            id,
            data: Vec::new(),
            title: None,
        }
    }

    /// The numbers of what the host hears at a position.
    fn told(dates: &mut Dates, position: f64) -> Vec<u32> {
        let mut out = Outbox::default();
        dates.announce(seconds(position), &mut out);
        let commands = out.commands.into_iter();
        let ids = commands.filter_map(|command| match command {
            Command::Message(message) => Some(message.id),
            _ => None,
        });
        ids.collect()
    }

    #[test]
    fn what_a_newer_manifest_adds_is_told_at_once() {
        let mut dates = Dates::default();
        dates.list([message(1, 20., 1.)].into_iter());
        assert_eq!(told(&mut dates, 10.), [1]);
        dates.list([message(1, 20., 1.), message(2, 12., 1.)].into_iter());
        assert_eq!(told(&mut dates, 10.1), [2]);
    }

    #[test]
    fn two_periods_that_repeat_a_message_are_told_once() {
        let mut dates = Dates::default();
        dates.list([message(1, 20., 10.), message(1, 20., 5.)].into_iter());
        assert_eq!(told(&mut dates, 0.), [1]);
        assert_eq!(told(&mut dates, 10.), []);
    }

    #[test]
    fn what_goes_on_takes_no_room_from_what_comes() {
        let mut dates = Dates::default();
        let long = (0..MOST as u32).map(|id| message(id, 0., 3_600.));
        dates.list(long.chain([message(1_000, 80., 4.)]));
        assert_eq!(told(&mut dates, 5.).last(), Some(&1_000));
    }
}
