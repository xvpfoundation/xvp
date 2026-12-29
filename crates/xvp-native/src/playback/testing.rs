//! Helpers for the tests of this folder, and a [`Stage`] on which any source can play.

pub mod ogg;

use super::{
    Cause, Fetch, Format, Kind, Lane, News, Packet, Piece, Response, Status, index,
    shelf::Shelf,
    source::{Act, Feed, Held, Input, Outbox},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
    time::Duration,
};
use xvp_core::{
    captions::Cue,
    engine::Error,
    file::{self, Packing, Track},
    time::Time,
};

/// Numbers that look random and are the same in every run.
pub struct Dice(pub u64);

impl Dice {
    /// A number below `sides`.
    pub fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides.max(1)
    }
}

/// A format of which only the number matters.
pub fn format(number: u32, lane: Lane) -> Arc<Format> {
    let picture = lane == Lane::Picture;
    let track = Track {
        kind: if picture {
            file::Kind::Video
        } else {
            file::Kind::Audio
        },
        codec: if picture { "h264" } else { "aac" },
        language: String::new(),
        title: String::new(),
        enabled: true,
        forced: false,
        description: false,
        hearing_impaired: false,
        commentary: false,
        scale: 1000,
        grain: 1,
        width: 0,
        height: 0,
        rotation: 0,
        mirrored: false,
        aspect: (0, 0),
        rate: 0.,
        bitrate: 0,
        profile: -99,
        level: -99,
        color: None,
        dolby: false,
        sample_rate: 0,
        channels: 0,
        config: Vec::new(),
        records: Vec::new(),
        packing: Packing::Plain,
    };
    Arc::new(Format { number, track })
}

/// A packet of ten bytes.
pub fn packet(format: &Arc<Format>, present: Time, duration: Time, key: bool) -> Packet {
    Packet {
        format: Arc::clone(format),
        data: Piece::all(vec![0; 10]),
        decode: present,
        present,
        duration,
        key,
        shown: true,
        fresh: false,
        at_once: false,
    }
}

/// The answer to one request.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub range: Option<String>,
    pub length: Option<u64>,
    pub version: Option<String>,
    pub wait: Option<Duration>,
    pub body: Vec<u8>,
    /// The connection is lost after this many bytes.
    pub breaks: Option<usize>,
    /// Nothing comes at all.
    pub silent: bool,
}

impl Reply {
    pub fn status(status: u16) -> Self {
        Self {
            status,
            ..Self::default()
        }
    }
}

/// A server that has one file.
#[derive(Clone, Default)]
pub struct Server {
    pub bytes: Arc<Vec<u8>>,
    pub version: Option<&'static str>,
    /// It sends all of the file, whatever it is asked for.
    pub whole: bool,
    /// It does not say how large the file is.
    pub shy: bool,
    /// It says that the file is this large.
    pub claims: Option<u64>,
}

impl Server {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: Arc::new(bytes),
            ..Self::default()
        }
    }

    pub fn answer(&self, fetch: &Fetch) -> Reply {
        let size = self.bytes.len() as u64;
        let claims = self.claims.unwrap_or(size);
        let version = self.version.map(str::to_owned);
        let length = (!self.shy || fetch.header).then_some(claims);
        let Some((first, last)) = fetch.range.filter(|_| !self.whole) else {
            let body = if fetch.header { &[] } else { &self.bytes[..] };
            return Reply {
                status: 200,
                length: length.filter(|_| !self.shy),
                version,
                body: body.to_vec(),
                ..Reply::default()
            };
        };
        if first >= size {
            return Reply::status(416);
        }
        let last = last.min(claims - 1);
        let body = self.bytes[first as usize..(last + 1).min(size) as usize].to_vec();
        let total = length.map_or("*".to_owned(), |length| length.to_string());
        Reply {
            status: 206,
            range: Some(format!("bytes {first}-{last}/{total}")),
            length: Some(last + 1 - first),
            version,
            body,
            ..Reply::default()
        }
    }
}

type Site = Box<dyn FnMut(&Fetch, Duration) -> Reply>;

struct Transfer {
    fetch: Fetch,
    since: Duration,
    reply: Option<Reply>,
    sent: usize,
}

/// What an output showed or played while the clock ran from one place to another.
#[derive(Clone, Debug)]
pub struct Stretch {
    pub from: Time,
    pub until: Time,
    /// The format, the time and the bytes of each packet, in the order of time.
    pub seen: Vec<(u32, Time, Piece)>,
    /// The picture that was still on the screen when the clock skipped a hole.
    pub stays: Option<Time>,
}

/// An output with a queue of about a second.
struct Output {
    shelf: Shelf,
    used: bool,
    ended: bool,
    /// What it took since it was last emptied and is not over.
    queue: VecDeque<Packet>,
    /// The format and the decoding time of the last packet.
    last: Option<(u32, Time)>,
    /// When the packets that it showed are presented, since it was last emptied.
    shown: BTreeSet<Time>,
    stretches: Vec<Stretch>,
}

impl Output {
    fn empty(&mut self, at: Time) {
        // A picture that came while the clock waited at it was on the screen as well.
        let last = self.stretches.last().map(|last| (last.from, last.until));
        if let Some((_, until)) = last.filter(|(from, until)| from < until) {
            self.run(until);
        }
        self.queue.clear();
        self.shown.clear();
        self.last = None;
        self.begin(at);
    }

    /// The clock goes on from here.
    fn begin(&mut self, at: Time) {
        self.stretches.push(Stretch {
            from: at,
            until: at,
            seen: Vec::new(),
            stays: None,
        });
    }

    fn take(&mut self, packet: Packet, sound: bool) {
        let number = packet.format.number;
        let decode = packet.decode;
        assert!(packet.data.bytes().is_some_and(|bytes| !bytes.is_empty()));
        assert!(
            decode <= packet.present || !sound,
            "too late to show {packet:?}"
        );
        match self.last {
            Some((last, before)) if last == number && !packet.fresh => {
                assert!(decode >= before, "back from {before:?} to {decode:?}");
            }
            _ => assert!(
                packet.key && packet.fresh,
                "decoding begins here: {packet:?}"
            ),
        }
        self.last = Some((number, decode));
        // The clock waits for what belongs to the stretch that it runs through.
        let passed = self.stretches.last().is_some_and(|last| {
            let end = packet.present + packet.duration + Time::from_millis(2);
            packet.present >= last.from && end <= last.until
        });
        assert!(
            !passed || !packet.shown || !sound,
            "the clock did not wait for {:?} at {:?}",
            packet.present,
            self.stretches.last().map(|last| (last.from, last.until))
        );
        if packet.shown {
            let first = self.shown.insert(packet.present);
            assert!(first || !sound, "shown twice: {:?}", packet.present);
        }
        self.queue.push_back(packet);
    }

    /// Let the clock go on to a position.
    fn run(&mut self, to: Time) {
        let Some(stretch) = self.stretches.last_mut() else {
            return;
        };
        stretch.until = to;
        let mut over: Vec<_> = Vec::new();
        self.queue.retain(|packet| {
            let begun = packet.present <= to;
            if begun && packet.shown {
                over.push((packet.format.number, packet.present, packet.data.clone()));
            }
            !begun
        });
        over.sort_by_key(|seen| seen.1);
        stretch.seen.append(&mut over);
    }

    /// Whether there is something to show at a position.
    fn covers(&self, at: Time) -> bool {
        self.shelf.reaches(at) > at + Time::from_millis(2)
            || self
                .shelf
                .next_start(at)
                .is_some_and(|next| next <= at + Time::from_millis(100))
    }
}

/// How far the world goes at once.
const STEP: Duration = Duration::from_millis(10);
/// The source hears of the position this often.
const REPORT: Duration = Duration::from_millis(200);
/// It hears of it at once when an output has less than this.
const SHORT: Time = Time::from_millis(60);
/// How much an output holds.
const QUEUE: Time = Time::from_millis(1_000);
/// Bytes arrive in pieces of this size.
const CHUNK: usize = 16 * 1024;

/// A platform for one source: a network with a delay and a speed, a clock, and two
/// outputs that take their packets from the shelves. It carries out what the source
/// wants, as the player does, and does not go on if something is wrong: every packet
/// comes in decoding order, nothing is shown twice, and the clock only runs while there
/// is something to show.
pub(super) struct Stage<F> {
    pub feed: F,
    pub now: Duration,
    out: Outbox,
    site: Site,
    /// Time until a server answers.
    pub delay: Duration,
    /// Bytes per second that all requests share.
    pub speed: f64,
    credit: f64,
    transfers: Vec<Transfer>,
    pub requests: Vec<(Duration, Fetch)>,
    /// Bytes that arrived.
    pub received: u64,
    /// The time, the number of requests and the bytes that it took to get the first
    /// packets.
    pub first: Option<(Duration, usize, u64)>,
    /// Pictures sent to the decoder just to prepare for the first visible one.
    pub preroll: usize,
    outputs: [Output; 2],
    pub position: Time,
    pub rate: f64,
    pub running: bool,
    /// Whether the source has said where it begins.
    placed: bool,
    reported: Duration,
    starved: Option<(Time, Option<Time>)>,
    pub decodes: fn(&str) -> bool,
    answers: VecDeque<Vec<bool>>,
    pub news: Vec<(Duration, News)>,
    pub cues: Vec<(Time, Time, Option<Vec<Cue>>)>,
    /// What the packets needed that came, each once.
    pub formats: Vec<Arc<Format>>,
    pub kind: Option<Kind>,
    /// Whether somebody else should have the file.
    pub passed: bool,
    pub failure: Option<Error>,
    /// Whether the media makes sense. In a damaged file, an output can lack something
    /// or get it twice.
    pub sound: bool,
    /// Holes that the media has, in which the clock may run.
    pub holes: Vec<(Lane, Time, Time)>,
    /// How often the clock had to wait after it ran.
    pub stalls: usize,
    /// The most that both shelves held.
    pub most: u64,
}

impl<F: Feed> Stage<F> {
    pub fn new(feed: F, site: impl FnMut(&Fetch, Duration) -> Reply + 'static) -> Self {
        let output = |lane| Output {
            shelf: Shelf::new(lane),
            used: false,
            ended: false,
            queue: VecDeque::new(),
            last: None,
            shown: BTreeSet::new(),
            stretches: Vec::new(),
        };
        Self {
            feed,
            now: Duration::from_secs(1000),
            out: Outbox::default(),
            site: Box::new(site),
            delay: Duration::from_millis(50),
            speed: 5_000_000.0,
            credit: 0.0,
            transfers: Vec::new(),
            requests: Vec::new(),
            received: 0,
            first: None,
            preroll: 0,
            outputs: Lane::ALL.map(output),
            position: Time::ZERO,
            rate: 1.0,
            running: false,
            placed: false,
            reported: Duration::ZERO,
            starved: None,
            decodes: |_| true,
            answers: VecDeque::new(),
            news: Vec::new(),
            cues: Vec::new(),
            formats: Vec::new(),
            kind: None,
            passed: false,
            failure: None,
            sound: true,
            holes: Vec::new(),
            stalls: 0,
            most: 0,
        }
    }

    /// Whether nothing follows any more.
    pub fn is_over(&self) -> bool {
        let declined = |(_, news): &(Duration, News)| matches!(news, News::Declined(_));
        let over = self.failure.is_some() || self.kind.is_some() || self.passed;
        over || self.news.iter().any(declined)
    }

    /// Tell the source something, and carry out what it wants.
    pub fn send(&mut self, input: Input<'_>) {
        let viewer = matches!(
            input,
            Input::Play
                | Input::Pause
                | Input::Seek { .. }
                | Input::Rate(_)
                | Input::Select { .. }
                | Input::SecondSubtitle { .. }
                | Input::Subtitle { .. }
                | Input::Prefer(_)
        );
        if viewer && self.placed && !self.is_over() {
            // The source knows where the viewer was when this happened.
            self.report();
        }
        if !self.is_over() {
            self.feed.handle(input, self.now, &mut self.out);
            self.carry_out();
        }
    }

    fn report(&mut self) {
        self.reported = self.now;
        self.send(Input::Position(self.position));
    }

    /// The first picture that the screen shows once the clock runs.
    pub fn next_picture(&self) -> Option<Time> {
        let queue = self.outputs[0].queue.iter();
        let shown = queue.filter(|packet| packet.shown);
        shown.map(|packet| packet.present).min()
    }

    /// Go somewhere else, as a viewer does.
    pub fn seek(&mut self, to: Time) {
        // The source can let go of something when it hears where the viewer is.
        if self.placed && !self.is_over() {
            self.report();
        }
        let mut held = Vec::new();
        for lane in Lane::ALL {
            let stretches = self.outputs[index(lane)].shelf.held().into_iter();
            held.extend(stretches.map(|(from, until)| Held { lane, from, until }));
        }
        self.send(Input::Seek { to, held: &held });
    }

    /// Watch at another speed.
    pub fn hurry(&mut self, rate: f64) {
        self.rate = rate;
        self.send(Input::Rate(rate));
    }

    /// The memory of all blocks that hold something of the shelves, and of what the source
    /// holds on to itself, each once.
    pub fn memory(&self, source: &[(u64, Arc<Vec<u8>>)]) -> u64 {
        let shelves = self.outputs.iter().flat_map(|output| output.shelf.wholes());
        let source = source.iter().map(|(_, whole)| whole);
        let all = shelves.chain(source);
        let all: BTreeMap<_, _> = all.map(|it| (Arc::as_ptr(it), it.capacity())).collect();
        all.values().map(|capacity| *capacity as u64).sum()
    }

    /// How far the shelves go back from the position.
    pub fn past(&self) -> Time {
        let held = self.outputs.iter().flat_map(|output| output.shelf.held());
        let past = held.map(|(from, _)| self.position - from);
        past.max().unwrap_or(Time::ZERO)
    }

    /// The bytes of the packets on both shelves.
    pub fn media(&self) -> u64 {
        self.outputs.iter().map(|output| output.shelf.bytes()).sum()
    }

    fn carry_out(&mut self) {
        while let Some(act) = self.out.next() {
            assert!(!self.is_over(), "this comes too late: {act:?}");
            self.obey(act);
        }
        let kept = self.outputs.iter().map(|output| output.shelf.bytes());
        self.most = self.most.max(kept.sum());
        self.pull();
    }

    fn obey(&mut self, act: Act) {
        match act {
            Act::Fetch(fetch) => {
                let same = |(_, other): &(Duration, Fetch)| other.id == fetch.id;
                assert!(!self.requests.iter().any(same), "a number came twice");
                self.requests.push((self.now, fetch.clone()));
                self.transfers.push(Transfer {
                    fetch,
                    since: self.now,
                    reply: None,
                    sent: 0,
                });
            }
            Act::Cancel(id) => {
                let sent = self.transfers.iter().find(|t| t.fetch.id == id);
                let sent = sent.map_or(0, |transfer| transfer.sent as u64);
                let same = |(_, fetch): &&mut (Duration, Fetch)| fetch.id == id;
                if let Some((_, fetch)) = self.requests.iter_mut().find(same) {
                    // Somebody can ask again for what it did not bring.
                    let range = fetch.range.filter(|_| sent > 0);
                    fetch.range = range.map(|(first, _)| (first, first + sent - 1));
                }
                self.transfers.retain(|t| t.fetch.id != id);
            }
            Act::Inspect(formats) => {
                let answers = formats.iter().map(|mime| (self.decodes)(mime));
                self.answers.push_back(answers.collect());
            }
            Act::Append {
                lane,
                media,
                packets,
            } => {
                let taken = (self.now, self.requests.len(), self.received);
                self.first.get_or_insert(taken);
                if lane == Lane::Picture {
                    self.preroll += packets.iter().filter(|p| !p.shown).count();
                }
                for Packet { format, .. } in &packets {
                    if self
                        .formats
                        .iter()
                        .all(|known| known.number != format.number)
                    {
                        self.formats.push(Arc::clone(format));
                    }
                }
                let output = &mut self.outputs[index(lane)];
                assert!(!output.ended, "{lane:?} was over");
                output.used = true;
                output.shelf.append(media, packets);
                self.starved = None;
            }
            Act::Grows { lane, media, more } => {
                self.outputs[index(lane)].shelf.grows(media, more);
            }
            Act::Forget { lane, media } => self.outputs[index(lane)].shelf.forget(media),
            Act::Flush { to, keep } => {
                for output in &mut self.outputs {
                    match keep {
                        Some((from, until)) => output.shelf.keep(from, until),
                        None => output.shelf.clear(),
                    }
                    output.shelf.rewind(to);
                    output.ended = false;
                    output.empty(to);
                }
                (self.position, self.starved) = (to, None);
                self.placed = true;
            }
            Act::Replace { lane, from } => {
                // At the end, the clock can stand still a moment before the film is over.
                let over = self.status() == Some(Status::Ended);
                let near = from.is_near(self.position, Time::from_millis(2));
                assert!(
                    from == self.position || over && near,
                    "{from:?} at {:?}",
                    self.position
                );
                let output = &mut self.outputs[index(lane)];
                output.shelf.clear();
                output.ended = false;
                output.empty(from);
                self.starved = None;
            }
            Act::Skip(to) => {
                assert!(
                    to > self.position,
                    "{to:?} at {:?} {}",
                    self.position,
                    self.story()
                );
                for output in &mut self.outputs {
                    output.shelf.skip(to);
                    output.queue.retain(|packet| packet.present >= to);
                    let last = output.stretches.last().and_then(|last| last.seen.last());
                    let stays = last.map(|seen| seen.1);
                    output.begin(to);
                    if let Some(stretch) = output.stretches.last_mut() {
                        stretch.stays = stays;
                    }
                }
                (self.position, self.starved) = (to, None);
            }
            Act::Release(until) => {
                // Whatever this moment still needs stays there.
                assert!(
                    until <= self.position,
                    "{until:?} at {:?} {}",
                    self.position,
                    self.story()
                );
                for output in &mut self.outputs {
                    output.shelf.release(until);
                }
            }
            Act::Run => {
                assert!(!self.running, "it runs");
                self.running = true;
            }
            Act::Hold => {
                assert!(self.running, "it does not run");
                self.running = false;
                self.stalls += 1;
            }
            Act::End(lane) => {
                let output = &mut self.outputs[index(lane)];
                assert!(!output.ended, "{lane:?} ends twice");
                (output.used, output.ended) = (true, true);
            }
            Act::Cues {
                from, until, cues, ..
            } => self.cues.push((from, until, cues)),
            Act::Tell(news) => {
                if let News::Status(status) = news {
                    assert_ne!(self.status(), Some(status), "this is no news");
                }
                self.news.push((self.now, news));
            }
            Act::Is(kind) => self.kind = Some(kind),
            Act::Pass => self.passed = true,
            Act::Fail(error) => self.failure = Some(error),
        }
    }

    /// Let the outputs take what they have room for.
    fn pull(&mut self) {
        for output in &mut self.outputs {
            loop {
                let last = output.queue.iter().map(|packet| packet.decode).max();
                if last.is_some_and(|last| last > self.position + QUEUE) {
                    break;
                }
                let Some(packet) = output.shelf.next() else {
                    break;
                };
                output.take(packet, self.sound);
            }
        }
    }

    pub fn status(&self) -> Option<Status> {
        self.statuses().last().copied()
    }

    pub fn statuses(&self) -> Vec<Status> {
        let status = |(_, news): &(Duration, News)| match news {
            News::Status(status) => Some(*status),
            _ => None,
        };
        self.news.iter().filter_map(status).collect()
    }

    /// What an output showed in each stretch.
    pub fn stretches(&self, lane: Lane) -> &[Stretch] {
        &self.outputs[index(lane)].stretches
    }

    /// How much there is of an output from the position on.
    pub fn ahead(&self, lane: Lane) -> Time {
        self.outputs[index(lane)].shelf.reaches(self.position) - self.position
    }

    /// Go forward by this many seconds.
    pub fn run(&mut self, seconds: f64) {
        let end = self.now + Duration::from_secs_f64(seconds);
        while self.now < end && !self.is_over() {
            self.step();
        }
    }

    /// Go forward until something is true.
    pub fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let end = self.now + Duration::from_secs(600);
        while !done(self) {
            assert!(
                self.now < end && !self.is_over(),
                "{what}: {}",
                self.story()
            );
            self.step();
        }
    }

    pub fn step(&mut self) {
        let mut next = self.now + STEP;
        if let Some(at) = self.feed.deadline() {
            next = next.min(at.max(self.now));
        }
        let elapsed = next - self.now;
        self.now = next;
        self.move_clock(elapsed);
        while let Some(answers) = self.answers.pop_front() {
            self.send(Input::Inspected(&answers));
        }
        self.credit += self.speed * elapsed.as_secs_f64();
        self.transfer();
        let due = |stage: &Self| stage.feed.deadline().is_some_and(|at| at <= stage.now);
        for _ in 0..1000 {
            if !due(self) {
                break;
            }
            if self.placed {
                self.report();
            }
            self.send(Input::Tick);
        }
        assert!(!due(self), "the deadline does not pass");
        let used = self.outputs.iter().filter(|o| o.used && !o.ended);
        let ahead = used.map(|output| output.shelf.reaches(self.position) - self.position);
        let short = self.running && ahead.min().is_some_and(|ahead| ahead <= SHORT);
        if self.placed && (short || self.now >= self.reported + REPORT) {
            self.report();
        }
        self.look();
    }

    fn move_clock(&mut self, elapsed: Duration) {
        if !self.running {
            return;
        }
        let at = self.position;
        let used = self.outputs.iter().filter(|output| output.used);
        if !used.clone().any(|output| output.covers(at)) {
            return;
        }
        for lane in Lane::ALL {
            let output = &self.outputs[index(lane)];
            let hole = |(other, from, until): &(Lane, Time, Time)| {
                *other == lane && *from <= at + Time::from_millis(2) && at < *until
            };
            let fine = !self.sound
                || !output.used
                || output.covers(at)
                || output.ended && output.shelf.next_start(at).is_none()
                || self.holes.iter().any(hole);
            assert!(fine, "{lane:?} has nothing at {at:?}: {}", self.story());
        }
        let ends = used.map(|output| output.shelf.reaches(at));
        let seconds = elapsed.as_secs_f64() * self.rate;
        let to = at + Time::from_seconds(seconds).unwrap();
        // The clock stops where the last of the media ends.
        let end = ends.max().unwrap_or(to).max(at);
        self.position = to.min(end.max(at + Time::from_millis(1)));
        for output in &mut self.outputs {
            output.run(self.position);
        }
        self.pull();
    }

    /// Tell the source if the outputs have nothing at the position.
    fn look(&mut self) {
        let at = self.position;
        let used = self.outputs.iter().filter(|output| output.used);
        if used.clone().next().is_none() || used.clone().any(|output| output.covers(at)) {
            return;
        }
        let next = used.filter_map(|output| output.shelf.next_start(at)).min();
        if self.starved != Some((at, next)) && (next.is_some() || self.running) {
            self.starved = Some((at, next));
            self.send(Input::Position(at));
            self.send(Input::Starved { next });
        }
    }

    fn transfer(&mut self) {
        let ids = self.transfers.iter().map(|t| t.fetch.id);
        let mut ids: VecDeque<_> = ids.collect();
        while let Some(id) = ids.pop_front() {
            self.answer(id);
            if self.deliver(id) {
                // They share the network, so the others are next.
                ids.push_back(id);
                let last = self.transfers.iter().position(|t| t.fetch.id == id);
                if let Some(transfer) = last.map(|at| self.transfers.remove(at)) {
                    self.transfers.push(transfer);
                }
            }
        }
        // What nobody asked for in time is lost.
        self.credit = self.credit.min(CHUNK as f64);
    }

    fn find(&mut self, id: u32) -> Option<&mut Transfer> {
        self.transfers.iter_mut().find(|t| t.fetch.id == id)
    }

    fn end(&mut self, id: u32) {
        self.transfers.retain(|t| t.fetch.id != id);
    }

    fn answer(&mut self, id: u32) {
        let (now, delay) = (self.now, self.delay);
        let Some(transfer) = self.find(id) else {
            return;
        };
        if transfer.reply.is_some() || now < transfer.since + delay {
            return;
        }
        let fetch = transfer.fetch.clone();
        let reply = (self.site)(&fetch, now);
        if reply.silent {
            let patience = fetch.patience.unwrap_or(Duration::MAX);
            if now >= transfer_end(self.find(id), patience) {
                self.end(id);
                let cause = Cause::Timeout;
                self.send(Input::Broke { id, cause });
            }
            return;
        }
        if let Some(transfer) = self.find(id) {
            transfer.reply = Some(reply.clone());
        }
        if reply.status == 0 {
            self.end(id);
            let cause = Cause::Lost;
            return self.send(Input::Broke { id, cause });
        }
        let response = Response {
            status: reply.status,
            length: reply.length,
            range: reply.range.as_deref(),
            version: reply.version.as_deref(),
            date: None,
            wait: reply.wait,
            address: &fetch.address,
            ..Response::default()
        };
        self.send(Input::Responded { id, response });
    }

    /// Deliver the next bytes. False if there are none now.
    fn deliver(&mut self, id: u32) -> bool {
        let credit = self.credit as usize;
        let Some(transfer) = self.find(id) else {
            return false;
        };
        let Some(reply) = &transfer.reply else {
            return false;
        };
        let all = reply.body.len();
        let end = reply.breaks.unwrap_or(all).min(all);
        let from = transfer.sent;
        if from == end {
            let whole = end == all && reply.breaks.is_none();
            self.end(id);
            let cause = Cause::Lost;
            self.send(if whole {
                Input::Finished(id)
            } else {
                Input::Broke { id, cause }
            });
            return false;
        }
        let size = (end - from).min(CHUNK);
        if credit < size {
            return false;
        }
        transfer.sent += size;
        let bytes = reply.body[from..from + size].to_vec();
        self.credit -= size as f64;
        self.received += size as u64;
        self.send(Input::Received { id, bytes: &bytes });
        true
    }

    /// Bytes that were asked for more than once.
    pub fn twice(&self) -> u64 {
        let ranges = self.requests.iter().filter_map(|(_, fetch)| fetch.range);
        let mut ranges: Vec<_> = ranges.collect();
        ranges.sort_unstable();
        let (mut end, mut twice) = (0, 0);
        for (first, last) in ranges {
            twice += (last + 1).min(end).saturating_sub(first);
            end = end.max(last + 1);
        }
        twice
    }

    /// What happened, for a test that failed.
    pub fn story(&self) -> String {
        let start = Duration::from_secs(1000);
        let mut lines = vec![(self.now, format!("now at {:?}", self.position))];
        for (at, news) in &self.news {
            let mut text = format!("{news:?}");
            text.truncate(160);
            lines.push((*at, text));
        }
        for (at, fetch) in &self.requests {
            lines.push((*at, format!("{:?} {:?}", fetch.reason, fetch.range)));
        }
        lines.sort_by_key(|line| line.0);
        let line = |(at, text): &(Duration, String)| {
            format!("\n{:9.3} {text}", at.saturating_sub(start).as_secs_f64())
        };
        lines.iter().map(line).collect()
    }
}

fn transfer_end(transfer: Option<&mut Transfer>, patience: Duration) -> Duration {
    transfer.map_or(Duration::MAX, |t| t.since.saturating_add(patience))
}
