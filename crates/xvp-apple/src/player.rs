//! The C functions of the player that runs on the shared engine. They match the last
//! part of `XVPBridge.h`.
//!
//! Every call comes from one queue of the pipeline in Swift, one at a time. A mistake in
//! Rust ends this player with an error and leaves the application running.

#[cfg(test)]
mod tests;

use crate::memory::{self, Seat};
use crate::sample::{self, Buffers, Next, SampleBuffer, Trouble, Upright};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::{collections::VecDeque, ffi::c_void, ptr, slice, str, sync::Arc, time::Duration, vec};
use xvp_core::{
    breaks,
    captions::{Cue, Direction, Picture, pictures::Sup},
    client_data::ClientData,
    engine::{Error, Preferences, Quality, Subtitle},
    history::History,
    time::Time,
};
use xvp_native::{
    contain,
    playback::{
        Cause, Event, Fetch, Kind, Lane, News, Offer, Order, Packet, Player, Preview, Reason,
        Response, Second, Source, Status, Step,
    },
};

/// Stands for a time that is not there.
const NO_TIME: i64 = i64::MIN;
/// How far ahead of the clock the outputs get pictures while it runs. They would take two
/// seconds, but with every picture that waits there a seek takes longer, and the system shows
/// the last one of them before that of the other place.
const AHEAD: Time = Time::from_millis(250);
/// At least so many, for a film with few pictures in a second.
const FEWEST: i64 = 8;
/// The same where one source follows another, because the decoder may have to begin anew.
const JOINT: Time = Time::from_millis(1_000);
/// How soon they get more. By then half of what they had is left.
const REFILL: Duration = Duration::from_millis(125);
/// Playback stops for more media while this much is left. Sound that comes earlier needs that
/// much more.
const HALT: Time = Time::from_millis(50);
/// The player hears this much before the end that it is there, until the last sound is over.
const LAST: Time = Time::from_millis(10);
/// No decoder needs more pictures than this before it gives the next one.
const DEEPEST: usize = 32;

/// One player and what it lent to Swift.
pub struct Core {
    player: Player,
    buffers: Buffers,
    /// Taken from the player, but not a part of the last sample.
    waiting: Option<Packet>,
    previews: vec::IntoIter<Packet>,
    preview_buffers: Buffers,
    /// Pictures that a camera took on its side, or that get subtitles drawn on them.
    upright: Upright,
    /// Whether they are decoded here for that. It changes only where a decoder begins, which
    /// it does with the next picture if `begins` says so.
    draws: bool,
    begins: bool,
    /// The times of the pictures on the screen and of those that wait there, on the clock of
    /// the outputs, and the subtitles on them.
    given: Vec<(Time, Vec<Arc<Picture>>)>,
    /// Taken from the player, but it does not belong to these.
    after: Option<Packet>,
    /// Pictures that a step needs, whether the outputs have enough of them or not.
    step: VecDeque<Packet>,
    /// How long the last picture lasts.
    length: Time,
    /// Whether the outputs have enough pictures until the clock goes on or moves.
    full: bool,
    /// What went wrong with them. The player learns it with the next event, which brings
    /// the time.
    trouble: Option<Trouble>,
    /// How often the system took the decoder away since the last picture.
    losses: u32,
    /// When the screen may have room for more of them, the decoder another one, or the outputs
    /// need more.
    room: Option<Duration>,
    /// What the application, the screen and the device allow.
    preferences: Preferences,
    /// Once the viewer wanted to play this.
    seat: Option<Seat>,
    /// Whether the system runs short of memory.
    is_scarce: bool,
    /// How fast the clock of the outputs runs.
    rate: f64,
    /// How fast the viewer wants to play.
    speed: f64,
    /// How much later the sound comes than the pictures, for the viewer. In the media that is
    /// `shift`, at the speed that they chose.
    delay: Time,
    shift: Time,
    /// The outputs that have to drop what they have before anything else.
    flush: Vec<Lane>,
    /// Whether an output was told to fetch the last pictures that wait.
    ends: bool,
    now: Duration,
    position: Time,
    /// Where the beginning of the source is on the clock of the outputs.
    offset: Time,
    /// Where it begins there if it follows another one. Its sound begins `shift` later.
    entrance: Option<Time>,
    /// Whether another source plays on them until then.
    follows: bool,
    /// Whether another source comes after this one.
    leads: bool,
    /// Texts of the last order.
    text: Vec<u8>,
    data: Vec<u8>,
    /// Says why this player ended, until it was told.
    failure: Option<Option<News>>,
}

/// Bytes that somebody lends for the length of a call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    bytes: *const u8,
    size: usize,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            bytes: ptr::null(),
            size: 0,
        }
    }
}

impl From<&[u8]> for Text {
    fn from(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.as_ptr(),
            size: bytes.len(),
        }
    }
}

impl Text {
    /// # Safety
    /// The bytes must stay as they are for the length of the call.
    #[expect(unsafe_code, reason = "text of the host")]
    pub(crate) unsafe fn read<'a>(self) -> Option<&'a str> {
        if self.bytes.is_null() || self.size == 0 {
            return None;
        }
        // SAFETY: the caller lends this many bytes until the call returns.
        str::from_utf8(unsafe { slice::from_raw_parts(self.bytes, self.size) }).ok()
    }
}

/// When a call comes, and where the clock of the renderers is.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Moment {
    now: u64,
    position: i64,
}

/// What to play.
#[repr(C)]
pub struct Opening {
    address: Text,
    backups: Text,
    start: i64,
    date: i64,
    kind: u32,
    nearby: u32,
    content: Text,
    session: Text,
    in_headers: u32,
    breaks: u32,
}

/// What the application, the screen and the device allow.
#[repr(C)]
pub struct Wishes {
    max_bitrate: u64,
    distance: i64,
    language: Text,
    description: i32,
    high_dynamic_range: u32,
    width: u32,
    height: u32,
    overload: u32,
    history: u32,
}

/// What a server said before the first byte.
#[repr(C)]
#[cfg_attr(test, derive(Default))]
pub struct Answer {
    pub(crate) length: i64,
    pub(crate) wait_ms: i64,
    pub(crate) range: Text,
    pub(crate) version: Text,
    pub(crate) date: Text,
    pub(crate) address: Text,
    pub(crate) status: u32,
    pub(crate) nearby: u32,
}

/// One download.
#[repr(C)]
#[derive(Default)]
pub struct Download {
    address: Text,
    first: i64,
    last: i64,
    patience_ms: i64,
    id: u32,
    reason: u32,
    header: u32,
    fresh: u32,
    anonymous: u32,
    headers: Text,
}

/// How the clock of the renderers goes on.
#[repr(C)]
#[derive(Default)]
pub struct Clock {
    rate: f64,
    at: i64,
}

/// Where a viewer can go.
#[repr(C)]
#[derive(Default)]
pub struct Window {
    start: i64,
    end: i64,
    distance: i64,
    live: u32,
}

/// The next thing to do. `kind` says which of the fields count.
#[repr(C)]
#[derive(Default)]
pub struct Task {
    kind: u32,
    lane: u32,
    status: u32,
    number: u32,
    fetch: Download,
    clock: Clock,
    window: Window,
    text: Text,
    data: Text,
}

/// How things are going.
#[repr(C)]
#[derive(Default)]
pub struct Health {
    buffered: i64,
    speed: f64,
    received: u64,
    kept: u64,
    waited_ms: u64,
    stalls: u32,
}

fn time(units: i64) -> Option<Time> {
    (units != NO_TIME).then(|| Time::from_units(units))
}

fn lane(number: u32) -> Option<Lane> {
    Lane::ALL.get(number as usize).copied()
}

fn number(lane: Lane) -> u32 {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}

impl Wishes {
    #[expect(unsafe_code, reason = "text of the host")]
    fn preferences(&self) -> Option<Preferences> {
        Some(Preferences {
            max_bitrate: Some(self.max_bitrate).filter(|bitrate| *bitrate > 0),
            // SAFETY: the host lends its texts until the call returns.
            language: unsafe { self.language.read() }.unwrap_or_default().into(),
            description: (self.description >= 0).then_some(self.description > 0),
            high_dynamic_range: self.high_dynamic_range != 0,
            surface: Some((self.width, self.height)).filter(|(w, h)| *w > 0 && *h > 0),
            overload: Some(self.overload).filter(|height| *height > 0),
            licences: false,
            embedded_fonts: false,
            alternatives: false,
            history: History::new(Some(self.history).filter(|n| *n != u32::MAX))?,
            distance: time(self.distance),
            memory: Some(memory::share(None)),
        })
    }
}

impl Core {
    fn new(source: Source, preferences: Preferences) -> Self {
        let mut player = Player::new(source, preferences.clone());
        player.lands();
        player.music();
        Self {
            player,
            buffers: Buffers::default(),
            waiting: None,
            previews: Vec::new().into_iter(),
            preview_buffers: Buffers::default(),
            upright: Upright::default(),
            draws: false,
            begins: true,
            given: Vec::new(),
            after: None,
            step: VecDeque::new(),
            length: Time::ZERO,
            full: false,
            trouble: None,
            losses: 0,
            room: None,
            preferences,
            seat: None,
            is_scarce: false,
            rate: 0.,
            speed: 1.,
            delay: Time::ZERO,
            shift: Time::ZERO,
            flush: Vec::new(),
            ends: false,
            now: Duration::ZERO,
            position: Time::ZERO,
            offset: Time::ZERO,
            entrance: None,
            follows: false,
            leads: false,
            text: Vec::new(),
            data: Vec::new(),
            failure: None,
        }
    }

    /// Do something with the player. If that goes wrong, it never does anything again.
    fn attempt<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.failure.is_some() {
            return None;
        }
        let result = contain(|| body(self));
        if result.is_none() {
            let error = Error::Media("XVP made a mistake with this source.");
            self.failure = Some(Some(News::Failed(error)));
        }
        result
    }

    fn locate(&mut self, moment: Moment) {
        self.now = Duration::from_nanos(moment.now);
        self.position = Time::from_units(moment.position) - self.offset;
        // Sound that comes later is not over with the pictures.
        if self.rate > 0.
            && self.shift > Time::ZERO
            && let Some(end) = self.player.ends()
            && (end - LAST..end + self.shift).contains(&self.position)
        {
            self.position = end - LAST;
        }
    }

    /// The next packet for an output, with the times of its clock.
    fn next(&mut self, lane: Lane) -> Option<Packet> {
        let mut packet = self.player.next(lane)?;
        packet.present += self.offset;
        packet.decode += self.offset;
        if lane == Lane::Sound {
            packet.present += self.shift;
            packet.decode += self.shift;
        }
        // The last pictures of another source are still to come.
        packet.at_once &= !self.follows;
        Some(packet)
    }

    fn handle(&mut self, moment: Moment, event: Event<'_>) {
        self.locate(moment);
        let picture = Lane::Picture;
        if let Some(trouble) = self.trouble.take() {
            self.forget();
            self.flush.push(picture);
            let event = match trouble {
                Trouble::Lost => Event::Lost(picture),
                Trouble::Refused => Event::Refused(picture),
            };
            self.attempt(|core| core.player.handle(event, core.now, core.position));
        }
        if matches!(event, Event::Lost(lane) | Event::Refused(lane) if lane == picture) {
            self.forget();
            self.losses = 0;
        }
        self.attempt(|core| core.player.handle(event, core.now, core.position));
        self.share();
        self.redraw();
    }

    /// Give the outputs their pictures again if they have other subtitles than they should.
    /// The viewer chose some, or they came later than the pictures.
    fn redraw(&mut self) {
        let position = self.position + self.offset;
        let times = self.given.iter().map(|(at, _)| *at);
        if let Some(shown) = times.filter(|at| *at <= position).max() {
            self.given.retain(|(at, _)| *at >= shown);
        }
        let is_wrong = |(at, drawn): &(Time, Vec<Arc<Picture>>)| {
            self.player.drawing(*at - self.offset) != *drawn
        };
        if self.failure.is_none() && self.given.iter().any(is_wrong) {
            self.forget();
            self.flush.push(Lane::Picture);
            let lost = Event::Lost(Lane::Picture);
            self.attempt(|core| core.player.handle(lost, core.now, core.position));
        }
    }

    /// The viewer wants to play, or to pause.
    fn play(&mut self, moment: Moment, wanted: bool) {
        if wanted {
            self.seat.get_or_insert_with(Seat::new);
        }
        self.handle(moment, if wanted { Event::Play } else { Event::Pause });
    }

    fn set_speed(&mut self, moment: Moment, speed: f64) {
        self.handle(moment, Event::Rate(speed));
        self.speed = speed;
        self.move_sound(moment);
    }

    /// Let the sound come so much later than the pictures, or earlier if this is negative.
    fn set_delay(&mut self, moment: Moment, delay: Time) {
        self.delay = delay;
        self.move_sound(moment);
    }

    fn move_sound(&mut self, moment: Moment) {
        let shift = Time::from_units((self.delay.units() as f64 * self.speed) as i64);
        if std::mem::replace(&mut self.shift, shift) == shift {
            return;
        }
        self.set_floor();
        self.player.set_reserve(if shift < Time::ZERO {
            HALT - shift
        } else {
            Time::ZERO
        });
        if !self.player.is_unused(Lane::Sound) {
            // What the output has would come at the old time.
            self.flush.push(Lane::Sound);
            self.handle(moment, Event::Lost(Lane::Sound));
        }
    }

    /// Put the beginning of this source at a time of the clock.
    fn place(&mut self, at: Time, follows: bool) {
        (self.offset, self.follows) = (at, follows);
        let entrance = self.player.entrance().filter(|_| follows);
        self.entrance = entrance.map(|entrance| entrance + at);
        self.set_floor();
    }

    /// Nobody hears what this source has before its beginning. The sound of the one before it is
    /// just as late or early, so the two meet.
    fn set_floor(&mut self) {
        self.buffers.floor = self.entrance.map(|entrance| entrance + self.shift);
    }

    /// The memory is not for the application to choose.
    fn prefer(&mut self, moment: Moment, preferences: Preferences) {
        self.preferences = Preferences {
            memory: self.preferences.memory,
            ..preferences
        };
        self.handle(moment, Event::Prefer(self.preferences.clone()));
    }

    /// Get by with little memory for as long as it is scarce.
    fn save(&mut self, moment: Moment, is_scarce: bool) {
        self.is_scarce = is_scarce;
        self.handle(moment, Event::Tick);
    }

    /// Take no more than its share of the memory, which changes with the other players.
    fn share(&mut self) {
        let seat = self.seat.as_ref().filter(|_| !self.is_scarce);
        let memory = Some(memory::share(seat));
        if self.preferences.memory != memory {
            self.preferences.memory = memory;
            let event = Event::Prefer(self.preferences.clone());
            self.attempt(|core| core.player.handle(event, core.now, core.position));
        }
    }

    /// Forget the pictures that wait here, for a viewer who goes somewhere else.
    fn forget(&mut self) {
        self.upright.clear();
        self.begins = true;
        self.given.clear();
        self.after = None;
        self.step.clear();
        self.full = false;
        self.room = None;
        self.ends = false;
    }

    fn order(&mut self) -> Task {
        if let Some(lane) = self.flush.pop() {
            return self.task(Order::Flush(lane));
        }
        if self.room.is_some_and(|at| at <= self.now) {
            self.room = None;
            return self.task(Order::Supply(Lane::Picture));
        }
        while let Some(order) = self.attempt(|core| core.player.poll()).flatten() {
            match order {
                // The answer is here already, so the host need not know the question.
                Order::Inspect(formats) => {
                    let answers = formats.iter().map(|mime| sample::decodes(mime)).collect();
                    self.attempt(|core| {
                        let event = Event::Inspected(answers);
                        core.player.handle(event, core.now, core.position);
                    });
                }
                order => return self.task(order),
            }
        }
        // The last pictures wait for others that never come.
        if !self.ends && !self.upright.is_empty() && self.player.is_through(Lane::Picture) {
            self.ends = true;
            return self.task(Order::Supply(Lane::Picture));
        }
        match self.failure.as_mut().and_then(Option::take) {
            Some(news) => self.tell(news),
            None => Task::default(),
        }
    }

    fn task(&mut self, order: Order) -> Task {
        match order {
            Order::Fetch(fetch) => self.fetch(fetch),
            Order::Cancel(id) => Task {
                kind: 2,
                number: id,
                ..Task::default()
            },
            Order::Supply(lane) => Task {
                kind: 3,
                lane: number(lane),
                ..Task::default()
            },
            Order::Flush(lane) => {
                match lane {
                    Lane::Sound => self.waiting = None,
                    Lane::Picture => self.forget(),
                }
                Task {
                    kind: 4,
                    lane: number(lane),
                    ..Task::default()
                }
            }
            Order::Clock { rate, at } => {
                self.rate = rate;
                self.upright.look_again();
                if self.full || !self.upright.is_empty() {
                    self.room = Some(self.now);
                }
                Task {
                    kind: 5,
                    clock: Clock {
                        rate,
                        at: at.map_or(NO_TIME, |at| (at + self.offset).units()),
                    },
                    ..Task::default()
                }
            }
            Order::Tell(news) => self.tell(news),
            Order::Inspect(_) => Task::default(),
        }
    }

    fn fetch(&mut self, fetch: Fetch) -> Task {
        self.text = fetch.address.into_bytes();
        let lines = fetch.headers.iter();
        let lines: Vec<_> = lines
            .map(|(name, value)| format!("{name}:{value}"))
            .collect();
        self.data = lines.join("\n").into_bytes();
        let place = |n: u64| i64::try_from(n).unwrap_or(-1);
        Task {
            kind: 1,
            fetch: Download {
                address: self.text.as_slice().into(),
                first: fetch.range.map_or(-1, |(first, _)| place(first)),
                last: fetch.range.map_or(-1, |(_, last)| place(last)),
                patience_ms: fetch
                    .patience
                    .map_or(-1, |p| i64::try_from(p.as_millis()).unwrap_or(-1)),
                id: fetch.id,
                reason: match fetch.reason {
                    Reason::Manifest => 0,
                    Reason::Media => 1,
                    Reason::Key => 2,
                    Reason::Text => 3,
                    Reason::Preview => 4,
                    Reason::Service => 5,
                },
                header: fetch.header.into(),
                fresh: fetch.fresh.into(),
                anonymous: fetch.anonymous.into(),
                headers: self.data.as_slice().into(),
            },
            ..Task::default()
        }
    }

    fn tell(&mut self, news: News) -> Task {
        let value = match news {
            News::Status(status) => {
                let (status, attempt) = match status {
                    Status::Loading => (0, 0),
                    Status::Paused => (1, 0),
                    Status::Playing => (2, 0),
                    Status::Buffering => (3, 0),
                    Status::Reconnecting { attempt } => (4, attempt),
                    Status::Ended => (5, 0),
                    Status::Failed => (6, 0),
                };
                return Task {
                    kind: 6,
                    status,
                    number: attempt,
                    ..Task::default()
                };
            }
            News::Timeline {
                start,
                end,
                live,
                distance,
            } => {
                return Task {
                    kind: 7,
                    window: Window {
                        start: start.units(),
                        end: end.units(),
                        distance: distance.units(),
                        live: live.into(),
                    },
                    ..Task::default()
                };
            }
            News::Font(_) => return Task::default(),
            News::Cover(image) => {
                self.data = image.bytes().unwrap_or_default().to_vec();
                return Task {
                    kind: 9,
                    data: self.data.as_slice().into(),
                    ..Task::default()
                };
            }
            News::Preview(preview) => return self.preview(preview),
            News::Offer(offer) => json!({"offer": offered(&offer)}),
            News::Chosen { lane, choice } => {
                json!({"chosen": {"lane": number(lane), "choice": choice}})
            }
            News::Cues(cues) => {
                // The others are drawn already.
                let texts = cues.iter().filter(|cue| cue.picture.is_none());
                json!({"cues": texts.map(cue).collect::<Vec<_>>()})
            }
            News::SecondCues(cues) => {
                let texts = cues.iter().filter(|cue| cue.picture.is_none());
                json!({"secondCues": texts.map(cue).collect::<Vec<_>>()})
            }
            News::Date(date) => json!({"date": date.map(Time::as_seconds)}),
            News::Range { start, range } => json!({"metadata": {
                "start": start.as_seconds(),
                "duration": range.duration.map(Time::as_seconds),
                "scheme": "EXT-X-DATERANGE",
                "value": range.class,
                "id": range.id,
                "attributes": range
                    .fields()
                    .map(|(name, value)| (name.to_owned(), Value::from(value)))
                    .collect::<serde_json::Map<_, _>>(),
                "data": "",
            }}),
            News::Message(message) => json!({"metadata": {
                "start": message.start.as_seconds(),
                "duration": message.duration.map(Time::as_seconds),
                "scheme": message.scheme,
                "value": message.value,
                "id": message.id.to_string(),
                "attributes": {},
                "data": STANDARD.encode(&message.data),
                "title": message.title,
            }}),
            News::SessionData(data) => json!({"sessionData": data
                .iter()
                .map(|data| json!({
                    "id": data.id,
                    "language": data.language,
                    "value": data.value,
                    "file": data.file.as_ref().map(|file| &file.address),
                    "raw": data.file.as_ref().is_some_and(|file| file.raw),
                }))
                .collect::<Vec<_>>()
            }),
            News::About { tags, chapters } => json!({"about": {
                "tags": tags
                    .into_iter()
                    .map(|(name, value)| (name.to_owned(), Value::from(value)))
                    .collect::<serde_json::Map<_, _>>(),
                "chapters": chapters
                    .iter()
                    .map(|c| json!({"title": c.title, "start": c.start, "end": c.end}))
                    .collect::<Vec<_>>(),
            }}),
            News::Second(second) => json!({"second": match second {
                Second::Open { number, address } => {
                    json!({"open": {"number": number, "address": address}})
                }
                Second::Show(ad) => json!({"show": ad.map(|ad| json!({
                    "id": ad.id,
                    "index": ad.index,
                    "count": ad.count,
                    "skippable": ad.skippable,
                    "offered": ad.offered,
                }))}),
                Second::Play(plays) => json!({"play": plays}),
                Second::Close => json!({"close": true}),
            }}),
            News::Lost(_) => json!({"lost": true}),
            News::Declined(reason) => json!({"declined": reason}),
            News::Failed(error) => json!({"failed": {
                // The words of the core count this as a lost connection.
                "code": if error == Error::Refused { "refused" } else { error.code() },
                "message": error.to_string(),
                "status": match error {
                    Error::Http(status) | Error::Busy { status, .. } => Some(status),
                    _ => None,
                },
            }}),
        };
        self.text = value.to_string().into_bytes();
        Task {
            kind: 8,
            text: self.text.as_slice().into(),
            ..Task::default()
        }
    }

    fn preview(&mut self, preview: Option<Preview>) -> Task {
        let mut task = Task {
            kind: 10,
            ..Task::default()
        };
        self.previews = Vec::new().into_iter();
        match preview {
            None => (),
            Some(Preview::Cell {
                image,
                column,
                row,
                columns,
                rows,
            }) => {
                self.data = image.bytes().unwrap_or_default().to_vec();
                let cell = json!({"column": column, "row": row, "columns": columns, "rows": rows});
                self.text = cell.to_string().into_bytes();
                task.data = self.data.as_slice().into();
                task.text = self.text.as_slice().into();
            }
            Some(Preview::Frames(packets)) => {
                task.number = u32::try_from(packets.len()).unwrap_or(0);
                if let Some(packet) = packets.last() {
                    let orientation = packet.format.track.orientation();
                    let turn =
                        json!({"turns": orientation.turns, "mirrored": orientation.mirrored});
                    self.text = turn.to_string().into_bytes();
                    task.text = self.text.as_slice().into();
                }
                self.previews = packets.into_iter();
            }
        }
        task
    }

    fn deadline(&mut self) -> Option<Duration> {
        if let Some(failure) = &self.failure {
            return failure.as_ref().map(|_| self.now);
        }
        let deadline = self.attempt(|core| core.player.deadline()).flatten();
        // The player has to hear of trouble, even if nothing else happens.
        let trouble = self.trouble.map(|_| self.now);
        deadline.into_iter().chain(self.room).chain(trouble).min()
    }

    /// One picture, or some sound that belongs together.
    fn sample(&mut self, lane: Lane) -> Option<SampleBuffer> {
        if lane == Lane::Picture {
            return self.picture(None);
        }
        loop {
            let packets = self.sounds()?;
            // One that cannot be wrapped is damaged. The next one can still be fine.
            if let Some(sample) = self.buffers.wrap(&packets) {
                return Some(sample);
            }
        }
    }

    /// The next picture, encoded as it came. Only one that is not upright, or that gets
    /// subtitles drawn on it, is decoded here.
    fn picture(&mut self, window: Option<&CaptionDrawer>) -> Option<SampleBuffer> {
        if self.trouble.is_some() || self.is_full() {
            return None;
        }
        loop {
            let mut dry = false;
            while self.after.is_none() && self.upright.wants_more() && !self.upright.is_busy() {
                let step = self.step.pop_front();
                let Some(packet) = step.or_else(|| self.next(Lane::Picture)) else {
                    dry = true;
                    break;
                };
                self.length = packet.duration;
                if self.buffers.is_spare(&packet) {
                    continue;
                }
                if packet.fresh || self.begins {
                    self.draws = window.is_some() || self.player.draws();
                    self.begins = false;
                }
                if packet.format.track.orientation().is_upright() && !self.draws {
                    self.after = Some(packet);
                } else if let Some(sample) = self.buffers.wrap(slice::from_ref(&packet)) {
                    self.ends = false;
                    if let Err(trouble) = self.upright.add(&packet, &sample) {
                        return self.fail(trouble);
                    }
                }
            }
            if self.upright.is_empty() {
                let Some(packet) = self.after.take() else {
                    if dry {
                        return None;
                    }
                    if self.upright.is_busy() {
                        return self.pause();
                    }
                    continue;
                };
                let given = packet.shown.then_some((packet.present, Vec::new()));
                let sample = self.buffers.wrap(&[packet]);
                if sample.is_some() {
                    self.given.extend(given);
                    return sample;
                }
                continue;
            }
            let last = dry && self.player.is_through(Lane::Picture);
            match self.upright.next(last || self.after.is_some()) {
                Next::Picture(mut sample, at) => {
                    self.losses = 0;
                    let drawing = self.player.drawing(at - self.offset);
                    if let Some(window) = window {
                        let time = at - self.offset;
                        window.draw(&mut sample, time, &self.player, &drawing);
                    } else {
                        sample.draw(drawing.iter().map(AsRef::as_ref));
                    }
                    self.given.push((at, drawing));
                    return Some(sample);
                }
                Next::Packet if dry => return None,
                Next::Packet if self.upright.is_busy() => return self.pause(),
                Next::Packet => {}
                Next::Decoder => return self.pause(),
                Next::Room => {
                    let pause = self.upright.pause(self.rate != 0.);
                    self.room = pause.map(|pause| self.now + pause);
                    return None;
                }
                Next::Trouble(trouble) => return self.fail(trouble),
            }
        }
    }

    /// Whether the outputs have enough pictures for now. While the clock stands still, that is
    /// the one on the screen, with what its decoder needs.
    fn is_full(&mut self) -> bool {
        // These go to the screen decoded, which takes only a few of them.
        if !self.upright.is_empty() || self.after.is_some() || !self.step.is_empty() {
            return false;
        }
        let runs = self.rate != 0.;
        let ahead = if self.follows || self.leads && runs {
            Some(JOINT)
        } else if runs {
            let fewest = Time::from_units(self.length.units().saturating_mul(FEWEST));
            let ahead = AHEAD.as_seconds() * self.rate.max(1.);
            Some(Time::from_seconds(ahead).unwrap_or(AHEAD).max(fewest))
        } else {
            None
        };
        self.full = self.player.has_pictures(ahead);
        if self.full && runs {
            self.room = Some(self.now + REFILL);
        }
        self.full
    }

    /// Go to the next picture, or to the one before.
    fn go(&mut self, moment: Moment, forward: bool) -> Option<Step> {
        self.locate(moment);
        self.attempt(|core| {
            if forward {
                core.reach_next();
            }
            core.player.step(forward, core.now, core.position)
        })
        .flatten()
    }

    /// Take what the next picture needs, for a viewer who wants to see it now.
    fn reach_next(&mut self) {
        while self.step.len() < DEEPEST && !self.player.has_next_picture() {
            let Some(packet) = self.next(Lane::Picture) else {
                return;
            };
            self.step.push_back(packet);
        }
    }

    /// Come back when the decoder has got further. Nothing else happens on the queue of
    /// this player while something waits on it.
    fn pause(&mut self) -> Option<SampleBuffer> {
        const MOMENT: Duration = Duration::from_millis(3);
        self.room = Some(self.now + MOMENT);
        None
    }

    fn fail(&mut self, trouble: Trouble) -> Option<SampleBuffer> {
        self.losses += 1;
        // A device that never keeps its decoder has none.
        let lasts = self.losses < 3;
        self.trouble = Some(if lasts { trouble } else { Trouble::Refused });
        None
    }

    /// Whether an output has all of this source, so that another one can go on there. That is
    /// also so if the source has nothing for it, such as a film without sound.
    fn is_through(&self, lane: Lane) -> bool {
        let has_all = match lane {
            Lane::Sound => self.waiting.is_none(),
            // A picture can still wait here for its decoder.
            Lane::Picture => {
                self.upright.is_empty()
                    && self.after.is_none()
                    && self.step.is_empty()
                    && self.trouble.is_none()
            }
        };
        has_all && (self.player.is_through(lane) || self.player.is_unused(lane))
    }

    /// Where another source can follow on the clock of the outputs.
    fn exit(&mut self) -> Option<Time> {
        let exit = self.attempt(|core| core.player.exit()).flatten();
        exit.map(|exit| exit + self.offset)
    }

    fn sounds(&mut self) -> Option<Vec<Packet>> {
        let first = match self.waiting.take() {
            Some(packet) => packet,
            None => self.next(Lane::Sound)?,
        };
        if self.buffers.rejects_flac(&first) {
            self.failure = Some(Some(News::Declined("a codec that this device lacks")));
            return None;
        }
        let mut packets = vec![first];
        while let Some(packet) = self.next(Lane::Sound) {
            if !self.buffers.joins(&packets, &packet) {
                self.waiting = Some(packet);
                break;
            }
            packets.push(packet);
        }
        Some(packets)
    }
}

fn offered(offer: &Offer) -> Value {
    let qualities = |list: &[Quality]| {
        list.iter()
            .map(|quality| {
                json!({
                    "bandwidth": quality.bandwidth,
                    "mime": quality.mime,
                    "label": quality.label,
                    "language": quality.language,
                    "description": quality.description,
                    "generated": quality.making.generated,
                    "translated": quality.making.translated,
                    "range": quality.formats.video_range.unwrap_or_default(),
                    "width": quality.shape.size.map(|(width, _)| width),
                    "height": quality.shape.size.map(|(_, height)| height),
                    "frameRate": quality.shape.frame_rate(),
                    "channels": quality.shape.channels,
                })
            })
            .collect::<Vec<_>>()
    };
    let subtitles = |list: &[Subtitle]| {
        list.iter()
            .map(|subtitle| {
                json!({
                    "label": subtitle.label,
                    "language": subtitle.language,
                    "codec": subtitle.codec,
                    "forced": subtitle.forced,
                    "generated": subtitle.making.generated,
                    "translated": subtitle.making.translated,
                    "service": subtitle.inside.map(|inside| inside.service.instream_id()),
                })
            })
            .collect::<Vec<_>>()
    };
    json!({
        "pictures": qualities(&offer.pictures),
        "sounds": qualities(&offer.sounds),
        "subtitles": subtitles(&offer.subtitles),
        "twoSubtitles": offer.two_subtitles,
    })
}

/// A caption as Swift reads it, here and in files that an application opens itself.
pub(crate) fn cue(cue: &Cue) -> Value {
    let mut value = json!({
        "start": cue.start,
        // An open broadcast screen has no end yet. Infinity would become null in JSON.
        "end": cue.end.min(Time::MAX.as_seconds()),
        "text": cue.text,
        "placement": cue.placement.map(|p| json!({
            "x": p.x, "y": p.y, "anchorX": p.anchor_x, "anchorY": p.anchor_y,
            "line": p.line, "size": p.size, "align": p.align,
            "physical": p.physical, "logicalAnchor": p.logical_anchor,
            "direction": match p.direction {
                Direction::Left => -1,
                Direction::Right => 1,
                Direction::Horizontal => 0,
            },
            "region": p.region.map(|r| json!({
                "index": r.index, "lines": r.lines, "scrollUp": r.scroll_up,
            })),
        })),
    });
    if cue.animated() {
        value["animated"] = Value::Bool(true);
    }
    if let Some(style) = &cue.appearance
        && let Some(frame) = style.sampled()
    {
        let syllables = frame
            .karaoke
            .iter()
            .map(|k| {
                json!({
                    "start": k.start, "end": k.end, "progress": k.progress,
                    "secondary": k.secondary, "outline": k.outline,
                })
            })
            .collect::<Vec<_>>();
        value["frame"] = json!({
            "opacity": frame.opacity, "scaleX": frame.scale[0], "scaleY": frame.scale[1],
            "rotation": frame.rotation, "karaoke": syllables,
            "rgba": style.rgba, "size": style.size,
            "outline": style.outline.map(|(size, color)| json!({"size":size,"color":color})),
            "shadow": style.shadow.map(|(size, color)| json!({"size":size,"color":color})),
        });
    }
    if !cue.styles.is_empty() {
        // Each run is a start and an end in UTF-16, and four bits of decoration.
        let runs = cue.styles.iter();
        if runs.clone().any(|r| r.color.is_some()) {
            value["colors"] = runs.clone().map(|r| r.color).collect();
        }
        value["decorations"] = runs
            .flat_map(|run| [run.start, run.end, u16::from(run.flags)])
            .collect();
    }
    value
}

/// Get the system ready for the usual codecs, on a thread of its own. Only the first call counts.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_prepare() {
    sample::ask_ahead();
}

/// Opens a player, or gives null for an address or a number that makes no sense.
///
/// # Safety
/// Both structures and their texts are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_open(
    source: *const Opening,
    preferences: *const Wishes,
) -> *mut Core {
    // SAFETY: the host lends both structures until the call returns.
    let (Some(source), Some(wishes)) =
        (unsafe { source.as_ref() }, unsafe { preferences.as_ref() })
    else {
        return ptr::null_mut();
    };
    // SAFETY: the host lends its texts until the call returns.
    let (address, backups) = unsafe { (source.address.read(), source.backups.read()) };
    // SAFETY: as above.
    let (content, session) = unsafe { (source.content.read(), source.session.read()) };
    let opened = contain(|| {
        let source = Source {
            address: address?.into(),
            backups: backups
                .unwrap_or_default()
                .lines()
                .map(Into::into)
                .collect(),
            kind: match source.kind {
                1 => Some(Kind::Stream),
                2 => Some(Kind::Film),
                _ => None,
            },
            start: time(source.start),
            nearby: source.nearby != 0,
            date: time(source.date)?,
            client_data: session
                .filter(|name| !name.is_empty())
                .map(|session| ClientData {
                    content: content.unwrap_or_default().into(),
                    session: session.into(),
                    headers: source.in_headers != 0,
                }),
            breaks: source.breaks != 0,
        };
        let core = Core::new(source, wishes.preferences()?);
        Some(Box::into_raw(Box::new(core)))
    });
    opened.flatten().unwrap_or(ptr::null_mut())
}

/// Ends a player and frees what it lent.
///
/// # Safety
/// The pointer comes from `player_open`, and nothing uses it after this.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_close(player: *mut Core) {
    if !player.is_null() {
        // SAFETY: `player_open` made this box, and the host gives it back once.
        let core = unsafe { Box::from_raw(player) };
        contain(|| drop(core));
    }
}

/// Runs a call for a player.
///
/// # Safety
/// The pointer is null or comes from `player_open`, and no other call uses it now.
#[expect(unsafe_code, reason = "the host names its player by a pointer")]
unsafe fn with<T: Default>(player: *mut Core, body: impl FnOnce(&mut Core) -> T) -> T {
    // SAFETY: by the contract of every function below, this is the only reference.
    unsafe { player.as_mut() }.map(body).unwrap_or_default()
}

/// Declares functions that only pass an event on.
macro_rules! events {
    ($($(#[$about:meta])* $name:ident($($input:ident: $kind:ty),*) => $event:expr;)*) => {$(
        $(#[$about])*
        ///
        /// # Safety
        /// The player comes from `player_open`. Calls for one player come one at a time.
        #[expect(unsafe_code, reason = "versioned C symbol")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(player: *mut Core, moment: Moment, $($input: $kind),*) {
            // SAFETY: the host keeps to the contract above.
            unsafe {
                with(player, |core| {
                    let event: Option<Event<'_>> = $event;
                    if let Some(event) = event {
                        core.handle(moment, event);
                    }
                });
            }
        }
    )*};
}

events! {
    /// The viewer wants to be somewhere else.
    xvp_apple_v1_player_seek(to: i64) => time(to).map(Event::Seek);
    /// The viewer chose a quality or a track, or leaves it to the player.
    xvp_apple_v1_player_select(output: u32, choice: i32) => lane(output).map(|lane| {
        Event::Select { lane, choice: usize::try_from(choice).ok() }
    });
    /// The viewer chose subtitles, or none.
    xvp_apple_v1_player_subtitle(choice: i32, delay: i64) => Some(Event::Subtitle {
        choice: usize::try_from(choice).ok(),
        delay: time(delay).unwrap_or(Time::ZERO),
    });
    /// The viewer chose a second language, or none.
    xvp_apple_v1_player_second_subtitle(choice: i32, delay: i64) => Some(Event::SecondSubtitle {
        choice: usize::try_from(choice).ok(),
        delay: time(delay).unwrap_or(Time::ZERO),
    });
    /// The viewer points at a moment, or no longer does.
    xvp_apple_v1_player_preview(at: i64) => Some(Event::Preview(time(at)));
    /// Something happened in the player that shows the breaks of a stream.
    xvp_apple_v1_player_second(number: u32, event: u32, at: i64) => Some(Event::Second {
        number,
        event: match event {
            0 => breaks::Event::Ready,
            1 => breaks::Event::At(time(at).unwrap_or(Time::ZERO)),
            2 => breaks::Event::Ended(time(at).unwrap_or(Time::ZERO)),
            _ => breaks::Event::Failed,
        },
    });
    /// The viewer wants to leave the break that plays.
    xvp_apple_v1_player_skip() => Some(Event::Skip);
    /// All of a download arrived.
    xvp_apple_v1_player_finished(id: u32) => Some(Event::Finished(id));
    /// A download ended early.
    xvp_apple_v1_player_broke(id: u32, cause: u32) => Some(Event::Broke {
        id,
        cause: match cause {
            1 => Cause::Timeout,
            2 => Cause::Refused,
            _ => Cause::Lost,
        },
    });
    /// An output cannot decode what it was given last.
    xvp_apple_v1_player_refused(output: u32) => lane(output).map(Event::Refused);
    /// The picture of the last seek is on the screen.
    xvp_apple_v1_player_landed() => Some(Event::Landed);
    /// The device has no network, or has one again.
    xvp_apple_v1_player_network(away: u32) => Some(Event::Network { away: away != 0 });
    /// A deadline has come.
    xvp_apple_v1_player_tick() => Some(Event::Tick);
}

/// The viewer wants to play, or to pause.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_play(player: *mut Core, moment: Moment, wanted: u32) {
    // SAFETY: the host keeps to the contract above.
    unsafe { with(player, |core| core.play(moment, wanted != 0)) };
}

/// How fast to play.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_rate(player: *mut Core, moment: Moment, rate: f64) {
    // SAFETY: the host keeps to the contract above.
    unsafe { with(player, |core| core.set_speed(moment, rate)) };
}

/// Change the gains for the next sound buffer without moving the clock.
///
/// # Safety
/// Calls for the same player are serial. The gains point to `size` signed bytes.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_equalizer(
    player: *mut Core,
    gains: *const i8,
    size: usize,
) {
    if gains.is_null() || size != 10 {
        return;
    }
    // SAFETY: The caller lends ten gains, copied before returning.
    let values = unsafe { gains.cast::<crate::equalizer::Gains>().read() };
    if values.iter().all(|gain| (-12..=12).contains(gain)) {
        // SAFETY: Calls for the player are serial.
        unsafe { with(player, |core| core.buffers.equalize(values)) };
    }
}

/// How much later the sound comes than the pictures, or earlier for a negative time.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_delay(player: *mut Core, moment: Moment, delay: i64) {
    let Some(delay) = time(delay) else { return };
    // SAFETY: the host keeps to the contract above.
    unsafe { with(player, |core| core.set_delay(moment, delay)) };
}

/// The system runs short of memory, or no longer does. Until then this source gets by with
/// little.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_scarce(
    player: *mut Core,
    moment: Moment,
    is_scarce: u32,
) {
    // SAFETY: the host keeps to the contract above.
    unsafe { with(player, |core| core.save(moment, is_scarce != 0)) };
}

/// An output dropped what it was given.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_lost(player: *mut Core, moment: Moment, output: u32) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        with(player, |core| {
            let Some(lane) = lane(output) else { return };
            if lane == Lane::Sound {
                core.waiting = None;
            }
            core.handle(moment, Event::Lost(lane));
        });
    }
}

/// What the application, the screen and the device allow has changed.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time. The
/// preferences and their text are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_prefer(
    player: *mut Core,
    moment: Moment,
    preferences: *const Wishes,
) {
    // SAFETY: the host lends the structure until the call returns.
    let Some(preferences) = unsafe { preferences.as_ref() }.and_then(Wishes::preferences) else {
        return;
    };
    // SAFETY: the host keeps to the contract above.
    unsafe { with(player, |core| core.prefer(moment, preferences)) };
}

/// A server answered, or whoever else has the bytes.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time. The
/// response and its texts are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_responded(
    player: *mut Core,
    moment: Moment,
    id: u32,
    answer: *const Answer,
) {
    // SAFETY: the response has the same lifetime. No station information was supplied.
    unsafe { xvp_apple_v1_player_radio_response(player, moment, id, answer, Text::default(), 0) }
}

/// A server answered with the name of a station or the spacing of its song titles.
///
/// # Safety
/// As for [`xvp_apple_v1_player_responded`]. The station name lives through the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_radio_response(
    player: *mut Core,
    moment: Moment,
    id: u32,
    answer: *const Answer,
    station: Text,
    interval: u32,
) {
    // SAFETY: the host lends the structure until the call returns.
    let Some(answer) = (unsafe { answer.as_ref() }) else {
        return;
    };
    // SAFETY: the texts live as long as the structure that names them.
    let [range, version, date, address, station] = [
        answer.range,
        answer.version,
        answer.date,
        answer.address,
        station,
    ]
    .map(|text| unsafe { text.read() });
    let response = Response {
        status: u16::try_from(answer.status).unwrap_or(0),
        length: u64::try_from(answer.length).ok(),
        range,
        version,
        date,
        wait: u64::try_from(answer.wait_ms)
            .ok()
            .map(Duration::from_millis),
        address: address.unwrap_or_default(),
        nearby: answer.nearby != 0,
        station,
        interval: (interval > 0).then_some(interval),
    };
    // SAFETY: the host keeps to the contract above.
    unsafe {
        with(player, |core| {
            core.handle(moment, Event::Responded { id, response })
        })
    };
}

/// Some more of a download arrived.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time. The bytes
/// are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_received(
    player: *mut Core,
    moment: Moment,
    id: u32,
    bytes: *const u8,
    size: usize,
) {
    if bytes.is_null() || size == 0 {
        return;
    }
    // SAFETY: the host lends this many bytes until the call returns.
    let bytes = unsafe { slice::from_raw_parts(bytes, size) };
    // SAFETY: the host keeps to the contract above.
    unsafe {
        with(player, |core| {
            core.handle(moment, Event::Received { id, bytes })
        })
    };
}

/// The next thing to do. Its texts belong to the player and last until the next call.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_order(player: *mut Core) -> Task {
    // SAFETY: the host keeps to the contract above.
    unsafe { with(player, Core::order) }
}

/// The next sample for a renderer, which the caller releases, or null.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_sample(player: *mut Core, output: u32) -> *mut c_void {
    // SAFETY: the host keeps to the contract above.
    let sample = unsafe {
        with(player, |core| {
            let lane = lane(output)?;
            core.attempt(|core| core.sample(lane)).flatten()
        })
    };
    sample.map_or(ptr::null_mut(), SampleBuffer::into_raw)
}

/// Shared by the old and new output queues during a change of route.
pub struct Sidecar {
    first: Option<Arc<Sheet>>,
    second: Option<(Arc<Sheet>, f64)>,
}

enum Sheet {
    Disc(Mutex<Sup>),
    Images(Vec<Cue>),
}

impl Sheet {
    fn open(file: &[u8]) -> Option<Self> {
        if file.starts_with(b"PG") {
            return Sup::parse(file).map(|track| Self::Disc(Mutex::new(track)));
        }
        let cues = xvp_core::captions::parse(str::from_utf8(file).ok()?)?;
        cues.iter()
            .all(|cue| cue.picture.is_some())
            .then_some(Self::Images(cues))
    }

    fn pictures(&self, seconds: f64, size: Option<(u32, u32)>) -> Vec<Arc<Picture>> {
        match self {
            Self::Disc(track) => {
                let Ok(mut track) = track.lock() else {
                    return Vec::new();
                };
                if let Some(size) = size {
                    track.fit(size);
                }
                track.update(seconds);
                track.pictures().to_vec()
            }
            Self::Images(cues) => cues
                .iter()
                .take_while(|cue| cue.start <= seconds)
                .filter(|cue| seconds < cue.end)
                .filter_map(|cue| cue.picture.clone())
                .collect(),
        }
    }
}

impl Sidecar {
    fn show(
        &self,
        seconds: f64,
        sample: Option<&mut SampleBuffer>,
        embedded: &[Arc<Picture>],
    ) -> bool {
        let size = sample.as_deref().and_then(SampleBuffer::extent);
        let mut first = self
            .first
            .as_ref()
            .map_or_else(|| embedded.to_vec(), |t| t.pictures(seconds, size));
        let mut second = self.second.as_ref().map_or_else(
            || embedded.to_vec(),
            |(t, delay)| t.pictures(seconds - delay, size),
        );
        if let Some(sample) = sample {
            xvp_native::playback::separate_pictures(&mut first, &mut second);
            first.extend(second);
            sample.draw(first.iter().map(AsRef::as_ref));
            !first.is_empty()
        } else {
            !first.is_empty() || !second.is_empty()
        }
    }
}

/// # Safety
/// The caller lends `size` bytes for this call and owns the returned track.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_sup_open(bytes: *const u8, size: usize) -> *mut Sidecar {
    if bytes.is_null() || size > 32 << 20 {
        return ptr::null_mut();
    }
    // SAFETY: The caller lends these bytes until parsing has finished.
    let file = unsafe { slice::from_raw_parts(bytes, size) };
    contain(|| Sheet::open(file))
        .flatten()
        .map_or(ptr::null_mut(), |track| {
            Box::into_raw(Box::new(Sidecar {
                first: Some(Arc::new(track)),
                second: None,
            }))
        })
}

/// # Safety
/// Both tracks are borrowed during the call. The returned pair owns its references.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_sup_pair(
    first: *const Sidecar,
    second: *const Sidecar,
    delay: f64,
) -> *mut Sidecar {
    // SAFETY: The caller keeps both tracks alive for this call.
    let (a, b) = unsafe { (first.as_ref(), second.as_ref()) };
    let Some(track) = b.and_then(|t| t.first.clone()) else {
        return ptr::null_mut();
    };
    Box::into_raw(Box::new(Sidecar {
        first: a.and_then(|t| t.first.clone()),
        second: Some((track, delay)),
    }))
}

/// # Safety
/// The caller keeps the track alive until this call returns.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_sup_visible(track: *const Sidecar, seconds: f64) -> i32 {
    // SAFETY: The caller lends the track for this call.
    let Some(track) = (unsafe { track.as_ref() }) else {
        return 0;
    };
    contain(|| i32::from(track.show(seconds, None, &[]))).unwrap_or(0)
}

/// # Safety
/// The track came from `sup_open` and is no longer in use.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_sup_close(track: *mut Sidecar) {
    if !track.is_null() {
        // SAFETY: This is the last owner.
        drop(unsafe { Box::from_raw(track) });
    }
}

/// A mask of text from the host, in the colors of the viewer.
#[repr(C)]
pub struct CaptionMask {
    pixels: *const u8,
    width: u32,
    height: u32,
    ink: u32,
    background: u32,
    pictures: *const Sidecar,
    seconds: f64,
}

type Draw = extern "C" fn(*mut c_void, f64, Text) -> CaptionMask;

/// Independent text masks for the two languages of a picture.
#[repr(C)]
pub struct CaptionPair {
    bottom: CaptionMask,
    top: CaptionMask,
    bottom_edge: *const u8,
    top_edge: *const u8,
}

#[repr(C)]
pub struct CaptionLine {
    text: Text,
    decorations: *const u16,
    count: usize,
}

fn with_line<T>(cues: Vec<Cue>, body: impl FnOnce(CaptionLine) -> T) -> T {
    let mut text = String::new();
    let mut runs = Vec::new();
    for cue in cues {
        if !text.is_empty() {
            text.push('\n');
        }
        if !cue.styles.is_empty() {
            let offset = text.encode_utf16().count();
            for run in cue.styles {
                if let (Ok(start), Ok(end)) = (
                    u16::try_from(offset + usize::from(run.start)),
                    u16::try_from(offset + usize::from(run.end)),
                ) {
                    runs.extend([start, end, u16::from(run.flags)]);
                }
            }
        }
        text.push_str(&cue.text);
    }
    body(CaptionLine {
        text: text.as_bytes().into(),
        decorations: runs.as_ptr(),
        count: runs.len(),
    })
}

type DrawPair = extern "C" fn(*mut c_void, f64, CaptionLine, CaptionLine) -> CaptionPair;

enum CaptionDrawer {
    Combined(*mut c_void, Draw),
    Separate(*mut c_void, DrawPair),
}

impl CaptionDrawer {
    #[expect(unsafe_code, reason = "the host lends the masks for this call")]
    fn draw(
        &self,
        sample: &mut SampleBuffer,
        at: Time,
        player: &Player,
        embedded: &[Arc<Picture>],
    ) {
        match *self {
            Self::Combined(owner, draw) => {
                let text = player.text_at(at);
                let mask = draw(owner, at.as_seconds(), text.as_bytes().into());
                // SAFETY: The callback lends the mask until this picture is done.
                unsafe { mask.paint(sample, false, embedded, ptr::null()) };
            }
            Self::Separate(owner, draw) => {
                let [first, second] = player.text_tracks_at(at);
                let pair = with_line(first, |first| {
                    with_line(second, |second| draw(owner, at.as_seconds(), first, second))
                });
                // SAFETY: Both masks live until this picture is done.
                unsafe {
                    pair.bottom.paint(sample, false, embedded, pair.bottom_edge);
                    pair.top.paint(sample, true, &[], pair.top_edge);
                }
            }
        }
    }
}

impl CaptionMask {
    #[expect(unsafe_code, reason = "the caller lends the mask")]
    unsafe fn paint(
        &self,
        sample: &mut SampleBuffer,
        above: bool,
        embedded: &[Arc<Picture>],
        edge: *const u8,
    ) {
        // SAFETY: The host holds the track as long as the text mask.
        if let Some(track) = unsafe { self.pictures.as_ref() } {
            track.show(self.seconds, Some(sample), embedded);
        } else {
            sample.draw(embedded.iter().map(AsRef::as_ref));
        }
        let mask = self;
        if mask.pixels.is_null() || mask.width > 640 || mask.height > 320 {
            return;
        }
        let size = (mask.width as usize, mask.height as usize);
        // SAFETY: The host keeps these rows until the call for this picture returns.
        let pixels = unsafe { slice::from_raw_parts(mask.pixels, size.0 * size.1) };
        if !edge.is_null() {
            // SAFETY: An edge has the same extent and lifetime as the text.
            let shadow = unsafe { slice::from_raw_parts(edge, pixels.len()) };
            sample.caption(shadow, size, mask.ink & 0xff00_0000, 0, above);
        }
        sample.caption(pixels, size, mask.ink, mask.background, above);
    }
}

/// A pool for the reader, only while the small window has text to show.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_window_open() -> *mut sample::Frames {
    contain(sample::Frames::copier)
        .flatten()
        .map_or(ptr::null_mut(), |frames| Box::into_raw(Box::new(frames)))
}

/// # Safety
/// The pool belongs to this caller. The reader lends the pixel buffer and mask
/// until the call returns and releases the returned sample buffer.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_window_picture(
    pool: *mut sample::Frames,
    pixels: *const c_void,
    at: f64,
    duration: f64,
    mask: CaptionMask,
) -> *mut c_void {
    // SAFETY: The caller lends the same pool, pixels and mask.
    unsafe { xvp_apple_v1_window_positioned_picture(pool, pixels, at, duration, mask, 0) }
}

/// # Safety
/// The same as `xvp_apple_v1_window_picture`. Draw above a language already in the picture.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_window_positioned_picture(
    pool: *mut sample::Frames,
    pixels: *const c_void,
    at: f64,
    duration: f64,
    mask: CaptionMask,
    above: i32,
) -> *mut c_void {
    // SAFETY: The caller lends the pixels and mask for the copy.
    unsafe {
        copy_window(pool, pixels, at, duration, |sample| {
            mask.paint(sample, above != 0, &[], ptr::null())
        })
    }
}

/// # Safety
/// As for window_positioned_picture. Both masks live through this call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_window_caption_pair(
    pool: *mut sample::Frames,
    pixels: *const c_void,
    at: f64,
    duration: f64,
    pair: CaptionPair,
) -> *mut c_void {
    // SAFETY: The caller lends the pixels and both masks for the copy.
    unsafe {
        copy_window(pool, pixels, at, duration, |sample| {
            pair.bottom.paint(sample, false, &[], pair.bottom_edge);
            pair.top.paint(sample, true, &[], pair.top_edge);
        })
    }
}

#[expect(unsafe_code, reason = "the reader lends the picture and pool")]
unsafe fn copy_window(
    pool: *mut sample::Frames,
    pixels: *const c_void,
    at: f64,
    duration: f64,
    paint: impl FnOnce(&mut SampleBuffer),
) -> *mut c_void {
    let copy = contain(|| {
        let at = Time::from_seconds(at)?;
        let duration = Time::from_seconds(duration)?;
        // SAFETY: The caller lends these exclusively.
        unsafe {
            let mut sample = pool.as_mut()?.copy(pixels, at, duration)?;
            paint(&mut sample);
            Some(sample)
        }
    });
    copy.flatten()
        .map_or(ptr::null_mut(), SampleBuffer::into_raw)
}

/// # Safety
/// The pool comes from `window_open` and is no longer in use.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_window_close(pool: *mut sample::Frames) {
    if !pool.is_null() {
        // SAFETY: This is the only owner of the pool.
        drop(unsafe { Box::from_raw(pool) });
    }
}

/// The next picture for a small window. The caller releases it.
///
/// # Safety
/// Calls are serial. The host keeps the owner and any mask of width × height
/// bytes alive throughout this call, and does not call the player from `draw`.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_captioned_picture(
    player: *mut Core,
    owner: *mut c_void,
    draw: Draw,
) -> *mut c_void {
    // SAFETY: The caller lends the player and callback.
    unsafe { captioned(player, CaptionDrawer::Combined(owner, draw)) }
}

/// # Safety
/// As for player_captioned_picture. The callback lends both masks for this call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_caption_pair(
    player: *mut Core,
    owner: *mut c_void,
    draw: DrawPair,
) -> *mut c_void {
    // SAFETY: The caller lends the player and callback.
    unsafe { captioned(player, CaptionDrawer::Separate(owner, draw)) }
}

#[expect(unsafe_code, reason = "the host lends the player")]
unsafe fn captioned(player: *mut Core, window: CaptionDrawer) -> *mut c_void {
    // SAFETY: The host lends the player and window exclusively.
    let sample = unsafe {
        with(player, |core| {
            core.attempt(|core| core.picture(Some(&window))).flatten()
        })
    };
    sample.map_or(ptr::null_mut(), SampleBuffer::into_raw)
}

/// The next picture of the last preview, which the caller releases, or null.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_preview_sample(player: *mut Core) -> *mut c_void {
    // SAFETY: the host keeps to the contract above.
    let sample = unsafe {
        with(player, |core| {
            core.attempt(|core| {
                let packet = core.previews.next()?;
                core.preview_buffers.wrap(&[packet])
            })
            .flatten()
            .map(SampleBuffer::into_raw)
        })
    };
    sample.unwrap_or(ptr::null_mut())
}

/// When to call `tick`, or `u64::MAX`.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_deadline(player: *mut Core) -> u64 {
    // SAFETY: the host keeps to the contract above.
    let deadline = unsafe { with(player, Core::deadline) };
    let deadline = deadline.map(|at| u64::try_from(at.as_nanos()));
    deadline.and_then(Result::ok).unwrap_or(u64::MAX)
}

/// Go to the next picture, or to the one before, and return its time. There is no time if
/// there is no such picture.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time. There is
/// room for one number.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_step(
    player: *mut Core,
    moment: Moment,
    forward: u32,
    ready: *mut u32,
) -> i64 {
    // SAFETY: the host keeps to the contract above.
    let step = unsafe { with(player, |core| core.go(moment, forward != 0)) };
    // SAFETY: the host has room for it.
    if let Some(ready) = unsafe { ready.as_mut() } {
        *ready = u32::from(step.is_some_and(|step| step.ready));
    }
    step.map_or(NO_TIME, |step| step.to.units())
}

/// Whether it is time to open what comes after this source.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_ending(player: *mut Core) -> u32 {
    // SAFETY: the host keeps to the contract above.
    let is_ending = unsafe { with(player, |core| core.attempt(|core| core.player.is_ending())) };
    is_ending.unwrap_or_default().into()
}

/// Where another source can follow on the clock of the outputs, if it can.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_exit(player: *mut Core) -> i64 {
    // SAFETY: the host keeps to the contract above.
    let exit = unsafe { with(player, Core::exit) };
    exit.map_or(NO_TIME, Time::units)
}

/// Begin with what the player before this one knows about the connection. Call this before
/// anything else.
///
/// # Safety
/// Both players come from `player_open`, and are not the same. Calls for one player come one
/// at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_expect(player: *mut Core, before: *mut Core) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        with(player, |core| {
            with(before, |before| core.player.expect(&before.player));
        });
    };
}

/// Say whether another source follows at the exit, so that this one is not over there.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_lead(player: *mut Core, leads: u32) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        with(player, |core| {
            core.leads = leads != 0;
            core.player.set_followed(core.leads);
        });
    };
}

/// Whether an output has all of this source, so that another one can go on there.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_through(player: *mut Core, output: u32) -> u32 {
    // SAFETY: the host keeps to the contract above.
    let is_through = unsafe {
        with(player, |core| {
            lane(output).is_some_and(|lane| core.is_through(lane))
        })
    };
    is_through.into()
}

/// Where this source begins on its own timeline, if it can follow another one.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_entrance(player: *mut Core) -> i64 {
    // SAFETY: the host keeps to the contract above.
    let entrance = unsafe { with(player, |core| core.attempt(|core| core.player.entrance())) };
    entrance.flatten().map_or(NO_TIME, Time::units)
}

/// Put the beginning of this source at a time of the clock.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_place(player: *mut Core, at: i64, follows: u32) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        with(player, |core| {
            core.place(Time::from_units(at), follows != 0)
        });
    }
}

/// How things are going.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_health(player: *mut Core) -> Health {
    // SAFETY: the host keeps to the contract above.
    let health = unsafe { with(player, |core| core.attempt(|core| core.player.health())) };
    health.map_or_else(Health::default, |health| Health {
        buffered: health.buffered.units(),
        speed: health.speed,
        received: health.received,
        kept: health.kept,
        waited_ms: u64::try_from(health.waited.as_millis()).unwrap_or(u64::MAX),
        stalls: health.stalls,
    })
}

/// Write up to `capacity` pairs of start and end, and return how many there are.
///
/// # Safety
/// The player comes from `player_open`. Calls for one player come one at a time. There is
/// room for twice `capacity` numbers.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_player_buffered(
    player: *mut Core,
    pairs: *mut i64,
    capacity: usize,
) -> usize {
    // SAFETY: the host keeps to the contract above.
    let stretches = unsafe { with(player, |core| core.attempt(|core| core.player.buffered())) };
    let stretches = stretches.unwrap_or_default();
    if pairs.is_null() || capacity > 1024 {
        return stretches.len();
    }
    // SAFETY: the host lends this much room until the call returns, and nobody else uses it.
    let room = unsafe { slice::from_raw_parts_mut(pairs, capacity * 2) };
    for (pair, (start, end)) in room.as_chunks_mut::<2>().0.iter_mut().zip(&stretches) {
        pair.copy_from_slice(&[start.units(), end.units()]);
    }
    stretches.len()
}
