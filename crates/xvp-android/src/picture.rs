//! The thread that shows the pictures.
//!
//! It asks the shared [`Projector`] what to do, and does it with the decoders and the
//! windows of Android. Most of the time it sleeps: until a decoder calls, until the next
//! picture is due, or until somebody sends something.

mod artist;
mod easel;
mod eye;
mod maker;

use crate::{
    catalog,
    choice::{self, Choice},
    display, engine,
    jni::attached,
    log::{self, Level},
    machine::{Machine, Order},
    ndk::{self, Window},
    stage::{Note, Stage},
    track::{Setup, Value, unpacked},
    vote::Vote,
    window::Seat,
    wire,
    worker::Tray,
};
use artist::Artist;
use easel::Easel;
use maker::Maker;
pub use maker::Opened;
use std::{sync::Arc, time::Duration};
use xvp_core::file::Track;
use xvp_native::{
    playback::Lane,
    render::{Fault, Instant, Mail, Message, Projector, Wish},
};

const LANE: Lane = Lane::Picture;
/// The one that had a window before gets this long to leave it.
const TURN: Duration = Duration::from_secs(1);

/// Show the pictures of a player until it is closed.
pub fn run(stage: &Arc<Stage>) {
    let mut half = Half::new(stage.clone());
    while !stage.is_closed() {
        half.work();
    }
    half.leave();
    let tray = half.tray.clone();
    // This gives back the decoder and the window.
    drop(half);
    tray.finish();
}

struct Half {
    stage: Arc<Stage>,
    projector: Projector<Maker>,
    mail: Vec<(Instant, Mail<Note>)>,
    tray: Tray,
    /// The window that the app wants, and its number.
    window: Option<Window>,
    number: u32,
    /// The number of the window that the renderer knows, if it can use one.
    used: Option<u32>,
    /// The number of the window for which somebody waits until it is free.
    awaited: Option<u32>,
    /// How fast playback goes, or zero if it stands still.
    rate: f64,
    /// How many pictures a second the window and the decoder know of.
    voted: Option<(u32, Vote)>,
    hurried: f32,
    /// How the pictures look that the display has.
    shape: Option<wire::Shape>,
    /// The last refresh of the display that the renderer knows.
    refresh: Option<Instant>,
    /// What the engine knows: how many orders this half has carried out, and how many that
    /// were when the display got a picture last.
    told: (u32, u32),
    /// How many pictures the renderer has given away that nobody painted in time.
    skipped: u64,
}

impl Half {
    fn new(stage: Arc<Stage>) -> Self {
        display::ask();
        Self {
            stage,
            projector: Projector::new(ndk::now()),
            mail: Vec::new(),
            tray: Tray::new(c"xvp.pictures", attached),
            window: None,
            number: 0,
            used: None,
            awaited: None,
            rate: 0.,
            voted: None,
            hurried: 0.,
            shape: None,
            refresh: None,
            told: (0, 0),
            skipped: 0,
        }
    }

    /// Do everything that there is to do, and sleep until there is more.
    fn work(&mut self) {
        let now = ndk::now();
        self.projector.woke(now);
        self.stage.collect(LANE, now, &mut self.mail);
        let mut mail = std::mem::take(&mut self.mail);
        for (moment, letter) in mail.drain(..) {
            match letter {
                Mail::Note(note) => self.hear(note, moment),
                Mail::Stopped => self.projector.thaw(now),
            }
        }
        self.mail = mail;
        self.settle(now);
        self.look_at_display(now);
        self.projector.work(now);
        self.pass_on();
        self.vote();
        // Some time has gone by.
        let now = ndk::now();
        let deadline = self.projector.deadline(now);
        self.report();
        let left = deadline.map(|at| Duration::from_nanos(at.since(now).max(0).cast_unsigned()));
        self.stage.bell(LANE).sleep(left);
    }

    fn hear(&mut self, note: Note, now: Instant) {
        match note {
            Note::Player(message) => {
                if let Message::Clock { rate, .. } = message {
                    self.rate = rate;
                }
                self.projector.take(message, now);
            }
            Note::Word(word) => self.projector.hear(word, now),
            Note::Hold(number) => self.projector.hold(number, now),
            Note::Window(number, window) => (self.number, self.window) = (number, window),
            Note::Eye(number, opened) => {
                let maker =
                    opened.map(|opened| Maker::new(*opened, self.tray.clone(), self.stage.host()));
                self.hurried = 0.;
                self.projector.opened(number, maker, now);
            }
            Note::Seat(number, seat) => {
                self.awaited.take_if(|awaited| *awaited == number);
                let seat = seat.filter(|_| number == self.number);
                // Otherwise `settle` finds something else for it.
                let maker = self.projector.decoder().filter(|maker| can_move(maker));
                if let (Some(seat), Some(maker)) = (seat, maker) {
                    maker.sit(seat, self.stage.host());
                }
            }
            Note::Rest => self.projector.rest(),
            // These are for the sound.
            Note::Cue(_)
            | Note::Voice(..)
            | Note::Device(..)
            | Note::Volume
            | Note::Effects
            | Note::Route => {}
        }
    }

    /// Bring the decoder to the window that the app wants, and tell the renderer whether
    /// it can be used.
    fn settle(&mut self, now: Instant) {
        let is_ready = match (self.projector.decoder(), &self.window) {
            // The next decoder takes it.
            (None, window) => window.is_some(),
            (Some(maker), window) if maker.window() == *window => window.is_some(),
            (Some(maker), window) => {
                let can_move = can_move(maker);
                let next = window.as_ref().filter(|_| can_move);
                let player = self.stage.number();
                let seat = next.and_then(|window| Seat::take(window, player, Duration::ZERO));
                let place = maker.window();
                let host = self.stage.host();
                if let Some(place) = &place {
                    // Whatever comes there next has a rate of its own.
                    place.set_rate(0., false);
                }
                if let Some(seat) = seat {
                    maker.sit(seat, host);
                    true
                } else {
                    // Somebody waits for the last one to be free, so that cannot wait for
                    // the next one. If this one cannot get there, another one has to.
                    if place.is_some() || (window.is_some() && !can_move) {
                        maker.stand(can_move, || host.placeholder());
                    }
                    if window.is_some() && can_move {
                        self.wait_for_window();
                    }
                    false
                }
            }
        };
        let used = is_ready.then_some(self.number);
        if self.used != used {
            self.used = used;
            self.projector.window(is_ready, now);
        }
    }

    /// Another player still shows something there.
    fn wait_for_window(&mut self) {
        let number = self.number;
        let Some(window) = &self.window else {
            return;
        };
        if self.awaited.replace(number) == Some(number) {
            return;
        }
        let (stage, window) = (self.stage.clone(), window.clone());
        let then = move |seat| stage.send(LANE, Note::Seat(number, seat));
        self.take_seat(window, then);
    }

    /// Nothing is shown any more.
    fn leave(&mut self) {
        if let (Some(_), Some(window)) = (self.voted, &self.window) {
            window.set_rate(0., false);
        }
    }

    /// Know when the display shows the next pictures.
    fn look_at_display(&mut self, now: Instant) {
        if let Some((at, period)) = display::last()
            && self.refresh != Some(at)
        {
            self.refresh = Some(at);
            self.projector.refresh(at, period);
        }
        if self.rate > 0. && display::is_old(now) {
            display::ask();
        }
    }

    /// Tell the others what they have to know or to do.
    fn pass_on(&mut self) {
        while let Some(cue) = self.projector.cue() {
            self.stage.send(Lane::Sound, Note::Cue(cue));
        }
        if let Some(wish) = self.projector.wish() {
            self.open(wish);
        }
        if self.projector.asks(ndk::now()) {
            self.stage.tell(engine::Note::Supply(LANE));
        }
        if let Some(complaint) = self.projector.complaint() {
            self.stage.tell(engine::Note::Complaint(LANE, complaint));
        }
        if let Some(height) = self.projector.overload() {
            self.stage.tell(engine::Note::Overload(height));
        }
        let shape = self.projector.decoder().and_then(|maker| maker.shown());
        if let Some(shape) = shape.filter(|shape| self.shape != Some(*shape)) {
            self.shape = Some(shape);
            self.stage.tell(engine::Note::Shape(shape));
        }
    }

    /// Somebody has to open a decoder.
    fn open(&self, wish: Wish) {
        let (stage, tray) = (self.stage.clone(), self.tray.clone());
        let finish = move |seat: Result<Option<Seat>, Fault>| {
            let opened = seat.and_then(|seat| open(&stage, &wish, seat, &tray));
            stage.send(LANE, Note::Eye(wish.number, opened.map(Box::new)));
        };
        match self.window.clone() {
            Some(window) => {
                self.take_seat(window, move |seat| {
                    finish(seat.ok_or(Fault::Busy).map(Some));
                });
            }
            None => self.tray.put(move || finish(Ok(None))),
        }
    }

    /// Take a window as soon as it is free, on another thread.
    fn take_seat(&self, window: Window, then: impl FnOnce(Option<Seat>) + Send + 'static) {
        let (tray, player) = (&self.tray, self.stage.number());
        take_seat(tray, window, player, ndk::now() + TURN, then);
    }

    /// Say how many pictures a second there are, so that the display can choose a rate that
    /// fits and the decoder is fast enough.
    fn vote(&mut self) {
        let Some(maker) = self.projector.decoder() else {
            return;
        };
        let rate = (maker.track().rate * self.rate) as f32;
        if rate > 0. && self.hurried != rate {
            self.hurried = rate;
            maker.hurry(rate);
        }
        let vote = Vote::new(rate, self.stage.film_rate());
        let voted = self.used.map(|number| (number, vote));
        if voted.is_some() && self.voted != voted {
            self.voted = voted;
            if let Some(window) = &self.window {
                window.set_rate(vote.rate, vote.always);
            }
        }
    }

    /// Write down where playback is, and tell the engine if it waits for something.
    fn report(&mut self) {
        if let Some(maker) = self.projector.decoder() {
            self.skipped += maker.skipped();
        }
        let mut counts = self.projector.counts();
        counts.shown = counts.shown.saturating_sub(self.skipped);
        counts.dropped += self.skipped;
        self.stage.count(counts);
        let told = self.stage.report(|report| {
            self.projector.report(report);
            let maker = self.projector.decoder();
            if maker.is_some_and(|maker| !maker.has_landed(report.landed)) {
                report.landed = self.told.1;
            }
            (report.orders, report.landed)
        });
        if std::mem::replace(&mut self.told, told) != told {
            self.stage.wake();
        }
    }
}

/// Whether a decoder can go to another window while it works.
fn can_move(maker: &Maker) -> bool {
    maker.is_own() || catalog::can_move()
}

/// Take a window as soon as it is free, on the thread of the tray. Others can use the tray
/// in the meantime, since maybe one of them closes the decoder that is still there.
fn take_seat(
    tray: &Tray,
    window: Window,
    player: i64,
    until: Instant,
    then: impl FnOnce(Option<Seat>) + Send + 'static,
) {
    const NAP: Duration = Duration::from_millis(5);
    let again = tray.clone();
    tray.put(move || {
        let seat = Seat::take(&window, player, NAP);
        if seat.is_some() || ndk::now() >= until {
            then(seat);
        } else {
            take_seat(&again, window, player, until, then);
        }
    });
}

/// Open a decoder for the pictures that somebody wants to see.
fn open(stage: &Arc<Stage>, wish: &Wish, seat: Option<Seat>, tray: &Tray) -> Result<Opened, Fault> {
    if stage.is_closed() {
        return Err(Fault::Missing);
    }
    // The window can be gone by now. Then the decoder begins without one, and goes to the next
    // one later. If it is still there, the app cannot take it away before this seat is free.
    let seat = seat.filter(|seat| stage.is_shown_on(seat.window()));
    let device = catalog::wait().ok_or(Fault::Busy)?;
    let format = &wish.packet.format;
    let track = &format.track;
    let mut choices = choice::choices(device, track, stage.wants_software());
    let choice = choices.nth(wish.choice as usize).ok_or(Fault::Missing)?;
    let Choice::Device(decoder) = choice else {
        let artist = Artist::open(choice, track).map_err(|_| {
            stage.cannot_decode(choice.name(), track);
            Fault::Broken
        })?;
        let give_up = {
            let (stage, name) = (stage.clone(), choice.name().to_owned());
            move |track: &Track| stage.cannot_decode(&name, track)
        };
        let bell = stage.bell(LANE).clone();
        let easel = Easel::open(bell, format.clone(), artist, tray.clone(), give_up)?;
        stage.tell(engine::Note::Decoder(LANE, choice.name().to_owned()));
        return Ok(Opened::Own(easel, seat));
    };
    let bytes = wish.packet.data.bytes().ok_or(Fault::Broken)?;
    let bytes = unpacked(track, bytes).ok_or(Fault::Broken)?;
    let mut setup = Setup::new(track, &bytes, device.level).ok_or(Fault::Broken)?;
    let room = decoder.is_adaptive.then(|| {
        let (width, height) = stage.largest();
        (width.max(track.width), height.max(track.height))
    });
    if let Some(room) = room {
        setup.expect(track, room);
    }
    setup.at_least(c"max-input-size", stage.needed_input());
    if track.rate > 0. {
        let rate = Value::Real(track.rate as f32);
        setup.values.push((c"operating-rate", rate));
    }
    let placeholder = match seat {
        Some(_) => None,
        None => Some(stage.host().placeholder().ok_or(Fault::Busy)?),
    };
    let window = seat.as_ref().map(Seat::window);
    let window = window.or_else(|| placeholder.as_ref().map(|place| place.window()));
    let start = ndk::now();
    let mime = choice::type_of(decoder, track).ok_or(Fault::Broken)?;
    let order = Order {
        name: &decoder.name,
        mime,
        setup,
        window,
        level: device.level,
    };
    let machine = Machine::open(stage, stage.bell(LANE), order)?;
    let took = ndk::now().since(start) / 1_000_000;
    log::write(
        Level::Debug,
        format!("{} is open after {took} ms", decoder.name),
    );
    stage.tell(engine::Note::Decoder(LANE, decoder.name.clone()));
    Ok(Opened::Device(eye::Opened {
        machine,
        seat,
        placeholder,
        format: format.clone(),
        room,
        level: device.level,
    }))
}
