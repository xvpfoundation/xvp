//! What FFmpeg reads and decodes, if the app has the add-on.
//!
//! The add-on is one more library in the app, `libxvp_ffmpeg.so`, and nothing has to be told
//! about it. This one looks for it when nothing else can play something, and then keeps it.
//! An app without it pays for that one look.
//!
//! The library is plain C, and [`table`] has its functions. Around them, [`file`] and
//! [`decoder`] are safe to use, and everything else is built on these.

pub mod absent;
mod adts;
mod decoder;
mod file;
mod library;
mod pictures;
mod reader;
mod sound;
mod table;
#[cfg(test)]
pub(crate) mod tests;
mod track;

pub use decoder::Error;
pub use library::Library;
use library::Missing;
pub use pictures::Pictures;
pub use sound::{Part, Sounds};
use std::{ffi::CStr, sync::OnceLock};
use xvp_native::playback::Reader;

const NAME: &CStr = c"libxvp_ffmpeg.so";

/// The add-on, if the app has it and it fits. The first call loads it, which can take some
/// milliseconds.
pub fn library() -> Option<Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    *LIBRARY.get_or_init(|| match Library::load(NAME) {
        Ok(library) => {
            #[cfg(target_os = "android")]
            crate::log::write(
                crate::log::Level::Debug,
                format!("FFmpeg {} is here", library.version()),
            );
            Some(library)
        }
        Err(Missing::Absent) => None,
        Err(Missing::Misfit(why)) => {
            #[cfg(target_os = "android")]
            crate::log::write(
                crate::log::Level::Warning,
                format!("The add-on with FFmpeg does not work: {why}"),
            );
            let _ = why;
            None
        }
    })
}

/// Whether the add-on is there and decodes a codec, by the name that a track has for it.
pub fn decodes(codec: &str) -> bool {
    library().is_some_and(|library| library.decodes(codec).is_some())
}

/// Whether the add-on is there and reads a format, by FFmpeg's name for it.
pub fn reads(format: &str) -> bool {
    library().is_some_and(|library| library.reads(format))
}

/// Somebody who reads files that nobody else understands, if the add-on is there.
pub fn reader() -> Option<Box<dyn Reader>> {
    Some(Box::new(reader::Scout::new(library()?)))
}
