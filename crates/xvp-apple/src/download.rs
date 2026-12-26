//! The C functions for downloads. They match the last part of `XVPBridge.h`.
//!
//! All calls for one download come one at a time. What a player asks a complete one can
//! come from any number of threads.

#[cfg(test)]
mod tests;

use crate::{
    player::{Answer, Text},
    sample,
};
use serde_json::json;
use std::{ptr, slice, time::Duration};
use xvp_core::{
    download::{Download, Error, Fetch, Offline, Progress, Purpose, Task, Wishes},
    engine::{self, Failure},
    playlist::Protocol,
    source,
};
use xvp_native::contain;

/// One download and what it lent to Swift.
pub struct Plan {
    download: Download,
    name: Vec<u8>,
    address: Vec<u8>,
    data: Vec<u8>,
    /// Whether it made a mistake, and does nothing any more.
    is_broken: bool,
}

/// What the viewer wants of a stream.
#[repr(C)]
pub struct Choice {
    max_height: u32,
    high_dynamic_range: u32,
    audio: Text,
    subtitles: Text,
}

/// The next thing to do. `kind` says which of the fields count.
#[repr(C)]
#[derive(Default)]
pub struct Step {
    kind: u32,
    reason: u32,
    name: Text,
    address: Text,
    first: i64,
    last: i64,
    data: Text,
}

/// What an answer is worth.
#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
pub struct Verdict {
    good: u32,
    total: i64,
}

/// How far a download is.
#[repr(C)]
#[derive(Default)]
pub struct Extent {
    bytes: u64,
    total: i64,
    exact: u32,
    fraction: f64,
}

/// Where a byte lies.
#[repr(C)]
#[derive(Default)]
pub struct Place {
    known: u32,
    name: u32,
    total: u64,
    first: u64,
    count: u64,
}

/// The longest name that a file of a download has.
const NAME: usize = 64;

fn languages(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default().lines().map(Into::into).collect()
}

fn signed(number: Option<u64>) -> i64 {
    number.and_then(|n| i64::try_from(n).ok()).unwrap_or(-1)
}

/// Whether an answer is what was asked for, and then the length of the whole resource.
fn judge(
    answer: &Answer,
    range: Option<&str>,
    asked: Option<(u64, u64)>,
    bytes: u64,
    is_file: bool,
) -> Result<Option<u64>, Failure> {
    let length = u64::try_from(answer.length).ok();
    let status = u16::try_from(answer.status).unwrap_or(0);
    match (answer.status, asked) {
        (206, _) if is_file => {
            let end = bytes.checked_sub(1).ok_or(Failure::Damaged)?;
            let (first, last) = asked.unwrap_or((0, end));
            // After a loss the system goes on by itself. The file is whole then, but the answer
            // tells only about the last request, which brought the end.
            let start = length.map_or(first, |n| (last + 1).saturating_sub(n).max(first));
            let part = source::part(status, range, length, start, last);
            let part = part.map_err(|_| Failure::Damaged)?;
            let is_whole = asked.is_some() || part.total == Some(bytes);
            let is_all = bytes == part.end - first && part.end > last && is_whole;
            is_all.then_some(part.total).ok_or(Failure::Damaged)
        }
        (206, Some((first, last))) => {
            let part = source::part(status, range, length, first, last);
            let part = part.map_err(|_| Failure::Damaged)?;
            let is_all = bytes == part.end - first;
            is_all.then_some(part.total).ok_or(Failure::Damaged)
        }
        // This server knows no parts, and what was asked for is at the start of this.
        (200, Some((0, _))) if !is_file => Ok(None),
        (200, None) => Ok(length),
        _ => Err(refusal(answer)),
    }
}

/// Why an answer is not what was asked for.
fn refusal(answer: &Answer) -> Failure {
    let status = u16::try_from(answer.status).unwrap_or(0);
    let wait = u64::try_from(answer.wait_ms).ok();
    match wait.map(Duration::from_millis) {
        _ if status == 206 => Failure::Damaged,
        Some(wait) => Failure::Busy { status, wait },
        None => Failure::Status(status),
    }
}

impl Plan {
    fn new(download: Download) -> Self {
        Self {
            download,
            name: Vec::new(),
            address: Vec::new(),
            data: Vec::new(),
            is_broken: false,
        }
    }

    /// Do something with the download. If that goes wrong, it never does anything again.
    fn attempt<T>(&mut self, body: impl FnOnce(&mut Download) -> T) -> Option<T> {
        if self.is_broken {
            return None;
        }
        let result = contain(|| body(&mut self.download));
        self.is_broken = result.is_none();
        result
    }

    fn next(&mut self, now: Duration) -> Step {
        loop {
            let mistake = Error::Source(engine::Error::Media("XVP made a mistake with this."));
            let next = self.attempt(|download| download.next(now));
            return match next.unwrap_or(Err(mistake)) {
                Ok(None) if self.download.is_complete() => Step {
                    kind: 6,
                    ..Step::default()
                },
                Ok(None) => Step::default(),
                Ok(Some(Task::Read(fetch))) => self.fetch(1, fetch),
                Ok(Some(Task::Store(fetch))) => self.fetch(2, fetch),
                Ok(Some(Task::Write { name, body })) => {
                    self.data = body;
                    Step {
                        data: self.data.as_slice().into(),
                        ..self.file(3, name)
                    }
                }
                Ok(Some(Task::Delete(name))) => self.file(4, name),
                // The answer is here already, so the host need not know the question.
                Ok(Some(Task::Inspect(formats))) => {
                    let answers: Vec<_> = formats.iter().map(|f| sample::decodes(f)).collect();
                    self.attempt(|download| download.inspected(&answers));
                    continue;
                }
                Err(error) => self.fail(&error),
            };
        }
    }

    fn file(&mut self, kind: u32, name: String) -> Step {
        self.name = name.into_bytes();
        Step {
            kind,
            name: self.name.as_slice().into(),
            ..Step::default()
        }
    }

    fn fetch(&mut self, kind: u32, fetch: Fetch) -> Step {
        self.address = fetch.from.path.into_bytes();
        let range = fetch.from.range;
        Step {
            // As in the fetches of a player.
            reason: match fetch.purpose {
                Purpose::Manifest => 0,
                Purpose::Media => 1,
                Purpose::Key => 2,
                Purpose::Subtitles => 3,
                Purpose::Preview => 4,
            },
            address: self.address.as_slice().into(),
            first: signed(range.map(|(first, _)| first)),
            last: signed(range.map(|(_, last)| last)),
            ..self.file(kind, fetch.name)
        }
    }

    fn fail(&mut self, error: &Error) -> Step {
        let status = match error {
            Error::Source(engine::Error::Http(status) | engine::Error::Busy { status, .. }) => {
                Some(status)
            }
            _ => None,
        };
        // An address that nobody may open is no lost connection.
        let code = match error {
            Error::Source(engine::Error::Refused) => "refused",
            error => error.code(),
        };
        let words = json!({"code": code, "message": error.to_string(), "status": status});
        self.data = words.to_string().into_bytes();
        Step {
            kind: 5,
            data: self.data.as_slice().into(),
            ..Step::default()
        }
    }
}

/// Where the first of these bytes lies, and how many follow it in the same file.
fn find(offline: &Offline, address: &str, first: u64, last: u64, name: &mut [u8]) -> Place {
    let Some(found) = offline.find(address, first, Some(last)) else {
        return Place::default();
    };
    let mut place = Place {
        known: 1,
        total: found.total,
        ..Place::default()
    };
    if let Some(part) = found.parts.first()
        && let Some(room) = name.get_mut(..part.name.len())
    {
        room.copy_from_slice(part.name.as_bytes());
        place.name = u32::try_from(room.len()).unwrap_or(0);
        (place.first, place.count) = (part.first, part.last - part.first + 1);
    }
    place
}

/// Lends bytes of the host for the length of a call.
///
/// # Safety
/// The host lends this many bytes and changes none of them until the call returns.
#[expect(unsafe_code, reason = "bytes of the host")]
unsafe fn lent<'a>(bytes: *const u8, size: usize) -> &'a [u8] {
    if bytes.is_null() || size == 0 {
        return &[];
    }
    // SAFETY: the caller keeps to the contract above.
    unsafe { slice::from_raw_parts(bytes, size) }
}

fn give(plan: Plan) -> *mut Plan {
    Box::into_raw(Box::new(plan))
}

/// Downloads what is at an address. Null if there is none.
///
/// # Safety
/// The choice and all texts are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_new(
    address: Text,
    choice: *const Choice,
) -> *mut Plan {
    // SAFETY: the host lends the structure and the texts until the call returns.
    let (Some(address), Some(choice)) = (unsafe { address.read() }, unsafe { choice.as_ref() })
    else {
        return ptr::null_mut();
    };
    // SAFETY: as above.
    let (audio, subtitles) = unsafe { (choice.audio.read(), choice.subtitles.read()) };
    let plan = contain(|| {
        let wishes = Wishes {
            max_height: Some(choice.max_height).filter(|height| *height > 0),
            audio: languages(audio),
            subtitles: languages(subtitles),
            high_dynamic_range: choice.high_dynamic_range != 0,
        };
        Plan::new(Download::new(address, wishes))
    });
    plan.map_or(ptr::null_mut(), give)
}

/// Goes on from what the file for the state has. Null if that is damaged.
///
/// # Safety
/// The bytes are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_read(state: *const u8, size: usize) -> *mut Plan {
    // SAFETY: the host keeps to the contract above.
    let state = unsafe { lent(state, size) };
    let download = contain(|| Download::read(state).ok()).flatten();
    download.map_or(ptr::null_mut(), |download| give(Plan::new(download)))
}

/// Ends a download and frees what it lent. The files stay.
///
/// # Safety
/// The pointer comes from `download_new` or `download_read`, and nothing uses it after this.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_close(plan: *mut Plan) {
    if !plan.is_null() {
        // SAFETY: `give` made this box, and the host gives it back once.
        let plan = unsafe { Box::from_raw(plan) };
        contain(|| drop(plan));
    }
}

/// Runs a call for a download.
///
/// # Safety
/// The pointer is null or comes from `download_new` or `download_read`, and no other call
/// uses it now.
#[expect(unsafe_code, reason = "the host names its download by a pointer")]
unsafe fn with<T: Default>(plan: *mut Plan, body: impl FnOnce(&mut Plan) -> T) -> T {
    // SAFETY: by the contract of every function below, this is the only reference.
    unsafe { plan.as_mut() }.map(body).unwrap_or_default()
}

/// The folder has this file.
///
/// # Safety
/// The download is open, calls for it come one at a time, and the text is valid.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_found(plan: *mut Plan, name: Text, bytes: u64) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        let name = name.read().unwrap_or_default();
        with(plan, |plan| plan.attempt(|d| d.found(name, bytes)));
    }
}

/// The system still loads this file for a process that has ended.
///
/// # Safety
/// The download is open, calls for it come one at a time, and the text is valid.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_expect(plan: *mut Plan, name: Text) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        let name = name.read().unwrap_or_default();
        with(plan, |plan| plan.attempt(|d| d.expect(name)));
    }
}

/// Load from another address from now on.
///
/// # Safety
/// The download is open, calls for it come one at a time, and the text is valid.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_renew(plan: *mut Plan, address: Text) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        let address = address.read().unwrap_or_default();
        with(plan, |plan| plan.attempt(|d| d.renew(address)));
    }
}

/// The next thing to do. What it names is valid until the next call.
///
/// # Safety
/// The download is open, and calls for it come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_next(plan: *mut Plan, now: u64) -> Step {
    // SAFETY: the host keeps to the contract above.
    unsafe { with(plan, |plan| plan.next(Duration::from_nanos(now))) }
}

/// When to ask again if there was nothing to do, or `u64::MAX`.
///
/// # Safety
/// The download is open, and calls for it come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_due(plan: *mut Plan) -> u64 {
    // SAFETY: the host keeps to the contract above.
    let due = unsafe { with(plan, |plan| plan.attempt(|d| d.due()).flatten()) };
    due.and_then(|due| u64::try_from(due.as_nanos()).ok())
        .unwrap_or(u64::MAX)
}

/// Whether an answer is what was asked for.
///
/// # Safety
/// The response and its texts are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_judge(
    answer: *const Answer,
    first: i64,
    last: i64,
    bytes: u64,
    is_file: u32,
) -> Verdict {
    let asked = u64::try_from(first).ok().zip(u64::try_from(last).ok());
    // SAFETY: the host lends the structure and its texts until the call returns.
    let answer = unsafe { answer.as_ref().map(|answer| (answer, answer.range.read())) };
    let judged = answer.and_then(|(answer, range)| {
        contain(|| judge(answer, range, asked, bytes, is_file != 0).ok()).flatten()
    });
    Verdict {
        good: judged.is_some().into(),
        total: signed(judged.flatten()),
    }
}

/// What was to be read is here.
///
/// # Safety
/// The download is open, calls for it come one at a time, and all that is lent is valid.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_received(
    plan: *mut Plan,
    name: Text,
    bytes: *const u8,
    size: usize,
    address: Text,
    total: i64,
) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        let name = name.read().unwrap_or_default();
        let (address, body) = (address.read().unwrap_or_default(), lent(bytes, size));
        let total = u64::try_from(total).ok();
        with(plan, |plan| {
            plan.attempt(|d| d.received(name, body, address, total))
        });
    }
}

/// A file has its final name.
///
/// # Safety
/// The download is open, calls for it come one at a time, and the text is valid.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_stored(
    plan: *mut Plan,
    name: Text,
    bytes: u64,
    total: i64,
) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        let name = name.read().unwrap_or_default();
        let total = u64::try_from(total).ok();
        with(plan, |plan| plan.attempt(|d| d.stored(name, bytes, total)));
    }
}

/// An answer was not what was asked for.
///
/// # Safety
/// The download is open, calls for it come one at a time, and all that is lent is valid.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_refused(
    plan: *mut Plan,
    now: u64,
    name: Text,
    answer: *const Answer,
) {
    // SAFETY: the host keeps to the contract above.
    unsafe {
        let name = name.read().unwrap_or_default();
        let failure = answer.as_ref().map_or(Failure::Lost, refusal);
        let now = Duration::from_nanos(now);
        with(plan, |plan| plan.attempt(|d| d.failed(name, failure, now)));
    }
}

/// A request ended without an answer, or in the middle of one.
///
/// # Safety
/// The download is open, calls for it come one at a time, and the text is valid.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_broke(
    plan: *mut Plan,
    now: u64,
    name: Text,
    cause: u32,
) {
    let failure = match cause {
        1 => Failure::Timeout,
        2 => Failure::Refused,
        _ => Failure::Lost,
    };
    // SAFETY: the host keeps to the contract above.
    unsafe {
        let name = name.read().unwrap_or_default();
        let now = Duration::from_nanos(now);
        with(plan, |plan| plan.attempt(|d| d.failed(name, failure, now)));
    }
}

/// How far it is, with the bytes that have arrived of files that are not complete.
///
/// # Safety
/// The download is open, and calls for it come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_progress(plan: *mut Plan, arriving: u64) -> Extent {
    // SAFETY: the host keeps to the contract above.
    let progress = unsafe { with(plan, |plan| plan.attempt(|d| d.progress(arriving))) };
    let Progress {
        bytes,
        total,
        is_exact,
        fraction,
    } = progress.unwrap_or_default();
    Extent {
        bytes,
        total: signed(total),
        exact: is_exact.into(),
        fraction,
    }
}

/// 1 if the rest has room on a disk with so many free bytes, or 0. The bytes that have
/// arrived of files that are not complete take room already.
///
/// # Safety
/// The download is open, and calls for it come one at a time.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_download_fits(
    plan: *mut Plan,
    arriving: u64,
    free: u64,
) -> u32 {
    // SAFETY: the host keeps to the contract above.
    let fits = unsafe {
        with(plan, |plan| {
            plan.attempt(|d| d.fits(arriving, free).is_ok())
        })
    };
    fits.unwrap_or(true).into()
}

/// Opens a complete download for a player. Null if something is missing.
///
/// # Safety
/// The bytes are valid during the call.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_offline_open(state: *const u8, size: usize) -> *mut Offline {
    // SAFETY: the host keeps to the contract above.
    let state = unsafe { lent(state, size) };
    let offline = contain(|| Offline::read(state).ok().flatten()).flatten();
    offline.map_or(ptr::null_mut(), |offline| Box::into_raw(Box::new(offline)))
}

/// # Safety
/// The pointer comes from `offline_open`, and nothing uses it after this.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_offline_close(offline: *mut Offline) {
    if !offline.is_null() {
        // SAFETY: `offline_open` made this box, and the host gives it back once.
        drop(unsafe { Box::from_raw(offline) });
    }
}

/// 1 for a stream, or 0 if this is one file.
///
/// # Safety
/// The pointer comes from `offline_open`.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_offline_is_stream(offline: *const Offline) -> u32 {
    // SAFETY: nobody changes it, so any number of threads can read it.
    unsafe { offline.as_ref() }
        .is_some_and(|offline| offline.protocol() != Protocol::File)
        .into()
}

/// Finds what a player asks for, and writes the name of the file.
///
/// # Safety
/// The pointer comes from `offline_open`. The text is valid during the call, and there is
/// room for 64 bytes at `name`.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_offline_find(
    offline: *const Offline,
    address: Text,
    first: u64,
    last: u64,
    name: *mut u8,
) -> Place {
    if name.is_null() {
        return Place::default();
    }
    // SAFETY: nobody changes the download, and the host lends the rest until the call returns.
    let (offline, address, name) = unsafe {
        (
            offline.as_ref(),
            address.read().unwrap_or_default(),
            slice::from_raw_parts_mut(name, NAME),
        )
    };
    offline
        .and_then(|offline| contain(|| find(offline, address, first, last, name)))
        .unwrap_or_default()
}
