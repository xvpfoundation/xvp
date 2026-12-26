//! Decodes pictures with FFmpeg.

use super::{
    decoder::{Decoder, Error, blank},
    library::Library,
};
use std::{borrow::Cow, collections::VecDeque, sync::Arc, thread};
use xvp_core::file::Track;
use xvp_picture::Picture;

/// A decoder for pictures.
pub struct Pictures {
    decoder: Decoder,
    made: VecDeque<Drawn>,
    /// The last pictures. Once nobody looks at one any more, the next picture takes its
    /// memory.
    old: Vec<Arc<Picture>>,
    codec: &'static str,
}

/// A decoded picture, and how to show it.
#[derive(Clone, Debug)]
pub struct Drawn {
    /// The time of its packet.
    pub time: i64,
    pub picture: Arc<Picture>,
    /// The shape of a pixel, or zeros if nobody knows.
    pub aspect: (u32, u32),
    /// Primaries, transfer, matrix, and whether the samples use their full range.
    pub colors: [u16; 4],
}

/// More than somebody holds at the same time: some wait, and one is on the screen.
const MAX_OLD: usize = 12;
/// So many mistakes can be in one packet. After that, nothing good comes any more.
const MAX_DAMAGE: usize = 64;

impl Pictures {
    /// Open a decoder for a track.
    pub fn open(library: Library, track: &Track) -> Result<Self, Error> {
        // Each thread holds back a picture and needs memory for it, except those of AV1.
        let most = if track.codec == "av1" { 8 } else { 4 };
        let threads = thread::available_parallelism().map_or(1, |count| count.get().min(most));
        Ok(Self {
            decoder: Decoder::new(library, track, threads as i32)?,
            made: VecDeque::new(),
            old: Vec::new(),
            codec: track.codec,
        })
    }

    /// Decode a packet. The pictures come out of [`Self::next`], some of them later.
    pub fn decode(&mut self, bytes: &[u8], time: i64, is_key: bool) -> Result<(), Error> {
        let bytes = headed(self.codec, bytes);
        let sent = self.decoder.send(&bytes, time, is_key);
        if sent != Err(Error::Unsupported) {
            self.take()?;
        }
        sent
    }

    /// No packet follows for now, so everything comes out.
    pub fn finish(&mut self) {
        // Whoever cannot do that has nothing left.
        let _ = self.decoder.finish().and_then(|()| self.take());
    }

    /// Forget everything.
    pub fn forget(&mut self) {
        self.made.clear();
        self.decoder.forget();
    }

    /// The next picture.
    pub fn next(&mut self) -> Option<Drawn> {
        self.made.pop_front()
    }

    fn take(&mut self) -> Result<(), Error> {
        let mut damage = 0;
        loop {
            let shape = match self.decoder.picture() {
                Ok(Some(shape)) => shape,
                Ok(None) => return Ok(()),
                Err(Error::Damaged) if damage < MAX_DAMAGE => {
                    damage += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut picture = self.canvas(shape.width, shape.height);
            self.decoder.paint(&mut picture)?;
            let Some(time) = shape.time else {
                continue;
            };
            even(&mut picture);
            let picture = Arc::new(picture);
            self.old.push(picture.clone());
            self.made.push_back(Drawn {
                time,
                picture,
                aspect: shape.aspect,
                colors: shape.colors,
            });
        }
    }

    /// Something to paint on.
    fn canvas(&mut self, width: usize, height: usize) -> Picture {
        let is_other = |old: &Picture| (old.width, old.height) != (width, height);
        self.old.retain(|old| !is_other(old));
        let free = self.old.iter().position(|old| Arc::strong_count(old) == 1);
        let free = free.and_then(|at| Arc::into_inner(self.old.remove(at)));
        if self.old.len() > MAX_OLD {
            self.old.remove(0);
        }
        free.unwrap_or_else(|| blank(width, height))
    }
}

/// A picture as its decoder wants it. Matroska leaves out how ProRes begins: with the size of
/// the picture and a mark.
fn headed<'a>(codec: &str, bytes: &'a [u8]) -> Cow<'a, [u8]> {
    const MARK: &[u8; 4] = b"icpf";
    if codec != "prores" || bytes.get(4..8) == Some(MARK) {
        return bytes.into();
    }
    let size = u32::try_from(bytes.len() + 8).unwrap_or(0);
    [&size.to_be_bytes(), MARK, bytes].concat().into()
}

/// A window has whole pairs of pixels. If the picture ends in the middle of one, its last
/// pixels are there twice.
fn even(picture: &mut Picture) {
    let (width, height) = (picture.width, picture.height);
    let plane = &mut picture.planes[0];
    if !width.is_multiple_of(2) {
        for line in plane.samples.chunks_exact_mut(plane.stride).take(height) {
            line[width] = line[width - 1];
        }
    }
    if !height.is_multiple_of(2) {
        let last = (height - 1) * plane.stride;
        plane
            .samples
            .copy_within(last..last + plane.stride, last + plane.stride);
    }
}
