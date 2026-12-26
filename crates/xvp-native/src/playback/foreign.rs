//! Files that the readers of the core do not understand, read by somebody else.
//!
//! The readers of the core say which bytes they need, and are told when those are here. One
//! like that of FFmpeg calls a function, and wants the bytes when it returns. So it gets a
//! thread of its own, where its [`Bytes`] wait for the downloads of the player.

use std::io::{self, Read, Seek};
use xvp_core::{
    file::{Chapter, Track},
    time::Time,
};

/// The bytes of a file. A call returns when they are here, which can take a while.
///
/// `seek(SeekFrom::End(0))` tells how long the file is, and fails if nobody knows that.
/// After an error, a later call can work again.
pub trait Bytes: Read + Seek + Send {}

impl<T: Read + Seek + Send> Bytes for T {}

/// Reads one file, on a thread of its own.
///
/// [`io::ErrorKind::InvalidData`] says that something in the file is damaged, and that the
/// next call goes on behind it. [`io::ErrorKind::Unsupported`] says that this is nothing
/// that the reader understands. Every other error comes from the [`Bytes`], and the reader
/// works again after the next [`Self::seek`].
pub trait Reader: Send {
    /// Find out what is in the file. This is the first call, and it comes once.
    fn open(&mut self, bytes: Box<dyn Bytes>) -> io::Result<Contents>;

    /// Give only the samples of these tracks from now on. They are positions in
    /// [`Contents::tracks`]. Before the first call, no track is wanted.
    fn select(&mut self, tracks: &[usize]);

    /// Go to the last place at or before a time where the pictures that are wanted can be
    /// decoded from, or the sound if there are none.
    fn seek(&mut self, to: Time) -> io::Result<()>;

    /// The next sample of a track that is wanted, in the order of the file. None at its end.
    fn next(&mut self) -> io::Result<Option<Sample>>;
}

/// What is in a file. All times count from the start of the presentation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    /// Every track, in the order of the file. One that nobody understands has no codec.
    pub tracks: Vec<Track>,
    /// Chapters in order.
    pub chapters: Vec<Chapter>,
    /// A field name as FFmpeg spells it, and its value.
    pub tags: Vec<(&'static str, String)>,
    /// A cover picture as JPEG or PNG.
    pub cover: Option<Vec<u8>>,
    /// Where the presentation ends. None if nobody can tell.
    pub end: Option<Time>,
}

/// An encoded picture, some encoded sound, or a subtitle.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// The position of its track in [`Contents::tracks`].
    pub track: usize,
    /// The encoded bytes. [`Track::packing`] says how to unpack them.
    pub bytes: Vec<u8>,
    /// When to present it. None if neither the file nor what came before can tell.
    pub present: Option<Time>,
    /// When to decode it, if the file says so. It never goes back within a track, except
    /// after a seek.
    pub decode: Option<Time>,
    /// How long it lasts, or zero if nobody knows.
    pub duration: Time,
    /// Whether decoding can start here.
    pub key: bool,
}
