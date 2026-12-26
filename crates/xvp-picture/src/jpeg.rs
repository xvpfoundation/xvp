//! JPEG pictures, as films of cameras and old AVI files have them in a row: ITU-T T.81 with the
//! notes of JFIF, Adobe and the AVI format.
//!
//! It decodes everything with 8 bits and Huffman codes: baseline, extended and progressive, in
//! gray, in brightness with two colors, and in red, green and blue. Four components, 12 bits,
//! arithmetic codes, and pictures without a loss or in layers are [`Error::Unsupported`].
//!
//! Every picture stands for itself. Only tables stay from one to the next, because some films
//! have them once or leave them out.

mod bits;
mod codes;
mod draft;
mod header;
mod paint;
#[cfg(any(test, feature = "lab"))]
pub mod random;
mod scan;
mod tables;
#[cfg(test)]
mod tests;
mod transform;

pub use crate::mpeg4::{Shape, Shown};

use crate::{Colors, Error, Picture};
use bits::Bits;
use draft::{Draft, Room};
use header::{Frame, Scan, segment};
use std::collections::VecDeque;
use std::sync::Arc;
use tables::Tables;

/// So many pictures are remembered, to paint over them once nobody looks at them any more. A
/// player decodes some ahead.
const MADE: usize = 8;

/// Turns packets into pictures.
#[derive(Default)]
pub struct Decoder {
    tables: Tables,
    /// Whether the last picture leaves out the darkest and the brightest values.
    is_limited: bool,
    /// The last picture of each field, or only the first of them. What is missing from the next
    /// one comes from there.
    last: [Option<Arc<Picture>>; 2],
    room: Room,
    made: Vec<Arc<Picture>>,
    out: VecDeque<Shown>,
}

/// A decoded picture of a packet, which can be one of two fields.
struct Image {
    frame: Frame,
    picture: Arc<Picture>,
    is_damaged: bool,
    /// Which lines of the whole picture it has, if it says so.
    field: Option<usize>,
    /// Whether its lines go from the bottom to the top.
    is_flipped: bool,
}

/// The shape of the pictures. None if the data does not say, or if they are not ones that this
/// decoder knows.
pub fn describe(data: &[u8]) -> Option<Shape> {
    examine(data).ok()?
}

/// The shape of the pictures, if the data says it: a packet, or only the segment with the size.
/// An error if this decoder cannot decode them. Samples are square here. Films that have others
/// say so in their container.
pub fn examine(data: &[u8]) -> Result<Option<Shape>, Error> {
    let Some((first, at)) = Frame::find(data, 0)? else {
        return Ok(None);
    };
    rgb(&first, note_before(data, at))?;
    // The second one would be the other field.
    let second = Frame::find(data, at).ok().flatten();
    let is_woven = second.is_some_and(|(second, _)| second.is_like(&first));
    let height = first.height * (1 + usize::from(is_woven));
    Ok(Some(([first.width, height], (1, 1))))
}

/// What a note of Adobe says about the components, if there is one before a place.
fn note_before(data: &[u8], end: usize) -> Option<bool> {
    let mut at = 0;
    while let Some(found) = segment(data, at).filter(|found| found.end < end) {
        at = found.end;
        if found.name == 0xee
            && let Some(is_rgb) = header::is_rgb(found.body)
        {
            return Some(is_rgb);
        }
    }
    None
}

/// Whether a picture is red, green and blue, by a note of Adobe or by the names of its
/// components. An error if that is not simple.
fn rgb(frame: &Frame, note: Option<bool>) -> Result<bool, Error> {
    let [one, two, three] = &frame.parts[..] else {
        return Ok(false);
    };
    let is_rgb = note.unwrap_or([one.name, two.name, three.name] == *b"RGB");
    if is_rgb && (one.often != two.often || two.often != three.often) {
        return Err(Error::Unsupported);
    }
    Ok(is_rgb)
}

/// A picture to paint over: an old one that nobody needs any more, or a new one.
fn canvas(made: &mut Vec<Arc<Picture>>, width: usize, height: usize) -> Picture {
    let blank = || Picture::new(width, height);
    let room = |picture: &Picture| {
        let round = |side: usize| side.next_multiple_of(16);
        (round(picture.width), round(picture.height)) == (round(width), round(height))
    };
    let is_free = |old: &Arc<Picture>| Arc::strong_count(old) == 1;
    let free = made.iter().position(|old| is_free(old) && room(old));
    let old = free.and_then(|at| Arc::into_inner(made.remove(at)));
    old.map_or_else(blank, |old| Picture {
        width,
        height,
        ..old
    })
}

impl Decoder {
    /// Read what a file says about the whole track, if it does so: tables that all pictures
    /// share. Without them, the usual ones count.
    pub fn configure(&mut self, config: &[u8]) -> Result<(), Error> {
        self.tables = Tables::default();
        self.is_limited = false;
        let mut at = 0;
        let mut result = Ok(());
        while let Some(found) = segment(config, at) {
            at = found.end;
            result = result.and(match found.name {
                0xdb => header::read_steps(found.body, &mut self.tables),
                0xc4 => header::read_codes(found.body, &mut self.tables),
                name if Frame::is_here(name) => Frame::read(name, found.body).map(drop),
                _ => Ok(()),
            });
        }
        result
    }

    /// What the pictures say about their colors. JFIF uses all values and the matrix of ITU-R
    /// BT.601, and says nothing about the rest.
    pub fn colors(&self) -> Option<Colors> {
        Some(Colors {
            full: !self.is_limited,
            names: Some([2, 2, 5]),
        })
    }

    /// Decode a packet: one picture, or the two fields of one. It comes out of
    /// [`shown`](Self::shown) at once. An error only concerns this packet.
    pub fn decode(&mut self, packet: &[u8], time: i64) -> Result<(), Error> {
        if packet.is_empty() {
            // Some files repeat the last picture this way.
            return Ok(());
        }
        let mut at = 0;
        let first = self.image(packet, &mut at, None)?;
        let next = Frame::find(packet, at).ok().flatten();
        let is_field = next.is_some_and(|(frame, _)| frame.is_like(&first.frame));
        let second = is_field.then(|| self.image(packet, &mut at, Some(&first)));
        let second = second.and_then(Result::ok);
        // A film does not change between the two kinds, so a field is missing.
        let was_woven = self.last[1].as_ref().is_some_and(|last| {
            (last.width, last.height) == (first.picture.width, first.picture.height)
        });
        let mut is_damaged = first.is_damaged;
        let is_flipped = first.is_flipped;
        let picture = if !is_field && !was_woven {
            self.last = [Some(first.picture.clone()), None];
            first.picture
        } else {
            is_damaged |= second.as_ref().is_none_or(|second| second.is_damaged);
            let field = second.as_ref().and_then(|second| second.field);
            // The odd lines come first, unless one of the two says something else.
            let top = first.field.or(field.map(|field| 1 - field)).unwrap_or(0) % 2;
            let other = match second {
                Some(second) => second.picture,
                None => self.last[1 - top].clone().unwrap_or(first.picture.clone()),
            };
            let mut fields = [first.picture, other];
            fields.rotate_left(top);
            let (width, height) = (fields[0].width, fields[0].height);
            let whole = canvas(&mut self.made, width, 2 * height);
            let whole = paint::weave([&fields[0], &fields[1]], whole);
            self.last = fields.map(Some);
            self.keep(whole)
        };
        let picture = if is_flipped {
            let whole = canvas(&mut self.made, picture.width, picture.height);
            self.keep(paint::flip(&picture, whole))
        } else {
            picture
        };
        self.out.push_back(Shown {
            time,
            picture,
            damaged: is_damaged,
        });
        Ok(())
    }

    /// The next picture.
    pub fn shown(&mut self) -> Option<Shown> {
        self.out.pop_front()
    }

    /// There are no more packets. Packets from another place can follow.
    pub fn finish(&mut self) {
        self.last = [None, None];
    }

    fn keep(&mut self, picture: Picture) -> Arc<Picture> {
        let picture = Arc::new(picture);
        self.made.push(Arc::clone(&picture));
        if self.made.len() > MADE {
            self.made.remove(0);
        }
        picture
    }

    /// Decode the next picture of a packet and go behind it. The second one has to be like the
    /// first.
    fn image(
        &mut self,
        data: &[u8],
        at: &mut usize,
        first: Option<&Image>,
    ) -> Result<Image, Error> {
        let mut draft: Option<Draft> = None;
        // Other than tables, these only count for this picture.
        let (mut interval, mut field, mut note) = (0, None, None);
        let (mut is_limited, mut is_flipped, mut is_damaged) = (false, false, false);
        while let Some(found) = segment(data, *at) {
            if found.name == 0xd8 && draft.is_some() {
                // The next one begins, though this one did not end.
                break;
            }
            *at = found.end;
            let result = match found.name {
                0xd9 if draft.is_some() => break,
                0xdb => header::read_steps(found.body, &mut self.tables),
                0xc4 => header::read_codes(found.body, &mut self.tables),
                0xdd => header::read_interval(found.body).map(|units| interval = units),
                0xe0 => {
                    field = field.or(header::field(found.body));
                    Ok(())
                }
                0xee => {
                    note = note.or(header::is_rgb(found.body));
                    Ok(())
                }
                0xfe => {
                    is_limited |= found.body.starts_with(b"CS=ITU601");
                    is_flipped |= header::is_flipped(found.body);
                    Ok(())
                }
                0xda => match &mut draft {
                    Some(draft) => Scan::read(found.body, draft.frame()).and_then(|scan| {
                        let mut bits = Bits::new(data, *at);
                        let result = draft.scan(&mut bits, &scan, &self.tables, interval);
                        *at = bits.place();
                        result
                    }),
                    None => Err(Error::Damaged),
                },
                name if Frame::is_here(name) && draft.is_none() => {
                    let mut frame = Frame::read(name, found.body)?;
                    frame.complete(data, *at)?;
                    let is_rgb = rgb(&frame, note)?;
                    // Nothing is shorter than a bit for each block.
                    if frame.blocks() / 8 > data.len() - *at {
                        return Err(Error::Damaged);
                    }
                    let picture = canvas(&mut self.made, frame.width, frame.height);
                    let room = std::mem::take(&mut self.room);
                    draft = Some(Draft::new(frame, is_rgb, picture, room));
                    Ok(())
                }
                name if Frame::is_here(name) => Err(Error::Damaged),
                _ => Ok(()),
            };
            is_damaged |= result.is_err();
        }
        let draft = draft.ok_or(Error::Damaged)?;
        let frame = draft.frame().clone();
        // The second field has the other lines, if it says nothing.
        let other = first.map(|first| 1 - first.field.unwrap_or(0));
        let last = &self.last[field.or(other).unwrap_or(0)];
        let last = last.as_ref().or(self.last[0].as_ref()).cloned();
        let (picture, has_holes, room) = draft.finish(last.as_deref());
        self.room = room;
        self.is_limited = is_limited;
        Ok(Image {
            frame,
            picture: self.keep(picture),
            is_damaged: is_damaged || has_holes,
            field,
            is_flipped,
        })
    }
}
