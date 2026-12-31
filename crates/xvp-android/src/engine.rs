//! What is open, what comes after it, and what Kotlin hears of both.
//!
//! This is what the engine thread does, apart from waiting and from what only the system can
//! do. So a test can play a film without a device.

mod ads;
mod scripts;

use crate::{
    choice,
    memory::{self, Seat},
    wire::{self, Command, Drawn, Opening, Script, Shape, Small, Wishes},
};
use ads::Ads;
use scripts::{Load, Scripts};
use std::{collections::VecDeque, time::Duration};
use xvp_core::{
    captions::Cue,
    engine::{Error, Making, Preferences, Subtitle},
    history::History,
    reading::Reading,
    time::Time,
};
use xvp_native::{
    playback::{Event, Health, Lane, News, Offer, Packet, Preview, Readers, Source, Status},
    render::{Complaint, Director, Errand, Heard, Message, Moment, Trouble},
};

/// The end that a file states and the end of its last picture can be this far apart.
const ROUNDING: Time = Time::from_millis(1);
/// By so many bytes one can tell what a file is.
const HEAD: usize = 64;
/// Nobody sees whether a subtitle is this much late, and to look more often is of no use
/// while the clock is about to start.
const LEAST: Duration = Duration::from_millis(5);

/// Something that happened on another thread.
#[derive(Debug)]
pub enum Note {
    /// Kotlin wants something, or somebody tells how a download goes.
    Command(Command),
    /// A part of a download.
    Received {
        /// The item that it belongs to.
        item: u32,
        /// The download.
        id: u32,
        /// The next bytes.
        bytes: Vec<u8>,
    },
    /// The answer to [`Act::Inspect`].
    Inspected {
        /// The item that asked.
        item: u32,
        /// The ad in it that asked, if it was one.
        ad: Option<u32>,
        /// For each format, whether the device plays it.
        answers: Vec<bool>,
    },
    /// A half wants more packets.
    Supply(Lane),
    /// Something went wrong in a half.
    Complaint(Lane, Complaint),
    /// Pictures of this height are too much for the device.
    Overload(u32),
    /// It takes this long until something is heard, the way that the sound goes now.
    Latency(Duration),
    /// Whether there is something to show pictures on.
    Window(bool),
    /// The pictures that the display gets look like this from now on.
    Shape(Shape),
    /// This decoder works from now on.
    Decoder(Lane, String),
    /// A decoder or a sound device gave up, for the reason behind it.
    GaveUp(String, String),
    /// The answer to [`Act::Draw`].
    Drawn {
        /// The item.
        item: u32,
        /// The question.
        number: u32,
        /// How large the picture is, and its pixels. None if nobody could make it.
        picture: Option<(Shape, Vec<u8>)>,
    },
}

/// Something for another thread to do.
#[derive(Debug, PartialEq)]
pub enum Act {
    /// Tell Kotlin this.
    Tell(Vec<u8>),
    /// Find out which of these formats the device plays.
    Inspect {
        /// Who asks.
        item: u32,
        /// The ad in it that asks, if it is one.
        ad: Option<u32>,
        /// MIME types.
        formats: Vec<String>,
    },
    /// Read from the file of an item. Kotlin does it for everything else.
    Read {
        /// The item.
        item: u32,
        /// Names it like a download.
        id: u32,
        /// The first and the last byte, or all of them.
        range: Option<(u64, u64)>,
    },
    /// Give that up.
    Stop {
        /// The item.
        item: u32,
        /// What to give up.
        id: u32,
    },
    /// Nobody needs the file of this item any more.
    Forget(u32),
    /// Make a small picture out of these. If there are none, nobody wants one any more.
    Draw {
        /// The item.
        item: u32,
        /// Names the question.
        number: u32,
        /// No side of the picture has more pixels.
        size: u32,
        /// The last one is the picture, and the others are what it needs.
        packets: Vec<Packet>,
    },
    /// Let go of the decoders and devices. Nothing is open any more.
    Rest,
}

/// Where playback is, for whoever wants to know at any time.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// The last command that has moved the show.
    pub number: u32,
    /// Where that is.
    pub show: Spot,
    /// Where the ad is that a viewer sees.
    pub ad: Option<Spot>,
}

/// A position that the halves know, or will know.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Before a half has carried out this order for the clock, its position is still the one
    /// from before. None if they play something else.
    pub order: Option<u32>,
    /// Where it is until then.
    pub goal: Time,
    /// What the halves call the start of it.
    pub offset: Time,
}

/// Everything about an item that is open.
struct Show {
    item: u32,
    director: Director,
    /// What plays in between, in the place of it.
    ads: Ads,
    /// The address of the file that it is, if the bytes come from this device.
    file: Option<String>,
    status: Status,
    /// Where it ends, unless it is live.
    end: Option<Time>,
    /// The viewer wants to stop here, as if it ended here, and whether that is so.
    stop: Option<Time>,
    is_stopped: bool,
    /// This part of it plays again and again.
    repeat: Option<(Time, Time)>,
    /// It goes back to the start of that, once there were more orders for the clock than so
    /// many.
    returning: Option<u32>,
    /// How fast it plays when it does.
    rate: f64,
    /// What the player chooses by.
    preferences: Preferences,
    /// Set once somebody wanted to play it.
    seat: Option<Seat>,

    /// What there is to choose from, once that is known.
    offer: Option<Offer>,
    /// The subtitles in there, and then those in files of their own.
    texts: Vec<Subtitle>,
    scripts: Scripts,
    /// Which sound can be heard.
    sound: Option<usize>,
    /// What the viewer chose to read, which can be nothing. None if the rules decide.
    chosen: Option<Option<usize>>,
    /// The other language, inside the film or in a file.
    second: Option<usize>,
    /// Show subtitles so much later.
    delay: Time,
    /// The subtitles that are on, once somebody has decided.
    text: Option<Option<usize>>,
    /// Something has changed that the decision depends on.
    is_open: bool,
    /// What the player shows of the subtitles in the media, and whether Kotlin knows it.
    cues: [Vec<Cue>; 2],
    has_new_cues: bool,
    drawn: Drawn,
    /// The last question for a small picture, how large that can be, and whether nobody has
    /// answered it yet.
    preview: (u32, u32, bool),
    /// When something happens at a place that playback gets to.
    alarm: Option<Duration>,

    /// The last command that has moved it. All news are about what came after this one.
    number: u32,
    /// A later one that is not carried out yet, because many of them in a row are one. The
    /// clock goes there with a later order than this one.
    pending: Option<(u32, u32)>,
    /// The status that Kotlin knows, and the command that it belongs to.
    told: Option<(Status, u32)>,
    /// Kotlin waits to hear that the last command is carried out.
    is_owed: bool,
    /// The viewer has seen or heard something of it.
    has_begun: bool,
    /// The decoder or device that gave up last, and why.
    trouble: Option<(String, String)>,
    /// The formats that it asked for, and then those of them that nothing here decodes.
    formats: Vec<String>,
    /// The first bytes of its file, and the load that brings them. If nobody reads it, they say
    /// whether the add-on would.
    head: (Option<u32>, Vec<u8>),
    /// The first order for the clock that belongs to it.
    first: u32,
    /// The shape of its pictures, if Kotlin knows it.
    shape: Option<Shape>,
    /// A half cannot play it right behind the show before, so it waits until that is over.
    waits: bool,
}

impl Show {
    fn new(opening: Opening, readers: Option<&Readers>) -> Self {
        let mut preferences = preferences(&opening.wishes);
        preferences.embedded_fonts = opening.embedded_fonts;
        let is_local = opening.address.file.is_some();
        let address = opening.address.text;
        let source = Source {
            address: address.clone(),
            backups: opening.backups,
            kind: opening.kind,
            start: opening.start,
            nearby: is_local,
            date: opening.date,
            client_data: opening.client_data,
            breaks: opening.breaks,
        };
        let ads = Ads::new(&source, preferences.clone());
        let mut director = Director::new(source, preferences.clone());
        if let Some(readers) = readers {
            director.invite(readers.clone());
        }
        Self {
            item: opening.item,
            ads,
            director,
            file: is_local.then_some(address),
            status: Status::Loading,
            end: None,
            stop: opening.end,
            is_stopped: false,
            repeat: None,
            returning: None,
            rate: opening.rate,
            preferences,
            seat: None,
            offer: None,
            texts: Vec::new(),
            scripts: Scripts::new(opening.scripts),
            sound: None,
            chosen: None,
            second: None,
            delay: Time::ZERO,
            text: None,
            is_open: true,
            cues: Default::default(),
            has_new_cues: false,
            drawn: Drawn::default(),
            preview: (0, 0, false),
            alarm: None,
            number: opening.item,
            pending: None,
            told: None,
            is_owed: true,
            has_begun: false,
            trouble: None,
            formats: Vec::new(),
            head: (None, Vec::new()),
            first: 0,
            shape: None,
            waits: false,
        }
    }

    fn tell(&self, message: &wire::Message<'_>) -> Act {
        Act::Tell(message.write(self.item))
    }

    /// The viewer wants to see it.
    fn play(&mut self, pauses: u32, moment: Moment) {
        self.sit(moment);
        self.director.play(pauses, moment);
    }

    /// It counts among the players that share the memory.
    fn sit(&mut self, moment: Moment) {
        self.seat.get_or_insert_with(Seat::new);
        self.share(moment);
    }

    /// Take no more than its share of the memory, which changes with the other players.
    fn share(&mut self, moment: Moment) {
        let memory = Some(memory::share(self.seat.as_ref()));
        if self.preferences.memory != memory {
            self.preferences.memory = memory;
            let preferences = self.preferences.clone();
            self.director.handle(Event::Prefer(preferences), moment);
        }
        self.ads.share(moment);
    }

    /// How it is for the viewer.
    fn status(&self) -> Status {
        match self.status {
            Status::Failed => Status::Failed,
            _ if self.is_stopped => Status::Ended,
            Status::Playing if self.waits_for_ad() => Status::Buffering,
            status => status,
        }
    }

    /// Do what the engine wants from others, until it wants nothing more. If the viewer wants
    /// to play, this has the number of the last pause.
    fn work(
        &mut self,
        reading: &Reading,
        plays: Option<u32>,
        moment: Moment,
        acts: &mut VecDeque<Act>,
    ) {
        if let Some(position) = self.place(moment) {
            self.turn(position, plays, moment);
        }
        self.settle();
        loop {
            while let Some(errand) = self.director.errand() {
                self.run(errand, plays, moment, acts);
            }
            if self.play_ads(reading, moment, acts) {
                continue;
            }
            // The rules want to know all of what was told together.
            if !self.choose_text(reading, moment, acts) {
                break;
            }
        }
        while let Some((id, address)) = self.scripts.load(moment.now) {
            let message = wire::Message::Script { id, address };
            acts.push_back(Act::Tell(message.write(self.item)));
        }
        let place = self.place(moment);
        let size = self.shape.map(|shape| (shape.width, shape.height));
        self.scripts.fit(size);
        // After a seek the film can show new words before the clock confirms the new place.
        let at = place.or_else(|| {
            (self.has_new_cues && !self.ads.is_shown()).then(|| self.director.position(moment))
        });
        if let Some(position) = at
            && self.scripts.show(position).is_some()
        {
            self.has_new_cues = true;
        }
        if std::mem::take(&mut self.has_new_cues) {
            let [first, second] = self.scripts.shown();
            // Only one of them has something.
            let first = if first.is_empty() {
                &self.cues[0]
            } else {
                first
            };
            let second = if second.is_empty() {
                &self.cues[1]
            } else {
                second
            };
            // Nobody reads what belongs to the film while an ad is over it.
            let (first, second) = match self.ads.cues() {
                Some(first) => (first, &[][..]),
                None => (first.as_slice(), second.as_slice()),
            };
            self.drawn.renew(first.iter().chain(second));
            let drawn = &self.drawn;
            acts.push_back(self.tell(&wire::Message::Cues {
                first,
                second,
                drawn,
            }));
        }
        self.alarm = place.and_then(|position| self.wait(position, moment.now));
        // The status comes last, when Kotlin knows everything that belongs to it. After a
        // command Kotlin hears it again even if it is the same, because it does not believe
        // an older one any more.
        let status = (self.status(), self.subject());
        if self.told.replace(status) != Some(status) {
            let (status, number) = status;
            let news = &News::Status(status);
            acts.push_back(self.tell(&wire::Message::News { news, number }));
        }
    }

    /// Look around, if there is a reason. The halves can have carried out more orders.
    fn look(&mut self, moment: Moment, is_new: bool) {
        if is_new || self.deadline().is_some_and(|at| at <= moment.now) {
            self.director.look(moment);
            self.ads.look(moment, is_new);
        }
    }

    /// Know which command was carried out.
    fn settle(&mut self) {
        let placed = self.director.placed();
        if let Some((number, _)) = self.pending.take_if(|(_, before)| placed > *before) {
            self.number = number;
        }
    }

    /// Where the viewer is, unless the clock is about to go somewhere else, or an ad plays.
    fn place(&self, moment: Moment) -> Option<Time> {
        if self.ads.is_shown() {
            return None;
        }
        let known = self.first.max(self.director.placed());
        (known > 0 && moment.orders >= known).then(|| self.director.position(moment))
    }

    /// Whether something else can come right behind its last picture and its last sound.
    fn ends_plainly(&self) -> bool {
        let is_whole = self.stop.is_none() && self.repeat.is_none();
        let is_calm = !matches!(self.status, Status::Ended | Status::Failed);
        is_whole && is_calm && !self.ads.is_shown() && !self.director.player().has_ad_left()
    }

    /// Whether it can come right behind something else.
    fn begins_plainly(&self) -> bool {
        // If it waits for its server, the halves can still have enough of it. To take that back
        // would interrupt the show before.
        let is_well = match self.status {
            Status::Paused => true,
            Status::Reconnecting { .. } => self.director.is_behind(),
            _ => false,
        };
        is_well && !self.waits && !self.director.player().begins_with_ad()
    }

    /// Stop at the end of the part that the viewer wants, or go back to the start of one that
    /// repeats.
    fn turn(&mut self, position: Time, plays: Option<u32>, moment: Moment) {
        self.returning = self
            .returning
            .filter(|before| self.director.placed() <= *before);
        let is_over = self.status == Status::Ended;
        if self.returning.is_some()
            || self.is_stopped
            || !(is_over || self.status == Status::Playing)
        {
            return;
        }
        if let Some((from, to)) = self.repeat
            && (is_over || position >= to)
        {
            let Some(pauses) = plays else {
                return;
            };
            self.returning = Some(self.director.orders());
            self.director.handle(Event::Seek(from), moment);
            if is_over {
                self.director.play(pauses, moment);
            }
        } else if self.stop.is_some_and(|stop| position >= stop) {
            self.is_stopped = true;
            self.director.handle(Event::Pause, moment);
        }
    }

    /// When playback gets to the next place where something happens.
    fn wait(&self, position: Time, now: Duration) -> Option<Duration> {
        if self.status() != Status::Playing {
            return None;
        }
        let end = self.repeat.map(|(_, to)| to);
        let all = [end, self.stop, self.scripts.next(position)];
        let next = all.into_iter().flatten().filter(|at| *at > position);
        let left = (next.min()? - position).as_seconds() / self.rate;
        let left = Duration::try_from_secs_f64(left).ok()?;
        Some(now + left.max(LEAST))
    }

    /// When to look, if nothing else happens before.
    fn deadline(&self) -> Option<Duration> {
        let scripts = self.scripts.deadline();
        let ads = self.ads.deadline();
        let all = [self.director.deadline(), self.alarm, scripts, ads];
        all.into_iter().flatten().min()
    }

    /// Something happened to the download of a file with subtitles.
    fn hear_script(&mut self, id: u32, load: &Load<'_>, now: Duration, acts: &mut VecDeque<Act>) {
        let pictures = self.offer.as_ref().and_then(|offer| offer.pictures.last());
        let rate = pictures.and_then(|picture| picture.shape.frame_rate());
        if let Err((script, error)) = &self.scripts.hear(id, load, rate, self.end, now) {
            let script = *script;
            acts.push_back(self.tell(&wire::Message::Useless { script, error }));
            // The next best is shown in its place.
            let place = self.inside() + script;
            if self.chosen == Some(Some(place)) {
                self.chosen = None;
            }
            if self.second == Some(place) {
                self.second = None;
            }
            self.is_open = true;
        }
    }

    /// There is one more file with subtitles. If Kotlin knows already what there is to choose
    /// from, it hears of it anew.
    fn add_script(&mut self, script: Script, acts: &mut VecDeque<Act>) {
        self.scripts.add(script);
        if let Some(offer) = self.offer.take() {
            acts.push_back(self.tell(&wire::Message::Offer(&offer, self.scripts.all())));
            self.take_offer(offer);
        }
    }

    /// The command that the news are about.
    fn subject(&self) -> u32 {
        match self.pending {
            // Nothing comes after a failure, so no command is carried out any more.
            Some((number, _)) if self.status == Status::Failed => number,
            _ => self.number,
        }
    }

    /// A command moves it.
    fn move_with(&mut self, number: u32, before: Option<u32>) {
        self.is_owed = true;
        self.is_stopped = false;
        // Whoever comes back from the end begins once more.
        self.has_begun &= self.status != Status::Ended;
        match before {
            Some(before) => self.pending = Some((number, before)),
            None => self.number = number,
        }
    }

    fn run(
        &mut self,
        errand: Errand,
        plays: Option<u32>,
        moment: Moment,
        acts: &mut VecDeque<Act>,
    ) {
        let item = self.item;
        if let Errand::Fetch(fetch) = &errand
            && self.head.1.is_empty()
            && fetch.range.is_none_or(|(first, _)| first == 0)
        {
            self.head.0 = Some(fetch.id);
        }
        let act = match errand {
            Errand::Fetch(fetch) if self.file.as_deref() == Some(&*fetch.address) => {
                let (id, range) = (fetch.id, fetch.range);
                Act::Read { item, id, range }
            }
            Errand::Fetch(fetch) => self.tell(&wire::Message::Fetch(&fetch)),
            Errand::Cancel(id) => {
                // Only one of them knows it.
                if self.file.is_some() {
                    acts.push_back(Act::Stop { item, id });
                }
                self.tell(&wire::Message::Cancel(id))
            }
            Errand::Inspect(formats) => {
                self.formats.clone_from(&formats);
                Act::Inspect {
                    item,
                    ad: None,
                    formats,
                }
            }
            Errand::Tell(News::Status(status)) => {
                self.status = status;
                return;
            }
            Errand::Tell(News::Cues(cues)) => {
                self.cues[0] = cues;
                self.has_new_cues = true;
                return;
            }
            Errand::Tell(News::SecondCues(cues)) => {
                self.cues[1] = cues;
                self.has_new_cues = true;
                return;
            }
            Errand::Tell(News::Offer(offer)) => {
                let act = self.tell(&wire::Message::Offer(&offer, self.scripts.all()));
                self.take_offer(offer);
                act
            }
            Errand::Tell(News::Preview(preview)) => {
                let (number, size, is_open) = self.preview;
                match preview {
                    // Nobody looks any more.
                    _ if !is_open => return,
                    Some(Preview::Frames(packets)) => Act::Draw {
                        item,
                        number,
                        size,
                        packets,
                    },
                    preview => {
                        self.preview.2 = false;
                        let picture = preview.as_ref().map(Small::Image);
                        self.tell(&wire::Message::Preview { number, picture })
                    }
                }
            }
            Errand::Tell(News::Second(second)) => {
                return self.direct_ads(second, plays, moment, acts);
            }
            Errand::Tell(News::Declined(reason)) => {
                self.status = Status::Failed;
                let (number, missing) = (self.subject(), &*self.formats);
                self.tell(&wire::Message::Declined {
                    number,
                    reason,
                    missing,
                    needs_ffmpeg: choice::needs_ffmpeg(missing, &self.head.1),
                })
            }
            Errand::Tell(news) => {
                self.hear(&news);
                if let News::Failed(Error::Media(_)) = news
                    && let Some((name, detail)) = &self.trouble
                {
                    acts.push_back(self.tell(&wire::Message::Broken { name, detail }));
                }
                let (news, number) = (&news, self.subject());
                self.tell(&wire::Message::News { news, number })
            }
            Errand::Mute(format) => self.tell(&wire::Message::Mute(format.track.codec)),
        };
        acts.push_back(act);
    }

    fn hear(&mut self, news: &News) {
        match news {
            // Nothing else is told after one of these.
            News::Failed(_) => self.status = Status::Failed,
            News::Timeline { end, live, .. } => self.end = (!live).then_some(*end),
            News::Chosen {
                lane: Lane::Sound,
                choice,
            } => (self.sound, self.is_open) = (Some(*choice), true),
            _ => (),
        }
    }

    fn take_offer(&mut self, offer: Offer) {
        if let Some(previous) = &self.offer {
            // A new connection can number the tracks differently. Files stay at the end.
            let place = |at: usize| {
                let old = &previous.subtitles;
                let new = &offer.subtitles;
                if let Some(script) = at.checked_sub(old.len()) {
                    return Some(new.len() + script);
                }
                let track = old.get(at)?;
                if new.get(at) == Some(track) {
                    return Some(at);
                }
                new.iter().position(|one| one == track)
            };
            self.chosen = self.chosen.map(|one| one.and_then(place));
            self.second = self.second.and_then(place);
        }
        self.texts.clone_from(&offer.subtitles);
        let scripts = self.scripts.all().iter().map(|script| Subtitle {
            label: script.label.clone(),
            language: script.language.clone(),
            codec: "",
            forced: script.forced,
            making: Making::default(),
            captions: script.captions,
            inside: None,
        });
        self.texts.extend(scripts);
        self.offer = Some(offer);
        // Another connection can count in another way.
        (self.text, self.is_open) = (None, true);
    }

    /// How many of the subtitles are in the media.
    fn inside(&self) -> usize {
        let offer = self.offer.as_ref();
        offer.map_or(0, |offer| offer.subtitles.len())
    }

    /// The viewer chose what to read.
    fn read(
        &mut self,
        choice: Option<Option<usize>>,
        second: Option<usize>,
        delay: Time,
        moment: Moment,
    ) {
        let known = |at: &usize| *at < self.texts.len();
        self.chosen = choice.map(|one| one.filter(known));
        self.is_open = true;
        let second = second.filter(known);
        if self.second != second || self.delay != delay {
            (self.second, self.delay) = (second, delay);
            self.show_text(moment);
        }
    }

    /// Settle which subtitles are on, and whether that is something new.
    fn choose_text(&mut self, reading: &Reading, moment: Moment, acts: &mut VecDeque<Act>) -> bool {
        let Some(offer) = self.offer.as_ref().filter(|_| self.is_open) else {
            return false;
        };
        let text = match self.chosen {
            Some(chosen) => chosen,
            None => {
                let sound = self.sound.and_then(|at| offer.sounds.get(at));
                let is_useless = |at: usize| {
                    let script = at.checked_sub(self.inside());
                    script.is_some_and(|script| self.scripts.is_useless(script))
                };
                // Another file can have the same language.
                let texts = self.texts.iter().enumerate();
                let texts = texts.filter(|(at, _)| !is_useless(*at));
                let (places, texts): (Vec<_>, Vec<_>) =
                    texts.map(|(at, text)| (at, text.clone())).unzip();
                let text = reading.pick(&texts, sound.map_or("", |sound| &sound.language));
                text.map(|text| places[text])
            }
        };
        self.is_open = false;
        if self.text == Some(text) {
            return false;
        }
        self.text = Some(text);
        self.show_text(moment);
        acts.push_back(self.tell(&wire::Message::Subtitles(text)));
        true
    }

    fn show_text(&mut self, moment: Moment) {
        let (inside, delay) = (self.inside(), self.delay);
        let text = self.text.flatten();
        let second = self.second.filter(|at| Some(*at) != text);
        let scripts = [text, second].map(|track| track.and_then(|at| at.checked_sub(inside)));
        self.scripts.choose(scripts, delay);
        let [choice, other] = [text, second].map(|track| track.filter(|at| *at < inside));
        self.director
            .handle(Event::Subtitle { choice, delay }, moment);
        if let Some(offer) = &self.offer {
            let choice =
                other.filter(|&at| offer.two_subtitles || offer.subtitles[at].inside.is_some());
            self.director
                .handle(Event::SecondSubtitle { choice, delay }, moment);
        }
    }

    /// What the app, the screen and the device allow has changed.
    fn prefer(&mut self, preferences: Preferences, moment: Moment) {
        self.is_open = true;
        let preferences = Preferences {
            memory: self.preferences.memory,
            embedded_fonts: self.preferences.embedded_fonts,
            ..preferences
        };
        if self.preferences != preferences {
            self.ads.prefer(&preferences, moment);
            self.preferences = preferences.clone();
            self.director.handle(Event::Prefer(preferences), moment);
        }
    }

    /// Whether the device has a network. A file on the device needs none, but its ads do.
    fn online(&mut self, is_online: bool, moment: Moment) {
        if self.file.is_none() {
            let event = Event::Network { away: !is_online };
            self.director.handle(event, moment);
        }
        self.ads.online(is_online, moment);
    }

    /// The sound comes so much later than the pictures, or earlier if this is negative.
    fn delay(&mut self, delay: Time, moment: Moment) {
        self.director.delay(delay, moment);
        self.ads.delay(delay, moment);
    }

    /// Whether what comes next can begin to load, because all that is left of this is here.
    fn is_ending(&self, moment: Moment) -> bool {
        let is_near = || self.director.player().is_ending_by(self.stop);
        self.status() == Status::Ended || moment.orders >= self.first && is_near()
    }

    /// For how long the viewer sees or hears something already, if that begins now. An ad
    /// counts, too. A picture can be there before the clock runs. Sound is there when it does,
    /// because the clock waits for the device.
    fn begin(&mut self, landed: u32, moment: Moment) -> Option<Duration> {
        if self.has_begun || self.pending.is_some() {
            return None;
        }
        let (front, first) = self.stands();
        let known = first.max(front.placed());
        let runs = known > 0 && moment.orders >= known;
        // An ad plays as it is.
        let rate = if self.ads.is_shown() { 1. } else { self.rate };
        let way = runs
            .then(|| (front.position(moment) - front.goal()).as_seconds() / rate)
            .and_then(|way| Duration::try_from_secs_f64(way).ok())
            .filter(|way| !way.is_zero());
        let is_seen = landed >= first && front.is_there(landed);
        self.has_begun = is_seen || way.is_some();
        self.has_begun.then(|| way.unwrap_or_default())
    }

    /// Whether everything is there that the last command asked for.
    fn is_ready(&self, landed: u32, has_window: bool, moment: Moment) -> bool {
        let is_calm = matches!(
            self.status,
            Status::Paused | Status::Playing | Status::Ended
        );
        if !is_calm || self.pending.is_some() {
            return false;
        }
        let (front, first) = self.stands();
        if has_window && front.has_pictures() {
            return front.is_there(landed);
        }
        // Nothing can be loaded behind the end.
        let end = self.end.filter(|_| !self.ads.is_shown());
        let position = moment.position - front.offset();
        let is_at = |end| moment.orders >= first && position >= end - ROUNDING;
        let is_over = self.status == Status::Ended || end.is_some_and(is_at);
        is_over || front.player().health().buffered > Time::ZERO
    }
}

/// What the player chooses by.
fn preferences(wishes: &Wishes) -> Preferences {
    Preferences {
        max_bitrate: wishes.bitrate,
        language: wishes.languages.join(","),
        description: wishes.description,
        high_dynamic_range: wishes.high_dynamic_range,
        surface: wishes.surface,
        // This is the first height that is too much.
        overload: wishes.height.map(|height| height.saturating_add(1)),
        licences: false,
        embedded_fonts: false,
        alternatives: false,
        history: History::new(Some(wishes.history)).unwrap_or_default(),
        distance: wishes.distance,
        memory: Some(memory::share(None)),
    }
}

fn reading(wishes: &Wishes) -> Reading {
    let wire::Subtitles {
        languages,
        always,
        forced_only,
        captions,
    } = wishes.subtitles.clone();
    Reading {
        languages,
        always,
        forced_only,
        captions,
    }
}

/// See the [module](self).
#[derive(Default)]
pub struct Engine {
    /// Who reads files that the readers of the core do not understand.
    readers: Option<Readers>,
    show: Option<Show>,
    /// What comes after it, and the same once it has begun to load.
    next: Option<Box<Opening>>,
    ready: Option<Show>,
    /// Where the show before was at its end. Playback has gone on from there by itself, and
    /// Kotlin does not know that yet.
    before: Option<Place>,
    reading: Reading,
    /// What the halves have heard until the show began, or until it was over.
    heard: Heard,
    /// Whether the viewer wants to play. The player forgets that at the end.
    plays: bool,
    /// How often the viewer paused.
    pauses: u32,
    has_window: bool,
    /// The device has no network at all.
    is_offline: bool,
    /// How fast the viewer wants everything to play, since something was opened.
    rate: f64,
    /// The sound comes so much later than the pictures.
    delay: Time,
    /// The app wants no higher pictures than this, and shows them in this size.
    height: Option<u32>,
    surface: Option<(u32, u32)>,
    /// Whether the display may go dark for a moment to refresh in step with a film.
    matches_rate: bool,
    /// How the pictures look that the display gets.
    shape: Option<Shape>,
    /// How things were when something happened last.
    moment: Moment,
    /// How many orders for the clock were carried out, and how many when the display got its
    /// last picture.
    known: (u32, u32),
    /// What is left of a show that is over.
    messages: VecDeque<(Lane, Message)>,
    acts: VecDeque<Act>,
}

impl Engine {
    /// There is another reader for files that those of the core do not understand. This
    /// counts for everything that opens from now on.
    pub fn invite(&mut self, readers: Readers) {
        self.readers = Some(readers);
    }

    /// Something happened. Afterwards take all [messages](Self::message) and
    /// [acts](Self::act).
    pub fn hear(&mut self, note: Note, moment: Moment) {
        self.moment = moment;
        let moment = self.within(moment);
        match note {
            Note::Command(command) => self.obey(command, moment),
            Note::Received { item, id, bytes } => {
                let bytes = &bytes;
                self.pass(item, Event::Received { id, bytes }, moment);
            }
            Note::Inspected {
                item,
                ad: Some(ad),
                answers,
            } => {
                let mut shows = shows(&mut self.show, &mut self.ready, moment);
                if let Some((show, moment)) = shows.find(|(show, _)| show.item == item) {
                    show.ads.inspected(ad, answers, moment);
                }
            }
            Note::Inspected { item, answers, .. } => {
                self.pass(item, Event::Inspected(answers), moment);
            }
            Note::Supply(lane) => {
                let behind = self.behind().filter(|ready| ready.has_joined(lane));
                if let Some(ready) = behind {
                    ready.supply(lane);
                } else if let Some(show) = &mut self.show {
                    show.front().supply(lane);
                }
            }
            Note::Complaint(lane, complaint) => {
                if let Some(ready) = self.ready.as_mut().filter(|it| it.director.is_behind())
                    && matches!(complaint.trouble, Trouble::Refused(_))
                {
                    // Nobody knows which of them it is about. If it is the show, the half says
                    // so once more when it has only that.
                    ready.waits = true;
                    self.part(moment);
                }
                if let Some(show) = &mut self.show {
                    show.front().complain(lane, complaint, moment);
                }
            }
            Note::Overload(height) => {
                if let Some(ready) = self.behind() {
                    ready.spare(height, alone(moment));
                }
                if let Some(show) = &mut self.show {
                    show.front().spare(height, moment);
                }
            }
            Note::Latency(latency) => {
                if let Some(ready) = self.behind() {
                    ready.latency(latency);
                }
                match &mut self.show {
                    Some(show) => show.front().latency(latency),
                    // The next one has to know it from its beginning.
                    None => self.heard.latency(latency),
                }
            }
            Note::Window(is_there) => self.has_window = is_there,
            Note::Shape(shape) => self.shape = Some(shape),
            Note::Decoder(lane, name) => {
                let name = &*name;
                self.say(&wire::Message::Decoder { lane, name });
            }
            Note::GaveUp(name, detail) => {
                self.say(&wire::Message::Recovered {
                    name: &name,
                    detail: &detail,
                });
                if let Some(show) = self.show.as_mut().filter(|show| !show.ads.is_shown()) {
                    show.trouble = Some((name, detail));
                }
            }
            Note::Drawn {
                item,
                number,
                picture,
            } => {
                let question = (number, true);
                let show = self.show.as_mut().filter(|show| {
                    let (number, _, is_open) = show.preview;
                    show.item == item && (number, is_open) == question
                });
                if let Some(show) = show {
                    show.preview.2 = false;
                    let picture = picture.as_ref();
                    let picture = picture.map(|(shape, pixels)| Small::Pixels {
                        shape: *shape,
                        pixels,
                    });
                    self.acts
                        .push_back(show.tell(&wire::Message::Preview { number, picture }));
                }
            }
        }
        self.work(moment);
    }

    /// Look around. The halves have carried out this many orders for the clock, or the
    /// [deadline](Self::deadline) is over. The display got its last picture after so many
    /// orders, and `seen` is its time.
    pub fn look(&mut self, moment: Moment, seen: Option<Time>, landed: u32) {
        self.moment = moment;
        self.go_on(moment, seen, landed);
        let moment = self.within(moment);
        let known = (moment.orders, landed);
        let is_new = std::mem::replace(&mut self.known, known) != known;
        if let Some(show) = &mut self.show {
            show.look(moment, is_new);
        }
        if let Some(ready) = &mut self.ready {
            ready.look(alone(moment), false);
        }
        let is_ending = self
            .show
            .as_ref()
            .is_some_and(|show| show.is_ending(moment));
        if let Some(next) = self.next.take_if(|_| is_ending) {
            self.ready = Some(self.prepare(*next, moment));
        }
        self.work(moment);
    }

    /// When to look if nothing else happens before.
    pub fn deadline(&self) -> Option<Duration> {
        let shows = [&self.show, &self.ready].into_iter().flatten();
        let passes = self.show.as_ref().and_then(|show| {
            let ready = self.ready.as_ref().map(|ready| &ready.director);
            show.director
                .passes(ready.filter(|ready| ready.is_behind())?, self.moment)
        });
        shows.filter_map(Show::deadline).chain(passes).min()
    }

    /// The next message for one of the halves. All of them have to arrive at once.
    pub fn message(&mut self) -> Option<(Lane, Message)> {
        let last = self.messages.pop_front();
        let last = last.or_else(|| self.show.as_mut()?.message());
        last.or_else(|| self.behind()?.message())
    }

    /// The next thing for somebody else to do.
    pub fn act(&mut self) -> Option<Act> {
        self.acts.pop_front()
    }

    /// Where the show is, and an ad in it.
    pub fn place(&self) -> Option<Place> {
        if self.before.is_some() {
            return self.before;
        }
        let show = self.show.as_ref()?;
        let (front, _) = show.stands();
        let is_shown = show.ads.is_shown();
        let front = Spot {
            order: Some(front.placed()),
            goal: front.goal(),
            offset: front.offset(),
        };
        let waits = Spot {
            order: None,
            goal: show.director.goal(),
            offset: Time::ZERO,
        };
        Some(Place {
            number: show.number,
            show: if is_shown { waits } else { front },
            ad: is_shown.then_some(front),
        })
    }

    /// How it goes with what is open: the parts of it that are loaded, and what the player
    /// has counted.
    pub fn health(&self) -> Option<(Vec<(Time, Time)>, Health)> {
        let player = self.show.as_ref()?.director.player();
        Some((player.buffered(), player.health()))
    }

    /// The number of the item that is open.
    pub fn item(&self) -> Option<u32> {
        self.show.as_ref().map(|show| show.item)
    }

    /// Whether Kotlin does not know yet that this is another item.
    pub const fn is_ahead(&self) -> bool {
        self.before.is_some()
    }

    /// The largest pictures that can come, or zero if nobody knows. A decoder gets ready for
    /// this size, so a larger one than the screen shows would cost memory.
    pub fn largest(&self) -> (u32, u32) {
        // A decoder can open for what follows while the show still plays.
        let behind = self.ready.iter().filter(|show| show.director.is_behind());
        let shows = self.show.iter().chain(behind);
        // Then one decoder can go on from the show to an ad and back.
        let offers = shows.flat_map(|show| show.offer.iter().chain(show.ads.offers()));
        offers
            .map(|offer| self.largest_of(offer))
            .fold((0, 0), covering)
    }

    /// The largest pictures that can come of these.
    fn largest_of(&self, offer: &Offer) -> (u32, u32) {
        let pictures = offer.pictures.iter();
        let sizes = pictures.filter_map(|quality| quality.shape.size);
        let highest = self.height.unwrap_or(u32::MAX);
        let sizes = sizes.filter(|&(_, height)| height <= highest);
        let area = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
        let fills = |&(w, h): &(u32, u32)| {
            let filled = |(width, height)| w >= width || h >= height;
            self.surface.is_some_and(filled)
        };
        // Nobody needs more than the smallest one that fills the screen.
        let most = sizes.clone().filter(fills).map(area).min();
        let sizes = sizes.filter(|size| most.is_none_or(|most| area(*size) <= most));
        sizes.fold((0, 0), covering)
    }

    /// How many pictures a second the display should change for, although most TVs go dark for
    /// a moment then. None if that is not worth it, as for something short or an ad, or if
    /// nobody knows the rate from the start.
    pub fn film_rate(&self) -> Option<f64> {
        const LONG: Time = Time::from_millis(10 * 60 * 1000);
        let show = self.show.as_ref().filter(|_| self.matches_rate)?;
        if show.ads.is_shown() || show.end.is_none_or(|end| end <= LONG) {
            return None;
        }
        // The best quality can have twice as many as the others. A display that is right for
        // it is right for all of them, and does not have to change again.
        let pictures = &show.offer.as_ref()?.pictures;
        let rates = pictures.iter();
        let rates = rates.filter_map(|quality| quality.shape.frame_rate());
        rates.reduce(f64::max)
    }

    fn say(&mut self, message: &wire::Message<'_>) {
        if let Some(show) = &self.show {
            self.acts.push_back(show.tell(message));
        }
    }

    /// Pass something on to the item that it belongs to, if that is still open.
    fn pass(&mut self, item: u32, event: Event<'_>, moment: Moment) {
        let mut shows = shows(&mut self.show, &mut self.ready, moment);
        let Some((show, moment)) = shows.find(|(show, _)| show.item == item) else {
            return;
        };
        let Some(event) = show.ads.hear(event, moment) else {
            return;
        };
        let (id, load) = match &event {
            Event::Responded { id, response } => (*id, Load::Responded(response.status)),
            Event::Received { id, bytes } => (*id, Load::Received(bytes)),
            Event::Finished(id) => (*id, Load::Finished),
            Event::Broke { id, cause } => (*id, Load::Broke(*cause)),
            Event::Inspected(answers) => {
                let mut answers = answers.iter();
                show.formats.retain(|_| answers.next() == Some(&false));
                return show.director.handle(event, moment);
            }
            _ => return show.director.handle(event, moment),
        };
        if let (Load::Received(bytes), Some(first)) = (&load, show.head.0)
            && first == id
        {
            let head = &mut show.head.1;
            head.extend(bytes.iter().take(HEAD.saturating_sub(head.len())));
        }
        if Scripts::knows(id) {
            show.hear_script(id, &load, moment.now, &mut self.acts);
        } else {
            show.director.handle(event, moment);
        }
    }

    /// The number of the last pause, if the viewer wants to play.
    fn wants(&self) -> Option<u32> {
        self.plays.then_some(self.pauses)
    }

    fn obey(&mut self, command: Command, moment: Moment) {
        if self.is_ahead() && is_about_show(&command) {
            // It is about the one before, and that is over.
            return;
        }
        let plays = self.wants();
        let show = self.show.as_mut();
        match command {
            Command::Open(opening) => {
                let is_there = show.is_some_and(|show| show.item == opening.item);
                if is_there && self.before.take().is_some() {
                    // The item before has ended while the command was on its way, so this one
                    // plays already.
                    return;
                }
                self.open(*opening, moment);
            }
            Command::Prepare(next) => {
                let item = next.as_ref().map(|next| next.item);
                if self.ready.as_ref().map(|ready| ready.item) != item {
                    self.part(moment);
                }
                if let Some(old) = self.ready.take_if(|ready| Some(ready.item) != item) {
                    self.acts.push_back(Act::Forget(old.item));
                }
                if let Some(old) = std::mem::take(&mut self.next) {
                    self.forget(&old, item);
                }
                self.next = next.filter(|_| self.ready.is_none());
            }
            Command::Follow { item, number } => {
                self.before = None;
                if let Some(show) = show.filter(|show| show.item == item) {
                    show.move_with(number, None);
                }
            }
            Command::Close => {
                self.leave(moment);
                self.messages.extend(self.heard.silence());
                self.acts.push_back(Act::Rest);
            }
            Command::Play => {
                self.plays = true;
                // At the end the player would start over, and Kotlin knows nothing of that.
                // Whoever wants it goes there first.
                if let Some(show) = show.filter(|show| show.status() != Status::Ended) {
                    show.play(self.pauses, moment);
                }
            }
            Command::Pause => {
                self.plays = false;
                self.pauses += 1;
                self.handle(Event::Pause, moment);
            }
            Command::Seek { number, to } => {
                if !self.plays {
                    self.part(moment);
                }
                if let Some(show) = &mut self.show {
                    let was_stopped = show.is_stopped;
                    show.returning = None;
                    show.move_with(number, Some(show.director.orders()));
                    show.director.handle(Event::Seek(to), moment);
                    show.work(&self.reading, plays, moment, &mut self.acts);
                    // The player goes on by itself after the end of its film, but not after the
                    // end of a clip, where it was paused.
                    if was_stopped && self.plays && show.status() != Status::Ended {
                        show.play(self.pauses, moment);
                    }
                }
            }
            Command::Step { number, forward } => {
                if let Some(show) = show {
                    // Until it is carried out, the position is where it was.
                    show.move_with(number, show.pending.map(|(_, before)| before));
                    // Nobody sees the pictures below an ad.
                    if !show.ads.is_shown() {
                        show.director.step(forward, moment);
                    }
                }
            }
            Command::Rate(rate) => {
                self.rate = rate;
                for (show, moment) in shows(&mut self.show, &mut self.ready, moment) {
                    show.rate = rate;
                    show.director.handle(Event::Rate(rate), moment);
                }
            }
            Command::Repeat(range) => {
                if let Some(show) = show {
                    (show.repeat, show.returning) = (range, None);
                }
            }
            Command::Select { lane, choice } => {
                self.handle(Event::Select { lane, choice }, moment);
            }
            Command::Subtitles {
                choice,
                second,
                delay,
            } => {
                if let Some(show) = show {
                    show.read(choice, second, delay, moment);
                }
            }
            Command::Prefer(wishes) => {
                self.wish(&wishes);
                if let Some(next) = &mut self.next {
                    next.wishes.clone_from(&wishes);
                }
                for (show, moment) in shows(&mut self.show, &mut self.ready, moment) {
                    show.prefer(preferences(&wishes), moment);
                }
            }
            Command::Preview { number, at, size } => {
                if let Some(show) = show {
                    show.preview = (number, size, at.is_some());
                    if at.is_none() {
                        // The decoder is of no use any more.
                        self.acts.push_back(Act::Draw {
                            item: show.item,
                            number,
                            size,
                            packets: Vec::new(),
                        });
                    }
                    let event = at.map_or(Event::Preview(None), Event::Thumbnail);
                    show.director.handle(event, moment);
                }
            }
            Command::Skip => self.handle(Event::Skip, moment),
            Command::Finished { item, id } => self.pass(item, Event::Finished(id), moment),
            Command::Broke { item, id, cause } => {
                self.pass(item, Event::Broke { id, cause }, moment);
            }
            Command::Responded { item, id, reply } => {
                let response = reply.response();
                self.pass(item, Event::Responded { id, response }, moment);
            }
            // The halves hear of these.
            Command::Volume(_) | Command::Effects(_) | Command::Rest => (),
            Command::Online(is_online) => {
                // What comes next hears of it when it begins.
                self.is_offline = !is_online;
                if let Some(show) = show {
                    show.online(is_online, moment);
                }
            }
            Command::SoundDelay(delay) => {
                self.delay = delay;
                for (show, moment) in shows(&mut self.show, &mut self.ready, moment) {
                    show.delay(delay, moment);
                }
            }
            Command::Script(script) => {
                if let Some(show) = show {
                    show.add_script(script, &mut self.acts);
                }
            }
        }
    }

    fn handle(&mut self, event: Event<'_>, moment: Moment) {
        if let Some(show) = &mut self.show {
            show.director.handle(event, moment);
        }
    }

    fn wish(&mut self, wishes: &Wishes) {
        self.reading = reading(wishes);
        (self.height, self.surface) = (wishes.height, wishes.surface);
        self.matches_rate = wishes.matches_rate;
    }

    fn open(&mut self, opening: Opening, moment: Moment) {
        self.leave(moment);
        self.wish(&opening.wishes);
        self.plays = opening.plays;
        self.rate = opening.rate;
        let next = self.next.take();
        if let Some(next) = next.filter(|next| next.item != opening.item) {
            // Something else comes now, so nobody knows whether that still follows.
            self.next = Some(next);
        }
        let ready = self.ready.take_if(|ready| ready.item == opening.item);
        let stop = opening.end;
        let mut show = ready.unwrap_or_else(|| Show::new(opening, self.readers.as_ref()));
        show.stop = stop;
        show.first = self.heard.orders() + 1;
        show.rate = self.rate;
        show.director.follow(self.heard, moment);
        show.online(!self.is_offline, moment);
        show.director.handle(Event::Rate(self.rate), moment);
        show.delay(self.delay, moment);
        if self.plays {
            show.play(self.pauses, moment);
        }
        self.show = Some(show);
    }

    /// Begin to load what comes next. How fast to play counts for all items, and can have
    /// changed since Kotlin has named this one.
    fn prepare(&self, opening: Opening, moment: Moment) -> Show {
        let mut show = Show::new(opening, self.readers.as_ref());
        if let Some(before) = &self.show {
            show.director.expect(&before.director);
        }
        show.rate = self.rate;
        show.director.handle(Event::Rate(self.rate), alone(moment));
        show.delay(self.delay, alone(moment));
        show
    }

    /// The show is over. Its last messages count, but not its packets.
    fn leave(&mut self, moment: Moment) {
        self.part(moment);
        self.before = None;
        let Some(mut show) = self.show.take() else {
            return;
        };
        self.messages.append(&mut show.retire());
        self.heard = show.front().heard();
        if show.file.is_some() {
            self.acts.push_back(Act::Forget(show.item));
        }
    }

    /// What follows, if it comes right behind the show already.
    fn behind(&mut self) -> Option<&mut Director> {
        let ready = self.ready.as_mut().map(|ready| &mut ready.director);
        ready.filter(|ready| ready.is_behind())
    }

    /// How things are for the show. It does not hear that it is over if something follows it
    /// without a gap.
    fn within(&self, moment: Moment) -> Moment {
        match (&self.show, &self.ready) {
            (Some(show), Some(ready)) if ready.director.is_behind() => {
                show.director.within(&ready.director, moment)
            }
            _ => moment,
        }
    }

    /// Let what follows come right behind the show, if both of them can do that.
    fn join(&mut self, moment: Moment) {
        if let (Some(show), Some(ready)) = (&mut self.show, &mut self.ready) {
            // Who pauses and goes to the end wants to see that, and not what follows.
            let is_wanted = self.plays || ready.director.is_behind();
            // Kotlin has to know of one of them before the next.
            let is_known = self.before.is_none();
            let may = is_wanted && is_known && show.ends_plainly() && ready.begins_plainly();
            show.director.lead(&mut ready.director, may, moment);
        }
    }

    /// What follows waits again, because something else can happen now.
    fn part(&mut self, moment: Moment) {
        if let (Some(show), Some(ready)) = (&mut self.show, &mut self.ready) {
            show.director.lead(&mut ready.director, false, moment);
        }
    }

    /// Playback has gone on with what follows, if it is there already.
    fn go_on(&mut self, moment: Moment, seen: Option<Time>, landed: u32) {
        let Some(old) = &self.show else {
            return;
        };
        let has_passed = |ready: &mut Show| {
            let ready = &ready.director;
            ready.is_behind() && old.director.has_passed(ready, moment, seen)
        };
        let Some(mut show) = self.ready.take_if(has_passed) else {
            return;
        };
        let plays = self.wants();
        show.director
            .take_over(&old.director, plays, (seen, landed), moment);
        show.first = show.director.placed();
        show.online(!self.is_offline, moment);
        if self.plays {
            show.sit(moment);
        }
        let next = show.item;
        let number = old.pending.map_or(old.number, |(number, _)| number);
        self.before = Some(Place {
            number,
            show: Spot {
                order: None,
                goal: old.end.unwrap_or_default(),
                offset: Time::ZERO,
            },
            ad: None,
        });
        self.acts
            .push_back(old.tell(&wire::Message::Followed { number, next }));
        if old.file.is_some() {
            self.acts.push_back(Act::Forget(old.item));
        }
        self.show = Some(show);
    }

    /// Something that was going to follow does not, unless it is this item.
    fn forget(&mut self, opening: &Opening, item: Option<u32>) {
        if opening.address.file.is_some() && Some(opening.item) != item {
            self.acts.push_back(Act::Forget(opening.item));
        }
    }

    /// Carry out what follows from everything that happened.
    fn work(&mut self, moment: Moment) {
        if let Some(ready) = &mut self.ready {
            ready.work(&self.reading, None, alone(moment), &mut self.acts);
        }
        let plays = self.wants();
        // Until the show is over, the next pictures are not its own.
        let is_ending = self
            .behind()
            .is_some_and(|ready| ready.has_joined(Lane::Picture));
        let Some(show) = &mut self.show else {
            return;
        };
        show.share(moment);
        let (_, landed) = self.known;
        // Before the end of something that is very short.
        if let Some(ago) = show.begin(landed, moment) {
            self.acts.push_back(show.tell(&wire::Message::Begun(ago)));
        }
        show.work(&self.reading, plays, moment, &mut self.acts);
        let (_, first) = show.stands();
        if landed >= first && show.shape != self.shape && !is_ending {
            show.shape = self.shape;
            if let Some(shape) = self.shape {
                self.acts
                    .push_back(show.tell(&wire::Message::Picture(shape)));
            }
        }
        if show.is_owed && show.is_ready(landed, self.has_window, moment) {
            show.is_owed = false;
            self.acts
                .push_back(show.tell(&wire::Message::Ready(show.number)));
        }
        self.join(moment);
    }
}

/// Whether a command is about what is open, and not about whatever plays.
const fn is_about_show(command: &Command) -> bool {
    matches!(
        command,
        Command::Seek { .. }
            | Command::Step { .. }
            | Command::Repeat(_)
            | Command::Select { .. }
            | Command::Subtitles { .. }
            | Command::Preview { .. }
            | Command::Skip
            | Command::Script(_)
    )
}

/// The size that has room for both of these.
fn covering(one: (u32, u32), other: (u32, u32)) -> (u32, u32) {
    (one.0.max(other.0), one.1.max(other.1))
}

/// What is open and what comes next, each with how things are for it. The position in `moment`
/// is that of what is open, so what comes next must not hear of it.
fn shows<'a>(
    show: &'a mut Option<Show>,
    ready: &'a mut Option<Show>,
    moment: Moment,
) -> impl Iterator<Item = (&'a mut Show, Moment)> {
    let ready = ready.iter_mut().map(move |show| (show, alone(moment)));
    show.iter_mut().map(move |show| (show, moment)).chain(ready)
}

/// How things are for something that nobody sees or hears yet.
fn alone(moment: Moment) -> Moment {
    let now = moment.now;
    Moment {
        now,
        ..Moment::default()
    }
}

#[cfg(test)]
mod tests;
