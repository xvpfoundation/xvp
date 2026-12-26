mod queue;

use super::*;
use crate::{
    playback::{
        Response, Status,
        testing::Dice,
        tests::{
            self, clip,
            service::{Live, Service, Sound, short},
            world::{Reply, ms},
        },
    },
    render::{
        Instant,
        testing::{
            Manner, Screen, Skill, millis,
            network::{Happening, Network},
            seeds,
            theater::{Note, START, Theater},
        },
    },
};
use std::{cell::Cell, rc::Rc};

/// How long a picture is seen.
const LASTING: Time = Time::from_millis(40);

/// A whole player: the engine with a service on the network, and both halves with their
/// devices.
struct Studio {
    theater: Theater,
    network: Network,
    director: Director,
    /// The engine is busy until this moment.
    busy: Instant,
    /// How often it has worked without any time going by.
    spins: usize,
    /// How many orders were carried out when it looked last.
    known: (u32, u32),
    /// What the sound has told of its way.
    latency: Duration,
    pauses: u32,
    news: Vec<(Instant, News)>,
    muted: usize,
    /// The server fails now and then.
    fails: Rc<Cell<bool>>,
    /// Where another recording begins. The sound of the one before ends a little earlier.
    breaks: Vec<Time>,
    /// The halves are still busy with another film.
    waits: bool,
    /// The film that comes next, and whether it may come without a gap. Nothing happens in its
    /// theater.
    next: Option<Box<Self>>,
    may: bool,
    /// Whether the viewer wants to play.
    plays: bool,
}

/// How a recording differs from the usual ones of a service.
#[derive(Clone, Copy, Debug, Default)]
struct Take {
    /// Its pictures have another setup.
    has_other_pictures: bool,
    /// Its sound comes from six sides, or in a way that nobody here can decode.
    is_wide: bool,
    is_odd: bool,
}

impl Take {
    fn any(dice: &mut Dice) -> Self {
        Self {
            has_other_pictures: dice.roll(2) == 0,
            is_wide: dice.roll(2) == 0,
            is_odd: dice.roll(4) == 0,
        }
    }

    /// The setup of a usual recording becomes the one of this.
    fn setup(self, mut bytes: Vec<u8>) -> Vec<u8> {
        let mut change = |old: &[u8], new: &[u8]| {
            let at = bytes.windows(old.len()).position(|part| part == old);
            if let Some(at) = at {
                bytes[at..at + new.len()].copy_from_slice(new);
            }
        };
        if self.has_other_pictures {
            // Another level.
            change(&clip::SPS, &[0x67, 0x42, 0xc0, 0x0b]);
        }
        if self.is_wide {
            change(&[5, 2, 0x11, 0x90], &[5, 2, 0x11, 0xb0]);
        }
        if self.is_odd {
            // MP3.
            change(&[4, 17, 0x40], &[4, 17, 0x6b]);
        }
        bytes
    }
}

/// A list in which each recording has a setup of its own.
fn with_setups(name: &str, list: &str) -> String {
    let list = list.replace("/init.mp4", "/setup0");
    let mut parts = list.split("#EXT-X-DISCONTINUITY\n");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for (at, part) in parts.enumerate() {
        let number = at + 1;
        text += "#EXT-X-DISCONTINUITY\n";
        text += &format!("#EXT-X-MAP:URI=\"{name}/setup{number}\"\n{part}");
    }
    text
}

/// The time for the engine, which has another origin.
fn age(now: Instant) -> Duration {
    tests::START + Duration::from_nanos(now.since(START).unsigned_abs())
}

fn instant(age: Duration) -> Instant {
    START + age.saturating_sub(tests::START)
}

impl Studio {
    fn new(service: &Service) -> Self {
        Self::with(service, &[])
    }

    /// The recordings are of these kinds, one after each break of the service.
    fn with(service: &Service, takes: &[Take]) -> Self {
        let place = |number: u64| ms(number as i64 * service.length);
        let (server, takes) = (service.clone(), takes.to_vec());
        let fails = Rc::new(Cell::new(false));
        let (is_bad, mut dice) = (fails.clone(), Dice(3));
        let site = move |fetch: &Fetch, now| match dice.roll(8) {
            0 if is_bad.get() => Reply::default(),
            1 if is_bad.get() => Reply::status(500),
            _ if takes.is_empty() => server.answer(fetch, now),
            _ => {
                let mut fetch = fetch.clone();
                let address = fetch.address.clone();
                if let Some((folder, take)) = address.split_once("/setup") {
                    fetch.address = format!("{folder}/init.mp4");
                    let take: usize = take.parse().unwrap();
                    return Reply::ok(takes[take].setup(server.answer(&fetch, now).body));
                }
                let reply = server.answer(&fetch, now);
                let list = address.strip_suffix(".m3u8");
                let name = list.and_then(|list| list.rsplit('/').next());
                let Some(name) = name else {
                    return reply;
                };
                let list = String::from_utf8(reply.body).unwrap();
                Reply::ok(with_setups(name, &list).into_bytes())
            }
        };
        let mut manner = Manner::default();
        manner.promise.known = Some(millis(70));
        let screen = Screen::new(50., 0.3, START);
        let mut studio = Self {
            theater: Theater::new(manner, Skill::default(), screen),
            network: Network::new(site),
            director: Director::new(tests::source(), Preferences::default()),
            busy: START,
            spins: 0,
            known: (0, 0),
            latency: Duration::ZERO,
            pauses: 0,
            news: Vec::new(),
            muted: 0,
            fails,
            breaks: service.breaks.iter().map(|number| place(*number)).collect(),
            waits: false,
            next: None,
            may: true,
            plays: false,
        };
        studio.theater.window(true);
        studio
    }

    /// Put another film in the place of this one. It can have been getting ready for some
    /// time.
    fn change(&mut self, service: &Service, start: Time, ready: u64) {
        let mut other = Self::new(service);
        other.waits = true;
        let source = Source {
            start: Some(start),
            ..tests::source()
        };
        other.director = Director::new(source, Preferences::default());
        other.run(ready);
        other.director.follow(self.director.heard(), self.moment());
        // The downloads of a film go with it, and so does what was told about it.
        (self.director, self.network) = (other.director, other.network);
        self.news = other.news;
        self.deliver();
    }

    /// Let another film use the halves for a while, as for an ad. It is ready for that. Then
    /// this one goes on, if the viewer still wants to play.
    fn lend(&mut self, service: &Service, milliseconds: u64, plays: bool) {
        let mut other = Self::new(service);
        other.waits = true;
        other.run(2000);
        self.send(Event::Pause);
        let heard = self.director.step_aside(self.moment());
        other.director.follow(heard, self.moment());
        std::mem::swap(&mut self.director, &mut other.director);
        std::mem::swap(&mut self.network, &mut other.network);
        self.play();
        self.run(milliseconds);
        if !plays {
            self.pause();
            self.run(300);
        }
        let heard = self.director.heard();
        std::mem::swap(&mut self.director, &mut other.director);
        std::mem::swap(&mut self.network, &mut other.network);
        let moment = self.moment();
        if plays {
            self.director.handle(Event::Play, moment);
        }
        let plays = plays.then_some(self.pauses);
        self.director.come_back(heard, plays, moment);
        // This one knows as well what the other one has heard of the sound.
        let latency = self.director.latency.unwrap_or_default();
        assert_eq!(latency, self.latency);
        self.deliver();
    }

    fn now(&self) -> Instant {
        self.theater.now
    }

    fn moment(&self) -> Moment {
        let report = self.theater.report();
        let moment = Moment {
            now: age(self.now()),
            position: report.position(self.now()),
            orders: report.orders,
        };
        match &self.next {
            Some(next) if next.director.is_behind() => self.director.within(&next.director, moment),
            _ => moment,
        }
    }

    // What the viewer does.

    fn send(&mut self, event: Event<'_>) {
        self.director.handle(event, self.moment());
        self.deliver();
    }

    fn play(&mut self) {
        self.plays = true;
        self.director.play(self.pauses, self.moment());
        self.deliver();
    }

    fn pause(&mut self) {
        self.pauses += 1;
        self.plays = false;
        self.theater.send(Lane::Picture, Note::Hold(self.pauses));
        self.send(Event::Pause);
    }

    /// The engine has something else to do.
    fn block(&mut self, time: Duration) {
        self.busy = self.now() + time;
        self.theater.judge.wait(self.busy);
        self.theater.judge.miss(self.busy);
    }

    fn go(&mut self, forward: bool) {
        self.director.step(forward, self.moment());
        self.deliver();
    }

    // What the engine does.

    fn deliver(&mut self) {
        let moment = self.moment();
        if let Some(next) = &mut self.next {
            self.director.lead(&mut next.director, self.may, moment);
        }
        while !self.waits
            && let Some((lane, message)) = self.director.message()
        {
            self.theater.send(lane, Note::Player(message));
        }
        if let Some(next) = self.next.as_mut().filter(|next| next.director.is_behind()) {
            while let Some((lane, message)) = next.director.message() {
                self.theater.send(lane, Note::Player(message));
            }
        }
        let mut answers = Vec::new();
        while let Some(errand) = self.director.errand() {
            match errand {
                Errand::Fetch(fetch) => self.network.fetch(fetch, age(self.now())),
                Errand::Cancel(id) => self.network.cancel(id),
                Errand::Inspect(formats) => answers.push(vec![true; formats.len()]),
                Errand::Tell(news) => self.news.push((self.now(), news)),
                Errand::Mute(_) => self.muted += 1,
            }
        }
        for answers in answers {
            self.send(Event::Inspected(answers));
        }
    }

    /// Hear one thing that has happened. False if there is nothing.
    fn hear(&mut self) -> bool {
        if self.hear_next() {
            return true;
        }
        let moment = self.moment();
        if let Some((lane, complaint)) = self.theater.complaints.pop() {
            self.doubt(&complaint);
            self.director.complain(lane, complaint, moment);
        } else if let Some(height) = self.theater.overload.pop() {
            self.director.spare(height, moment);
        } else if let Some(at) = self.theater.asks.iter().position(|asks| *asks) {
            self.theater.asks[at] = false;
            let next = self.next.as_mut().map(|next| &mut next.director);
            let next = next.filter(|next| next.has_joined(Lane::ALL[at]));
            next.unwrap_or(&mut self.director).supply(Lane::ALL[at]);
        } else if let Some((id, happening)) = self.network.advance(moment.now) {
            self.answer(id, happening);
        } else {
            let latency = self.theater.speaker.latency().unwrap_or(self.latency);
            if latency.abs_diff(self.latency) > millis(20) {
                self.director.latency(latency);
                self.latency = latency;
            }
            let report = self.theater.report();
            let known = (report.orders, report.landed);
            let is_new = std::mem::replace(&mut self.known, known) != known;
            let deadline = self.director.deadline();
            if !is_new && deadline.is_none_or(|at| at > moment.now) {
                return false;
            }
            self.director.look(moment);
        }
        self.deliver();
        true
    }

    fn answer(&mut self, id: u32, happening: Happening) {
        let moment = self.moment();
        match happening {
            Happening::Responded(answer) => {
                let (reply, fetch) = *answer;
                let range = fetch.range.filter(|_| reply.status == 206);
                let total = reply.total.map_or("*".to_owned(), |size| size.to_string());
                let range = range.map(|(first, _)| {
                    let last = first + reply.body.len().max(1) as u64 - 1;
                    format!("bytes {first}-{last}/{total}")
                });
                let length = Some(reply.body.len() as u64);
                let response = Response {
                    status: reply.status,
                    length: length.filter(|_| reply.grows.is_empty()),
                    range: range.as_deref(),
                    wait: reply.retry,
                    address: &fetch.address,
                    date: Some("Thu, 24 Dec 2026 04:00:00 GMT"),
                    version: None,
                    ..Response::default()
                };
                let event = Event::Responded { id, response };
                self.director.handle(event, moment);
            }
            Happening::Received(bytes) => {
                let bytes = &bytes;
                self.director.handle(Event::Received { id, bytes }, moment);
            }
            Happening::Finished => self.director.handle(Event::Finished(id), moment),
            Happening::Broke(cause) => self.director.handle(Event::Broke { id, cause }, moment),
        }
    }

    /// Go on to the next thing that happens, or to this moment.
    fn step(&mut self, end: Instant) {
        if self.now() >= self.busy {
            while self.hear() {
                self.spins += 1;
                assert!(self.spins < 1000, "the engine works for nothing");
            }
        }
        let other = self.next.as_ref();
        let next = [
            self.network.next(),
            self.director.deadline(),
            other.and_then(|next| next.network.next()),
            other.and_then(|next| next.director.deadline()),
            self.passes(),
        ];
        let next = next.into_iter().flatten().min().map(instant);
        let next = next.map_or(end, |next| next.max(self.busy).min(end));
        let before = self.now();
        self.theater.step(next.max(before));
        if self.now() > before {
            self.spins = 0;
        }
    }

    fn run(&mut self, milliseconds: u64) {
        let end = self.now() + millis(milliseconds);
        while self.now() < end {
            self.step(end);
        }
    }

    /// Go on until something is true. This tells how many milliseconds that took.
    fn until(&mut self, what: &str, limit: u64, is_done: impl Fn(&Self) -> bool) -> i64 {
        let from = self.now();
        let end = from + millis(limit);
        while !is_done(self) {
            assert!(self.now() < end, "never: {what}. {}", self.story());
            self.step(end);
        }
        self.now().since(from) / 1_000_000
    }

    // What there is to see.

    fn position(&self) -> Time {
        (self.theater.position() - self.director.offset()).max(Time::ZERO)
    }

    fn statuses(&self) -> Vec<Status> {
        let news = self.news.iter();
        let statuses = news.filter_map(|(_, news)| match news {
            News::Status(status) => Some(*status),
            _ => None,
        });
        statuses.collect()
    }

    fn status(&self) -> Status {
        self.statuses().last().copied().unwrap_or_default()
    }

    /// The pictures that were seen since a moment, one after the other, in milliseconds.
    fn seen(&self, from: Instant) -> Vec<Option<i64>> {
        let seen = self.theater.seen(from, self.now());
        let seen = seen.into_iter().map(|(_, sight)| sight);
        let mut seen: Vec<_> = seen
            .map(|sight| Some(sight?.present.units() / ms(1).units()))
            .collect();
        seen.dedup();
        seen
    }

    fn picture(&self) -> Option<i64> {
        self.seen(self.now() - millis(20)).last().copied().flatten()
    }

    /// Since a moment, every picture was seen with its sound, and none is missing.
    fn check(&self, from: Instant, has_sound: bool) {
        let story = self.story();
        let seen = self.seen(from);
        let is_next = |pair: &[Option<i64>]| {
            let pair = pair[0].zip(pair[1]);
            pair.is_some_and(|(one, other)| other - one == 40)
        };
        let gap = seen.windows(2).position(|pair| !is_next(pair));
        assert_eq!(gap, None, "{:?} {story}", gap.map(|at| &seen[at..]));
        for (at, sight) in self.theater.seen(from, self.now()) {
            let heard = self.theater.heard_at(at);
            let position = self.theater.position_at(at);
            let present = sight.unwrap().present;
            let off = present - heard.unwrap_or(position);
            let after = at.since(from) / 1_000_000;
            // After a start, the pictures come nearer without a jump. Nobody hears so little.
            let most = ms(if after < 700 { 45 } else { 20 });
            let is_near = off <= most && off >= -most - LASTING;
            assert!(
                is_near,
                "after {after} ms {present:?} is seen, {heard:?} is heard, {position:?} {story}"
            );
        }
        let count = self.now().since(from) / 10_000_000;
        for at in 0..count - 1 {
            let at = from + millis(at as u64 * 10);
            let is_heard = self.theater.is_heard(at, at + millis(10));
            let after = at.since(from) / 1_000_000;
            let position = self.theater.position_at(at);
            // A break of the sound moves with it.
            let is_near = |place: &Time| {
                let place = *place + self.director.shift;
                place.is_near(position, ms(40))
            };
            let is_right = is_heard == has_sound || self.breaks.iter().any(is_near);
            assert!(
                is_right,
                "after {after} ms at {position:?} it is {is_heard} that something is heard {story}"
            );
        }
    }

    /// What happened, for a test that failed.
    fn story(&self) -> String {
        let after = |at: Instant| at.since(START) as f64 / 1e9;
        let mut lines = vec![(self.now(), format!("now at {:?}", self.position()))];
        for (at, news) in &self.news {
            let mut text = format!("{news:?}");
            text.truncate(160);
            lines.push((*at, text));
        }
        for (at, fetch) in &self.network.requests {
            lines.push((instant(*at), format!("{} {:?}", fetch.address, fetch.range)));
        }
        lines.sort_by_key(|line| line.0);
        let lines = lines.iter();
        let lines = lines.map(|(at, text)| format!("\n{:9.3} {text}", after(*at)));
        lines.collect()
    }
}

#[test]
fn a_stream_plays_from_its_first_picture_to_its_last() {
    let mut studio = Studio::new(&Service::default());
    studio.play();
    let start = studio.until("a picture", 2000, |studio| studio.picture().is_some());
    assert!(start < 350, "{start}");
    studio.until("playback", 500, |studio| studio.position() > Time::ZERO);
    let from = studio.now() + millis(100);
    studio.run(29_000);
    studio.check(from, true);
    studio.until("the end", 3000, |studio| studio.status() == Status::Ended);
    // The first picture is there before enough of its segment is.
    let expected = [Status::Buffering, Status::Playing, Status::Ended];
    assert_eq!(studio.statuses(), expected, "{}", studio.story());
    assert!(studio.position().is_near(ms(30_000), ms(100)));
    // The last picture stays.
    studio.run(500);
    assert_eq!(studio.picture(), Some(29_960));
    assert_eq!(studio.theater.projector.counts().dropped, 0);
}

#[test]
fn a_seek_goes_to_its_picture() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    let mut studio = Studio::new(&service);
    studio.play();
    studio.run(3000);
    for to in [90_010, 20_000, 21_500, 110_990] {
        studio.send(Event::Seek(ms(to)));
        // Something that was not here before has to be loaded.
        let expected = Some(to / 40 * 40);
        let took = studio.until("the picture", 1500, |studio| studio.picture() == expected);
        assert!(took < 700, "{took} {to}");
        studio.until("playback", 1500, |studio| studio.position() > ms(to));
        let from = studio.now() + millis(150);
        studio.run(2500);
        studio.check(from, true);
    }
    // The same during a pause.
    studio.pause();
    studio.run(200);
    for to in [3_000, 50_050, 50_100] {
        studio.send(Event::Seek(ms(to)));
        studio.run(1000);
        assert_eq!(studio.picture(), Some(to / 40 * 40), "{}", studio.story());
        assert_eq!(studio.position(), ms(to));
        assert!(studio.director.is_there(studio.theater.report().landed));
    }
}

#[test]
fn whoever_steps_while_it_plays_and_then_pauses_sees_the_picture_of_the_position() {
    // The display has the next pictures already, and nobody can take them back.
    for speed in [1., 1.5, 4.] {
        for wait in [0, 5, 30, 100, 131] {
            let mut studio = Studio::new(&Service::default());
            studio.send(Event::Rate(speed));
            studio.play();
            studio.run(3000);
            studio.go(true);
            studio.run(wait);
            studio.pause();
            studio.run(1000);
            let shown = studio.position().units() / LASTING.units() * 40;
            assert_eq!(studio.picture(), Some(shown), "{speed} {wait}");
        }
    }
}

#[test]
fn a_viewer_goes_from_picture_to_picture_however_fast() {
    // The first one counts from where the pause is, which nobody knows yet.
    let [still, mut studio] = [false, true].map(|goes| {
        let mut studio = Studio::new(&Service::default());
        studio.play();
        studio.run(3000);
        studio.pause();
        if goes {
            studio.go(true);
        }
        studio.run(300);
        studio
    });
    let first = studio.picture().unwrap();
    assert_eq!(still.picture(), Some(first - 40));
    assert!(studio.position().is_near(ms(first), ms(1)));
    for wait in [200, 40, 5, 0] {
        for forward in [true, false] {
            let before = studio.picture().unwrap();
            for _ in 0..6 {
                studio.go(forward);
                studio.run(wait);
            }
            studio.run(800);
            let expected = if forward { before + 240 } else { before - 240 };
            assert_eq!(studio.picture(), Some(expected), "{wait} {forward}");
            // It can be anywhere within the picture.
            let within = studio.position() - ms(expected);
            assert!(within >= ms(-1) && within < LASTING, "{within:?}");
        }
    }
    // Playback goes on from there.
    studio.play();
    studio.run(200);
    let from = studio.now();
    studio.run(2000);
    studio.check(from, true);
}

#[test]
fn another_film_takes_the_place_of_the_first() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    for (runs, ready, plays) in [
        (3000, 0, true),
        (3000, 0, false),
        (40, 0, true),
        (0, 0, false),
        (3000, 2000, true),
        (3000, 2000, false),
        (40, 300, true),
        (0, 1000, true),
    ] {
        let mut studio = Studio::new(&service);
        studio.play();
        studio.run(runs);
        let before = studio.picture();
        studio.change(&service, ms(50_010), ready);
        assert!(!studio.director.is_there(studio.theater.report().landed));
        let from = studio.now();
        if plays {
            studio.play();
        } else {
            studio.send(Event::Tick);
        }
        let took = studio.until("the picture", 1500, |studio| {
            studio.picture() == Some(50_000)
        });
        // Nothing has to be loaded for a film that is ready. It only has to be decoded, by
        // the decoder that is there.
        let most = if ready < 1000 || runs == 0 { 700 } else { 100 };
        assert!(took < most, "{took} {ready}");
        // The display keeps what it has, and nothing else is seen in between.
        let mut seen = studio.seen(from + millis(20));
        assert_eq!(seen.pop(), Some(Some(50_000)));
        let is_old = |sight: &Option<i64>| match sight.zip(before) {
            Some((sight, before)) => (before..before + 160).contains(&sight),
            None => before.is_none(),
        };
        assert!(seen.iter().all(is_old), "{seen:?} {before:?}");
        studio.run(20);
        assert!(studio.director.is_there(studio.theater.report().landed));
        if plays {
            studio.until("playback", 500, |studio| studio.position() > ms(50_010));
            let from = studio.now() + millis(150);
            studio.run(2500);
            studio.check(from, true);
        } else {
            studio.run(500);
            assert_eq!(studio.position(), ms(50_010));
            assert_eq!(studio.status(), Status::Paused);
        }
    }
}

#[test]
fn a_slow_network_makes_it_wait_and_no_more() {
    let mut studio = Studio::new(&Service::default());
    // It plays 60,000 bytes in a second.
    studio.network.speed = 80_000.;
    studio.play();
    studio.run(5000);
    studio.network.speed = 30_000.;
    studio.until("a pause for media", 40_000, |studio| {
        studio.status() == Status::Buffering
    });
    studio.run(200);
    let stands = studio.position();
    studio.run(500);
    assert_eq!(studio.position(), stands);
    studio.network.speed = 2_000_000.;
    studio.until("playback", 3000, |studio| studio.position() > stands);
    let from = studio.now() + millis(150);
    studio.run(3000);
    studio.check(from, true);
}

#[test]
fn another_quality_and_another_language_come_without_a_break() {
    let service = Service {
        qualities: vec![2_000, 6_000],
        sound: Sound::Apart,
        languages: vec!["en", "de"],
        count: 60,
        ..Service::default()
    };
    let mut studio = Studio::new(&service);
    studio.play();
    studio.run(2000);
    for (lane, choice) in [
        (Lane::Picture, Some(1)),
        (Lane::Picture, Some(0)),
        (Lane::Sound, Some(1)),
        (Lane::Picture, None),
        (Lane::Sound, Some(0)),
    ] {
        let from = studio.now();
        studio.send(Event::Select { lane, choice });
        studio.run(5000);
        // It has to be loaded, but nothing is seen twice and nothing is left out.
        let seen = studio.seen(from);
        let is_next = |pair: &[Option<i64>]| pair[1].unwrap() - pair[0].unwrap() == 40;
        assert!(seen.windows(2).all(is_next), "{seen:?}");
        assert!(seen.len() >= 115, "{} {}", seen.len(), studio.story());
        studio.check(from + millis(700), true);
    }
}

#[test]
fn a_live_stream_is_followed() {
    for part in [None, Some(500)] {
        let live = Live {
            window: 6,
            since: tests::START - Duration::from_secs(60),
            part,
        };
        let service = Service {
            live: Some(live),
            count: 1000,
            ..Service::default()
        };
        let mut studio = Studio::new(&service);
        studio.play();
        studio.run(3000);
        let from = studio.now();
        studio.run(60_000);
        studio.check(from, true);
        assert_eq!(studio.status(), Status::Playing);
        // What is there by now, and how far from it a viewer belongs. The show went on
        // since the list was read.
        let mut news = studio.news.iter().rev();
        let edge = news.find_map(|(at, news)| match news {
            News::Timeline { end, distance, .. } => Some((*at, *end, *distance)),
            _ => None,
        });
        let (at, end, distance) = edge.unwrap();
        let since = ms(studio.now().since(at) / 1_000_000);
        let behind = end + since - studio.position();
        assert!(
            behind.is_near(distance, ms(1500)),
            "{behind:?} {distance:?}"
        );
    }
}

#[test]
fn a_film_goes_on_without_a_sound_that_nobody_can_decode() {
    let mut studio = Studio::new(&Service::default());
    studio.theater.missing = vec!["aac"];
    studio.play();
    studio.run(3000);
    assert_eq!((studio.muted, studio.status()), (1, Status::Playing));
    studio.send(Event::Seek(ms(12_000)));
    studio.until("playback", 1000, |studio| studio.position() > ms(12_000));
    let from = studio.now() + millis(100);
    studio.run(2000);
    studio.check(from, false);
    // Nobody tries that again.
    assert_eq!(studio.muted, 1);
}

const ODD: Take = Take {
    has_other_pictures: false,
    is_wide: false,
    is_odd: true,
};
const USUAL: Take = Take {
    is_odd: false,
    ..ODD
};

#[test]
fn sound_that_nobody_can_decode_is_left_out_and_nothing_else() {
    let service = Service {
        length: 1000,
        count: 20,
        breaks: vec![1],
        ..Service::default()
    };
    // At the start of the first recording, shortly before the second, and within it.
    for start in [0, 200, 1500] {
        let mut studio = Studio::with(&service, &[ODD, USUAL]);
        studio.theater.missing = vec!["mp3"];
        studio.send(Event::Seek(ms(start)));
        studio.play();
        studio.until("the second one", 4000, |studio| {
            studio.position() > ms(1700)
        });
        let from = studio.now();
        studio.run(3000);
        studio.check(from, true);
        assert_eq!(studio.muted, usize::from(start < 1000));
        // The same after a seek.
        studio.send(Event::Seek(ms(8000)));
        studio.until("playback", 1500, |studio| studio.position() > ms(8000));
        let from = studio.now() + millis(150);
        studio.run(2000);
        studio.check(from, true);
        assert_eq!(studio.status(), Status::Playing);
    }
}

#[test]
fn a_film_is_heard_after_each_advertisement_without_sound() {
    let service = Service {
        breaks: vec![2, 5, 7, 10],
        ..Service::default()
    };
    let mut studio = Studio::with(&service, &[USUAL, ODD, USUAL, ODD, USUAL]);
    studio.theater.missing = vec!["mp3"];
    studio.play();
    for (from, to, has_sound) in [
        (500, 3700, true),
        (4300, 9700, false),
        (10_300, 13_700, true),
        (14_300, 19_700, false),
        (20_300, 25_000, true),
    ] {
        studio.until("the next part", 8000, |studio| studio.position() > ms(from));
        let start = studio.now();
        studio.run((to - from) as u64);
        studio.check(start, has_sound);
    }
    assert_eq!((studio.muted, studio.status()), (1, Status::Playing));
}

#[test]
fn a_pause_for_media_loses_no_sound() {
    let service = Service {
        count: 60,
        ..Service::default()
    };
    for (latency, rate, pauses, is_next) in [
        (60, 1., 1, false),
        (200, 1., 4, false),
        (400, 1., 2, true),
        (200, 2., 2, false),
    ] {
        let mut studio = Studio::new(&service);
        let mut manner = Manner {
            latency: millis(latency),
            ..Manner::default()
        };
        manner.promise.known = Some(millis(latency));
        studio.theater.manner = Some(manner);
        if is_next {
            // Nobody says again how late the sound is, only because another film begins.
            studio.play();
            studio.run(2000);
            studio.change(&service, Time::ZERO, 0);
        }
        let before = studio.theater.room.heard.len();
        studio.send(Event::Rate(rate));
        studio.play();
        for _ in 0..pauses {
            // It plays 60,000 bytes in a second, or twice as many.
            studio.network.speed = 240_000.;
            studio.until("playback", 10_000, |studio| {
                studio.status() == Status::Playing
            });
            studio.network.speed = 6_000.;
            studio.until("the pause", 60_000, |studio| {
                studio.status() == Status::Buffering
            });
            // The device still has something to play, so it is not silent before it stops.
            let mut heard = studio.theater.room.heard.iter();
            let last = heard.rfind(|heard| heard.frame > 0).unwrap();
            let ahead = last.at.since(studio.now()) / 1_000_000;
            assert!(ahead >= latency as i64 - 25, "{latency} {rate}: {ahead}");
        }
        studio.network.speed = 240_000.;
        studio.run(3000);
        let heard = studio.theater.room.heard[before..].iter();
        let heard: Vec<_> = heard.filter(|heard| heard.frame > 0).collect();
        for pair in heard.windows(2) {
            let step = i64::from(pair[1].frame) - i64::from(pair[0].frame);
            assert!(
                (1..=16).contains(&step),
                "{latency} {rate}: {step} {pair:?}"
            );
        }
    }
}

#[test]
fn sound_that_comes_late_at_the_edge_of_a_live_stream_is_heard() {
    // The player cannot wait for more than there is, so the next part comes when the device
    // already had to get silence.
    let live = Live {
        window: 6,
        since: tests::START - Duration::from_secs(60),
        part: Some(500),
    };
    let service = Service {
        live: Some(live),
        count: 10_000,
        ..Service::default()
    };
    let mut studio = Studio::new(&service);
    let mut manner = Manner {
        latency: millis(200),
        ..Manner::default()
    };
    manner.promise.known = Some(millis(200));
    studio.theater.manner = Some(manner);
    studio.send(Event::Rate(2.));
    studio.play();
    for _ in 0..3 {
        studio.run(8000);
        studio.network.speed = 1.;
        studio.until("a pause for media", 20_000, |studio| {
            studio.status() == Status::Buffering
        });
        studio.run(500);
        studio.network.speed = 4e6;
    }
    studio.run(4000);
    let heard = studio.theater.room.heard.iter();
    let heard: Vec<_> = heard.filter(|heard| heard.frame > 0).collect();
    for pair in heard.windows(2) {
        let step = i64::from(pair[1].frame) - i64::from(pair[0].frame);
        // If it was away from the edge for too long, the player goes there.
        let is_jump = step.abs() > 20_000;
        assert!(is_jump || (1..=16).contains(&step), "{step} {pair:?}");
    }
}

/// MP3 with 128 kbit/s, and nothing to see. A frame of it lasts 24 ms.
fn song(frames: u32) -> Studio {
    let frame = |number: u32| [&b"\xff\xfb\x94\xc0"[..], &number.to_be_bytes(), &[7; 376]].concat();
    file("song.mp3", (0..frames).flat_map(frame).collect())
}

/// One file on a server.
fn file(name: &str, bytes: Vec<u8>) -> Studio {
    let mut studio = Studio::new(&Service::default());
    studio.network = Network::new(move |fetch, _| tests::films::part(&bytes, fetch));
    let source = Source {
        address: format!("https://a.test/{name}"),
        ..tests::source()
    };
    studio.director = Director::new(source, Preferences::default());
    studio
}

#[test]
fn a_song_plays_because_nobody_else_would_play_it() {
    let mut studio = song(417);
    studio.play();
    studio.until("the end", 11_000, |studio| studio.status() == Status::Ended);
    assert!(studio.position().is_near(ms(10_008), ms(20)));
}

#[test]
fn a_song_that_nobody_can_decode_is_an_error_and_not_silence() {
    let mut studio = song(2000);
    studio.theater.missing = vec!["mp3"];
    studio.play();
    studio.until("the end", 60_000, |studio| {
        studio.status() == Status::Failed
    });
    assert_eq!(studio.muted, 0);
}

#[test]
fn pictures_that_nobody_can_decode_are_the_end() {
    let mut studio = Studio::new(&Service::default());
    studio.theater.missing = vec!["h264"];
    studio.play();
    studio.until("the end", 60_000, |studio| {
        studio.status() == Status::Failed
    });
    // Its half can have asked for more before it found that out, but it knows the end.
    studio.director.supply(Lane::Picture);
    assert!(studio.director.message().is_none());
    studio.run(1000);
    assert!(
        !studio
            .theater
            .is_heard(studio.now() - millis(500), studio.now())
    );
}

#[test]
fn a_decoder_that_goes_away_gets_its_pictures_again() {
    let mut studio = Studio::new(&Service::default());
    studio.play();
    studio.run(3000);
    // Another app is in front for a while, and the sound goes on.
    studio.theater.window(false);
    studio.run(5000);
    assert!(studio.theater.projector.decoder().is_none());
    assert_eq!(studio.status(), Status::Playing);
    studio.theater.window(true);
    let took = studio.until("a picture", 1500, |studio| studio.picture().is_some());
    assert!(took < 500, "{took}");
    studio.run(500);
    let from = studio.now();
    studio.run(3000);
    studio.check(from, true);
}

#[test]
fn a_display_that_is_too_much_gets_smaller_pictures() {
    let service = Service {
        qualities: vec![1_000, 2_000, 3_000],
        count: 300,
        ..Service::default()
    };
    let mut studio = Studio::new(&service);
    studio.play();
    studio.run(8000);
    let height = |studio: &Studio| {
        let mut news = studio.news.iter().rev();
        let choice = news.find_map(|(_, news)| match news {
            News::Chosen {
                lane: Lane::Picture,
                choice,
            } => Some(*choice),
            _ => None,
        });
        choice.unwrap()
    };
    assert_eq!(height(&studio), 2);
    // The device gets too hot.
    studio.theater.skill.times = (millis(70), millis(80));
    studio.theater.window(false);
    studio.run(2500);
    studio.theater.window(true);
    studio.until("a smaller picture", 30_000, |studio| height(studio) < 2);
}

#[test]
fn the_sound_comes_as_late_as_the_viewer_wants_it() {
    let mut studio = Studio::new(&Service::default());
    studio.play();
    studio.run(2000);
    for (delay, speed) in [
        (200, 1.),
        (-500, 1.),
        (-500, 2.),
        (150, 2.),
        (150, 1.),
        (0, 1.),
    ] {
        let moment = studio.moment();
        studio.director.handle(Event::Rate(speed), moment);
        studio.director.delay(ms(delay), moment);
        // The speakers are late by a time that has nothing to do with the speed.
        let shift = scaled(ms(delay), speed);
        let late = |(lane, message): &(Lane, Message)| match message {
            Message::Packet(packet) if *lane == Lane::Sound => Some(packet.present - packet.decode),
            _ => None,
        };
        let messages = &studio.director.messages;
        let is_flush = |sent: &(_, _)| matches!(sent, (Lane::Sound, Message::Flush));
        let last = messages.iter().rposition(is_flush).unwrap();
        let late: Vec<_> = messages.range(last..).filter_map(late).collect();
        assert!(!late.is_empty(), "{delay} {speed}: nothing");
        assert!(
            late.iter().all(|late| *late == shift),
            "{delay} {speed}: {late:?}"
        );
        studio.deliver();
        // Everything goes on after a short silence.
        studio.run(900);
        let from = studio.now();
        studio.run(1500);
        assert!(
            studio.theater.is_heard(from, from + millis(20)),
            "{delay} {speed}"
        );
        if speed == 1. {
            studio.check(from, true);
        }
    }
    assert_eq!(studio.theater.projector.counts().dropped, 0);
    let mut statuses = studio.statuses();
    // It can begin before all of the reserve is here.
    statuses.retain(|status| *status != Status::Buffering);
    assert_eq!(statuses, [Status::Playing], "{}", studio.story());
}

/// A place in the show. One of three is in the second before a recording begins.
fn place(studio: &Studio, dice: &mut Dice) -> Time {
    let breaks = &studio.breaks;
    if breaks.is_empty() || dice.roll(3) > 0 {
        return ms(dice.roll(300_000) as i64);
    }
    let start = breaks[dice.roll(breaks.len() as u64) as usize];
    start - ms(dice.roll(1000) as i64)
}

/// Something random happens.
fn disturb(studio: &mut Studio, dice: &mut Dice) -> String {
    // If there is only one decoder for each format, a film ends when it breaks.
    let kinds = if studio.theater.choices > 1 { 34 } else { 32 };
    match dice.roll(kinds) {
        0..=4 => {
            if dice.roll(3) == 0 {
                let to = place(studio, dice);
                studio.send(Event::Seek(to));
            }
            studio.play();
            format!("play at {:?}", studio.position())
        }
        5 | 6 => {
            if dice.roll(3) == 0 {
                let to = place(studio, dice) - ms(1000);
                studio.send(Event::Seek(to.max(Time::ZERO)));
                studio.play();
                studio.run(1000 + dice.roll(1000));
            }
            studio.pause();
            format!("pause at {:?}", studio.position())
        }
        7..=10 => {
            let to = place(studio, dice);
            studio.send(Event::Seek(to));
            format!("seek {to:?}")
        }
        11 | 12 => {
            let rate = [0.25, 0.5, 1., 1., 1.05, 1.5, 2., 4.][dice.roll(8) as usize];
            studio.send(Event::Rate(rate));
            format!("rate {rate}")
        }
        13 => {
            let lane = Lane::ALL[dice.roll(2) as usize];
            let choice = [None, Some(0), Some(1)][dice.roll(3) as usize];
            studio.send(Event::Select { lane, choice });
            format!("select {lane:?} {choice:?}")
        }
        14 => {
            let forward = dice.roll(2) == 0;
            for _ in 0..dice.roll(6) {
                studio.go(forward);
                studio.run(dice.roll(60));
            }
            format!("step {forward}")
        }
        15 | 16 => {
            let is_there = !studio.theater.screen().is_open();
            studio.theater.window(is_there);
            format!("window {is_there}")
        }
        17 => {
            for lane in Lane::ALL {
                studio.theater.send(lane, Note::Rest);
            }
            "rest".into()
        }
        18 => {
            let manner = Manner::any(dice);
            let route = format!("route {:?} {:?}", manner.latency, manner.promise.known);
            studio.theater.move_to(manner);
            route
        }
        19 => {
            studio.theater.kill();
            "dead".into()
        }
        20 => {
            let time = millis(20 + dice.roll(3000));
            studio.theater.block(Lane::Picture, time);
            format!("pictures stuck {time:?}")
        }
        21 => {
            let time = millis(20 + dice.roll(9000));
            studio.theater.block(Lane::Sound, time);
            format!("sound stuck {time:?}")
        }
        22 | 23 => {
            let time = millis(20 + dice.roll(1000));
            studio.block(time);
            format!("engine stuck {time:?}")
        }
        24 => {
            let time = 1000 + dice.roll(60_000);
            studio.theater.freeze(millis(time));
            studio.block(millis(time));
            studio.run(time);
            format!("frozen {time}")
        }
        25 => {
            studio.network.speed = [10_000., 100_000., 400_000., 4e6][dice.roll(4) as usize];
            studio.network.delay = millis(5 + dice.roll(500));
            format!("network {}", studio.network.speed)
        }
        26 => {
            studio.network.cut();
            "cut".into()
        }
        27 => {
            studio.fails.set(!studio.fails.get());
            format!("server fails {}", studio.fails.get())
        }
        28 => {
            let lane = dice.roll(2) as usize;
            let time = millis(dice.roll(5000));
            studio.theater.taken[lane] = studio.now() + time;
            format!("decoders busy {lane} {time:?}")
        }
        29 | 30 => {
            studio.theater.skill = Skill::any(dice);
            studio.theater.voice.is_silent = studio.theater.skill.is_silent;
            format!("{:?}", studio.theater.skill)
        }
        31 => {
            let delay = ms(dice.roll(1001) as i64 - 500);
            studio.director.delay(delay, studio.moment());
            // What comes earlier now is over, perhaps.
            studio.theater.judge.miss(studio.now());
            studio.deliver();
            format!("sound later by {delay:?}")
        }
        32 => {
            studio.theater.skill = Skill::bad(dice);
            format!("{:?}", studio.theater.skill)
        }
        _ => {
            let lane = dice.roll(2) as usize;
            studio.theater.broken[lane] = 1;
            format!("a broken decoder {lane}")
        }
    }
}

/// Thirty things happen, one after the other. Then the film plays as if nothing had been.
fn live_through(seed: u64) {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d ^ seed);
    let mut breaks = Vec::new();
    for _ in 0..dice.roll(3) * 10 {
        // The first recording is long enough for the end of the story.
        breaks.push(breaks.last().unwrap_or(&4) + 1 + dice.roll(20));
    }
    let service = Service {
        transport: dice.roll(3) == 0,
        sound: [Sound::Apart, Sound::Inside, Sound::None][dice.roll(3) as usize],
        languages: vec!["en", "de"],
        qualities: vec![2_000, 8_000],
        breaks,
        count: 200,
        ..Service::default()
    };
    let mut takes = vec![Take::default()];
    takes.extend(service.breaks.iter().map(|_| Take::any(&mut dice)));
    if service.transport {
        takes.clear();
    }
    println!("{service:?} {takes:?}");
    let mut studio = Studio::with(&service, &takes);
    studio.theater.manner = Some(Manner::any(&mut dice));
    studio.theater.skill = Skill::any(&mut dice);
    studio.theater.dice = Dice(seed);
    studio.theater.delay = [millis(5), millis(400)];
    studio.theater.missing = vec!["mp3"];
    studio.theater.choices = 1 + dice.roll(2) as u32;
    let mut has_failed = false;
    for _ in 0..30 {
        let since = studio.now().since(START) / 1_000_000;
        let what = disturb(&mut studio, &mut dice);
        println!("{since}: {what}");
        // Now and then nothing else happens for a while.
        let most = [500, 500, 500, 500, 500, 500, 4000, 9000][dice.roll(8) as usize];
        studio.run(1 + dice.roll(most));
        has_failed |= studio.fails.get();
    }
    println!("Now nothing is wrong any more, and whoever was stuck is back after a while.");
    studio.fails.set(false);
    studio.network.speed = 4e6;
    studio.network.delay = millis(40);
    studio.theater.broken = [0; 2];
    studio.theater.skill = Skill::default();
    studio.theater.move_to(Manner::default());
    if let Some(eye) = studio.theater.projector.decoder() {
        eye.skill = Skill::default();
    }
    if !studio.theater.screen().is_open() {
        studio.theater.window(true);
    }
    studio.send(Event::Rate(1.));
    if studio.status() == Status::Failed {
        return;
    }
    studio.play();
    studio.run(14_000);
    if studio.statuses() == [Status::Failed] {
        // It gives up if it cannot even begin.
        return;
    }
    let is_over = studio.position() >= ms(400_000);
    let expected = [Status::Playing, Status::Ended][usize::from(is_over)];
    assert_eq!(studio.status(), expected, "{}", studio.story());
    studio.pause();
    if has_failed {
        // Playback leaves out for a minute what the server did not have.
        studio.run(60_000);
    }
    // Everybody can play what comes there, and it did not break two decoders in a row.
    let is_usual = |at: Time| takes.is_empty() || studio.breaks.iter().all(|start| *start > at);
    let odd = studio.theater.judge.odd.concat();
    let is_whole = |from: &Time| {
        let is_odd = |at: &Time| at.is_near(*from + ms(4000), ms(6000));
        is_usual(*from + ms(10_000)) && !odd.iter().any(is_odd)
    };
    let Some(to) = [ms(60_000), ms(1000)].into_iter().find(is_whole) else {
        return;
    };
    studio.send(Event::Seek(to));
    studio.play();
    studio.run(6000);
    assert!(studio.position() > to + ms(4000));
    let passed = studio.position() - studio.theater.position_at(studio.now() - millis(2000));
    assert!(passed.is_near(ms(2000), ms(10)), "{passed:?}");
    // If all decoders for the usual sound broke, it is left out until the next film.
    let is_usual = |format: &Arc<Format>| format.track.codec == "aac" && format.track.channels == 2;
    let is_refused = studio.director.sides[1].refused.iter().any(is_usual);
    let has_sound = service.sound != Sound::None && !is_refused;
    studio.check(studio.now() - millis(2000), has_sound);
}

#[test]
fn after_any_trouble_the_whole_player_is_right_again() {
    seeds(1..=60).for_each(live_through);
}

#[test]
fn sound_that_was_not_here_in_time_joins_in() {
    // The judge once missed all of it from the place of the seek on.
    live_through(235);
}

#[test]
fn a_film_goes_on_where_it_was_after_another_one_has_used_the_halves() {
    let service = Service::default();
    for (runs, lent, plays) in [
        (3000, 2500, true),
        (3000, 2500, false),
        (3000, 0, true),
        (3000, 60, true),
        (3000, 60, false),
        (700, 1000, true),
    ] {
        let mut studio = Studio::new(&service);
        studio.play();
        studio.until("playback", 3000, |studio| studio.position() > Time::ZERO);
        studio.run(runs);
        studio.lend(&service, lent, plays);
        let place = studio.director.goal();
        let shown = place.units() / LASTING.units() * 40;
        let from = studio.now();
        let took = studio.until("the picture", 1000, |studio| {
            studio.director.is_there(studio.theater.report().landed)
                && studio.picture() == Some(shown)
        });
        assert!(took < 400, "{took} {runs} {lent}");
        // Nothing was loaded again for that.
        let requests = studio.network.requests.iter();
        let mut parts: Vec<_> = requests.map(|(_, it)| (&it.address, it.range)).collect();
        let count = parts.len();
        parts.sort();
        parts.dedup();
        assert_eq!(parts.len(), count, "{parts:?}");
        if plays {
            studio.until("playback", 1000, |studio| {
                studio.position() > place + ms(20)
            });
            let from = studio.now() + millis(150);
            studio.run(2500);
            studio.check(from, true);
        } else {
            studio.run(1000);
            assert_eq!(studio.picture(), Some(shown));
            assert!(!studio.theater.is_heard(from + millis(100), studio.now()));
            studio.play();
            studio.until("playback", 1000, |studio| {
                studio.position() > place + ms(20)
            });
            let from = studio.now() + millis(150);
            studio.run(1500);
            studio.check(from, true);
        }
    }
}
