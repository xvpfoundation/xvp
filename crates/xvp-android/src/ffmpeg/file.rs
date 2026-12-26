//! A file that FFmpeg reads.
#![expect(unsafe_code, reason = "calls the add-on")]

use super::{
    library::{Library, text},
    table::{self, Table},
};
use std::{
    ffi::{CStr, c_void},
    io::{self, ErrorKind, Seek, SeekFrom},
    mem::MaybeUninit,
    ptr::{self, NonNull},
    slice,
};
use xvp_native::{contain, playback::Bytes};

/// So many bytes have to be enough to find out what a file is. Without an end, a damaged one
/// could be read to its end before anybody hears of it.
const MAX_OPENING: u64 = 64 << 20;

/// An open file. It is used by one thread at a time.
pub struct File {
    table: &'static Table,
    reader: NonNull<table::Reader>,
    /// The reader has a pointer to it, so nobody may have a reference during a call.
    source: NonNull<Source>,
}

// SAFETY: The reader and the source belong to this alone, and neither of them remembers on
// which thread it was made.
unsafe impl Send for File {}

/// Why a file is not open, and its bytes.
pub type Unopened = (io::Error, Box<dyn Bytes>);

/// So many bytes are read at once.
const PIECE: usize = 64 << 10;

/// Where the bytes come from. The reader asks for them in the middle of a call.
struct Source {
    bytes: Box<dyn Bytes>,
    /// The last piece of them. FFmpeg goes back to what is in its own memory, so nothing may
    /// be written there before it is clear that something new has come.
    piece: Box<[u8]>,
    /// Why some did not come. Until the call is over, nobody asks for more.
    error: Option<io::Error>,
    /// How many have come so far, and how many may.
    count: u64,
    most: u64,
}

/// What is known about the whole file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// The name that FFmpeg has for the format.
    pub format: String,
    pub start: Option<i64>,
    pub length: Option<i64>,
    pub tracks: usize,
    pub chapters: usize,
}

/// What is known about a track.
pub struct Found {
    /// The numbers. The pointers are of no use here, and what they led to is below.
    pub about: table::Track,
    /// Empty if FFmpeg does not know the codec.
    pub codec: &'static str,
    pub config: Vec<u8>,
    pub language: String,
    pub title: String,
}

/// Some of the file, for one track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub track: usize,
    pub bytes: Vec<u8>,
    pub present: Option<i64>,
    pub decode: Option<i64>,
    pub length: i64,
    pub is_key: bool,
}

impl Source {
    /// The next bytes, and not more than so many.
    fn read(&mut self, size: usize) -> io::Result<&[u8]> {
        if self.count >= self.most {
            return Err(ErrorKind::Unsupported.into());
        }
        let size = size.min(self.piece.len());
        let count = self.bytes.read(&mut self.piece[..size]).map_err(plain)?;
        let count = count.min(size);
        self.count += count as u64;
        Ok(&self.piece[..count])
    }

    /// Do something with the bytes. Negative if that failed, now or before in the same call.
    fn with(&mut self, work: impl FnOnce(&mut Self) -> io::Result<i32>) -> i32 {
        if self.error.is_some() {
            return -1;
        }
        let done = contain(|| work(self));
        let done = done.unwrap_or_else(|| Err(io::Error::other("The source of the bytes broke")));
        done.unwrap_or_else(|error| {
            self.error = Some(error);
            -1
        })
    }
}

/// An error of the bytes that nobody can take for one of the file.
fn plain(error: io::Error) -> io::Error {
    match error.kind() {
        ErrorKind::InvalidData | ErrorKind::Unsupported => io::Error::other(error),
        _ => error,
    }
}

unsafe extern "C" fn read(owner: *mut c_void, to: *mut u8, size: i32) -> i32 {
    // SAFETY: This is the source of a file that is in the middle of a call, and which has no
    // reference to it.
    let source = unsafe { &mut *owner.cast::<Source>() };
    source.with(|source| {
        let bytes = source.read(usize::try_from(size).unwrap_or(0))?;
        // SAFETY: The reader has room for `size` bytes there, and these are not more. They are
        // in memory that only this side knows.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) };
        Ok(bytes.len() as i32)
    })
}

unsafe extern "C" fn seek(owner: *mut c_void, position: i64) -> i32 {
    // SAFETY: See `read`.
    let source = unsafe { &mut *owner.cast::<Source>() };
    let to = SeekFrom::Start(position.max(0).cast_unsigned());
    source.with(|source| source.bytes.seek(to).map(|_| 0).map_err(plain))
}

impl File {
    /// Find out what is in a file. Its error is [`ErrorKind::Unsupported`] if FFmpeg cannot
    /// tell, and the bytes come back with it.
    pub fn open(library: Library, mut bytes: Box<dyn Bytes>) -> Result<(Self, About), Unopened> {
        let table = library.0;
        // Not every source knows it, and some formats can do without.
        let size = bytes.seek(SeekFrom::End(0)).ok();
        if let Err(error) = bytes.seek(SeekFrom::Start(0)) {
            return Err((plain(error), bytes));
        }
        let source = NonNull::from(Box::leak(Box::new(Source {
            bytes,
            piece: vec![0; PIECE].into(),
            error: None,
            count: 0,
            most: MAX_OPENING,
        })));
        let bytes = table::Bytes {
            owner: source.as_ptr().cast(),
            read,
            seek,
            size: size.and_then(|size| i64::try_from(size).ok()).unwrap_or(-1),
        };
        let mut reader = ptr::null_mut();
        let mut about = MaybeUninit::zeroed();
        // SAFETY: The source lives until the reader is closed, or until the end of this if
        // there is none. The library copies the rest, and writes what it has found.
        let result = unsafe { (table.open)(&bytes, &mut reader, about.as_mut_ptr()) };
        let Some(reader) = NonNull::new(reader).filter(|_| result == table::OK) else {
            // SAFETY: It was leaked above, and without a reader nobody else has it.
            let source = unsafe { Box::from_raw(source.as_ptr()) };
            return Err((source.error.unwrap_or_else(|| wrong(result)), source.bytes));
        };
        let mut file = Self {
            table,
            reader,
            source,
        };
        // Some formats go on although no more bytes came.
        if let Err(error) = file.finish(result) {
            return Err((error, file.close()));
        }
        file.source().most = u64::MAX;
        // SAFETY: Zeros are fine for all of it, and the library has filled it in.
        let about: table::File = unsafe { about.assume_init() };
        let about = About {
            // SAFETY: The library says that this is a constant text.
            format: unsafe { text(about.format) }.unwrap_or_default(),
            start: known(about.start),
            length: known(about.length),
            tracks: usize::try_from(about.tracks).unwrap_or(0),
            chapters: usize::try_from(about.chapters).unwrap_or(0),
        };
        Ok((file, about))
    }

    /// Close it and give the bytes back.
    pub fn close(mut self) -> Box<dyn Bytes> {
        std::mem::replace(&mut self.source().bytes, Box::new(io::empty()))
    }

    fn source(&mut self) -> &mut Source {
        // SAFETY: It lives as long as this, and no call of the reader is on its way.
        unsafe { self.source.as_mut() }
    }

    /// How many bytes have come so far.
    pub fn count(&mut self) -> u64 {
        self.source().count
    }

    /// What a call has brought: true if there is something, and false if there is not.
    fn finish(&mut self, result: i32) -> io::Result<bool> {
        // This is what is really wrong, whatever the format makes of it.
        if let Some(error) = self.source().error.take() {
            return Err(error);
        }
        match result {
            table::OK => Ok(true),
            table::END => Ok(false),
            _ => Err(wrong(result)),
        }
    }

    /// What is known about a track.
    pub fn track(&mut self, index: usize) -> Option<Found> {
        let index = i32::try_from(index).ok()?;
        let mut track = MaybeUninit::zeroed();
        // SAFETY: The reader is open, and the library fills in the track.
        let result = unsafe { (self.table.track)(self.reader.as_ptr(), index, track.as_mut_ptr()) };
        self.finish(result).ok()?;
        // SAFETY: Zeros are fine for all of it.
        let about: table::Track = unsafe { track.assume_init() };
        let format = &about.format;
        let codec = NonNull::new(format.codec.cast_mut());
        // SAFETY: The library says that the name of a codec stays, and it is never unloaded.
        let codec = codec.map(|codec| unsafe { CStr::from_ptr::<'static>(codec.as_ptr()) });
        let size = usize::try_from(format.config_size).unwrap_or(0);
        // SAFETY: They belong to the reader, which is open and does nothing in the meantime.
        let config = unsafe { copy(format.config, size) };
        // SAFETY: The same is true for these texts.
        let [language, title] = [about.language, about.title].map(|name| unsafe { text(name) });
        Some(Found {
            about,
            codec: codec.and_then(|codec| codec.to_str().ok()).unwrap_or(""),
            config,
            language: language.unwrap_or_default(),
            title: title.unwrap_or_default(),
        })
    }

    /// The start, the end and the title of a chapter.
    pub fn chapter(&mut self, index: usize) -> Option<(i64, i64, String)> {
        let index = i32::try_from(index).ok()?;
        let mut chapter = table::Chapter {
            start: 0,
            end: 0,
            title: ptr::null(),
        };
        // SAFETY: The reader is open, and the library fills in the chapter.
        let result = unsafe { (self.table.chapter)(self.reader.as_ptr(), index, &mut chapter) };
        self.finish(result).ok()?;
        // SAFETY: It belongs to the reader, which is open.
        let title = unsafe { text(chapter.title) }.unwrap_or_default();
        Some((known(chapter.start)?, known(chapter.end)?, title))
    }

    /// The tags of the file, or of one of its tracks.
    pub fn tags(&mut self, track: Option<usize>) -> Vec<(String, String)> {
        /// Nobody shows more than a few.
        const MANY: usize = 256;
        let track = track.map_or(Some(-1), |track| i32::try_from(track).ok());
        let mut tag = table::Tag {
            place: ptr::null(),
            key: ptr::null(),
            value: ptr::null(),
        };
        let mut tags = Vec::new();
        while let Some(track) = track
            && tags.len() < MANY
        {
            // SAFETY: The reader is open. The place is the one of the last tag, and nothing
            // has happened to the reader since.
            let result = unsafe { (self.table.tag)(self.reader.as_ptr(), track, &mut tag) };
            if !self.finish(result).unwrap_or(false) {
                break;
            }
            // SAFETY: They belong to the reader, which is open.
            let texts = [tag.key, tag.value].map(|one| unsafe { text(one) });
            let [key, value] = texts.map(Option::unwrap_or_default);
            tags.push((key, value));
        }
        tags
    }

    /// The picture that a track has for the whole file.
    pub fn cover(&mut self, track: usize) -> Option<Vec<u8>> {
        let track = i32::try_from(track).ok()?;
        let (mut bytes, mut size) = (ptr::null(), 0);
        // SAFETY: The reader is open, and the library says where the picture is.
        let result =
            unsafe { (self.table.cover)(self.reader.as_ptr(), track, &mut bytes, &mut size) };
        self.finish(result).ok().filter(|is_there| *is_there)?;
        // SAFETY: It belongs to the reader, which is open.
        Some(unsafe { copy(bytes, usize::try_from(size).ok()?) })
    }

    /// Say for every track whether somebody wants to have it.
    pub fn select(&mut self, wanted: &[bool]) {
        let wanted: Vec<_> = wanted.iter().map(|wanted| u8::from(*wanted)).collect();
        let count = i32::try_from(wanted.len()).unwrap_or(0);
        // SAFETY: The reader is open, and there is one byte for each track.
        unsafe { (self.table.select)(self.reader.as_ptr(), wanted.as_ptr(), count) };
    }

    /// The next packet, whichever track it belongs to. None at the end of the file.
    pub fn next(&mut self) -> io::Result<Option<Packet>> {
        let mut packet = MaybeUninit::zeroed();
        // SAFETY: The reader is open, and the library fills in the packet.
        let result = unsafe { (self.table.next)(self.reader.as_ptr(), packet.as_mut_ptr()) };
        if !self.finish(result)? {
            return Ok(None);
        }
        // SAFETY: Zeros are fine for all of it.
        let packet: table::Packet = unsafe { packet.assume_init() };
        let damaged = || io::Error::from(ErrorKind::InvalidData);
        let size = usize::try_from(packet.size).map_err(|_| damaged())?;
        Ok(Some(Packet {
            track: usize::try_from(packet.track).map_err(|_| damaged())?,
            // SAFETY: The bytes are good until the next call.
            bytes: unsafe { copy(packet.bytes, size) },
            present: known(packet.present),
            decode: known(packet.decode),
            length: packet.length.max(0),
            is_key: packet.is_key != 0,
        }))
    }

    /// Go to a time of a track, or to a place before it. That is as good as the index of
    /// the file. [`ErrorKind::Unsupported`] if the format cannot do it.
    pub fn seek(&mut self, track: usize, time: i64) -> io::Result<()> {
        let track = i32::try_from(track).map_err(|_| ErrorKind::Unsupported)?;
        // SAFETY: The reader is open.
        let result = unsafe { (self.table.seek)(self.reader.as_ptr(), track, time) };
        self.finish(result).map(drop)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: Nobody uses the reader after this, and it needs its source until then. After
        // that, nobody else has a pointer to the source, which was leaked in `open`.
        unsafe {
            (self.table.close)(self.reader.as_ptr());
            drop(Box::from_raw(self.source.as_ptr()));
        }
    }
}

fn known(time: i64) -> Option<i64> {
    (time != table::NO_TIME).then_some(time)
}

fn wrong(result: i32) -> io::Error {
    match result {
        table::DAMAGED => ErrorKind::InvalidData.into(),
        table::UNSUPPORTED => ErrorKind::Unsupported.into(),
        // Everything has a limit, and only a damaged file wants more than that.
        table::NO_MEMORY => ErrorKind::InvalidData.into(),
        table::NO_BYTES => io::Error::other("The bytes did not come"),
        other => io::Error::other(format!("FFmpeg says {other}")),
    }
}

/// A copy of some bytes.
///
/// # Safety
/// There are so many of them, unless it is null.
unsafe fn copy(bytes: *const u8, size: usize) -> Vec<u8> {
    if bytes.is_null() {
        return Vec::new();
    }
    // SAFETY: The caller vouches for it.
    unsafe { slice::from_raw_parts(bytes, size) }.to_vec()
}
