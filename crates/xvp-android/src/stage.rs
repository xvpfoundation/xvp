//! What the threads of a player share, and the thread that decides.
//!
//! Three threads belong to a player. One asks the engine what to do, and talks to Kotlin.
//! The other two show the pictures and play the sound. Nobody waits for another one: each
//! has an inbox and a bell, and sleeps when there is nothing to do.

use crate::{
    bell::{Bell, lock},
    catalog, choice,
    engine::{self, Act, Engine, Place, Spot},
    ffmpeg,
    files::{Files, Part},
    glance::Glance,
    host::{Host, SoundDevice},
    jni::attached,
    log::{self, Level},
    ndk::{self, Window},
    picture, sound,
    window::{self, Seat},
    wire::{Command, Effects, Wishes, nanos},
};
use std::{
    collections::BTreeMap,
    mem::take,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};
use xvp_core::{file::Track, time::Time};
use xvp_native::{
    playback::{Format, Lane, Readers},
    render::{Counts, Cue, Fault, Instant, Mail, Message, Moment, Post, Report, Word},
};

/// Whoever loads something has to wait while so many bytes are not worked on yet.
const FULL: usize = 2 << 20;
/// How long the main thread waits until a decoder has let go of its window.
const PATIENCE: Duration = Duration::from_millis(500);
/// Nobody looks more often than this at what is loaded.
const LOOK: Duration = Duration::from_millis(200);
/// Kotlin gets this for a time that nobody knows.
pub const UNKNOWN: i64 = i64::MIN;

/// Something for one of the halves.
pub enum Note {
    /// The engine says so.
    Player(Message),
    /// The pictures tell the sound to start or to stop.
    Cue(Cue),
    /// The sound tells the pictures how time goes.
    Word(Word),
    /// The viewer paused, for the n-th time. The engine says so as well, but later.
    Hold(u32),
    /// The app has another window for the pictures, or none. The numbers count up.
    Window(u32, Option<Window>),
    /// The window with this number is free, or it takes too long.
    Seat(u32, Option<Seat>),
    /// A decoder for pictures is open, or not.
    Eye(u32, Result<Box<picture::Opened>, Fault>),
    /// A decoder for sound is open, or not.
    Voice(u32, Result<Box<(sound::Opened, Arc<Format>)>, Fault>),
    /// A sound device is open, and this is where its sound goes.
    Device(u32, Option<(SoundDevice, i64)>),
    /// The volume has changed.
    Volume,
    /// The app wants another sound, see [`Stage::effects`].
    Effects,
    /// The sound goes another way.
    Route,
    /// Give back every decoder and device that nobody needs right now.
    Rest,
}

/// What a thread does for a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Decides.
    Engine,
    /// Shows the pictures.
    Picture,
    /// Plays the sound.
    Sound,
}

/// The item that asks something about the device, the ad in it, and some formats.
type Question = (u32, Option<u32>, Vec<String>);

/// What the engine has not heard yet.
#[derive(Default)]
struct Inbox {
    notes: Vec<engine::Note>,
    /// How many bytes of media are among them.
    waiting: usize,
    /// How often the viewer has paused.
    pauses: u32,
}

/// How much of the [`FULL`] it is.
fn size(note: &engine::Note) -> usize {
    match note {
        engine::Note::Received { bytes, .. } => bytes.len(),
        _ => 0,
    }
}

/// How it goes with an item, as it was a moment ago.
#[derive(Default)]
struct Health {
    /// What is loaded: where a part begins, where it ends, and so on.
    loaded: Vec<i64>,
    /// See [`Stage::statistics`].
    numbers: [i64; 5],
    /// The item, and what the player had counted before it: pictures that were shown and left
    /// out, and how long the clock had run.
    item: Option<u32>,
    before: [i64; 3],
}

/// See the [module](self).
pub struct Stage {
    /// The one that Kotlin has for this player.
    number: i64,
    host: Host,
    files: Files,
    glance: Glance,
    inbox: Mutex<Inbox>,
    /// Somebody can bring more bytes.
    has_room: Condvar,
    /// Wakes the engine.
    bell: Arc<Bell>,
    post: Mutex<Post<Note>>,
    /// Wake the pictures and the sound.
    bells: [Arc<Bell>; 2],
    /// Where playback is.
    report: Mutex<Report>,
    /// Which part of the item that means.
    place: Mutex<Option<Place>>,
    health: Mutex<Health>,
    /// How many pictures the display got, and how many came too late.
    shown: AtomicU64,
    dropped: AtomicU64,
    /// The number of the window that the app wants, and the window.
    window: Mutex<(u32, Option<Window>)>,
    /// From 0 to 1, as the bits of an `f32`.
    volume: AtomicU32,
    effects: Mutex<Effects>,
    /// Whether decoders on the processor go first.
    software: AtomicBool,
    /// The largest pictures that can come, as width and height.
    largest: AtomicU64,
    /// How many pictures a second the display should change for, as the bits of an `f64`. Zero
    /// if it should not.
    film_rate: AtomicU64,
    /// Some packet was larger than a decoder expected, and has so many bytes.
    input: AtomicU32,
    is_closed: AtomicBool,
}

/// All players that are open, by the number that Kotlin has for them.
static STAGES: Mutex<BTreeMap<i64, Arc<Stage>>> = Mutex::new(BTreeMap::new());

const fn index(lane: Lane) -> usize {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}

impl Stage {
    /// Open a player. The result is its number.
    pub fn open(host: Host) -> i64 {
        static NEXT: AtomicI64 = AtomicI64::new(1);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let stage = Self {
            number,
            host,
            files: Files::new(attached),
            glance: Glance::new(),
            inbox: Mutex::default(),
            has_room: Condvar::new(),
            bell: Arc::default(),
            post: Mutex::default(),
            bells: [Arc::default(), Arc::default()],
            report: Mutex::default(),
            place: Mutex::default(),
            health: Mutex::default(),
            shown: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            window: Mutex::default(),
            volume: AtomicU32::new(1_f32.to_bits()),
            effects: Mutex::default(),
            software: AtomicBool::new(false),
            largest: AtomicU64::new(0),
            film_rate: AtomicU64::new(0),
            input: AtomicU32::new(0),
            is_closed: AtomicBool::new(false),
        };
        lock(&STAGES).insert(number, Arc::new(stage));
        number
    }

    /// The player with this number, unless it is closed.
    pub fn find(number: i64) -> Option<Arc<Self>> {
        lock(&STAGES).get(&number).cloned()
    }

    /// Close a player. Its threads let go of everything and end, and nobody waits for that.
    pub fn close(number: i64) {
        let stage = lock(&STAGES).remove(&number);
        if let Some(stage) = stage {
            stage.stop();
        }
    }

    /// End all threads. Until the player is closed, it still says where playback was.
    pub fn stop(&self) {
        self.is_closed.store(true, Ordering::SeqCst);
        // Whoever waits for room looks at this only when it has the lock.
        drop(lock(&self.inbox));
        self.has_room.notify_all();
        self.wake();
        for bell in &self.bells {
            bell.ring();
        }
    }

    /// Wake the engines of all players, because the device is known now.
    pub fn wake_all() {
        for stage in lock(&STAGES).values() {
            stage.wake();
        }
    }

    /// Do the work of a thread until the player is closed.
    pub fn run(self: &Arc<Self>, role: Role) {
        match role {
            Role::Engine => self.decide(),
            Role::Picture => picture::run(self),
            Role::Sound => sound::run(self),
        }
        // Something can have come after the last look. It holds decoders, and they hold this.
        let mut left = Vec::new();
        for lane in Lane::ALL {
            self.collect(lane, ndk::now(), &mut left);
        }
    }

    // For all threads.

    /// Whether the player is closed, or has stopped for good.
    pub fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::SeqCst)
    }

    /// What tells this player from the others.
    pub fn number(&self) -> i64 {
        self.number
    }

    /// Kotlin.
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Wake the engine.
    pub fn wake(&self) {
        self.bell.ring();
    }

    /// Tell the engine something.
    pub fn tell(&self, note: engine::Note) {
        lock(&self.inbox).notes.push(note);
        self.wake();
    }

    /// Bring the engine a part of a download, and wait if it has enough of them. False if
    /// nobody wants it any more.
    pub fn deliver(&self, note: engine::Note) -> bool {
        let size = size(&note);
        let mut inbox = lock(&self.inbox);
        while size > 0 && inbox.waiting >= FULL && !self.is_closed() {
            let result = self.has_room.wait(inbox);
            inbox = result.unwrap_or_else(PoisonError::into_inner);
        }
        self.take(inbox, note)
    }

    /// The same for a thread that must not wait. False if the engine has enough, too.
    pub fn offer(&self, note: engine::Note) -> bool {
        let inbox = lock(&self.inbox);
        inbox.waiting < FULL && self.take(inbox, note)
    }

    fn take(&self, mut inbox: MutexGuard<'_, Inbox>, note: engine::Note) -> bool {
        if self.is_closed() {
            return false;
        }
        inbox.waiting += size(&note);
        inbox.notes.push(note);
        drop(inbox);
        self.wake();
        true
    }

    /// Send something to a half.
    pub fn send(&self, lane: Lane, note: Note) {
        lock(&self.post).send(lane, note);
        self.bell(lane).ring();
    }

    /// What wakes a half.
    pub fn bell(&self, lane: Lane) -> &Arc<Bell> {
        &self.bells[index(lane)]
    }

    /// A half is awake, and gets its mail.
    pub fn collect(&self, lane: Lane, now: Instant, mail: &mut Vec<(Instant, Mail<Note>)>) {
        lock(&self.post).collect(lane, now, mail);
    }

    /// Read or write where playback is.
    pub fn report<T>(&self, run: impl FnOnce(&mut Report) -> T) -> T {
        run(&mut lock(&self.report))
    }

    /// So many pictures were there up to now.
    pub fn count(&self, counts: Counts) {
        self.shown.store(counts.shown, Ordering::Relaxed);
        self.dropped.store(counts.dropped, Ordering::Relaxed);
    }

    /// How loud to play, from 0 to 1.
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    /// How the sound sounds.
    pub fn effects(&self) -> Effects {
        lock(&self.effects).clone()
    }

    /// Whether decoders on the processor go first.
    pub fn wants_software(&self) -> bool {
        self.software.load(Ordering::Relaxed)
    }

    /// The largest pictures that can come, or zero if nobody knows.
    pub fn largest(&self) -> (u32, u32) {
        let both = self.largest.load(Ordering::Relaxed);
        ((both >> 32) as u32, both as u32)
    }

    /// See [`Engine::film_rate`].
    pub fn film_rate(&self) -> Option<f64> {
        let rate = f64::from_bits(self.film_rate.load(Ordering::Relaxed));
        Some(rate).filter(|rate| *rate > 0.)
    }

    /// A packet has so many bytes, which is more than its decoder has room for.
    pub fn need_input(&self, size: usize) {
        let size = u32::try_from(size).unwrap_or(u32::MAX);
        self.input.fetch_max(size, Ordering::Relaxed);
    }

    /// How large the largest of these was.
    pub fn needed_input(&self) -> u32 {
        self.input.load(Ordering::Relaxed)
    }

    /// One of our decoders, or one of the add-on, cannot decode a track.
    pub fn cannot_decode(&self, name: &str, track: &Track) {
        self.gave_up(name, &format!("it cannot decode this {}", track.codec));
    }

    /// A decoder does not work. Another one comes, or the app hears about it.
    pub fn gave_up(&self, name: &str, detail: &str) {
        log::write(Level::Warning, format!("{name} gave up: {detail}"));
        let (name, detail) = (name.to_owned(), detail.to_owned());
        self.tell(engine::Note::GaveUp(name, detail));
    }

    // For Kotlin.

    /// The app wants something. This is on its main thread, so it does not take long.
    pub fn obey(&self, command: Command, file: Option<(u32, Part)>) {
        if let Some((item, part)) = file {
            self.files.add(item, part);
        }
        match &command {
            Command::Open(opening) => self.wish(&opening.wishes),
            Command::Prefer(wishes) => self.wish(wishes),
            Command::Volume(volume) => {
                let volume = volume.clamp(0., 1.) as f32;
                self.volume.store(volume.to_bits(), Ordering::Relaxed);
                return self.send(Lane::Sound, Note::Volume);
            }
            Command::Effects(effects) => {
                lock(&self.effects).clone_from(effects);
                return self.send(Lane::Sound, Note::Effects);
            }
            Command::Rest => return self.rest(),
            Command::Pause => {
                // The pictures stop at once. The engine hears of it too, and both have to
                // count the same.
                let mut inbox = lock(&self.inbox);
                inbox.pauses += 1;
                self.send(Lane::Picture, Note::Hold(inbox.pauses));
                inbox.notes.push(engine::Note::Command(command));
                drop(inbox);
                return self.wake();
            }
            _ => (),
        }
        self.tell(engine::Note::Command(command));
    }

    fn wish(&self, wishes: &Wishes) {
        self.software.store(wishes.software, Ordering::Relaxed);
    }

    fn rest(&self) {
        self.send(Lane::Picture, Note::Rest);
        self.send(Lane::Sound, Note::Rest);
        self.glance.rest();
    }

    /// Whether the app still wants to see the pictures on this window.
    pub fn is_shown_on(&self, window: &Window) -> bool {
        lock(&self.window).1.as_ref() == Some(window)
    }

    /// Show the pictures on this window from now on, or on none. When this returns, no
    /// decoder of this player uses the last one any more, or it has taken too long.
    pub fn show_on(&self, window: Option<Window>) {
        let old = {
            let mut current = lock(&self.window);
            current.0 += 1;
            let old = std::mem::replace(&mut current.1, window.clone());
            self.tell(engine::Note::Window(window.is_some()));
            // Within the lock, so that they arrive in the order of their numbers.
            self.send(Lane::Picture, Note::Window(current.0, window.clone()));
            old
        };
        if let Some(old) = old.filter(|old| window.as_ref() != Some(old))
            && !window::is_free(&old, Some(self.number), PATIENCE)
        {
            log::write(
                Level::Warning,
                "A decoder still uses a window that goes away",
            );
        }
    }

    /// Where playback is after the command with this number. None as long as the engine has
    /// not carried it out.
    pub fn position(&self, number: u32) -> Option<Time> {
        let place = *lock(&self.place);
        let place = place.filter(|place| place.number >= number)?;
        Some(self.find_spot(place.show))
    }

    fn find_spot(&self, spot: Spot) -> Time {
        let position = self.report(|report| {
            let is_there = spot.order.is_some_and(|order| report.orders >= order);
            let position = || (report.position(ndk::now()) - spot.offset).max(Time::ZERO);
            is_there.then(position)
        });
        // It is on its way, or it waits there.
        position.unwrap_or(spot.goal)
    }

    /// What moves by itself: how far the ad is, and then where each part begins and ends
    /// that is loaded. All of it in nanoseconds.
    pub fn progress(&self) -> Vec<i64> {
        let place = *lock(&self.place);
        let ad = place.and_then(|place| place.ad);
        let mut progress = vec![ad.map_or(UNKNOWN, |spot| nanos(self.find_spot(spot)))];
        progress.extend(&lock(&self.health).loaded);
        progress
    }

    /// How it goes with the item that is open: how often playback had to wait and for how
    /// long, the bits per second of the source, the bytes in memory, how much is loaded
    /// behind the position, the pictures that the display got and that came too late, and
    /// how long the clock ran. Times are nanoseconds.
    pub fn statistics(&self) -> [i64; 8] {
        let health = lock(&self.health);
        let [stalls, waited, speed, kept, buffered] = health.numbers;
        let counts = self.counts().into_iter().zip(health.before);
        let mut counts = counts.map(|(count, before)| count.saturating_sub(before).max(0));
        let [shown, dropped, ran] = std::array::from_fn(|_| counts.next().unwrap_or_default());
        [stalls, waited, speed, kept, buffered, shown, dropped, ran]
    }

    /// What the player has counted since it was opened: the pictures that the display got, and
    /// those that came too late, and how long the clock ran.
    fn counts(&self) -> [i64; 3] {
        let count = |count: &AtomicU64| count.load(Ordering::Relaxed).cast_signed();
        let ran = self.report(|report| report.ran(ndk::now()));
        let ran = i64::try_from(ran.as_nanos()).unwrap_or(i64::MAX);
        [count(&self.shown), count(&self.dropped), ran]
    }

    // For the engine.

    /// The thread that decides.
    fn decide(self: &Arc<Self>) {
        let mut engine = Engine::default();
        // Only the bell, so that no thread of a reader is the last one that has the player.
        let bell = Arc::clone(&self.bell);
        engine.invite(Readers::new(ffmpeg::reader, move || bell.ring()));
        // Where the halves were, the last time that somebody looked.
        let mut known = (0, 0);
        // What the engine asked about the device before that was known.
        let mut questions = Vec::new();
        // When somebody has to write down how it goes, because something happened.
        let mut look = None;
        let mut last = Duration::ZERO;
        while !self.is_closed() {
            // First this. A half says how its picture looks before the picture counts as
            // shown, so that note is among the ones that follow.
            let (seen, landed) = self.report(|report| (report.seen, report.landed));
            let notes = self.take_notes();
            if !notes.is_empty() {
                look.get_or_insert(last + LOOK);
            }
            for note in notes {
                engine.hear(note, self.moment());
                self.carry_out(&mut engine, &mut questions);
            }
            if catalog::device().is_some() {
                for (item, ad, formats) in take(&mut questions) {
                    let answers = answer(&formats);
                    let note = engine::Note::Inspected { item, ad, answers };
                    engine.hear(note, self.moment());
                    self.carry_out(&mut engine, &mut questions);
                }
            }
            let moment = self.moment();
            let is_new = std::mem::replace(&mut known, (moment.orders, landed)) != known;
            let is_due = engine.deadline().is_some_and(|at| at <= moment.now);
            if is_new || is_due {
                look.get_or_insert(last + LOOK);
                engine.look(moment, seen, landed);
                self.carry_out(&mut engine, &mut questions);
            }
            // What was counted for one item is not for the next one, not even for a moment. But
            // as long as Kotlin asks about the one before, it hears of that.
            let is_another = lock(&self.health).item != engine.item();
            let is_late = look.take_if(|at| *at <= moment.now).is_some();
            if (is_late || is_another) && !engine.is_ahead() {
                last = moment.now;
                self.note_health(&engine);
            }
            let left = engine.deadline().into_iter().chain(look).min();
            // Whatever came in the meantime has rung the bell.
            self.bell
                .sleep(left.map(|at| at.saturating_sub(ndk::uptime())));
        }
        self.files.finish();
        self.glance.finish();
    }

    /// Write down how it goes, for whoever wants to know.
    fn note_health(&self, engine: &Engine) {
        let mut health = lock(&self.health);
        let Some((loaded, now)) = engine.health() else {
            *health = Health::default();
            return;
        };
        if health.item != engine.item() {
            health.item = engine.item();
            health.before = self.counts();
        }
        let ends = loaded.into_iter().flat_map(|(from, to)| [from, to]);
        health.loaded = ends.map(nanos).collect();
        let long = |number: u64| i64::try_from(number).unwrap_or(i64::MAX);
        health.numbers = [
            now.stalls.into(),
            i64::try_from(now.waited.as_nanos()).unwrap_or(i64::MAX),
            now.speed as i64,
            long(now.kept),
            nanos(now.buffered),
        ];
    }

    fn take_notes(&self) -> Vec<engine::Note> {
        let mut inbox = lock(&self.inbox);
        inbox.waiting = 0;
        self.has_room.notify_all();
        take(&mut inbox.notes)
    }

    /// How things are right now.
    fn moment(&self) -> Moment {
        self.report(|report| Moment {
            now: ndk::uptime(),
            position: report.position(ndk::now()),
            orders: report.orders,
        })
    }

    /// Pass on what the engine wants from the halves and from Kotlin.
    fn carry_out(self: &Arc<Self>, engine: &mut Engine, questions: &mut Vec<Question>) {
        // A decoder is opened for the first packet, and has to know this by then.
        let (width, height) = engine.largest();
        let largest = u64::from(width) << 32 | u64::from(height);
        self.largest.store(largest, Ordering::Relaxed);
        let film_rate = engine.film_rate().unwrap_or_default().to_bits();
        self.film_rate.store(film_rate, Ordering::Relaxed);
        // Whoever asks before the halves get to it hears where they go.
        *lock(&self.place) = engine.place();
        let has_mail = {
            // Both halves get everything of one event at once. Otherwise one of them could
            // start while the other still plays what was before.
            let mut post = lock(&self.post);
            while let Some((lane, message)) = engine.message() {
                post.send(lane, Note::Player(message));
            }
            Lane::ALL.map(|lane| (lane, post.has_mail(lane)))
        };
        for (lane, _) in has_mail.into_iter().filter(|(_, has_mail)| *has_mail) {
            self.bell(lane).ring();
        }
        while let Some(act) = engine.act() {
            match act {
                Act::Tell(message) => self.host.tell(&message),
                Act::Inspect { item, ad, formats } => {
                    questions.push((item, ad, formats));
                    self.wake();
                }
                Act::Read { item, id, range } => {
                    let stage = self.clone();
                    let deliver = move |note| stage.deliver(note);
                    self.files.read(item, id, range, Arc::new(deliver));
                }
                Act::Stop { item, id } => self.files.stop(item, id),
                Act::Forget(item) => self.files.forget(item),
                Act::Draw { packets, .. } if packets.is_empty() => self.glance.rest(),
                Act::Draw {
                    item,
                    number,
                    size,
                    packets,
                } => self.glance.draw(self, item, number, size, packets),
                Act::Rest => self.rest(),
            }
        }
    }
}

/// Which of these formats the device plays.
fn answer(formats: &[String]) -> Vec<bool> {
    let plays =
        |format: &String| catalog::device().is_none_or(|device| choice::plays(device, format));
    formats.iter().map(plays).collect()
}

impl Role {
    /// The role with this number, as `Native.kt` counts them.
    pub fn new(number: i32) -> Option<Self> {
        [Self::Engine, Self::Picture, Self::Sound]
            .get(usize::try_from(number).ok()?)
            .copied()
    }
}
