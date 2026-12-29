//! Subtitles that come in files of their own.
//!
//! They follow the picture and never hold it up. What cannot be loaded or read
//! is left out, and the application hears about it.

use super::{
    Attempt, Command, Failure, Outbox, Purpose, RequestId, STRETCHES, Subtitle,
    clock::Clock,
    list::{APART, Item, Place, ROUNDING, Rendition},
    routes::Routes,
};
use crate::{
    adaptive::{Resource, smooth},
    captions::{
        Cue,
        segment::{Format, Piece},
    },
    time::Time,
};
use std::time::Duration;

/// Load the next stretch when less than this is here.
const AHEAD: Time = Time::from_millis(4_000);
/// The largest file.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_TRACKS: usize = 256;
/// Wait this long before asking again for a playlist that a server refused.
const PAUSE: Duration = Duration::from_secs(30);

type Span = (Time, Time);

/// One subtitle track. Captions inside the picture have no source.
pub(super) struct Track {
    pub info: Subtitle,
    pub source: Option<Source>,
}

pub(super) struct Source {
    pub format: Format,
    pub media: Rendition,
    /// Where each part of it ends. A period can leave a language out.
    pub ends: Vec<Time>,
}

/// The stretch that is on its way.
struct Work {
    span: Span,
    item: Item,
    shift: Time,
    attempt: Attempt,
}

/// The playback around the subtitles.
pub(super) struct Scene<'a> {
    pub position: Time,
    pub length: Option<Time>,
    pub clock: &'a Clock,
    pub picture: &'a Rendition,
}

/// Both readers follow the same manifest and presentation clock.
pub(super) struct Subtitles {
    tracks: Vec<Track>,
    readers: [Reader; 2],
}

impl Default for Subtitles {
    fn default() -> Self {
        Self {
            tracks: Vec::new(),
            readers: [
                Reader::default(),
                Reader {
                    second: true,
                    ..Reader::default()
                },
            ],
        }
    }
}

#[derive(Default)]
struct Reader {
    second: bool,
    chosen: Option<usize>,
    delay: Time,
    /// What the host has, the newest last.
    given: Vec<Span>,
    reading: Option<Attempt>,
    work: Option<Work>,
    /// The setup that was last used.
    setup: Option<(Resource, Vec<u8>)>,
}

impl Track {
    fn is_twin(&self, other: &Self) -> bool {
        let (a, b) = (&self.info, &other.info);
        (a.codec, &a.label, a.forced) == (b.codec, &b.label, b.forced)
            && a.language.eq_ignore_ascii_case(&b.language)
    }
}

impl Source {
    /// The first stretch that is not over at a time.
    pub fn stretch(&self, at: Time, length: Option<Time>) -> Option<(Place, Span)> {
        if self.media.parts.is_empty() {
            return None;
        }
        let mut place = self.media.locate(at);
        loop {
            let part = self.media.parts.get(place.part)?;
            // A document can hold what comes before or after its period.
            let least = part.start;
            let most = self.ends[place.part].min(length.unwrap_or(Time::MAX));
            let next = Place {
                segment: place.segment + 1,
                ..place
            };
            let start = self.media.start_of(place).filter(|start| *start < most);
            let Some(start) = start else {
                place = Place {
                    part: place.part + 1,
                    segment: 0,
                };
                continue;
            };
            let end = self.media.end_of(place)?.min(most);
            let end = self.media.start_of(next).map_or(end, |next| next.min(end));
            let start = start.max(least);
            if end > at + APART && end > start {
                return Some((place, (start, end)));
            }
            place = next;
        }
    }

    /// Bring a live playlist to where the picture has the same segments. At first
    /// that is only an estimate, and the media corrects it.
    fn follow(&mut self, picture: &Rendition, joins: bool) {
        if !self.media.is_live() {
            return;
        }
        let twin = picture.twin_of(&self.media);
        let near = || picture.neighbour_of(&self.media).filter(|_| !joins);
        match twin.or_else(near) {
            Some((place, start)) => {
                let now = self.media.start_of(place);
                if now.is_some_and(|now| !now.is_near(start, ROUNDING)) {
                    self.media.align(place, start);
                }
            }
            // Numbers can differ, but both lists end at the same time.
            None if joins => self.media.correct(picture.end() - self.media.end()),
            None => (),
        }
    }
}

/// The source of the chosen track.
fn chosen(tracks: &mut [Track], at: Option<usize>) -> Option<&mut Source> {
    tracks.get_mut(at?)?.source.as_mut()
}

type Wanted = (Option<(Item, Time)>, Span);

/// The next stretch to load, with its media and the shift of its clock if it can
/// be read.
fn wanted(source: &Source, given: &[Span], scene: &Scene<'_>, delay: Time) -> Option<Wanted> {
    let at = (scene.position - delay).max(Time::ZERO);
    let (mut from, mut here) = (at, 0);
    // One more would push out what is on the screen if all of them are ahead.
    while here < STRETCHES {
        if let Some(span) = given.iter().find(|s| s.0 <= from && from < s.1) {
            from = span.1;
            here += 1;
            continue;
        }
        let (place, span) = source.stretch(from, scene.length)?;
        from = span.0;
        if from - at >= AHEAD {
            return None;
        }
        if given.contains(&span) {
            continue;
        }
        let item = source.media.get(place).ok();
        let clear = |item: &Item| item.media_lock.is_none() && item.setup_lock.is_none();
        let Some(item) = item.filter(clear) else {
            return Some((None, span));
        };
        // The picture places a recording. This one can still come, or it was over
        // before the viewer joined.
        let shift = item.shift;
        if let Some(shift) = shift.or_else(|| scene.clock.known(item.segment.epoch)) {
            return Some((Some((item, shift)), span));
        }
        from = span.1;
    }
    None
}

impl Subtitles {
    /// Take in the tracks of a manifest. A newer one can continue the ones before
    /// and add others. True if there are more to choose from.
    pub fn adopt(&mut self, tracks: Vec<Track>) -> bool {
        let before = self.tracks.len();
        let mut used = vec![false; before];
        for source in self.tracks.iter_mut().filter_map(|t| t.source.as_mut()) {
            source.media.parts.clear();
        }
        for track in tracks {
            let mut old = self.tracks[..before].iter().zip(&used);
            match old.position(|(old, used)| !used && old.is_twin(&track)) {
                Some(at) => {
                    used[at] = true;
                    self.tracks[at].source = track.source;
                }
                None if self.tracks.len() < MAX_TRACKS => self.tracks.push(track),
                None => (),
            }
        }
        self.tracks.len() > before
    }

    pub fn list(&self) -> Vec<Subtitle> {
        self.tracks.iter().map(|track| track.info.clone()).collect()
    }

    /// Follow the choice of the viewer.
    pub fn choose(&mut self, slot: usize, track: Option<usize>, delay: Time, out: &mut Outbox) {
        let reader = &mut self.readers[slot];
        reader.delay = delay;
        if reader.chosen == track {
            return;
        }
        let old = reader.chosen;
        reader.reset(track, out);
        if !self.readers.iter().any(|r| r.chosen == old)
            && let Some(source) = chosen(&mut self.tracks, old)
            && let Some(playlist) = source.media.playlist_mut()
        {
            playlist.forget();
        }
    }

    /// Load from the same servers as the picture. Trouble with subtitles is no
    /// reason to leave one.
    pub fn guide(&mut self, routes: &Routes, out: &mut Outbox) {
        for (at, track) in self.tracks.iter_mut().enumerate() {
            let source = track.source.as_mut();
            let moved = source.is_some_and(|source| routes.guide(&mut source.media));
            if moved {
                for reader in &mut self.readers {
                    if reader.chosen == Some(at) {
                        reader.cancel(out);
                    }
                }
            }
        }
    }

    pub fn due(&self) -> Option<Duration> {
        self.readers
            .iter()
            .filter_map(|reader| {
                let source = self.tracks.get(reader.chosen?)?.source.as_ref()?;
                reader.due(source)
            })
            .min()
    }

    pub fn request(&mut self, scene: &Scene<'_>, out: &mut Outbox, now: Duration) {
        for reader in &mut self.readers {
            if let Some(source) = chosen(&mut self.tracks, reader.chosen) {
                reader.request(source, scene, out, now);
            }
        }
    }

    /// Take in what arrived. False if this did not ask for it.
    pub fn received(
        &mut self,
        id: RequestId,
        body: &[u8],
        address: &str,
        picture: Option<&Rendition>,
        out: &mut Outbox,
        now: Duration,
    ) -> bool {
        let mine = |attempt: &Attempt| attempt.flight == Some(id);
        for reader in &mut self.readers {
            let Some(source) = chosen(&mut self.tracks, reader.chosen) else {
                continue;
            };
            if let Some(mut reading) = reader.reading.take_if(|reading| mine(reading)) {
                let joins = !source.media.is_read();
                let text = String::from_utf8_lossy(body);
                let playlist = source.media.playlist_mut();
                let read = playlist.map(|list| list.accept(&text, address, now));
                if let Some(Ok(true)) = read {
                    if let Some(picture) = picture.filter(|_| joins) {
                        source.follow(picture, true);
                    }
                } else if reading.failed(Failure::Damaged, Time::ZERO, now).is_ok() {
                    reader.reading = Some(reading);
                } else {
                    reader.refuse(source, out, now);
                }
                return true;
            }
            if reader.segment(id, body, source.format, out, now) {
                return true;
            }
        }
        false
    }

    /// Try again, or do without. False if this did not ask for it.
    pub fn failed(
        &mut self,
        id: RequestId,
        failure: Failure,
        out: &mut Outbox,
        now: Duration,
    ) -> bool {
        let mine = |attempt: &Attempt| attempt.flight == Some(id);
        for reader in &mut self.readers {
            let Some(source) = chosen(&mut self.tracks, reader.chosen) else {
                continue;
            };
            if let Some(reading) = reader.reading.as_mut().filter(|reading| mine(reading)) {
                if reading.failed(failure, Time::ZERO, now).is_err() {
                    reader.refuse(source, out, now);
                }
                return true;
            }
            let Some(work) = reader.work.as_mut().filter(|work| mine(&work.attempt)) else {
                continue;
            };
            if work.attempt.failed(failure, Time::ZERO, now).is_err() {
                let span = work.span;
                reader.hand(span, None, out);
            }
            return true;
        }
        false
    }
}

impl Reader {
    fn reset(&mut self, track: Option<usize>, out: &mut Outbox) {
        self.cancel(out);
        self.given.clear();
        self.setup = None;
        self.chosen = track;
    }

    fn segment(
        &mut self,
        id: RequestId,
        body: &[u8],
        format: Format,
        out: &mut Outbox,
        now: Duration,
    ) -> bool {
        let mine = |attempt: &Attempt| attempt.flight == Some(id);
        let Some(work) = self.work.as_mut().filter(|work| mine(&work.attempt)) else {
            return false;
        };
        let (span, shift, item) = (work.span, work.shift, &work.item);
        if body.len() > MAX_BYTES {
            self.hand(span, None, out);
            return true;
        }
        let (path, has_setup) = (item.media.path.clone(), item.setup.is_some());
        if let Some(setup) = self.missing_setup().cloned() {
            self.setup = Some((setup, body.to_vec()));
            if let Some(work) = &mut self.work {
                work.attempt = work.attempt.onward(now);
            }
            return true;
        }
        let piece = Piece {
            format,
            start: span.0,
            end: span.1,
            shift,
        };
        let setup = self.setup.as_ref().filter(|_| has_setup);
        let setup = setup.map_or(&[][..], |(_, bytes)| bytes);
        let read = piece.read(&path, setup, body);
        if read.is_err()
            && let Some(work) = &mut self.work
            && work
                .attempt
                .failed(Failure::Damaged, Time::ZERO, now)
                .is_ok()
        {
            self.setup = None;
            return true;
        }
        self.hand(span, read.ok(), out);
        true
    }

    fn cancel(&mut self, out: &mut Outbox) {
        let reading = self.reading.take().and_then(|reading| reading.flight);
        out.extend(reading.map(Command::Cancel));
        self.drop_work(out);
    }

    fn drop_work(&mut self, out: &mut Outbox) {
        let flight = self.work.take().and_then(|work| work.attempt.flight);
        out.extend(flight.map(Command::Cancel));
    }

    /// When this wants to do something.
    fn due(&self, source: &Source) -> Option<Duration> {
        let reading = match &self.reading {
            Some(reading) => reading.due(),
            None => source.media.due(),
        };
        let work = self.work.as_ref().and_then(|work| work.attempt.due());
        reading.into_iter().chain(work).min()
    }

    /// Ask for what is missing.
    fn request(&mut self, source: &mut Source, scene: &Scene<'_>, out: &mut Outbox, now: Duration) {
        source.follow(scene.picture, false);
        if let Some(playlist) = source.media.playlist() {
            let (path, _) = playlist.request(true, now);
            let due = source.media.due().is_some_and(|at| at <= now);
            if due || !source.media.is_read() {
                let reading = self.reading.get_or_insert_with(|| Attempt::new(now));
                if reading.due().is_some_and(|at| at <= now) {
                    let from = Resource { path, range: None };
                    out.fetch(reading, from, Purpose::Playlist, None);
                }
            }
            // A move keeps the old list for alignment. Its URLs still lead to the old server.
            if !source.media.is_read() {
                return;
            }
        }
        while self.proceed(source, scene, out, now) {}
    }

    /// Ask for the next stretch. True if there is nothing to ask for, because this
    /// one has to stay empty.
    fn proceed(
        &mut self,
        source: &Source,
        scene: &Scene<'_>,
        out: &mut Outbox,
        now: Duration,
    ) -> bool {
        let wanted = wanted(source, &self.given, scene, self.delay);
        // Someone who jumps away does not wait for what was here.
        let useful = |work: &Work| {
            let meets = |span: &Span| work.span.0 < span.1 && span.0 < work.span.1;
            wanted.as_ref().is_some_and(|(_, span)| meets(span))
        };
        if !self.work.as_ref().is_some_and(useful) {
            self.drop_work(out);
        }
        if let Some((item, span)) = wanted.filter(|_| self.work.is_none()) {
            let Some((item, shift)) = item else {
                self.hand(span, None, out);
                return true;
            };
            let attempt = Attempt::new(now);
            self.work = Some(Work {
                span,
                item,
                shift,
                attempt,
            });
        }
        let mut setup = self.missing_setup().cloned();
        if let Some(bytes) = setup.as_ref().and_then(|s| smooth::embedded(&s.path)) {
            self.setup = setup.take().map(|setup| (setup, bytes));
        }
        let Some(work) = &mut self.work else {
            return false;
        };
        if work.attempt.due().is_none_or(|at| at > now) {
            return false;
        }
        let from = setup.unwrap_or_else(|| work.item.media.clone());
        let size = from.range.map(|(first, last)| last.saturating_sub(first));
        if size.is_some_and(|size| size >= MAX_BYTES as u64) {
            let span = work.span;
            self.hand(span, None, out);
            return true;
        }
        out.fetch(&mut work.attempt, from, Purpose::Text, None);
        false
    }

    /// The setup that the stretch on its way needs, unless it is here.
    fn missing_setup(&self) -> Option<&Resource> {
        let wanted = self.work.as_ref()?.item.setup.as_ref()?;
        let known = self.setup.as_ref().map(|(resource, _)| resource);
        (known != Some(wanted)).then_some(wanted)
    }

    /// Give a stretch to the host.
    fn hand(&mut self, span: Span, cues: Option<Vec<Cue>>, out: &mut Outbox) {
        let (from, until) = span;
        self.work = None;
        self.given.retain(|s| s.1 <= from || until <= s.0);
        self.given.push(span);
        if self.given.len() > STRETCHES {
            self.given.remove(0);
        }
        out.push(Command::Cues {
            second: self.second,
            from,
            until,
            cues,
        });
    }

    /// The playlist cannot be read. Without a first one there is nothing to show.
    fn refuse(&mut self, source: &Source, out: &mut Outbox, now: Duration) {
        self.reading = Some(Attempt::new(now + PAUSE));
        if !source.media.is_read() {
            let (from, until) = (Time::ZERO, Time::MAX);
            let cues = None;
            out.push(Command::Cues {
                second: self.second,
                from,
                until,
                cues,
            });
        }
    }
}
