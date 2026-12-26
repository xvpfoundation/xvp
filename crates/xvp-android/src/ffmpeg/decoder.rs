//! A decoder of FFmpeg. What it makes has the time of the packet that it came from.
#![expect(unsafe_code, reason = "calls the add-on")]

use super::{
    library::Library,
    table::{self, Table},
    track::Needs,
};
use crate::track::colors;
use std::{
    ffi::CString,
    ptr::{self, NonNull},
};
use xvp_core::file::Track;
use xvp_picture::{Picture, Plane};

/// An open decoder. It is used by one thread at a time.
pub struct Decoder {
    table: &'static Table,
    decoder: NonNull<table::Decoder>,
    /// Nothing follows, so it has to forget everything before the next packet.
    is_ended: bool,
    /// The size of a picture that is there and that nobody has painted yet.
    waiting: Option<(usize, usize)>,
}

// SAFETY: The decoder belongs to this alone. It does not remember on which thread it was made,
// and its own threads never touch what this has.
unsafe impl Send for Decoder {}

/// Why something was not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data is damaged. The next packet may be fine.
    Damaged,
    /// This decoder will not get any further.
    Unsupported,
}

/// Decoded sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// The time of its packet. None if this is more of the same one.
    pub time: Option<i64>,
    pub rate: u32,
    pub channels: u32,
    /// Where the channels belong, in the order of a WAV file. Zero if nobody knows.
    pub speakers: u64,
    /// Whether samples are numbers with a point and four bytes, or whole ones with two.
    pub is_float: bool,
}

/// How a decoded picture looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub time: Option<i64>,
    pub width: usize,
    pub height: usize,
    /// The shape of a pixel, or zeros.
    pub aspect: (u32, u32),
    /// Primaries, transfer, matrix, and whether the samples use their full range.
    pub colors: [u16; 4],
}

impl Decoder {
    /// Open a decoder for a track. It uses up to so many threads for pictures.
    pub fn new(library: Library, track: &Track, threads: i32) -> Result<Self, Error> {
        let table = library.0;
        let needs = Needs::of(track);
        let config = needs.config.as_deref().unwrap_or(&track.config);
        let codec = CString::new(track.codec).map_err(|_| Error::Unsupported)?;
        let number = |value: u32| i32::try_from(value).map_err(|_| Error::Unsupported);
        // Two stands for what nobody knows.
        let colors = colors(track).unwrap_or([2, 2, 2, 0]);
        let format = table::Format {
            codec: codec.as_ptr(),
            config: config.as_ptr(),
            bit_rate: needs.bit_rate,
            speakers: needs.speakers,
            config_size: i32::try_from(config.len()).map_err(|_| Error::Unsupported)?,
            tag: needs.tag,
            profile: needs.profile,
            level: needs.level,
            width: number(track.width)?,
            height: number(track.height)?,
            sample_rate: number(track.sample_rate)?,
            channels: number(track.channels)?,
            block: needs.block,
            frame: needs.frame,
            coded_bits: needs.coded_bits,
            raw_bits: needs.raw_bits,
            colors: colors.map(i32::from),
        };
        let mut decoder = ptr::null_mut();
        // SAFETY: The library copies everything that the format points to.
        let result = unsafe { (table.begin)(&format, threads, &mut decoder) };
        let decoder = NonNull::new(decoder).filter(|_| result == table::OK);
        Ok(Self {
            table,
            decoder: decoder.ok_or(Error::Unsupported)?,
            is_ended: false,
            waiting: None,
        })
    }

    /// Decode a packet. After that, somebody has to take everything that it has brought.
    pub fn send(&mut self, bytes: &[u8], time: i64, is_key: bool) -> Result<(), Error> {
        if self.is_ended {
            self.forget();
        }
        let size = i32::try_from(bytes.len()).map_err(|_| Error::Damaged)?;
        let key = i32::from(is_key);
        // SAFETY: There are so many bytes, and the library copies them.
        let result =
            unsafe { (self.table.send)(self.decoder.as_ptr(), bytes.as_ptr(), size, time, key) };
        done(result).map(drop)
    }

    /// No packet follows for now. What it still has comes out.
    pub fn finish(&mut self) -> Result<(), Error> {
        self.is_ended = true;
        // SAFETY: Null is how the library knows that nothing follows.
        let result = unsafe { (self.table.send)(self.decoder.as_ptr(), ptr::null(), 0, 0, 0) };
        done(result).map(drop)
    }

    /// Forget everything. The next packet has nothing to do with the last one.
    pub fn forget(&mut self) {
        self.is_ended = false;
        // SAFETY: The decoder is open.
        unsafe { (self.table.forget)(self.decoder.as_ptr()) };
    }

    /// The next sound, whose samples go behind the ones that are there already. Its channels
    /// come in the order of their places. None if it needs another packet first, or if this
    /// was all.
    pub fn sound(&mut self, samples: &mut Vec<u8>) -> Result<Option<Sound>, Error> {
        let mut sound = table::Sound::default();
        // SAFETY: The decoder is open, and the library fills in the sound.
        let result = unsafe { (self.table.sound)(self.decoder.as_ptr(), &mut sound) };
        if !done(result)? {
            return Ok(None);
        }
        let count = |value: i32| u32::try_from(value).map_err(|_| Error::Damaged);
        let (rate, channels) = (count(sound.rate)?, count(sound.channels)?);
        let is_float = sound.is_float != 0;
        let one = channels as usize * if is_float { 4 } else { 2 };
        let size = one.checked_mul(count(sound.length)? as usize);
        let size = size.ok_or(Error::Damaged)?;
        samples.reserve(size);
        let to = samples.spare_capacity_mut().as_mut_ptr().cast();
        // SAFETY: There is room for so many bytes. The library writes all of them, or says
        // that it did not.
        let result = unsafe { (self.table.samples)(self.decoder.as_ptr(), to, size as i64) };
        done(result)?;
        // SAFETY: They are there now.
        unsafe { samples.set_len(samples.len() + size) };
        Ok(Some(Sound {
            time: (sound.time != table::NO_TIME).then_some(sound.time),
            rate,
            channels,
            speakers: sound.speakers,
            is_float,
        }))
    }

    /// How the next picture looks. None if it needs another packet first, or if this was all.
    pub fn picture(&mut self) -> Result<Option<Shape>, Error> {
        let mut shape = table::Picture::default();
        // SAFETY: The decoder is open, and the library fills in the shape.
        let result = unsafe { (self.table.picture)(self.decoder.as_ptr(), &mut shape) };
        if !done(result)? {
            return Ok(None);
        }
        let side = |side: i32| usize::try_from(side).map_err(|_| Error::Damaged);
        let part = |part: i32| u32::try_from(part).unwrap_or(0);
        let [x, y] = shape.aspect.map(part);
        let (width, height) = (side(shape.width)?, side(shape.height)?);
        self.waiting = Some((width, height));
        Ok(Some(Shape {
            time: (shape.time != table::NO_TIME).then_some(shape.time),
            width,
            height,
            aspect: if x > 0 && y > 0 { (x, y) } else { (0, 0) },
            colors: shape.colors.map(|color| u16::try_from(color).unwrap_or(2)),
        }))
    }

    /// Paint the picture that [`Self::picture`] has described last. The other one has the same
    /// size and is from [`blank`].
    pub fn paint(&mut self, to: &mut Picture) -> Result<(), Error> {
        let size = (to.width, to.height);
        if self.waiting.take() != Some(size) || !has_room(to) {
            return Err(Error::Unsupported);
        }
        let mut strides = [0; 3];
        for (stride, plane) in strides.iter_mut().zip(&to.planes) {
            *stride = i32::try_from(plane.stride).map_err(|_| Error::Unsupported)?;
        }
        let planes = to.planes.each_mut().map(|plane| plane.samples.as_mut_ptr());
        // SAFETY: The picture has the size of the one that the decoder holds, and there is room
        // for all of its lines, also if whole blocks of samples are written at their ends.
        let result = unsafe {
            (self.table.planes)(self.decoder.as_ptr(), planes.as_ptr(), strides.as_ptr())
        };
        done(result).map(drop)
    }
}

/// Lines begin at multiples of this, and so much is free behind the last one. FFmpeg writes
/// whole blocks, and does not stop where a line ends.
const BLOCK: usize = 64;

/// A picture to paint over.
pub fn blank(width: usize, height: usize) -> Picture {
    let (stride, lines) = (width.next_multiple_of(BLOCK), height.next_multiple_of(2));
    let plane = |shrink: usize| Plane {
        stride: stride / shrink,
        samples: vec![128; stride / shrink * (lines / shrink) + BLOCK],
    };
    Picture {
        width,
        height,
        planes: [plane(1), plane(2), plane(2)],
    }
}

fn has_room(picture: &Picture) -> bool {
    let planes = picture.planes.iter().zip([1, 2, 2]);
    planes.into_iter().all(|(plane, shrink)| {
        let (width, lines) = (
            picture.width.div_ceil(shrink),
            picture.height.div_ceil(shrink),
        );
        let size = plane.stride.checked_mul(lines);
        let size = size.and_then(|size| size.checked_add(BLOCK));
        plane.stride >= width
            && plane.stride.is_multiple_of(BLOCK / 2)
            && size.is_some_and(|size| size <= plane.samples.len())
    })
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: Nobody uses it after this.
        unsafe { (self.table.end)(self.decoder.as_ptr()) };
    }
}

/// Whether there is something.
fn done(result: i32) -> Result<bool, Error> {
    match result {
        table::OK => Ok(true),
        table::END | table::AGAIN => Ok(false),
        table::DAMAGED => Err(Error::Damaged),
        _ => Err(Error::Unsupported),
    }
}
