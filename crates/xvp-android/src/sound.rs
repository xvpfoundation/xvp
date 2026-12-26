//! The thread that plays the sound.
//!
//! It asks the shared [`Speaker`] what to do, and does it with the decoders and the sound
//! devices of Android. A device can hold up this thread for a second when the sound goes
//! from the speaker to a headset. The pictures go on in the meantime.

mod voice;

use crate::{
    bell::lock,
    catalog,
    choice::{self, Choice},
    engine,
    equalizer::{Equalizer, Gains},
    ffmpeg,
    host::{SoundDevice, usual_latency},
    jni::attached,
    log::{self, Level},
    machine::{Machine, Order},
    ndk,
    stage::{Note, Stage},
    track::{Setup, unpacked},
    wire::Effects,
    worker::Tray,
};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, Mutex},
    time::Duration,
};
pub use voice::Maker as Opened;
use voice::{Foreign, Maker, Own, Speech, Voice};
use xvp_core::time::Time;
use xvp_native::{
    playback::Lane,
    render::{Device, Fault, Instant, Latency, Mail, Need, Speaker, Wish, Word},
};

const LANE: Lane = Lane::Sound;

/// How long it took from a device to an ear, by the way that the sound went. All players
/// learn from each other.
static LATENCIES: Mutex<BTreeMap<i64, Duration>> = Mutex::new(BTreeMap::new());

/// Play the sound of a player until it is closed.
pub fn run(stage: &Arc<Stage>) {
    let mut half = Half::new(stage.clone());
    while !stage.is_closed() {
        half.work();
    }
    let trays = [half.decoders.clone(), half.devices.clone()];
    // This gives back the decoder and the device.
    drop(half);
    for tray in trays {
        tray.finish();
    }
}

struct Half {
    stage: Arc<Stage>,
    speaker: Speaker<Voice, Outlet>,
    mail: Vec<(Instant, Mail<Note>)>,
    /// A decoder and a device are opened at the same time.
    decoders: Tray,
    devices: Tray,
    /// Which way the sound goes.
    route: i64,
    /// How long that took, as far as everybody knows.
    latency: Option<Duration>,
    /// How time went by the last word.
    last: Option<Word>,
}

impl Half {
    fn new(stage: Arc<Stage>) -> Self {
        Self {
            stage,
            speaker: Speaker::default(),
            mail: Vec::new(),
            decoders: Tray::new(c"xvp.voices", attached),
            devices: Tray::new(c"xvp.devices", attached),
            route: 0,
            latency: None,
            last: None,
        }
    }

    /// Do everything that there is to do, and sleep until there is more.
    fn work(&mut self) {
        let now = ndk::now();
        self.stage.collect(LANE, now, &mut self.mail);
        let mut mail = std::mem::take(&mut self.mail);
        for (moment, letter) in mail.drain(..) {
            match letter {
                Mail::Note(note) => self.hear(note, moment),
                Mail::Stopped => self.speaker.thaw(moment, now),
            }
        }
        self.mail = mail;
        self.speaker.work(now);
        self.pass_on();
        self.remember();
        // Some time has gone by, and a device can have taken a lot of it.
        let now = ndk::now();
        let deadline = self.speaker.deadline(now);
        let left = deadline.map(|at| Duration::from_nanos(at.since(now).max(0).cast_unsigned()));
        self.stage.bell(LANE).sleep(left);
    }

    fn hear(&mut self, note: Note, now: Instant) {
        match note {
            Note::Player(message) => self.speaker.take(message, now),
            Note::Cue(cue) => self.speaker.cue(cue, now),
            Note::Voice(number, opened) => {
                let voice = opened.map(|opened| {
                    let (maker, format) = *opened;
                    Voice::new(maker, format, self.decoders.clone(), self.stage.clone())
                });
                self.speaker.opened(number, voice, now);
            }
            Note::Device(number, opened) => {
                if let Some((_, route)) = &opened {
                    self.follow(*route);
                }
                let device = opened.map(|(device, route)| {
                    // These may have changed while it was opened.
                    device.volume(self.stage.volume());
                    let mut device = Outlet {
                        device: Some(device),
                        rate: 1.,
                        pitch: 1.,
                        equalizer: None,
                        tray: self.devices.clone(),
                    };
                    device.sound_like(&self.stage.effects());
                    (device, latency(route))
                });
                // Opening took a while, so this is not the moment from above.
                self.speaker.installed(number, device, ndk::now());
            }
            Note::Volume => {
                let volume = self.stage.volume();
                for device in self.speaker.devices() {
                    device.with(|device| device.volume(volume));
                }
            }
            Note::Effects => {
                let effects = self.stage.effects();
                for device in self.speaker.devices() {
                    device.sound_like(&effects);
                }
            }
            Note::Route => {
                let mut devices = self.speaker.devices();
                let route = devices
                    .next()
                    .and_then(|device| device.with(|device| device.route()));
                drop(devices);
                if let Some(route) = route {
                    self.follow(route);
                }
            }
            Note::Rest => self.speaker.rest(),
            // These are for the pictures.
            Note::Word(_) | Note::Hold(_) | Note::Window(..) | Note::Seat(..) | Note::Eye(..) => {}
        }
    }

    /// The sound goes this way from now on. A device says so whenever it starts, and then
    /// nothing has changed. But if it did, nobody knows any more how long the sound takes.
    fn follow(&mut self, route: i64) {
        if route != 0 && route != self.route {
            self.route = route;
            self.latency = None;
            self.speaker.rerouted(latency(route), ndk::now());
        }
    }

    /// Tell the others what they have to know or to do.
    fn pass_on(&mut self) {
        while let Some(word) = self.speaker.word() {
            self.compare(&word);
            self.stage.send(Lane::Picture, Note::Word(word));
        }
        if let Some(wish) = self.speaker.wish() {
            let stage = self.stage.clone();
            self.decoders.put(move || {
                let opened = if stage.is_closed() {
                    Err(Fault::Missing)
                } else {
                    open(&stage, &wish)
                };
                let format = wish.packet.format;
                let opened = opened.map(|maker| Box::new((maker, format)));
                stage.send(LANE, Note::Voice(wish.number, opened));
            });
        }
        if let Some(need) = self.speaker.need() {
            let stage = self.stage.clone();
            self.devices.put(move || install(&stage, need));
        }
        if self.speaker.asks(ndk::now()) {
            self.stage.tell(engine::Note::Supply(LANE));
        }
        if let Some(complaint) = self.speaker.complaint() {
            self.stage.tell(engine::Note::Complaint(LANE, complaint));
        }
    }

    /// Whoever sees a film jump can find out here why.
    fn compare(&mut self, word: &Word) {
        const MUCH: Time = Time::from_millis(30);
        let last = self.last.replace(word.clone());
        let Some(last) = last.filter(|last| last.turn == word.turn && last.clock.is_running())
        else {
            return;
        };
        // By then, a clock that goes there gently has arrived.
        let soon = ndk::now() + Duration::from_secs(1);
        let off = word.clock.position(soon) - last.clock.position(soon);
        if last.rate == word.rate && !off.is_near(Time::ZERO, MUCH) {
            let off = (off.as_seconds() * 1000.).round();
            let pace = word.clock.line().rate / word.rate * 100.;
            log::write(
                Level::Debug,
                format!("The sound is {off} ms ahead of the clock, and goes at {pace:.1} %"),
            );
        }
    }

    /// The next device on this way starts better with what this one has shown, and the engine
    /// has to pause so much earlier if the media does not come in time.
    fn remember(&mut self) {
        let Some(latency) = self.speaker.latency() else {
            return;
        };
        if self.latency.replace(latency) != Some(latency) {
            lock(&LATENCIES).insert(self.route, latency);
            self.stage.tell(engine::Note::Latency(latency));
            let (latency, route) = (latency.as_millis(), self.route);
            log::write(
                Level::Debug,
                format!("On way {route:#x} the sound takes {latency} ms"),
            );
        }
    }
}

/// How long it takes to an ear on this way.
fn latency(route: i64) -> Latency {
    Latency {
        guess: usual_latency(route),
        known: lock(&LATENCIES).get(&route).copied(),
    }
}

/// A sound device that is closed on another thread, because that can take a while.
struct Outlet {
    /// None once it is closed.
    device: Option<SoundDevice>,
    /// How fast it plays, and how much higher that is.
    rate: f64,
    pitch: f64,
    /// None while it changes nothing. Then the device gets the tape itself.
    equalizer: Option<Equalizer>,
    tray: Tray,
}

impl Outlet {
    fn with<T>(&mut self, run: impl FnOnce(&mut SoundDevice) -> T) -> Option<T> {
        self.device.as_mut().map(run)
    }

    /// The app wants this sound from now on.
    fn sound_like(&mut self, effects: &Effects) {
        let pitch = 2_f64.powf(effects.pitch / 12.);
        if self.pitch != pitch {
            self.pitch = pitch;
            self.speed(self.rate);
        }
        let mut gains = Gains::default();
        for (gain, wanted) in gains.iter_mut().zip(&effects.gains) {
            *gain = *wanted as f32;
        }
        match &mut self.equalizer {
            Some(equalizer) => equalizer.set(gains),
            None if gains == Gains::default() => (),
            None => {
                self.equalizer = self.device.as_ref().map(|device| {
                    // It starts from the sound as it is, or the change would click.
                    let mut equalizer = Equalizer::new(device.shape, Gains::default());
                    equalizer.set(gains);
                    equalizer
                });
            }
        }
    }
}

impl Device for Outlet {
    fn write(&mut self, memory: &[u8], range: Range<usize>) -> Option<usize> {
        self.equalizer.take_if(|equalizer| equalizer.is_idle());
        let device = self.device.as_mut()?;
        let Some(equalizer) = &mut self.equalizer else {
            return device.write(memory, range);
        };
        equalizer.write(&memory[range], |memory, range| device.write(memory, range))
    }

    fn play(&mut self) {
        self.with(SoundDevice::play);
    }

    fn clear(&mut self) {
        self.with(SoundDevice::clear);
        if let Some(equalizer) = &mut self.equalizer {
            equalizer.clear();
        }
    }

    fn speed(&mut self, rate: f64) -> bool {
        self.rate = rate;
        let pitch = self.pitch;
        self.with(|device| device.speed(rate, pitch))
            .unwrap_or(false)
    }

    fn heard(&mut self) -> Option<(u64, Instant)> {
        self.with(SoundDevice::heard)?
    }

    fn taken(&mut self) -> u64 {
        self.with(SoundDevice::taken).unwrap_or(0)
    }
}

impl Drop for Outlet {
    fn drop(&mut self) {
        if let Some(device) = self.device.take() {
            self.tray.put(move || drop(device));
        }
    }
}

/// Open a sound device.
fn install(stage: &Stage, need: Need) {
    if stage.is_closed() {
        return;
    }
    let start = ndk::now();
    let device = stage.host().sound(need.shape).map(|device| {
        let route = device.route();
        (device, route)
    });
    let took = ndk::now().since(start) / 1_000_000;
    let (level, line) = match device {
        Some(_) => (
            Level::Debug,
            format!("A sound device is open after {took} ms"),
        ),
        None => (
            Level::Warning,
            format!("No sound device for {:?}", need.shape),
        ),
    };
    log::write(level, line);
    stage.send(LANE, Note::Device(need.number, device));
}

/// Open a decoder for the sound that somebody wants to hear.
fn open(stage: &Arc<Stage>, wish: &Wish) -> Result<Maker, Fault> {
    let device = catalog::wait().ok_or(Fault::Busy)?;
    let track = &wish.packet.format.track;
    let mut choices = choice::choices(device, track, stage.wants_software());
    let choice = choices.nth(wish.choice as usize).ok_or(Fault::Missing)?;
    let name = choice.name().to_owned();
    let give_up = |fault| {
        stage.cannot_decode(&name, track);
        fault
    };
    let maker = match choice {
        Choice::Own => Maker::Own(Box::new(Own::open(track).map_err(give_up)?)),
        Choice::Ffmpeg => {
            let library = ffmpeg::library().ok_or(Fault::Missing)?;
            let foreign = Foreign::open(library, track).map_err(give_up)?;
            Maker::Ffmpeg(Box::new(foreign))
        }
        Choice::Device(decoder) => {
            let bytes = wish.packet.data.bytes().ok_or(Fault::Broken)?;
            let bytes = unpacked(track, bytes).ok_or(Fault::Broken)?;
            let mut setup = Setup::new(track, &bytes, device.level).ok_or(Fault::Broken)?;
            setup.at_least(c"max-input-size", stage.needed_input());
            let order = Order {
                name: &decoder.name,
                mime: choice::type_of(decoder, track).ok_or(Fault::Broken)?,
                setup,
                window: None,
                level: device.level,
            };
            let start = ndk::now();
            let machine = Machine::open(stage, stage.bell(LANE), order)?;
            let took = ndk::now().since(start) / 1_000_000;
            log::write(Level::Debug, format!("{name} is open after {took} ms"));
            Maker::Device(Box::new(Speech::new(machine, device.level)))
        }
    };
    stage.tell(engine::Note::Decoder(LANE, name));
    Ok(maker)
}
