//! Where a player finds what a download has stored.

use super::{Error, state::Finished, state::Record};
use crate::playlist::Protocol;

/// A complete download, for the loader of a player.
///
/// The player opens the address that [`Download::new`](super::Download::new) was given,
/// also if the download got others later. A loader looks up each address here before it
/// asks a server, and answers with the files that it is told.
#[derive(Clone, Debug)]
pub struct Offline {
    source: String,
    finished: Finished,
}

/// Where the bytes of a request lie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The length of the whole resource, as a server would tell it.
    pub total: u64,
    /// Parts of files to give out one after the other. None if the request starts behind
    /// the end.
    pub parts: Vec<Part>,
}

/// Some bytes of a file in the folder of the download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The name of the file.
    pub name: String,
    /// Its first byte that counts.
    pub first: u64,
    /// Its last byte that counts.
    pub last: u64,
}

/// An address without what can change from one day to the next.
pub(super) fn path(address: &str) -> &str {
    address.split(['?', '#']).next().unwrap_or_default()
}

impl Offline {
    /// Read the state of a download that is complete. None if something is still missing.
    pub fn read(state: &[u8]) -> Result<Option<Self>, Error> {
        let record = Record::read(state)?;
        let source = record.source;
        let finished = record.finished;
        Ok(finished.map(|finished| Self { source, finished }))
    }

    /// What a player opens it as. The address of a source does not always tell.
    pub fn protocol(&self) -> Protocol {
        Protocol::from_path(&self.finished.main)
    }

    /// How many bytes it takes on the disk.
    pub fn bytes(&self) -> u64 {
        self.finished.files.iter().map(|(_, bytes)| bytes).sum()
    }

    /// Where the player finds what it asks for: the first byte, and the last one unless
    /// it wants everything from there.
    ///
    /// None if the address does not belong to this download. The address of the media
    /// itself counts with any query, and everything else by the name of its file.
    pub fn find(&self, address: &str, first: u64, last: Option<u64>) -> Option<Found> {
        let Finished { main, files } = &self.finished;
        let wanted = path(address);
        let named = |name: &str| files.iter().position(|(own, _)| own == name);
        let name = wanted.rsplit('/').next().unwrap_or_default();
        let files = if wanted == path(&self.source) {
            match named(main) {
                Some(at) => &files[at..=at],
                None => files,
            }
        } else {
            // The pieces of a film are no resources of their own.
            let at = named(name).filter(|_| !main.is_empty())?;
            &files[at..=at]
        };
        let total = files.iter().map(|(_, bytes)| bytes).sum();
        let mut parts = Vec::new();
        let mut start = 0;
        for (name, bytes) in files {
            let end = start + bytes;
            let (from, until) = (
                first.max(start),
                last.map_or(end, |last| end.min(last.saturating_add(1))),
            );
            if from < until {
                parts.push(Part {
                    name: name.clone(),
                    first: from - start,
                    last: until - 1 - start,
                });
            }
            start = end;
        }
        Some(Found { total, parts })
    }
}
