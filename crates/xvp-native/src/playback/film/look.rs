//! The picture for a moment that the viewer points at.

use super::{
    reads::{MOST, Reads, State},
    reel::{Reach, Reel},
};
use crate::playback::{Packet, Preview, Reason, source::Outbox};
use std::time::Duration;
use xvp_core::{file::File, time::Time};

/// A device decodes no more pictures than this for one that is on the screen for a
/// moment only.
const MANY: usize = 90;
/// Nor does it load more than this, unless one picture is larger.
const LARGE: u64 = 2 * 1024 * 1024;
/// The same if the file is on this device.
const LARGE_NEARBY: u64 = 16 * 1024 * 1024;
/// Read on across bytes of others that are no more than this.
const JOIN: u64 = 64 * 1024;
/// Load this much of what follows on the key picture with it. Another request takes longer.
const ALONG: u64 = 256 * 1024;
/// Who stays this long at a moment wants to see exactly that one.
const REST: Duration = Duration::from_millis(120);
/// How far to look for a picture behind a moment that has none.
const BEYOND: Time = Time::from_millis(1_000);

/// What the viewer sees already.
#[derive(Clone, Copy)]
pub struct Seen {
    /// The key picture, or the one from which the picture on the screen comes.
    pub key: Time,
    /// Whether it is the key picture itself.
    pub is_key: bool,
}

/// What a look found.
pub struct Answer {
    pub seen: Option<Seen>,
    /// Nothing if there is no picture around.
    pub preview: Option<Preview>,
    /// Whether it is the picture at the moment, or the nearest that there is.
    pub exact: bool,
    /// Whether nothing better comes.
    pub last: bool,
}

/// See the [module](self).
///
/// It finds the key picture first, which takes one small read and no other pictures. The
/// one at the moment follows if the viewer stays there and can tell the difference.
pub struct Look {
    /// The moment.
    at: Time,
    /// A picture that is this much earlier is as good.
    tolerance: Time,
    seen: Option<Seen>,
    /// Whether only the one at the moment counts.
    is_exact: bool,
    /// When to go on, once there is a key picture.
    rest: Option<Duration>,
    pub reel: Reel,
    packets: Vec<Packet>,
    size: u64,
    /// How much to load next, if the file does not tell what it takes.
    amount: u64,
}

impl Look {
    pub fn new(reel: Reel, at: Time, tolerance: Time, seen: Option<Seen>) -> Self {
        Self {
            at,
            tolerance,
            seen,
            is_exact: false,
            rest: None,
            reel,
            packets: Vec::new(),
            size: 0,
            amount: 256 * 1024,
        }
    }

    /// Where the bytes start that it still needs, and where they end.
    pub fn stretch(&self) -> Option<(u64, u64)> {
        let (from, end) = self.reel.stretch()?;
        Some((from, end.max(from + 2 * MOST)))
    }

    /// Find out where the pictures are.
    pub fn find(&mut self, file: &File, reads: &Reads) {
        self.reel.look(file, reads, self.at + BEYOND);
    }

    fn most(nearby: bool) -> u64 {
        if nearby { LARGE_NEARBY } else { LARGE }
    }

    /// Find only the picture at the moment, for somebody who sees nothing before it.
    pub fn exact(reel: Reel, at: Time) -> Self {
        Self {
            is_exact: true,
            ..Self::new(reel, at, Time::ZERO, None)
        }
    }

    /// Whether the viewer sees nothing of it yet.
    pub fn is_waiting(&self) -> bool {
        self.rest.is_none()
    }

    /// When it goes on by itself.
    pub fn due(&self, now: Duration) -> Option<Duration> {
        self.rest.filter(|rest| *rest > now)
    }

    fn is_near(&self, key: Time) -> bool {
        key <= self.at && self.at - key <= self.tolerance
    }

    /// Take what is here, and tell once there is an answer.
    pub fn advance(
        &mut self,
        file: &File,
        reads: &mut Reads,
        nearby: bool,
        now: Duration,
        out: &mut Outbox,
    ) -> Option<Answer> {
        self.find(file, reads);
        if self.rest.is_none()
            && let Some(Seen { key, is_key }) = self.seen
            && let Some(first) = self.reel.coming().next()
            && first.2 == key
            && (is_key || !self.is_near(key))
        {
            self.rest = Some(now + REST);
            if self.is_near(key) {
                return Some(Answer {
                    seen: self.seen,
                    preview: None,
                    exact: false,
                    last: true,
                });
            }
        }
        if self.due(now).is_some() {
            return None;
        }
        loop {
            let last = self.packets.last();
            let shows = |p: &Packet| p.present <= self.at && self.at < p.present + p.duration;
            let enough = self.packets.len() >= MANY || self.size >= Self::most(nearby);
            if enough || last.is_some_and(shows) || self.reel.edge() > self.at + BEYOND {
                break;
            }
            let Some(packet) = self.reel.take(reads, out) else {
                if self.reel.is_done() {
                    break;
                }
                return None;
            };
            self.size += packet.data.size as u64;
            let key = packet.present;
            let early = self.packets.is_empty() && key <= self.at && !shows(&packet);
            self.packets.push(packet);
            if early && self.rest.is_none() && !self.is_exact {
                self.rest = Some(now + REST);
                let mut packets = self.packets.clone();
                packets[0].fresh = true;
                return Some(Answer {
                    seen: Some(Seen { key, is_key: true }),
                    preview: Some(Preview::Frames(packets)),
                    exact: false,
                    last: self.is_near(key),
                });
            }
        }
        // The one at the moment, or the last one before it, or the first one.
        let all = self.packets.iter().enumerate();
        let last = all.max_by_key(|(_, packet)| self.nearness(packet.present));
        let Some((last, _)) = last else {
            return Some(Answer {
                seen: None,
                preview: None,
                exact: true,
                last: true,
            });
        };
        let mut packets = std::mem::take(&mut self.packets);
        packets.truncate(last + 1);
        packets[0].fresh = true;
        Some(Answer {
            seen: Some(Seen {
                key: packets[0].present,
                is_key: last == 0,
            }),
            preview: Some(Preview::Frames(packets)),
            exact: true,
            last: true,
        })
    }

    /// Ask for what is missing.
    pub fn read(
        &mut self,
        reads: &mut Reads,
        reach: Reach,
        nearby: bool,
        now: Duration,
        out: &mut Outbox,
    ) {
        if self.due(now).is_some() {
            return;
        }
        let Some(want) = self.reel.wants(reads, self.at + BEYOND, reach) else {
            return;
        };
        let end = if let Some(end) = want.end {
            end
        } else if reach.walks {
            let amount = self.amount;
            self.amount = (amount * 2).min(MOST);
            (want.at + amount).min(reach.size)
        } else {
            self.extent(reads, want.at, nearby)
        };
        reads.read(want.at, end, Reason::Preview, now, out);
    }

    /// The larger this is, the more a picture is the one to show.
    fn nearness(&self, present: Time) -> (bool, Time) {
        if present <= self.at {
            (true, present)
        } else {
            (false, Time::ZERO - present)
        }
    }

    /// Where a read ends that begins here and gets all pictures up to the wanted one, as
    /// far as they lie together.
    fn extent(&self, reads: &Reads, from: u64, nearby: bool) -> u64 {
        let coming = self.reel.coming().take(MANY).enumerate();
        let last = coming.max_by_key(|(_, sample)| self.nearness(sample.2));
        let count = last.map_or(0, |(at, _)| at + 1);
        let (mut end, mut size) = (from, self.size);
        for (start, stop, _) in self.reel.coming().take(count) {
            size += stop - start;
            if matches!(reads.state(start, stop), State::Missing(_)) {
                if end > from && (start < from || start > end + JOIN) {
                    break;
                }
                end = end.max(stop);
            }
            if end > from && size >= Self::most(nearby) {
                break;
            }
        }
        if end > from {
            let key = self.reel.coming().next().map_or(end, |first| first.1);
            let along = if nearby { 0 } else { ALONG };
            match self.rest {
                None if key > from && !self.is_exact => end.min(key.max(from + along)),
                _ => end,
            }
        } else {
            self.reel.need().map_or(from, |need| need.1)
        }
    }
}
