//! Plays what a sender without an end sends: a radio station, or a television channel as
//! an MPEG transport stream.
//!
//! There is one request, and its bytes come as fast as they are played. Nobody can ask for
//! those of earlier again, so the last minutes stay in [`memory`], where a viewer who
//! paused goes on. A connection that ends is opened again while that is played. New media
//! then follows the last without a gap, also where the clock of the sender says something
//! else, and what comes twice is left out.
//!
//! The same answer can come from a server that has a file and does not say how long it is.
//! That comes faster than anybody hears it, and begins with the same bytes every time.
//! Then all of it stays, and it ends.

mod intake;
mod memory;
mod pace;
mod songs;
#[cfg(test)]
mod tests;

use super::{
    Fetch, Lane, News, Offer, Packet, Reason, Response, Status,
    film::names,
    index,
    source::{Act, Feed, Input, Outbox},
};
use intake::{Batch, Intake, Item};
use memory::{BYTES, ENOUGH, LEAD, Memory};
use pace::Pace;
use songs::Songs;
use std::{collections::VecDeque, time::Duration};
use xvp_core::{
    client_data::{Note, Object},
    engine::Error,
    recovery::{permanent, unseen_delay},
    source::DOWNLOAD_LIMIT,
    time::Time,
};

/// What asks a radio station for the name of the song.
pub(super) const ASK: (&str, &str) = ("Icy-MetaData", "1");
/// A sender that is silent for this long has lost the connection.
const PATIENCE: Duration = Duration::from_secs(8);
/// A box that has to find its channel first takes some time to answer.
const ANSWER: Duration = Duration::from_secs(15);
/// After this, somebody who sends a transport stream has said what is in it.
const LATE: Duration = Duration::from_secs(8);
/// The outputs get media up to this far ahead of the position, and keep it for this long.
const AHEAD: Time = Time::from_millis(30_000);
const BEHIND: Time = Time::from_millis(10_000);
/// Tell of the timeline this often.
const NEWS: Duration = Duration::from_secs(1);
/// What is ahead of its time by this much is a file.
const EARLY: Time = Time::from_millis(45_000);
/// So many of the first bytes tell whether a connection brings the same as the one before,
/// if there were not fewer. Many broadcasts begin with the same tables each time.
const HEAD: usize = 64 * 1024;
const LEAST: usize = 1024;
/// A transport stream has said what is in it after so many bytes and [`LATE`].
const TABLES: u64 = 16 * 1024;
/// A connection that brought so much that is new works.
const WORKS: Time = Time::from_millis(1_000);
/// For somebody who paused, every attempt after these takes twice as long to come as the one
/// before. The last one comes after no more than this.
const ATTEMPTS: u32 = 5;
const LAST: Duration = Duration::from_secs(160);
/// Before somebody plays, this much is enough.
const PREPARED: Time = Time::from_millis(10_000);
/// Whoever wants to begin in the middle waits this long to see whether there is one.
const DOUBT: Duration = Duration::from_secs(3);
/// The clock can stand still a moment before the end.
const END: Time = Time::from_millis(60);
/// A broadcast has pictures and sound in every part of it.
const NOTE: Note = Note {
    object: Object::Both,
    bitrate: None,
    top: None,
    length: None,
};

/// Whether there can be a radio station at an address, as far as that says. Whoever asks a
/// server for a film should not ask it for songs.
pub(super) fn can_be_station(address: &str) -> bool {
    const OTHERS: [&str; 20] = [
        "mp4", "m4v", "m4a", "mov", "3gp", "mkv", "mka", "webm", "avi", "wav", "aif", "aiff",
        "flac", "ts", "m2ts", "mts", "m3u8", "mpd", "jpg", "png",
    ];
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or_default();
    let kind = name.rsplit_once('.').map(|(_, kind)| kind);
    let is_other = |kind: &str| OTHERS.iter().any(|other| kind.eq_ignore_ascii_case(other));
    address.starts_with("http") && !kind.is_some_and(is_other)
}

/// What is known about a sender by the time that it turns out to have no end.
pub(super) struct Found {
    pub address: String,
    /// The download, if it goes on, and what it brought.
    pub id: Option<u32>,
    pub bytes: Vec<u8>,
    pub station: Option<String>,
    pub interval: Option<u32>,
    /// Where the viewer wants to begin. A broadcast has no such place, but a file does.
    pub start: Time,
    pub wanted: bool,
    pub rate: f64,
}

enum Link {
    /// It opens with the next tick.
    New,
    Open {
        id: u32,
        /// When it began, and until when something has to come.
        since: Duration,
        until: Duration,
        /// How many bytes came.
        count: u64,
    },
    /// The next attempt.
    Waiting(Duration),
    /// Nobody needs one now.
    Resting,
    /// There is no hope, or nothing more to come.
    Off,
}

/// Whether the device decodes a format. None while it was asked.
struct Known {
    format: u32,
    plays: Option<bool>,
}

/// See the [module](self).
pub(super) struct Broadcast {
    address: String,
    now: Duration,
    link: Link,
    retries: u32,
    trouble: Option<Error>,
    /// Whether it says that it is a radio station. Then it is no file.
    is_station: bool,
    interval: Option<u32>,
    intake: Intake,
    /// What waits for the device to say what it decodes.
    waiting: VecDeque<Item>,
    known: Vec<Known>,
    memory: Memory,
    pace: Pace,
    songs: Songs,

    /// The first bytes of the connections, and those of a new one until it is clear what
    /// it brings.
    head: Vec<u8>,
    opening: Option<Vec<u8>>,
    /// How many bytes came in all, and how many of the next are here already.
    received: u64,
    skip: u64,
    /// Where the media of this connection begins.
    began: Time,
    /// When the first one began.
    born: Duration,
    is_file: bool,
    /// Whether the last connection was well ahead of its time.
    is_fast: bool,
    /// Whether a connection came to its end, and whether that was the end of everything.
    is_complete: bool,
    is_over: bool,

    wanted: bool,
    /// Whether anything was played yet. If not, what is here can be over by the time that
    /// somebody plays.
    begun: bool,
    is_stale: bool,
    /// Whether there was a pause since the clock ran.
    paused: bool,
    rate: f64,
    /// Where to begin or go on.
    wish: Option<Time>,
    position: Time,
    /// When the clock was there.
    since: Duration,
    /// Whether the outputs know where they are.
    placed: bool,
    /// The number of the next chunk for them, and of the media since the last seek.
    next: usize,
    media: u32,
    /// Where that began, and with which picture.
    from: Time,
    key: Option<Time>,
    /// The last format that each output got.
    given: [Option<u32>; 2],
    /// Whether they know that nothing follows.
    closed: bool,
    ready: bool,
    running: bool,
    ended: bool,
    /// What the application heard of it.
    offer: Option<Offer>,
    told: Option<Duration>,
    released: Time,
}

impl Broadcast {
    /// Go on with what was found.
    pub fn new(found: Found, now: Duration) -> Self {
        let link = found.id.map_or(Link::New, |id| Link::Open {
            id,
            since: now,
            until: now + PATIENCE,
            count: 0,
        });
        let mut intake = Intake::new();
        intake.connect(found.interval);
        let mut songs = Songs::default();
        songs.name(found.station.as_deref());
        Self {
            address: found.address,
            now,
            link,
            retries: 0,
            trouble: None,
            is_station: found.station.is_some() || found.interval.is_some(),
            interval: found.interval,
            intake,
            waiting: VecDeque::new(),
            known: Vec::new(),
            memory: Memory::default(),
            pace: Pace::new(),
            songs,
            head: Vec::new(),
            opening: None,
            received: 0,
            skip: 0,
            began: Time::ZERO,
            born: now,
            is_file: false,
            is_fast: false,
            is_complete: false,
            is_over: false,
            wanted: found.wanted,
            begun: false,
            is_stale: false,
            paused: false,
            rate: found.rate,
            wish: Some(found.start),
            position: Time::ZERO,
            since: now,
            placed: false,
            next: 0,
            media: 0,
            from: Time::ZERO,
            key: None,
            given: [None; 2],
            closed: false,
            ready: false,
            running: false,
            ended: false,
            offer: None,
            told: None,
            released: Time::ZERO,
        }
    }

    /// Take in what came before this took over.
    pub fn begin(&mut self, bytes: &[u8], out: &mut Outbox) {
        self.hear(bytes, out);
        self.advance(out);
    }

    /// The connection of the player is over, and the next one goes on from here.
    pub fn park(&mut self) {
        (self.link, self.retries, self.trouble) = (Link::New, 0, None);
        (self.placed, self.ready, self.running) = (false, false, false);
        self.offer = None;
        // Nobody passes the answers on any more, so ask again.
        self.known.retain(|known| known.plays.is_some());
    }

    /// Go on where the viewer is by now, perhaps with another address.
    pub fn go_on(&mut self, address: &str, position: Time) {
        address.clone_into(&mut self.address);
        self.wish = Some(position);
    }

    /// How much faster or slower to play than the viewer wants, to keep the distance.
    pub fn haste(&self) -> f64 {
        if self.is_file {
            1.
        } else {
            self.pace.rate(self.rate)
        }
    }

    /// Where the clock is about now.
    fn at(&self) -> Time {
        if !self.running {
            return self.position;
        }
        let elapsed = self.now.saturating_sub(self.since).as_secs_f64();
        let passed = Time::from_seconds(elapsed * self.rate).unwrap_or_default();
        (self.position + passed).min(self.memory.end().max(self.position))
    }

    /// How far behind the last media a viewer is who hears what is on now.
    fn distance(&self) -> Time {
        self.pace.distance()
    }

    // The connection.

    fn open(&mut self, out: &mut Outbox) {
        let id = out.number();
        self.link = Link::Open {
            id,
            since: self.now,
            until: self.now + ANSWER,
            count: 0,
        };
        self.opening = None;
        let (name, value) = ASK;
        out.push(Act::Fetch(Fetch {
            id,
            address: self.address.clone(),
            range: None,
            header: false,
            reason: Reason::Media,
            fresh: true,
            anonymous: false,
            patience: Some(ANSWER),
            headers: vec![(name, value.to_owned())],
            note: NOTE,
        }));
    }

    fn is_open(&self, number: u32) -> bool {
        matches!(self.link, Link::Open { id, .. } if id == number)
    }

    fn close(&mut self, link: Link, out: &mut Outbox) {
        if let Link::Open { id, .. } = std::mem::replace(&mut self.link, link) {
            out.push(Act::Cancel(id));
        }
    }

    fn responded(&mut self, response: &Response<'_>, out: &mut Outbox) {
        if !matches!(response.status, 200 | 206) {
            self.close(Link::Off, out);
            // It was there before. Many servers know a station only while its studio is
            // connected, which can have the same trouble with its network.
            let is_away = response.status == 404 && !self.memory.is_empty();
            let status = if is_away { 503 } else { response.status };
            return self.failed(Some(status), response.wait);
        }
        self.hold_on();
        self.is_station |= response.interval.is_some() || response.station.is_some();
        self.interval = response.interval;
        self.songs.name(response.station);
        self.opening = Some(Vec::new());
    }

    /// The sender is still there.
    fn hold_on(&mut self) {
        if let Link::Open { until, .. } = &mut self.link {
            *until = self.now + PATIENCE;
        }
    }

    /// The connection is lost. Open it again while there is something left to play.
    fn failed(&mut self, status: Option<u16>, wait: Option<Duration>) {
        let seconds = |time: Time| Duration::try_from_secs_f64(time.as_seconds());
        let left = seconds(self.memory.edge() - self.at()).unwrap_or_default();
        let delay = unseen_delay(status, self.retries, left);
        let delay = wait.filter(|_| !permanent(status)).or(delay);
        let slowly = self.retries.saturating_sub(ATTEMPTS).min(8);
        self.retries += 1;
        self.trouble = Some(status.map_or(Error::Network, Error::Http));
        let slowly = |delay: Duration| delay.saturating_mul(1 << slowly);
        let delay = delay.map(|delay| if self.wanted { delay } else { slowly(delay) });
        if !self.wanted && delay.is_some_and(|delay| delay > LAST) {
            return self.rest();
        }
        // Somebody who only says the same few words to everybody who comes would be asked
        // all the time. A broadcast is never so far ahead of its time.
        let age = Time::from(self.now.saturating_sub(self.born));
        let early = self.memory.end() - age - AHEAD;
        let early = seconds(early).unwrap_or_default();
        let early = if self.is_file { Duration::ZERO } else { early };
        self.link = delay.map_or(Link::Off, |delay| {
            Link::Waiting(self.now + delay.max(early))
        });
    }

    /// Nobody needs a connection until the viewer plays.
    fn rest(&mut self) {
        self.link = Link::Resting;
        self.is_stale = !self.begun && !self.is_file;
    }

    fn received(&mut self, bytes: &[u8], out: &mut Outbox) {
        self.hold_on();
        if let Link::Open { count, .. } = &mut self.link {
            *count += bytes.len() as u64;
        }
        let Some(mut opening) = self.opening.take() else {
            return self.hear(bytes, out);
        };
        // This is a new connection. See whether it brings a file from its start.
        opening.extend_from_slice(bytes);
        let count = opening.len().min(self.head.len());
        let can_be = !self.is_station && self.head.len() >= LEAST;
        let is_same = can_be && opening[..count] == self.head[..count];
        if is_same && count < self.head.len() {
            self.opening = Some(opening);
            return;
        }
        // A broadcast can begin with the same words for everybody. It is not faster than
        // the time, and has no end.
        let is_file = is_same && (self.is_file || self.is_fast || self.is_complete);
        self.know_file(is_file);
        if is_file {
            self.skip = self.received;
            if self.is_complete {
                self.close(Link::Off, out);
                return self.finish(out);
            }
        } else {
            self.head.clear();
            self.waiting.clear();
            (self.received, self.is_complete) = (0, false);
            self.intake.connect(self.interval);
            if self.is_stale {
                self.begin_anew();
            } else {
                self.memory.join();
            }
        }
        self.began = self.memory.end();
        self.is_stale = false;
        self.hear(&opening, out);
    }

    /// Nobody has heard anything yet, and what is here is over by now.
    fn begin_anew(&mut self) {
        self.memory = Memory::default();
        self.songs.clear();
        (self.placed, self.ready) = (false, false);
        (self.position, self.born) = (Time::ZERO, self.now);
    }

    /// Whether this has an end after all.
    fn know_file(&mut self, is_file: bool) {
        if std::mem::replace(&mut self.is_file, is_file) != is_file {
            // The application should hear of that at once.
            self.told = None;
        }
    }

    /// Take in what a connection brought.
    fn hear(&mut self, bytes: &[u8], out: &mut Outbox) {
        let skipped = self.skip.min(bytes.len() as u64);
        self.skip -= skipped;
        let bytes = &bytes[usize::try_from(skipped).unwrap_or_default()..];
        let rest = HEAD - self.head.len().min(HEAD);
        self.head.extend_from_slice(&bytes[..rest.min(bytes.len())]);
        self.received += bytes.len() as u64;
        let items = self.intake.push(bytes, out);
        self.waiting.extend(items);
        self.settle(out);
    }

    /// All of an answer is here.
    fn finished(&mut self, out: &mut Outbox) {
        self.link = Link::Off;
        if self.is_file {
            return self.finish(out);
        }
        if self.opening.take().is_none() {
            self.is_complete = true;
        }
        self.failed(None, None);
    }

    /// This is a file, and all of it is here.
    fn finish(&mut self, out: &mut Outbox) {
        let items = self.intake.finish(out);
        self.waiting.extend(items);
        self.settle(out);
        (self.is_file, self.is_over, self.told) = (true, true, None);
    }

    // Its media.

    /// Bring everything that the device decodes into the memory.
    fn settle(&mut self, out: &mut Outbox) {
        while let Some(item) = self.waiting.pop_front() {
            match item {
                Item::Song(name) => self.songs.add(self.memory.end(), name),
                Item::Media(batch) => {
                    let Some(batch) = self.admit(batch, out) else {
                        return;
                    };
                    self.memory.add(batch);
                }
            }
        }
        let Link::Open { since, .. } = self.link else {
            return;
        };
        let brought = self.memory.end() - self.began;
        if brought >= WORKS {
            (self.retries, self.trouble) = (0, None);
        }
        let took = Time::from(self.now.saturating_sub(since));
        self.is_fast = (brought - took).as_seconds() * 10. > took.as_seconds();
        let is_file = !self.is_station && brought - took > EARLY;
        self.know_file(self.is_file || is_file);
    }

    /// Take out what the device does not decode. None if that is still to be seen.
    fn admit(&mut self, mut batch: Batch, out: &mut Outbox) -> Option<Batch> {
        let mut asks = Vec::new();
        let mut waits = false;
        for packets in &batch.packets {
            let mut last = None;
            for packet in packets {
                let format = &packet.format;
                if last.replace(format.number) == Some(format.number) {
                    continue;
                }
                let known = self
                    .known
                    .iter()
                    .find(|known| known.format == format.number);
                if let Some(known) = known {
                    waits |= known.plays.is_none();
                    continue;
                }
                let mime = names::mime(&format.track);
                self.known.push(Known {
                    format: format.number,
                    plays: mime.is_none().then_some(false),
                });
                asks.extend(mime);
            }
        }
        let is_asking = !asks.is_empty();
        for mime in asks {
            out.push(Act::Inspect(vec![mime]));
        }
        if waits || is_asking {
            self.waiting.push_front(Item::Media(batch));
            return None;
        }
        for packets in &mut batch.packets {
            packets.retain(|packet| self.plays(packet));
        }
        Some(batch)
    }

    fn plays(&self, packet: &Packet) -> bool {
        let number = packet.format.number;
        let mut known = self.known.iter();
        known.any(|known| known.format == number && known.plays == Some(true))
    }

    /// Why nobody can play this, if nothing of it was played yet.
    fn hopeless(&self) -> Option<&'static str> {
        if self.placed || !self.memory.is_empty() {
            return None;
        }
        let lacks = self.known.iter().any(|known| known.plays == Some(false));
        let waits = self.known.iter().any(|known| known.plays != Some(false));
        if lacks && !waits {
            return Some("a codec that this device lacks");
        }
        let silent = matches!(self.link, Link::Off | Link::Waiting(_)) && self.is_complete;
        let late = matches!(self.link, Link::Open { since, count, .. }
            if since + LATE <= self.now && count > TABLES);
        let is_strange = self.intake.is_lost(late) || silent && !self.is_station;
        is_strange.then_some("a format that no reader here understands")
    }

    // The outputs.

    /// Tell what there is, and begin or go on.
    fn start(&mut self, out: &mut Outbox) {
        self.told = None;
        self.tell(out);
        let to = self.wish.take().unwrap_or(self.position);
        self.go(to, out);
        if !self.begun {
            // Nobody can be any closer to now, even if the sender has more in store.
            self.pace.restart(true);
        }
    }

    /// Whether the place to begin at is still to come.
    fn is_early(&self) -> bool {
        let edge = self.memory.edge();
        let in_doubt = self.is_fast && !self.is_station && self.now < self.born + DOUBT;
        (self.is_file && !self.is_over || in_doubt) && self.wish.is_some_and(|wish| wish > edge)
    }

    /// Bring the outputs to a position.
    fn go(&mut self, to: Time, out: &mut Outbox) {
        let edge = self.memory.edge();
        let last = if self.is_file {
            edge
        } else {
            edge - self.distance()
        };
        // Nobody who is closer to now has to go away from it.
        let here = if self.begun {
            self.position.min(edge)
        } else {
            last
        };
        let to = to.min(last.max(here)).max(self.memory.start());
        let (next, key) = self.memory.find(to);
        (self.next, self.key, self.from) = (next, key, to);
        self.media = out.number();
        (self.given, self.closed) = ([None; 2], false);
        (self.position, self.since, self.released) = (to, self.now, to);
        (self.placed, self.ready, self.ended) = (true, false, false);
        self.pace.restart(to + LEAD >= last);
        if std::mem::take(&mut self.running) {
            out.push(Act::Hold);
        }
        out.push(Act::Flush { to, keep: None });
    }

    /// Give the outputs what they need next.
    fn give(&mut self, out: &mut Outbox) {
        while let Some(chunk) = self.memory.chunk(self.next)
            && chunk.from <= self.position + AHEAD
        {
            self.next += 1;
            let from = self.from;
            for lane in Lane::ALL {
                let mut packets = chunk.packets[index(lane)].clone();
                if chunk.from <= from + LEAD {
                    let end = |packet: &Packet| packet.present + packet.duration;
                    packets.retain(|packet| match lane {
                        Lane::Picture => self.key.is_none_or(|key| packet.decode >= key),
                        Lane::Sound => end(packet) > from - LEAD,
                    });
                    for packet in &mut packets {
                        packet.shown = end(packet) > from;
                    }
                }
                if packets.is_empty() {
                    continue;
                }
                for packet in &mut packets {
                    let number = Some(packet.format.number);
                    let before = std::mem::replace(&mut self.given[index(lane)], number);
                    packet.fresh |= before != number;
                }
                out.push(Act::Append {
                    lane,
                    media: self.media,
                    packets,
                });
            }
        }
        if self.is_over && !self.closed && self.memory.chunk(self.next).is_none() {
            self.closed = true;
            for lane in Lane::ALL {
                if self.given[index(lane)].is_some() {
                    out.push(Act::End(lane));
                }
            }
        }
    }

    /// Let the clock run while there is something to play.
    fn run(&mut self, out: &mut Outbox) {
        let ready = self.memory.edge() - self.position;
        self.ready |= self.placed && (ready >= self.pace.enough || self.is_over);
        let run = self.ready && self.wanted && !self.ended && !self.is_stale;
        if run != self.running {
            if run {
                self.begun = true;
                self.pace.resume(std::mem::take(&mut self.paused));
            }
            (self.running, self.since) = (run, self.now);
            out.push(if run { Act::Run } else { Act::Hold });
        }
    }

    /// Tell the application about the timeline and what there is to choose.
    fn tell(&mut self, out: &mut Outbox) {
        if let Some(last) = self.told
            && self.now < last + NEWS
        {
            return;
        }
        self.told = Some(self.now);
        let end = if self.is_over {
            self.memory.end()
        } else {
            self.memory.edge()
        };
        let live = !self.is_over && !self.is_file;
        out.push(Act::Tell(News::Timeline {
            start: self.memory.start(),
            end,
            live,
            distance: if live { self.distance() } else { Time::ZERO },
        }));
        let quality = |lane: Lane| {
            let last = self.memory.last(lane)?;
            Some(names::quality(&last.format.track))
        };
        let offer = Offer {
            pictures: quality(Lane::Picture).into_iter().collect(),
            sounds: quality(Lane::Sound).into_iter().collect(),
            ..Offer::default()
        };
        if self.offer.as_ref() != Some(&offer) {
            out.push(Act::Tell(News::Offer(offer.clone())));
            let some = [&offer.pictures, &offer.sounds].map(|list| !list.is_empty());
            for lane in Lane::ALL.into_iter().filter(|lane| some[index(*lane)]) {
                out.push(Act::Tell(News::Chosen { lane, choice: 0 }));
            }
            self.offer = Some(offer);
        }
    }

    fn end(&mut self, out: &mut Outbox) {
        if !std::mem::replace(&mut self.ended, true) {
            self.run(out);
            out.status(Status::Ended);
        }
    }

    /// The outputs have nothing to show at the position.
    fn starved(&mut self, next: Option<Time>, out: &mut Outbox) {
        if let Some(next) = next.filter(|next| *next > self.position) {
            (self.position, self.since) = (next, self.now);
            out.push(Act::Skip(next));
        } else if self.is_over {
            self.end(out);
        } else if self.ready {
            self.ready = false;
            self.pace.ran_dry();
        }
    }

    /// Go on with everything that follows from the last event.
    fn advance(&mut self, out: &mut Outbox) {
        self.watch(out);
        if let Some(reason) = self.hopeless() {
            self.close(Link::Off, out);
            self.is_over = true;
            return out.push(Act::Tell(News::Declined(reason)));
        }
        if self.memory.is_empty() {
            return;
        }
        if !self.placed && self.is_early() {
            if self.is_file {
                self.tell(out);
            }
            return;
        }
        if !self.placed {
            self.start(out);
        }
        self.tell(out);
        self.give(out);
        self.run(out);
        if self.position - BEHIND > self.released + BEHIND.half() {
            self.released = self.position - BEHIND;
            out.push(Act::Release(self.released));
        }
        if let Some(news) = self.songs.tell(self.position) {
            out.push(Act::Tell(news));
        }
        if self.is_over && self.position >= self.memory.end() - END {
            self.end(out);
        }
    }

    /// Look after the connection.
    fn watch(&mut self, out: &mut Outbox) {
        if self.is_over {
            return;
        }
        // How much can be here, and how much of that when a connection begins again. All of
        // a file comes again then, so that has to begin long before the rest is needed.
        let (most, least) = match (self.is_file, self.wanted) {
            (true, _) => (DOWNLOAD_LIMIT, DOWNLOAD_LIMIT / 2),
            (_, true) => (BYTES, ENOUGH),
            (_, false) => (ENOUGH, ENOUGH),
        };
        let is_resting = matches!(self.link, Link::Resting);
        let most = if is_resting { least } else { most };
        if !self.is_file || self.memory.bytes() > most {
            self.memory.trim(self.position, most);
        }
        let is_full = self.memory.bytes() > most;
        let ahead = self.memory.end() - self.position;
        let is_enough = self.memory.is_enough(self.position) || !self.begun && ahead >= PREPARED;
        let is_enough = is_enough && !self.wanted && !self.is_file;
        match self.link {
            Link::New => self.open(out),
            Link::Waiting(due) if due <= self.now => self.open(out),
            Link::Open { until, .. } if until <= self.now => {
                self.close(Link::Off, out);
                self.failed(None, None);
            }
            Link::Open { .. } if is_full || is_enough => {
                self.close(Link::Off, out);
                self.rest();
            }
            Link::Resting if self.wanted && !is_full => self.open(out),
            Link::Off
                if self.wanted
                    && (!self.ready || self.is_stale)
                    && (self.placed || !self.is_complete) =>
            {
                // The session knows when to try again.
                let trouble = self.trouble.take().unwrap_or(Error::Network);
                out.push(Act::Fail(trouble));
            }
            _ => (),
        }
    }
}

impl Feed for Broadcast {
    fn handle(&mut self, input: Input<'_>, now: Duration, out: &mut Outbox) {
        self.now = now;
        match input {
            Input::Play => {
                self.wanted = true;
                if self.ended {
                    self.go(self.memory.start(), out);
                }
                if let Link::Off = self.link
                    && !self.is_over
                {
                    self.link = Link::New;
                }
            }
            Input::Pause => (self.wanted, self.paused) = (false, true),
            Input::Seek { to, .. } => {
                if self.placed {
                    self.go(to, out);
                } else {
                    self.wish = Some(to);
                }
            }
            Input::Position(at) => {
                (self.position, self.since) = (at, now);
                self.listen();
            }
            Input::Starved { next } => self.starved(next, out),
            Input::Rate(rate) => self.rate = rate,
            Input::Preview(Some(_)) | Input::Thumbnail(_) => {
                out.push(Act::Tell(News::Preview(None)))
            }
            Input::Inspected(answers) => {
                let asked = self.known.iter_mut().filter(|known| known.plays.is_none());
                for (known, plays) in asked.zip(answers) {
                    known.plays = Some(*plays);
                }
                self.settle(out);
            }
            Input::Responded { id, response } if self.is_open(id) => {
                self.responded(&response, out);
            }
            Input::Received { id, bytes } if self.is_open(id) => {
                self.listen();
                self.received(bytes, out);
            }
            Input::Finished(id) if self.is_open(id) => self.finished(out),
            Input::Broke { id, .. } if self.is_open(id) => {
                self.link = Link::Off;
                self.opening = None;
                self.failed(None, None);
            }
            // What is ready at the start is more than any output needs, and there is more
            // after each interruption.
            Input::Reserve(_)
            | Input::Tick
            | Input::Preview(None)
            | Input::Select { .. }
            | Input::SecondSubtitle { .. }
            | Input::Subtitle { .. }
            | Input::Prefer(_)
            | Input::Responded { .. }
            | Input::Received { .. }
            | Input::Finished(_)
            | Input::Broke { .. } => (),
        }
        if !matches!(self.link, Link::Off) || !self.is_over || self.placed {
            self.advance(out);
        }
    }

    fn deadline(&self) -> Option<Duration> {
        match self.link {
            _ if self.is_over => None,
            Link::Waiting(due) => Some(due),
            Link::Open { until, .. } => Some(until),
            _ => None,
        }
    }

    fn speed(&self) -> f64 {
        // What a sender sends says nothing about the network.
        0.
    }
}

impl Broadcast {
    /// Watch the distance while the clock runs.
    fn listen(&mut self) {
        if !self.running || self.is_file {
            return;
        }
        let ready = self.memory.edge() - self.at();
        if self.rate == 1. {
            self.pace.observe(self.now, ready);
        } else {
            self.pace.approach(ready);
        }
    }
}
