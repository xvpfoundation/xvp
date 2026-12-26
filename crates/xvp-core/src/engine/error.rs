//! Why a session ended, in words that every platform shares.

use std::{fmt, time::Duration};

/// The session cannot go on. No variant holds an address or a credential.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The source cannot be reached, or the connection was lost.
    Network,
    /// The server refused a request with this HTTP status.
    Http(u16),
    /// The same, and it asked to be left alone for a while.
    Busy {
        /// The HTTP status.
        status: u16,
        /// How long to wait before opening the source again.
        wait: Duration,
    },
    /// The application does not allow an address that the source needs.
    Refused,
    /// The source took too long to answer.
    Timeout,
    /// The source needs something that is missing here.
    Unsupported(Missing),
    /// The manifest or the media is damaged or incomplete.
    Media(&'static str),
}

/// What a source needs and does not get.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Missing {
    /// A decoder for any of these MIME types. They are all that one track has.
    Decoder(Vec<String>),
    /// A quality below the bitrate limit of the application.
    Quality,
    /// A kind of stream that the engine does not play.
    Feature(&'static str),
}

impl Error {
    /// A stable name for an application to act on. Messages can change.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Network | Self::Refused => "network",
            Self::Http(_) | Self::Busy { .. } => "http",
            Self::Timeout => "timeout",
            Self::Unsupported(_) => "unsupported",
            Self::Media(_) => "media",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network => f.write_str("The source cannot be reached."),
            Self::Http(status) => write!(f, "The server refused a request with status {status}."),
            Self::Busy { .. } => f.write_str("The server asked to try again later."),
            Self::Refused => f.write_str("The source needs an address that is not allowed."),
            Self::Timeout => f.write_str("The source took too long to answer."),
            Self::Unsupported(Missing::Decoder(formats)) => {
                let (last, others) = formats.split_last().ok_or(fmt::Error)?;
                f.write_str("This device cannot decode ")?;
                if !others.is_empty() {
                    write!(f, "{} or ", others.join(", "))?;
                }
                write!(f, "{last}.")
            }
            Self::Unsupported(Missing::Quality) => {
                f.write_str("Every quality of this source is above the bitrate limit.")
            }
            Self::Unsupported(Missing::Feature(name)) => write!(f, "XVP cannot play {name}."),
            Self::Media(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_decoder_is_named_as_a_person_would() {
        for (count, expected) in [(1, "a"), (2, "a or b"), (3, "a, b or c")] {
            let formats = ["a", "b", "c"].map(str::to_owned)[..count].to_vec();
            let error = Error::Unsupported(Missing::Decoder(formats));
            let expected = format!("This device cannot decode {expected}.");
            assert_eq!(error.to_string(), expected);
        }
    }
}
