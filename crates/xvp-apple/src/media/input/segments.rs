//! One decoder consumes one initialization and consecutive fragments. On a
//! representation change, stage the next pair, signal EOF to flush delayed
//! frames, then transfer this reader to a new decoder. Audio stays open.
use super::transfer::{Prefetch, Request};
use super::{Client, INVALID, NETWORK, Result};
use std::{
    cell::{Cell, RefCell},
    io::{Cursor, Read},
    rc::Rc,
};
use url::Url;
use xvp_core::{
    adaptive::{Throughput, dash, events::Timeline},
    time::Time,
};

pub(super) struct Level {
    pub base: Url,
    pub rendition: dash::Rendition,
}

pub(super) struct Video {
    // Audio can extend the DVR range while the video decoder stays open.
    pub window: Rc<Cell<Option<dash::LiveWindow>>>,
    pub throughput: Rc<RefCell<Throughput>>,
    pub languages: Vec<String>,
    pub language: String,
    pub audio_rate: u64,
}

/// Shared only by the two synchronous readers of a single DASH worker.
/// Prefetching, retries and abandoned representations never publish cues.
#[derive(Default)]
pub(super) struct Messages {
    pub timeline: Timeline,
    pub changed: bool,
}

pub(super) struct Segments {
    pub messages: Option<Rc<RefCell<Messages>>>,
    pub client: Client,
    levels: Vec<Level>,
    active: usize,
    index: usize,
    pub start: Time,
    pub audio_end: Option<Time>,
    offset: Time,
    video: Option<Video>,
    first: bool,
    switch: Option<(usize, Time)>,
    init: Cursor<Vec<u8>>,
    media: Cursor<Vec<u8>>,
    stream: Option<super::chunks::Pending>,
    failed: Option<usize>,
    recoveries: usize,
    pub recovered: bool,
    prefetch: Option<Prefetch>,
}

impl Segments {
    pub fn new(client: Client, levels: Vec<Level>, active: usize, video: Option<Video>) -> Self {
        Self {
            client,
            levels,
            messages: None,
            active,
            index: 0,
            start: Time::ZERO,
            audio_end: None,
            offset: Time::ZERO,
            video,
            first: true,
            switch: None,
            init: Cursor::default(),
            media: Cursor::default(),
            stream: None,
            failed: None,
            recoveries: 0,
            recovered: false,
            prefetch: None,
        }
    }

    pub fn position(&mut self, index: usize, first: Time, offset: Time) {
        self.index = index;
        self.start = first + offset;
        self.offset = offset;
    }
    pub fn audio_origin(&self) -> Option<Time> {
        self.video
            .is_none()
            .then(|| self.timeline().offset - self.offset)
    }

    pub fn timeline(&self) -> &dash::Index {
        &self.levels[self.active].rendition.segments
    }
    pub fn info(&self) -> Option<serde_json::Value> {
        let video = self.video.as_ref()?;
        let levels: Vec<_> = self
            .levels
            .iter()
            .map(|l| {
                serde_json::json!({
                    "bitrate":l.rendition.bandwidth,"label":l.rendition.label
                })
            })
            .collect();
        Some(serde_json::json!({
            "levels": levels,
            "videoBitrate": self.levels[self.active].rendition.bandwidth,
            "audioLanguages": video.languages,
            "audioLanguage": video.language,
            "recoveries": self.recoveries,
            "mirroredResources": self.client.mirror.as_ref().map(|m|m.completed()),
            "windowStart": video.window.get().map(|w| w.start.as_seconds()),
            "windowEnd": video.window.get().map(|w| w.end.as_seconds()),
        }))
    }
    pub fn advance(&mut self) -> bool {
        let Some((level, start)) = self.switch.take() else {
            return false;
        };
        self.active = level;
        self.start = start;
        self.prefetch_next();
        true
    }
    fn preferred(&self) -> usize {
        let Some(video) = &self.video else {
            return self.active;
        };
        if self.first || self.client.options.video_bitrate != 0 {
            return self.active;
        }
        let limit = self.failed.unwrap_or(self.levels.len());
        video.throughput.borrow().select(
            self.levels
                .iter()
                .take(limit)
                .map(|l| l.rendition.bandwidth.saturating_add(video.audio_rate)),
        )
    }
    fn candidates(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let preferred = self.preferred();
        (0..=preferred)
            .rev()
            .chain((self.active > preferred).then_some(self.active))
            .filter_map(|level| {
                if level == self.active {
                    return Some((level, self.index));
                }
                self.timeline()
                    .aligned(self.index, &self.levels[level].rendition.segments)
                    .map(|i| (level, i))
            })
    }

    fn request(&self, level: usize, index: usize) -> Result<Request> {
        let candidate = &self.levels[level];
        let fragment = candidate
            .rendition
            .segments
            .get(index)
            .map_err(|_| INVALID)?;
        Ok(Request {
            base: candidate.base.clone(),
            init: if self.first || level != self.active {
                fragment.init.as_deref().cloned()
            } else {
                None
            },
            media: fragment.media,
            chunked: candidate.rendition.chunked,
        })
    }

    fn prefetch_next(&mut self) {
        if self.video.is_none()
            || self.client.options.inspect
            || self.index >= self.timeline().len()
            || self.stream.is_some()
            || self.switch.is_some()
        {
            return;
        }
        let Some((level, index)) = self.candidates().next() else {
            return;
        };
        let Ok(job) = self.request(level, index) else {
            return;
        };
        if self.prefetch.is_none() {
            self.prefetch = Prefetch::start(self.client.clone());
        }
        if let Some(worker) = &mut self.prefetch {
            worker.submit(job);
        }
    }

    fn load(&mut self) -> Result<()> {
        // Only the decoder changes the estimator and selection, so the first
        // candidate is the same request submitted while decoding the last segment.
        let mut prefetched = self.prefetch.as_mut().and_then(Prefetch::take);
        let mut failure = None;
        let mut selected = None;
        for (level, index) in self.candidates() {
            let result = prefetched
                .take()
                .unwrap_or_else(|| self.request(level, index)?.fetch(&self.client));
            match result {
                Ok(bytes) => {
                    selected = Some((level, index, bytes));
                    break;
                }
                Err(code @ (NETWORK | 404 | 408 | 410 | 429 | 500..=599)) => {
                    failure = Some((level, code));
                }
                Err(code) => return Err(code),
            }
        }
        let (level, index, bytes) =
            selected.ok_or_else(|| failure.map_or(INVALID, |(_, code)| code))?;
        if let Some((failed, _)) = failure {
            self.failed = Some(failed);
            self.recoveries += 1;
            self.recovered = true;
        }
        if let Some(video) = &self.video {
            video
                .throughput
                .borrow_mut()
                .observe(bytes.media.len() as u32, bytes.elapsed_ms);
        }
        self.observe_messages(level, &bytes.media);
        self.stream = bytes.stream;
        self.init = Cursor::new(bytes.init);
        self.media = Cursor::new(bytes.media);
        self.index = index + 1;
        if self.first {
            self.active = level;
        } else if level != self.active {
            let start = self.levels[level]
                .rendition
                .segments
                .start(index)
                .ok_or(INVALID)?;
            self.switch = Some((level, self.offset + start));
        }
        self.first = false;
        self.prefetch_next();
        Ok(())
    }
    fn observe_messages(&self, level: usize, media: &[u8]) {
        if let Some(messages) = &self.messages {
            let origin = self.offset - self.levels[level].rendition.segments.offset;
            let mut messages = messages.borrow_mut();
            if messages.timeline.fragment(media, origin) {
                messages.changed = true;
            }
        }
    }
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        loop {
            if self.switch.is_some() {
                return Ok(0);
            }
            for cursor in [&mut self.init, &mut self.media] {
                let n = cursor.read(buf).map_err(|_| NETWORK)?;
                if n > 0 {
                    return Ok(n);
                }
                *cursor = Cursor::default();
            }
            if let Some(stream) = &mut self.stream {
                if let Some(bytes) = stream.next(&self.client)? {
                    self.observe_messages(self.active, &bytes);
                    self.media = Cursor::new(bytes);
                    continue;
                }
                self.stream = None;
            }
            if self.index >= self.timeline().len() {
                return Ok(0);
            }
            self.load()?;
        }
    }
}
