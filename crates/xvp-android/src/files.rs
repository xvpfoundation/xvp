//! Reads media that is on this device.
//!
//! The parts of a file are read one after the other, on a thread that is only there while
//! somebody wants something.

use crate::{
    bell::lock,
    engine::Note,
    wire::{self, Command, Reply},
    worker::{Around, Tray},
};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::fs::FileExt,
    },
    sync::{Arc, Mutex},
};
use xvp_native::playback::Cause;

/// So much at a time. More would only wait in memory.
const PIECE: usize = 256 << 10;

/// Where the bytes go. False if nobody wants them any more.
type Deliver = Arc<dyn Fn(Note) -> bool + Send + Sync>;

/// A part of an open file. Media in an app is often a part of a larger one.
#[derive(Debug)]
pub struct Part {
    file: File,
    offset: u64,
    length: u64,
}

impl Part {
    /// Take over a file that Kotlin has opened. It is closed when nobody needs it any more.
    pub fn new(file: &wire::File) -> Self {
        // SAFETY: Kotlin detached the descriptor from its own objects before it sent it, so
        // it belongs to nobody else. Each message is read once.
        #[expect(unsafe_code, reason = "takes over a file of Kotlin")]
        let owned = unsafe { OwnedFd::from_raw_fd(file.descriptor) };
        Self {
            file: owned.into(),
            offset: file.offset,
            length: file.length,
        }
    }
}

/// The files of one player.
pub struct Files {
    tray: Tray,
    open: Mutex<HashMap<u32, Arc<Part>>>,
    /// What nobody wants any more, by item and number.
    stopped: Arc<Mutex<HashSet<(u32, u32)>>>,
}

impl Files {
    /// None yet.
    pub fn new(around: Around) -> Self {
        Self {
            tray: Tray::new(c"xvp.files", around),
            open: Mutex::default(),
            stopped: Arc::default(),
        }
    }

    /// This is the file of an item.
    pub fn add(&self, item: u32, part: Part) {
        lock(&self.open).insert(item, Arc::new(part));
    }

    /// Read a part of the file of an item, from the first to the last byte, or all of it.
    pub fn read(&self, item: u32, id: u32, range: Option<(u64, u64)>, deliver: Deliver) {
        let part = lock(&self.open).get(&item).cloned();
        let stopped = self.stopped.clone();
        lock(&stopped).remove(&(item, id));
        self.tray.put(move || {
            let is_wanted = || !lock(&stopped).remove(&(item, id));
            let done = part
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
                .and_then(|part| part.read(item, id, range, &*deliver, is_wanted));
            deliver(Note::Command(match done {
                Ok(()) => Command::Finished { item, id },
                Err(_) => {
                    let cause = Cause::Refused;
                    Command::Broke { item, id, cause }
                }
            }));
        });
    }

    /// Nobody wants this part any more.
    pub fn stop(&self, item: u32, id: u32) {
        lock(&self.stopped).insert((item, id));
    }

    /// Nobody needs the file of this item any more.
    pub fn forget(&self, item: u32) {
        lock(&self.open).remove(&item);
        lock(&self.stopped).retain(|(other, _)| *other != item);
    }

    /// Wait until the thread is gone.
    pub fn finish(&self) {
        self.tray.finish();
    }
}

impl Part {
    fn read(
        &self,
        item: u32,
        id: u32,
        range: Option<(u64, u64)>,
        deliver: &dyn Fn(Note) -> bool,
        is_wanted: impl Fn() -> bool,
    ) -> io::Result<()> {
        let (first, last) = range.unwrap_or((0, u64::MAX));
        let end = last.saturating_add(1).min(self.length);
        let first = first.min(end);
        // It answers as a server would, so the engine does not have to know the difference.
        let reply = Reply {
            status: if range.is_some() { 206 } else { 200 },
            length: Some(end - first),
            range: range.map(|_| {
                let last = end.saturating_sub(1);
                format!("bytes {first}-{last}/{}", self.length)
            }),
            ..Reply::default()
        };
        deliver(Note::Command(Command::Responded { item, id, reply }));
        let mut at = first;
        while at < end && is_wanted() {
            let size = usize::try_from(end - at).unwrap_or(PIECE).min(PIECE);
            let mut bytes = vec![0; size];
            let count = self.file.read_at(&mut bytes, self.offset + at)?;
            if count == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            bytes.truncate(count);
            at += count as u64;
            if !deliver(Note::Received { item, id, bytes }) {
                break;
            }
        }
        Ok(())
    }
}
