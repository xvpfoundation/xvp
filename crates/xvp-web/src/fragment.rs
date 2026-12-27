//! Segments that stay in the memory of the browser. The core decides what they are, and
//! only the few bytes that it asks for are copied. It never sees compressed media.

use js_sys::Uint8Array;
use std::borrow::Cow;
use wasm_bindgen::prelude::*;
use xvp_core::adaptive::cmaf;
use xvp_core::fragment::{self, Bytes, Clock};
use xvp_core::time::Time;
use xvp_core::transmux;

/// One successful conversion in the HLS worker.
#[wasm_bindgen]
pub struct TsFragment(transmux::Fragment);

#[wasm_bindgen]
impl TsFragment {
    /// Share compiled code with a dedicated worker. Each side instantiates
    /// the module with its own memory, imports and allocator.
    pub fn engine() -> js_sys::WebAssembly::Module {
        wasm_bindgen::module().unchecked_into()
    }

    /// Attempt the bounded AVC and AAC path before importing the full codec library,
    /// or `alone` if that will not happen.
    pub fn convert(data: &[u8], alone: bool) -> Option<TsFragment> {
        transmux::transport_stream(data, alone).map(Self)
    }

    /// Presentation time used by the playlist's discontinuity clock.
    #[wasm_bindgen(getter)]
    pub fn origin(&self) -> f64 {
        self.0.origin
    }

    /// Release the entire fragment as the worker transfers its owned bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0.bytes
    }
}

fn word(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}

fn wide(bytes: &[u8]) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(..8)?.try_into().ok()?))
}

/// A segment that is not in the memory of WebAssembly.
struct Outside<'a>(&'a Uint8Array);

impl Bytes for Outside<'_> {
    fn count(&self) -> usize {
        self.0.length() as usize
    }

    fn part(&self, from: usize, count: usize) -> Cow<'_, [u8]> {
        // The browser cuts what lies behind the end.
        let end = from.saturating_add(count);
        let part = self.0.subarray(from as u32, end as u32);
        part.to_vec().into()
    }
}

/// When a segment starts, by its own clock. Its first fragments can lack the track that
/// tells the time.
pub(super) fn origin(clock: Clock, bytes: &Uint8Array) -> Option<Time> {
    let start = clock.start(&Outside(bytes).part(0, Clock::LIST));
    start.or_else(|| clock.start(&bytes.to_vec()))
}

/// Where the piece of a segment that starts at a time begins. None if no piece starts
/// there, or if the segment is not made of pieces.
pub(super) fn offset(clock: Clock, bytes: &Uint8Array, time: Time) -> Option<u32> {
    let offset = clock.offset(&Outside(bytes), time)?;
    offset.try_into().ok()
}

/// Whether this is media, and all of it. A server can answer with a page, or with
/// half of what it was asked for.
pub(super) fn is_whole(bytes: &Uint8Array) -> bool {
    fragment::is_whole(&Outside(bytes))
}

/// Hide the sound inside a film from the browser. A setup tells which tracks that are, and
/// its segments need them.
pub(super) fn hide(bytes: Uint8Array, hidden: &mut Vec<u32>) -> Uint8Array {
    let places = fragment::hide(&Outside(&bytes), hidden);
    if places.is_empty() {
        return bytes;
    }
    // A queue can open the same bytes again.
    let bytes = bytes.slice(0, bytes.length());
    for at in places {
        bytes.subarray(at as u32, at as u32 + 4).copy_from(b"free");
    }
    bytes
}

/// The MIME type and the clock of a setup, or of a segment that brings its own.
pub(super) fn header(bytes: &Uint8Array) -> Result<(String, Clock), &'static str> {
    // Remuxed segments usually keep the entire movie box in the first page.
    let bytes = Outside(bytes);
    fragment::inspect(&bytes.part(0, 4096))
        .or_else(|| {
            if bytes.count() <= 4096 {
                return None;
            }
            fragment::inspect(&bytes.part(0, 256 * 1024))
        })
        .ok_or("Unsupported or incomplete fragmented MP4 header.")
}

/// How large a box at the top level of a segment is. Undefined if it lasts to the
/// end. An error if this cannot be media.
#[wasm_bindgen]
pub fn box_size(header: &[u8], first: bool) -> Result<Option<f64>, JsError> {
    let size = cmaf::size(header, first).map_err(JsError::new)?;
    Ok(size.map(|size| size as f64))
}

/// Boundary checker for a single low-latency DASH segment.
#[wasm_bindgen]
#[derive(Default)]
pub struct CmafChunks(xvp_core::adaptive::cmaf::Chunks);

#[wasm_bindgen]
impl CmafChunks {
    /// Start with no pending metadata.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }
    /// Validate one header before admitting its body to the pending chunk.
    pub fn header(&mut self, data: &[u8]) -> Result<u32, JsError> {
        self.0.header(data).map_err(JsError::new)
    }
    /// True if the current box completes a movie fragment.
    pub fn boundary(&self) -> bool {
        self.0.boundary()
    }
}

/// Only the bounded top-level metadata crosses the JS/WASM boundary.
/// A misplaced header in a video sample cannot become a message.
#[wasm_bindgen]
#[derive(Default)]
pub struct EventTimeline(xvp_core::adaptive::events::Timeline);

#[wasm_bindgen]
impl EventTimeline {
    /// Start a fresh collection for one MediaSource.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stage up to 16 messages from 128 top-level headers in a clear fragment.
    /// Mark invalid zero-timescale version-one boxes as padding before MSE
    /// sees them. WebKit rejects the whole fragment otherwise. Retaining
    /// the size and position preserves all sample data offsets.
    pub fn stage(bytes: &Uint8Array, offset: f64) -> Option<EventTimeline> {
        use xvp_core::adaptive::events::MAX_BODY;
        let mut pos = 0;
        let mut messages = 0;
        let mut staged = Self::default();
        let end = bytes.length();
        let offset = Time::from_seconds(offset)?;
        for _ in 0..128 {
            if end - pos < 8 || messages == 16 {
                break;
            }
            let header = bytes.subarray(pos, pos + 8).to_vec();
            let Some(len) = word(&header) else { break };
            let (size, skip) = match len {
                0 => (end - pos, 8),
                1 if end - pos >= 16 => {
                    let Some(size) = wide(&bytes.subarray(pos + 8, pos + 16).to_vec())
                        .and_then(|n| u32::try_from(n).ok())
                    else {
                        break;
                    };
                    (size, 16)
                }
                n => (n, 8),
            };
            if size < skip || size > end - pos {
                break;
            }
            if &header[4..] == b"emsg" && (size - skip) as usize <= MAX_BODY {
                messages += 1;
                let body = bytes.subarray(pos + skip, pos + size).to_vec();
                if body.starts_with(&[1, 0, 0, 0, 0, 0, 0, 0]) {
                    bytes.subarray(pos + 4, pos + 8).copy_from(b"free");
                } else {
                    staged.0.push(&body, offset);
                }
            }
            pos += size;
        }
        (messages > 0).then_some(staged)
    }

    /// Accept only a successful append that belongs to the current seek.
    pub fn commit(&mut self, staged: &mut EventTimeline) {
        self.0.commit(&mut staged.0)
    }

    /// Record a complete ICY title at the supplied media position.
    pub fn radio(&mut self, start: f64, id: u32, title: String) {
        if let Some(start) = Time::from_seconds(start) {
            self.0.radio(start, id, title);
        }
    }

    /// Record a date range from an HLS playlist with its attribute list.
    pub fn range(
        &mut self,
        start: f64,
        duration: Option<f64>,
        id: u32,
        class: String,
        attributes: String,
    ) {
        let Some(start) = Time::from_seconds(start) else {
            return;
        };
        self.0.range(xvp_core::adaptive::events::Event {
            start,
            duration: duration.and_then(Time::from_seconds),
            id,
            scheme: "EXT-X-DATERANGE".into(),
            value: class,
            data: attributes.into_bytes(),
            title: None,
        })
    }

    /// Record what a manifest announces. The same again takes the place of the first.
    pub fn message(&mut self, message: EventMessage) {
        self.0.message(message.0);
    }

    /// Retire the corresponding interval when removing media from MSE.
    pub fn remove(&mut self, start: f64, end: f64) {
        self.0.remove(limit(start), limit(end))
    }

    /// Independent snapshots ordered by event onset.
    pub fn between(&self, start: f64, end: f64) -> Vec<EventMessage> {
        self.0
            .between(limit(start), limit(end))
            .cloned()
            .map(EventMessage)
            .collect()
    }
}

/// The browser marks an open end with infinity.
fn limit(seconds: f64) -> Time {
    let open = if seconds > 0. { Time::MAX } else { -Time::MAX };
    Time::from_seconds(seconds).unwrap_or(open)
}

/// Host-owned snapshot of one timed event.
#[wasm_bindgen]
pub struct EventMessage(xvp_core::adaptive::events::Event);

impl From<xvp_core::engine::Message> for EventMessage {
    fn from(message: xvp_core::engine::Message) -> Self {
        Self(message)
    }
}

#[wasm_bindgen]
impl EventMessage {
    /// Start time in seconds.
    pub fn start(&self) -> f64 {
        self.0.start.as_seconds()
    }
    /// Duration in seconds if signaled.
    pub fn duration(&self) -> Option<f64> {
        self.0.duration.map(Time::as_seconds)
    }
    /// Event scheme URI.
    pub fn scheme(&self) -> String {
        self.0.scheme.clone()
    }
    /// Scheme-specific stream identifier.
    pub fn value(&self) -> String {
        self.0.value.clone()
    }
    /// Event identifier.
    pub fn id(&self) -> u32 {
        self.0.id
    }
    /// Owned copy of the message payload.
    pub fn data(&self) -> Vec<u8> {
        self.0.data.clone()
    }
    /// Plain UTF-8 title if available.
    pub fn title(&self) -> Option<String> {
        self.0.title.clone()
    }
}
