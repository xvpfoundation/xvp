//! What belongs to a download, in WebAssembly.
//!
//! It has a module of its own, which the worker for downloads loads. A page that only
//! plays does not pay for it.

use std::time::Duration;
use wasm_bindgen::prelude::*;
use xvp_core::{
    download::{self, Error, Fetch, MAX_READ, Task, Wishes},
    engine::{self, Failure},
    playlist::Protocol,
};

#[wasm_bindgen]
extern "C" {
    /// Carries out what a download needs. No method may call the download back before it
    /// returns.
    #[wasm_bindgen(typescript_type = "object")]
    pub type Host;
    /// Load at most `limit` bytes into memory. Without `first`, there is no range.
    #[wasm_bindgen(method)]
    fn read(this: &Host, name: &str, url: &str, first: Option<f64>, limit: f64);
    /// Load exactly `length` bytes into a file, or all there is.
    #[wasm_bindgen(method)]
    fn store(this: &Host, name: &str, url: &str, first: Option<f64>, length: Option<f64>);
    /// Write a small file before the next call of `next`.
    #[wasm_bindgen(method)]
    fn write(this: &Host, name: &str, body: Vec<u8>);
    /// Delete a file before the next call of `next`.
    #[wasm_bindgen(method)]
    fn remove(this: &Host, name: &str);
    /// Find out which of these MIME types the browser plays.
    #[wasm_bindgen(method)]
    fn inspect(this: &Host, formats: Vec<String>);
    /// The download has ended. Stop what is on its way.
    #[wasm_bindgen(method)]
    fn fail(this: &Host, code: &str, message: &str, status: Option<u16>, wait: Option<f64>);
}

/// The name of the file that holds the state of a download.
#[wasm_bindgen]
pub fn state_name() -> String {
    download::STATE.to_owned()
}

/// A film or a stream on its way to the disk. All times are milliseconds on one clock that
/// never goes backwards.
#[wasm_bindgen]
pub struct Download(download::Download);

/// How far a download is.
#[wasm_bindgen]
pub struct Progress {
    /// How many bytes are here.
    pub bytes: f64,
    /// How many there will be, if that can be told.
    pub total: Option<f64>,
    /// Whether the total is no guess.
    pub exact: bool,
    /// The part that is here, from 0 to 1.
    pub fraction: f64,
}

#[wasm_bindgen]
impl Download {
    /// Begin with an address. The other values choose what to take of a stream.
    #[wasm_bindgen(constructor)]
    pub fn new(
        url: &str,
        max_height: Option<u32>,
        audio: Vec<String>,
        subtitles: Vec<String>,
        high_dynamic_range: bool,
    ) -> Self {
        let wishes = Wishes {
            max_height,
            audio,
            subtitles,
            high_dynamic_range,
        };
        Self(download::Download::new(url, wishes))
    }

    /// Go on from a written state. Undefined if that is damaged.
    pub fn read(state: &[u8]) -> Option<Self> {
        download::Download::read(state).ok().map(Self)
    }

    /// The folder has this file. Tell about all of them before the first `next`.
    pub fn found(&mut self, name: &str, bytes: f64) {
        self.0.found(name, bytes as u64);
    }

    /// Go on with another address for the same media, such as one with a new signature.
    pub fn renew(&mut self, url: &str) {
        self.0.renew(url);
    }

    /// Tell the host the next thing to do. False if there is nothing now.
    pub fn next(&mut self, now: f64, host: &Host) -> bool {
        let range = |fetch: &Fetch| {
            fetch
                .from
                .range
                .map(|(first, last)| (first as f64, (last - first + 1) as f64))
        };
        match self.0.next(time(now)) {
            Ok(None) => return false,
            Ok(Some(Task::Read(fetch))) => {
                let (first, length) = range(&fetch).unzip();
                let limit = length.unwrap_or(f64::MAX).min(MAX_READ as f64);
                host.read(&fetch.name, &fetch.from.path, first, limit);
            }
            Ok(Some(Task::Store(fetch))) => {
                let (first, length) = range(&fetch).unzip();
                host.store(&fetch.name, &fetch.from.path, first, length);
            }
            Ok(Some(Task::Write { name, body })) => host.write(&name, body),
            Ok(Some(Task::Delete(name))) => host.remove(&name),
            Ok(Some(Task::Inspect(formats))) => host.inspect(formats),
            Err(error) => {
                let (status, wait) = match &error {
                    Error::Source(engine::Error::Http(status)) => (Some(*status), None),
                    Error::Source(engine::Error::Busy { status, wait }) => {
                        (Some(*status), Some(wait.as_secs_f64()))
                    }
                    _ => (None, None),
                };
                host.fail(code(&error), &error.to_string(), status, wait);
                return false;
            }
        }
        true
    }

    /// When `next` has something to do again, if that is only a question of time.
    pub fn due(&self) -> Option<f64> {
        self.0.due().map(|due| due.as_secs_f64() * 1000.)
    }

    /// A read has ended. `total` is the length of the whole resource, if the server says.
    pub fn received(&mut self, name: &str, body: &[u8], url: &str, total: Option<f64>) {
        self.0
            .received(name, body, url, total.map(|total| total as u64));
    }

    /// A file has its final name.
    pub fn stored(&mut self, name: &str, bytes: f64, total: Option<f64>) {
        self.0
            .stored(name, bytes as u64, total.map(|total| total as u64));
    }

    /// A fetch failed: with an HTTP status, by silence, or on the way. The server can ask
    /// to `wait` for this many seconds.
    pub fn failed(
        &mut self,
        name: &str,
        status: Option<u16>,
        wait: Option<f64>,
        silent: bool,
        now: f64,
    ) {
        let wait = wait.and_then(|wait| Duration::try_from_secs_f64(wait).ok());
        let failure = match (status, wait) {
            (Some(status), Some(wait)) => Failure::Busy { status, wait },
            (Some(status), None) => Failure::Status(status),
            _ if silent => Failure::Timeout,
            _ => Failure::Lost,
        };
        self.0.failed(name, failure, time(now));
    }

    /// What arrived is not what was asked for.
    pub fn damaged(&mut self, name: &str, now: f64) {
        self.0.failed(name, Failure::Damaged, time(now));
    }

    /// The application does not allow a request.
    pub fn refused(&mut self, name: &str, now: f64) {
        self.0.failed(name, Failure::Refused, time(now));
    }

    /// Whether the browser plays each of the formats of `inspect`, as one or zero.
    pub fn inspected(&mut self, answers: &[u8]) {
        let answers: Vec<_> = answers.iter().map(|answer| *answer != 0).collect();
        self.0.inspected(&answers);
    }

    /// Whether everything is on the disk.
    pub fn is_complete(&self) -> bool {
        self.0.is_complete()
    }

    /// `arriving` counts the bytes of the fetches that are not over.
    pub fn progress(&mut self, arriving: f64) -> Progress {
        let progress = self.0.progress(arriving as u64);
        Progress {
            bytes: progress.bytes as f64,
            total: progress.total.map(|total| total as f64),
            exact: progress.is_exact,
            fraction: progress.fraction,
        }
    }

    /// Whether the rest has room in so many free bytes. What is arriving takes room already.
    pub fn fits(&mut self, arriving: f64, free: f64) -> bool {
        self.0.fits(arriving as u64, free as u64).is_ok()
    }
}

/// A complete download, for a player.
#[wasm_bindgen]
pub struct Offline(download::Offline);

/// Where the bytes of a request lie.
#[wasm_bindgen(getter_with_clone)]
pub struct Found {
    /// The length of the whole resource.
    pub total: f64,
    /// The files to give out one after the other.
    pub names: Vec<String>,
    /// For each of them the first byte, and the one behind the last.
    pub bounds: Vec<f64>,
}

#[wasm_bindgen]
impl Offline {
    /// Undefined if something is still missing.
    pub fn read(state: &[u8]) -> Option<Self> {
        download::Offline::read(state).ok().flatten().map(Self)
    }

    /// How much room it takes.
    pub fn bytes(&self) -> f64 {
        self.0.bytes() as f64
    }

    /// What it was downloaded from.
    #[wasm_bindgen(unchecked_return_type = "'file' | 'hls' | 'dash'")]
    pub fn protocol(&self) -> String {
        match self.0.protocol() {
            Protocol::Hls => "hls",
            Protocol::Dash => "dash",
            _ => "file",
        }
        .to_owned()
    }

    /// Undefined if the address does not belong to this download.
    pub fn find(&self, url: &str, first: f64, last: Option<f64>) -> Option<Found> {
        let found = self
            .0
            .find(url, first as u64, last.map(|last| last as u64))?;
        let bounds = found.parts.iter();
        Some(Found {
            total: found.total as f64,
            bounds: bounds
                .flat_map(|part| [part.first as f64, (part.last + 1) as f64])
                .collect(),
            names: found.parts.into_iter().map(|part| part.name).collect(),
        })
    }
}

fn time(milliseconds: f64) -> Duration {
    Duration::try_from_secs_f64(milliseconds / 1000.).unwrap_or_default()
}

/// What the web SDK calls an error. The ones of a player keep their names.
fn code(error: &Error) -> &'static str {
    match error {
        Error::Protected => "drm",
        Error::Length => "unsupported",
        Error::State => "media",
        _ => error.code(),
    }
}
