//! The streaming engine, driven by a page.
//!
//! [`StreamEngine`] takes what happens in the browser and answers with calls to
//! its [`Host`], one for each command. Media stays in the memory of the page.
//! Only the few bytes that tell where a segment starts are read here.

mod broadcast;

pub use broadcast::BroadcastText;

use crate::{
    captions::CaptionTimeline,
    fragment::{self, EventMessage},
};
use broadcast::Captions;
use js_sys::Uint8Array;
use std::{collections::HashMap, rc::Rc, time::Duration};
use wasm_bindgen::prelude::*;
use xvp_core::{
    adaptive::{Resource, smooth},
    captions::carried::Given,
    engine::{
        Command, Engine, Error, Event, Failure, Held, Lock, Missing, Picture, Preferences, Purpose,
        Quality, RequestId, Subtitle, Took, Track, View,
    },
    fragment::Clock,
    history::History,
    recovery::PictureProgress,
    source::DOWNLOAD_LIMIT,
    time::Time,
};

#[wasm_bindgen]
extern "C" {
    /// Carries out what the engine decides. No method may call the engine back
    /// before it returns.
    #[wasm_bindgen(typescript_type = "object")]
    pub type Host;
    /// Milliseconds on a clock that never goes backwards.
    #[wasm_bindgen(method)]
    fn now(this: &Host) -> f64;
    #[wasm_bindgen(method)]
    fn supported(this: &Host, mime: &str) -> bool;
    /// Call `tick` after this many milliseconds, instead of any time before.
    #[wasm_bindgen(method)]
    fn wake(this: &Host, delay: Option<f64>);
    /// Download something for the engine: `m` for a manifest, `p` for a playlist,
    /// `t` for a clock, `h` for one that is read from the headers, `x` for an
    /// index inside a file, `c` for subtitles and `r` for a steering service.
    #[wasm_bindgen(method)]
    fn read(this: &Host, id: u32, kind: &str, url: &str, first: Option<f64>, limit: u32);
    /// Give the next download up if its server is silent for this many
    /// milliseconds.
    #[wasm_bindgen(method)]
    fn hurry(this: &Host, id: u32, patience: f64);
    /// Do not take the next download from a cache.
    #[wasm_bindgen(method)]
    fn doubt(this: &Host, id: u32);
    /// The next download is encrypted with a key that is here.
    #[wasm_bindgen(method)]
    fn lock(this: &Host, id: u32, key: u32, iv: &[u8]);
    /// Download media: `i` for a setup, `s` for a segment, `k` for a key and `g`
    /// for a picture on the timeline.
    #[wasm_bindgen(method)]
    fn load(
        this: &Host,
        id: u32,
        kind: &str,
        url: &str,
        first: Option<f64>,
        limit: u32,
        media: Media,
    );
    /// Keep these bytes until they are appended or cancelled.
    #[wasm_bindgen(method)]
    fn store(this: &Host, id: u32, bytes: &Uint8Array);
    #[wasm_bindgen(method)]
    fn cancel(this: &Host, id: u32);
    /// One of the qualities to choose from. The first one replaces those before.
    #[wasm_bindgen(method)]
    fn rendition(
        this: &Host,
        track: u32,
        index: u32,
        bandwidth: f64,
        label: &str,
        language: &str,
        description: bool,
        generated: bool,
        translated: bool,
        range: &str,
        codecs: &str,
        supplemental: &str,
    );
    /// One more track of subtitles. Those inside the picture come with a reader.
    #[wasm_bindgen(method)]
    fn subtitle(
        this: &Host,
        label: &str,
        language: &str,
        codec: &str,
        forced: bool,
        generated: bool,
        translated: bool,
        inside: Option<BroadcastText>,
    );
    /// The chosen subtitles for a stretch, or none if they could not be loaded.
    #[wasm_bindgen(method)]
    fn cues(this: &Host, second: bool, from: f64, until: f64, cues: Option<CaptionTimeline>);
    /// The captions inside the picture have changed.
    #[wasm_bindgen(method)]
    fn captioned(this: &Host);
    #[wasm_bindgen(method)]
    fn selected(this: &Host, track: u32, index: u32);
    /// Set up the outputs, each with a format that it may start with.
    #[wasm_bindgen(method)]
    fn outputs(this: &Host, video: Option<String>, audio: Option<String>);
    #[wasm_bindgen(method)]
    fn timeline(this: &Host, start: f64, end: f64, live: bool, distance: f64);
    #[wasm_bindgen(method)]
    fn release(this: &Host, until: f64);
    /// The date at position zero, in milliseconds since 1970.
    #[wasm_bindgen(method)]
    fn date(this: &Host, zero: Option<f64>);
    /// Something that the service marks on the timeline, such as an ad.
    #[wasm_bindgen(method)]
    fn mark(
        this: &Host,
        start: f64,
        length: Option<f64>,
        number: f64,
        class: &str,
        attributes: &str,
    );
    /// The manifest announces something at a moment of the timeline.
    #[wasm_bindgen(method)]
    fn announce(this: &Host, message: EventMessage);
    /// One thing that the service says about the whole stream. It has a value, or
    /// the address of a file, which can be anything if `raw` is set, or else is JSON.
    #[wasm_bindgen(method)]
    fn about(this: &Host, id: &str, language: &str, value: &str, file: Option<&str>, raw: bool);
    /// The media will need a licence for this `pssh` box.
    #[wasm_bindgen(method)]
    fn licence(this: &Host, data: &[u8]);
    /// Give a segment to an output, without its first `skip` bytes. With `again`
    /// the output has the beginning of what is left too.
    #[wasm_bindgen(method)]
    fn give(
        this: &Host,
        track: u32,
        mime: &str,
        setup: Option<u32>,
        media: u32,
        shift: f64,
        skip: u32,
        again: bool,
        start: f64,
        end: f64,
    );
    /// Go on somewhere else. Only media in the stretch from `from` until `until`
    /// may stay.
    #[wasm_bindgen(method)]
    fn flush(this: &Host, to: f64, from: Option<f64>, until: Option<f64>);
    /// Empty one output. Its media comes again from the playhead on.
    #[wasm_bindgen(method)]
    fn replace(this: &Host, track: u32);
    /// The picture for the timeline is one cell of a grid in this image.
    #[wasm_bindgen(method)]
    fn cell(this: &Host, media: u32, column: u32, row: u32, columns: u32, rows: u32);
    /// The picture for the timeline is this many seconds into this video.
    #[wasm_bindgen(method)]
    fn frame(this: &Host, setup: Option<u32>, media: u32, at: f64);
    /// There is no picture for the timeline.
    #[wasm_bindgen(method)]
    fn blank(this: &Host);
    /// Move the playhead over a hole in the media.
    #[wasm_bindgen(method)]
    fn skip(this: &Host, to: f64);
    #[wasm_bindgen(method)]
    fn finish(this: &Host, track: u32);
    #[wasm_bindgen(method)]
    fn fail(
        this: &Host,
        code: &str,
        message: &str,
        status: Option<u16>,
        wait: Option<f64>,
        refused: bool,
    );
}

/// What a page may want to know about the media that it loads.
#[wasm_bindgen]
#[derive(Clone, Copy, Default)]
pub struct Media {
    /// 0 for the picture and 1 for the sound.
    pub track: u32,
    /// Advertised bits per second.
    pub bitrate: f64,
    /// The same for the best quality of this track.
    pub top: f64,
    /// How long a segment plays, in seconds.
    pub seconds: f64,
    /// Bits per second that the network carried lately, or 0.
    pub speed: f64,
    /// Whether the output can take it while it arrives.
    pub progressive: bool,
    /// Whether it can still be recording. Then the server sends it in pieces.
    pub growing: bool,
}

/// How to read and to announce the media of one setup.
#[derive(Clone)]
struct Format {
    mime: String,
    clock: Option<Clock>,
    /// The tracks that the browser must not play.
    hidden: Vec<u32>,
}

/// A download that the engine waits for.
enum Load {
    /// The engine reads these bytes itself.
    Plain,
    Key,
    /// Part of a picture for the timeline.
    Picture {
        /// The address, if its bytes have to be rewritten.
        smooth: Option<String>,
    },
    Setup {
        track: Track,
        mime: String,
    },
    Segment {
        track: Track,
        setup: Option<u32>,
        /// The address, if its bytes have to be rewritten.
        smooth: Option<String>,
        /// Whether the output gets it while it arrives.
        given: bool,
    },
}

/// A segment, or its beginning, that arrived before the setup that tells its
/// clock.
struct Early {
    track: Track,
    bytes: Uint8Array,
    /// How long it took, if this is all of it.
    took: Option<Took>,
}

/// One streaming session.
#[wasm_bindgen]
pub struct StreamEngine {
    engine: Engine,
    pictures: PictureProgress,
    host: Host,
    loads: HashMap<u32, Load>,
    formats: HashMap<u32, Format>,
    /// The setup last asked for of each track.
    setups: [Option<u32>; 2],
    early: HashMap<u32, Early>,
    /// Segments that the host keeps until the output gets them.
    segments: HashMap<u32, Uint8Array>,
    captions: Captions,
    /// How many subtitles the host knows.
    subtitles: usize,
    /// The quality last loaded of each track.
    selected: [Option<usize>; 2],
    /// Bits per second of every quality.
    rates: [Vec<u64>; 2],
    /// Whether the headers of the media name its formats better.
    hls: bool,
}

const fn number(track: Track) -> u32 {
    match track {
        Track::Video => 0,
        Track::Audio => 1,
    }
}

const fn track(number: u32) -> Track {
    if number == 0 {
        Track::Video
    } else {
        Track::Audio
    }
}

fn stretches(held: &[f64]) -> Vec<Held> {
    let stretch = |numbers: &[f64; 3]| {
        Some(Held {
            track: track(numbers[0] as u32),
            from: Time::from_seconds(numbers[1])?,
            until: Time::from_seconds(numbers[2])?,
        })
    };
    held.as_chunks().0.iter().filter_map(stretch).collect()
}

#[wasm_bindgen]
impl StreamEngine {
    /// Nothing happens before `open`.
    #[wasm_bindgen(constructor)]
    pub fn new(host: Host) -> Self {
        Self {
            engine: Engine::default(),
            pictures: PictureProgress::default(),
            host,
            loads: HashMap::new(),
            formats: HashMap::new(),
            setups: [None; 2],
            early: HashMap::new(),
            segments: HashMap::new(),
            captions: broadcast::reader(),
            subtitles: 0,
            selected: [None; 2],
            rates: [Vec::new(), Vec::new()],
            hls: false,
        }
    }

    /// Open a manifest. `date` counts milliseconds since 1970.
    pub fn open(&mut self, address: &str, date: f64) {
        let date = Time::from_seconds(date / 1000.0).unwrap_or_default();
        self.handle(Event::Open { address, date });
    }

    /// Do without something that the output refused in an earlier session. It is
    /// named as `load` named it.
    pub fn avoid(&mut self, address: &str, first: Option<f64>, limit: f64) {
        let range = first.map(|first| (first as u64, (first + limit) as u64 - 1));
        let path = address.to_owned();
        self.handle(Event::Avoid(Resource { path, range }));
    }

    /// The viewer wants to play, or to pause.
    pub fn play(&mut self, wanted: bool) {
        self.handle(if wanted { Event::Play } else { Event::Pause });
    }

    /// The viewer watches faster or slower from now on.
    pub fn rate(&mut self, rate: f64) {
        self.handle(Event::Rate(rate));
    }

    /// The next resource, while the current video request is still in flight.
    pub fn successor(&self, id: u32, seconds: f64) -> Option<String> {
        self.engine
            .successor(RequestId::from_host(id), Time::from_seconds(seconds)?)
    }

    /// The browser can finish seeking with the rest of the current append.
    pub fn continues(
        &mut self,
        seconds: f64,
        held: &[f64],
        start: Option<f64>,
        end: Option<f64>,
    ) -> bool {
        let Some(to) = Time::from_seconds(seconds) else {
            return false;
        };
        let finishing = start
            .and_then(Time::from_seconds)
            .zip(end.and_then(Time::from_seconds));
        if !self.engine.continues(to, &stretches(held), finishing) {
            return false;
        }
        self.handle(Event::Position(to));
        true
    }

    /// The viewer wants to be somewhere else. `held` has three numbers for each
    /// stretch of media that the output can keep: its track, start and end.
    /// `pending` is the previous target if the browser is still seeking.
    pub fn seek(&mut self, seconds: f64, held: &[f64], pending: Option<f64>) {
        let to = Time::from_seconds(seconds).unwrap_or_default();
        if !held.is_empty()
            && let Some(from) = pending.and_then(Time::from_seconds)
            && self.engine.same_segment(from, to)
        {
            return self.handle(Event::Position(to));
        }
        let held = stretches(held);
        self.handle(Event::Seek { to, held: &held });
    }

    /// The viewer points at a moment of the timeline, or no longer does.
    pub fn preview(&mut self, seconds: Option<f64>) {
        self.handle(Event::Preview(seconds.and_then(Time::from_seconds)));
    }

    /// The output has come this far.
    pub fn position(&mut self, seconds: f64) {
        if let Some(at) = Time::from_seconds(seconds) {
            self.handle(Event::Position(at));
        }
    }

    /// Omit the frame count when the output cannot be observed.
    pub fn frozen(&mut self, now: f64, seconds: f64, frames: Option<u32>) -> bool {
        let Some(frames) = frames else {
            self.pictures.reset();
            return false;
        };
        self.pictures
            .frozen(moment(now), crate::time(seconds), frames)
    }

    /// The output has nothing at its position, but maybe from `next` on.
    pub fn starved(&mut self, next: Option<f64>) {
        let next = next.and_then(Time::from_seconds);
        self.handle(Event::Starved { next });
    }

    /// What the application, the screen and the device allow. Zero pixels mean
    /// no limit.
    #[expect(clippy::too_many_arguments, reason = "a page has no other way")]
    pub fn prefer(
        &mut self,
        max_bitrate: Option<f64>,
        language: String,
        description: Option<bool>,
        high_dynamic_range: bool,
        width: u32,
        height: u32,
        overload: u32,
        licences: bool,
        alternatives: bool,
        history: Option<u32>,
        distance: Option<f64>,
    ) {
        self.handle(Event::Prefer(Preferences {
            embedded_fonts: false,
            max_bitrate: max_bitrate.map(|rate| rate as u64),
            language,
            description,
            high_dynamic_range,
            surface: (width > 0 && height > 0).then_some((width, height)),
            overload: (overload > 0).then_some(overload),
            licences,
            alternatives,
            history: History::new(history).unwrap_or_default(),
            distance: distance.and_then(Time::from_seconds),
            // The browser says when its buffers are full.
            memory: None,
        }));
    }

    /// The viewer chose a quality, or leaves it to the engine.
    pub fn select(&mut self, number: u32, quality: Option<u32>) {
        let track = track(number);
        let quality = quality.map(|index| index as usize);
        self.handle(Event::Select { track, quality });
    }

    /// The viewer chose subtitles, or none, and how much later to show them.
    pub fn subtitle(&mut self, index: Option<u32>, delay: f64, second: bool) {
        let track = index.map(|index| index as usize);
        let delay = Time::from_seconds(delay).unwrap_or_default();
        self.handle(if second {
            Event::SecondSubtitle { track, delay }
        } else {
            Event::Subtitle { track, delay }
        });
    }

    /// The time that the host was asked to wait has passed.
    pub fn tick(&mut self) {
        self.handle(Event::Tick);
    }

    /// Something that the engine reads arrived.
    pub fn body(&mut self, id: u32, body: Vec<u8>, address: &str) {
        if let Some(Load::Plain) = self.loads.remove(&id) {
            let id = RequestId::from_host(id);
            let body = &body;
            return self.handle(Event::Body { id, body, address });
        }
        let id = RequestId::from_host(id);
        match smooth::manifest(body) {
            Ok(text) => {
                self.hls |= text.trim_start_matches('\u{feff}').starts_with("#EXTM3U");
                let body = text.as_bytes();
                self.handle(Event::Body { id, body, address });
            }
            // Nothing is wrong with it, so nobody has to ask again.
            Err(smooth::PROTECTED) => {
                let error = Error::Unsupported(Missing::Feature("encrypted Smooth Streaming"));
                self.obey(Command::Fail(error));
            }
            Err(_) => self.handle(Event::Failed {
                id,
                failure: Failure::Damaged,
            }),
        }
    }

    /// The beginning of a progressive segment arrived.
    pub fn started(&mut self, id: u32, bytes: Uint8Array) {
        let Some(Load::Segment {
            track,
            setup: Some(setup),
            ..
        }) = self.loads.get(&id)
        else {
            return;
        };
        let (track, setup) = (*track, *setup);
        if let Some(setup) = self.known(track, setup) {
            self.began(id, setup, &bytes);
        } else {
            let took = None;
            self.early.insert(id, Early { track, bytes, took });
        }
    }

    /// Media arrived, `all` milliseconds after its request and after a `wait` for the
    /// answer. `origin` is where a converted transport stream starts on its own clock.
    pub fn stored(&mut self, id: u32, bytes: Uint8Array, all: f64, wait: f64, origin: Option<f64>) {
        if !self.take(id, bytes, took(all, wait), origin) {
            self.damaged(id);
        }
    }

    /// Something arrived that cannot be what was asked for.
    pub fn damaged(&mut self, id: u32) {
        let id = RequestId::from_host(id);
        let failure = Failure::Damaged;
        self.handle(Event::Failed { id, failure });
    }

    /// Part of some media arrived.
    pub fn progress(&mut self, id: u32, bytes: u32, total: u32, all: f64, wait: f64) {
        self.handle(Event::Progress {
            id: RequestId::from_host(id),
            bytes,
            total: Some(total),
            took: took(all, wait),
        });
    }

    /// A download failed: with an HTTP status, by silence, or on the way. The
    /// server can ask to `wait` for this many seconds.
    pub fn failed(&mut self, id: u32, status: Option<u16>, wait: Option<f64>, silent: bool) {
        let wait = wait.and_then(|wait| Duration::try_from_secs_f64(wait).ok());
        let failure = match (status, wait) {
            (Some(status), Some(wait)) => Failure::Busy { status, wait },
            (Some(status), None) => Failure::Status(status),
            _ if silent => Failure::Timeout,
            _ => Failure::Lost,
        };
        let id = RequestId::from_host(id);
        self.handle(Event::Failed { id, failure });
    }

    /// The application does not allow a download.
    pub fn refused(&mut self, id: u32) {
        let id = RequestId::from_host(id);
        let failure = Failure::Refused;
        self.handle(Event::Failed { id, failure });
    }
}

impl StreamEngine {
    /// Read what arrived. False if it cannot be what was asked for.
    fn take(&mut self, id: u32, bytes: Uint8Array, took: Took, origin: Option<f64>) -> bool {
        match self.loads.remove(&id) {
            Some(Load::Plain) => false,
            Some(Load::Key) => {
                let whole = bytes.length() == 16;
                if whole {
                    self.host.store(id, &bytes);
                    self.arrived(id, &bytes, took, None);
                }
                whole
            }
            Some(Load::Picture { smooth }) => {
                let Some(bytes) = rewritten(smooth, bytes) else {
                    return false;
                };
                self.host.store(id, &bytes);
                self.arrived(id, &bytes, took, None);
                true
            }
            Some(Load::Setup { .. }) if !fragment::is_whole(&bytes) => false,
            Some(Load::Setup { track, mime }) => {
                let mut hidden = Vec::new();
                let bytes = if self.is_doubled(track) {
                    fragment::hide(bytes, &mut hidden)
                } else {
                    bytes
                };
                let named = self.hls || mime.is_empty() || !hidden.is_empty();
                let read = fragment::header(&bytes).ok();
                let (mime, clock) = match read {
                    Some((name, clock)) if named => (name, Some(clock)),
                    Some((_, clock)) => (mime, Some(clock)),
                    None if mime.is_empty() => return false,
                    None => (mime, None),
                };
                let format = Format {
                    mime,
                    clock,
                    hidden,
                };
                self.formats.insert(id, format);
                if track == Track::Video {
                    self.captions.borrow_mut().setup(id, &bytes);
                }
                self.host.store(id, &bytes);
                self.arrived(id, &bytes, took, None);
                // Its first segment may have been faster.
                let early: Vec<_> = self
                    .early
                    .iter()
                    .filter(|(_, early)| early.track == track)
                    .map(|(id, _)| *id)
                    .collect();
                for media in early {
                    match self.early.remove(&media) {
                        Some(Early {
                            bytes,
                            took: Some(took),
                            ..
                        }) => {
                            let bytes = self.hide(id, bytes);
                            self.host.store(media, &bytes);
                            let start = self.start(id, &bytes);
                            if self.hls && start.is_none() {
                                self.damaged(media);
                            } else {
                                self.arrived(media, &bytes, took, start);
                            }
                        }
                        Some(Early { bytes, .. }) => self.began(media, id, &bytes),
                        None => (),
                    }
                }
                true
            }
            Some(Load::Segment {
                track,
                setup,
                smooth,
                given,
            }) => {
                self.early.remove(&id);
                if self.captions.borrow_mut().arrived(id, &bytes) {
                    self.host.captioned();
                }
                let bytes = if smooth.is_none() && !fragment::is_whole(&bytes) {
                    None
                } else {
                    rewritten(smooth, bytes)
                };
                let Some(bytes) = bytes else {
                    return false;
                };
                let setup = setup.map(|setup| self.known(track, setup));
                let mut hidden = Vec::new();
                let bytes = match setup {
                    Some(Some(setup)) => self.hide(setup, bytes),
                    None if self.is_doubled(track) => fragment::hide(bytes, &mut hidden),
                    _ => bytes,
                };
                if !given {
                    self.segments.insert(id, bytes.clone());
                }
                let start = match setup {
                    Some(Some(setup)) => self.start(setup, &bytes),
                    Some(None) => {
                        self.host.store(id, &bytes);
                        let took = Some(took);
                        self.early.insert(id, Early { track, bytes, took });
                        return true;
                    }
                    None => {
                        let Ok((mime, clock)) = fragment::header(&bytes) else {
                            return false;
                        };
                        let start = origin.and_then(Time::from_seconds);
                        let start = start.or_else(|| fragment::origin(clock, &bytes));
                        let format = Format {
                            mime,
                            clock: Some(clock),
                            hidden,
                        };
                        self.formats.insert(id, format);
                        start
                    }
                };
                // Only its time says where a segment of HLS goes.
                if self.hls && start.is_none() {
                    return false;
                }
                self.host.store(id, &bytes);
                self.arrived(id, &bytes, took, start);
                true
            }
            None => true, // It was cancelled on the way here.
        }
    }

    /// The setup of a segment, if it is here. When its first download failed,
    /// another one took its place.
    fn known(&self, track: Track, setup: u32) -> Option<u32> {
        let later = self.setups[number(track) as usize];
        let mut all = std::iter::once(setup).chain(later);
        all.find(|setup| self.formats.contains_key(setup))
    }

    /// Whether what this track loads can have sound that also comes on its own.
    fn is_doubled(&self, track: Track) -> bool {
        track == Track::Video && !self.rates[1].is_empty()
    }

    fn hide(&self, setup: u32, media: Uint8Array) -> Uint8Array {
        match self.formats.get(&setup) {
            Some(format) if !format.hidden.is_empty() => {
                fragment::hide(media, &mut format.hidden.clone())
            }
            _ => media,
        }
    }

    fn start(&self, setup: u32, media: &Uint8Array) -> Option<Time> {
        fragment::origin(self.formats.get(&setup)?.clock?, media)
    }

    fn began(&mut self, id: u32, setup: u32, bytes: &Uint8Array) {
        // What is hidden can be anywhere in it, so the output has to wait for all of it.
        let format = self.formats.get(&setup);
        if format.is_some_and(|format| !format.hidden.is_empty()) {
            return;
        }
        let start = self.start(setup, bytes);
        let id = RequestId::from_host(id);
        self.handle(Event::Started { id, start });
    }

    fn arrived(&mut self, id: u32, bytes: &Uint8Array, took: Took, start: Option<Time>) {
        self.handle(Event::Stored {
            id: RequestId::from_host(id),
            bytes: bytes.length(),
            took,
            start,
        });
    }

    fn handle(&mut self, event: Event<'_>) {
        let now = self.host.now();
        self.engine.handle(event, moment(now));
        while let Some(command) = self.engine.poll() {
            self.obey(command);
        }
        let deadline = self.engine.deadline();
        let wait = deadline.map(|at| (at.as_secs_f64() * 1000.0 - now).max(0.0));
        self.host.wake(wait);
    }

    fn obey(&mut self, command: Command) {
        let host = &self.host;
        match command {
            Command::Fetch {
                id,
                from,
                purpose,
                patience,
                fresh,
            } => {
                let id = id.get();
                if fresh {
                    host.doubt(id);
                }
                if let Some(patience) = patience {
                    host.hurry(id, patience.as_secs_f64() * 1000.0);
                }
                let (first, limit) = match from.range {
                    Some((first, last)) => (Some(first as f64), (last - first + 1) as u32),
                    None => (None, DOWNLOAD_LIMIT as u32),
                };
                let (kind, media) = match purpose {
                    Purpose::Manifest => return host.read(id, "m", &from.path, None, limit),
                    Purpose::Playlist => return host.read(id, "p", &from.path, None, limit),
                    Purpose::Clock { header } => {
                        let kind = if header { "h" } else { "t" };
                        return host.read(id, kind, &from.path, None, limit);
                    }
                    Purpose::Index => {
                        self.loads.insert(id, Load::Plain);
                        return host.read(id, "x", &from.path, first, limit);
                    }
                    Purpose::Steering => {
                        self.loads.insert(id, Load::Plain);
                        return host.read(id, "r", &from.path, None, limit);
                    }
                    Purpose::Text => {
                        self.loads.insert(id, Load::Plain);
                        return host.read(id, "c", &from.path, first, limit);
                    }
                    Purpose::Key => {
                        self.loads.insert(id, Load::Key);
                        ("k", Media::default())
                    }
                    Purpose::Preview => {
                        let smooth = smooth::is_fragment(&from.path).then(|| from.path.clone());
                        self.loads.insert(id, Load::Picture { smooth });
                        if let Some(bytes) = smooth::embedded(&from.path) {
                            let bytes = Uint8Array::from(bytes.as_slice());
                            self.take(id, bytes, Took::default(), None);
                            return;
                        }
                        ("g", Media::default())
                    }
                    Purpose::Setup {
                        track,
                        quality,
                        mime,
                        lock,
                    } => {
                        self.loads.insert(id, Load::Setup { track, mime });
                        self.setups[number(track) as usize] = Some(id);
                        if let Some(bytes) = smooth::embedded(&from.path) {
                            let bytes = Uint8Array::from(bytes.as_slice());
                            self.take(id, bytes, Took::default(), None);
                            return;
                        }
                        self.lock(id, lock);
                        ("i", self.describe(track, quality))
                    }
                    Purpose::Segment {
                        track,
                        quality,
                        setup,
                        length,
                        lock,
                        growing,
                        ..
                    } => {
                        let smooth = smooth::is_fragment(&from.path).then(|| from.path.clone());
                        let media = Media {
                            seconds: length.as_seconds(),
                            // Sound is small, and so it is here at once unless
                            // it is still recording.
                            progressive: (growing || track == Track::Video)
                                && setup.is_some()
                                && lock.is_none()
                                && smooth.is_none(),
                            growing,
                            ..self.describe(track, quality)
                        };
                        let setup = setup.map(RequestId::get);
                        let load = Load::Segment {
                            track,
                            setup,
                            smooth,
                            given: false,
                        };
                        self.loads.insert(id, load);
                        if track == Track::Video {
                            self.captions.borrow_mut().expect(id, quality);
                        }
                        let selected = &mut self.selected[number(track) as usize];
                        if selected.replace(quality) != Some(quality) {
                            host.selected(number(track), quality as u32);
                        }
                        self.lock(id, lock);
                        ("s", media)
                    }
                };
                host.load(id, kind, &from.path, first, limit, media);
            }
            Command::Cancel(id) => {
                let id = id.get();
                self.loads.remove(&id);
                self.formats.remove(&id);
                self.early.remove(&id);
                self.segments.remove(&id);
                self.captions.borrow_mut().forget(id);
                host.cancel(id);
            }
            Command::Inspect(formats) => {
                let answers: Vec<_> = formats.iter().map(|mime| host.supported(mime)).collect();
                self.engine
                    .handle(Event::Inspected(&answers), moment(host.now()));
            }
            Command::Announce { video, audio } => {
                let rates = |all: &[Quality]| all.iter().map(|q| q.bandwidth).collect();
                self.rates = [rates(&video), rates(&audio)];
                self.captions.borrow_mut().announce(&video);
                self.announce(0, &video);
                self.announce(1, &audio);
                let format = |qualities: &[Quality]| Some(qualities.first()?.mime.clone());
                host.outputs(format(&video), format(&audio));
            }
            Command::Subtitles(list) => self.list(&list),
            Command::Cues {
                second,
                from,
                until,
                cues,
            } => {
                let cues = cues.map(CaptionTimeline::from_cues);
                host.cues(second, from.as_seconds(), until.as_seconds(), cues);
            }
            Command::Timeline {
                start,
                end,
                live,
                distance,
            } => {
                let [start, end, distance] = [start, end, distance].map(Time::as_seconds);
                host.timeline(start, end, live, distance);
            }
            Command::Release(until) => host.release(until.as_seconds()),
            Command::Append {
                track,
                setup,
                media,
                recording,
                shift,
                from,
                span,
            } => {
                let (setup, media) = (setup.map(RequestId::get), media.get());
                // A converted transport stream is its own setup.
                let format = self.formats.get(&setup.unwrap_or(media));
                let mime = format.map_or("", |format| format.mime.as_str());
                let bytes = self.segments.remove(&media);
                if let Some(Load::Segment { given, .. }) = self.loads.get_mut(&media) {
                    *given = true;
                }
                let clock = format.and_then(|format| format.clock);
                // The output may have the beginning, because it came in pieces.
                let begins = clock.zip(bytes).filter(|_| from > span.0);
                let skip =
                    begins.and_then(|(clock, bytes)| fragment::offset(clock, &bytes, from - shift));
                let again = from > span.0 && skip.is_none();
                let (track, shift_by) = (number(track), shift.as_seconds());
                host.give(
                    track,
                    mime,
                    setup,
                    media,
                    shift_by,
                    skip.unwrap_or(0),
                    again,
                    span.0.as_seconds(),
                    span.1.as_seconds(),
                );
                self.formats.remove(&media);
                let given = Given {
                    setup,
                    recording,
                    shift,
                    span,
                };
                if self.captions.borrow_mut().give(media, given) {
                    host.captioned();
                }
            }
            Command::Date(zero) => host.date(zero.map(|zero| zero.as_seconds() * 1000.0)),
            Command::Range { start, range } => host.mark(
                start.as_seconds(),
                range.duration.map(Time::as_seconds),
                f64::from(range.number()),
                &range.class,
                &range.attributes,
            ),
            Command::Message(message) => host.announce(message.into()),
            Command::SessionData(all) => {
                for data in &all {
                    let file = data.file.as_ref();
                    host.about(
                        &data.id,
                        &data.language,
                        &data.value,
                        file.map(|file| file.address.as_str()),
                        file.is_some_and(|file| file.raw),
                    );
                }
            }
            Command::Licence(data) => host.licence(&data),
            Command::Preview(picture) => match picture {
                Some(Picture { media, view }) => match view {
                    View::Cell {
                        column,
                        row,
                        columns,
                        rows,
                    } => host.cell(media.get(), column, row, columns, rows),
                    View::Frame { setup, at } => {
                        host.frame(setup.map(RequestId::get), media.get(), at.as_seconds());
                    }
                },
                None => host.blank(),
            },
            Command::Flush { to, keep } => {
                let (from, until) = keep.unzip();
                let seconds = |time: Option<Time>| time.map(Time::as_seconds);
                host.flush(to.as_seconds(), seconds(from), seconds(until));
                if self.captions.borrow_mut().flush() {
                    host.captioned();
                }
            }
            Command::Replace { track, .. } => {
                host.replace(number(track));
                if track == Track::Video && self.captions.borrow_mut().flush() {
                    host.captioned();
                }
            }
            Command::Skip(to) => host.skip(to.as_seconds()),
            Command::End(track) => host.finish(number(track)),
            // A browser stops by itself without media and goes on as soon as it can.
            Command::Run | Command::Hold | Command::Status(_) => {}
            Command::Fail(error) => {
                let (status, wait) = match error {
                    Error::Http(status) => (Some(status), None),
                    Error::Busy { status, wait } => (Some(status), Some(wait.as_secs_f64())),
                    _ => (None, None),
                };
                let refused = matches!(error, Error::Refused);
                host.fail(error.code(), &error.to_string(), status, wait, refused);
            }
        }
    }

    /// Name the subtitles that are new.
    fn list(&mut self, list: &[Subtitle]) {
        self.captions.borrow_mut().list(list);
        for subtitle in list.iter().skip(self.subtitles) {
            self.host.subtitle(
                &subtitle.label,
                &subtitle.language,
                subtitle.codec,
                subtitle.forced,
                subtitle.making.generated,
                subtitle.making.translated,
                subtitle.inside.map(|inside| BroadcastText {
                    captions: Rc::clone(&self.captions),
                    inside,
                }),
            );
        }
        self.subtitles = list.len();
    }

    fn lock(&self, id: u32, lock: Option<Lock>) {
        if let Some(Lock { key, iv }) = lock {
            self.host.lock(id, key.get(), &iv);
        }
    }

    fn describe(&self, track: Track, quality: usize) -> Media {
        let rates = &self.rates[number(track) as usize];
        Media {
            track: number(track),
            bitrate: rates.get(quality).map_or(0.0, |rate| *rate as f64),
            top: rates.iter().max().map_or(0.0, |rate| *rate as f64),
            speed: self.engine.throughput().unwrap_or(0) as f64,
            ..Media::default()
        }
    }

    fn announce(&self, track: u32, qualities: &[Quality]) {
        for (index, quality) in qualities.iter().enumerate() {
            self.host.rendition(
                track,
                index as u32,
                quality.bandwidth as f64,
                &quality.label,
                &quality.language,
                quality.description,
                quality.making.generated,
                quality.making.translated,
                quality.formats.video_range.unwrap_or_default(),
                &quality.formats.base,
                &quality.formats.supplemental,
            );
        }
    }
}

/// Media as an output needs it. None if it cannot be what was asked for.
fn rewritten(smooth: Option<String>, bytes: Uint8Array) -> Option<Uint8Array> {
    let Some(path) = smooth else {
        return Some(bytes);
    };
    let bytes = smooth::fragment(&path, &bytes.to_vec()).ok()?;
    Some(Uint8Array::from(bytes.as_slice()))
}

fn moment(milliseconds: f64) -> Duration {
    Duration::try_from_secs_f64(milliseconds / 1000.0).unwrap_or_default()
}

fn took(all: f64, wait: f64) -> Took {
    Took {
        all: moment(all),
        wait: moment(wait),
    }
}

/// Remaining bytes at which a file range or segment can open its successor.
#[wasm_bindgen]
pub fn request_overlap(bytes: u32, total: u32, all: f64, wait: f64, video: bool) -> u32 {
    let transfer = took(all, wait);
    if video {
        transfer.video_overlap(bytes, total)
    } else {
        transfer.overlap(bytes, total)
    }
}
