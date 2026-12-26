//! What Kotlin asks a download, and the answers.

use super::{Reader, Writer, outgoing::failure};
use std::time::Duration;
use xvp_core::{
    download::{Error, Fetch, Found, Progress, Purpose, Wishes},
    engine::Failure,
};

/// Where a download comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    /// Nothing is there yet.
    New {
        /// The address of the media.
        address: String,
        /// What the viewer wants of it.
        wishes: Wishes,
    },
    /// Go on from this state.
    State(Vec<u8>),
    /// Only play what this state has. It has to be complete.
    Complete(Vec<u8>),
}

/// Something that happened, or that Kotlin wants to know.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /// This file is in the folder already.
    Found { name: String, bytes: u64 },
    /// The media has another address from now on.
    Renew(String),
    /// What to do now.
    Next(Duration),
    /// Something was read.
    Received {
        name: String,
        body: Vec<u8>,
        address: String,
        total: Option<u64>,
    },
    /// Something was stored.
    Stored {
        name: String,
        bytes: u64,
        total: Option<u64>,
    },
    /// Something did not arrive.
    Failed {
        name: String,
        failure: Failure,
        now: Duration,
    },
    /// How far it is.
    Progress {
        /// Bytes on their way that no file has yet.
        arriving: u64,
        /// Bytes that the disk has room for.
        free: u64,
    },
    /// Where the player finds something.
    Find {
        address: String,
        first: u64,
        last: Option<u64>,
    },
}

/// What Kotlin gets.
#[derive(Debug, PartialEq)]
pub enum Answer {
    /// Nothing. It has heard what happened.
    Heard,
    /// What to do next.
    Step(Step),
    /// How far it is, and whether the disk has room for the rest.
    Progress(Progress, bool),
    /// Which parts of files a player gets.
    Found(Found),
}

/// What Kotlin has to do next.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Wait for what is on its way, and no longer than until this time.
    Wait(Option<Duration>),
    /// Nothing. All of it is here.
    Complete,
    /// Load this into memory.
    Read(Fetch),
    /// Load this into a file.
    Store(Fetch),
    /// Write a small file.
    Write { name: String, body: Vec<u8> },
    /// Delete a file.
    Delete(String),
    /// Stop, and say why.
    Stop(Error),
}

impl Origin {
    /// Read a message. None if it is damaged, which would be a mistake in this SDK.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let origin = match from.byte()? {
            1 => Self::New {
                address: from.text()?,
                wishes: Wishes {
                    max_height: from.maybe(Reader::number)?,
                    audio: from.list(Reader::text)?,
                    subtitles: from.list(Reader::text)?,
                    ..Wishes::default()
                },
            },
            2 => Self::State(from.bytes()?.to_vec()),
            3 => Self::Complete(from.bytes()?.to_vec()),
            _ => return None,
        };
        from.0.is_empty().then_some(origin)
    }
}

impl Question {
    /// Read a message. None if it is damaged, which would be a mistake in this SDK.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let question = Self::fields(&mut from)?;
        from.0.is_empty().then_some(question)
    }

    fn fields(from: &mut Reader<'_>) -> Option<Self> {
        Some(match from.byte()? {
            1 => Self::Found {
                name: from.text()?,
                bytes: from.size()?,
            },
            2 => Self::Renew(from.text()?),
            3 => Self::Next(from.duration()?),
            4 => Self::Received {
                name: from.text()?,
                body: from.bytes()?.to_vec(),
                address: from.text()?,
                total: from.maybe(Reader::size)?,
            },
            5 => Self::Stored {
                name: from.text()?,
                bytes: from.size()?,
                total: from.maybe(Reader::size)?,
            },
            6 => Self::Failed {
                name: from.text()?,
                failure: reason(from)?,
                now: from.duration()?,
            },
            7 => Self::Progress {
                arriving: from.size()?,
                free: from.size()?,
            },
            8 => Self::Find {
                address: from.text()?,
                first: from.size()?,
                last: from.maybe(Reader::size)?,
            },
            _ => return None,
        })
    }
}

fn reason(from: &mut Reader<'_>) -> Option<Failure> {
    Some(match from.byte()? {
        0 => Failure::Lost,
        1 => Failure::Timeout,
        2 => {
            let status = from.number()?.try_into().ok()?;
            match from.maybe(Reader::duration)? {
                Some(wait) => Failure::Busy { status, wait },
                None => Failure::Status(status),
            }
        }
        3 => Failure::Refused,
        4 => Failure::Damaged,
        _ => return None,
    })
}

impl Answer {
    /// Write it for Kotlin.
    pub fn write(&self) -> Vec<u8> {
        let mut to = Writer::default();
        match self {
            Self::Heard => {}
            Self::Step(step) => to.step(step),
            Self::Progress(progress, fits) => {
                to.size(progress.bytes);
                to.maybe(progress.total, Writer::size);
                to.real(progress.fraction);
                to.flag(*fits);
            }
            Self::Found(found) => {
                to.size(found.total);
                to.list(found.parts.iter(), |to, part| {
                    to.text(&part.name);
                    to.size(part.first);
                    to.size(part.last);
                });
            }
        }
        to.0
    }
}

impl Writer {
    fn step(&mut self, step: &Step) {
        match step {
            Step::Wait(due) => {
                self.byte(0);
                self.maybe(*due, Writer::duration);
            }
            Step::Complete => self.byte(1),
            Step::Read(fetch) => {
                self.byte(2);
                self.fetch(fetch);
            }
            Step::Store(fetch) => {
                self.byte(3);
                self.fetch(fetch);
            }
            Step::Write { name, body } => {
                self.byte(4);
                self.text(name);
                self.bytes(body);
            }
            Step::Delete(name) => {
                self.byte(5);
                self.text(name);
            }
            Step::Stop(error) => {
                self.byte(6);
                self.stop(error);
            }
        }
    }

    fn fetch(&mut self, fetch: &Fetch) {
        self.text(&fetch.name);
        self.text(&fetch.from.path);
        self.maybe(fetch.from.range, |to, (first, last)| {
            to.size(first);
            to.size(last);
        });
        // The order of `News.Fetch.Reason` in Kotlin.
        self.byte(match fetch.purpose {
            Purpose::Manifest => 0,
            Purpose::Media => 1,
            Purpose::Key => 2,
            Purpose::Subtitles => 3,
            Purpose::Preview => 4,
        });
    }

    fn stop(&mut self, error: &Error) {
        self.flag(matches!(error, Error::Source(_)));
        match error {
            Error::Source(error) => failure(self, error),
            // Kotlin has the same names.
            _ => self.text(error.code()),
        }
    }
}
