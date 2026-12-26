//! The bytes of one file: those that are here, and those that are on their way.

use super::Stop;
use crate::playback::{
    Cause, Fetch, Piece, Reason, Response, broadcast,
    source::{Act, Outbox},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::Duration,
};
use xvp_core::{
    adaptive::Throughput,
    client_data::{Note, Object},
    engine::{Error, Failure},
    recovery::request_delay,
    source::{self, Access, DOWNLOAD_LIMIT, ReadError},
    start::Flow,
};

/// The first read. It has the header of most files, and often the first pictures.
pub const FIRST: u64 = 256 * 1024;
/// The first read of a film that plays from its beginning, over a network. It has enough of
/// most films to begin with, so that they need no other round trip. A slow network loses
/// nothing: all of it is needed next.
pub const LONG: u64 = 1024 * 1024;
/// The longest read.
pub const MOST: u64 = 4 * 1024 * 1024;
/// Bytes come in blocks of this size, or sooner if somebody waits for them. A packet that goes
/// on behind a block moves to the next one, see [`Reads::settle`].
const BLOCK: usize = 256 * 1024;
/// A server that says nothing for this long has lost the request.
const PATIENCE: Duration = Duration::from_secs(15);
/// Go on asking this often while there is something left to play.
const SLOW: Duration = Duration::from_millis(2_500);
/// A server that asks for a longer pause than this, or more often, is out of order.
const PAUSE: Duration = Duration::from_secs(10);
const PAUSES: u32 = 5;
/// An answer that makes no sense can be right the next time, but not much later.
const DOUBTS: u32 = 2;
/// Bytes that are here already are read again if they are this small a part of a read.
const LITTLE: u64 = 16;
/// A file has pictures and sound in every part of it.
const NOTE: Note = Note {
    object: Object::Both,
    bitrate: None,
    top: None,
    length: None,
};
/// So many bytes show that a server works.
const WORKS: u64 = 64 * 1024;
/// What packets leave of a block is worth keeping if it is no larger than this, or no
/// larger a part of the block.
const REST: u64 = 4 * 1024;
const PART: u64 = 4;

const CHANGED: Error = Error::Media("The file changed while it was open.");
const TOO_LARGE: Stop = Stop::Declined("a large file from a server that cannot seek");

/// What is known of the end of a block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// Nobody has looked yet whether a packet goes on behind it.
    Unknown,
    /// None does, or it is too late to change that.
    Settled,
    /// The block has the beginning of a packet and nothing else. The rest belongs to it.
    Open,
}

/// Bytes that lie next to each other in the file.
struct Block {
    size: u64,
    /// Whoever got a packet from it keeps it as well. So it can be here for longer than
    /// it was needed.
    bytes: Weak<Vec<u8>>,
    /// None once nobody needs it.
    held: Option<Arc<Vec<u8>>>,
    /// Whether this is what packets left of a larger one.
    rest: bool,
    end: End,
}

impl Block {
    /// A block that somebody holds on to.
    fn new(held: Arc<Vec<u8>>, end: End) -> Self {
        Self {
            size: held.len() as u64,
            bytes: Arc::downgrade(&held),
            held: Some(held),
            rest: false,
            end,
        }
    }

    fn get(&self) -> Option<Arc<Vec<u8>>> {
        self.held.clone().or_else(|| self.bytes.upgrade())
    }
}

/// One request, with all attempts at it.
struct Flight {
    reason: Reason,
    /// The number of the download, unless it waits for the next attempt.
    id: Option<u32>,
    due: Duration,
    start: u64,
    /// The next byte that will arrive.
    at: u64,
    /// The position behind the last one. Nobody knows it if this is the highest number.
    end: u64,
    /// What arrived and is not in a block yet.
    bytes: Vec<u8>,
    /// When this attempt began, and where.
    began: Duration,
    from: u64,
    /// Whether the server has answered this attempt.
    answered: bool,
    retries: u32,
    /// Why there is little hope. It counts once there is nothing left to play.
    trouble: Option<Error>,
}

impl Flight {
    fn new(from: u64, end: u64, reason: Reason, now: Duration) -> Self {
        Self {
            reason,
            id: None,
            due: now,
            start: from,
            at: from,
            end,
            bytes: Vec::new(),
            began: now,
            from,
            answered: false,
            retries: 0,
            trouble: None,
        }
    }

    /// The position of the first byte that is not in a block yet.
    fn fresh(&self) -> u64 {
        self.at - self.bytes.len() as u64
    }
}

/// Whether a stretch of the file is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// All of it.
    Here,
    /// The rest is on its way.
    Coming,
    /// Nobody asked for the bytes from this position on.
    Missing(u64),
}

/// See the [module](self).
pub struct Reads {
    address: String,
    nearby: bool,
    /// Take nothing from a cache.
    fresh: bool,
    /// Whether to ask for the names of songs with the first bytes. Only radio stations know
    /// what that means.
    songs: bool,
    size: Option<u64>,
    /// The strong `ETag` that all answers must have.
    version: Option<String>,
    /// A question for the size only.
    head: Option<u32>,
    /// The server sends all of the file or nothing.
    whole: bool,
    /// Whether the file cuts most of its packets into parts, so that they are copies. One
    /// that is in one piece is a copy then as well. It would keep the parts of all others
    /// that lie around it.
    pub scattered: bool,
    flights: Vec<Flight>,
    /// What kind of requests were given up without a result.
    dropped: Vec<Reason>,
    /// Whether nobody would notice for now that nothing arrives.
    rests: bool,
    /// By their position. None lies within another one.
    blocks: BTreeMap<u64, Block>,
    speed: Throughput,
    /// What arrives at the moment.
    flow: Flow,
}

impl Reads {
    pub fn new(address: &str, nearby: bool, fresh: bool) -> Self {
        Self {
            address: address.to_owned(),
            nearby,
            fresh,
            songs: false,
            size: None,
            version: None,
            head: None,
            whole: false,
            scattered: false,
            flights: Vec::new(),
            dropped: Vec::new(),
            rests: false,
            blocks: BTreeMap::new(),
            speed: Throughput::default(),
            flow: Flow::default(),
        }
    }

    /// This can turn out to be a radio station, if the address does not say otherwise.
    pub fn ask_for_songs(&mut self) {
        self.songs = !self.nearby && broadcast::can_be_station(&self.address);
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Whether a download is one of these.
    pub fn is_asked(&self, id: u32) -> bool {
        self.flight(id).is_some()
    }

    /// Give away the download that brings everything, with all that it brought. None if
    /// there is none, or if something of it is gone.
    pub fn hand_over(&mut self) -> Option<(u32, Vec<u8>)> {
        let flight = self.flights.pop().filter(|_| self.whole)?;
        let blocks = std::mem::take(&mut self.blocks);
        let mut bytes = Vec::new();
        for block in blocks.values() {
            bytes.extend_from_slice(&block.get()?);
        }
        bytes.extend(flight.bytes);
        (bytes.len() as u64 == flight.at).then_some((flight.id?, bytes))
    }

    /// The size of the file, once the server told.
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    /// Bits per second that the network carried lately.
    pub fn speed(&self) -> f64 {
        self.speed.rate().unwrap_or_default() as f64
    }

    /// How long so many more bytes of media take, if the network goes on as it does. None
    /// if nobody knows how fast it is.
    pub fn takes(&self, bytes: f64, now: Duration) -> Option<Duration> {
        self.flow.takes(bytes, self.coming(), now)
    }

    /// Whether it is time to ask for what follows on the media that is arriving.
    pub fn is_ending(&self, now: Duration) -> bool {
        let media = self.flights.iter();
        let mut media = media.filter(|flight| flight.reason == Reason::Media);
        media.all(|flight| flight.answered) && self.flow.is_ending(self.coming(), now)
    }

    /// How many bytes of media are arriving.
    fn coming(&self) -> u64 {
        let media = self.flights.iter();
        let media = media.filter(|flight| flight.answered && flight.reason == Reason::Media);
        media.map(|flight| flight.end - flight.at).sum()
    }

    /// Some bytes of a download arrived.
    pub fn measure(&mut self, id: u32, bytes: usize, now: Duration) {
        if self.flight(id).is_some() {
            self.flow.arrive(bytes, now);
        }
    }

    /// How many requests of a kind are on their way.
    pub fn count(&self, reason: Reason) -> usize {
        let same = self.flights.iter();
        same.filter(|flight| flight.reason == reason).count()
    }

    /// Whether more than half of everything that was asked for media is here.
    pub fn is_nearly_done(&self) -> bool {
        let media = self.flights.iter();
        let mut media = media.filter(|flight| flight.reason == Reason::Media);
        media.all(|flight| flight.end - flight.at <= (flight.end - flight.start) / 2)
    }

    /// Why media does not come, if there is little hope.
    pub fn trouble(&self) -> Option<&Error> {
        let media = self.flights.iter();
        let mut media = media.filter(|flight| flight.reason == Reason::Media);
        media.find_map(|flight| flight.trouble.as_ref())
    }

    /// Whether a request of a kind that is not media failed for good since the last time.
    pub fn has_dropped(&mut self, reason: Reason) -> bool {
        let before = self.dropped.len();
        self.dropped.retain(|dropped| *dropped != reason);
        self.dropped.len() < before
    }

    /// When to try something again.
    pub fn due(&self) -> Option<Duration> {
        let waiting = self.flights.iter().filter(|flight| flight.id.is_none());
        let waiting = waiting.filter(|flight| !self.rests(flight));
        let due = waiting.map(|flight| flight.due).min();
        due.filter(|due| *due < Duration::MAX)
    }

    /// Ask for the bytes from one position to another one, or to those that somebody asked
    /// for already.
    pub fn read(&mut self, from: u64, end: u64, reason: Reason, now: Duration, out: &mut Outbox) {
        let end = self.unknown(from, end.min(self.size.unwrap_or(end)));
        if from < end && !self.whole {
            self.flights.push(Flight::new(from, end, reason, now));
            self.send(now, out);
        }
    }

    /// Say whether the viewer paused with enough in hand. What failed too often then waits
    /// until that changes, or a device would ask a dead server for as long as it is paused.
    pub fn rest(&mut self, rests: bool) {
        self.rests = rests;
    }

    fn rests(&self, flight: &Flight) -> bool {
        self.rests && flight.trouble.is_some()
    }

    /// Send what is due.
    pub fn send(&mut self, now: Duration, out: &mut Outbox) {
        for at in 0..self.flights.len() {
            let flight = &self.flights[at];
            if flight.id.is_some() || flight.due > now || self.rests(flight) {
                continue;
            }
            let flight = &mut self.flights[at];
            let id = out.number();
            (flight.id, flight.began, flight.from) = (Some(id), now, flight.at);
            let ask = (self.songs && flight.at == 0).then_some(broadcast::ASK);
            let headers = ask.map(|(name, value)| (name, value.to_owned()));
            flight.answered = false;
            out.push(Act::Fetch(Fetch {
                id,
                address: self.address.clone(),
                range: (!self.whole).then(|| (flight.at, flight.end - 1)),
                header: false,
                reason: flight.reason,
                fresh: self.fresh,
                anonymous: false,
                patience: (!self.nearby).then_some(PATIENCE),
                headers: headers.into_iter().collect(),
                note: NOTE,
            }));
        }
    }

    /// Give up all requests that this does not hold for, and those without much hope. It
    /// gets the kind, the first byte that is not here yet and the end.
    pub fn retain(&mut self, out: &mut Outbox, wanted: impl Fn(Reason, u64, u64) -> bool) {
        if self.whole {
            return;
        }
        let mut kept = Vec::with_capacity(self.flights.len());
        for flight in std::mem::take(&mut self.flights) {
            let wanted = wanted(flight.reason, flight.fresh(), flight.end);
            if wanted && flight.trouble.is_none() {
                kept.push(flight);
                continue;
            }
            if let Some(id) = flight.id {
                out.push(Act::Cancel(id));
            }
            self.store(flight.fresh(), flight.bytes);
        }
        self.flights = kept;
    }

    /// The server answered.
    pub fn responded(
        &mut self,
        id: u32,
        response: &Response<'_>,
        now: Duration,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        if self.head == Some(id) {
            self.head = None;
            let length = response.length.map(|length| length.to_string());
            let access = source::after_head(response.status, length.as_deref());
            if let Ok(Access::Ranges(size)) = access
                && self.flights.iter().all(|flight| flight.at <= size)
            {
                self.size = Some(size);
            } else {
                self.load_all(now, out);
            }
            return Ok(());
        }
        let Some(at) = self.flight(id) else {
            return Ok(());
        };
        let alone = !self.flights.iter().any(|flight| flight.answered);
        let flight = &mut self.flights[at];
        flight.answered = true;
        self.flow.answer(flight.began, alone, now);
        let version = response.version.and_then(source::strong_etag);
        if matches!(response.status, 200 | 206) {
            source::check_version(self.version.as_deref(), version).map_err(|_| CHANGED)?;
        }
        if response.status == 200 {
            return self.take_all(at, response, now, out);
        }
        let ReadError::Status(status) = (match source::part(
            response.status,
            response.range,
            response.length,
            flight.at,
            flight.end - 1,
        ) {
            Ok(part) => {
                flight.end = part.end;
                flight.trouble = None;
                if self.size.is_none() {
                    self.version = version.map(str::to_owned);
                }
                match (self.size, part.total) {
                    // It can have grown. What was there is still there.
                    (Some(size), Some(total)) if total < size => return Err(CHANGED.into()),
                    (Some(_), _) => (),
                    (None, Some(total)) => self.size = Some(total),
                    (None, None) => {
                        let id = out.number();
                        self.head = Some(id);
                        out.push(Act::Fetch(Fetch {
                            id,
                            address: self.address.clone(),
                            range: None,
                            header: true,
                            reason: Reason::Media,
                            fresh: self.fresh,
                            anonymous: false,
                            patience: Some(PATIENCE),
                            headers: Vec::new(),
                            note: NOTE,
                        }));
                    }
                }
                return Ok(());
            }
            Err(error) => error,
        }) else {
            out.push(Act::Cancel(id));
            return self.failed(at, Failure::Damaged, now);
        };
        out.push(Act::Cancel(id));
        if status == 416 {
            let size = response
                .range
                .and_then(|range| range.strip_prefix("bytes */"));
            return self.cut(at, size.and_then(|size| size.parse().ok()));
        }
        let failure = match response.wait {
            Some(wait) => Failure::Busy { status, wait },
            None => Failure::Status(status),
        };
        self.failed(at, failure, now)
    }

    /// The server sends all of the file, whatever it was asked for.
    fn take_all(
        &mut self,
        at: usize,
        response: &Response<'_>,
        now: Duration,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        if let (Some(size), Some(length)) = (self.size, response.length)
            && size != length
        {
            return Err(CHANGED.into());
        }
        if (self.size.or(response.length)).is_some_and(|size| size > DOWNLOAD_LIMIT) {
            if self.size.is_none() {
                return Err(TOO_LARGE);
            }
            // It sent parts before, so it can do that again.
            if let Some(id) = self.flights[at].id {
                out.push(Act::Cancel(id));
            }
            return self.failed(at, Failure::Damaged, now);
        }
        let flight = self.flights.swap_remove(at);
        self.retain(out, |_, _, _| false);
        let version = response.version.and_then(source::strong_etag);
        self.version = self.version.take().or(version.map(str::to_owned));
        self.size = self.size.or(response.length);
        self.store(flight.fresh(), flight.bytes);
        self.whole = true;
        self.flights.push(Flight {
            id: flight.id,
            retries: flight.retries,
            ..Flight::new(
                0,
                self.size.unwrap_or(u64::MAX),
                Reason::Media,
                flight.began,
            )
        });
        Ok(())
    }

    /// Ask for all of the file at once, because nobody can say how long it is.
    fn load_all(&mut self, now: Duration, out: &mut Outbox) {
        self.retain(out, |_, _, _| false);
        self.whole = true;
        let flight = Flight::new(0, u64::MAX, Reason::Media, now);
        self.flights.push(flight);
        self.send(now, out);
    }

    /// Bytes arrived. `waiting` are the positions behind which somebody can go on. True if
    /// there is something new to look at.
    pub fn received(&mut self, id: u32, bytes: &[u8], waiting: &[u64]) -> Result<bool, Stop> {
        let Some(at) = self.flight(id) else {
            return Ok(false);
        };
        let flight = &mut self.flights[at];
        let room = usize::try_from(flight.end - flight.at).unwrap_or(usize::MAX);
        let bytes = &bytes[..bytes.len().min(room)];
        flight.bytes.extend_from_slice(bytes);
        flight.at += bytes.len() as u64;
        if self.whole && flight.at > DOWNLOAD_LIMIT {
            return Err(TOO_LARGE);
        }
        // Whoever sends all of it has to come to its end.
        if !self.whole && flight.at - flight.from >= WORKS {
            flight.retries = 0;
        }
        Ok(self.land(at, waiting))
    }

    /// Somebody can wait now for what nobody waited for when it arrived, and nothing else may
    /// arrive for long.
    pub fn look(&mut self, waiting: &[u64]) {
        for at in 0..self.flights.len() {
            self.land(at, waiting);
        }
    }

    /// Make a block of what a request brought, if that is enough or somebody waits for it.
    fn land(&mut self, at: usize, waiting: &[u64]) -> bool {
        let flight = &mut self.flights[at];
        let start = flight.fresh();
        let asked = |end: &u64| (start + 1..=flight.at).contains(end);
        if flight.bytes.len() < BLOCK && !waiting.iter().any(asked) {
            return false;
        }
        let bytes = std::mem::take(&mut flight.bytes);
        self.store(start, bytes);
        true
    }

    /// All of an answer arrived.
    pub fn finished(&mut self, id: u32, now: Duration, out: &mut Outbox) -> Result<(), Stop> {
        if self.head == Some(id) {
            self.head = None;
            self.load_all(now, out);
            return Ok(());
        }
        let Some(at) = self.flight(id) else {
            return Ok(());
        };
        let flight = &mut self.flights[at];
        let elapsed = now.saturating_sub(flight.began).as_secs_f64() * 1000.0;
        let count = u32::try_from(flight.at - flight.from).unwrap_or(u32::MAX);
        self.speed.observe(count, elapsed);
        if flight.end == u64::MAX {
            flight.end = flight.at;
            self.size = Some(flight.at);
        }
        if flight.at < flight.end {
            // The server says that this was all. If it says so again, the file is
            // shorter than it told.
            if count == 0 && flight.retries > 0 {
                return self.cut(at, None);
            }
            return self.failed(at, Failure::Lost, now);
        }
        let flight = self.flights.swap_remove(at);
        self.store(flight.fresh(), flight.bytes);
        Ok(())
    }

    /// An answer ended early.
    pub fn broke(
        &mut self,
        id: u32,
        cause: Cause,
        now: Duration,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        if self.head == Some(id) {
            self.head = None;
            self.load_all(now, out);
            return Ok(());
        }
        let Some(at) = self.flight(id) else {
            return Ok(());
        };
        if self.flights[at].at == self.flights[at].end {
            // Nothing of it is missing.
            return self.finished(id, now, out);
        }
        let failure = match cause {
            Cause::Lost => Failure::Lost,
            Cause::Timeout => Failure::Timeout,
            Cause::Refused => Failure::Refused,
        };
        self.failed(at, failure, now)
    }

    fn flight(&self, id: u32) -> Option<usize> {
        let mut flights = self.flights.iter();
        flights.position(|flight| flight.id == Some(id))
    }

    /// The file ends where this request should go on, or before that.
    fn cut(&mut self, at: usize, size: Option<u64>) -> Result<(), Stop> {
        let flight = self.flights.swap_remove(at);
        let size = size.unwrap_or(flight.at).min(flight.at);
        if size == 0 {
            return Err(Error::Media("The file is empty.").into());
        }
        self.size = Some(size);
        self.flights.retain(|other| other.at < size);
        for other in &mut self.flights {
            other.end = other.end.min(size);
        }
        self.store(flight.fresh(), flight.bytes);
        Ok(())
    }

    /// Try again later. What has arrived stays.
    fn failed(&mut self, at: usize, failure: Failure, now: Duration) -> Result<(), Stop> {
        let flight = &mut self.flights[at];
        let (start, bytes) = (flight.fresh(), std::mem::take(&mut flight.bytes));
        let again = |status| request_delay(status, flight.retries);
        let delay = match failure {
            Failure::Status(status) => again(Some(status)),
            Failure::Lost | Failure::Timeout => again(None),
            Failure::Busy { wait, .. } => {
                Some(wait).filter(|wait| *wait <= PAUSE && flight.retries < PAUSES)
            }
            Failure::Damaged => again(None).filter(|_| flight.retries < DOUBTS),
            Failure::Refused => None,
        };
        let passes = match failure {
            Failure::Status(status) => request_delay(Some(status), 0).is_some(),
            Failure::Lost | Failure::Timeout => true,
            Failure::Busy { .. } | Failure::Damaged | Failure::Refused => false,
        };
        (flight.id, flight.answered) = (None, false);
        flight.retries += 1;
        if flight.reason == Reason::Media {
            self.flow.lose();
        }
        if self.whole {
            // Nobody can ask such a server for the rest.
            flight.at = 0;
        }
        // As long as there is something to play, there is no harm in asking on.
        let slowly = passes.then_some(SLOW);
        let due = delay.or(slowly).and_then(|delay| now.checked_add(delay));
        flight.due = due.unwrap_or(Duration::MAX);
        if delay.is_none() {
            flight.trouble = Some(failure.into());
            if flight.reason != Reason::Media {
                let flight = self.flights.swap_remove(at);
                self.dropped.push(flight.reason);
            }
        }
        self.store(start, bytes);
        // Without a size there is nothing to play in the meantime.
        match self.trouble() {
            Some(error) if self.size.is_none() => Err(error.clone().into()),
            _ => Ok(()),
        }
    }

    /// Keep bytes that arrived.
    fn store(&mut self, start: u64, bytes: Vec<u8>) {
        let size = bytes.len() as u64;
        if size == 0 {
            return;
        }
        let end = start + size;
        if let Some((at, block)) = self.blocks.range_mut(..=start).next_back()
            && at + block.size >= end
            && let Some(bytes) = block.get()
        {
            block.held = Some(bytes);
            return;
        }
        let within = |(at, block): (&u64, &Block)| (at + block.size <= end).then_some(*at);
        let within: Vec<_> = self.blocks.range(start..end).filter_map(within).collect();
        for at in within {
            self.blocks.remove(&at);
        }
        // The packet that began in the block before goes on here.
        let before = self.blocks.range(..start).next_back();
        let open = before.filter(|(at, block)| block.end == End::Open && *at + block.size == start);
        let open = open.map(|(at, _)| *at);
        if let Some((at, (begun, _))) = open.and_then(|at| Some((at, self.own(at)?))) {
            self.insert(at, joined(begun, &bytes), End::Unknown);
        } else {
            self.insert(start, bytes, End::Unknown);
        }
    }

    fn insert(&mut self, start: u64, mut bytes: Vec<u8>, end: End) {
        bytes.shrink_to_fit();
        self.blocks.insert(start, Block::new(Arc::new(bytes), end));
    }

    /// Take a block out to change it, with what is known of its end. None if somebody has a
    /// part of it.
    fn own(&mut self, start: u64) -> Option<(Vec<u8>, End)> {
        let block = self.blocks.get_mut(&start)?;
        match Arc::try_unwrap(block.held.take()?) {
            Ok(bytes) => {
                let end = block.end;
                self.blocks.remove(&start);
                Some((bytes, end))
            }
            Err(held) => {
                block.held = Some(held);
                None
            }
        }
    }

    /// Move the beginning of a packet that goes on behind a block over to the next one, which
    /// can still be on its way. Then the packet is in one piece. Otherwise it would need a
    /// copy, which takes as much memory again until the last packet of both blocks is gone.
    ///
    /// `begins` gets the start and the end of a block, and tells from where on its bytes belong
    /// to what lies across that end. None if nobody knows yet. This has to come before anybody
    /// takes a packet from the new blocks.
    pub fn settle(&mut self, begins: impl Fn(u64, u64) -> Option<u64>) {
        let new = self.blocks.iter();
        let new = new.filter(|(_, block)| block.end == End::Unknown);
        let new: Vec<_> = new.map(|(at, block)| (*at, at + block.size)).collect();
        for (start, end) in new.into_iter().rev() {
            let Some(at) = begins(start, end) else {
                continue;
            };
            if let Some(block) = self.blocks.get_mut(&start) {
                block.end = End::Settled;
            }
            // A packet that fills whole blocks gets a copy after all. Only its last block has
            // something else in it, so that costs little.
            if at < start || at >= end || end - at >= BLOCK as u64 {
                continue;
            }
            let Some((mut bytes, _)) = self.own(start) else {
                continue;
            };
            let begun = bytes.split_off((at - start) as usize);
            if at > start {
                self.insert(start, bytes, End::Settled);
            }
            if let Some((rest, end)) = self.own(end) {
                self.insert(at, joined(begun, &rest), end);
            } else {
                self.insert(at, begun, End::Open);
            }
        }
    }

    /// The block with a byte, and where it starts.
    fn block(&self, at: u64) -> Option<(u64, Arc<Vec<u8>>)> {
        let before = self.blocks.range(..=at).rev();
        let mut before = before.filter_map(|(start, block)| Some((*start, block.get()?)));
        let (start, bytes) = before.next()?;
        (at - start < bytes.len() as u64).then_some((start, bytes))
    }

    /// All blocks that somebody holds on to, in order.
    pub fn blocks(&self) -> Vec<(u64, Arc<Vec<u8>>)> {
        let held = |(start, block): (&u64, &Block)| Some((*start, block.held.clone()?));
        self.blocks.iter().filter_map(held).collect()
    }

    /// Whether everything else comes before the end of the file, which is not here yet.
    pub fn is_in_order(&self) -> bool {
        self.whole && self.size.is_none_or(|size| self.reach(0) < size)
    }

    /// The position behind all that is here from a position on.
    pub fn reach(&self, mut at: u64) -> u64 {
        while let Some((start, bytes)) = self.block(at) {
            at = start + bytes.len() as u64;
        }
        at
    }

    /// The end of the last stretch before a position that is here or on its way.
    pub fn before(&self, at: u64) -> Option<u64> {
        let block = self.blocks.range(..at).next_back();
        let block = block.map(|(start, block)| start + block.size);
        let flights = self.flights.iter().map(|flight| flight.end);
        let ends = flights.chain(block).filter(|end| *end <= at);
        ends.max()
    }

    /// The first position that nobody asked for, from another one on.
    pub fn frontier(&self, mut at: u64) -> u64 {
        loop {
            let coming = |flight: &&Flight| flight.at <= at && at < flight.end;
            let reach = self.reach(at);
            if reach > at {
                at = reach;
            } else if let Some(flight) = self.arriving(at) {
                at = flight.at;
            } else if let Some(flight) = self.flights.iter().find(coming) {
                at = flight.end;
            } else {
                return at;
            }
        }
    }

    /// The end of what nobody asked for yet, from one position to another one. A little
    /// that is known in between does not count, since it costs less than a request.
    fn unknown(&self, from: u64, end: u64) -> u64 {
        let mut at = from;
        loop {
            let known = self.known_after(at);
            if known >= end {
                return end;
            }
            at = self.frontier(known);
            if at >= end || at - known > (known - from) / LITTLE {
                return known;
            }
        }
    }

    /// The first position after another one that is here or on its way.
    fn known_after(&self, at: u64) -> u64 {
        let here = |(start, block): (&u64, &Block)| block.get().map(|_| *start);
        let here = self.blocks.range(at + 1..).find_map(here);
        let coming = self.flights.iter().map(Flight::fresh);
        let coming = coming.filter(|start| *start > at).min();
        here.into_iter().chain(coming).min().unwrap_or(u64::MAX)
    }

    /// The request of which a byte arrived that is not in a block yet.
    fn arriving(&self, at: u64) -> Option<&Flight> {
        let arrived = |flight: &&Flight| (flight.fresh()..flight.at).contains(&at);
        self.flights.iter().find(arrived)
    }

    /// Whether a stretch of the file is here or on its way.
    pub fn state(&self, from: u64, end: u64) -> State {
        if self.reach(from) >= end {
            return State::Here;
        }
        match self.frontier(from) {
            at if at >= end => State::Coming,
            at => State::Missing(at),
        }
    }

    /// Some bytes of the file, if they are here. What lies in several blocks becomes one
    /// of its own, so that nobody has to load it again while somebody has it.
    pub fn take(&mut self, offset: u64, count: usize) -> Option<Piece> {
        let piece = self.view(offset, count)?;
        let known = self.blocks.get(&offset);
        if piece.size == piece.whole.len() && known.is_none_or(|known| known.size < count as u64) {
            let is_held = known.is_some_and(|known| known.held.is_some());
            let mut block = Block::new(Arc::clone(&piece.whole), End::Settled);
            block.held = block.held.filter(|_| is_held);
            self.blocks.insert(offset, block);
        }
        Some(piece)
    }

    /// The same for somebody who only has a look.
    pub fn view(&self, offset: u64, count: usize) -> Option<Piece> {
        let (start, whole) = self.block(offset)?;
        let from = usize::try_from(offset - start).ok()?;
        if from.checked_add(count)? <= whole.len() {
            return Some(Piece {
                whole,
                offset: from,
                size: count,
            });
        }
        let end = offset.checked_add(count as u64)?;
        if self.reach(offset) < end {
            return None;
        }
        let mut bytes = Vec::with_capacity(count);
        while bytes.len() < count {
            let at = offset + bytes.len() as u64;
            let (start, block) = self.block(at)?;
            let from = usize::try_from(at - start).ok()?;
            let more = (count - bytes.len()).min(block.len() - from);
            bytes.extend_from_slice(&block[from..from + more]);
        }
        Some(Piece::all(bytes))
    }

    /// The parts of something that the file cuts at any place.
    pub fn join(&mut self, parts: &[(u64, usize)]) -> Option<Piece> {
        if let [(offset, size)] = parts
            && !self.scattered
        {
            return self.take(*offset, *size);
        }
        let mut bytes = Vec::with_capacity(parts.iter().map(|part| part.1).sum());
        for (offset, size) in parts {
            bytes.extend_from_slice(self.view(*offset, *size)?.bytes()?);
        }
        Some(Piece::all(bytes))
    }

    /// Hold on to the blocks with bytes of these stretches. The others stay for as long as
    /// a packet needs them. From the position `rest` on, the little that no packet has
    /// stays as well.
    pub fn hold(&mut self, needs: &[(u64, u64)], rest: Option<u64>) {
        if self.whole {
            return;
        }
        let mut last = Vec::new();
        self.blocks.retain(|start, block| {
            let end = start + block.size;
            let keeps = rest.is_some_and(|rest| end > rest);
            let wanted = |need: &(u64, u64)| *start < need.1 && end > need.0;
            if !(block.rest && keeps || needs.iter().any(wanted))
                && let Some(held) = block.held.take()
                && keeps
                && Arc::strong_count(&held) == 1
            {
                last.push((*start, held));
                return false;
            }
            block.held.is_some() || block.bytes.strong_count() > 0
        });
        for (start, bytes) in last {
            self.keep_rest(start, &bytes);
        }
    }

    /// Keep what no other block has of this one.
    fn keep_rest(&mut self, start: u64, bytes: &[u8]) {
        let size = bytes.len() as u64;
        let mut parts = Vec::new();
        let mut at = self.reach(start);
        while at < start + size {
            let end = self.known_after(at).min(start + size);
            parts.push((at, end));
            at = self.reach(end);
        }
        if parts.iter().map(|part| part.1 - part.0).sum::<u64>() > REST.max(size / PART) {
            return;
        }
        for (at, end) in parts {
            let part = bytes[(at - start) as usize..(end - start) as usize].to_vec();
            let mut block = Block::new(Arc::new(part), End::Settled);
            block.rest = true;
            self.blocks.insert(at, block);
        }
    }

    /// How many bytes are here only because of this.
    #[cfg(test)]
    pub fn held(&self) -> u64 {
        let held = self.blocks.values().filter(|block| block.held.is_some());
        held.map(|block| block.size).sum()
    }
}

/// The bytes of two blocks that touch, in no more memory than they need.
fn joined(mut first: Vec<u8>, second: &[u8]) -> Vec<u8> {
    first.reserve_exact(second.len());
    first.extend_from_slice(second);
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 1_000_000;

    /// What the byte at a position is.
    fn byte(at: usize) -> u8 {
        (at % 251) as u8
    }

    /// Reads that have these stretches of the file, each in a block of its own.
    fn reads(stretches: &[(u64, u64)]) -> Reads {
        let mut reads = Reads::new("https://a.test/film", false, false);
        reads.size = Some(SIZE as u64);
        for &(from, end) in stretches {
            reads.store(from, (from as usize..end as usize).map(byte).collect());
        }
        reads
    }

    fn check(piece: &Piece, at: u64) {
        let right = |(place, found): (usize, &u8)| *found == byte(at as usize + place);
        assert!(piece.bytes().unwrap().iter().enumerate().all(right), "{at}");
    }

    #[test]
    fn what_lies_in_several_blocks_is_one_piece() {
        let mut reads = reads(&[(100, 200), (200, 300), (300, 301), (400, 500)]);
        for (at, count) in [(100, 100), (150, 151), (299, 2), (450, 0)] {
            let piece = reads.take(at, count).unwrap();
            assert_eq!(piece.size, count);
            check(&piece, at);
        }
        assert!(reads.take(299, 3).is_none());
        assert!(reads.take(50, 100).is_none());
        assert!(reads.take(u64::MAX, usize::MAX).is_none());
        assert_eq!((reads.reach(120), reads.reach(301)), (301, 301));
    }

    #[test]
    fn a_packet_keeps_its_bytes_and_leaves_the_rest() {
        let mut reads = reads(&[(0, 50_000), (50_000, 90_000), (90_000, 150_000)]);
        // One lies in two blocks, and nothing else shares them.
        let picture = reads.take(30, 80_000).unwrap();
        reads.hold(&[(90_000, 100_000)], Some(0));
        for (from, end) in [(0, 30), (30, 80_030), (80_030, 90_000), (90_000, 150_000)] {
            assert_eq!(reads.state(from, end), State::Here, "{from}");
        }
        assert_eq!(reads.held(), 30 + 9_970 + 60_000);
        check(&reads.view(10, 100).unwrap(), 10);
        check(&reads.view(80_000, 20_000).unwrap(), 80_000);
        // It stays like that for as long as somebody can want it.
        reads.hold(&[], Some(80_030));
        assert_eq!(reads.held(), 9_970);
        drop(picture);
        assert_eq!(reads.state(30, 80_030), State::Missing(30));
        reads.hold(&[], None);
        assert_eq!(reads.held(), 0);
    }

    #[test]
    fn a_block_of_which_no_packet_has_much_does_not_stay() {
        let mut reads = reads(&[(0, 100_000), (100_000, 200_000)]);
        let _sound = reads.take(99_000, 2_000).unwrap();
        reads.hold(&[], Some(0));
        assert_eq!(reads.held(), 0);
        assert_eq!(reads.state(99_000, 101_000), State::Here);
    }

    #[test]
    fn a_packet_that_lies_across_two_blocks_moves_to_the_second_one() {
        // The packets have 300 bytes each. Nobody has walked further than to the last one.
        let begins = |_, end: u64| (end < 4_500).then_some(end / 300 * 300);
        let mut reads = reads(&[(0, 1_000), (1_000, 2_000)]);
        reads.settle(begins);
        let starts = |reads: &Reads| reads.blocks.keys().copied().collect::<Vec<_>>();
        assert_eq!(starts(&reads), [0, 900, 1_800]);
        let one = reads.take(900, 300).unwrap();
        let other = reads.take(1_200, 300).unwrap();
        assert!(Arc::ptr_eq(&one.whole, &other.whole));
        check(&one, 900);
        // The beginning of the next one waits for the rest, and is here for everybody.
        assert_eq!(reads.state(1_800, 2_000), State::Here);
        assert!(reads.take(1_800, 300).is_none());
        let bytes = |from: usize, end| (from..end).map(byte).collect::<Vec<_>>();
        reads.store(2_000, bytes(2_000, 2_900));
        reads.settle(begins);
        assert_eq!(starts(&reads), [0, 900, 1_800, 2_700]);
        let next = reads.take(1_800, 300).unwrap();
        assert!(next.whole.len() == 900 && next.whole.capacity() == 900);
        check(&next, 1_800);
        // What comes too early can still be joined, but not what somebody has a part of.
        reads.store(4_600, bytes(4_600, 5_000));
        reads.settle(begins);
        assert!(reads.blocks[&4_600].end == End::Unknown);
        let has = reads.take(2_700, 100).unwrap();
        reads.store(2_900, bytes(2_900, 4_600));
        reads.settle(|_, end| Some(end / 300 * 300));
        assert_eq!(starts(&reads), [0, 900, 1_800, 2_700, 2_900, 4_500, 4_800]);
        for (at, count) in [(2_700, 300), (4_500, 300), (0, 5_000)] {
            check(&reads.take(at, count).unwrap(), at);
        }
        drop(has);
    }

    #[test]
    fn a_request_leaves_out_what_is_here() {
        let mut reads = reads(&[(1_000, 2_000), (100_000, 200_000)]);
        let mut out = Outbox::default();
        reads.read(0, 300_000, Reason::Media, Duration::ZERO, &mut out);
        reads.read(200_000, 300_000, Reason::Media, Duration::ZERO, &mut out);
        let ranges: Vec<_> = reads.flights.iter().map(|f| (f.at, f.end)).collect();
        assert_eq!(ranges, [(0, 1_000), (200_000, 300_000)]);
        assert_eq!(reads.state(0, 150_000), State::Missing(2_000));
        assert_eq!(reads.state(150_000, 250_000), State::Coming);
    }
}
