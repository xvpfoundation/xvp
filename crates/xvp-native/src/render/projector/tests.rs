use super::*;
use crate::{
    playback::{
        Format, Lane as Kind, Packet,
        testing::{Dice, format, packet},
    },
    render::{
        Trouble,
        testing::{
            MILLI, Manner, RATE, Screen, Skill, millis, ms, seeds,
            theater::{Note, START, Theater},
        },
    },
};
use std::sync::Arc;

/// How long a picture is seen.
const LASTING: Time = Time::from_millis(40);
/// Pictures from one key picture to the next.
const GROUP: i64 = 51;
/// Frames in a packet of sound.
const SIZE: i64 = 170;
/// The player hands out so much at a time.
const PORTION: Time = Time::from_millis(1000);

/// What a film is made of from some place on. It begins with a key picture.
#[derive(Clone, Debug)]
struct Part {
    from: Time,
    formats: [Arc<Format>; 2],
    /// There is nothing at all for so long before it.
    hole: Time,
}

fn picture(codec: &'static str, height: u32) -> Arc<Format> {
    let mut format = format(height, Kind::Picture);
    let track = &mut Arc::make_mut(&mut format).track;
    (track.codec, track.height) = (codec, height);
    format
}

fn sound(codec: &'static str, channels: u32) -> Arc<Format> {
    let mut format = format(channels, Kind::Sound);
    let track = &mut Arc::make_mut(&mut format).track;
    (track.codec, track.channels) = (codec, channels);
    format
}

/// A film from a server, and a player that hands it out.
struct Show {
    theater: Theater,
    parts: Vec<Part>,
    /// Whether the pictures come in another order than they are seen.
    is_mixed: bool,
    has_sound: bool,
    /// How much there is of it, and how much has arrived.
    length: Time,
    arrived: Time,

    /// The next packet of each lane, and where the pictures begin that somebody sees.
    next: [i64; 2],
    goal: Time,
    /// Whether a picture was shown since the last start, and whether there was any packet.
    has_begun: bool,
    is_fresh: bool,
    /// Whether each half waits for packets, and whether it knows that there are none.
    is_hungry: [bool; 2],
    is_dry: [bool; 2],
    /// Nobody can decode the pictures, so none are handed out until the next seek.
    is_blind: bool,
    /// Sound that nobody can decode. It is left out.
    refused: Vec<Arc<Format>>,
    flushes: [u32; 2],
    /// How often the player set the position.
    places: u32,
    pauses: u32,
    rate: f64,
    is_playing: bool,
    /// What went wrong so far.
    troubles: Vec<Trouble>,
}

fn known(latency: u64) -> Manner {
    let mut manner = Manner {
        latency: millis(latency),
        ..Manner::default()
    };
    manner.promise.known = Some(millis(latency + 10));
    manner
}

impl Show {
    /// Ten minutes with sound and an open window, on a display with 50 refreshes a second.
    fn new() -> Self {
        Self::with(known(60), Skill::default())
    }

    fn with(manner: Manner, skill: Skill) -> Self {
        let screen = Screen::new(50., 0.3, START);
        let mut show = Self {
            theater: Theater::new(manner, skill, screen),
            parts: vec![Part {
                from: Time::ZERO,
                formats: [picture("h264", 360), sound("aac", 2)],
                hole: Time::ZERO,
            }],
            is_mixed: false,
            has_sound: true,
            length: ms(600_000),
            arrived: Time::MAX,
            next: [0; 2],
            goal: Time::ZERO,
            has_begun: false,
            is_fresh: true,
            is_hungry: [true; 2],
            is_dry: [false; 2],
            is_blind: false,
            refused: Vec::new(),
            flushes: [0; 2],
            places: 0,
            pauses: 0,
            rate: 1.,
            is_playing: false,
            troubles: Vec::new(),
        };
        show.theater.window(true);
        show
    }

    fn tell(&mut self, lane: Kind, message: Message) {
        let at = usize::from(lane == Kind::Sound);
        self.is_dry[at] = matches!(message, Message::Dry { .. });
        if let Message::Flush = message {
            self.flushes[at] += 1;
        }
        self.theater.send(lane, Note::Player(message));
    }

    /// The half with the sound hears everything first.
    fn set(&mut self, rate: f64, at: Option<Time>) {
        for lane in [Kind::Sound, Kind::Picture] {
            self.tell(lane, Message::Clock { rate, at });
        }
    }

    fn part(&self, at: Time) -> &Part {
        let mut parts = self.parts.iter().rev();
        parts.find(|part| part.from <= at).unwrap()
    }

    /// Where the film goes on, if there is nothing at a place.
    fn resumes(&self, at: Time) -> Option<Time> {
        let next = self.parts.iter().find(|part| part.from > at)?;
        (at >= next.from - next.hole).then_some(next.from)
    }

    fn picture(&mut self) -> Option<Packet> {
        let time = |number: i64| ms(number * 40);
        let (index, place, present) = loop {
            let index = self.next[0];
            let place = match index % GROUP {
                0 => 0,
                place if self.is_mixed && place % 2 == 1 => place + 1,
                place if self.is_mixed => place - 1,
                place => place,
            };
            let present = time(index / GROUP * GROUP + place);
            if present >= self.length || present > self.arrived {
                return None;
            }
            if self.resumes(present).is_none() {
                break (index, place, present);
            }
            self.next[0] += 1;
        };
        let part = self.part(present);
        let is_first = present == part.from;
        let mut packet = packet(&part.formats[0], present, LASTING, place == 0);
        packet.decode = time(index - i64::from(self.is_mixed));
        packet.shown = present + LASTING > self.goal;
        packet.fresh = self.is_fresh || is_first;
        packet.at_once = packet.shown && !self.has_begun && present <= self.goal;
        self.is_fresh = false;
        self.has_begun |= packet.shown;
        self.next[0] += 1;
        Some(packet)
    }

    fn sound(&mut self) -> Option<Packet> {
        loop {
            let (present, duration) = (RATE.time(self.next[1]), RATE.time(SIZE));
            if !self.has_sound || present >= self.length || present > self.arrived {
                return None;
            }
            let part = self.part(present);
            let format = part.formats[1].clone();
            let is_first = part.from > Time::ZERO && present - duration < part.from;
            self.next[1] += SIZE;
            if self.refused.contains(&format) || self.resumes(present).is_some() {
                continue;
            }
            let mut packet = packet(&format, present, duration, true);
            packet.shown = present + duration > self.goal;
            packet.fresh = is_first;
            return Some(packet);
        }
    }

    /// Hand out packets to whoever wants some.
    fn serve(&mut self) {
        for (at, lane) in [(1, Kind::Sound), (0, Kind::Picture)] {
            if at == 0 && self.is_blind {
                continue;
            }
            if std::mem::take(&mut self.theater.asks[at]) {
                (self.is_hungry[at], self.is_dry[at]) = (true, false);
            }
            let mut given = Time::ZERO;
            while self.is_hungry[at] {
                let packet = match lane {
                    Kind::Picture => self.picture(),
                    Kind::Sound => self.sound(),
                };
                let Some(packet) = packet else {
                    let ended = self.arrived >= self.length;
                    if lane == Kind::Sound && !ended {
                        // This player does not wait for anything.
                        self.theater.judge.miss(self.theater.now);
                    }
                    // It says so once, and goes on by itself.
                    if !self.is_dry[at] {
                        self.tell(lane, Message::Dry { ended });
                    }
                    break;
                };
                given += packet.duration;
                self.is_hungry[at] = given < PORTION;
                self.tell(lane, Message::Packet(packet));
            }
        }
    }

    /// Hand out the packets again from a position on.
    fn rewind(&mut self, lane: Kind, to: Time) {
        match lane {
            Kind::Picture => {
                self.is_blind = false;
                let number = to.units() / LASTING.units();
                self.next[0] = number / GROUP * GROUP;
                self.goal = to;
                (self.has_begun, self.is_fresh) = (false, true);
                self.is_hungry[0] = true;
            }
            Kind::Sound => {
                self.next[1] = (RATE.floor(to) / SIZE - 1).max(0) * SIZE;
                self.is_hungry[1] = true;
            }
        }
    }

    fn seek(&mut self, to: Time) {
        self.places += 1;
        for lane in [Kind::Sound, Kind::Picture] {
            self.tell(lane, Message::Flush);
            self.rewind(lane, to);
        }
        self.set(0., Some(to));
        self.serve();
        if self.is_playing {
            self.set(self.rate, None);
        }
    }

    /// The player goes on behind a hole of the film, or shows the next picture to somebody
    /// who pauses.
    fn jump(&mut self, to: Time) {
        self.places += 1;
        let rate = if self.is_playing { self.rate } else { 0. };
        self.goal = self.goal.max(to);
        self.set(rate, Some(to));
    }

    fn play(&mut self) {
        self.is_playing = true;
        self.set(self.rate, None);
        self.tell(Kind::Picture, Message::Release(self.pauses));
    }

    /// The viewer wants a pause, and the player hears of it a little later.
    fn pause(&mut self) {
        self.is_playing = false;
        self.pauses += 1;
        let number = self.pauses;
        self.theater.send(Kind::Picture, Note::Hold(number));
        self.run(3);
        self.set(0., None);
    }

    fn turn_to(&mut self, rate: f64) {
        self.rate = rate;
        if self.is_playing {
            self.set(rate, None);
        }
    }

    fn run(&mut self, milliseconds: u64) {
        let end = self.theater.now + millis(milliseconds);
        loop {
            for (lane, complaint) in std::mem::take(&mut self.theater.complaints) {
                let at = usize::from(lane == Kind::Sound);
                if complaint.flushes != self.flushes[at] {
                    continue;
                }
                self.troubles.push(complaint.trouble.clone());
                match complaint.trouble {
                    Trouble::Lost => {
                        self.tell(lane, Message::Flush);
                        self.rewind(lane, self.place());
                    }
                    Trouble::Refused(format) if lane == Kind::Sound => {
                        self.refused.push(format);
                    }
                    Trouble::Refused(_) => {
                        self.is_blind = true;
                        self.tell(lane, Message::Dry { ended: true });
                    }
                }
            }
            let behind = self.resumes(self.place());
            if let Some(to) = behind.filter(|to| *to <= self.arrived) {
                self.jump(to);
            }
            self.serve();
            if self.theater.now >= end {
                return;
            }
            self.theater.step(end);
        }
    }

    /// The picture decoder goes away.
    fn fail(&mut self, fault: Fault) {
        let now = self.theater.now;
        self.theater.judge.lost_decoder(Kind::Picture, now);
        self.theater.projector.lane.fail(fault, now);
    }

    fn position(&self) -> Time {
        self.theater.position()
    }

    /// Where playback is for the player. It knows when the pictures have not heard of the
    /// last seek yet.
    fn place(&self) -> Time {
        if self.theater.projector.place < self.places {
            self.goal
        } else {
            self.position()
        }
    }

    fn now(&self) -> Instant {
        self.theater.now
    }

    /// The pictures that were seen since a moment, one after the other.
    fn seen(&self, from: Instant) -> Vec<Option<i64>> {
        let seen = self.theater.seen(from, self.now());
        let seen = seen.into_iter().map(|(_, sight)| sight);
        let mut seen: Vec<_> = seen
            .map(|sight| Some(sight?.present.units() / ms(1).units()))
            .collect();
        seen.dedup();
        seen
    }

    /// Since a moment, every picture was seen in its order and none is missing.
    fn check_order(&self, from: Instant) {
        let seen = self.seen(from);
        let is_next = |pair: &[Option<i64>]| pair[1].unwrap() - pair[0].unwrap() == 40;
        assert!(seen.windows(2).all(is_next), "{seen:?}");
    }

    /// Since a moment, all of the sound was heard, and only once.
    fn check_sound(&self, from: Instant) {
        let heard = self.theater.room.heard.iter();
        let heard = heard.filter(|heard| heard.at >= from && heard.frame > 0);
        let heard: Vec<_> = heard.collect();
        for pair in heard.windows(2) {
            let step = i64::from(pair[1].frame) - i64::from(pair[0].frame);
            assert!((1..=2 * MILLI as i64).contains(&step), "{step} {pair:?}");
        }
    }

    /// For two seconds, all was as it should be.
    fn check_all(&self) {
        let (from, to) = (self.now() - millis(2000), self.now());
        let worst = self.theater.worst(from, to, LASTING);
        let seen = self.seen(from);
        let is_next = |pair: &[Option<i64>]| {
            let pair = pair[0].zip(pair[1]);
            pair.is_some_and(|(one, other)| other - one == 40)
        };
        let is_whole = seen.len() >= 49 && seen.windows(2).all(is_next);
        assert!(worst <= ms(20) && is_whole, "{worst:?} {seen:?}");
        let passed = self.position() - self.theater.position_at(from);
        assert!(passed.is_near(ms(2000), ms(10)), "{passed:?}");
        for at in (0..1990).step_by(10) {
            let at = from + millis(at);
            let is_heard = self.theater.is_heard(at, at + millis(10));
            assert_eq!(is_heard, self.has_sound, "{at:?}");
        }
        assert!(self.theater.room.tracks().len() <= 1);
    }

    /// Since a moment, pictures and sound went together.
    fn check(&self, from: Instant, most: i64) {
        let worst = self.theater.worst(from, self.now(), LASTING);
        assert!(worst <= ms(most), "{worst:?}");
    }
}

#[test]
fn pictures_are_seen_with_their_sound() {
    for (latency, is_mixed) in [(10, false), (60, true), (300, true)] {
        let mut show = Show::with(known(latency), Skill::default());
        show.is_mixed = is_mixed;
        show.theater.skill.depth = usize::from(is_mixed);
        show.seek(ms(5000));
        show.run(300);
        // The picture is there before anybody presses play.
        assert_eq!(show.seen(show.now() - millis(100)), [Some(5000)]);
        assert_eq!(show.position(), ms(5000));
        let from = show.now();
        show.play();
        show.run(10_000);
        show.check(from, 20);
        show.check(from + millis(500), 14);
        show.check_order(from);
        assert_eq!(show.theater.projector.counts().dropped, 0);
        // Each one is seen for the same time.
        let turns = show.theater.screen().turns();
        assert!(turns[3..].iter().all(|&turn| turn == 2), "{turns:?}");
    }
}

#[test]
fn a_film_without_sound_plays_as_well() {
    let mut show = Show::new();
    show.has_sound = false;
    show.length = ms(5000);
    show.seek(ms(0));
    show.play();
    show.run(4000);
    assert!(
        show.position().is_near(ms(3950), ms(60)),
        "{:?}",
        show.position()
    );
    show.check(START + millis(200), 20);
    // Time goes on at the end, so that the player sees it.
    show.run(3000);
    assert!(show.position() > ms(6500));
    assert_eq!(show.seen(show.now() - millis(500)), [Some(4960)]);
    assert_eq!(show.theater.room.count, 0);
}

#[test]
fn sound_without_pictures_needs_neither_a_window_nor_a_decoder() {
    let mut show = Show::new();
    show.theater.window(false);
    show.theater.missing = vec!["h264"];
    show.seek(ms(0));
    show.play();
    show.run(6000);
    assert!(show.position() > ms(5000));
    assert!(show.theater.is_heard(show.now() - millis(100), show.now()));
    assert!(show.theater.projector.decoder().is_none());
    // It hardly has to wake up for that.
    let before = show.theater.rounds();
    show.run(20_000);
    let rounds = show.theater.rounds();
    let [pictures, sound] = [0, 1].map(|at| (rounds[at] - before[at]) / 20);
    assert!(pictures <= 12 && sound <= 12, "{pictures} {sound}");
}

#[test]
fn a_pause_stops_at_the_picture_that_is_seen() {
    for latency in [10, 60, 300] {
        let mut show = Show::with(known(latency), Skill::default());
        show.seek(ms(5000));
        show.play();
        show.run(1500);
        let from = show.now();
        for wait in [0, 7, 400, 13, 1000, 30, 0] {
            show.run(500 + wait);
            show.pause();
            show.run(100);
            // The position is that of the picture, and it stays there.
            let stood = show.position();
            let seen = show.seen(show.now() - millis(30));
            assert_eq!(seen, [Some(stood.units() / ms(1).units() / 40 * 40)]);
            show.run(wait);
            assert_eq!(show.position(), stood);
            show.play();
        }
        show.run(1000);
        // Nothing is left out, and nothing comes twice.
        show.check_order(from);
        show.check_sound(from);
        show.check(show.now() - millis(500), 14);
        assert_eq!(show.theater.projector.counts().dropped, 0);
    }
}

#[test]
fn a_pause_at_another_speed_than_before_loses_nothing() {
    // At four times the speed, the device is a second ahead of the pictures.
    for (latency, before, after) in [(300, 4., 1.), (300, 1., 4.), (20, 4., 0.5)] {
        let mut show = Show::with(known(latency), Skill::default());
        show.rate = before;
        show.seek(ms(5000));
        show.play();
        show.run(3000);
        show.pause();
        show.run(700);
        let (from, stood) = (show.now(), show.position());
        show.turn_to(after);
        show.play();
        show.run(300);
        // Nobody waits for the sound.
        let expected = stood + scaled(ms(300), after);
        let late = scaled(ms(latency as i64 + 50), after);
        assert!(show.position() >= expected - late, "{:?}", show.position());
        show.run(4000);
        assert_eq!(show.theater.room.count, 1);
        assert_eq!(show.troubles, []);
        show.check_sound(from);
        show.check(show.now() - millis(1000), if after > 2. { 90 } else { 40 });
        assert!(show.theater.is_heard(show.now() - millis(50), show.now()));
    }
}

#[test]
fn a_seek_shows_its_picture_at_once() {
    let mut show = Show::new();
    show.is_mixed = true;
    show.theater.skill.depth = 1;
    show.seek(ms(0));
    show.run(500);
    // While it stands, in the middle of a group.
    for to in [50_000, 21_340, 100_000, 99_960, 40] {
        let (from, orders) = (show.now(), show.theater.report().orders);
        show.seek(ms(to));
        show.run(600);
        let seen = show.seen(from + millis(40));
        assert_eq!(seen.last(), Some(&Some(to / 40 * 40)), "{seen:?}");
        assert!(seen.len() <= 2, "{seen:?}");
        assert_eq!(show.position(), ms(to));
        assert!(show.theater.report().landed > orders);
    }
    // And while it plays.
    show.play();
    for to in [70_000, 30_500, 200_020] {
        show.run(1000);
        let from = show.now();
        show.seek(ms(to));
        show.run(1500);
        let seen = show.seen(from + millis(60));
        let there = seen.iter().position(|at| *at == Some(to / 40 * 40));
        assert!(there.is_some_and(|at| at <= 1), "{to}: {seen:?}");
        show.check(show.now() - millis(700), 14);
        assert!(show.position() > ms(to + 1000), "{:?}", show.position());
    }
    assert_eq!(show.theater.projector.counts().dropped, 0);
}

/// A seek whose picture arrives first, and the rest of its segment so much later.
fn seek_slowly(show: &mut Show, to: Time, wait: u64) {
    show.arrived = to;
    show.seek(to);
    show.run(wait);
    show.arrived = Time::MAX;
}

#[test]
fn a_picture_that_takes_its_time_is_seen_while_the_film_stands() {
    let mut show = Show::new();
    show.theater.skill.start = millis(290);
    show.seek(ms(0));
    show.run(1000);
    // A key picture, and one that needs the one before it.
    for to in [20_400, 40_840] {
        let from = show.now();
        seek_slowly(&mut show, ms(to), 30);
        show.run(320);
        assert_eq!(show.seen(show.now() - millis(15)), [Some(to)]);
        // It stays, whatever comes after it.
        show.run(2000);
        assert_eq!(show.seen(from + millis(350)), [Some(to)]);
        assert_eq!(show.position(), ms(to));
    }
}

#[test]
fn a_picture_is_seen_even_after_nobody_believed_that_it_comes() {
    // The rest of the segment comes before the picture does, or after it.
    for wait in [30, 3000] {
        let mut show = Show::new();
        show.theater.skill.start = millis(1400);
        show.seek(ms(0));
        show.run(3000);
        seek_slowly(&mut show, ms(20_400), wait);
        show.run(4000 - wait);
        assert_eq!(show.seen(show.now() - millis(100)), [Some(20_400)]);
    }
}

#[test]
fn a_picture_that_takes_its_time_is_the_first_one_after_a_seek() {
    let mut show = Show::new();
    show.theater.skill.start = millis(290);
    show.seek(ms(0));
    show.play();
    show.run(1000);
    for to in [20_400, 40_840] {
        let from = show.now();
        seek_slowly(&mut show, ms(to), 30);
        show.run(2000);
        let seen = show.seen(from + millis(60));
        assert_eq!(seen[1], Some(to), "{seen:?}");
        assert!(show.position() > ms(to + 1500), "{:?}", show.position());
        show.check(show.now() - millis(500), 14);
    }
}

#[test]
fn a_film_begins_with_its_picture_even_if_nothing_follows_it_yet() {
    let mut show = Show::new();
    // It gives out no picture before it has the next one.
    show.theater.skill.depth = 1;
    show.seek(ms(0));
    show.play();
    show.run(1000);
    let from = show.now();
    // Before this one, there are 48 others that only the decoder needs.
    seek_slowly(&mut show, ms(1920), 900);
    assert_eq!(show.position(), ms(1920));
    show.run(1000);
    let seen = show.seen(from + millis(60));
    assert_eq!(seen[1], Some(1920), "{seen:?}");
    show.check(show.now() - millis(500), 14);
}

#[test]
fn the_last_picture_is_seen_however_slow_its_decoder_is() {
    let skill = Skill {
        times: (millis(250), millis(250)),
        is_endless: true,
        ..Skill::default()
    };
    let mut show = Show::with(known(60), skill);
    show.length = ms(3000);
    show.seek(ms(0));
    show.play();
    show.run(12_000);
    assert_eq!(show.seen(show.now() - millis(500)), [Some(2960)]);
}

#[test]
fn a_hole_in_the_film_is_skipped() {
    let mut show = Show::new();
    show.seek(ms(0));
    show.play();
    show.run(2000);
    let from = show.now();
    show.jump(ms(2600));
    show.run(1500);
    let seen = show.seen(from + millis(60));
    let there = seen.iter().position(|at| *at == Some(2600)).unwrap();
    assert!(there <= 1, "{seen:?}");
    assert!(
        seen[there..]
            .windows(2)
            .all(|two| two[1].unwrap() - two[0].unwrap() == 40)
    );
    show.check(show.now() - millis(1000), 14);
}

#[test]
fn a_viewer_goes_from_picture_to_picture() {
    let mut show = Show::new();
    show.seek(ms(1000));
    show.run(500);
    for number in 1..20 {
        show.jump(ms(1000 + number * 40));
        show.run(40);
        let seen = show.seen(show.now() - millis(15));
        assert_eq!(seen, [Some(1000 + number * 40)]);
        assert_eq!(show.position(), ms(1000 + number * 40));
    }
    show.play();
    show.run(1000);
    show.check(show.now() - millis(500), 14);
}

#[test]
fn a_viewer_can_go_on_to_a_picture_that_had_no_refresh_of_its_own() {
    let mut show = Show::new();
    // Now the display has a refresh for every other picture.
    show.rate = 4.;
    show.seek(ms(0));
    for wait in [0, 3, 6, 9, 12, 15, 18] {
        show.play();
        show.run(1000 + wait);
        show.pause();
        show.run(100);
        let next = show.position().units() / LASTING.units() + 1;
        show.jump(ms(next * 40));
        show.run(500);
        assert_eq!(show.seen(show.now() - millis(100)), [Some(next * 40)]);
    }
}

#[test]
fn another_speed_is_seen_and_heard_together() {
    for latency in [20, 250] {
        let mut show = Show::with(known(latency), Skill::default());
        show.seek(ms(0));
        show.play();
        show.run(1000);
        for rate in [2., 0.5, 1.25, 4., 1.] {
            show.turn_to(rate);
            show.run(2000);
            let before = show.position();
            show.run(1000);
            let passed = show.position() - before;
            assert!(passed.is_near(scaled(ms(1000), rate), ms(8)), "{passed:?}");
            // Faster pictures are closer to each other than the refreshes are.
            show.check(show.now() - millis(900), if rate > 2. { 90 } else { 40 });
        }
        show.check(show.now() - millis(900), 14);
        // Nothing stopped for that.
        assert_eq!(show.theater.room.count, 1);
        assert_eq!(show.troubles, []);
    }
}

#[test]
fn a_window_can_come_late_and_go_away_for_a_moment() {
    let mut show = Show::new();
    show.theater.window(false);
    show.seek(ms(5000));
    show.run(700);
    // The picture is ready, so it is seen with the next refresh.
    show.theater.window(true);
    show.run(60);
    assert_eq!(show.seen(show.now() - millis(15)), [Some(5000)]);
    show.play();
    show.run(1000);
    // The viewer turns the device.
    show.theater.window(false);
    show.run(400);
    show.theater.window(true);
    show.run(60);
    show.check(show.now() - millis(25), 14);
    show.run(1000);
    show.check(show.now() - millis(1000), 14);
    assert_eq!(show.troubles, []);
    // While it stands, only the player can bring the picture back.
    show.pause();
    show.run(200);
    let stood = show.seen(show.now() - millis(15));
    show.theater.window(false);
    show.run(300);
    show.theater.window(true);
    show.run(400);
    assert_eq!(show.seen(show.now() - millis(15)), stood);
    assert_eq!(show.troubles, [Trouble::Lost]);
    // After a seek it is not that one, and the right one is ready.
    show.theater.window(false);
    show.seek(ms(20_000));
    show.run(300);
    show.theater.window(true);
    show.run(60);
    assert_eq!(show.seen(show.now() - millis(20)), [Some(20_000)]);
    assert_eq!(show.troubles, [Trouble::Lost]);
}

#[test]
fn a_window_can_go_away_for_a_moment_after_a_long_pause() {
    let mut show = Show::new();
    show.seek(ms(5000));
    show.play();
    show.run(1000);
    show.pause();
    // Nobody has anything to do in all that time.
    show.run(10_000);
    let stood = show.seen(show.now() - millis(15));
    show.theater.window(false);
    show.run(300);
    show.theater.window(true);
    show.run(400);
    assert_eq!(show.seen(show.now() - millis(15)), stood);
    assert_eq!(show.theater.decoders[0], 1);
}

#[test]
fn a_new_window_never_shows_what_only_the_decoder_needs() {
    let twice = Skill {
        twice: 3,
        ..Skill::default()
    };
    // The time of one picture never went in.
    let stray = Skill {
        stray: Some((3, millis(93))),
        ..Skill::default()
    };
    for skill in [twice, stray] {
        let mut show = Show::with(known(60), skill);
        show.run(500);
        show.theater.window(false);
        show.run(3000);
        show.seek(ms(3440));
        show.run(500);
        let from = show.now();
        show.theater.window(true);
        show.run(1000);
        assert_eq!(show.seen(from), [None, Some(3440)]);
    }
}

#[test]
fn a_new_window_gets_its_picture_even_after_a_step_that_changed_nothing() {
    let mut show = Show::new();
    show.seek(ms(5000));
    show.run(500);
    // The display has the right picture for this already.
    show.jump(ms(5010));
    show.run(500);
    show.theater.window(false);
    show.run(300);
    show.theater.window(true);
    show.run(400);
    assert_eq!(show.seen(show.now() - millis(15)), [Some(5000)]);
}

#[test]
fn playback_waits_for_the_first_picture_of_a_new_window() {
    let mut show = Show::new();
    show.seek(ms(5000));
    show.run(500);
    // By then the decoder is gone, and it takes a while to open another one.
    show.theater.delay = [millis(200); 2];
    show.theater.window(false);
    show.run(3000);
    // The viewer comes back to the app, which goes on where it was.
    let from = show.now();
    show.theater.window(true);
    show.seek(ms(5000));
    show.play();
    show.run(1000);
    // Nobody misses how it goes on.
    let seen: Vec<_> = show.seen(from).into_iter().flatten().collect();
    assert_eq!(seen[0], 5000);
    let is_next = |pair: &[i64]| pair[1] - pair[0] == 40;
    assert!(seen.windows(2).all(is_next), "{seen:?}");
}

#[test]
fn without_a_window_nobody_needs_a_decoder() {
    let mut show = Show::new();
    show.seek(ms(5000));
    show.play();
    show.run(1000);
    show.theater.window(false);
    show.run(2500);
    assert!(show.theater.projector.decoder().is_none());
    // The sound goes on, also in another place.
    show.seek(ms(60_000));
    show.run(9000);
    assert!(show.theater.is_heard(show.now() - millis(50), show.now()));
    assert!(show.position() > ms(68_500));
    show.theater.window(true);
    show.run(700);
    show.check(show.now() - millis(300), 14);
    // The same while it stands.
    show.pause();
    show.run(100);
    let stood = show.seen(show.now() - millis(15));
    show.theater.window(false);
    show.run(10_000);
    assert!(show.theater.projector.decoder().is_none());
    show.theater.window(true);
    show.run(500);
    assert_eq!(show.seen(show.now() - millis(15)), stood);
}

#[test]
fn a_decoder_that_goes_away_during_a_pause_is_not_missed() {
    for is_asked in [false, true] {
        let mut show = Show::new();
        show.seek(ms(5000));
        show.play();
        show.run(1000);
        show.pause();
        show.run(200);
        let stood = show.seen(show.now() - millis(15));
        if is_asked {
            show.theater.send(Kind::Picture, Note::Rest);
        } else {
            // The system gives it to another app.
            show.fail(Fault::Taken);
            show.tell(Kind::Picture, Message::Release(0));
        }
        show.run(20_000);
        // Nobody takes one away from the other app for nothing.
        assert!(show.theater.projector.decoder().is_none());
        assert_eq!(show.seen(show.now() - millis(15)), stood);
        assert_eq!(show.troubles, []);
        show.play();
        show.run(1500);
        assert!(show.theater.projector.decoder().is_some());
        show.check(show.now() - millis(700), 14);
    }
}

#[test]
fn a_decoder_that_breaks_is_replaced_while_the_sound_goes_on() {
    let mut show = Show::new();
    show.theater.skill.breaks = Some(60);
    show.seek(ms(5000));
    show.play();
    show.run(1000);
    show.theater.skill = Skill::default();
    let (from, position) = (show.now(), show.position());
    show.run(4000);
    assert_eq!(show.troubles, [Trouble::Lost]);
    assert!((show.position() - position).is_near(ms(4000), ms(10)));
    for at in 0..400 {
        let at = from + millis(at * 10);
        assert!(show.theater.is_heard(at, at + millis(10)));
    }
    show.check(show.now() - millis(1500), 14);
}

/// Play over a packet that no decoder survives, from five seconds on. Whatever needs it is
/// lost until a moment.
fn play_over(lane: Kind, odd: Time, until: Time) -> Show {
    let mut show = Show::new();
    let at = usize::from(lane == Kind::Sound);
    match lane {
        Kind::Picture => show.theater.skill.poison = Some(odd),
        Kind::Sound => {
            show.theater.voice.poison = Some(odd);
            // It has some more packets when it breaks.
            show.theater.voice.delay = 3;
        }
    }
    show.seek(ms(5000));
    show.play();
    show.run(500);
    let (from, position) = (show.now(), show.position());
    show.run(8500);
    // Two of them broke, and the third one goes on without it. Time did not stand still.
    assert_eq!(show.troubles, [Trouble::Lost, Trouble::Lost]);
    assert_eq!(show.theater.decoders[at], 3);
    assert!((show.position() - position).is_near(ms(8500), ms(10)));
    show.check(show.now() - millis(2000), 14);
    let seen = show.seen(from);
    let has = |lane, at| lane != Kind::Picture || !(odd..until).contains(&ms(at));
    let all = (5600..13_800).step_by(40).filter(|at| has(lane, *at));
    let missing = all.filter(|at| !seen.contains(&Some(*at))).count();
    assert!(missing * 40 <= 500, "{missing} are missing of {seen:?}");
    if lane == Kind::Picture {
        show.check_sound(from);
    }
    // The next time, nobody has to find that out again.
    show.seek(odd - ms(1000));
    show.run(4000);
    show.check(show.now() - millis(700), 14);
    // Whoever goes right there does not wait for what never comes.
    show.seek(odd + ms(10));
    show.run(1500);
    assert!(show.position() >= odd + ms(1000), "{:?}", show.position());
    show.pause();
    show.seek(odd);
    show.run(500);
    assert_eq!(show.position(), odd);
    assert_eq!((show.theater.decoders[at], show.troubles.len()), (3, 2));
    show
}

#[test]
fn a_key_picture_that_breaks_every_decoder_costs_its_group() {
    let next = |group: i64| ms(group * GROUP * 40);
    play_over(Kind::Picture, next(4), next(5));
}

#[test]
fn a_picture_that_breaks_every_decoder_costs_the_rest_of_its_group() {
    let next = ms(5 * GROUP * 40);
    for before in [40, 800, 1600] {
        play_over(Kind::Picture, next - ms(before), next);
    }
}

#[test]
fn sound_that_breaks_every_decoder_costs_nothing_but_itself() {
    let (odd, next) = (RATE.time(424 * SIZE), RATE.time(425 * SIZE));
    let show = play_over(Kind::Sound, odd, next);
    let heard = show.theater.room.heard.iter();
    let to = START + millis(8000);
    let heard = heard.filter(|heard| heard.frame > 0 && heard.at < to);
    let heard: Vec<_> = heard.map(|heard| i64::from(heard.frame)).collect();
    let steps = heard.windows(2).map(|pair| pair[1] - pair[0]);
    let gaps: Vec<_> = steps
        .filter(|step| !(1..=2 * MILLI as i64).contains(step))
        .collect();
    assert!(
        matches!(gaps[..], [gap] if gap <= SIZE + 2 * MILLI as i64),
        "{gaps:?}"
    );
}

#[test]
fn one_broken_decoder_does_not_make_the_next_one_worse() {
    let mut show = Show::new();
    for (from, height) in [(8160, 720), (10_200, 360), (12_240, 720)] {
        show.parts.push(Part {
            from: ms(from),
            formats: [picture("h264", height), sound("aac", 2)],
            hole: Time::ZERO,
        });
    }
    show.play();
    show.run(1000);
    show.fail(Fault::Broken);
    show.run(3000);
    let decoders = show.theater.decoders;
    // It can go on with every size.
    show.run(12_000);
    assert_eq!(show.theater.decoders, decoders);
    show.check_all();
}

#[test]
fn a_decoder_that_is_stuck_is_replaced_even_while_the_film_stands() {
    // The second place is so close to the end that the decoder has everything already.
    for (place, length) in [(5000, 60_000), (6120, 6200)] {
        let mut show = Show::new();
        show.length = ms(length);
        show.theater.skill.is_stuck = true;
        show.seek(ms(place));
        show.run(1000);
        show.theater.skill.is_stuck = false;
        show.run(3000);
        assert_eq!(show.seen(show.now() - millis(100)), [Some(place)]);
        assert_eq!(show.theater.decoders[0], 2);
    }
}

#[test]
fn a_decoder_that_breaks_before_it_has_caught_up_is_replaced_in_a_paused_film_too() {
    let mut show = Show::new();
    show.seek(ms(0));
    show.play();
    show.run(1000);
    // All of a sudden it is much slower than the film.
    let slow = (millis(400), millis(400));
    show.theater.projector.decoder().unwrap().skill.times = slow;
    show.run(700);
    show.pause();
    show.fail(Fault::Broken);
    show.run(1000);
    let position = show.position().units() / LASTING.units() * 40;
    assert_eq!(show.seen(show.now() - millis(100)), [Some(position)]);
}

#[test]
fn a_decoder_goes_away_once_its_picture_is_there_and_not_before() {
    let mut show = Show::new();
    show.seek(ms(0));
    show.play();
    show.run(1000);
    let slow = (millis(400), millis(400));
    show.theater.projector.decoder().unwrap().skill.times = slow;
    show.run(700);
    show.pause();
    // Somebody else needs it, while the display is still behind.
    show.theater.send(Kind::Picture, Note::Rest);
    show.run(1500);
    let position = show.position().units() / LASTING.units() * 40;
    assert_eq!(show.seen(show.now() - millis(100)), [Some(position)]);
    show.theater.send(Kind::Picture, Note::Rest);
    show.run(100);
    assert!(show.theater.projector.decoder().is_none());
    assert_eq!(show.seen(show.now() - millis(100)), [Some(position)]);
}

#[test]
fn a_film_waits_for_decoders_that_are_busy() {
    // Another app has the only one for the pictures.
    let mut show = Show::new();
    show.theater.choices = 1;
    show.theater.taken[0] = START + millis(5000);
    show.seek(ms(0));
    show.play();
    show.run(3900);
    assert_eq!(show.position(), ms(0));
    show.run(300);
    // The sound does not wait forever.
    assert!(show.theater.is_heard(show.now() - millis(50), show.now()));
    show.run(2500);
    show.check(show.now() - millis(500), 14);
    assert_eq!(show.troubles, []);
    // The same for the sound.
    let mut show = Show::new();
    show.theater.choices = 1;
    show.theater.taken[1] = START + millis(2000);
    show.seek(ms(0));
    show.play();
    show.run(1900);
    assert_eq!(show.position(), ms(0));
    show.run(1100);
    let from = show.now();
    show.run(1000);
    show.check(from, 20);
    assert!(show.position() > ms(1000));
    assert_eq!(show.troubles, []);
}

#[test]
fn only_a_format_that_nobody_can_decode_is_refused() {
    let mut show = Show::new();
    let usual = show.parts[0].formats.clone();
    let odd = [picture("vp9", 360), sound("ac3", 2)];
    let parts = [(0, &usual), (4080, &odd), (8160, &usual)];
    let part = |(from, formats): (i64, &[Arc<Format>; 2])| Part {
        hole: Time::ZERO,
        from: ms(from),
        formats: formats.clone(),
    };
    show.parts = parts.map(part).to_vec();
    show.theater.missing = vec!["vp9", "ac3"];
    show.theater.delay = [millis(300); 2];
    // The viewer is somewhere else before it is known that this does not work.
    show.seek(ms(5000));
    show.run(100);
    show.seek(ms(10_000));
    show.play();
    show.run(3000);
    show.check(show.now() - millis(1000), 14);
    assert_eq!(show.troubles, []);
    // Who stays there gets to know it.
    show.seek(ms(5000));
    show.run(1000);
    let mut refused: Vec<_> = show.troubles.iter().collect();
    refused.sort_by_key(|trouble| format!("{trouble:?}"));
    let odd = odd.map(Trouble::Refused);
    assert_eq!(refused, [&odd[1], &odd[0]]);
}

#[test]
fn a_time_that_a_decoder_made_up_is_in_nobodys_way() {
    let mut show = Show::new();
    let mut other = show.parts[0].clone();
    other.from = ms(4080);
    other.formats[0] = picture("hevc", 360);
    show.parts.push(other);
    show.theater.skill.stray = Some((75, millis(10_000)));
    show.seek(ms(0));
    show.play();
    show.run(500);
    let from = show.now();
    show.run(7000);
    show.check(from, 14);
    show.check_order(from);
}

#[test]
fn another_speed_before_the_sound_is_there_wakes_nobody_for_nothing() {
    let mut show = Show::new();
    show.theater.window(false);
    // Whoever has a deadline in the past works without a pause then, and that is seen.
    show.theater.laziness = Duration::ZERO;
    show.theater.delay = [millis(900); 2];
    show.play();
    show.run(20);
    show.turn_to(2.);
    show.run(1700);
    assert_eq!(show.position(), Time::ZERO);
    show.run(1000);
    assert!(show.position() > ms(1000), "{:?}", show.position());
}

#[test]
fn a_closed_film_gives_everything_back() {
    let mut show = Show::new();
    show.play();
    show.run(1000);
    for lane in Kind::ALL {
        show.tell(lane, Message::Flush);
    }
    show.set(0., Some(Time::ZERO));
    for lane in Kind::ALL {
        show.theater.send(lane, Note::Rest);
    }
    // Nobody hands out anything any more.
    let end = show.now() + millis(1000);
    while show.now() < end {
        show.theater.step(end);
    }
    assert!(show.theater.projector.decoder().is_none());
    assert!(show.theater.speaker.decoder().is_none());
    assert_eq!(show.theater.room.tracks().len(), 0);
    // The next film finds everything as it was.
    show.seek(ms(5000));
    show.play();
    show.run(3000);
    show.check_all();
}

#[test]
fn a_film_goes_on_when_the_sound_is_stuck() {
    let mut show = Show::new();
    show.seek(ms(5000));
    show.run(300);
    show.theater.block(Kind::Sound, millis(30_000));
    show.play();
    show.run(9000);
    // Nobody waits for that any longer than it takes to be sure.
    assert!(
        show.position().is_near(ms(9000), ms(150)),
        "{:?}",
        show.position()
    );
    show.check(show.now() - millis(1000), 20);
    show.turn_to(2.);
    show.run(1400);
    assert!(show.position().is_near(ms(10_400), ms(150)));
    show.run(2000);
    assert!(show.position().is_near(ms(14_300), ms(250)));
    // It joins in when it is back.
    show.turn_to(1.);
    show.run(19_000);
    show.check(show.now() - millis(1000), 14);
    assert!(show.theater.is_heard(show.now() - millis(50), show.now()));
}

#[test]
fn an_app_that_was_stopped_goes_on_where_it_was() {
    for has_sound in [true, false] {
        let mut show = Show::new();
        show.has_sound = has_sound;
        show.seek(ms(5000));
        show.play();
        show.run(2000);
        let (stood, from) = (show.position(), show.now());
        show.theater.freeze(Duration::from_secs(600));
        show.run(600_000);
        show.run(1000);
        // The time that others believe in is never far from this.
        let position = show.position();
        assert!(position < stood + ms(4500), "{position:?}");
        let mut told = stood;
        for at in 0..601_000 {
            let position = show.theater.position_at(from + millis(at));
            assert!(position >= told, "{told:?} {position:?}");
            told = position;
        }
        show.run(2000);
        show.check(show.now() - millis(1000), 14);
        assert_eq!(
            show.theater.is_heard(show.now() - millis(50), show.now()),
            has_sound
        );
    }
}

#[test]
fn a_slow_film_goes_on_at_once_after_the_app_was_stopped() {
    let mut show = Show::new();
    show.turn_to(0.25);
    show.seek(ms(5000));
    show.play();
    show.run(6000);
    show.theater.freeze(Duration::from_secs(30));
    show.run(30_000);
    // Each half was awake until another moment, so they stop at different places. Pictures
    // that wait for the sound to get to theirs wait four times as long at this speed.
    let stood = show.position();
    show.run(1000);
    let position = show.position();
    assert!(position > stood + ms(100), "{stood:?} {position:?}");
}

#[test]
fn a_decoder_that_opens_while_the_app_is_stopped_is_not_given_up() {
    // The second stop is too short for anybody to notice it.
    for (stop, opens) in [(60_000, 300), (2300, 900)] {
        let mut show = Show::new();
        show.theater.choices = 1;
        show.theater.delay = [millis(opens); 2];
        show.seek(ms(5000));
        show.play();
        show.run(100);
        show.theater.freeze(millis(stop));
        show.run(stop + 5000);
        show.check(show.now() - millis(1000), 14);
        assert_eq!(show.troubles, []);
        assert_eq!(show.theater.decoders, [1, 1]);
    }
}

#[test]
fn a_slow_decoder_leaves_out_what_it_can() {
    // It takes 60 ms for each picture of 40 ms.
    let skill = Skill {
        times: (millis(60), millis(60)),
        ..Skill::default()
    };
    let mut show = Show::with(known(60), skill);
    show.seek(ms(0));
    show.play();
    show.run(30_000);
    // The sound does not care.
    assert!(show.position() > ms(29_500));
    // The pictures are behind, but never for longer than from one key picture to the next.
    show.check(START + millis(5000), 2100);
    let seen = show.seen(START);
    assert!(seen.len() > 400, "{}", seen.len());
    // The player hears that this is too much.
    assert!(
        show.theater.overload.len() >= 4,
        "{:?}",
        show.theater.overload
    );
    // One that is fast enough does not.
    let mut show = Show::new();
    show.seek(ms(0));
    show.play();
    show.run(30_000);
    assert_eq!(show.theater.overload, []);
}

#[test]
fn only_pictures_that_somebody_misses_are_too_late() {
    let mut show = Show::new();
    show.seek(ms(5000));
    show.play();
    show.run(1000);
    assert_eq!(show.theater.projector.counts().dropped, 0);
    // The viewer is in another app, and the sound goes on.
    for away in [300, 5000] {
        show.theater.window(false);
        show.run(away);
        show.theater.window(true);
        show.run(2500);
    }
    assert_eq!(show.theater.projector.counts().dropped, 0);
    let skill = Skill {
        times: (millis(60), millis(60)),
        ..Skill::default()
    };
    let mut show = Show::with(known(60), skill);
    show.seek(ms(0));
    show.play();
    show.run(10_000);
    let counts = show.theater.projector.counts();
    assert!(counts.dropped > 50, "{counts:?}");
}

#[test]
fn time_counts_while_the_clock_runs() {
    // The device needs a while until the first sound comes out.
    let mut show = Show::with(known(400), Skill::default());
    let ran = |show: &Show| {
        let mut report = Report::default();
        show.theater.projector.report(&mut report);
        Time::from(report.ran(show.now()))
    };
    show.seek(ms(5000));
    show.run(2000);
    assert_eq!(ran(&show), Time::ZERO);
    show.play();
    show.run(100);
    assert_eq!(ran(&show), Time::ZERO);
    show.run(2900);
    let way = show.position() - ms(5000);
    assert!(way > ms(2000) && way < ms(2800), "{way:?}");
    assert!(ran(&show).is_near(way, ms(20)), "{:?} {way:?}", ran(&show));
    // A pause and a seek are no time to watch.
    show.pause();
    show.run(3000);
    let before = ran(&show);
    show.seek(ms(60_000));
    show.run(1000);
    assert_eq!(ran(&show), before);
}

#[test]
fn a_pause_counts_until_it_is_over() {
    let mut show = Show::new();
    show.seek(ms(0));
    show.play();
    show.run(1000);
    // The viewer taps three times, and the player hears of it much later.
    show.theater.send(Kind::Picture, Note::Hold(1));
    show.run(20);
    let stood = show.position();
    show.theater.send(Kind::Picture, Note::Hold(2));
    show.run(100);
    show.set(0., None);
    show.set(1., None);
    show.tell(Kind::Picture, Message::Release(1));
    show.run(100);
    assert_eq!(show.position(), stood);
    show.set(0., None);
    show.run(100);
    show.set(1., None);
    show.tell(Kind::Picture, Message::Release(2));
    show.run(1000);
    assert!(show.position() > stood + ms(900));
}

#[test]
fn a_decoder_that_does_not_call_is_asked_and_not_too_often() {
    let mut show = Show::new();
    show.theater.skill.is_silent = true;
    show.theater.voice.is_silent = true;
    let rounds = |show: &mut Show, seconds: usize| {
        let before = show.theater.rounds();
        show.run(seconds as u64 * 1000);
        let after = show.theater.rounds();
        [0, 1].map(|at| (after[at] - before[at]) / seconds)
    };
    show.seek(ms(5000));
    show.play();
    show.run(1000);
    // Each picture and each time that the device gets sound is an opportunity to ask.
    let [pictures, sound] = rounds(&mut show, 10);
    assert!(pictures <= 40 && sound <= 30, "{pictures} {sound}");
    show.check(START + millis(300), 20);
    assert_eq!(show.theater.projector.counts().dropped, 0);
    // As long as nothing goes on, nobody has to.
    show.pause();
    show.run(1000);
    assert_eq!(rounds(&mut show, 10), [0, 0]);
}

/// A film of several parts. The first two seconds and what comes after 51 seconds are of
/// the usual kind.
fn parts(dice: &mut Dice) -> Vec<Part> {
    let usual = [picture("h264", 360), sound("aac", 2)];
    let mut parts = Vec::new();
    let (mut group, last) = (0, 25);
    let start = |group: i64| ms(group * GROUP * 40);
    while group < last {
        let height = [360, 720, 1080][dice.roll(3) as usize];
        let codec = ["h264", "h264", "hevc", "vp9"][dice.roll(4) as usize];
        let pictures = picture(codec, height);
        let codec = ["aac", "aac", "opus", "ac3"][dice.roll(4) as usize];
        let formats = [pictures, sound(codec, [2, 6][dice.roll(2) as usize])];
        // Every fourth one comes after a hole.
        let hole = ms((dice.roll(4) / 3 * (100 + dice.roll(1900))) as i64);
        let from = start(group);
        parts.push(Part {
            from,
            formats,
            hole,
        });
        group += 1 + dice.roll(8) as i64;
    }
    (parts[0].formats, parts[0].hole) = (usual.clone(), Time::ZERO);
    parts.push(Part {
        from: start(last),
        formats: usual,
        hole: Time::ZERO,
    });
    parts
}

/// A place in the film. One of three is in the second before a change.
fn place(show: &Show, dice: &mut Dice) -> Time {
    let changes = &show.parts[1..];
    if changes.is_empty() || dice.roll(3) > 0 {
        return ms(dice.roll(50_000) as i64);
    }
    let change = changes[dice.roll(changes.len() as u64) as usize].from;
    change - ms(dice.roll(1000) as i64)
}

/// The next decoder is this one. It gives the pictures out in the order in which they are
/// seen, whatever else it does.
fn hire(show: &mut Show, skill: Skill) -> String {
    let depth = skill.depth.max(usize::from(show.is_mixed));
    show.theater.skill = Skill { depth, ..skill };
    format!("{:?}", show.theater.skill)
}

/// Something random happens.
fn disturb(show: &mut Show, dice: &mut Dice) -> String {
    let roll = |dice: &mut Dice, from: i64, to: i64| from + dice.roll((to - from) as u64) as i64;
    match dice.roll(30) {
        0..=4 => {
            if dice.roll(3) == 0 {
                let to = place(show, dice);
                show.seek(to);
            }
            show.play();
            format!("play at {:?}", show.place())
        }
        5 | 6 => {
            if dice.roll(3) == 0 {
                let to = place(show, dice) - ms(1000);
                show.seek(to.max(Time::ZERO));
                show.play();
                show.run(1000 + dice.roll(1000));
            }
            show.pause();
            format!("pause at {:?}", show.place())
        }
        7..=10 => {
            let to = place(show, dice);
            if dice.roll(3) > 0 {
                show.seek(to);
                return format!("seek {to:?}");
            }
            let wait = 1 + dice.roll(1000);
            seek_slowly(show, to, wait);
            format!("seek {to:?}, and {wait} ms later comes the rest")
        }
        11 => {
            // The viewer goes on by a single picture.
            let next = show.place().units() / LASTING.units() + 1;
            let next = ms(next * 40);
            let next = show.resumes(next).unwrap_or(next);
            if !show.is_playing && next <= show.arrived {
                show.jump(next);
            }
            format!("step to {next:?}")
        }
        12 | 13 => {
            let rate = [0.25, 0.5, 1., 1., 1.05, 1.5, 2., 4.][dice.roll(8) as usize];
            show.turn_to(rate);
            format!("rate {rate}")
        }
        14 => {
            let at = show.place();
            show.tell(Kind::Sound, Message::Flush);
            show.rewind(Kind::Sound, at);
            "language".into()
        }
        15 | 16 => {
            let is_there = !show.theater.screen().is_open();
            show.theater.window(is_there);
            format!("window {is_there}")
        }
        17 => {
            for lane in Kind::ALL {
                show.theater.send(lane, Note::Rest);
            }
            "rest".into()
        }
        18 => {
            let manner = Manner::any(dice);
            let route = format!("route {:?} {:?}", manner.latency, manner.promise.known);
            show.theater.move_to(manner);
            route
        }
        19 => {
            show.theater.kill();
            "dead".into()
        }
        20 => {
            let time = roll(dice, 20, 3000) as u64;
            show.theater.block(Kind::Picture, millis(time));
            format!("pictures stuck {time}")
        }
        21 => {
            let time = roll(dice, 20, 9000) as u64;
            show.theater.block(Kind::Sound, millis(time));
            format!("sound stuck {time}")
        }
        22 => {
            let time = roll(dice, 1000, 60_000) as u64;
            show.theater.freeze(millis(time));
            show.run(time);
            format!("frozen {time}")
        }
        23 => {
            let lie = roll(dice, -5000, 5000);
            for track in show.theater.room.tracks() {
                track.borrow_mut().lies.push_back(lie);
            }
            format!("lie {lie}")
        }
        24 => {
            show.arrived = if dice.roll(3) == 0 {
                show.position() + ms(roll(dice, -500, 1000))
            } else {
                Time::MAX
            };
            format!("arrived {:?}", show.arrived)
        }
        25 => {
            let fault = [Fault::Taken, Fault::Broken][dice.roll(2) as usize];
            if show.theater.projector.decoder().is_some() {
                show.fail(fault);
            }
            format!("{fault:?}")
        }
        26 => {
            let lane = dice.roll(2) as usize;
            let time = millis(dice.roll(5000));
            show.theater.taken[lane] = show.now() + time;
            format!("decoders busy {lane} {time:?}")
        }
        27 => {
            let lane = dice.roll(2) as usize;
            show.theater.broken[lane] = 1;
            format!("a broken decoder {lane}")
        }
        28 => hire(show, Skill::bad(dice)),
        _ => hire(show, Skill::any(dice)),
    }
}

#[test]
fn after_any_trouble_everything_is_right_again() {
    for seed in seeds(1598..=1625) {
        let mut dice = Dice(0x517c_c1b7_2722_0a95 ^ seed);
        let mut show = Show::with(Manner::any(&mut dice), Skill::default());
        show.is_mixed = dice.roll(2) == 0;
        println!("{}", hire(&mut show, Skill::any(&mut dice)));
        show.has_sound = dice.roll(5) != 0;
        show.parts = parts(&mut dice);
        show.theater.dice = Dice(seed);
        show.theater.delay = [millis(5), millis(400)];
        show.theater.missing = vec!["vp9", "ac3"];
        // For the others, some devices have only one decoder.
        show.theater.choices = 1 + dice.roll(2) as u32;
        for _ in 0..30 {
            let since = show.now().since(START) / 1_000_000;
            let what = disturb(&mut show, &mut dice);
            println!("{since}: {what}");
            // Now and then nothing else happens for a while.
            let most = [500, 500, 500, 500, 500, 500, 4000, 9000][dice.roll(8) as usize];
            show.run(1 + dice.roll(most));
        }
        println!("Now nothing is wrong any more, and whoever was stuck is back after a while.");
        hire(&mut show, Skill::default());
        if let Some(eye) = show.theater.projector.decoder() {
            eye.skill = show.theater.skill.clone();
        }
        show.arrived = Time::MAX;
        show.theater.broken = [0; 2];
        show.refused.clear();
        show.theater.move_to(known(60));
        if !show.theater.screen().is_open() {
            show.theater.window(true);
        }
        show.rate = 1.;
        show.pause();
        show.seek(ms(80_000));
        show.play();
        show.run(14_000);
        show.check_all();
    }
}
