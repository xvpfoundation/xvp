//! Plays one file, from a disk, a server or an application.
//!
//! The readers of the core say where each packet lies, and this loads as little as
//! possible to have the right ones in time. What a viewer waits for comes first: the
//! index of the file, the first pictures, the sound that belongs to them. Then it reads
//! ahead in few large requests. The numbers that decide when the clock runs are those of
//! the engine for streams.
//!
//! A file that a reader or the device does not understand is declined before anything is
//! shown, so that another player can have it.

mod decoding;
pub(super) mod guest;
mod look;
pub(super) mod names;
mod playing;
mod reads;
mod reel;
#[cfg(test)]
pub(super) mod tests;
mod texts;
mod unpack;

use super::{
    Kind, Lane, News, Reason, Response, Status,
    broadcast::Found,
    source::{Act, Feed, Input, Outbox},
    unpack::is_transport_stream,
};
use playing::{EMPTY, Lists, Playing, SOON, START};
use reads::{FIRST, LONG, MOST, Reads, State};
use std::time::Duration;
use xvp_core::{
    adaptive::preferred_audio_track,
    engine::{Error, Preferences},
    file::{self, File, Opening, Step, Track},
    order::sort_by_key,
    time::Time,
};

/// The end of a file with no more than this is read as a whole, if the way to it led over
/// more than that. An index at the end has company there.
const TAIL: u64 = 4 * 1024 * 1024;
/// So many bytes tell a movie from everything else.
const HEAD: u64 = 16;
/// Each time that so much more of a song is here, it can be enough to begin.
const SOME: u64 = 16 * 1024;
/// Read a header again this often if the file turns out to be shorter.
const ATTEMPTS: usize = 3;
/// The first bytes of a manifest have its name.
const MANIFEST: usize = 1024;
/// A song from a server that does not say how long it is gets this much time to end before
/// it is taken for a broadcast. That needs as much to begin.
const SONG: Duration = Duration::from_secs(1);

/// Why there is nothing more to do.
enum Stop {
    /// Another player may be able to play it.
    Declined(&'static str),
    /// The same, and a reader of somebody else can help this one.
    Unread(&'static str),
    /// It could work the next time.
    Failed(Error),
    /// This is no film.
    Is(Kind),
    /// It has no end.
    Endless,
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

/// What the viewer and the application want, whether or not it can be done yet.
struct Wishes {
    /// Where to begin.
    start: Time,
    wanted: bool,
    rate: f64,
    /// How much has to remain while the clock runs.
    reserve: Time,
    /// Positions in the offer, for each output.
    choices: [Option<usize>; 2],
    subtitle: [Option<usize>; 2],
    delay: [Time; 2],
    preferences: Preferences,
}

impl Wishes {
    /// How much must be ready for the clock to run, as in the engine.
    fn cushion(&self, running: bool) -> Time {
        if running {
            EMPTY.max(self.reserve)
        } else {
            START.max(self.least())
        }
    }

    /// The clock never starts with less than twice of what has to remain, or it is held
    /// again at once.
    fn least(&self) -> Time {
        self.reserve + self.reserve
    }

    /// The track to play of these, if the viewer has not chosen one.
    fn prefers<'a>(&self, tracks: impl Iterator<Item = &'a Track> + Clone) -> usize {
        let first = tracks.clone().position(|track| track.enabled);
        let first = first.unwrap_or_default();
        let Preferences {
            language,
            description,
            ..
        } = &self.preferences;
        let sound = tracks.clone().any(|track| track.kind == file::Kind::Audio);
        if !sound || language.is_empty() && description.is_none() {
            return first;
        }
        // If none of them fits, the one that the file prefers counts.
        let all = tracks.enumerate();
        let mut order: Vec<_> = all.collect();
        sort_by_key(&mut order, |(at, _)| u64::from(*at != first));
        let names = order.iter();
        let names = names.map(|(_, track)| (&*track.language, track.description));
        let best = preferred_audio_track(names, language, *description);
        order.get(best).map_or(first, |(at, _)| *at)
    }
}

enum Stage {
    /// Nobody asked for anything yet.
    New,
    /// The first answer tells how large the file is.
    Sizing,
    /// The header is on its way.
    Opening {
        opening: Box<Opening>,
        /// The size that the file had then, and how often it was another one before.
        shape: (u64, usize),
        offset: u64,
        count: usize,
        /// How much to ask for if the header goes on.
        amount: u64,
        /// Whether the first read has more of the film than a header needs.
        long: bool,
    },
    /// The device has to say what it decodes.
    Asking {
        /// It can tell more about the file.
        opening: Box<Opening>,
        file: Box<File>,
        tracks: Vec<usize>,
    },
    Playing(Box<Playing>),
    Over,
}

/// See the [module](self).
pub(super) struct Film {
    nearby: bool,
    alone: bool,
    music: bool,
    /// Whether another reader is at hand.
    yields: bool,
    reads: Reads,
    stage: Stage,
    wishes: Wishes,
    /// The picture that somebody wants before there is one, and whether only exactly that
    /// one counts.
    preview: Option<(Time, bool)>,
    /// Until when to wait for the end of something that may have none.
    doubt: Option<Duration>,
    station: Option<String>,
    interval: Option<u32>,
    endless: Option<Found>,
    now: Duration,
}

impl Film {
    /// A film at this address. `nearby` tells that the bytes are on this device, and
    /// `fresh` that a copy in a cache is of no use.
    pub fn new(address: &str, nearby: bool, fresh: bool) -> Self {
        Self {
            nearby,
            alone: false,
            music: false,
            yields: false,
            reads: Reads::new(address, nearby, fresh),
            stage: Stage::New,
            wishes: Wishes {
                start: Time::ZERO,
                wanted: false,
                rate: 1.,
                reserve: Time::ZERO,
                choices: [None; 2],
                subtitle: [None; 2],
                delay: [Time::ZERO; 2],
                preferences: Preferences::default(),
            },
            preview: None,
            doubt: None,
            station: None,
            interval: None,
            endless: None,
            now: Duration::ZERO,
        }
    }

    /// Nobody else plays what this declines.
    pub fn alone(&mut self) {
        self.alone = true;
        self.reads.ask_for_songs();
    }

    /// Try sound files too, but leave a film with undecodable sound to the other player.
    pub fn music(&mut self) {
        self.music = true;
        self.reads.ask_for_songs();
    }

    /// What there is of a broadcast, if this turned out to be one. Nothing follows from here.
    pub fn endless(&mut self) -> Option<Found> {
        self.endless.take()
    }

    /// The server answered. A radio station says that it is one.
    fn responded(
        &mut self,
        id: u32,
        response: &Response<'_>,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        let is_first = matches!(self.stage, Stage::Sizing) && (self.alone || self.music);
        let is_station =
            response.interval.is_some() || response.station.is_some() && response.length.is_none();
        let is_station = is_station && matches!(response.status, 200 | 206);
        if is_first && is_station && self.reads.is_asked(id) {
            self.station = response.station.map(str::to_owned);
            self.interval = response.interval;
            if response.status == 206 {
                // It has an end only because of the range.
                out.push(Act::Cancel(id));
                return Err(Stop::Endless);
            }
            let endless = Response {
                length: None,
                ..*response
            };
            self.reads.responded(id, &endless, self.now, out)?;
            return Err(Stop::Endless);
        }
        self.reads.responded(id, response, self.now, out)
    }

    /// There is another reader for what those of the core do not understand, and nobody
    /// else plays what that one declines.
    pub fn yields(&mut self) {
        self.alone();
        self.yields = true;
    }

    /// Nobody else could help, so play as much of the file as this can.
    pub fn resume(self) -> Self {
        Self {
            alone: true,
            yields: false,
            stage: Stage::Sizing,
            ..self
        }
    }

    fn apply(&mut self, input: Input<'_>, out: &mut Outbox) -> Result<(), Stop> {
        let now = self.now;
        let (wishes, reads) = (&mut self.wishes, &mut self.reads);
        let mut playing = match &mut self.stage {
            Stage::Playing(playing) => Some(playing),
            _ => None,
        };
        match input {
            Input::Play => {
                wishes.wanted = true;
                if let Some(playing) = playing {
                    playing.play(wishes, reads, out);
                }
            }
            Input::Pause => wishes.wanted = false,
            Input::Seek { to, held } => {
                wishes.start = to;
                if let Some(playing) = playing {
                    playing.seek(to, held, wishes, reads, out);
                }
            }
            Input::Position(at) => {
                if let Some(playing) = playing {
                    playing.at(at, now);
                }
            }
            Input::Starved { next } => {
                if let Some(playing) = playing {
                    playing.starved(next, wishes, reads, out)?;
                }
            }
            Input::Rate(rate) => {
                if rate.is_finite() && rate > 0. {
                    wishes.rate = rate.clamp(0.25, 4.);
                }
            }
            Input::Reserve(reserve) => {
                wishes.reserve = reserve;
                return Ok(());
            }
            Input::Select { lane, choice } => {
                wishes.choices[lane as usize] = choice;
                if let Some(playing) = playing {
                    playing.select(lane, wishes, reads, out);
                }
            }
            Input::Subtitle { choice, delay } | Input::SecondSubtitle { choice, delay } => {
                let slot = usize::from(matches!(input, Input::SecondSubtitle { .. }));
                if wishes.subtitle[slot] == choice
                    && (choice.is_none() || wishes.delay[slot] == delay)
                {
                    return Ok(());
                }
                (wishes.subtitle[slot], wishes.delay[slot]) = (choice, delay);
                if let Some(playing) = playing {
                    playing.select_text(slot, wishes, out);
                }
            }
            Input::Preview(at) => match &mut playing {
                Some(playing) => playing.preview(at, reads, out),
                None => self.preview = at.map(|at| (at, false)),
            },
            Input::Thumbnail(at) => match &mut playing {
                Some(playing) => playing.thumbnail(at, reads, out),
                None => self.preview = Some((at, true)),
            },
            Input::Prefer(preferences) => {
                wishes.preferences = preferences;
                if let Some(playing) = playing {
                    playing.limit(wishes.preferences.memory);
                    playing.select(Lane::Sound, wishes, reads, out);
                }
            }
            Input::Inspected(answers) => self.inspected(answers, out)?,
            Input::Responded { id, response } => self.responded(id, &response, out)?,
            Input::Received { id, bytes } => {
                self.reads.measure(id, bytes.len(), now);
                let waiting = self.waiting();
                if !self.reads.received(id, bytes, &waiting)? {
                    return Ok(());
                }
            }
            Input::Finished(id) => reads.finished(id, now, out)?,
            Input::Broke { id, cause } => reads.broke(id, cause, now, out)?,
            Input::Tick => {
                if let Stage::New = self.stage {
                    self.stage = Stage::Sizing;
                    let first = if wishes.start > Time::ZERO || self.nearby {
                        FIRST
                    } else {
                        LONG
                    };
                    reads.read(0, first, Reason::Media, now, out);
                }
            }
        }
        self.advance(out)
    }

    /// The positions in the file behind which something can go on.
    fn waiting(&self) -> Vec<u64> {
        match &self.stage {
            Stage::Opening { offset, count, .. } => {
                let end = offset + *count as u64;
                let here = self.reads.reach(*offset);
                let head = (here == *offset).then_some(offset + HEAD);
                let some = (self.alone && here < FIRST).then_some(here + SOME);
                head.into_iter().chain(some).chain([end]).collect()
            }
            Stage::Playing(playing) => playing.waiting(),
            Stage::Sizing => vec![MANIFEST as u64],
            _ => Vec::new(),
        }
    }

    /// The end of the uninterrupted part of an indexed file.
    pub fn edge(&self) -> Option<Time> {
        match &self.stage {
            Stage::Playing(playing) => playing.edge(),
            _ => None,
        }
    }

    /// Go on with what is here.
    fn advance(&mut self, out: &mut Outbox) -> Result<(), Stop> {
        let holds = matches!(&self.stage, Stage::Playing(playing) if playing.holds(START));
        self.reads.rest(holds && !self.wishes.wanted);
        self.reads.send(self.now, out);
        if let Some(size) = self.reads.size() {
            let attempts = match &self.stage {
                Stage::Sizing => 0,
                // The file is shorter than it said, so its header can mean something else.
                Stage::Opening { shape, .. } if shape.0 > size => shape.1 + 1,
                _ => ATTEMPTS,
            };
            if attempts < ATTEMPTS {
                self.begin(size, attempts)?;
            }
        }
        if let Stage::Sizing = self.stage {
            self.glance()?;
        }
        self.open(out)?;
        if let Stage::Playing(playing) = &mut self.stage {
            playing.advance(&self.wishes, &mut self.reads, self.now, out)?;
        }
        Ok(())
    }

    /// Look at the first bytes of an answer that does not say how long it is. A broadcast
    /// never ends, so nobody should wait for the end of one.
    fn glance(&mut self) -> Result<(), Stop> {
        let head = self.reads.view(0, MANIFEST);
        let Some(head) = head.as_ref().and_then(|head| head.bytes()) else {
            return Ok(());
        };
        let text = head.trim_ascii_start();
        let is_text =
            text.starts_with(b"\xef\xbb\xbf") || matches!(text.first(), Some(b'#' | b'<'));
        let is_known =
            file::is_known(head) || (self.alone || self.music) && file::is_known_alone(head);
        if is_text || is_known {
            // The end tells more.
            return Ok(());
        }
        let is_stream = is_transport_stream(head);
        if (!self.alone && (!self.music || is_stream)) || file::is_live(head) {
            return Err(self.unknown());
        }
        let until = *self.doubt.get_or_insert(self.now + SONG);
        if is_stream || until <= self.now {
            return Err(Stop::Endless);
        }
        Ok(())
    }

    /// Start with the header.
    fn begin(&mut self, size: u64, attempts: usize) -> Result<(), Stop> {
        let mut opening = Opening::new(size);
        opening.equipped();
        if self.alone {
            opening.alone();
        } else if self.music {
            opening.music();
            opening.recordings();
        }
        if self.nearby {
            opening.nearby();
        }
        if self.reads.is_in_order() {
            opening.in_order();
        }
        let Step::Read { offset, count } = opening.start() else {
            return Err(Stop::Declined("a file of a few bytes"));
        };
        self.stage = Stage::Opening {
            opening: Box::new(opening),
            shape: (size, attempts),
            offset,
            count,
            amount: FIRST,
            long: self.wishes.start == Time::ZERO && !self.nearby,
        };
        Ok(())
    }

    /// Read the header, as far as it is here.
    fn open(&mut self, out: &mut Outbox) -> Result<(), Stop> {
        let reads = &mut self.reads;
        let Stage::Opening {
            opening,
            offset,
            count,
            amount,
            long,
            ..
        } = &mut self.stage
        else {
            return Ok(());
        };
        let file = loop {
            let size = reads.size().unwrap_or_default();
            let end = (*offset + *count as u64).min(size);
            let here = reads.reach(*offset).min(end) - (*offset).min(end);
            if *offset >= size {
                return Err(Stop::Unread("a file that was cut off"));
            }
            // The rest of a header comes in one piece. Everything else is worth a look as
            // soon as its first bytes are here.
            let whole = *offset + here == end;
            let view = usize::try_from(here).ok();
            let view = view.and_then(|here| reads.view(*offset, here));
            let bytes = view.as_ref().and_then(|view| view.bytes());
            let bytes = bytes.unwrap_or_default();
            if whole || opening.ahead() == 0 && opening.enough(bytes) {
                match opening.provide(bytes) {
                    Step::Done(file) => break file,
                    Step::Read {
                        offset: next,
                        count: more,
                    } => {
                        if next != *offset + here {
                            let rest = size.saturating_sub(next);
                            let skipped = next.saturating_sub(*offset);
                            let far = next < *offset || skipped > FIRST;
                            if rest <= TAIL.min(skipped) {
                                *amount = rest;
                            } else if far && reads.reach(next) == next {
                                *amount = 0;
                            }
                        }
                        (*offset, *count) = (next, more);
                        continue;
                    }
                }
            }
            if let Some(error) = reads.trouble() {
                return Err(error.clone().into());
            }
            if let State::Missing(at) = reads.state(*offset, end) {
                // The film goes on behind a header at the start.
                let ahead = opening.ahead();
                let media = if *offset <= LONG && ahead > 0 && self.wishes.start == Time::ZERO {
                    FIRST
                } else {
                    0
                };
                let place = *offset;
                let end = end.max(place + (ahead + media).max((*amount).min(MOST)));
                // The film begins with what is at the front, but the header comes first.
                let turn = std::mem::take(long);
                reads.retain(out, |_, from, until| {
                    !turn && from < LONG || from < end && place < until
                });
                reads.read(at, end, Reason::Media, self.now, out);
                if let State::Missing(at) = reads.state(reads.reach(0), LONG)
                    && turn
                {
                    reads.read(at, LONG, Reason::Media, self.now, out);
                }
                *amount = (*amount * 2).clamp(FIRST, MOST);
            }
            return Ok(());
        };
        let stage = std::mem::replace(&mut self.stage, Stage::Over);
        let (Some(file), Stage::Opening { opening, .. }) = (file, stage) else {
            return Err(self.unknown());
        };
        self.ask_device(opening, file, out)
    }

    /// Why no reader understands the file.
    fn unknown(&self) -> Stop {
        let here = usize::try_from(self.reads.reach(0)).unwrap_or(MANIFEST);
        let head = self.reads.view(0, here.min(MANIFEST));
        let head = head.as_ref().and_then(|head| head.bytes());
        let head = String::from_utf8_lossy(head.unwrap_or_default());
        let text = head.trim_start_matches('\u{feff}').trim_start();
        let hls = text.starts_with("#EXTM3U") && text.contains("#EXT-X-");
        let dash = text.starts_with('<') && text.contains("<MPD");
        if hls || dash {
            Stop::Is(Kind::Stream)
        } else {
            Stop::Unread("a format that no reader here understands")
        }
    }

    /// Ask what the device decodes of a file.
    fn ask_device(
        &mut self,
        opening: Box<Opening>,
        file: File,
        out: &mut Outbox,
    ) -> Result<(), Stop> {
        let tracks = file.about().tracks.iter().enumerate();
        let known = tracks.filter_map(|(at, track)| Some((at, names::mime(track)?)));
        let (tracks, formats): (Vec<_>, Vec<_>) = known.unzip();
        if tracks.is_empty() {
            return Err(Stop::Unread("no pictures and no sound"));
        }
        let is_media = |track: &Track| matches!(track.kind, file::Kind::Video | file::Kind::Audio);
        // Matroska leaves out what stands before every packet of these two, and only their own
        // decoders miss it.
        let is_bare = |track: &Track| matches!(track.codec, "wavpack" | "tta");
        let mut all = file.about().tracks.iter().enumerate();
        let is_strange = |(at, track): (usize, &Track)| {
            let is_known = tracks.contains(&at) && file.seek(at, 0.).is_some();
            is_media(track) && (!is_known || is_bare(track))
        };
        if self.yields && all.any(is_strange) {
            // The other one may have a name for it.
            return Err(Stop::Unread("a track that no reader here understands"));
        }
        self.stage = Stage::Asking {
            opening,
            file: Box::new(file),
            tracks,
        };
        out.push(Act::Inspect(formats));
        Ok(())
    }

    /// Begin to play, unless the device lacks something.
    fn inspected(&mut self, answers: &[bool], out: &mut Outbox) -> Result<(), Stop> {
        let (opening, file, tracks) = match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Asking {
                opening,
                file,
                tracks,
            } => (opening, file, tracks),
            stage => {
                self.stage = stage;
                return Ok(());
            }
        };
        let plays = |track: &usize| file.seek(*track, 0.).is_some();
        let tracks = tracks.into_iter().zip(answers);
        let playable = tracks.filter_map(|(track, plays)| plays.then_some(track));
        let playable: Vec<_> = playable.filter(plays).collect();
        let all = &file.about().tracks;
        let of = |kind| {
            let list = playable.iter().copied();
            let list: Vec<_> = list.filter(|track| all[*track].kind == kind).collect();
            let some = all.iter().any(|track| track.kind == kind);
            (some, list)
        };
        let (has_pictures, mut pictures) = of(file::Kind::Video);
        let (has_sound, sounds) = of(file::Kind::Audio);
        // If nobody else has a decoder for the sound, a silent film is better than none.
        let can_be_silent = self.alone && !pictures.is_empty();
        let lacks_sound = has_sound && sounds.is_empty() && !can_be_silent;
        if has_pictures && pictures.is_empty() || lacks_sound {
            return Err(Stop::Declined("a codec that this device lacks"));
        }
        let size = |track: &usize| u64::from(all[*track].width) * u64::from(all[*track].height);
        sort_by_key(&mut pictures, size);
        let texts = all.iter().enumerate();
        let texts = texts.filter(|(_, track)| names::subtitle(track).is_some());
        let lists = Lists {
            texts: texts.map(|(at, _)| at).collect(),
            lanes: [pictures, sounds],
        };
        let (reads, wishes) = (&mut self.reads, &self.wishes);
        let mut playing = Playing::new(opening, *file, lists, self.nearby, reads, wishes, out);
        match self.preview.take() {
            Some((at, true)) => playing.thumbnail(at, reads, out),
            Some((at, false)) => playing.preview(Some(at), reads, out),
            None => (),
        }
        self.stage = Stage::Playing(Box::new(playing));
        Ok(())
    }

    fn stop(&mut self, stop: Stop, out: &mut Outbox) {
        let stage = std::mem::replace(&mut self.stage, Stage::Over);
        match stop {
            Stop::Unread(_) if self.yields => out.push(Act::Pass),
            Stop::Unread(reason) | Stop::Declined(reason) => {
                out.push(Act::Tell(News::Declined(reason)));
            }
            Stop::Is(kind) => out.push(Act::Is(kind)),
            Stop::Endless => {
                let (id, bytes) = self.reads.hand_over().unzip();
                self.endless = Some(Found {
                    address: self.reads.address().to_owned(),
                    id,
                    bytes: bytes.unwrap_or_default(),
                    station: self.station.take(),
                    interval: self.interval,
                    start: self.wishes.start,
                    wanted: self.wishes.wanted,
                    rate: self.wishes.rate,
                });
            }
            Stop::Failed(error) => {
                if let Stage::Playing(mut playing) = stage {
                    playing.run(false, out);
                }
                out.status(Status::Failed);
                out.push(Act::Fail(error));
            }
        }
    }
}

impl Feed for Film {
    fn handle(&mut self, input: Input<'_>, now: Duration, out: &mut Outbox) {
        self.now = now;
        if let Stage::Over = self.stage {
            return;
        }
        if let Err(stop) = self.apply(input, out) {
            self.stop(stop, out);
        }
    }

    fn deadline(&self) -> Option<Duration> {
        match &self.stage {
            Stage::Over => None,
            Stage::Playing(playing) if playing.is_busy() => Some(self.now),
            Stage::Playing(playing) => {
                let halts = playing.halts(&self.wishes);
                // Nobody knows where the clock is while the platform sets it.
                let halts = halts.map(|at| at.max(self.now + SOON));
                let look = playing.look_due(self.now);
                self.reads.due().into_iter().chain(halts).chain(look).min()
            }
            Stage::Sizing => self.reads.due().into_iter().chain(self.doubt).min(),
            _ => self.reads.due(),
        }
    }

    fn speed(&self) -> f64 {
        self.reads.speed()
    }
}
