//! One blocking worker per active software source, including both DASH tracks.
//! The only queue across the UI boundary is bounded. Dropping the receiver
//! releases unconsumed frames and wakes a worker blocked on a full queue.
mod codec;
mod compositor;
mod input;
mod pipeline;
mod preparation;
mod renewal;

use codec::Sample;
use input::{Options, Result};
use preparation::Preparation;
use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, c_char, c_void},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
};
use url::Url;
use xvp_native::{Latest, contain};

const EVENT_CAPACITY: usize = 4;
const MAX_WORKERS: usize = 8;
const MAX_CAPTION_BYTES: usize = 2 * 1024 * 1024;

fn json(value: serde_json::Value) -> Result<CString> {
    CString::new(value.to_string()).map_err(|_| -1)
}

enum Event {
    Challenge,
    Metadata(CString),
    SeekableMetadata(CString),
    Caption(CString, bool),
    Screen(f64, CString),
    RadioTitle(f64, CString),
    Timed(CString),
    Frame(Sample, f64, bool),
    Silence(Option<f64>),
    Native(CString),
    // DASH can become static without appending any more samples.
    End(f64),
    Error(i32),
}

/// Where to continue, and the fresh queue that receives the media from there.
struct Seek {
    reverse: bool,
    target: f64,
    output: SyncSender<Event>,
    notice: Option<SeekNotice>,
}

struct SeekNotice {
    generation: u64,
    notify: extern "C" fn(u64),
}

/// Closes the seek mailbox when the worker thread ends, however it ends, so a
/// later seek is refused and the host reopens the source.
struct Closing(Arc<Latest<Seek>>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.close();
    }
}

use crate::broadcast::ReplayWindow;

struct Worker {
    replay: Option<ReplayWindow>,
    renewal: Option<Arc<renewal::Renewal>>,
    delay: Arc<AtomicI64>,
    dry: crate::broadcast::Dry,
    sync: Arc<crate::timing::AudioDelay>,
    bands: Arc<crate::equalizer::Settings>,
    frames: crate::timing::FrameTimes,
    seek: Arc<Latest<Seek>>,
    seekable: bool,
    cancelled: Arc<AtomicBool>,
    events: Receiver<Event>,
    thread: std::thread::Thread,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.seek.close();
        self.thread.unpark();
    }
}

// All decoders for a source share one thread. A custom callback may synchronously poll
// cancellation without keeping a raw worker pointer or taking the registry lock.
thread_local! {
    static READ_CANCELLED: std::cell::OnceCell<Arc<AtomicBool>> = const { std::cell::OnceCell::new() };
}

#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_read_cancelled() -> i32 {
    let cancelled = contain(|| {
        READ_CANCELLED
            .try_with(|slot| slot.get().is_none_or(|flag| flag.load(Ordering::Acquire)))
            .unwrap_or(true)
    });
    i32::from(cancelled.unwrap_or(true))
}

enum Source {
    Url(Url),
    Custom(Custom),
}

#[repr(C)]
pub struct Custom {
    context: *mut c_void,
    length: u64,
    read: extern "C" fn(*mut c_void, u64, *mut u8, i32) -> i32,
    release: extern "C" fn(*mut c_void),
}
// SAFETY: the context is one retained Swift Sendable object. All reads
// are synchronous on the decoder thread, before the final release.
#[allow(unsafe_code)]
unsafe impl Send for Custom {}

impl Drop for Custom {
    fn drop(&mut self) {
        (self.release)(self.context);
    }
}

impl Custom {
    fn read(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let count = buf.len().min(self.length.saturating_sub(offset) as usize);
        let n = (self.read)(self.context, offset, buf.as_mut_ptr(), count as i32);
        if n <= 0 || n as usize > count {
            return Err(-8);
        }
        Ok(n as usize)
    }
}

static WORKERS: Mutex<BTreeMap<u64, Worker>> = Mutex::new(BTreeMap::new());
// A stopped receiver may still have a worker inside a timed socket read.
// Keep its slot until its native resources have actually been destroyed.
static RUNNING: Mutex<std::collections::BTreeSet<u64>> =
    Mutex::new(std::collections::BTreeSet::new());
struct Slot(u64);
impl Drop for Slot {
    fn drop(&mut self) {
        RUNNING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_finished(id: u64) -> i32 {
    let running = contain(|| {
        RUNNING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&id)
    });
    // A worker that cannot be found has nothing left to release.
    i32::from(!running.unwrap_or(false))
}
static NEXT: AtomicU64 = AtomicU64::new(1);

// A successful poll transfers one retained sample or an owned UTF-8 string.
// The host releases strings through xvp_apple_v1_free_link.
#[repr(C)]
#[derive(Default)]
pub struct Output {
    sample: *mut c_void,
    link: *mut c_char,
    length: f64,
    timestamp: f64,
    kind: i32,
    code: i32,
    live: i32,
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_decode(address: *const c_char, target: f64) -> u64 {
    // SAFETY: same borrowed string contract, default configuration.
    unsafe { xvp_apple_v1_start(address, target, std::ptr::null()) }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_start(
    address: *const c_char,
    target: f64,
    config: *const c_char,
) -> u64 {
    // SAFETY: default subtitles add no additional borrowed data.
    unsafe {
        let text = TextSource::default();
        xvp_apple_v1_start_text(address, target, config, text, Preparation::NONE)
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_start_text(
    address: *const c_char,
    target: f64,
    config: *const c_char,
    text: TextSource,
    preparation: Preparation,
) -> u64 {
    // A panic releases the context of the host as it unwinds through `preparation`.
    contain(|| {
        if address.is_null() || !target.is_finite() || !(0.0..=1e10).contains(&target) {
            return 0;
        }
        // SAFETY: Swift withCString supplies a valid string until return. Copy it
        // into an owned URL before scheduling any asynchronous work.
        let Some(url) = unsafe { CStr::from_ptr(address) }
            .to_str()
            .ok()
            .and_then(|s| Url::parse(s).ok())
        else {
            return 0;
        };
        // SAFETY: config is borrowed until this call returns.
        unsafe { start(Source::Url(url), target, config, text, preparation) }
    })
    .unwrap_or(0)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_custom_text(
    source: Custom,
    target: f64,
    config: *const c_char,
    text: TextSource,
) -> u64 {
    // A panic releases the host's reader as it unwinds through `source`.
    contain(|| {
        if source.context.is_null()
            || !(1..=1 << 53).contains(&source.length)
            || !(0.0..=1e10).contains(&target)
        {
            return 0;
        }
        // SAFETY: config is borrowed until this call returns.
        unsafe {
            start(
                Source::Custom(source),
                target,
                config,
                text,
                Preparation::NONE,
            )
        }
    })
    .unwrap_or(0)
}

#[repr(C)]
#[derive(Default)]
pub struct TextSource {
    data: *const u8,
    size: usize,
    delay: f64,
}

fn milliseconds(seconds: f64) -> i64 {
    (seconds * 1000.).round() as i64
}

#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_delay(id: u64, seconds: f64) {
    contain(|| {
        if let Some(w) = WORKERS.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
            w.delay.store(milliseconds(seconds), Ordering::Relaxed);
        }
    });
}

/// The clock of the outputs stands still because they have nothing left, or runs again. A
/// broadcast then collects some more before it goes on.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_ran_dry(id: u64, dry: i32) {
    contain(|| {
        if let Some(w) = WORKERS.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
            let since = (dry != 0).then(std::time::Instant::now);
            *w.dry.lock().unwrap_or_else(|e| e.into_inner()) = since;
        }
    });
}

#[allow(unsafe_code)]
unsafe fn start(
    source: Source,
    target: f64,
    config: *const c_char,
    text: TextSource,
    preparation: Preparation,
) -> u64 {
    let mut options = if config.is_null() {
        Options::default()
    } else {
        // SAFETY: config is borrowed from withCString only during this call.
        let bytes = unsafe { CStr::from_ptr(config) }.to_bytes();
        if bytes.len() > 16384 {
            return 0;
        }
        let Ok(options) = serde_json::from_slice(bytes) else {
            return 0;
        };
        options
    };
    if preparation.exists() {
        options.preparation = Some(Arc::new(preparation));
    }
    if text.size > 0 {
        if text.data.is_null() || text.size > MAX_CAPTION_BYTES {
            return 0;
        }
        // SAFETY: the host lends this contiguous buffer until start returns.
        let bytes = unsafe { std::slice::from_raw_parts(text.data, text.size) };
        let Ok(document) = std::str::from_utf8(bytes) else {
            return 0;
        };
        options.document = Some(Arc::from(document));
    }
    if let Some(picture) = options.picture {
        if !picture.valid() {
            return 0;
        }
        if picture.neutral() {
            options.picture = None;
        }
    }
    if let Some(mix) = &options.audio_mix
        && (options.surround || mix.processor().is_none())
    {
        return 0;
    }
    if options.renew_bearer {
        let Source::Url(url) = &source else { return 0 };
        if !input::supports_renewal(url) {
            return 0;
        }
        options.renewal = Some(Arc::new(renewal::Renewal::default()));
    }
    if options.replay_bytes != 0 {
        let Source::Url(url) = &source else { return 0 };
        use xvp_core::playlist::Protocol;
        if options.mode != input::Mode::Live
            || !input::supports_renewal(url)
            || Protocol::from_path(url.path()) != Protocol::Broadcast
            || options.icy_metadata
            || options.external_audio.is_some()
            || options.silent_lead.is_some()
            || options.playlist_only
            || options.direct_file
        {
            return 0;
        }
        let Some(window) = xvp_core::transmux::replay::Replay::new(options.replay_bytes) else {
            return 0;
        };
        if !options.inspect {
            options.replay = Some(Arc::new(Mutex::new(window)));
        }
    }
    let replay = options.replay.clone();
    let renewal = options.renewal.clone();
    let bands = options.bands.clone();
    if let Some(gains) = options.equalizer
        && !bands.set(gains)
    {
        return 0;
    }
    if options.allows_extended_audio_delay
        && matches!(&source, Source::Url(url) if url.scheme() == "file")
        && matches!(options.mode, input::Mode::Automatic | input::Mode::Finite)
    {
        options.sync = Arc::new(crate::timing::AudioDelay::local());
    }
    let sync = options.sync.clone();
    if !sync.set(options.audio_delay) {
        return 0;
    }
    let dry = options.dry.clone();
    let delay = options.delay.clone();
    delay.store(milliseconds(text.delay), Ordering::Relaxed);
    let Ok(id) = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1)) else {
        return 0;
    };
    let slot = {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if running.len() >= MAX_WORKERS {
            return 0;
        }
        running.insert(id);
        Slot(id)
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let (tx, events) = mpsc::sync_channel(EVENT_CAPACITY);
    let seek = Arc::new(Latest::default());
    let requests = Closing(seek.clone());
    let cancel = cancelled.clone();
    let task = std::thread::Builder::new()
        .name("xvp.decode".into())
        .spawn(move || {
            let _slot = slot;
            let result = pipeline::decode(
                source,
                target,
                cancelled,
                &tx,
                Arc::new(options),
                &requests.0,
            )
            .unwrap_or_else(Event::Error);
            let _ = tx.send(result);
        });
    let Ok(task) = task else { return 0 };
    let worker = Worker {
        replay,
        renewal,
        sync,
        bands,
        frames: Default::default(),
        delay,
        dry,
        seek,
        seekable: false,
        cancelled: cancel,
        events,
        thread: task.thread().clone(),
    };
    WORKERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, worker);
    id
}

#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_stop(id: u64) {
    contain(|| {
        WORKERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    });
}

#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_poll(id: u64) -> Output {
    contain(|| poll(id)).unwrap_or_else(|| Output {
        kind: 5,
        code: -5,
        ..Output::default()
    })
}

fn poll(id: u64) -> Output {
    let event = WORKERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&id)
        .map(|w| {
            if w.renewal.as_ref().is_some_and(|r| r.poll()) {
                return Ok(Event::Challenge);
            }
            let event = w.events.try_recv();
            // The first inventory is sent only once. Replacing the receiver
            // any earlier could discard the track list on a rapid seek.
            if let Ok(Event::SeekableMetadata(_)) = &event {
                w.seekable = true;
            }
            if let Ok(Event::Frame(sample, ..)) = &event
                && sample.video != 0
            {
                w.frames.record(
                    sample.pts,
                    sample.measured_pts != 0,
                    sample.previous_video_pts,
                );
            }
            event
        });
    let mut output = Output::default();
    match event {
        Some(Ok(Event::Frame(sample, length, live))) => {
            output.kind = if sample.video != 0 { 1 } else { 2 };
            output.code = sample.video;
            output.timestamp = sample.timestamp;
            output.sample = sample.take();
            output.length = length;
            output.live = live.into();
        }
        Some(Ok(Event::Metadata(data) | Event::SeekableMetadata(data))) => {
            output.kind = 6;
            output.link = data.into_raw();
        }
        Some(Ok(Event::Timed(data))) => {
            output.kind = 6;
            output.code = 2;
            output.link = data.into_raw();
        }
        Some(Ok(Event::RadioTitle(time, data))) => {
            output.kind = 6;
            output.code = 1;
            output.timestamp = time;
            output.link = data.into_raw();
        }
        Some(Ok(Event::Screen(time, data))) => {
            output.kind = 7;
            output.code = 1;
            output.timestamp = time;
            output.link = data.into_raw();
        }
        Some(Ok(Event::Caption(data, second))) => {
            output.code = if second { 2 } else { 0 };
            output.kind = 7;
            output.link = data.into_raw();
        }
        Some(Ok(Event::Native(link))) => {
            output.kind = 3;
            output.link = link.into_raw();
        }
        Some(Ok(Event::Challenge)) => {
            // A pending poll with this status requests one host response.
            output.code = 401;
        }
        Some(Ok(Event::Silence(target))) => {
            output.kind = 8;
            output.timestamp = target.unwrap_or(-1.);
        }
        Some(Ok(Event::End(length))) => {
            output.kind = 4;
            output.length = length;
        }
        Some(Ok(Event::Error(code))) => {
            output.kind = 5;
            output.code = code;
        }
        Some(Err(TryRecvError::Empty)) => {}
        _ => {
            output.kind = 5;
            output.code = -5;
        }
    }
    output
}

/// Respond only to an outstanding challenge on this exact worker.
/// A missing, malformed or oversized value declines the request.
/// # Safety
/// Non-null data must cover size readable bytes for the duration of this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_renew_bearer(id: u64, data: *const u8, size: usize) -> i32 {
    contain(|| {
        let workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(renewal) = workers.get(&id).and_then(|w| w.renewal.as_ref()) else {
            return 0;
        };
        let token = if data.is_null() || size > 4096 {
            &[]
        } else {
            // SAFETY: Swift lends this contiguous slice through the synchronous call.
            unsafe { std::slice::from_raw_parts(data, size) }
        };
        i32::from(renewal.answer(token))
    })
    .unwrap_or(0)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_free_link(link: *mut c_char) {
    contain(|| {
        if !link.is_null() {
            // SAFETY: the caller returns a CString from poll or captions exactly once.
            drop(unsafe { CString::from_raw(link) })
        }
    });
}

/// Use Apple decoding first for its common containers. A missing decoder can
/// still trigger a software retry after the native track inventory is known.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_prefers_software(address: *const c_char) -> i32 {
    contain(|| {
        if address.is_null() {
            return 0;
        }
        // SAFETY: Swift lends a NUL-terminated UTF-8 URL for this call.
        let Some(url) = unsafe { CStr::from_ptr(address) }
            .to_str()
            .ok()
            .and_then(|s| Url::parse(s).ok())
        else {
            return 0;
        };
        let ext = url
            .path()
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        i32::from(!matches!(
            ext.as_str(),
            "" | "mp4" | "m4a" | "m4v" | "mov" | "mp3" | "aac" | "wav" | "m3u8" | "aiff" | "flac"
        ))
    })
    .unwrap_or(0)
}

/// Whether this address is a broadcast by its name, which only the reader can play.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_is_broadcast(address: *const c_char) -> i32 {
    use xvp_core::playlist::Protocol;
    contain(|| {
        if address.is_null() {
            return 0;
        }
        // SAFETY: Swift lends a NUL-terminated UTF-8 URL for this call.
        let url = unsafe { CStr::from_ptr(address) }.to_str().ok();
        let url = url.and_then(|address| Url::parse(address).ok());
        i32::from(url.is_some_and(|url| Protocol::from_path(url.path()) == Protocol::Broadcast))
    })
    .unwrap_or(0)
}

/// What to call something at a path without `%` codes until it says so itself. Null if the
/// name of its server is better. The caller owns the string.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_title(path: *const c_char, is_local: i32) -> *mut c_char {
    contain(|| {
        if path.is_null() {
            return None;
        }
        // SAFETY: Swift lends a NUL-terminated UTF-8 path for this call.
        let path = unsafe { CStr::from_ptr(path) }.to_str().ok()?;
        let title = xvp_core::address::title(path, is_local != 0)?;
        CString::new(title).ok().map(CString::into_raw)
    })
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// Parse bounded external captions. The caller owns the returned JSON string.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_captions(data: *const u8, size: usize) -> *mut c_char {
    // SAFETY: Both entry points borrow the same bytes for this call.
    unsafe { xvp_apple_v1_captions_for_media(data, size, 0.) }
}

/// The presentation end in seconds, or zero when unknown.
/// # Safety
/// The caller lends size bytes for this call and owns the returned JSON string.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_captions_for_media(
    data: *const u8,
    size: usize,
    end: f64,
) -> *mut c_char {
    if data.is_null() || size > MAX_CAPTION_BYTES {
        return std::ptr::null_mut();
    }
    // SAFETY: Swift lends a contiguous byte buffer for this synchronous call.
    let bytes = unsafe { std::slice::from_raw_parts(data, size) };
    contain(|| captions(bytes, end)).unwrap_or(std::ptr::null_mut())
}

fn captions(bytes: &[u8], end: f64) -> *mut c_char {
    let Some(cues) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| xvp_core::captions::parse_for_media(text, None, end))
    else {
        return std::ptr::null_mut();
    };
    let items: Vec<_> = cues.iter().map(crate::player::cue).collect();
    serde_json::to_vec(&items)
        .ok()
        .and_then(|bytes| CString::new(bytes).ok())
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Immutable source cues for sampling a sidecar at playback time.
pub struct Events(Vec<xvp_core::captions::Cue>);

/// # Safety
/// The caller lends size bytes for this call and owns the returned events.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_events_open(data: *const u8, size: usize) -> *mut Events {
    if data.is_null() || size > MAX_CAPTION_BYTES {
        return std::ptr::null_mut();
    }
    // SAFETY: Swift lends this contiguous buffer during parsing.
    let bytes = unsafe { std::slice::from_raw_parts(data, size) };
    contain(|| {
        let cues = xvp_core::captions::parse(std::str::from_utf8(bytes).ok()?)?;
        Some(Box::into_raw(Box::new(Events(cues))))
    })
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// The events live for the duration of this call. Free the result like a caption list.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_events_sample(
    events: *const Events,
    index: usize,
    seconds: f64,
) -> *mut c_char {
    // SAFETY: The caller owns these immutable events while sampling.
    let Some(events) = (unsafe { events.as_ref() }) else {
        return std::ptr::null_mut();
    };
    contain(|| {
        let cue = events.0.get(index)?;
        let frame = crate::player::cue(&cue.sample(seconds));
        json(frame).ok().map(CString::into_raw)
    })
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// A single matching open gave the caller this pointer, now no longer in use.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_events_close(events: *mut Events) {
    if !events.is_null() {
        // SAFETY: Release the caller's sole ownership.
        drop(unsafe { Box::from_raw(events) });
    }
}

/// Replace the bounded queue before resuming the decoder. A worker that is
/// still serving an earlier seek moves on to this one, so the newest position
/// wins. An unseekable or finished worker returns zero so the host can use its
/// normal reopen path.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_seek(id: u64, target: f64) -> i32 {
    contain(|| seek(id, target, false, None)).unwrap_or(0)
}

/// One hint per successful seek, after the first queued sample. A hint
/// carries no ownership. The receiver still checks its current generation.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_seek_notifying(
    id: u64,
    target: f64,
    generation: u64,
    notify: Option<extern "C" fn(u64)>,
) -> i32 {
    let notice = notify.map(|notify| SeekNotice { generation, notify });
    contain(|| seek(id, target, false, notice)).unwrap_or(0)
}

/// Request a paused local picture. A regular seek must precede resuming.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_reverse_picture(id: u64, target: f64) -> i32 {
    contain(|| seek(id, target, true, None)).unwrap_or(0)
}

fn seek(id: u64, target: f64, reverse: bool, notice: Option<SeekNotice>) -> i32 {
    let mut workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(worker) = workers.get_mut(&id) else {
        return 0;
    };
    if !(0.0..=1e10).contains(&target) || !worker.seekable {
        return 0;
    }
    let (output, events) = mpsc::sync_channel(EVENT_CAPACITY);
    if !worker.seek.put(Seek {
        target,
        output,
        reverse,
        notice,
    }) {
        return 0;
    }
    worker.frames = Default::default();
    worker.events = events;
    1
}

/// Apply a bounded correction to future PCM without reconnecting a live stream.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_audio_delay(id: u64, seconds: f64) -> i32 {
    contain(|| {
        let workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        i32::from(
            workers
                .get(&id)
                .is_some_and(|worker| worker.sync.set(seconds)),
        )
    })
    .unwrap_or(0)
}

/// Next enqueued video time in microseconds on the sample renderer clock.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_next_frame(id: u64, position: f64, submitted: u64) -> i64 {
    contain(|| {
        let workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        workers
            .get(&id)
            .and_then(|w| w.frames.after(position, submitted))
    })
    .flatten()
    .unwrap_or(-1)
}

/// A pending picture cannot establish which frame is currently on screen.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_previous_frame(id: u64, position: f64, submitted: u64) -> i64 {
    contain(|| {
        let workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        workers.get(&id)?.frames.before(position, submitted)
    })
    .flatten()
    .unwrap_or(-2)
}

/// Display matching is optional. A busy registry can wait until the next poll.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_display_rate(worker: u64, submitted: u64) -> f32 {
    contain(|| {
        let mut history = [0; crate::timing::FRAME_HISTORY];
        let times = {
            let workers = WORKERS.try_lock().ok()?;
            workers
                .get(&worker)?
                .frames
                .measured(submitted, &mut history)?
        };
        #[cfg(not(any(target_os = "macos", target_os = "tvos")))]
        use xvp_core::pacing::content_rate;
        #[cfg(any(target_os = "macos", target_os = "tvos"))]
        use xvp_core::pacing::high_refresh_content_rate as content_rate;
        content_rate(times)
    })
    .flatten()
    .unwrap_or(0.)
}

/// Copy only complete, validated groups. No network or decoding here.
/// # Safety
/// Caller must lend a disjoint writable allocation of at least capacity
/// bytes for this call. No pointer is retained.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_replay(id: u64, out: *mut u8, capacity: usize) -> usize {
    if out.is_null() || capacity == 0 {
        return 0;
    }
    contain(|| {
        // Release the global registry first. Never hold either lock during
        // validation, allocation of the result, or the host copy.
        let window = WORKERS.lock().ok()?.get(&id)?.replay.clone()?;
        let snapshot = window.lock().ok()?.snapshot()?;
        let bytes = snapshot.validated()?;
        if bytes.len() > capacity {
            return None;
        }
        // SAFETY: the host's capacity was checked and bytes is private.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
        Some(bytes.len())
    })
    .flatten()
    .unwrap_or(0)
}

/// Change the next decoder blocks without re-opening the source.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_equalizer(id: u64, gains: *const i8, size: usize) -> i32 {
    if gains.is_null() || size != 10 {
        return 0;
    }
    // SAFETY: Swift borrows exactly ten contiguous signed bytes for this call.
    let values = unsafe { gains.cast::<crate::equalizer::Gains>().read() };
    contain(|| {
        let workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        i32::from(
            workers
                .get(&id)
                .is_some_and(|worker| worker.bands.set(values)),
        )
    })
    .unwrap_or(0)
}

#[test]
fn display_hint_skips_a_busy_registry_and_resets_on_seek() {
    let id = u64::MAX;
    let (tx, events) = mpsc::channel();
    assert!(tx.send(Event::SeekableMetadata(CString::default())).is_ok());
    let mut frames = crate::timing::FrameTimes::default();
    for i in 0..24 {
        frames.record(f64::from(i) / 30., true, f64::NAN);
    }
    let worker = Worker {
        replay: None,
        renewal: None,
        frames,
        delay: Default::default(),
        dry: Default::default(),
        sync: Default::default(),
        bands: Default::default(),
        seek: Default::default(),
        seekable: false,
        cancelled: Default::default(),
        events,
        thread: std::thread::current(),
    };
    {
        let mut workers = WORKERS.lock().unwrap();
        workers.insert(id, worker);
        assert_eq!(xvp_apple_v1_display_rate(id, 24), 0.);
    }
    assert_eq!(xvp_apple_v1_seek(id, 1.), 0);
    let initial = xvp_apple_v1_poll(id);
    assert_eq!(initial.kind, 6);
    // SAFETY: Poll transfers ownership of this one metadata string to us.
    #[allow(unsafe_code)]
    unsafe {
        xvp_apple_v1_free_link(initial.link)
    };
    assert_eq!(xvp_apple_v1_display_rate(id, 23), 0.);
    assert_eq!(xvp_apple_v1_display_rate(id, 24), 30.);
    assert_eq!(xvp_apple_v1_display_rate(id, 25), 0.);
    assert_eq!(xvp_apple_v1_seek(id, 1.), 1);
    assert_eq!(xvp_apple_v1_display_rate(id, 24), 0.);
    xvp_apple_v1_stop(id);
    assert_eq!(xvp_apple_v1_display_rate(id, 24), 0.);
}

/// # Safety
/// Caller lends size readable bytes for the duration of this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_valid_mix(data: *const u8, size: usize) -> i32 {
    if data.is_null() || size > 2048 {
        return 0;
    }
    // SAFETY: Swift lends a contiguous Data buffer for this synchronous call.
    let bytes = unsafe { std::slice::from_raw_parts(data, size) };
    contain(|| {
        i32::from(
            serde_json::from_slice::<input::AudioMix>(bytes)
                .ok()
                .and_then(|mix| mix.processor())
                .is_some(),
        )
    })
    .unwrap_or(0)
}
