//! A streaming service that breaks every promise. The engine may give up on it,
//! but it may never break one of its own.

use crate::{
    change::{Random, damage},
    readers::{DASH, HLS, SMOOTH, SUBTITLES, damaged, section},
};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use xvp_core::{
    adaptive::{Throughput, smooth},
    engine::{
        Command, Engine, Event, Failure, Held, Preferences, Purpose, RequestId, Status, Took, Track,
    },
    history::History,
    memory::Memory,
    time::{Time, Timescale},
};

/// No answer comes faster than this, so nobody can blame the network for a flood.
const LATENCY: u64 = 5;
/// How many downloads a polite player has open at once.
const OPEN: usize = 12;
/// How many commands may answer one event.
const REPLY: usize = 1_000;

/// What the host has of a download.
#[derive(Clone, Copy, PartialEq)]
enum Copy {
    Coming,
    Started,
    Whole,
}

struct Host<'a> {
    random: &'a mut Random,
    engine: Engine,
    now: Duration,
    /// What the service answers when asked for a manifest, before the damage.
    samples: &'static [&'static [u8]],
    sample: &'static [u8],
    /// The list of every quality.
    list: &'static [u8],
    /// How often it sends damage.
    care: usize,
    /// How often it fails.
    luck: usize,
    used: HashSet<RequestId>,
    copies: HashMap<RequestId, Copy>,
    coming: Vec<(Duration, RequestId, Purpose)>,
    asked: Vec<Duration>,
    held: HashMap<Track, (Time, Time)>,
    position: Time,
    running: bool,
    failed: bool,
    over: bool,
}

/// Watch something of this service for a while.
pub fn session(random: &mut Random) {
    let samples = *random.pick(&[HLS, DASH, SMOOTH]);
    let mut host = Host {
        sample: random.pick(samples),
        list: [HLS[0], HLS[2]][random.below(2)],
        care: 2 + random.below(200),
        luck: 2 + random.below(200),
        samples,
        random,
        engine: Engine::default(),
        now: Duration::ZERO,
        used: HashSet::new(),
        copies: HashMap::new(),
        coming: Vec::new(),
        asked: Vec::new(),
        held: HashMap::new(),
        position: Time::ZERO,
        running: false,
        failed: false,
        over: false,
    };
    if host.random.once_in(3) {
        let mut before = Throughput::default();
        before.observe(host.random.below(4_000_000) as u32, 1_000.);
        host.engine.expect(before.hand_on());
    }
    let preferences = host.preferences();
    host.send(Event::Prefer(preferences));
    // The live sample began in 1970, and nobody lists all that came since.
    let late = host.random.once_in(10);
    let date = if late { 1_771_035_200 } else { 90 };
    host.send(Event::Open {
        address: "https://media.test/show/list",
        date: Timescale::SECONDS.time(date),
    });
    host.send(Event::Play);
    for _ in 0..700 {
        host.step();
    }
    let seconds = host.now.as_secs() as usize + 1;
    assert!(
        host.asked.len() <= 60 * seconds,
        "{} requests in {seconds} s",
        host.asked.len()
    );
}

impl Host<'_> {
    fn preferences(&mut self) -> Preferences {
        let random = &mut *self.random;
        Preferences {
            max_bitrate: random.once_in(4).then_some(500_000),
            language: ["", "en", "de"][random.below(3)].to_owned(),
            description: [None, Some(true), Some(false)][random.below(3)],
            high_dynamic_range: random.once_in(2),
            surface: random.once_in(3).then_some((320, 180)),
            overload: random.once_in(6).then_some(360),
            licences: random.once_in(2),
            embedded_fonts: random.once_in(2),
            alternatives: random.once_in(4),
            history: History::new(random.once_in(3).then_some(60)).unwrap(),
            distance: random.once_in(4).then_some(Time::from_millis(3_000)),
            memory: random
                .once_in(4)
                .then(|| Memory::new(random.below(4_000_000) as u64)),
        }
    }

    /// Give the engine an event and do all that it asks for.
    fn send(&mut self, event: Event) {
        self.engine.handle(event, self.now);
        let mut formats = None;
        for count in 0.. {
            assert!(count < REPLY, "the engine never stops talking");
            let Some(command) = self.engine.poll() else {
                break;
            };
            if let Command::Inspect(list) = &command {
                formats = Some(list.len());
            }
            self.obey(command);
        }
        if let Some(count) = formats {
            let known: Vec<_> = (0..count).map(|_| !self.random.once_in(8)).collect();
            self.send(Event::Inspected(&known));
        }
    }

    fn obey(&mut self, command: Command) {
        let quiet = matches!(
            command,
            Command::Cancel(_) | Command::Status(_) | Command::Hold
        );
        assert!(!self.failed || quiet, "after the end: {command:?}");
        match command {
            Command::Fetch {
                id, from, purpose, ..
            } => {
                let path = &from.path;
                // Servers may write the scheme in capitals.
                let scheme = path.split(':').next().unwrap().to_ascii_lowercase();
                assert!(
                    ["https", "http", "data"].contains(&scheme.as_str())
                        || smooth::embedded(path).is_some(),
                    "a page can only load from the web, not {path:?}"
                );
                assert!(self.used.insert(id), "{id:?} names two downloads");
                self.copies.insert(id, Copy::Coming);
                let wait = LATENCY + self.random.below(900) as u64;
                let at = self.now + Duration::from_millis(wait);
                self.coming.push((at, id, purpose));
                self.asked.push(self.now);
                assert!(self.coming.len() <= OPEN, "too many downloads at once");
            }
            Command::Cancel(id) => {
                self.copies.remove(&id);
                self.coming.retain(|(_, other, _)| *other != id);
            }
            Command::Append {
                track,
                setup,
                media,
                span,
                ..
            } => {
                let copy = |id| self.copies.get(&id).copied();
                assert!(matches!(copy(media), Some(Copy::Started | Copy::Whole)));
                assert!(setup.is_none_or(|setup| copy(setup) == Some(Copy::Whole)));
                assert!(span.0 <= span.1, "{span:?}");
                let held = self.held.entry(track).or_insert(span);
                *held = (held.0.min(span.0), held.1.max(span.1));
            }
            Command::Timeline {
                start,
                end,
                distance,
                ..
            } => {
                assert!(Time::ZERO <= start && start <= end, "{start:?} {end:?}");
                assert!(distance >= Time::ZERO);
            }
            Command::Cues {
                from, until, cues, ..
            } => {
                assert!(from <= until);
                for cue in cues.into_iter().flatten() {
                    assert!(cue.start.is_finite() && cue.start < cue.end);
                }
            }
            Command::Flush { to, .. } => {
                assert!(to >= Time::ZERO && !self.running);
                self.held.clear();
                self.position = to;
            }
            Command::Replace { track, from } => {
                assert!(!self.running);
                self.held.remove(&track);
                self.position = from;
            }
            Command::Skip(to) => self.position = to,
            Command::Run => self.running = true,
            Command::Hold => self.running = false,
            Command::Status(status) => self.over = status == Status::Ended,
            Command::Fail(_) => self.failed = true,
            _ => (),
        }
    }

    /// Let time pass until the next thing happens, and make it happen.
    fn step(&mut self) {
        let timer = self.engine.deadline();
        let arrival = self.coming.iter().map(|(at, ..)| *at).min();
        let tick = self.now + Duration::from_millis(250);
        let next = timer.into_iter().chain(arrival).fold(tick, Duration::min);
        // A deadline can be right now, but time has to go on after it.
        self.now = next.max(self.now + Duration::from_micros(100));
        if timer.is_some_and(|at| at <= self.now) {
            self.send(Event::Tick);
        }
        let arrived = self.coming.iter().position(|(at, ..)| *at <= self.now);
        if let Some(at) = arrived {
            let (_, id, purpose) = self.coming.swap_remove(at);
            self.answer(id, purpose);
        }
        if self.running {
            self.play();
        }
        if self.random.once_in(25) {
            self.meddle();
        }
    }

    fn play(&mut self) {
        let next = self.position + Time::from_millis(250);
        let held = |at: Time| {
            self.held
                .values()
                .all(|(from, to)| *from <= at && at <= *to)
        };
        if held(next) {
            self.position = next;
            self.send(Event::Position(next));
        } else {
            let later = self.held.values().map(|(from, _)| *from).max();
            let next = later.filter(|_| self.random.once_in(2));
            self.send(Event::Starved { next });
        }
    }

    /// The viewer does something.
    fn meddle(&mut self) {
        let somewhere = Time::from_millis(self.random.below(90_000) as i64 - 5_000);
        let choice = self.random.once_in(2).then(|| self.random.below(4));
        let track = [Track::Video, Track::Audio][self.random.below(2)];
        match self.random.below(10) {
            0 => self.send(Event::Pause),
            1 | 2 => self.send(Event::Play),
            3 => {
                let held = self.held.iter();
                let held = held.map(|(&track, &(from, until))| Held { track, from, until });
                let held: Vec<_> = held.collect();
                self.send(Event::Seek {
                    to: somewhere,
                    held: &held,
                });
            }
            4 => {
                let at = self.random.once_in(3).then_some(somewhere);
                self.send(Event::Preview(at));
            }
            5 | 6 => self.send(Event::Select {
                track,
                quality: choice,
            }),
            7 => {
                let delay = Time::from_millis(self.random.below(4_000) as i64 - 2_000);
                self.send(Event::Subtitle {
                    track: choice,
                    delay,
                });
            }
            8 => {
                const RATES: [f64; 8] = [0.5, 1.0, 2.0, 4.0, 0.0, -1.0, 1e300, f64::NAN];
                let rate = RATES[self.random.below(8)];
                self.send(Event::Rate(rate));
            }
            _ => {
                let preferences = self.preferences();
                self.send(Event::Prefer(preferences));
            }
        }
    }

    fn answer(&mut self, id: RequestId, purpose: Purpose) {
        if self.random.once_in(self.luck) {
            self.copies.remove(&id);
            let failure = *self.random.pick(&[
                Failure::Lost,
                Failure::Timeout,
                Failure::Refused,
                Failure::Damaged,
                Failure::Status(404),
                Failure::Status(403),
                Failure::Status(503),
                Failure::Busy {
                    status: 429,
                    wait: Duration::from_secs(3),
                },
            ]);
            return self.send(Event::Failed { id, failure });
        }
        let body = match purpose {
            Purpose::Manifest => {
                let body = self.reply(self.sample);
                match smooth::manifest(body.clone()) {
                    Ok(text) => text.into_bytes(),
                    Err(_) => body,
                }
            }
            Purpose::Playlist => self.reply(self.list),
            Purpose::Text => damaged(self.random, SUBTITLES),
            Purpose::Index => {
                let film = include_bytes!("samples/pieces.mp4");
                let mut index = self.reply(&film[section(film, b"sidx")]);
                index.resize(52, 0);
                index
            }
            Purpose::Steering => {
                self.reply(br#"{"VERSION":1,"TTL":2,"PATHWAY-PRIORITY":["B","A"]}"#)
            }
            Purpose::Clock { .. } => self.reply(b"1970-01-01T00:01:30Z"),
            Purpose::Key | Purpose::Preview | Purpose::Setup { .. } | Purpose::Segment { .. } => {
                return self.store(id, &purpose);
            }
        };
        self.copies.remove(&id);
        let address = match self.random.below(200) {
            0 => "",
            1..=20 => "https://elsewhere.test/list?token=1",
            _ => "https://media.test/show/list",
        };
        self.send(Event::Body {
            id,
            body: &body,
            address,
        });
    }

    fn reply(&mut self, sample: &[u8]) -> Vec<u8> {
        if self.random.once_in(self.care) {
            let other = *self.random.pick(self.samples);
            damage(self.random, sample, other)
        } else {
            sample.to_vec()
        }
    }

    fn store(&mut self, id: RequestId, purpose: &Purpose) {
        let start = match self.random.below(self.care) {
            0 => None,
            1 => Some(Time::MAX),
            2 => Some(-Time::MAX),
            3 => Some(Time::from_millis(self.random.any() as i64 % (1 << 40))),
            _ => Some(self.position),
        };
        let all = Duration::from_millis(self.random.below(3_000) as u64);
        let wait = Duration::from_millis(self.random.below(3_000) as u64);
        let took = Took { all, wait };
        let bytes = self.random.below(3_000_000) as u32;
        let segment = matches!(purpose, Purpose::Segment { .. });
        if segment && self.random.once_in(3) && self.copies[&id] == Copy::Coming {
            self.copies.insert(id, Copy::Started);
            let at = self.now + Duration::from_millis(LATENCY + self.random.below(2_000) as u64);
            self.coming.push((at, id, purpose.clone()));
            return self.send(Event::Started { id, start });
        }
        if segment && self.random.once_in(4) {
            let (at, total) = (self.now + all, bytes.saturating_mul(2));
            let total = self.random.once_in(2).then_some(total);
            self.coming.push((at, id, purpose.clone()));
            return self.send(Event::Progress {
                id,
                bytes,
                total,
                took,
            });
        }
        self.copies.insert(id, Copy::Whole);
        self.send(Event::Stored {
            id,
            bytes,
            took,
            start,
        });
    }
}
