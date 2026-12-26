//! The ads that play in the middle of a stream.
//!
//! The player of the stream decides which ad is due. Each of them has a player of its own. It
//! gets ready behind the stream, and then it talks to the halves in the place of the stream.
//! Kotlin hears nothing of these players: what they load belongs to the item of the stream.

use super::{Act, Seat, Show, alone, memory, wire};
use std::{
    collections::{BTreeSet, VecDeque},
    time::Duration,
};
use xvp_core::{
    breaks, captions::Cue, client_data::ClientData, engine::Preferences, memory::Memory,
    reading::Reading, time::Time,
};
use xvp_native::{
    playback::{Event, Lane, News, Offer, Second, Source, Status},
    render::{Director, Errand, Heard, Message, Moment},
};

/// The downloads of the ads have the numbers from here on, below those of the files with
/// subtitles. Each ad has some for itself, and there are only two at a time.
const FIRST: u32 = 1 << 29;
const EACH: u32 = 1 << 20;
const ADS: u32 = FIRST / EACH;
/// An ad that loses its connection before anybody sees it gets so many others, each of them
/// after this time.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);
/// The stream hears this often how far an ad is.
const BEAT: Duration = Duration::from_millis(100);

/// One ad, and its player.
pub(super) struct Ad {
    /// What the stream calls it.
    number: u32,
    director: Director,
    /// The first order for the clock that belongs to it. Zero until somebody sees it.
    first: u32,
    status: Status,
    end: Option<Time>,
    offer: Option<Offer>,
    /// Which sound can be heard.
    sound: Option<usize>,
    /// Something has changed that the choice of its subtitles depends on, and what that was.
    is_open: bool,
    text: Option<usize>,
    cues: Vec<Cue>,
    has_new_cues: bool,
    /// What is on its way.
    loads: BTreeSet<u32>,
    /// Whether the stream knows that it can start, and that nothing more comes.
    is_ready: bool,
    is_over: bool,
    /// When the stream heard last how far it is.
    told: Duration,
    /// How often it has lost its connection before anybody saw it, and when to try again.
    losses: u32,
    again: Option<Duration>,
    /// While it is shown, it counts as one more player among those that share the memory.
    pub(super) seat: Option<Seat>,
    pub(super) memory: Memory,
}

impl Ad {
    /// What Kotlin calls one of its downloads.
    fn name(&self, id: u32) -> u32 {
        FIRST + self.number % ADS * EACH + id % EACH
    }

    fn hear(&mut self, news: News, now: Duration) {
        match news {
            News::Status(status) => self.status = status,
            News::Failed(_) | News::Declined(_) => self.status = Status::Failed,
            // Its player tries again by itself only if somebody wants to play.
            News::Lost(_) if self.first == 0 => {
                self.losses += 1;
                self.again = Some(now + PAUSE);
                if self.losses > TRIES {
                    (self.status, self.again) = (Status::Failed, None);
                }
            }
            // An ad has an end, or the stream would never go on.
            News::Timeline { live: true, .. } => self.status = Status::Failed,
            News::Timeline { end, .. } => self.end = Some(end),
            News::Offer(offer) => (self.offer, self.is_open) = (Some(offer), true),
            News::Chosen {
                lane: Lane::Sound,
                choice,
            } => (self.sound, self.is_open) = (Some(choice), true),
            News::Cues(cues) => (self.cues, self.has_new_cues) = (cues, true),
            _ => (),
        }
    }

    /// What the app, the screen and the device allow, within its share of the memory.
    fn prefer(&mut self, preferences: &Preferences, moment: Moment) {
        let preferences = Preferences {
            memory: Some(self.memory),
            ..preferences.clone()
        };
        self.director.handle(Event::Prefer(preferences), moment);
    }

    /// Settle which of its own subtitles are on. True if that is something new.
    fn choose_text(&mut self, reading: &Reading, moment: Moment) -> bool {
        let Some(offer) = self.offer.as_ref().filter(|_| self.is_open) else {
            return false;
        };
        let sound = self.sound.and_then(|at| offer.sounds.get(at));
        let language = sound.map_or("", |sound| &sound.language);
        let choice = reading.pick(&offer.subtitles, language);
        self.is_open = false;
        let is_new = std::mem::replace(&mut self.text, choice) != choice;
        if is_new {
            let delay = Time::ZERO;
            self.director
                .handle(Event::Subtitle { choice, delay }, moment);
        }
        is_new
    }

    /// Do what its player wants from others.
    fn work(&mut self, item: u32, reading: &Reading, moment: Moment, acts: &mut VecDeque<Act>) {
        loop {
            while let Some(errand) = self.director.errand() {
                acts.push_back(match errand {
                    Errand::Fetch(mut fetch) => {
                        self.loads.insert(fetch.id);
                        fetch.id = self.name(fetch.id);
                        Act::Tell(wire::Message::Fetch(&fetch).write(item))
                    }
                    Errand::Cancel(id) => {
                        self.loads.remove(&id);
                        Act::Tell(wire::Message::Cancel(self.name(id)).write(item))
                    }
                    Errand::Inspect(formats) => Act::Inspect {
                        item,
                        ad: Some(self.number),
                        formats,
                    },
                    Errand::Tell(news) => {
                        self.hear(news, moment.now);
                        continue;
                    }
                    // It plays without.
                    Errand::Mute(_) => continue,
                });
            }
            if !self.choose_text(reading, moment) {
                break;
            }
        }
    }

    /// What the stream has to know, if there is anything new.
    fn news(&mut self, moment: Moment) -> Option<breaks::Event> {
        if self.is_over {
            return None;
        }
        let position = self.director.position(moment);
        match self.status {
            Status::Failed => {
                self.is_over = true;
                Some(breaks::Event::Failed)
            }
            Status::Ended => {
                self.is_over = true;
                Some(breaks::Event::Ended(self.end.unwrap_or(position)))
            }
            Status::Paused if !self.is_ready && self.director.player().is_primed() => {
                self.is_ready = true;
                Some(breaks::Event::Ready)
            }
            Status::Playing if moment.now >= self.told + BEAT => {
                self.told = moment.now;
                Some(breaks::Event::At(position))
            }
            _ => None,
        }
    }

    fn deadline(&self) -> Option<Duration> {
        let beat = (self.status == Status::Playing).then(|| self.told + BEAT);
        let all = [self.director.deadline(), beat, self.again];
        all.into_iter().flatten().min()
    }

    /// Time went by, or the halves have carried out more orders for the clock.
    fn look(&mut self, moment: Moment) {
        if self.again.take_if(|at| *at <= moment.now).is_some() {
            // Whoever goes somewhere opens a connection that is gone.
            let to = self.director.position(moment);
            self.director.handle(Event::Seek(to), moment);
        }
        self.director.look(moment);
    }

    fn play(&mut self, plays: Option<u32>, moment: Moment) {
        match plays {
            // At the end it would start over.
            Some(_) if self.status == Status::Ended => (),
            Some(pause) => self.director.play(pause, moment),
            None => self.director.handle(Event::Pause, moment),
        }
    }

    /// Nobody wants it any more.
    fn close(self, item: u32, acts: &mut VecDeque<Act>) {
        for id in &self.loads {
            let message = wire::Message::Cancel(self.name(*id));
            acts.push_back(Act::Tell(message.write(item)));
        }
    }
}

/// The ads of one item.
pub(super) struct Ads {
    /// What all of them have in common.
    source: Source,
    preferences: Preferences,
    is_online: bool,
    delay: Time,
    /// The one that a viewer sees. The player of the stream has stepped aside for it.
    pub(super) shown: Option<Ad>,
    /// The one that gets ready.
    pub(super) next: Option<Ad>,
    /// What is left to say of somebody who does not talk to the halves any more.
    messages: VecDeque<(Lane, Message)>,
}

impl Ads {
    /// No ads yet. Those of this stream get what it has.
    pub fn new(stream: &Source, preferences: Preferences) -> Self {
        let client_data = stream.client_data.as_ref().map(|data| ClientData {
            // An ad is something else for a server, but it is the same viewer.
            content: String::new(),
            ..data.clone()
        });
        Self {
            source: Source {
                address: String::new(),
                backups: Vec::new(),
                kind: None,
                start: None,
                nearby: false,
                date: stream.date,
                client_data,
                breaks: false,
            },
            preferences,
            is_online: true,
            delay: Time::ZERO,
            shown: None,
            next: None,
            messages: VecDeque::new(),
        }
    }

    /// Whether a viewer sees one.
    pub const fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// The subtitles of the one that a viewer sees.
    pub fn cues(&self) -> Option<&[Cue]> {
        self.shown.as_ref().map(|ad| &*ad.cues)
    }

    /// The qualities that there are.
    pub fn offers(&self) -> impl Iterator<Item = &Offer> + Clone {
        let ads = [&self.shown, &self.next].into_iter().flatten();
        ads.filter_map(|ad| ad.offer.as_ref())
    }

    /// Both of them, and how things are for each. Nobody sees the second one.
    fn all(&mut self, moment: Moment) -> impl Iterator<Item = (&mut Ad, Moment)> {
        let shown = self.shown.iter_mut().map(move |ad| (ad, moment));
        shown.chain(self.next.iter_mut().map(move |ad| (ad, alone(moment))))
    }

    /// What the app, the screen and the device allow has changed.
    pub fn prefer(&mut self, preferences: &Preferences, moment: Moment) {
        self.preferences.clone_from(preferences);
        for (ad, moment) in self.all(moment) {
            ad.is_open = true;
            ad.prefer(preferences, moment);
        }
    }

    /// Take no more than their share of the memory.
    pub fn share(&mut self, moment: Moment) {
        let preferences = self.preferences.clone();
        for (ad, moment) in self.all(moment) {
            let memory = memory::share(ad.seat.as_ref());
            if std::mem::replace(&mut ad.memory, memory) != memory {
                ad.prefer(&preferences, moment);
            }
        }
    }

    /// Whether the device has a network.
    pub fn online(&mut self, is_online: bool, moment: Moment) {
        self.is_online = is_online;
        for (ad, moment) in self.all(moment) {
            ad.director
                .handle(Event::Network { away: !is_online }, moment);
        }
    }

    /// The sound comes so much later than the pictures.
    pub fn delay(&mut self, delay: Time, moment: Moment) {
        self.delay = delay;
        for (ad, moment) in self.all(moment) {
            ad.director.delay(delay, moment);
        }
    }

    /// The device decodes these of the formats that an ad has asked about.
    pub fn inspected(&mut self, number: u32, answers: Vec<bool>, moment: Moment) {
        if let Some((ad, moment)) = self.all(moment).find(|(ad, _)| ad.number == number) {
            ad.director.handle(Event::Inspected(answers), moment);
        }
    }

    /// Something happened to a download. This gives back what is not about an ad.
    pub fn hear<'a>(&mut self, event: Event<'a>, moment: Moment) -> Option<Event<'a>> {
        let (Event::Responded { id, .. }
        | Event::Received { id, .. }
        | Event::Finished(id)
        | Event::Broke { id, .. }) = event
        else {
            return Some(event);
        };
        let Some(id) = id.checked_sub(FIRST).filter(|id| *id < FIRST) else {
            return Some(event);
        };
        let (number, id) = (id / EACH, id % EACH);
        let ad = self
            .all(moment)
            .find(|(ad, _)| ad.number % ADS == number && ad.loads.contains(&id));
        if let Some((ad, moment)) = ad {
            let event = match event {
                Event::Responded { response, .. } => Event::Responded { id, response },
                Event::Received { bytes, .. } => Event::Received { id, bytes },
                Event::Broke { cause, .. } => Event::Broke { id, cause },
                _ => Event::Finished(id),
            };
            if matches!(event, Event::Finished(_) | Event::Broke { .. }) {
                ad.loads.remove(&id);
            }
            ad.director.handle(event, moment);
        }
        None
    }

    /// Time went by, or the halves have carried out more orders for the clock.
    pub fn look(&mut self, moment: Moment, is_new: bool) {
        let is_late = |ad: &Ad| ad.deadline().is_some_and(|at| at <= moment.now);
        if let Some(ad) = self.shown.as_mut().filter(|ad| is_new || is_late(ad)) {
            ad.look(moment);
        }
        if let Some(ad) = self.next.as_mut().filter(|ad| is_late(ad)) {
            ad.look(alone(moment));
        }
    }

    /// When to look, if nothing else happens before.
    pub fn deadline(&self) -> Option<Duration> {
        let ads = [&self.shown, &self.next].into_iter().flatten();
        ads.filter_map(Ad::deadline).min()
    }

    /// Do what the ads want from others. The result is what the stream has to know of one.
    fn work(
        &mut self,
        item: u32,
        reading: &Reading,
        moment: Moment,
        acts: &mut VecDeque<Act>,
    ) -> Option<(u32, breaks::Event)> {
        self.all(moment).find_map(|(ad, moment)| {
            ad.work(item, reading, moment, acts);
            Some((ad.number, ad.news(moment)?))
        })
    }

    /// Get an ad ready, in the place of another one.
    fn open(&mut self, number: u32, address: String, moment: Moment) -> Option<Ad> {
        let source = Source {
            address,
            ..self.source.clone()
        };
        let memory = memory::share(None);
        let preferences = Preferences {
            memory: Some(memory),
            ..self.preferences.clone()
        };
        let mut ad = Ad {
            number,
            director: Director::new(source, preferences),
            first: 0,
            status: Status::Loading,
            end: None,
            offer: None,
            sound: None,
            is_open: false,
            text: None,
            cues: Vec::new(),
            has_new_cues: false,
            loads: BTreeSet::new(),
            is_ready: false,
            is_over: false,
            told: Duration::ZERO,
            losses: 0,
            again: None,
            seat: None,
            memory,
        };
        let away = !self.is_online;
        ad.director.handle(Event::Network { away }, alone(moment));
        ad.director.delay(self.delay, alone(moment));
        self.next.replace(ad)
    }
}

/// Take what a player has left to say, for somebody else who goes on. The last messages count,
/// but the packets do not.
fn retire(director: &mut Director, messages: &mut VecDeque<(Lane, Message)>) {
    while let Some((lane, message)) = director.message() {
        if !matches!(message, Message::Packet(_)) {
            messages.push_back((lane, message));
        }
    }
}

impl Show {
    /// The player that talks to the halves: that of the stream, or that of an ad.
    pub(super) fn front(&mut self) -> &mut Director {
        match &mut self.ads.shown {
            Some(ad) => &mut ad.director,
            None => &mut self.director,
        }
    }

    /// The same, for who only wants to know, with the first order for the clock that belongs
    /// to it.
    pub(super) fn stands(&self) -> (&Director, u32) {
        match &self.ads.shown {
            Some(ad) => (&ad.director, ad.first),
            None => (&self.director, self.first),
        }
    }

    /// The next message for one of the halves.
    pub(super) fn message(&mut self) -> Option<(Lane, Message)> {
        let last = self.ads.messages.pop_front();
        last.or_else(|| self.front().message())
    }

    /// What is left to say when the show is over.
    pub(super) fn retire(&mut self) -> VecDeque<(Lane, Message)> {
        let mut messages = std::mem::take(&mut self.ads.messages);
        retire(self.front(), &mut messages);
        messages
    }

    /// Whether a viewer waits for more of an ad.
    pub(super) fn waits_for_ad(&self) -> bool {
        let shown = self.ads.shown.as_ref();
        shown.is_some_and(|ad| ad.status != Status::Playing)
    }

    /// Let the ads do what they want. True if the stream has heard of something.
    pub(super) fn play_ads(
        &mut self,
        reading: &Reading,
        moment: Moment,
        acts: &mut VecDeque<Act>,
    ) -> bool {
        let news = self.ads.work(self.item, reading, moment, acts);
        if let Some(ad) = &mut self.ads.shown {
            self.has_new_cues |= std::mem::take(&mut ad.has_new_cues);
        }
        let Some((number, event)) = news else {
            return false;
        };
        self.director
            .handle(Event::Second { number, event }, moment);
        true
    }

    /// The stream wants something from its ads. If the viewer wants to play, this has the
    /// number of the last pause.
    pub(super) fn direct_ads(
        &mut self,
        second: Second,
        plays: Option<u32>,
        moment: Moment,
        acts: &mut VecDeque<Act>,
    ) {
        let item = self.item;
        match second {
            Second::Open { number, address } => {
                if let Some(old) = self.ads.open(number, address, moment) {
                    old.close(item, acts);
                }
            }
            Second::Show(Some(ad)) => {
                self.bring_ad(moment, acts);
                let length = self.ads.shown.as_ref().and_then(|ad| ad.end);
                acts.push_back(self.tell(&wire::Message::Ad(Some((&ad, length)))));
            }
            Second::Show(None) => self.end_ads(plays, moment, acts),
            Second::Play(wants) => {
                if let Some(ad) = &mut self.ads.shown {
                    let plays = wants.then(|| plays.unwrap_or_default());
                    ad.play(plays, moment);
                }
            }
            Second::Close => {
                self.end_ads(plays, moment, acts);
                if let Some(old) = self.ads.next.take() {
                    old.close(item, acts);
                }
            }
        }
    }

    /// Show the ad that is ready, over the stream or in the place of the one before.
    fn bring_ad(&mut self, moment: Moment, acts: &mut VecDeque<Act>) {
        let Some(mut ad) = self.ads.next.take() else {
            // It is there already, and something in it has changed.
            return;
        };
        let messages = &mut self.ads.messages;
        let heard: Heard = if let Some(mut old) = self.ads.shown.take() {
            retire(&mut old.director, messages);
            let heard = old.director.heard();
            old.close(self.item, acts);
            heard
        } else {
            retire(&mut self.director, messages);
            self.director.step_aside(moment)
        };
        // From now on it tries again as soon as it has to play.
        (ad.first, ad.again) = (heard.orders() + 1, None);
        ad.seat = Some(Seat::new());
        ad.director.follow(heard, moment);
        self.ads.shown = Some(ad);
        self.has_new_cues = true;
    }

    /// Let the stream go on in the place of an ad.
    fn end_ads(&mut self, plays: Option<u32>, moment: Moment, acts: &mut VecDeque<Act>) {
        let Some(mut ad) = self.ads.shown.take() else {
            return;
        };
        retire(&mut ad.director, &mut self.ads.messages);
        let heard = ad.director.heard();
        ad.close(self.item, acts);
        // The halves have counted on in the meantime, and the stream begins with the next
        // number. What it has not carried out until now comes after that.
        self.settle();
        self.first = heard.orders() + 1;
        self.pending = self.pending.map(|(number, _)| (number, self.first));
        self.returning = None;
        self.director.come_back(heard, plays, moment);
        self.has_new_cues = true;
        acts.push_back(self.tell(&wire::Message::Ad(None)));
    }
}
