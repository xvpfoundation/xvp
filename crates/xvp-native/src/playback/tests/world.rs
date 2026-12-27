//! A platform that a test can wind forward: a network, a clock and two outputs.

use super::clip::{Label, read};
use crate::playback::{
    Cause, Event, Fetch, Lane, News, Order, Packet, Player, Reason, Response, Second, Source,
    Status, Step, index,
};
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
    time::Duration,
};
use xvp_core::{breaks, engine::Preferences, time::Time};

/// How far the world goes at once.
const STEP: Duration = Duration::from_millis(10);
/// Outputs take media until they have this much ahead of the clock.
const QUEUE: Time = Time::from_millis(800);
/// A picture stays on the screen for this long when another one should follow.
const PATIENT: Time = Time::from_millis(100);

pub fn ms(milliseconds: i64) -> Time {
    Time::from_millis(milliseconds)
}

pub fn wait(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

/// The answer of a server.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    /// Bytes that exist later than others: how many exist before each time.
    pub grows: Vec<(Duration, usize)>,
    pub retry: Option<Duration>,
    /// The connection is lost after this many bytes.
    pub breaks: Option<usize>,
    /// No answer comes at all.
    pub silent: bool,
    /// None comes for now. The server says it again and again until it has something to say.
    pub waits: bool,
    pub hide_length: bool,
    /// The `ETag`.
    pub version: Option<&'static str>,
    /// It is a download of the viewer, and no server has sent it.
    pub nearby: bool,
    /// The size of the whole of which this is a stretch.
    pub total: Option<u64>,
    /// Somebody who sends without an end, instead of a body. The connection can still break,
    /// or be closed there as if that was all.
    pub live: Option<Sender>,
    pub closes: bool,
    pub station: Option<String>,
    pub interval: Option<u32>,
}

/// Gives all bytes of a connection that there are at a time, from one of them on.
#[derive(Clone)]
pub struct Sender(pub Rc<dyn Fn(usize, Duration) -> Vec<u8>>);

impl std::fmt::Debug for Sender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sender")
    }
}

impl Reply {
    pub fn ok(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            body,
            ..Self::default()
        }
    }

    pub fn status(status: u16) -> Self {
        Self {
            status,
            ..Self::default()
        }
    }
}

struct Transfer {
    fetch: Fetch,
    since: Duration,
    /// None until the server got the request.
    reply: Option<Rc<Reply>>,
    answered: bool,
    sent: usize,
}

/// One output with a queue, as a renderer has it.
#[derive(Default)]
pub struct Screen {
    /// The packets since it was last emptied, without those that are over.
    queue: VecDeque<Packet>,
    /// Where the decoder began anew, and the numbers of the formats.
    pub begins: Vec<Time>,
    pub formats: Vec<u32>,
    asking: bool,
    /// The format and the decoding time of the last packet.
    last: Option<(u32, Time)>,
    pub flushes: usize,
    pub taken: usize,
    /// What each key picture says about itself, and the level that its format has.
    pub levels: Vec<(Label, u8)>,
}

impl Screen {
    fn take(&mut self, packet: Packet) {
        self.taken += 1;
        let Packet {
            format,
            decode,
            fresh,
            key,
            data,
            at_once,
            ..
        } = &packet;
        assert!(data.bytes().is_some_and(|bytes| !bytes.is_empty()));
        match self.last {
            None => assert!(*key && *fresh, "a decoder begins with a key picture"),
            Some((number, _)) if number != format.number => assert!(*key, "a new format"),
            Some((_, last)) => {
                assert!(
                    *fresh || *decode >= last,
                    "back from {last:?} to {decode:?}"
                );
            }
        }
        if *fresh {
            assert!(*key, "a decoder begins anew with a key picture");
        }
        // It takes the place of every picture that the output has.
        let waits = self.queue.iter().any(|packet| packet.shown);
        assert!(!at_once || !waits, "pictures get lost");
        if *key && format.track.codec == "h264" {
            let label = read(data.bytes().unwrap());
            self.levels.push((label, format.track.config[3]));
        }
        self.last = Some((format.number, *decode));
        if *fresh {
            self.begins.push(packet.present);
        }
        if self.formats.last() != Some(&format.number) {
            self.formats.push(format.number);
        }
        self.queue.push_back(packet);
    }

    /// Let go of what nobody sees or hears any more.
    fn tidy(&mut self, at: Time) {
        while self
            .queue
            .get(100)
            .is_some_and(|packet| packet.present < at)
        {
            self.queue.pop_front();
        }
    }

    /// What it shows at a position, or plays.
    pub fn shows(&self, at: Time) -> Option<&Packet> {
        let begun = |packet: &&Packet| packet.shown && packet.present <= at + ms(1);
        let last = self.queue.iter().filter(begun);
        last.max_by_key(|packet| packet.present)
    }
}

type Site = Box<dyn FnMut(&Fetch, Duration) -> Reply>;

pub struct World {
    pub player: Player,
    pub now: Duration,
    site: Site,
    transfers: Vec<Transfer>,
    /// Time until a server answers, and bytes per second.
    pub delay: Duration,
    pub speed: f64,
    /// Whether all downloads get the same part of that. If not, one comes after the other.
    pub shares: bool,
    credit: f64,
    /// How far it goes at once.
    pub stride: Duration,
    /// How fast the clock runs, and where it was when.
    pub rate: f64,
    anchor: (Time, Duration),
    pub screens: [Screen; 2],
    pub news: Vec<(Duration, News)>,
    pub requests: Vec<(Duration, Fetch)>,
    /// How many bytes each of them got.
    pub sent: Vec<(Fetch, usize)>,
    /// How often the clock was set.
    pub sets: Vec<Time>,
    /// How long the clock ran with nothing to show, for each output that is used.
    pub gaps: [Duration; 2],
    /// Which outputs have to have something.
    pub needs: [bool; 2],
    /// Everything that was on the screen: the position and what the media says.
    pub seen: Vec<(Time, Label)>,
    answers: VecDeque<Vec<bool>>,
    /// What this device decodes.
    pub decodes: fn(&str) -> bool,
    /// Nobody hears what it says about that.
    pub deaf: bool,
    ids: HashMap<u32, ()>,
    pub second: SecondScreen,
}

/// The player that shows the breaks. Every ad takes as long as its name says, in
/// milliseconds, and one that is called `broken` does not open. From `never` nobody hears
/// anything, and `stops` gets stuck after two seconds.
#[derive(Default)]
pub struct SecondScreen {
    /// The number of the ad, its length, when it is ready and how far it is.
    ad: Option<(u32, Option<Duration>, Duration, Duration)>,
    plays: bool,
    /// How far it gets.
    stuck: Option<Duration>,
    /// Whether it is over the first one.
    pub over: bool,
    /// Everything that it was told, with the position of the first one.
    pub told: Vec<(Time, Second)>,
}

impl SecondScreen {
    fn hear(&mut self, second: Second, position: Time, now: Duration) {
        match &second {
            Second::Open { number, address } => {
                let name = address.rsplit('/').next().unwrap();
                let length = name.parse().ok().map(wait);
                self.ad = Some((*number, length, now + wait(300), Duration::ZERO));
                self.plays = false;
                self.stuck = None;
                match name {
                    "never" => self.ad = None,
                    "stops" => {
                        self.stuck = Some(wait(2_000));
                        self.ad =
                            Some((*number, Some(wait(4_000)), now + wait(300), Duration::ZERO));
                    }
                    _ => (),
                }
            }
            Second::Show(Some(_)) => self.over = true,
            Second::Show(None) => self.plays = false,
            Second::Play(plays) => self.plays = *plays,
            Second::Close => (self.ad, self.over, self.plays) = (None, false, false),
        }
        self.told.push((position, second));
    }

    /// What happens in it in this time.
    fn run(&mut self, elapsed: Duration, now: Duration) -> Option<(u32, breaks::Event)> {
        let (number, length, ready, at) = self.ad.as_mut()?;
        if now < *ready {
            return None;
        }
        let Some(length) = *length else {
            return self.ad.take().map(|ad| (ad.0, breaks::Event::Failed));
        };
        if *ready + elapsed > now {
            return Some((*number, breaks::Event::Ready));
        }
        if !self.plays {
            return None;
        }
        *at = (*at + elapsed).min(self.stuck.unwrap_or(Duration::MAX));
        let event = if *at >= length {
            self.plays = false;
            breaks::Event::Ended(length.into())
        } else {
            breaks::Event::At((*at).into())
        };
        Some((*number, event))
    }
}

impl World {
    pub fn new(
        source: Source,
        preferences: Preferences,
        site: impl FnMut(&Fetch, Duration) -> Reply + 'static,
    ) -> Self {
        Self {
            player: Player::new(source, preferences),
            now: Duration::from_secs(1000),
            site: Box::new(site),
            transfers: Vec::new(),
            delay: wait(40),
            speed: 2_000_000.0,
            shares: false,
            credit: 0.0,
            stride: STEP,
            rate: 0.0,
            anchor: (Time::ZERO, Duration::ZERO),
            screens: Default::default(),
            news: Vec::new(),
            requests: Vec::new(),
            sent: Vec::new(),
            sets: Vec::new(),
            gaps: [Duration::ZERO; 2],
            needs: [true; 2],
            seen: Vec::new(),
            answers: VecDeque::new(),
            decodes: |_| true,
            deaf: false,
            ids: HashMap::new(),
            second: SecondScreen::default(),
        }
    }

    pub fn position(&self) -> Time {
        let (at, since) = self.anchor;
        let elapsed = (self.now - since).as_secs_f64() * self.rate;
        at + Time::from_seconds(elapsed).unwrap()
    }

    pub fn send(&mut self, event: Event<'_>) {
        let position = self.position();
        self.player.handle(event, self.now, position);
        self.carry_out();
    }

    /// From now on the servers say something else.
    pub fn change(&mut self, site: impl FnMut(&Fetch, Duration) -> Reply + 'static) {
        self.site = Box::new(site);
    }

    /// Go one picture further, or one back.
    pub fn go(&mut self, forward: bool) -> Option<Step> {
        let position = self.position();
        let step = self.player.step(forward, self.now, position);
        self.carry_out();
        step
    }

    fn carry_out(&mut self) {
        while let Some(order) = self.player.poll() {
            match order {
                Order::Fetch(fetch) => {
                    let unknown = self.ids.insert(fetch.id, ()).is_none();
                    assert!(unknown, "a number came twice");
                    self.requests.push((self.now, fetch.clone()));
                    self.sent.push((fetch.clone(), 0));
                    self.transfers.push(Transfer {
                        fetch,
                        since: self.now,
                        reply: None,
                        answered: false,
                        sent: 0,
                    });
                }
                Order::Cancel(id) => {
                    let before = self.transfers.len();
                    self.transfers.retain(|transfer| transfer.fetch.id != id);
                    assert_eq!(self.transfers.len() + 1, before, "{id} is not on its way");
                }
                Order::Inspect(formats) => {
                    let decodes = self.decodes;
                    let answers = formats.iter().map(|mime| decodes(mime)).collect();
                    self.answers.push_back(answers);
                }
                Order::Supply(lane) => {
                    self.screens[index(lane)].asking = true;
                    self.pull(lane);
                }
                Order::Flush(lane) => {
                    let screen = &mut self.screens[index(lane)];
                    screen.queue.clear();
                    screen.last = None;
                    screen.flushes += 1;
                }
                Order::Clock { rate, at } => {
                    let position = at.unwrap_or(self.position());
                    self.sets.extend(at);
                    self.anchor = (position, self.now);
                    self.rate = rate;
                }
                Order::Tell(news) => {
                    if news == News::Status(Status::Playing) {
                        assert!(self.rate > 0.0 || self.second.over, "it does not play");
                    }
                    if let News::Second(second) = &news {
                        let position = self.position();
                        self.second.hear(second.clone(), position, self.now);
                    }
                    let last = self.news.iter().rev().find_map(|(_, news)| match news {
                        News::Status(status) => Some(*status),
                        _ => None,
                    });
                    if let News::Status(status) = news {
                        assert_ne!(last, Some(status), "this is no news");
                    }
                    self.news.push((self.now, news));
                }
            }
        }
        for lane in Lane::ALL {
            self.pull(lane);
        }
    }

    /// Let an output take what it has room for.
    fn pull(&mut self, lane: Lane) {
        let position = self.position();
        let screen = &mut self.screens[index(lane)];
        screen.tidy(position);
        while screen.asking {
            let last = screen.queue.iter().map(|packet| packet.present).max();
            if last.is_some_and(|last| last > position + QUEUE) {
                return;
            }
            match self.player.next(lane) {
                Some(packet) => screen.take(packet),
                None => screen.asking = false,
            }
        }
    }

    /// Go forward by this many seconds.
    pub fn run(&mut self, seconds: f64) {
        let end = self.now + Duration::from_secs_f64(seconds);
        while self.now < end {
            self.step(end);
        }
    }

    /// Go forward until something is true.
    pub fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let end = self.now + Duration::from_secs(400);
        while !done(self) {
            assert!(self.now < end, "never: {what}. {}", self.story());
            self.step(end);
        }
    }

    fn step(&mut self, end: Duration) {
        let mut next = (self.now + self.stride).min(end);
        if let Some(at) = self.player.deadline() {
            next = next.min(at.max(self.now));
        }
        let elapsed = next - self.now;
        self.watch(elapsed);
        self.now = next;
        for lane in Lane::ALL {
            self.pull(lane);
        }
        while let Some(answers) = self.answers.pop_front() {
            if !self.deaf {
                self.send(Event::Inspected(answers));
            }
        }
        self.transfer(elapsed);
        if let Some((number, event)) = self.second.run(elapsed, self.now) {
            self.send(Event::Second { number, event });
        }
        if self.player.deadline().is_some_and(|at| at <= self.now) {
            self.send(Event::Tick);
            let again = self.player.deadline().filter(|at| *at <= self.now);
            if again.is_some() {
                self.send(Event::Tick);
                let again = self.player.deadline().filter(|at| *at <= self.now);
                let called = self.player.is_called();
                assert!(again.is_none() || called, "the deadline does not pass");
            }
        }
        // A reader with a thread of its own can find more at any time.
        for _ in 0..1000 {
            if !self.player.is_called() {
                break;
            }
            self.send(Event::Tick);
        }
    }

    /// Look at the outputs for as long as the clock runs.
    fn watch(&mut self, elapsed: Duration) {
        let position = self.position();
        for lane in Lane::ALL {
            let screen = &self.screens[index(lane)];
            let shows = screen.shows(position);
            if let Some(packet) = shows.filter(|_| lane == Lane::Picture) {
                let label = read(packet.data.bytes().unwrap());
                if self.seen.last().is_none_or(|last| last.1 != label) {
                    self.seen.push((position, label));
                }
            }
            let covers = |p: &Packet| position < p.present + p.duration + PATIENT;
            let soon = |p: &Packet| p.present > position && p.present < position + PATIENT;
            let covered = shows.is_some_and(covers) || screen.queue.iter().any(soon);
            if self.rate > 0.0 && self.needs[index(lane)] && !covered {
                self.gaps[index(lane)] += elapsed;
            }
        }
    }

    fn transfer(&mut self, elapsed: Duration) {
        self.credit = (self.credit + self.speed * elapsed.as_secs_f64()).min(self.speed / 10.0);
        let ids: Vec<_> = self.transfers.iter().map(|t| t.fetch.id).collect();
        if !self.shares {
            return ids.into_iter().for_each(|id| self.advance(id, f64::MAX));
        }
        // What one of them cannot use is for the others.
        let mut before = f64::MAX;
        while self.credit >= 1.0 && self.credit < before {
            before = self.credit;
            let share = (before / ids.len() as f64).max(1_000.0);
            ids.iter().for_each(|id| self.advance(*id, share));
        }
    }

    fn transfer_of(&mut self, id: u32) -> Option<&mut Transfer> {
        self.transfers.iter_mut().find(|t| t.fetch.id == id)
    }

    /// Bring a download on, by so many bytes at most.
    fn advance(&mut self, id: u32, most: f64) {
        let now = self.now;
        let delay = self.delay;
        let Some(transfer) = self.transfer_of(id) else {
            return;
        };
        let patience = transfer.fetch.patience.unwrap_or(Duration::from_secs(60));
        if transfer.sent == 0 && now >= transfer.since + patience {
            return self.drop(id, Cause::Timeout);
        }
        if now < transfer.since + delay {
            return;
        }
        let fetch = transfer.fetch.clone();
        if transfer.reply.is_none() {
            let reply = (self.site)(&fetch, now);
            if reply.waits {
                return;
            }
            self.transfer_of(id).unwrap().reply = Some(Rc::new(reply));
        }
        let transfer = self.transfer_of(id).unwrap();
        let reply = transfer.reply.clone().unwrap();
        if reply.silent {
            return;
        }
        if reply.status == 0 {
            return self.drop(id, Cause::Lost);
        }
        if !transfer.answered {
            transfer.answered = true;
            let length = Some(reply.body.len() as u64);
            let range = fetch.range.filter(|_| reply.status == 206);
            let total = reply.total.map_or("*".to_owned(), |size| size.to_string());
            let range = range.map(|(first, _)| {
                let last = first + reply.body.len().max(1) as u64 - 1;
                format!("bytes {first}-{last}/{total}")
            });
            self.send(Event::Responded {
                id,
                response: Response {
                    status: reply.status,
                    length: length
                        .filter(|_| !reply.hide_length && reply.grows.is_empty())
                        .filter(|_| reply.live.is_none()),
                    range: range.as_deref(),
                    wait: reply.retry,
                    address: &fetch.address,
                    date: Some("Thu, 24 Dec 2026 04:00:00 GMT"),
                    version: reply.version,
                    station: reply.station.as_deref(),
                    interval: reply.interval,
                    nearby: reply.nearby,
                },
            });
        }
        if let Some(sender) = &reply.live {
            return self.listen(id, &reply, sender);
        }
        let ready = reply.grows.iter().take_while(|(at, _)| *at <= now).last();
        let ready = match (ready, reply.grows.is_empty()) {
            (_, true) => reply.body.len(),
            (Some((_, size)), _) => (*size).min(reply.body.len()),
            (None, _) => 0,
        };
        // Who asks for the header only gets nothing else.
        let whole = if fetch.header { 0 } else { reply.body.len() };
        let end = ready.min(reply.breaks.unwrap_or(usize::MAX)).min(whole);
        let least = self.credit - most;
        while self.credit >= least.max(0.0) + 1.0 {
            let credit = (self.credit - least.max(0.0)) as usize;
            let Some(transfer) = self.transfer_of(id) else {
                return;
            };
            let from = transfer.sent;
            let size = (end - from).min(16 * 1024).min(credit);
            if size == 0 {
                break;
            }
            transfer.sent += size;
            self.credit -= size as f64;
            let sent = self.sent.iter_mut().rfind(|(fetch, _)| fetch.id == id);
            sent.unwrap().1 += size;
            let bytes = &reply.body[from..from + size];
            self.send(Event::Received { id, bytes });
        }
        let Some(transfer) = self.transfer_of(id) else {
            return;
        };
        if reply.breaks == Some(transfer.sent) {
            self.drop(id, Cause::Lost);
        } else if transfer.sent == whole {
            self.transfers.retain(|t| t.fetch.id != id);
            self.send(Event::Finished(id));
        }
    }

    /// Take what somebody sends who does not stop.
    fn listen(&mut self, id: u32, reply: &Reply, sender: &Sender) {
        let Some(transfer) = self.transfer_of(id) else {
            return;
        };
        let from = transfer.sent;
        let most = reply.breaks.map_or(usize::MAX, |end| end - from);
        let mut bytes = (sender.0)(from, self.now);
        bytes.truncate(most.min(self.credit as usize));
        self.credit -= bytes.len() as f64;
        for part in bytes.chunks(16 * 1024) {
            let Some(transfer) = self.transfer_of(id) else {
                return;
            };
            transfer.sent += part.len();
            self.send(Event::Received { id, bytes: part });
        }
        if self.transfer_of(id).is_some() && bytes.len() == most {
            if reply.closes {
                self.transfers.retain(|t| t.fetch.id != id);
                self.send(Event::Finished(id));
            } else {
                self.drop(id, Cause::Lost);
            }
        }
    }

    fn drop(&mut self, id: u32, cause: Cause) {
        self.transfers.retain(|t| t.fetch.id != id);
        self.send(Event::Broke { id, cause });
    }

    /// Whoever holds the network cable pulls it. What is on its way is lost.
    pub fn cut(&mut self) {
        while let Some(transfer) = self.transfers.first() {
            self.drop(transfer.fetch.id, Cause::Lost);
        }
    }

    /// An output drops everything, as the system makes it do.
    pub fn lose(&mut self, lane: Lane) {
        let screen = &mut self.screens[index(lane)];
        screen.queue.clear();
        screen.last = None;
        screen.asking = false;
        self.send(Event::Lost(lane));
    }

    pub fn status(&self) -> Status {
        self.statuses().last().copied().unwrap_or_default()
    }

    pub fn statuses(&self) -> Vec<Status> {
        let status = |(_, news): &(Duration, News)| match news {
            News::Status(status) => Some(*status),
            _ => None,
        };
        self.news.iter().filter_map(status).collect()
    }

    pub fn is_playing(&self) -> bool {
        self.status() == Status::Playing
    }

    /// The picture that is on the screen.
    pub fn picture(&self) -> Option<Label> {
        let packet = self.screens[0].shows(self.position())?;
        Some(read(packet.data.bytes()?))
    }

    pub fn sound(&self) -> Option<Label> {
        let packet = self.screens[1].shows(self.position())?;
        Some(read(packet.data.bytes()?))
    }

    /// The addresses of the media that was asked for, by their end.
    pub fn media(&self) -> Vec<String> {
        let media = self.requests.iter().map(|(_, fetch)| fetch);
        let media = media.filter(|fetch| fetch.reason == Reason::Media);
        let name = |fetch: &Fetch| {
            let address = &fetch.address;
            address
                .split_once(".test/")
                .map_or(address.clone(), |a| a.1.to_owned())
        };
        media.map(name).collect()
    }

    /// The end of the timeline, and how far from it a viewer belongs.
    pub fn timeline(&self) -> Option<(Time, Time, bool, Time)> {
        self.news.iter().rev().find_map(|(_, news)| match news {
            News::Timeline {
                start,
                end,
                live,
                distance,
            } => Some((*start, *end, *live, *distance)),
            _ => None,
        })
    }

    /// Playback went without a visible or audible hole.
    pub fn assert_smooth(&self) {
        assert_eq!(self.gaps, [Duration::ZERO; 2], "{}", self.story());
        assert_eq!(self.player.health().stalls, 0, "{}", self.story());
    }

    /// What happened, for a test that failed.
    pub fn story(&self) -> String {
        let start = Duration::from_secs(1000);
        let mut lines = vec![(self.now, format!("now at {:?}", self.position()))];
        for (at, news) in &self.news {
            let mut text = format!("{news:?}");
            text.truncate(160);
            lines.push((*at, text));
        }
        for (at, fetch) in &self.requests {
            lines.push((*at, format!("{} {:?}", fetch.address, fetch.range)));
        }
        lines.sort_by_key(|line| line.0);
        let line = |(at, text): &(Duration, String)| {
            format!("\n{:9.3} {text}", at.saturating_sub(start).as_secs_f64())
        };
        lines.iter().map(line).collect()
    }
}
