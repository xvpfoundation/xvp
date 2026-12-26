//! What belongs to a download, so that a viewer can watch without a network.
//!
//! A [`Download`] knows which files make up a film or a stream, what is still missing and
//! how far it is. It opens no connection, writes no file and reads no clock. A host does
//! that, in a folder that belongs to this one download.
//!
//! ```
//! use std::{collections::HashMap, time::Duration};
//! use xvp_core::download::{Download, Offline, STATE, Task, Wishes};
//!
//! let address = "https://example.com/film.mp4?token=1";
//! let server = |first: u64, last: u64| vec![7; (last.min(99_999) - first + 1) as usize];
//! let mut folder = HashMap::new();
//!
//! let mut download = Download::new(address, Wishes::default());
//! while let Some(task) = download.next(Duration::ZERO).unwrap() {
//!     match task {
//!         // Keep it in memory and hand it over.
//!         Task::Read(fetch) => {
//!             let (first, last) = fetch.from.range.unwrap();
//!             let body = server(first, last);
//!             download.received(&fetch.name, &body, &fetch.from.path, Some(100_000));
//!         }
//!         // Write it under another name, then rename it.
//!         Task::Store(fetch) => {
//!             let (first, last) = fetch.from.range.unwrap();
//!             let body = server(first, last);
//!             let bytes = body.len() as u64;
//!             folder.insert(fetch.name.clone(), body);
//!             download.stored(&fetch.name, bytes, Some(100_000));
//!         }
//!         Task::Write { name, body } => drop(folder.insert(name, body)),
//!         Task::Delete(name) => drop(folder.remove(&name)),
//!         Task::Inspect(formats) => download.inspected(&vec![true; formats.len()]),
//!     }
//! }
//! assert!(download.is_complete());
//!
//! // Later, a player opens the same address, perhaps with another token behind it.
//! let offline = Offline::read(&folder[STATE]).unwrap().unwrap();
//! let found = offline.find("https://example.com/film.mp4?token=2", 0, None).unwrap();
//! assert_eq!(found.total, 100_000);
//! assert_eq!(found.parts.len(), 1);
//! ```
//!
//! # What a host does
//!
//! It carries out one [`Task`] after the other until [`Download::next`] has none. It can
//! do as many fetches at once as it likes: each call gives another one. When a fetch ends,
//! it says so with [`Download::received`], [`Download::stored`] or [`Download::failed`]
//! and calls `next` again. If nothing is on its way and `next` gives nothing, it waits
//! until [`Download::due`].
//!
//! # After a restart
//!
//! The folder is the record. A file counts as soon as it has its final name, and nothing
//! else has to be written down with it. To go on, read [`STATE`] with [`Download::read`]
//! and tell every other file with [`Download::found`]. If the state cannot be read, start
//! with [`Download::new`] and do the same. Whatever still fits stays, and the rest comes
//! back as [`Task::Delete`]. A pause is the same: stop every fetch and drop the download.
//!
//! # Names
//!
//! The name of a file follows from what it holds and from where that is in the film, not
//! from folders and queries in its address. So it is still found when a token has changed
//! ([`Download::renew`]). A name consists of small letters, digits, `-` and `.`.
//!
//! # Addresses
//!
//! A download answers to the address that [`Download::new`] was given, whatever its query
//! is when a player opens it. An address from [`Download::renew`] is only there to load
//! from. A host that gets new tokens in the path keeps the first address with the download.

mod dash;
mod error;
mod hls;
mod offline;
mod plan;
mod state;
#[cfg(test)]
mod tests;

use crate::{
    adaptive::{MAX_ADDRESSES, MAX_MANIFEST_BYTES, Resource},
    engine::{self, Failure},
    order::sort_by_key,
    recovery::{permanent, request_delay},
};
pub use error::Error;
pub use offline::{Found, Offline, Part};
use plan::{Draft, Known, Layout};
use state::{Finished, Record, sum};
use std::{collections::VecDeque, time::Duration};

/// The name of the file that holds the state of a download.
pub const STATE: &str = "download.xvp";
/// The most bytes that a [`Task::Read`] can bring. Stop reading behind that.
pub const MAX_READ: usize = MAX_MANIFEST_BYTES;
/// The size of the pieces that a film is stored in, and the most that goes into one file
/// from segments that follow on one another.
const PIECE: u64 = 16 * 1024 * 1024;
/// The most files that a download can have. Its manifest lists nearly all of them.
const MAX_FILES: usize = MAX_ADDRESSES;
/// An AES-128 key is this long. Anything else is a page that asks for a password.
const KEY: u64 = 16;

/// What the viewer wants of a stream. A film is always stored as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wishes {
    /// The largest picture. If all are larger, the smallest one has to do.
    pub max_height: Option<u32>,
    /// Languages of the sound. Every one of them that the stream has is stored. Without
    /// any, it is the one that a player would choose.
    pub audio: Vec<String>,
    /// Languages of the subtitles. The forced ones for the sound come in any case.
    pub subtitles: Vec<String>,
    /// Whether to take PQ or HLG if the stream has both ranges.
    pub high_dynamic_range: bool,
}

/// What a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// What has to be read before it is known what to store.
    Manifest,
    /// Video and sound, and what decodes them.
    Media,
    /// An AES-128 key.
    Key,
    /// Subtitles.
    Subtitles,
    /// Images for the timeline.
    Preview,
}

/// Something to load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetch {
    /// Its name for [`Download::received`] and its like, and the name of its file. No two
    /// fetches that are on their way have the same one.
    pub name: String,
    /// The address, and the first and last byte if only a part is wanted. An answer with
    /// anything but this part is [`Failure::Damaged`]. Only a [`Task::Read`] can give less
    /// if that is all there is, or take the start of an answer that ignores the range.
    pub from: Resource,
    /// What it is for.
    pub purpose: Purpose,
}

/// Something for the host to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Load this into memory, at most [`MAX_READ`] bytes, and call
    /// [`Download::received`].
    Read(Fetch),
    /// Load this into a file. Write it under a name that no file of a download has, give
    /// it its final name when all of it is there, and call [`Download::stored`].
    Store(Fetch),
    /// Write a small file in the same way before the next call.
    Write {
        /// Its name. One that exists is replaced.
        name: String,
        /// What it holds.
        body: Vec<u8>,
    },
    /// Delete the file with this name before the next call. Nothing needs it.
    Delete(String),
    /// Find out which of these MIME types the device plays, and call
    /// [`Download::inspected`].
    Inspect(Vec<String>),
}

/// How far a download is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// Bytes that are here.
    pub bytes: u64,
    /// Bytes that there will be. None until the manifest is read. A guess by the bitrate
    /// that gets better, as long as a server does not state every length.
    pub total: Option<u64>,
    /// Whether the length of everything that is left is known, so that the total is no
    /// guess.
    pub is_exact: bool,
    /// The part that is done, from zero to one. It never goes back.
    pub fraction: f64,
}

/// A text or an index that was read, for the state and for the plan.
#[derive(Clone, Debug, Default, PartialEq)]
struct Document {
    name: String,
    /// Where it came from in the end.
    address: String,
    /// The length of the whole resource, if the server says.
    total: Option<u64>,
    body: Vec<u8>,
}

/// What became of a file.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// It can be fetched from this time on.
    Waiting(Duration),
    /// The host is at it. `old` if that began with an address from before.
    Flying {
        old: bool,
    },
    Here(u64),
    /// It is on no server, and a player can do without it.
    Gone,
}

impl Stage {
    /// Whether nothing more happens to it.
    fn is_over(self) -> bool {
        matches!(self, Self::Here(_) | Self::Gone)
    }
}

/// A file or a document that belongs to the download.
#[derive(Clone, Debug)]
struct Job {
    fetch: Fetch,
    /// What the plan calls it, if that needs it and not the player.
    document: Option<String>,
    /// The number of its track, if a player can do without that.
    optional: Option<usize>,
    /// When it is its turn. The first ones are small and needed by all.
    turn: u64,
    /// How many bytes it probably has.
    weight: u64,
    stage: Stage,
    tries: u32,
}

impl Job {
    fn new(name: String, from: Resource, purpose: Purpose, optional: Option<usize>) -> Self {
        Self {
            fetch: Fetch {
                name,
                from,
                purpose,
            },
            document: None,
            optional,
            turn: 0,
            weight: 1,
            stage: Stage::Waiting(Duration::ZERO),
            tries: 0,
        }
    }

    fn read(name: &str, from: Resource, optional: Option<usize>) -> Self {
        Self {
            document: Some(name.to_owned()),
            ..Self::new(name.to_owned(), from, Purpose::Manifest, optional)
        }
    }

    /// How long the file has to be, if that is known.
    fn length(&self) -> Option<u64> {
        let whole = (self.fetch.purpose == Purpose::Key).then_some(KEY);
        let range = self.fetch.from.range;
        range.map(|(first, last)| last - first + 1).or(whole)
    }
}

/// Where the things are that have these names, by the sums of the names.
#[derive(Default)]
struct Names(Vec<(u64, usize)>);

impl Names {
    fn new<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        let mut sums: Vec<_> = names.map(|name| sum(name.as_bytes())).zip(0..).collect();
        sort_by_key(&mut sums, |(sum, _)| *sum);
        Self(sums)
    }

    /// Look a name up. `at` gives the name of a thing.
    fn find<'a>(&self, name: &str, at: impl Fn(usize) -> &'a str) -> Option<usize> {
        let wanted = sum(name.as_bytes());
        let first = self.0.partition_point(|(sum, _)| *sum < wanted);
        let same = self.0[first..].iter().take_while(|(sum, _)| *sum == wanted);
        same.map(|(_, place)| *place)
            .find(|&place| at(place) == name)
    }
}

/// A film or a stream on its way to the disk. See the [module](self) for how to use it.
pub struct Download {
    /// What the plan follows from.
    record: Record,
    /// Whether the state on the disk is older than that.
    is_new: bool,
    /// The files that are here and that no plan knows of yet.
    folder: Vec<(String, u64)>,
    /// The files that the host is at and that no plan knows of yet.
    expected: Vec<String>,
    /// The documents that a player can do without and that nobody has.
    lost: Vec<String>,
    /// The same with the numbers of tracks.
    lost_tracks: Vec<usize>,
    jobs: Vec<Job>,
    names: Names,
    /// Every job before this one is on its way or done.
    turn: usize,
    /// How many jobs have yet to end.
    left: usize,
    /// How to write the manifests, once the jobs are files.
    layout: Option<Layout>,
    /// Formats that the host is asked about.
    asked: Option<Vec<String>>,
    queue: VecDeque<Task>,
    /// The time of the last call of [`Self::next`].
    now: Duration,
    /// What was refused before the manifest was read again. If that did not help, nothing
    /// does.
    refused: Vec<String>,
    /// How often the manifest was read again. It is part of the names of documents, so
    /// that a late answer to a request from before finds nobody.
    round: u32,
    error: Option<Error>,
    is_complete: bool,
    /// Bytes that are here, what they weigh, and what everything weighs.
    bytes: u64,
    done: u64,
    all: u64,
    fraction: f64,
}

impl Download {
    /// Download what is at this address.
    pub fn new(address: &str, wishes: Wishes) -> Self {
        let record = Record {
            source: address.to_owned(),
            address: address.to_owned(),
            wishes,
            ..Record::default()
        };
        Self {
            is_new: true,
            ..Self::from(record)
        }
    }

    /// Go on from a written state.
    pub fn read(state: &[u8]) -> Result<Self, Error> {
        Record::read(state).map(Self::from)
    }

    fn from(record: Record) -> Self {
        Self {
            record,
            is_new: false,
            folder: Vec::new(),
            expected: Vec::new(),
            lost: Vec::new(),
            lost_tracks: Vec::new(),
            jobs: Vec::new(),
            names: Names::default(),
            turn: 0,
            left: 0,
            layout: None,
            asked: None,
            queue: VecDeque::new(),
            now: Duration::ZERO,
            refused: Vec::new(),
            round: 0,
            error: None,
            is_complete: false,
            bytes: 0,
            done: 0,
            all: 0,
            fraction: 0.,
        }
    }

    /// The folder has this file with this length. Tell about each one before the first
    /// call of [`Self::next`], also about those that no download would have.
    pub fn found(&mut self, name: &str, bytes: u64) {
        if name != STATE {
            self.folder.push((name.to_owned(), bytes));
        }
    }

    /// The system still loads this file for a process that has ended. Tell that before
    /// the first call of [`Self::next`], which then does not ask for it.
    pub fn expect(&mut self, name: &str) {
        self.expected.push(name.to_owned());
    }

    /// The source has another address from now on, for example with a new token. What is
    /// here stays, as far as the manifest there still lists it. A player still opens the
    /// address that [`Self::new`] was given.
    ///
    /// What is on its way can go on. A complete download needs no address any more, so
    /// nothing changes on the disk. The address that it has already changes nothing either,
    /// so a host can tell it at every start.
    pub fn renew(&mut self, address: &str) {
        if address == self.record.address {
            return;
        }
        address.clone_into(&mut self.record.address);
        if self.record.finished.is_none() {
            self.is_new = true;
            self.error = None;
            self.start_over();
            self.refused.clear();
        }
    }

    /// The next thing to do, if there is one now.
    ///
    /// An error ends the download. Stop what is on its way. A later call goes on where it
    /// stopped, for example when the viewer asks for that.
    pub fn next(&mut self, now: Duration) -> Result<Option<Task>, Error> {
        self.now = now;
        loop {
            if std::mem::take(&mut self.is_new) {
                self.write_state();
            }
            if let Some(task) = self.queue.pop_front() {
                return Ok(Some(task));
            }
            if let Some(error) = self.error.take() {
                // The host stops the others, so they are free for the next time.
                self.expected.clear();
                let flies = |job: &&mut Job| matches!(job.stage, Stage::Flying { .. });
                for job in self.jobs.iter_mut().filter(flies) {
                    job.stage = Stage::Waiting(now);
                }
                self.turn = 0;
                self.refused.clear();
                return Err(error);
            }
            if self.is_complete || self.asked.is_some() {
                return Ok(None);
            }
            if let Some(task) = self.take(now) {
                return Ok(Some(task));
            }
            if self.left > 0 {
                return Ok(None);
            }
            match self.layout.take() {
                Some(layout) => self.finish(layout),
                None => self.plan(),
            }
        }
    }

    /// The next fetch whose time has come.
    fn take(&mut self, now: Duration) -> Option<Task> {
        let mut waits = None;
        for at in self.turn..self.jobs.len() {
            let job = &mut self.jobs[at];
            let Stage::Waiting(due) = job.stage else {
                continue;
            };
            if due > now {
                waits.get_or_insert(at);
                continue;
            }
            job.stage = Stage::Flying { old: false };
            self.turn = waits.unwrap_or(at + 1);
            let fetch = job.fetch.clone();
            return Some(if job.document.is_some() {
                Task::Read(fetch)
            } else {
                Task::Store(fetch)
            });
        }
        self.turn = waits.unwrap_or(self.jobs.len());
        None
    }

    /// When [`Self::next`] has something to do again, if that is only a question of time.
    pub fn due(&self) -> Option<Duration> {
        let waiting = self.jobs[self.turn..]
            .iter()
            .filter_map(|job| match job.stage {
                Stage::Waiting(due) => Some(due),
                _ => None,
            });
        waiting.min()
    }

    /// Work out what comes next from the documents that are here.
    fn plan(&mut self) {
        if let Some(finished) = self.record.finished.take() {
            let folder = Names::new(self.folder.iter().map(|(name, _)| &**name));
            let is_here = |(name, bytes): &(String, u64)| {
                let at = folder.find(name, |at| &self.folder[at].0);
                at.is_some_and(|at| self.folder[at].1 == *bytes)
            };
            if finished.files.iter().all(is_here) {
                let own = Names::new(finished.files.iter().map(|(name, _)| &**name));
                let is_known = |name: &str| own.find(name, |at| &finished.files[at].0).is_some();
                self.folder.retain(|(name, _)| !is_known(name));
                self.clear();
                return self.complete(finished);
            }
            // Nobody may take it for complete until it is.
            self.is_new = true;
        }
        let known = Known {
            address: &self.record.address,
            wishes: &self.record.wishes,
            formats: &self.record.formats,
            documents: &self.record.documents,
            lost: &self.lost,
        };
        match known.draw() {
            Err(error) => {
                // Whoever tries again hopes that the source has changed.
                self.record.documents.clear();
                self.lost.clear();
                self.is_new = true;
                self.error = Some(error);
            }
            Ok(Draft::Inspect(formats)) => {
                self.queue.push_back(Task::Inspect(formats.clone()));
                self.asked = Some(formats);
            }
            Ok(Draft::Read(jobs)) => self.begin(jobs),
            Ok(Draft::Ready(jobs, layout)) => {
                self.layout = Some(layout);
                self.begin(jobs);
                self.adopt();
            }
        }
    }

    fn write_state(&mut self) {
        self.queue.push_back(Task::Write {
            name: STATE.to_owned(),
            body: self.record.write(),
        });
    }

    fn begin(&mut self, mut jobs: Vec<Job>) {
        for job in &mut jobs {
            if let Some(document) = &job.document {
                job.fetch.name = format!("{document}.{}", self.round);
            }
        }
        self.names = Names::new(jobs.iter().map(|job| &*job.fetch.name));
        (self.turn, self.left) = (0, jobs.len());
        (self.bytes, self.done) = (0, 0);
        self.all = jobs.iter().map(|job| job.weight).sum();
        self.jobs = jobs;
    }

    /// Give the files that are here their place in a new plan.
    fn adopt(&mut self) {
        for name in std::mem::take(&mut self.expected) {
            if let Some(at) = self.find(&name) {
                self.jobs[at].stage = Stage::Flying { old: true };
            }
        }
        for (name, bytes) in std::mem::take(&mut self.folder) {
            match self.find(&name) {
                Some(at) if self.jobs[at].length().is_none_or(|length| length == bytes) => {
                    self.settle(at, bytes);
                }
                _ => self.queue.push_back(Task::Delete(name)),
            }
        }
    }

    /// Delete what has no place in a complete download.
    fn clear(&mut self) {
        let old = std::mem::take(&mut self.folder);
        self.queue
            .extend(old.into_iter().map(|(name, _)| Task::Delete(name)));
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.names.find(name, |at| &self.jobs[at].fetch.name)
    }

    fn settle(&mut self, at: usize, bytes: u64) {
        let job = &mut self.jobs[at];
        if !job.stage.is_over() {
            job.stage = Stage::Here(bytes);
            self.left -= 1;
            self.bytes = self.bytes.saturating_add(bytes);
            self.done += job.weight;
        }
    }

    /// The device plays these of the formats in [`Task::Inspect`], in the same order.
    pub fn inspected(&mut self, answers: &[bool]) {
        let answers = answers.iter().copied().chain(std::iter::repeat(false));
        let formats = self.asked.take().unwrap_or_default();
        self.is_new |= !formats.is_empty();
        self.record.formats.extend(formats.into_iter().zip(answers));
    }

    /// A [`Task::Read`] has ended. `address` is where it came from after all redirects, and
    /// `total` the length of the whole resource by `Content-Range` or, if the answer has
    /// all of it, by `Content-Length`. It is None if the server ignores ranges, and if it
    /// packs the answer (`Content-Encoding`), because that length is another one.
    pub fn received(&mut self, name: &str, body: &[u8], address: &str, total: Option<u64>) {
        let Some(at) = self.find(name) else {
            return;
        };
        let Some(document) = self.jobs[at].document.clone() else {
            return;
        };
        if self.jobs[at].stage.is_over() {
            return;
        }
        let first = self.jobs[at].fetch.from.range.map_or(0, |(first, _)| first);
        let length = self.jobs[at].length().unwrap_or(u64::MAX);
        let body = &body[..body
            .len()
            .min(usize::try_from(length).unwrap_or(usize::MAX))];
        let count = body.len() as u64;
        let is_all = total.is_none_or(|total| total <= first.saturating_add(count));
        if count < length && !is_all {
            return self.fail(at, Failure::Damaged, self.now);
        }
        self.record.documents.push(Document {
            name: document,
            address: address.to_owned(),
            total,
            body: body.to_vec(),
        });
        self.is_new = true;
        self.settle(at, count);
    }

    /// A [`Task::Store`] has ended, and the file has its final name. `bytes` is its length
    /// and `total` the one of the whole resource if the server states it, as in
    /// [`Self::received`].
    pub fn stored(&mut self, name: &str, bytes: u64, total: Option<u64>) {
        let is_planned = self.layout.is_some();
        let known = self.find(name).filter(|_| is_planned);
        let Some(at) = known.filter(|at| self.jobs[*at].stage != Stage::Gone) else {
            if is_planned || self.is_complete {
                self.queue.push_back(Task::Delete(name.to_owned()));
            } else {
                // It began with a plan that is being replaced.
                self.expected.retain(|expected| expected != name);
                self.folder.push((name.to_owned(), bytes));
            }
            return;
        };
        if matches!(self.jobs[at].stage, Stage::Here(_)) {
            return;
        }
        let is_film = matches!(self.layout, Some(Layout::Film));
        let film = is_film
            .then(|| self.jobs.last()?.fetch.from.range)
            .flatten();
        if let Some((total, (_, last))) = total.zip(film)
            && total != last + 1
        {
            // The film at this address is another one now.
            self.queue.push_back(Task::Delete(name.to_owned()));
            self.jobs[at].stage = Stage::Waiting(Duration::ZERO);
            // Its pieces have new names with each length, so remember the film.
            if self.is_first_refusal("film") {
                self.start_over();
            } else {
                let reason = "The film changed while it was downloaded.";
                self.error = Some(plan::media(reason));
                self.turn = self.turn.min(at);
            }
            return;
        }
        // Only subtitles can have nothing to say.
        let may_be_empty = self.jobs[at].fetch.purpose == Purpose::Subtitles;
        let is_whole = match self.jobs[at].length() {
            Some(length) => length == bytes,
            None => total.is_none_or(|total| total <= bytes) && (bytes > 0 || may_be_empty),
        };
        if !is_whole {
            self.queue.push_back(Task::Delete(name.to_owned()));
            return self.fail(at, Failure::Damaged, self.now);
        }
        self.settle(at, bytes);
    }

    /// Whether a fresh manifest could help with something that was refused. It does so
    /// once, or a file that is gone would have it read for ever.
    fn is_first_refusal(&mut self, name: &str) -> bool {
        let is_first = !self.refused.iter().any(|refused| refused == name);
        if is_first {
            self.refused.push(name.to_owned());
        }
        is_first
    }

    /// A [`Task::Read`] or [`Task::Store`] has ended without what was asked for. If trying
    /// again makes sense, [`Self::next`] gives it out once more when it is due. A full disk
    /// is no failure of a fetch: stop, and tell the application about [`Error::Full`].
    pub fn failed(&mut self, name: &str, failure: Failure, now: Duration) {
        match self.find(name) {
            Some(at) => self.fail(at, failure, now),
            None => self.expected.retain(|expected| expected != name),
        }
    }

    fn fail(&mut self, at: usize, failure: Failure, now: Duration) {
        let job = &mut self.jobs[at];
        let stage = job.stage;
        if stage.is_over() {
            return;
        }
        self.turn = self.turn.min(at);
        job.stage = Stage::Waiting(now);
        if stage == (Stage::Flying { old: true }) {
            return;
        }
        let status = match failure {
            Failure::Status(status) | Failure::Busy { status, .. } => Some(status),
            _ => None,
        };
        let delay = match failure {
            Failure::Refused => None,
            Failure::Busy { wait, .. } => request_delay(None, job.tries).map(|_| wait),
            Failure::Status(429) => request_delay(None, job.tries),
            _ => request_delay(status, job.tries),
        };
        if let Some(delay) = delay {
            job.tries += 1;
            job.stage = Stage::Waiting(now + delay);
            return;
        }
        job.tries = 0;
        // A document has another name in every round, but the same one in every plan.
        let name = job.document.as_ref().unwrap_or(&job.fetch.name).clone();
        let is_start = matches!(&*name, "head" | "manifest");
        if permanent(status) && !is_start && self.is_first_refusal(&name) {
            // The addresses in a manifest can be good for an hour only.
            return self.start_over();
        }
        match self.jobs[at].optional {
            Some(track) => self.give_up(at, track),
            None => {
                self.error = Some(match failure {
                    // It gave everything, and not the part that was asked for.
                    Failure::Status(200) => Error::Length,
                    failure => engine::Error::from(failure).into(),
                });
            }
        }
    }

    /// Do without a track.
    fn give_up(&mut self, at: usize, track: usize) {
        if let Some(document) = &self.jobs[at].document {
            self.lost.push(document.clone());
            self.jobs[at].stage = Stage::Gone;
            self.left -= 1;
            return;
        }
        self.lost_tracks.push(track);
        for job in self
            .jobs
            .iter_mut()
            .filter(|job| job.optional == Some(track))
        {
            match std::mem::replace(&mut job.stage, Stage::Gone) {
                Stage::Here(bytes) => {
                    self.bytes -= bytes;
                    let name = job.fetch.name.clone();
                    self.queue.push_back(Task::Delete(name));
                }
                Stage::Gone => {}
                _ => {
                    self.left -= 1;
                    self.done += job.weight;
                }
            }
        }
    }

    /// Read the manifest again, and keep the files.
    fn start_over(&mut self) {
        for job in std::mem::take(&mut self.jobs) {
            match job.stage {
                _ if job.document.is_some() => {}
                Stage::Here(bytes) => self.folder.push((job.fetch.name, bytes)),
                Stage::Flying { .. } => self.expected.push(job.fetch.name),
                _ => {}
            }
        }
        self.names = Names::default();
        self.round += 1;
        (self.turn, self.left) = (0, 0);
        self.record.documents.clear();
        self.lost.clear();
        self.lost_tracks.clear();
        self.layout = None;
    }

    /// Everything is here. Write what leads a player to it.
    fn finish(&mut self, layout: Layout) {
        let mut finished = Finished::default();
        let mut write = |name: String, text: String| {
            let body = text.into_bytes();
            finished.files.push((name.clone(), body.len() as u64));
            self.queue.push_back(Task::Write { name, body });
        };
        let manifests = layout.manifests(&self.lost_tracks);
        let main = manifests.first().map(|(name, _)| name.clone());
        manifests
            .into_iter()
            .for_each(|(name, text)| write(name, text));
        finished.main = main.unwrap_or_default();
        for job in std::mem::take(&mut self.jobs) {
            if let Stage::Here(bytes) = job.stage {
                finished.files.push((job.fetch.name, bytes));
            }
        }
        self.names = Names::default();
        self.turn = 0;
        self.record.documents.clear();
        self.is_new = true;
        self.complete(finished);
    }

    fn complete(&mut self, finished: Finished) {
        self.bytes = finished.files.iter().map(|(_, bytes)| bytes).sum();
        self.record.finished = Some(finished);
        self.is_complete = true;
    }

    /// Whether [`Offline`] can read the state now. True once [`Self::next`] has nothing to
    /// do any more.
    pub fn is_complete(&self) -> bool {
        self.is_complete && !self.is_new && self.queue.is_empty()
    }

    /// How far it is, with the bytes that have arrived of the fetches that are not over.
    pub fn progress(&mut self, arriving: u64) -> Progress {
        let bytes = self.bytes.saturating_add(arriving);
        if self.is_complete {
            return Progress {
                bytes: self.bytes,
                total: Some(self.bytes),
                is_exact: true,
                fraction: 1.,
            };
        }
        if self.layout.is_none() {
            return Progress {
                bytes,
                total: None,
                is_exact: false,
                fraction: self.fraction,
            };
        }
        // How many bytes there are for each one that was expected.
        let scale = if self.done > 0 && self.bytes > 0 {
            self.bytes as f64 / self.done as f64
        } else {
            1.
        };
        let left = self.jobs.iter().filter(|job| !job.stage.is_over());
        let mut is_exact = true;
        let left = left.map(|job| {
            job.length().unwrap_or_else(|| {
                is_exact = false;
                (job.weight as f64 * scale) as u64
            })
        });
        let total = self
            .bytes
            .saturating_add(left.fold(0, u64::saturating_add))
            .max(bytes);
        let done = self.done as f64 + arriving as f64 / scale;
        let fraction = (done / self.all.max(1) as f64).min(1.);
        self.fraction = self.fraction.max(fraction);
        Progress {
            bytes,
            total: Some(total),
            is_exact,
            fraction: self.fraction,
        }
    }

    /// Whether the rest has room on a disk with so many free bytes. Ask when the total is
    /// known, and again now and then. Count what is on its way as in [`Self::progress`]:
    /// it takes room already.
    pub fn fits(&mut self, arriving: u64, free: u64) -> Result<(), Error> {
        let Progress { bytes, total, .. } = self.progress(arriving);
        let rest = total.map_or(0, |total| total.saturating_sub(bytes));
        if rest > free {
            Err(Error::Full)
        } else {
            Ok(())
        }
    }
}
