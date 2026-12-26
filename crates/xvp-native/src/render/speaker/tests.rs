use super::*;
use crate::{
    playback::{
        Format, Lane as Kind,
        testing::{Dice, format, packet},
    },
    render::testing::{Heard, MILLI, Manner, RATE, Room, Sink, Voice, millis, ms, seeds, time},
};
use std::sync::Arc;

const START: Instant = Instant::from_nanos(9_000_000_000);
const NEVER: Instant = Instant::from_nanos(i64::MAX);
/// Frames in a packet.
const SIZE: i64 = 170;
/// The last packet can be so much longer than its part.
const NEAR: Time = Time::from_millis(22);

/// Sound from a server, and whoever listens to it.
struct Bench {
    speaker: Speaker<Voice, Sink>,
    room: Room,
    now: Instant,
    /// How the next device is. None if there is none.
    manner: Option<Manner>,
    /// There is none before this moment.
    missing: Instant,
    opening: Vec<(Instant, Need)>,
    decoders: Vec<(Instant, Wish)>,
    /// How long it takes to open a device, and a decoder.
    device_takes: Duration,
    decoder_takes: Duration,
    /// If there are any, they decide each time how long that takes, and how good it is.
    dice: Option<Dice>,

    /// The parts in which there is sound, and how many channels they have.
    parts: Vec<(Range<i64>, u32)>,
    /// Where the next packet begins, and how many channels the last one had.
    at: i64,
    channels: u32,
    /// Nothing after this has arrived from the server, until that goes on.
    arrived: Time,
    flows: Instant,

    /// What the other half does.
    place: u32,
    turn: u32,
    rate: f64,
    clock: Clock,
    /// The clock from each moment on.
    history: Vec<(Instant, Clock)>,
    /// The viewer wants to play, and the player lets it.
    is_wanted: bool,
    is_playing: bool,
    /// The player waits for the server once there is less than this left. If it does not,
    /// playback just goes on.
    reserve: Option<Time>,
    /// The director tells it how long the sound takes, as soon as that is known.
    is_directed: bool,
    judge: Judge,
}

/// What was promised, and whether it is kept all the time.
struct Judge {
    /// Where the clock is, and since when. This was seen last at a moment.
    position: Time,
    moved: Instant,
    seen: Instant,
    /// It was known how long the way to the ear is.
    is_known: bool,
    /// Something outside is wrong, so that sound can be missing until this moment.
    trouble: Instant,
    /// What has another shape can be late until this one, because nobody knew of it before.
    hurry: Instant,
    /// The highest speed since the last start.
    rate: f64,
    /// From here on, every sample is heard once.
    from: Time,
    /// The last samples in their order, and the numbers of the two before them.
    heard: Vec<Heard>,
    before: Option<[i64; 2]>,
    /// Some of the samples before this one can be missing.
    whole: i64,
    /// The system lets no device play before this.
    awake: Instant,
    /// The devices that there are, and how many of them do not work.
    devices: Vec<Shape>,
    bad: usize,
    /// The channels for which there was a decoder last.
    decoder: u32,
    /// How often in a row it wanted to go on at once.
    spins: u32,
    verdict: Option<String>,
}

fn sound(channels: u32) -> Arc<Format> {
    let mut format = format(channels, Kind::Sound);
    Arc::make_mut(&mut format).track.channels = channels;
    format
}

impl Bench {
    /// One hour of sound.
    fn new(manner: Manner) -> Self {
        Self {
            speaker: Speaker::default(),
            room: Room::default(),
            now: START,
            manner: Some(manner),
            missing: START,
            opening: Vec::new(),
            decoders: Vec::new(),
            device_takes: millis(20),
            decoder_takes: millis(20),
            dice: None,
            parts: vec![(0..3_600_000, 2)],
            at: 0,
            channels: 0,
            arrived: Time::MAX,
            flows: NEVER,
            place: 0,
            turn: 0,
            rate: 1.,
            clock: Clock::default(),
            history: vec![(START, Clock::default())],
            is_wanted: false,
            is_playing: false,
            reserve: None,
            is_directed: false,
            judge: Judge {
                position: Time::ZERO,
                moved: START,
                seen: START,
                is_known: false,
                trouble: START,
                hurry: START,
                rate: 1.,
                from: Time::ZERO,
                heard: Vec::new(),
                before: Some([-32, 0]),
                whole: 0,
                awake: START,
                devices: Vec::new(),
                bad: 0,
                decoder: 0,
                spins: 0,
                verdict: None,
            },
        }
    }

    /// Hand out packets as the player does. This tells whether there were any.
    fn supply(&mut self) -> bool {
        let before = self.at;
        while self
            .speaker
            .lane
            .intake
            .is_hungry(self.speaker.clock.position(self.now))
        {
            let at = RATE.time(self.at);
            let part = self.parts.iter().find(|(part, _)| ms(part.end) > at);
            let Some((part, channels)) = part.cloned() else {
                self.speaker.take(Message::Dry { ended: true }, self.now);
                break;
            };
            // There can be a hole before it.
            let start = RATE.ceil(ms(part.start));
            let next = self.at.max(start);
            let at = RATE.time(next);
            if at > self.arrived {
                self.speaker.take(Message::Dry { ended: false }, self.now);
                break;
            }
            let duration = RATE.time(SIZE);
            let mut packet = packet(&sound(channels), at, duration, true);
            packet.fresh = next == start;
            packet.shown = at + duration > self.speaker.clock.position(self.now);
            self.at = next + SIZE;
            if channels != std::mem::replace(&mut self.channels, channels) {
                self.hurry();
            }
            self.speaker.take(Message::Packet(packet), self.now);
        }
        self.at != before
    }

    /// The player begins at another position.
    fn seek(&mut self, to: Time) {
        self.speaker.flush();
        // Everything is heard again.
        self.judge.from = to;
        self.jump(to);
        self.at = (RATE.floor(to) / SIZE - 1).max(0) * SIZE;
    }

    /// The same without taking anything back.
    fn jump(&mut self, to: Time) {
        if self.speaker.old.is_some() {
            // It is closed, with the last bit of its sound.
            self.excuse(1000);
        }
        self.speaker.place(to, self.now);
        self.place += 1;
        self.clock.stand(to);
        self.note();
        self.is_playing = false;
        let judge = &mut self.judge;
        judge.position = to;
        // What the mixer has is still heard.
        judge.from = judge.from.max(to);
        judge.heard.clear();
        let first = RATE.floor(judge.from);
        judge.before = Some([first - 32, first - 8]);
        judge.whole = 0;
    }

    fn cue(&mut self, ask: Ask) {
        if !matches!(ask, Ask::Rate(_)) {
            self.turn += 1;
        }
        let (place, turn) = (self.place, self.turn);
        self.speaker.cue(Cue { place, turn, ask }, self.now);
        let judge = &mut self.judge;
        judge.moved = self.now;
        // The device begins anew. What it should have played while something was wrong does
        // not come back.
        if !matches!(ask, Ask::Rate(_)) && self.now < judge.hurry.max(judge.trouble + millis(1000))
        {
            let given = self.speaker.first().map_or(0, |given| RATE.ceil(given));
            judge.whole = judge.whole.max(given);
            // Nor does anybody know how much of it was heard.
            judge.heard.clear();
            judge.before = None;
        }
        if let Ask::Start(at, rate) = ask
            && let Some(ahead) = self.speaker.first().map(|given| given - at)
            && ahead > ms(200)
            && self.speaker.latency().is_none()
        {
            // The pictures do not wait for sound that is so far away, and nobody knows how
            // late the device is.
            self.excuse(lasting(ahead, rate).as_millis() as u64 + 1000);
        }
    }

    fn play(&mut self) {
        self.is_wanted = true;
        if self.reserve.is_none() || self.has_enough() {
            let at = self.clock.position(self.now);
            self.clock.stand(at);
            self.note();
            self.is_playing = true;
            self.cue(Ask::Start(at, self.rate));
            self.judge.rate = self.rate;
        }
    }

    fn pause(&mut self) {
        self.is_wanted = false;
        self.stop(Time::ZERO);
    }

    /// Stop, but the display has pictures already that are so far ahead.
    fn stop(&mut self, ahead: Time) {
        let mut at = self.clock.position(self.now);
        if self.clock.when(at).is_some() {
            at += ahead;
            self.judge.position += ahead;
        }
        self.clock.stand(at);
        self.note();
        self.is_playing = false;
        self.cue(Ask::Stop(at));
    }

    /// The player goes on once this much has arrived.
    fn has_enough(&self) -> bool {
        self.position() <= self.limit(ms(2500))
    }

    /// The player stops before it has nothing left, and goes on once it has enough.
    fn hold(&mut self) {
        if self.is_directed {
            let latency = self.speaker.latency().map(|latency| latency + millis(100));
            self.reserve = Some(latency.map_or(ms(50), Time::from));
        }
        if self.is_playing && self.end().is_some_and(|end| self.position() >= end) {
            self.stop(Time::ZERO);
        } else if self.is_wanted && !self.is_playing && self.has_enough() {
            self.play();
        }
    }

    /// Where it stops.
    fn end(&self) -> Option<Time> {
        Some(self.limit(scaled(self.reserve?, self.rate.max(1.))))
    }

    /// The last position with so much sound ahead that has arrived.
    fn limit(&self, mut left: Time) -> Time {
        for (part, _) in self.parts.iter().rev() {
            let (start, end) = (ms(part.start), ms(part.end).min(self.arrived));
            if end - start >= left {
                return end - left;
            }
            left -= (end - start).max(Time::ZERO);
        }
        -left
    }

    /// The viewer wants another language. What the device has is still heard, and the new
    /// one begins where playback is.
    fn switch(&mut self) {
        let position = self.position();
        self.speaker.flush();
        self.at = RATE.floor(position) / SIZE * SIZE;
        self.judge.moved = self.now;
        // It can need another decoder, or come too late for a small device.
        self.excuse(2000);
    }

    /// More arrives from the server.
    fn arrive(&mut self) {
        let latency = self.manner.as_ref().map(|manner| manner.latency);
        let ahead = latency.unwrap_or_default() + millis(150);
        if self.is_playing && self.arrived < self.clock.position(self.now + ahead) {
            // The decoder holds some of it back, and the mixer needed it before that.
            self.excuse(1500);
        }
        (self.arrived, self.flows) = (Time::MAX, NEVER);
    }

    /// The server has a break. This much has arrived by then.
    fn dry(&mut self, until: Time, flows: Instant) {
        self.arrive();
        let until = until.max(RATE.time(self.at));
        // Nobody knows of a hole before something comes after it.
        let mut parts = self.parts.iter().rev();
        let part = parts.find(|(part, _)| ms(part.start) <= until);
        let end = part.map_or(until, |(part, _)| ms(part.end) + RATE.time(SIZE));
        self.arrived = until.min(end).max(RATE.time(self.at));
        self.flows = flows;
    }

    /// The system has something else to do, and no device plays.
    fn interrupt(&mut self, duration: Duration) {
        let next = self.speaker.next(self.now);
        let left = self
            .speaker
            .first()
            .map_or(Time::ZERO, |given| given - next);
        // If it has less, it runs out of it before anybody can know what has happened. If
        // not, the sound is only late until then.
        let more = match &self.manner {
            // One that never says anything is only looked at every few seconds.
            Some(manner) if manner.is_mute => 8000,
            _ if lasting(left, self.rate) > duration + millis(20) => 500,
            _ => 1500,
        };
        self.excuse(duration.as_millis() as u64 + more);
        self.judge.awake = self.judge.awake.max(self.now) + duration;
        for track in self.room.tracks() {
            track.borrow_mut().interrupt(duration);
        }
    }

    fn turn_to(&mut self, rate: f64) {
        let is_unsure = |playing: Playing| !playing.is_measured || playing.doubt.is_some();
        let is_on_its_way = self.clock.lines().0.count() > 1;
        if matches!(self.speaker.phase, Phase::Sounding(playing) if is_unsure(playing) || is_on_its_way)
        {
            // Until it plays at that speed, nobody knows where it is.
            self.excuse(1000);
        }
        if self.now < self.judge.trouble && rate < self.rate {
            // What is late is even later at this speed.
            let left = self.judge.trouble.since(self.now) as f64 * self.rate / rate;
            self.excuse(left as u64 / 1_000_000 + 1000);
        }
        if rate > self.rate {
            self.hurry();
            if matches!(self.speaker.phase, Phase::Along) || self.speaker.is_flushed {
                // The sound that is to come is needed sooner now.
                self.excuse(1500);
            }
        }
        self.rate = rate;
        self.judge.rate = self.judge.rate.max(rate);
        self.cue(Ask::Rate(rate));
    }

    fn note(&mut self) {
        self.history.push((self.now, self.clock.clone()));
    }

    /// When something is open that somebody asks for now, and that usually takes so long.
    fn opens(&mut self, usual: Duration) -> Instant {
        let dice = self.dice.as_mut();
        self.now + dice.map_or(usual, |dice| millis(5 + dice.roll(396)))
    }

    /// Go on with everything around the speaker. This is what the mixer took by then.
    fn advance(&mut self) -> Vec<Heard> {
        let now = self.now;
        let before = std::mem::take(&mut self.room.heard);
        self.room.advance(now);
        let new = std::mem::replace(&mut self.room.heard, before);
        if let Some(first) = new.first() {
            // Another device can be heard earlier.
            let heard = &mut self.room.heard;
            let from = heard.partition_point(|heard| heard.at <= first.at);
            heard.extend(&new);
            heard[from..].sort_by_key(|heard| heard.at);
        }
        let is_due = |(at, _): &mut (Instant, Need)| *at <= now;
        let due: Vec<_> = self.opening.extract_if(.., is_due).collect();
        for (_, need) in due {
            let mut manner = self.manner.clone().filter(|_| now >= self.missing);
            if let (Some(manner), Some(dice)) = (&mut manner, &mut self.dice) {
                manner.is_stuck = dice.roll(20) == 0;
                self.judge.bad += usize::from(manner.is_stuck);
            }
            if manner.is_some() {
                self.judge.devices.push(need.shape);
            } else {
                self.judge.moved = now;
            }
            let device = manner.map(|manner| {
                let promise = manner.promise;
                (self.room.open(need.shape, manner, now), promise)
            });
            self.speaker.installed(need.number, device, now);
            self.judge_devices(None);
        }
        let is_due = |(at, _): &mut (Instant, Wish)| *at <= now;
        for (_, wish) in self.decoders.extract_if(.., is_due) {
            let mut voice = Voice::default();
            if let Some(dice) = &mut self.dice {
                voice.delay = dice.roll(4) as usize;
            }
            self.speaker.opened(wish.number, Ok(voice), now);
        }
        if now >= self.flows {
            self.arrive();
        }
        new
    }

    fn work(&mut self) {
        let heard = self.advance();
        let now = self.now;
        self.hold();
        self.supply();
        self.speaker.work(now);
        while self.supply() {
            self.speaker.work(now);
        }
        let need = self.speaker.need();
        self.judge_devices(need);
        if let Some(need) = need {
            let at = self.opens(self.device_takes);
            self.opening.push((at, need));
        }
        if let Some(wish) = self.speaker.wish() {
            let channels = wish.packet.format.track.channels;
            if channels == std::mem::replace(&mut self.judge.decoder, channels) {
                self.wrong("there is such a decoder already".into());
            }
            let at = self.opens(self.decoder_takes);
            self.decoders.push((at, wish));
        }
        while let Some(word) = self.speaker.word() {
            if word.turn == self.turn {
                self.clock.take(word.clock, now);
                self.note();
            }
        }
        self.judge_time();
        self.judge_sound(&heard);
    }

    fn run(&mut self, milliseconds: u64) {
        let end = self.now + millis(milliseconds);
        loop {
            self.work();
            if self.now >= end {
                return;
            }
            let opening = self.opening.iter().map(|(at, _)| *at);
            let decoders = self.decoders.iter().map(|(at, _)| *at);
            let hold = self.end().filter(|_| self.is_playing);
            let hold = hold.and_then(|end| self.clock.when(end));
            let others = [self.speaker.deadline(self.now), hold, Some(self.flows)];
            let all = opening.chain(decoders).chain(others.into_iter().flatten());
            let next = all.min().unwrap_or(end).min(end);
            // Nothing can happen without any time going by.
            self.now = next.max(self.now.shifted(100_000));
        }
    }

    /// Go on until playback is here, but not for ever.
    fn run_to(&mut self, position: Time) {
        let end = self.now + millis(20_000);
        while self.position() < position && self.now < end {
            self.run(5);
        }
    }

    /// How long the clock stood from a moment on, in milliseconds.
    fn stood(&self, from: Instant) -> u64 {
        let at = self.position_at(from);
        let passed = self.now.since(from).unsigned_abs() / 1_000_000;
        let mut all = 0..passed;
        let moves = all.find(|passed| self.position_at(from + millis(*passed)) > at);
        moves.unwrap_or(passed)
    }

    // Whether all is as it was promised.

    fn wrong(&mut self, what: String) {
        let since = self.now.since(START) / 1_000_000;
        let what = format!("{since}: {what}");
        self.judge.verdict.get_or_insert(what);
    }

    /// Something outside is wrong. Nobody can hear everything for so long.
    fn excuse(&mut self, milliseconds: u64) {
        let until = self.now + millis(milliseconds);
        self.judge.trouble = self.judge.trouble.max(until);
    }

    /// The next decoder and the next device can take longer to open than there is time until
    /// they are needed.
    fn hurry(&mut self) {
        let latency = self.manner.as_ref().map(|manner| manner.latency);
        self.judge.hurry = self.now + latency.unwrap_or_default() + millis(1000);
    }

    /// Whether the sound that comes after this time can be late.
    fn is_late(&self, last: Time, now: Instant) -> bool {
        let mut parts = self.parts.iter();
        now < self.judge.hurry && parts.any(|(part, _)| ms(part.end).is_near(last, NEAR))
    }

    /// How far the device can play that has the sound of this time.
    fn reach(&self, time: Time) -> Time {
        let rest = self.parts.iter();
        let mut rest = rest.skip_while(|(part, _)| ms(part.end) + NEAR < time);
        let Some((part, channels)) = rest.next() else {
            return time;
        };
        let same = rest.take_while(|(_, others)| others == channels);
        ms(same.last().map_or(part.end, |(part, _)| part.end))
    }

    /// The clock never stands for long, never goes back and never jumps ahead.
    fn judge_time(&mut self) {
        let (now, position) = (self.now, self.position());
        if position < self.judge.position {
            self.wrong(format!("back to {position:?}"));
        }
        let passed = now.since(std::mem::replace(&mut self.judge.seen, now));
        let passed = Time::from(Duration::from_nanos(passed.unsigned_abs()));
        let is_known = self.speaker.latency().is_some();
        let is_known = std::mem::replace(&mut self.judge.is_known, is_known);
        // It can be faster for a moment to get to the sound.
        let most = scaled(passed + passed.half() + TINY + ms(1), self.judge.rate);
        let far = position - self.judge.position;
        if far > most && is_known && now >= self.judge.trouble {
            self.wrong(format!("a jump of {far:?} to {position:?}"));
        }
        if position > self.judge.position || !self.is_playing {
            (self.judge.position, self.judge.moved) = (position, now);
        }
        if now > self.judge.moved + millis(2000) {
            self.wrong("the clock stands".into());
        }
        let is_late = self.speaker.deadline(now).is_some_and(|at| at <= now);
        self.judge.spins = if is_late { self.judge.spins + 1 } else { 0 };
        if self.judge.spins > 20 {
            self.wrong("it works for nothing".into());
        }
    }

    /// There is one device for the sound on the tape and one for what comes next. None is
    /// opened twice, and none is closed too early.
    fn judge_devices(&mut self, need: Option<Need>) {
        let tape = self.speaker.sound.tape().map(|tape| tape.shape());
        let next = self.speaker.next_shape();
        let is_known = self.speaker.block.is_some() || self.speaker.lane.intake.is_done();
        let [device, spare] = [&self.speaker.device, &self.speaker.spare];
        let [device, spare] = [device, spare].map(|open| open.as_ref().map(|open| open.shape));
        let old = self.speaker.old.as_ref().map(|(open, _)| open.shape);
        if let Some(Need { shape, .. }) = need {
            let is_wanted = [tape, next].contains(&Some(shape));
            let is_there = [device, spare].contains(&Some(shape));
            if !is_wanted || is_there || !self.opening.is_empty() {
                self.wrong(format!("nobody needs a device for {}", shape.channels));
            }
        }
        let new = [device, spare].into_iter().flatten().collect();
        for shape in std::mem::replace(&mut self.judge.devices, new) {
            // As long as nobody knows what comes next, it can be for that.
            let is_wanted = [tape, next].contains(&Some(shape)) || (!is_known && spare.is_none());
            if !is_wanted || [device, spare, old].contains(&Some(shape)) {
                continue;
            }
            // One that does nothing for too long is given up, whoever is to blame.
            if self.judge.bad == 0 && self.now > self.judge.awake {
                self.wrong(format!(
                    "the device for {} is closed too early",
                    shape.channels
                ));
            }
            self.judge.bad = self.judge.bad.saturating_sub(1);
        }
    }

    /// Each sample is heard once.
    fn judge_sound(&mut self, new: &[Heard]) {
        let position = self.position();
        let tracks = self.room.tracks();
        let is_bad = |track: &std::cell::RefCell<crate::render::testing::Track>| {
            let track = track.borrow();
            track.is_dead || track.manner.is_stuck
        };
        for heard in new.iter().filter(|heard| heard.frame > 0) {
            let judge = &mut self.judge;
            let place = judge
                .heard
                .partition_point(|other| other.frame <= heard.frame);
            judge.heard.insert(place, *heard);
            judge.from = judge.from.max(RATE.time(heard.frame));
        }
        // After some that do not work, it takes a while until the next one is opened. That
        // gets everything again.
        if tracks.iter().any(|track| is_bad(track)) || self.speaker.pause.is_some() {
            self.excuse(1500);
            self.judge.from = position;
        }
        // Nobody waits for a device that still has to forget something once playback goes on.
        let device = self.speaker.device.as_ref();
        if device.is_some_and(|open| open.busy.is_some())
            && matches!(self.speaker.phase, Phase::Along)
        {
            self.excuse(500);
        }
        if self.now < self.judge.trouble {
            let is_playing = matches!(self.speaker.phase, Phase::Sounding(_));
            let until = self.speaker.until();
            let is_silent = !is_playing || until < position;
            let is_late = self.now < self.judge.hurry && is_silent;
            if is_late || self.speaker.old.is_some() {
                // Do not begin to judge between two devices.
                self.excuse(500);
            }
            // What a device has lost does not come back, and what it has can have holes. If
            // it has silence already, the sound that comes for that time is left out.
            let next = self.speaker.lane.intake.front();
            let fed = next.map_or(RATE.time(self.at), |packet| packet.present);
            let given = self.speaker.first().unwrap_or(position);
            let given = given.min(until.max(fed.min(self.reach(until))));
            let judge = &mut self.judge;
            judge.from = judge.from.max(position);
            judge.whole = judge.whole.max(RATE.ceil(given));
            judge.heard.clear();
            judge.before = None;
            return;
        }
        // The last ones can still come from two devices at the same time.
        let last = self.judge.heard.iter().map(|heard| heard.at).max();
        let last = last.map_or(START, |last| last - millis(100));
        while self
            .judge
            .heard
            .first()
            .is_some_and(|heard| heard.at < last)
        {
            let Heard { at, frame } = self.judge.heard.remove(0);
            let next = i64::from(frame);
            let before = self.judge.before;
            let first = before.map_or(next - 160, |[_, last]| last).min(next - 1);
            self.judge.before = Some([first, next]);
            let Some([first, last]) = before else {
                continue;
            };
            // The time of a packet can be off by 2 ms.
            if next + 2 * MILLI as i64 <= last || next - first <= MILLI as i64 {
                self.wrong(format!("{last} is heard twice, with {next}"));
            }
            let last = last.max(self.judge.whole);
            let is_hole = |(part, _): &(Range<i64>, u32)| {
                let (from, to) = (RATE.time(last) + ms(2), RATE.time(next) - ms(2));
                ms(part.end) <= from || ms(part.start) >= to
            };
            // So many samples are missing between the two.
            let missing = next - last - 1;
            let is_gap = missing > 2 * MILLI as i64 && !self.parts.iter().all(is_hole);
            if is_gap && !self.is_late(RATE.time(last), at) {
                self.wrong(format!("nothing is heard between {last} and {next}"));
            }
        }
        // It comes with the clock.
        let mut begun = self.parts.iter().rev();
        let part = begun.find(|(part, _)| ms(part.start) < position);
        let due = part.map_or(Time::ZERO, |(part, _)| position.min(ms(part.end)));
        let from = self.judge.from.max(RATE.time(self.judge.whole));
        let is_missing = due - from > scaled(ms(40), self.judge.rate.max(1.));
        if is_missing && !self.is_late(from, self.now) {
            self.wrong(format!("nothing is heard at {position:?}"));
        }
    }

    fn position(&self) -> Time {
        self.clock.position(self.now)
    }

    /// Where playback was at a moment.
    fn position_at(&self, at: Instant) -> Time {
        let next = self.history.partition_point(|(from, _)| *from <= at);
        self.history[next.max(1) - 1].1.position(at)
    }

    /// How far the sound was from the clock at most, between two moments.
    fn worst(&self, from: Instant, to: Instant) -> Time {
        let sounds = self.sounds(from, to);
        let off = sounds.map(|heard| {
            let time = time(heard.frame).unwrap();
            let off = time - self.position_at(heard.at);
            off.max(-off)
        });
        off.max().unwrap_or(Time::ZERO)
    }

    /// What was heard that is not silent, between two moments.
    fn sounds(&self, from: Instant, to: Instant) -> impl Iterator<Item = Heard> {
        let to = to.min(self.now);
        let is_between = move |heard: &Heard| heard.at >= from && heard.at < to;
        let heard = self.room.heard.iter().copied();
        heard.filter(move |heard| heard.frame > 0 && is_between(heard))
    }

    /// The parts of the sound that were heard in a row, in milliseconds.
    fn heard(&self) -> Vec<(i64, i64)> {
        let mut parts: Vec<(i64, i64)> = Vec::new();
        for heard in self.sounds(START, self.now) {
            let at = i64::from(heard.frame) / MILLI as i64;
            match parts.last_mut() {
                Some((_, end)) if (0..=2).contains(&(at - *end)) => *end = at,
                _ => parts.push((at, at)),
            }
        }
        parts
    }
}

/// It has been told how long it takes, and that is right.
fn known(latency: u64) -> Manner {
    let mut manner = Manner {
        latency: millis(latency),
        ..Manner::default()
    };
    manner.promise.known = Some(millis(latency + 10));
    manner
}

#[test]
fn sound_is_heard_when_the_clock_says_so() {
    for latency in [5, 40, 300] {
        let mut bench = Bench::new(known(latency));
        bench.seek(ms(5000));
        bench.run(100);
        assert_eq!(bench.position(), ms(5000));
        bench.play();
        bench.run(5000);
        let worst = bench.worst(START, bench.now);
        assert!(worst <= ms(12), "{latency}: {worst:?}");
        let heard = bench.heard();
        assert_eq!((heard.len(), heard[0].0), (1, 5000), "{latency}: {heard:?}");
        // It begins as soon as the first sound can be heard.
        let began = bench.sounds(START, bench.now).next().unwrap().at;
        let wait = began.since(START) / 1_000_000 - 100;
        assert!(
            (latency as i64..latency as i64 + 25).contains(&wait),
            "{wait}"
        );
        assert_eq!(bench.room.count, 1);
    }
}

#[test]
fn a_device_that_nobody_knows_is_measured_before_playback_begins() {
    // Better or worse than expected.
    for latency in [10, 60, 140, 300] {
        let mut manner = known(latency);
        manner.promise.known = None;
        let mut bench = Bench::new(manner);
        bench.seek(ms(5000));
        bench.play();
        bench.run(3000);
        // The clock begins when that is heard, and not much later.
        let settled = bench.history.iter().rev();
        let began = settled.take_while(|(_, clock)| clock.is_running()).last();
        let first = bench.sounds(START, bench.now).next().unwrap();
        assert_eq!(time(first.frame), Some(ms(5000)));
        let wait = began.unwrap().0.since(first.at) / 1_000_000;
        assert!((0..=60).contains(&wait), "{latency}: {wait}");
        let worst = bench.worst(first.at + millis(60), bench.now);
        assert!(worst <= ms(45), "{latency}: {worst:?}");
        let worst = bench.worst(first.at + millis(700), bench.now);
        assert!(worst <= ms(3), "{latency}: {worst:?}");
        // The next start is right from the beginning.
        let measured = bench.speaker.latency().unwrap();
        assert!(measured.abs_diff(millis(latency + 10)) <= millis(12));
        bench.seek(ms(60_000));
        bench.play();
        let from = bench.now;
        bench.run(1000);
        // What was on its way is still heard.
        let worst = bench.worst(from + millis(latency + 20), bench.now);
        assert!(worst <= ms(22), "{latency}: {worst:?}");
    }
}

#[test]
fn pictures_go_evenly_even_if_the_sound_is_not_where_it_was_the_last_time() {
    for off in [-80, -25, 25, 80] {
        let mut manner = known(100);
        manner.promise.known = Some(millis(110_u64.saturating_add_signed(off)));
        let mut bench = Bench::new(manner);
        bench.play();
        bench.run(3000);
        let began = bench.history.iter().find(|(_, clock)| clock.is_running());
        let began = began.unwrap().1.line().from;
        for step in 0..120 {
            let from = began + millis(step * 20);
            let passed = bench.position_at(from + millis(20)) - bench.position_at(from);
            let passed = passed.as_seconds() * 50.;
            assert!((0.83..1.17).contains(&passed), "{off} {step}: {passed}");
        }
        let worst = bench.worst(began + millis(800), bench.now);
        assert!(worst <= ms(3), "{off}: {worst:?}");
        // The next time, everybody knows better.
        let latency = bench.speaker.latency().unwrap();
        assert!(latency.abs_diff(millis(110)) <= millis(12), "{latency:?}");
    }
}

#[test]
fn the_first_pictures_of_a_film_are_not_left_out() {
    // Nobody knows the device, and it is much faster or slower than anybody would guess.
    for latency in [0, 15, 90, 170, 400] {
        let mut manner = known(latency);
        manner.promise = Latency {
            guess: millis(200),
            known: None,
        };
        let mut bench = Bench::new(manner);
        bench.play();
        bench.run(3000);
        let first = bench.sounds(START, bench.now).next().unwrap().at;
        let from = first.since(START) / 1_000_000 - 100;
        for step in 0..250 {
            let at = START + millis((from + step * 10) as u64);
            let passed = bench.position_at(at + millis(10)) - bench.position_at(at);
            assert!(passed <= ms(14), "{latency} {step}: {passed:?}");
        }
        assert!(bench.worst(first + millis(700), bench.now) <= ms(3));
    }
}

#[test]
fn a_pause_neither_repeats_nor_loses_anything() {
    for latency in [20, 200] {
        let mut bench = Bench::new(known(latency));
        bench.play();
        for pause in [3, 40, 777, 1003, 5000] {
            bench.run(1200 + pause);
            bench.pause();
            let stood = bench.position();
            bench.run(pause);
            assert_eq!(bench.position(), stood);
            bench.play();
            // Playback goes on at once, however long it takes until something is heard.
            bench.run(100);
            let passed = bench.position() - stood;
            assert!(passed.is_near(ms(100), ms(25)), "{latency}: {passed:?}");
        }
        bench.run(1000);
        let heard = bench.heard();
        assert_eq!((heard.len(), heard[0].0), (1, 0), "{latency}: {heard:?}");
        assert!(bench.worst(START, bench.now) < ms(200 + 30));
        assert!(bench.worst(bench.now - millis(500), bench.now) <= ms(3));
    }
}

#[test]
fn a_pause_right_after_the_start_loses_nothing() {
    let mut bench = Bench::new(known(200));
    bench.seek(ms(5000));
    bench.play();
    bench.run(70);
    for _ in 0..5 {
        bench.pause();
        bench.run(400);
        bench.play();
        bench.run(5);
    }
    bench.run(2000);
    let heard = bench.heard();
    assert_eq!((heard.len(), heard[0].0), (1, 5000), "{heard:?}");
    assert!(bench.worst(bench.now - millis(500), bench.now) <= ms(3));
}

#[test]
fn a_change_of_speed_is_heard_when_the_clock_says_so() {
    let mut bench = Bench::new(known(200));
    bench.play();
    bench.run(1000);
    // The viewer turns it up step by step, and faster than anybody can hear.
    for rate in [1.25, 1.5, 2., 3., 4., 0.5, 0.25, 1.] {
        bench.turn_to(rate);
        bench.run(40);
    }
    bench.run(1000);
    let from = bench.now;
    for rate in [2., 0.5, 4., 0.25, 1.] {
        bench.turn_to(rate);
        bench.run(3000);
        // What is behind the last one counts at the new speed.
        assert_eq!(bench.clock.line().rate, rate);
    }
    let worst = bench.worst(from, bench.now);
    assert!(worst <= ms(60), "{worst:?}");
    assert_eq!(bench.heard().len(), 1);
    assert!(bench.worst(bench.now - millis(1500), bench.now) <= ms(3));
    // It can also change while nothing plays.
    bench.pause();
    bench.run(100);
    bench.turn_to(2.);
    bench.run(100);
    bench.play();
    bench.run(2000);
    assert!(bench.worst(bench.now - millis(500), bench.now) <= ms(5));
}

#[test]
fn a_device_that_cannot_play_as_fast_is_silent_for_that_time() {
    let mut bench = Bench::new(Manner {
        limit: 2.,
        ..known(60)
    });
    bench.play();
    bench.run(1000);
    bench.turn_to(4.);
    let (from, at) = (bench.now, bench.position());
    bench.run(1000);
    assert!((bench.position() - at).is_near(ms(4000), ms(5)));
    assert_eq!(bench.sounds(from + millis(100), bench.now).count(), 0);
    bench.turn_to(1.);
    bench.run(1000);
    let last = bench.now - millis(500);
    assert!(bench.sounds(last, bench.now).count() > 400);
    assert!(bench.worst(last, bench.now) <= ms(3));
}

#[test]
fn the_clock_goes_with_a_device_that_counts_too_fast() {
    for drift in [-300, 300] {
        let mut bench = Bench::new(Manner { drift, ..known(60) });
        bench.rate = 1.05;
        bench.play();
        bench.run(120_000);
        let worst = bench.worst(START + millis(1000), bench.now);
        assert!(worst <= ms(5), "{drift}: {worst:?}");
        assert_eq!(bench.heard().len(), 1);
    }
}

/// Those of emulators are.
#[test]
fn a_device_can_be_much_slower_or_faster_than_it_should_be() {
    for drift in [-70_000, 60_000] {
        for rate in [1., 1.5] {
            let mut bench = Bench::new(Manner { drift, ..known(60) });
            bench.rate = rate;
            bench.play();
            bench.run(20_000);
            // It takes a moment to notice that, and nobody sees how. Then the pictures go as
            // evenly as ever.
            let real = rate * (1. + drift as f64 / 1e6);
            for step in 20..1980 {
                let from = START + millis(step * 10);
                let passed = bench.position_at(from + millis(100)) - bench.position_at(from);
                let passed = passed.as_seconds() * 10. / real;
                let most = if step < 220 { 0.2 } else { 0.02 };
                let is_even = (passed - 1.).abs() < most;
                assert!(is_even, "{drift} {rate} {step}: {passed}");
            }
            let worst = bench.worst(START + millis(1500), bench.now);
            assert!(worst <= scaled(ms(40), rate), "{drift} {rate}: {worst:?}");
            assert_eq!(bench.heard().len(), 1);
            // It is as far away as before, and the next start is right from the beginning.
            let latency = bench.speaker.latency().unwrap();
            assert!(latency.abs_diff(millis(70)) <= millis(20), "{latency:?}");
            bench.seek(ms(60_000));
            bench.play();
            let from = bench.now + millis(200);
            bench.run(3000);
            let worst = bench.worst(from, bench.now);
            assert!(worst <= ms(30), "{drift} {rate}: {worst:?}");
        }
    }
}

#[test]
fn a_device_that_was_interrupted_is_not_further_away_than_before() {
    let mut bench = Bench::new(known(60));
    bench.play();
    bench.run(2000);
    let before = bench.speaker.latency().unwrap();
    for lost in [60, 200, 330] {
        let at = bench.position();
        bench.room.tracks()[0].borrow_mut().interrupt(millis(lost));
        bench.run(1500);
        // The pictures wait for it.
        let passed = bench.position() - at;
        assert!(passed.is_near(ms(1500 - lost as i64), ms(15)), "{passed:?}");
        let latency = bench.speaker.latency().unwrap();
        assert!(latency.abs_diff(before) <= millis(20), "{latency:?}");
    }
    assert_eq!((bench.heard().len(), bench.room.count), (1, 1));
    bench.seek(ms(60_000));
    bench.play();
    let from = bench.now + millis(80);
    bench.run(1000);
    let worst = bench.worst(from, bench.now);
    assert!(worst <= ms(12), "{worst:?}");
}

#[test]
fn a_lie_at_the_beginning_is_not_believed_for_long() {
    let mut manner = known(300);
    manner.promise.known = Some(millis(110));
    let mut bench = Bench::new(manner);
    bench.play();
    bench.run(100);
    // Its first word says what everybody expects, and that is wrong by 200 ms.
    bench.room.tracks()[0].borrow_mut().lies.push_back(1600);
    bench.run(3000);
    let latency = bench.speaker.latency().unwrap();
    assert!(latency.abs_diff(millis(300)) <= millis(25), "{latency:?}");
    let worst = bench.worst(START + millis(1600), bench.now);
    assert!(worst <= ms(5), "{worst:?}");
    // It never ran empty.
    assert_eq!((bench.heard().len(), bench.room.count), (1, 1));
}

#[test]
fn sound_goes_on_after_it_was_sent_somewhere_else() {
    let mut bench = Bench::new(known(60));
    bench.play();
    bench.run(2000);
    let (at, moved) = (bench.position(), bench.now);
    // The system throws away what the device had, and nobody hears it.
    bench.room.tracks()[0].borrow_mut().move_to(millis(200));
    bench.run(5);
    let latency = Latency {
        guess: millis(200),
        known: None,
    };
    bench.speaker.rerouted(latency, bench.now);
    bench.run(3000);
    // Pictures have never stopped.
    assert!((bench.position() - at).is_near(ms(3005), ms(30)));
    let back = bench
        .sounds(moved + millis(1), bench.now)
        .next()
        .unwrap()
        .at;
    assert!(back.since(moved) < 320_000_000);
    assert!(bench.worst(back + millis(100), bench.now) <= ms(5));
    assert_eq!(bench.room.count, 1);
}

#[test]
fn a_dead_device_is_replaced() {
    let mut bench = Bench::new(known(60));
    bench.play();
    bench.run(2000);
    let (at, died) = (bench.position(), bench.now);
    bench.room.tracks()[0].borrow_mut().is_dead = true;
    bench.run(3000);
    assert!((bench.position() - at).is_near(ms(3000), ms(30)));
    assert_eq!(bench.room.count, 2);
    let sounds = bench.sounds(died + millis(300), bench.now);
    assert!(sounds.count() > 1000);
    assert!(bench.worst(died + millis(500), bench.now) <= ms(5));
}

#[test]
fn a_film_plays_without_any_device_that_works() {
    for manner in [
        None,
        Some(Manner {
            is_stuck: true,
            ..known(60)
        }),
    ] {
        let is_there = manner.is_some();
        let mut bench = Bench::new(known(60));
        bench.manner = manner;
        bench.play();
        bench.run(5000);
        assert!(bench.clock.is_running());
        assert!(bench.position() > ms(900), "{:?}", bench.position());
        bench.run(5000);
        // They come less and less often.
        assert!(bench.room.count <= if is_there { 8 } else { 0 });
        bench.run(60_000);
        assert!(bench.room.count <= if is_there { 11 } else { 0 });
        // It is not forgotten.
        bench.pause();
        bench.manner = Some(known(60));
        bench.play();
        let from = bench.now;
        bench.run(1000);
        assert!(bench.sounds(from, bench.now).count() > 700);
        assert!(bench.worst(from + millis(100), bench.now) <= ms(12));
    }
}

#[test]
fn a_device_that_says_nothing_is_heard_at_the_right_time() {
    let mut manner = known(60);
    manner.is_mute = true;
    manner.drift = 200;
    let mut bench = Bench::new(manner);
    bench.play();
    bench.run(120_000);
    let worst = bench.worst(START, bench.now);
    assert!(worst <= ms(25), "{worst:?}");
    assert_eq!((bench.heard().len(), bench.room.count), (1, 1));
}

#[test]
fn one_wrong_word_counts_for_nothing() {
    let mut bench = Bench::new(known(60));
    bench.play();
    for lies in [vec![8_000], vec![-3_000], vec![1_500, -1_500]] {
        bench.run(2000);
        bench.room.tracks()[0].borrow_mut().lies.extend(lies);
    }
    bench.run(2000);
    assert!(bench.worst(START + millis(200), bench.now) <= ms(5));
    let position = bench.position();
    // But if it stays with it, something has changed.
    let lies = vec![-800; 100];
    bench.room.tracks()[0].borrow_mut().lies.extend(lies);
    bench.run(1000);
    assert!((bench.position() - position).is_near(ms(900), ms(5)));
}

#[test]
fn a_device_that_needs_time_to_forget_loses_nothing() {
    let mut bench = Bench::new(Manner {
        pause: millis(45),
        ..known(60)
    });
    bench.play();
    bench.run(1000);
    bench.seek(ms(9000));
    bench.play();
    let from = bench.now;
    bench.run(1000);
    let first = bench.sounds(from + millis(81), bench.now).next().unwrap();
    assert_eq!(time(first.frame), Some(ms(9000)));
    assert!(bench.worst(first.at, bench.now) <= ms(12));
}

#[test]
fn a_device_that_ran_empty_goes_on_where_playback_is() {
    let mut bench = Bench::new(known(60));
    bench.play();
    bench.run(2000);
    // Something held up this half for longer than the device had sound.
    let at = bench.position();
    bench.now = bench.now + millis(1300);
    let back = bench.now;
    bench.run(1000);
    assert!((bench.position() - at).is_near(ms(2300), ms(15)));
    let sounds = bench.sounds(back + millis(120), bench.now);
    assert!(sounds.count() > 700);
    assert!(bench.worst(back + millis(120), bench.now) <= ms(12));
}

#[test]
fn sound_can_begin_late_end_early_and_have_holes() {
    let mut bench = Bench::new(known(60));
    bench.parts = vec![(8000..9000, 2), (12_000..12_080, 2), (12_500..20_000, 2)];
    bench.play();
    // Nobody waits for it.
    bench.run(200);
    let began = bench.position();
    assert!(began > ms(50));
    bench.run(21_000);
    let heard = bench.heard();
    let wanted = [(8000, 9000), (12_000, 12_080), (12_500, 20_000)];
    assert_eq!(heard.len(), 3, "{heard:?}");
    for (heard, wanted) in heard.iter().zip(wanted) {
        assert!((heard.0 - wanted.0).abs() <= 1, "{heard:?} {wanted:?}");
        assert!((heard.1 - wanted.1).abs() <= 25, "{heard:?} {wanted:?}");
    }
    assert!(bench.worst(START, bench.now) <= ms(12));
    // The clock went on alone, and the device is not needed any more. So there is nothing
    // to do but to look at the time.
    let position = bench.position();
    assert!(
        (position - began).is_near(ms(21_000), ms(2)),
        "{position:?}"
    );
    let next = bench.speaker.deadline(bench.now);
    assert_eq!(next, Some(bench.now + BEAT));
    bench.pause();
    bench.run(10);
    bench.play();
    bench.run(1000);
    assert!((bench.position() - position).is_near(ms(1000), ms(1)));
    // From the start again.
    bench.seek(ms(8500));
    bench.play();
    bench.run(300);
    assert!(bench.worst(bench.now - millis(200), bench.now) <= ms(12));
    assert_eq!(bench.room.count, 1);
}

#[test]
fn sound_that_comes_too_late_is_left_out() {
    let mut bench = Bench::new(known(60));
    bench.arrived = ms(3000);
    bench.play();
    bench.run(200);
    let began = bench.position();
    bench.run(3800);
    // The server had a break of a second, but the player did not stop.
    bench.arrived = Time::MAX;
    let from = bench.now;
    bench.run(2000);
    let sounds = bench.sounds(from + millis(100), bench.now);
    assert!(sounds.count() > 1500);
    assert!(bench.worst(START, bench.now) <= ms(12));
    assert!((bench.position() - began).is_near(ms(5800), ms(5)));
}

#[test]
fn another_language_takes_over_without_a_gap() {
    let mut bench = Bench::new(known(200));
    bench.play();
    bench.run(2000);
    let (at, from) = (bench.position(), bench.now);
    // The player takes the packets back, and begins with the current position.
    bench.speaker.flush();
    bench.at = RATE.floor(at) / SIZE * SIZE;
    bench.run(2000);
    assert_eq!(bench.heard().len(), 1);
    assert!(bench.worst(from, bench.now) <= ms(3));
}

#[test]
fn a_recording_with_more_channels_follows_without_a_gap() {
    for latency in [40, 250] {
        let mut bench = Bench::new(known(latency));
        bench.parts = vec![(0..3000, 2), (3000..9000, 6)];
        bench.play();
        bench.run(5000);
        assert_eq!(bench.room.count, 2);
        let mut heard: Vec<_> = bench.sounds(START, bench.now).collect();
        heard.sort_by_key(|heard| heard.frame);
        let is_whole = |pair: &[Heard]| pair[1].frame - pair[0].frame <= 2 * MILLI as u32;
        assert!(heard.windows(2).all(is_whole), "{latency}: {heard:?}");
        // A device begins with the next round of the mixer. So the two of them can be heard
        // together, but not for longer than that.
        let all = (heard[heard.len() - 1].frame - heard[0].frame) as usize / MILLI;
        assert!(heard.len() <= all + 22, "{latency}: {}", heard.len() - all);
        let worst = bench.worst(START, bench.now);
        assert!(worst <= ms(25), "{latency}: {worst:?}");
        assert!(bench.worst(bench.now - millis(500), bench.now) <= ms(3));
        // Only one of them is left.
        assert_eq!(bench.room.tracks().len(), 1);
    }
}

/// Two channels until this moment, and six after it.
fn changing(latency: u64, at: i64) -> Bench {
    let mut bench = Bench::new(known(latency));
    bench.parts = vec![(0..at, 2), (at..at + 60_000, 6)];
    bench
}

/// Nobody knows how long it takes.
fn unknown(latency: u64) -> Manner {
    let mut manner = known(latency);
    manner.promise.known = None;
    manner
}

/// How long it takes to open a decoder, and a device.
const SLOW: [(u64, u64); 6] = [
    (5, 60),
    (20, 20),
    (20, 150),
    (150, 20),
    (5, 400),
    (400, 400),
];

fn slow(bench: &mut Bench, (decoder, device): (u64, u64)) {
    bench.decoder_takes = millis(decoder);
    bench.device_takes = millis(device);
}

#[test]
fn a_start_right_before_another_shape_does_not_wait_for_more_of_this_one() {
    for (decoder, device) in SLOW {
        let mut bench = changing(60, 3000);
        slow(&mut bench, (decoder, device));
        bench.play();
        bench.run(1500);
        bench.seek(ms(2970));
        bench.play();
        let from = bench.now;
        bench.run(3000);
        // Only the decoder and the device are missing for what comes next.
        let stood = bench.stood(from);
        let story = format!("{decoder} {device}: {stood}");
        assert!(stood <= decoder + device + 70 + 20, "{story}");
        assert_eq!(bench.judge.verdict, None, "{story}");
        assert_eq!(bench.room.count, 2, "{story}");
    }
}

#[test]
fn a_pause_right_before_another_shape_loses_nothing() {
    for before in (0..=400).step_by(20) {
        let mut bench = changing(60, 3000);
        bench.play();
        bench.run_to(ms(3000 - before));
        bench.pause();
        bench.run(500);
        bench.play();
        let from = bench.now;
        bench.run(2000);
        let stood = bench.stood(from);
        assert!(stood <= 100, "{before}: {stood}");
        assert_eq!(bench.judge.verdict, None, "{before}");
        assert_eq!(bench.room.count, 2, "{before}");
    }
}

#[test]
fn a_film_that_changes_its_shape_early_needs_two_devices() {
    for at in [100, 250, 400, 700] {
        for (decoder, device) in SLOW {
            let mut bench = changing(60, at);
            slow(&mut bench, (decoder, device));
            bench.play();
            bench.run(4000);
            let stood = bench.stood(START);
            let story = format!("{at} {decoder} {device}: {stood}");
            assert_eq!(bench.room.count, 2, "{story}");
            // The first two can be opened at the same time.
            let most = decoder + decoder.max(device) + device + 70 + 5;
            assert!(stood <= most, "{story}");
            assert_eq!(bench.judge.verdict, None, "{story}");
        }
    }
}

#[test]
fn a_device_that_dies_right_before_another_shape_is_replaced_once() {
    for (decoder, device) in SLOW {
        let mut bench = changing(60, 3000);
        slow(&mut bench, (decoder, device));
        bench.play();
        bench.run_to(ms(2700));
        bench.room.tracks()[0].borrow_mut().is_dead = true;
        bench.judge.bad += 1;
        bench.run(3000);
        let story = format!("{decoder} {device}: {}", bench.room.count);
        assert!(bench.room.count <= 3, "{story}");
        assert_eq!(bench.judge.verdict, None, "{story}");
    }
}

#[test]
fn a_pause_while_the_next_device_opens_loses_nothing() {
    let mut bench = changing(400, 3000);
    bench.play();
    bench.run(1000);
    bench.device_takes = millis(3000);
    bench.run_to(ms(3100));
    bench.pause();
    let at = bench.position();
    bench.run(3000);
    bench.play();
    bench.run(2000);
    let heard = bench.heard();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(ms(heard[1].0).is_near(at, ms(10)), "{heard:?} {at:?}");
}

#[test]
fn a_long_pause_right_before_another_shape_opens_one_device() {
    for before in [100, 500, 600, 650, 700] {
        for (decoder, device) in SLOW {
            let mut bench = changing(60, 3000);
            slow(&mut bench, (decoder, device));
            bench.play();
            bench.run_to(ms(3000 - before));
            bench.pause();
            bench.run(60_000);
            let story = format!("{before} {decoder} {device}");
            assert_eq!(bench.room.count, 2, "{story}");
            bench.play();
            bench.run(2000);
            assert_eq!(bench.judge.verdict, None, "{story}");
            assert_eq!(bench.room.count, 2, "{story}");
        }
    }
}

#[test]
fn a_hold_of_the_player_loses_nothing() {
    for latency in [5, 60, 200, 400] {
        // The player can learn late how long it takes.
        for reserve in [50, latency + 100] {
            for ends in [2990, 3000, 3011] {
                let mut bench = Bench::new(known(latency));
                bench.reserve = Some(ms(reserve as i64));
                (bench.arrived, bench.flows) = (ms(ends), START + millis(5000));
                bench.play();
                bench.run(4000);
                assert!(!bench.is_playing);
                bench.run(4000);
                let story = format!("{latency} {reserve} {ends}");
                assert_eq!(bench.judge.verdict, None, "{story}");
                let heard = bench.heard();
                assert_eq!((heard.len(), heard[0].0), (1, 0), "{story}: {heard:?}");
                assert!(bench.worst(bench.now - millis(500), bench.now) <= ms(3));
            }
        }
    }
}

#[test]
fn nobody_waits_long_for_a_device_that_never_plays() {
    for bad in 1..=3 {
        let mut manner = unknown(200);
        manner.promise.guess = millis(200);
        let mut bench = Bench::new(manner.clone());
        bench.manner.as_mut().unwrap().is_stuck = true;
        bench.play();
        while bench.room.count < bad {
            bench.run(1);
        }
        bench.manner = Some(manner);
        bench.run(4000);
        let stood = bench.stood(START);
        assert!(stood <= 1000, "{bad}: {stood}");
        assert_eq!(bench.room.count, bad + 1);
        assert!(bench.worst(bench.now - millis(1000), bench.now) <= ms(3));
    }
}

#[test]
fn a_device_that_takes_nothing_any_more_is_replaced() {
    let mut bench = Bench::new(Manner {
        pause: millis(60_000),
        ..known(60)
    });
    bench.play();
    bench.run(1000);
    bench.pause();
    bench.run(100);
    bench.play();
    let from = bench.now;
    bench.run(3000);
    let stood = bench.stood(from);
    assert!(stood <= 1200, "{stood}");
    assert_eq!(bench.room.count, 2);
    assert!(bench.sounds(bench.now - millis(1000), bench.now).count() > 900);
}

#[test]
fn nobody_waits_for_a_device_that_dies_before_it_is_heard() {
    for missing in [0, 5000] {
        let mut bench = Bench::new(unknown(300));
        bench.play();
        bench.run(150);
        bench.room.tracks()[0].borrow_mut().is_dead = true;
        // It can take a while until there is another one.
        bench.missing = bench.now + millis(missing);
        bench.run(50);
        // The pictures go on from where they stood.
        assert!(bench.position() <= ms(50), "{missing}");
        bench.run(2 * missing + 3000);
        let stood = bench.stood(START);
        assert!(stood <= 1000, "{missing}: {stood}");
        assert!(bench.worst(bench.now - millis(1000), bench.now) <= ms(3));
        assert!(bench.sounds(bench.now - millis(1000), bench.now).count() > 900);
    }
}

#[test]
fn the_next_device_begins_with_what_was_measured() {
    for latency in [20, 200, 300] {
        // Somebody can remember something else, from long ago.
        for known in [None, Some(millis(120))] {
            let mut bench = changing(latency, 10_000);
            bench.manner.as_mut().unwrap().promise.known = known;
            bench.play();
            bench.run(15_000);
            let worst = bench.worst(START + millis(1000), bench.now);
            assert!(worst <= ms(30), "{latency} {known:?}: {worst:?}");
            assert_eq!(bench.judge.verdict, None, "{latency} {known:?}");
        }
    }
}

#[test]
fn a_guess_is_never_told_as_measured() {
    let mut bench = Bench::new(Manner {
        is_mute: true,
        ..unknown(60)
    });
    bench.play();
    bench.run(2000);
    assert!(bench.position() > ms(1000));
    assert_eq!(bench.speaker.latency(), None);
    // But nobody waits for the device again, because it says nothing.
    bench.pause();
    bench.run(500);
    bench.play();
    let from = bench.now;
    bench.run(1000);
    let stood = bench.stood(from);
    assert!(stood <= 50, "{stood}");
    assert_eq!(bench.judge.verdict, None);
}

#[test]
fn a_pause_at_any_speed_loses_nothing() {
    for rate in [0.25, 0.5, 1., 2., 4.] {
        for latency in [5, 20, 60, 400] {
            let mut bench = Bench::new(Manner {
                pause: millis(30),
                ..known(latency)
            });
            bench.rate = rate;
            // The mixer is somewhere else each time, or has not even begun.
            for played in 0..40 {
                bench.play();
                bench.run(20 + 7 * played);
                bench.pause();
                bench.run(100);
            }
            assert_eq!(bench.judge.verdict, None, "{rate} {latency}");
        }
    }
}

#[test]
fn another_shape_follows_without_a_gap_even_if_all_is_slow_to_open() {
    for (decoder, device) in SLOW {
        for rate in [0.5, 1., 4.] {
            let mut bench = changing(60, 5000);
            slow(&mut bench, (decoder, device));
            // This is less than the next device begins early, at the highest speed.
            bench.manner.as_mut().unwrap().capacity = millis(200);
            bench.rate = rate;
            bench.play();
            bench.run_to(ms(8000));
            let story = format!("{decoder} {device} {rate}");
            assert_eq!(bench.judge.verdict, None, "{story}");
        }
    }
}

#[test]
fn sound_comes_back_by_itself_once_there_is_a_device_again() {
    for missing in [300, 1000, 3000, 10_000] {
        let mut bench = Bench::new(known(60));
        bench.play();
        bench.run(2000);
        bench.room.tracks()[0].borrow_mut().is_dead = true;
        bench.missing = bench.now + millis(missing);
        bench.run(2 * missing + 1000);
        let last = bench.now - millis(500);
        assert!(bench.sounds(last, bench.now).count() > 400, "{missing}");
        assert!(bench.worst(last, bench.now) <= ms(3), "{missing}");
    }
}

#[test]
fn a_very_short_sound_holds_nobody_up() {
    let mut bench = Bench::new(unknown(300));
    bench.parts = vec![(0..100, 2)];
    bench.play();
    bench.run(3000);
    let stood = bench.stood(START);
    assert!(stood <= 1000, "{stood}");
}

#[test]
fn another_language_right_before_another_shape_needs_no_other_device() {
    for before in (0..=600).step_by(20) {
        for latency in [20, 200] {
            let mut bench = changing(latency, 3000);
            bench.play();
            bench.run_to(ms(3000 - before));
            bench.switch();
            bench.run(3000);
            let story = format!("{before} {latency}");
            assert_eq!(bench.room.count, 2, "{story}");
            assert_eq!(bench.judge.verdict, None, "{story}");
            let last = bench.now - millis(1000);
            assert!(bench.sounds(last, bench.now).count() > 900, "{story}");
        }
    }
}

#[test]
fn sound_can_begin_behind_the_picture_on_a_small_device() {
    for behind in (0..=100).step_by(20) {
        for rate in [1., 4.] {
            let mut bench = Bench::new(Manner {
                // This is only 60 ms at the highest speed.
                capacity: millis(240),
                ..known(5)
            });
            bench.rate = rate;
            bench.play();
            bench.run(1000);
            // The last picture was that far ahead of the sound.
            bench.stop(scaled(ms(behind), rate));
            bench.run(500);
            bench.play();
            bench.run(2000);
            let heard = bench.heard();
            assert_eq!(heard.len(), 1, "{behind} {rate}: {heard:?}");
            assert_eq!(bench.room.count, 1);
            assert!(bench.worst(bench.now - millis(500), bench.now) <= ms(12));
        }
    }
}

#[test]
fn another_speed_right_after_the_start_does_not_spoil_what_is_measured() {
    for rate in [0.25, 0.5, 2., 4.] {
        for wait in (0..400).step_by(23) {
            for manner in [known(300), unknown(300)] {
                // Nobody knows in which round of the mixer the speed has changed.
                let off = manner
                    .promise
                    .known
                    .map_or(scaled(ms(20), 1. / rate), |_| ms(0));
                let mut bench = Bench::new(manner);
                bench.play();
                bench.run(wait);
                bench.turn_to(rate);
                bench.run(1500);
                let story = format!("{rate} {wait} {off:?}");
                let latency = Time::from(bench.speaker.latency().unwrap());
                let is_right = latency >= ms(300) - off && latency <= ms(325) + off;
                assert!(is_right, "{story}: {latency:?}");
                assert!(bench.worst(bench.now - millis(300), bench.now) <= ms(20));
                assert_eq!(bench.judge.verdict, None, "{story}");
            }
        }
    }
}

#[test]
fn what_nobody_could_hear_is_over_after_a_pause() {
    // There was no device, the thread was held up until the device had nothing left, or the
    // server was late.
    for (missing, late, arrived) in [(9000, 90, 60_000), (0, 2000, 60_000), (0, 0, 15_650)] {
        let mut bench = Bench::new(known(60));
        bench.missing = START + millis(missing);
        bench.dry(ms(arrived), START + millis(9000));
        bench.rate = 2.;
        bench.play();
        bench.run(8000);
        bench.now = bench.now + millis(late);
        bench.pause();
        let at = bench.position();
        bench.run(2000);
        let from = bench.now;
        bench.play();
        bench.run(1000);
        let story = format!("{missing} {late} {arrived}");
        assert!(bench.stood(from) <= 100, "{story}: {}", bench.stood(from));
        let first = bench.sounds(from, bench.now).next();
        let first = time(first.unwrap().frame).unwrap();
        assert!(first.is_near(at, ms(5)), "{story}: {first:?} {at:?}");
    }
}

#[test]
fn a_device_with_little_room_plays_at_the_highest_speed() {
    for woken in 40..60 {
        let mut bench = Bench::new(Manner {
            // This is hardly more than the mixer takes at once.
            capacity: millis(100),
            ..known(300)
        });
        bench.rate = 4.;
        bench.play();
        // Something wakes the speaker in between.
        bench.run(woken);
        bench.run(1500);
        let heard = bench.heard();
        assert_eq!(heard.len(), 1, "{woken}: {heard:?}");
    }
}

#[test]
fn the_sound_can_go_another_way_before_it_is_heard() {
    for (before, after) in [(360, 70), (70, 360)] {
        for is_known in [false, true] {
            for wait in (0..400).step_by(50) {
                let mut bench = Bench::new(known(before));
                bench.play();
                bench.run(100 + wait);
                for track in bench.room.tracks() {
                    track.borrow_mut().move_to(millis(after));
                }
                let latency = Latency {
                    guess: millis(56),
                    known: is_known.then_some(millis(after)),
                };
                bench.speaker.rerouted(latency, bench.now);
                bench.run(2000);
                let story = format!("{before} {after} {is_known} {wait}");
                let latency = bench.speaker.latency().unwrap();
                let is_right = (millis(after)..=millis(after + 25)).contains(&latency);
                assert!(is_right, "{story}: {latency:?}");
                let last = bench.now - millis(500);
                assert!(bench.worst(last, bench.now) <= ms(3), "{story}");
                assert!(bench.sounds(last, bench.now).count() > 480, "{story}");
            }
        }
    }
}

#[test]
fn a_device_that_dies_in_a_pause_is_replaced_even_after_many_others() {
    let mut bench = Bench::new(known(60));
    let kill = |bench: &mut Bench| {
        for track in bench.room.tracks() {
            track.borrow_mut().is_dead = true;
        }
    };
    bench.play();
    bench.run(1000);
    for _ in 0..3 {
        // The next one dies before anybody hears it.
        kill(&mut bench);
        let count = bench.room.count;
        for _ in 0..200 {
            if bench.room.count == count {
                bench.run(10);
            }
        }
    }
    bench.pause();
    kill(&mut bench);
    bench.run(3000);
    bench.play();
    bench.run(3000);
    let last = bench.now - millis(500);
    assert!(bench.sounds(last, bench.now).count() > 400);
    assert!(bench.worst(last, bench.now) <= ms(3));
}

#[test]
fn no_device_is_opened_before_anybody_knows_what_comes() {
    let mut bench = Bench::new(known(60));
    bench.play();
    bench.run(1000);
    bench.speaker.flush();
    bench.speaker.place(ms(5000), bench.now);
    bench.speaker.died(bench.now);
    bench.now = bench.now + millis(1000);
    bench.speaker.work(bench.now);
    assert!(bench.speaker.need().is_none());
}

#[test]
fn sound_begins_at_its_place_even_after_everything_was_given_back_there() {
    let mut bench = Bench::new(known(60));
    bench.play();
    bench.run(1000);
    bench.seek(ms(5000));
    bench.speaker.rest();
    assert!(bench.speaker.decoder().is_none() && bench.room.tracks().is_empty());
    bench.play();
    bench.run(2000);
    assert!(bench.position() > ms(6500), "{:?}", bench.position());
}

#[test]
fn no_device_plays_as_long_as_there_is_nothing_to_play() {
    let mut bench = Bench::new(known(60));
    bench.parts = vec![(0..5000, 2)];
    bench.play();
    bench.run(3000);
    bench.pause();
    bench.run(100);
    // The device can sleep, and nothing wakes it.
    assert_eq!(bench.speaker.deadline(bench.now), None);
    for _ in 0..2 {
        let known = bench.room.heard.len();
        assert_eq!(bench.room.tracks()[0].borrow().taken, 0);
        bench.run(60_000);
        assert_eq!(bench.room.tracks()[0].borrow().taken, 0);
        assert_eq!(bench.room.heard.len(), known);
        // It is awake at once, and has nothing to play again once the sound has ended, although
        // the pictures go on.
        bench.play();
        bench.run(4000);
    }
    assert_eq!(bench.judge.verdict, None);
    let heard = bench.heard();
    assert!(heard.len() == 1 && heard[0].1 >= 5000, "{heard:?}");
    assert_eq!(bench.room.count, 1);
}

#[test]
fn a_device_that_is_interrupted_before_it_has_begun_is_kept() {
    for wait in [0, 20, 60] {
        for time in [100, 300, 600] {
            let mut bench = Bench::new(known(60));
            bench.manner.as_mut().unwrap().capacity = millis(200);
            bench.run(200);
            bench.play();
            bench.run(wait);
            bench.interrupt(millis(time));
            bench.run(3000);
            let story = format!("{wait} {time}");
            assert_eq!(bench.judge.verdict, None, "{story}");
            assert_eq!(bench.room.count, 1, "{story}");
            let last = bench.now - millis(500);
            assert!(bench.sounds(last, bench.now).count() > 480, "{story}");
            assert!(bench.worst(last, bench.now) <= ms(3), "{story}");
        }
    }
}

#[test]
fn a_pause_before_an_unknown_device_is_heard_loses_nothing() {
    for (latency, guess) in [(20, 60), (130, 60), (130, 180), (250, 180)] {
        for wait in (60..=220).step_by(20) {
            // Then the sound is far ahead of the pictures, which have to get there.
            for left in [60_000, 340, 450] {
                let mut bench = changing(latency, left);
                let mut manner = unknown(latency);
                manner.promise.guess = millis(guess);
                manner.pause = millis(60);
                bench.manner = Some(manner);
                bench.play();
                bench.run(wait);
                bench.pause();
                bench.run(200);
                bench.play();
                bench.run(2000);
                let story = format!("{latency} {guess} {wait} {left}");
                assert_eq!(bench.judge.verdict, None, "{story}");
                let mut heard: Vec<_> = bench.sounds(START, bench.now).collect();
                heard.sort_by_key(|heard| heard.frame);
                let mut pairs = heard.windows(2);
                let lost = pairs.find(|pair| pair[1].frame - pair[0].frame > 2 * MILLI as u32);
                assert_eq!(lost, None, "{story}");
            }
        }
    }
}

/// The longest part of the sound that nobody has heard.
fn hole(bench: &Bench) -> Time {
    let heard = bench.sounds(START, bench.now);
    let mut frames: Vec<_> = heard.map(|heard| i64::from(heard.frame)).collect();
    frames.sort_unstable();
    let steps = frames.windows(2).map(|pair| pair[1] - pair[0]);
    RATE.time(steps.max().unwrap() - MILLI as i64)
}

#[test]
fn another_shape_right_after_the_start_waits_for_a_device_that_nobody_knows() {
    for (latency, guess) in [(20, 60), (130, 60), (130, 210), (270, 180)] {
        for left in (20..=400).step_by(20) {
            for rate in [0.25, 1., 2., 4.] {
                let mut bench = changing(latency, left);
                bench.manner.as_mut().unwrap().promise = Latency {
                    guess: millis(guess),
                    known: None,
                };
                bench.rate = rate;
                // Both devices are there before anybody plays.
                bench.run(500);
                bench.play();
                bench.run(3000);
                let hole = hole(&bench);
                assert!(hole <= ms(2), "{latency} {guess} {left} {rate}: {hole:?}");
            }
        }
    }
}

#[test]
fn another_shape_is_whole_while_the_pictures_wait_for_the_sound() {
    for behind in [40, 80, 100] {
        for left in (100..=600).step_by(20) {
            for rate in [0.5, 1.] {
                let mut bench = changing(5, 2000);
                bench.rate = rate;
                bench.play();
                bench.run_to(ms(2000 - left));
                // The last picture was that far ahead of the sound.
                bench.stop(ms(behind));
                bench.run(500);
                bench.play();
                bench.run(3000);
                let hole = hole(&bench);
                assert!(hole <= ms(2), "{behind} {left} {rate}: {hole:?}");
            }
        }
    }
}

/// A place in the last second before the sound gets another shape.
fn aim(bench: &Bench, dice: &mut Dice) -> Time {
    let parts = bench.parts.windows(2);
    let changes = parts.filter(|pair| pair[0].1 != pair[1].1 && pair[0].0.end < 50_000);
    let ends: Vec<i64> = changes.map(|pair| pair[0].0.end).collect();
    let end = ends.get(dice.roll(ends.len() as u64) as usize);
    ms(end.unwrap_or(&20_000) - dice.roll(1000) as i64)
}

/// Something random happens.
fn disturb(bench: &mut Bench, dice: &mut Dice) -> String {
    let roll = |dice: &mut Dice, from: i64, to: i64| from + dice.roll((to - from) as u64) as i64;
    let is_aimed = dice.roll(3) == 0;
    let place = if is_aimed {
        aim(bench, dice)
    } else {
        ms(roll(dice, 0, 50_000))
    };
    let position = bench.position();
    match dice.roll(22) {
        0..=2 => {
            if is_aimed {
                bench.seek(place);
                bench.run(dice.roll(1000));
            }
            bench.play();
            format!("play {:?}", bench.position())
        }
        3 | 4 => {
            if is_aimed {
                bench.seek(place - ms(roll(dice, 300, 2000)));
                bench.play();
                for _ in 0..200 {
                    if bench.position() < place {
                        bench.run(15 + dice.roll(10));
                    }
                }
            }
            bench.is_wanted = false;
            bench.stop(ms(roll(dice, 0, 40)));
            format!("pause {:?}", bench.position())
        }
        5 | 6 => {
            bench.seek(place);
            if bench.is_wanted || dice.roll(2) == 0 {
                bench.play();
            }
            format!("seek {place:?}")
        }
        7 => {
            // The player leaves out a hole.
            let to = position + ms(roll(dice, 0, 3000));
            bench.jump(to);
            if bench.is_wanted {
                bench.play();
            }
            format!("jump {to:?}")
        }
        8 | 9 => {
            let rate = [0.25, 0.5, 1., 1., 1.05, 1.5, 2., 4.][dice.roll(8) as usize];
            bench.turn_to(rate);
            format!("rate {rate}")
        }
        10 => {
            bench.switch();
            "language".into()
        }
        11 => {
            let latency = roll(dice, 5, 400) as u64;
            let mut promise = Latency {
                guess: millis(roll(dice, 20, 250) as u64),
                known: Some(millis(latency)),
            };
            if let Some(manner) = &mut bench.manner {
                if !manner.is_mute && dice.roll(2) == 0 {
                    promise.known = None;
                }
                (manner.latency, manner.promise) = (millis(latency), promise);
            }
            for track in bench.room.tracks() {
                track.borrow_mut().move_to(millis(latency));
            }
            bench.speaker.rerouted(promise, bench.now);
            bench.excuse(1000);
            format!("route {latency} {promise:?}")
        }
        12 | 13 => {
            for track in bench.room.tracks() {
                let is_new = !std::mem::replace(&mut track.borrow_mut().is_dead, true);
                bench.judge.bad += usize::from(is_new);
            }
            // There can be no other one for a while.
            let missing = dice.roll(2) * dice.roll(3000);
            bench.missing = bench.now + millis(missing);
            bench.judge.moved = bench.now;
            bench.excuse(2 * missing + 2000);
            format!("dead {missing}")
        }
        14 => {
            // The thread is held up.
            let time = roll(dice, 20, 2000) as u64;
            bench.now = bench.now + millis(time);
            bench.judge.moved = bench.now;
            bench.excuse(1500);
            format!("late {time}")
        }
        15 => {
            let lie = roll(dice, -5000, 5000);
            for track in bench.room.tracks() {
                track.borrow_mut().lies.push_back(lie);
            }
            format!("lie {lie}")
        }
        16 | 17 => {
            let more = position + ms(roll(dice, 0, 2000));
            bench.dry(more, bench.now + millis(roll(dice, 200, 4000) as u64));
            format!("arrived {:?}", bench.arrived)
        }
        18 | 19 => {
            let time = roll(dice, 5, 600) as u64;
            bench.interrupt(millis(time));
            format!("interrupted {time}")
        }
        _ => {
            // Nothing happens for a while.
            let time = dice.roll(5000);
            bench.run(time);
            format!("calm {time}")
        }
    }
}

#[test]
fn whatever_happens_the_sound_is_right() {
    for seed in seeds(1..=330) {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ seed);
        let latency = 5 + dice.roll(400);
        // Some are as wrong as those of emulators, but they all say what is heard.
        let is_mute = dice.roll(10) == 0;
        let is_wrong = dice.roll(4) == 0 && !is_mute;
        let most = if is_wrong { 80_000 } else { 500 };
        let drift = dice.roll(2 * most) as i64 - most as i64;
        let mut manner = Manner {
            drift,
            threshold: millis(5 + dice.roll(55)),
            capacity: millis(100 + dice.roll(900)),
            pause: millis(dice.roll(60)),
            is_mute,
            ..known(latency)
        };
        // If a device says nothing, nobody can know that the promise is wrong.
        if !manner.is_mute && dice.roll(2) == 0 {
            manner.promise.known = None;
            manner.promise.guess = millis(20 + dice.roll(230));
        }
        let mut bench = Bench::new(manner);
        bench.dice = Some(Dice(dice.0 ^ 0x1234_5678));
        // Other shapes again and again, and a hole now and then.
        let mut at = 0;
        bench.parts.clear();
        while at < 60_000 {
            let end = at + 4000 + dice.roll(8000) as i64;
            bench
                .parts
                .push((at..end, [2, 6, 8][dice.roll(3) as usize]));
            at = end + (dice.roll(4) / 3 * dice.roll(3000)) as i64;
        }
        bench.parts.push((at..300_000, 2));
        let mut story = Vec::new();
        bench.is_directed = true;
        for _ in 0..30 {
            let since = bench.now.since(START) / 1_000_000;
            let what = disturb(&mut bench, &mut dice);
            story.push(format!("{since}: {what}"));
            for _ in 0..1 + dice.roll(8) {
                bench.run(1 + dice.roll(150));
            }
            let verdict = &bench.judge.verdict;
            assert_eq!(*verdict, None, "{seed}: {story:#?}");
        }
        // Everything is as it should be.
        (bench.dice, bench.missing) = (None, START);
        (bench.arrived, bench.flows) = (Time::MAX, NEVER);
        bench.run(500);
        bench.rate = 1.;
        bench.pause();
        bench.seek(ms(at + 10_000));
        bench.play();
        bench.run(6000);
        let from = bench.now - millis(2000);
        let worst = bench.worst(from, bench.now);
        let count = bench.sounds(from, bench.now).count() as f64;
        let real = 1. + drift as f64 / 1e6;
        let is_right = worst <= ms(30) && (count / real - 2000.).abs() < 50.;
        assert!(is_right, "{seed}: {worst:?} {count} {story:#?}");
        assert_eq!(bench.judge.verdict, None, "{seed}: {story:#?}");
        assert_eq!(bench.room.tracks().len(), 1, "{seed}: {story:#?}");
    }
}
