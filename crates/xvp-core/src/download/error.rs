//! Why a download ends, in words that every platform shares.

use crate::engine;
use std::fmt;

/// The download cannot go on. No variant holds an address or a credential.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The stream is live, so it has no end that could be stored.
    Live,
    /// The stream needs a licence, and that belongs to a player.
    Protected,
    /// The server does not say how long the film is, or gives out no parts of it.
    Length,
    /// The device has no room for the rest.
    Full,
    /// The written state is damaged, or from a version that nobody knows here.
    State,
    /// The source has the same trouble that a player would have with it.
    Source(engine::Error),
}

impl Error {
    /// A stable name for an application to act on. Messages can change.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Protected => "licence",
            Self::Length => "length",
            Self::Full => "space",
            Self::State => "state",
            Self::Source(error) => error.code(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Live => "A live stream cannot be downloaded.",
            Self::Protected => "A stream that needs a licence cannot be downloaded.",
            Self::Length => "The server does not let this film be downloaded in parts.",
            Self::Full => "There is not enough space for this download.",
            Self::State => "What was written about this download is damaged.",
            Self::Source(error) => return error.fmt(f),
        })
    }
}

impl std::error::Error for Error {}

impl From<engine::Error> for Error {
    fn from(error: engine::Error) -> Self {
        Self::Source(error)
    }
}
