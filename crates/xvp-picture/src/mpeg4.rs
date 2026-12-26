//! MPEG-4 Part 2 video, the format of Xvid and DivX files: ISO/IEC 14496-2, Simple and
//! Advanced Simple Profile.
//!
//! It leaves out what such files do not have: shapes other than a rectangle, still
//! sprites, layers, vectors stored apart from frequencies, and messages to the sender.
//! A stream with one of these is [`Error::Unsupported`].

mod block;
mod clock;
mod header;
mod motion;
mod order;
mod paint;
mod predict;
#[cfg(any(test, feature = "lab"))]
pub mod random;
mod tables;
#[cfg(test)]
mod tests;
mod warp;

use crate::{Colors, Error, Picture, bits::Bits, bits::Source, bits::units};
use clock::Clock;
use header::{Head, Kind, Layer};
use motion::Between;
use order::Order;
use paint::{Painter, Reference};
use std::sync::Arc;
use tables::Tables;

/// A decoded picture and when to show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The time of a packet.
    pub time: i64,
    /// The picture.
    pub picture: Arc<Picture>,
    /// Whether some of it had to be guessed, because its data is damaged.
    pub damaged: bool,
}

/// The most pictures in one packet. Files have two at most. Without a limit, a damaged
/// packet could ask for one with every few bytes.
const PACKED: usize = 4;

/// Two that others are made from, one between them, and one that is on the screen.
const MADE: usize = 4;

/// Turns packets into pictures.
#[derive(Default)]
pub struct Decoder {
    tables: Tables,
    /// The version of the standard that the stream names.
    version: u32,
    colors: Option<Colors>,
    layer: Option<Arc<Layer>>,
    /// The two last pictures that others are made from.
    older: Option<Reference>,
    newer: Option<Reference>,
    clock: Clock,
    order: Order,
    /// The last pictures, those that are shown included. Once nobody looks at one any more,
    /// the next picture takes its memory.
    made: Vec<Arc<Picture>>,
    /// Whether there are pictures between two others. A stream can say that it has none,
    /// and be wrong.
    mixed: bool,
}

/// The width and height of the pictures, and the width and height of one sample.
pub type Shape = ([usize; 2], (u32, u32));

/// The shape of the pictures. None if the data does not say, or if the stream is not one
/// that this decoder knows.
pub fn describe(config: &[u8]) -> Option<Shape> {
    examine(config).ok()?
}

/// The shape of the pictures, if the data says it. An error if this decoder cannot decode
/// the stream. No decoder is made for it.
pub fn examine(config: &[u8]) -> Result<Option<Shape>, Error> {
    let mut version = 1;
    let mut shape = None;
    for (kind, data) in units(config) {
        let mut bits = Bits::new(data);
        if kind == 0xb5 {
            version = header::version(&mut bits)?.0;
        } else if (0x20..0x30).contains(&kind) {
            let layer = Layer::read(&mut bits, version)?;
            shape = Some(([layer.width, layer.height], layer.aspect));
        }
    }
    Ok(shape)
}

/// A picture to paint over: an old one that nobody needs any more, or a new one.
fn canvas(made: &mut Vec<Arc<Picture>>, layer: &Layer) -> Picture {
    let free = made.iter().position(|old| Arc::strong_count(old) == 1);
    let old = free.and_then(|at| Arc::into_inner(made.remove(at)));
    let blank = || Picture::new(layer.width, layer.height);
    old.map_or_else(blank, |old| Picture {
        width: layer.width,
        height: layer.height,
        ..old
    })
}

impl Decoder {
    /// Read what a file says about the whole track, if it does so. A stream can also say
    /// it in its packets.
    pub fn configure(&mut self, config: &[u8]) -> Result<(), Error> {
        for (kind, data) in units(config) {
            self.header(kind, data)?;
        }
        Ok(())
    }

    fn header(&mut self, kind: u8, data: &[u8]) -> Result<(), Error> {
        let mut bits = Bits::new(data);
        match kind {
            0x20..0x30 => {
                let layer = Layer::read(&mut bits, self.version.max(1))?;
                let same = |old: &Arc<Layer>| old.size() == layer.size();
                if !self.layer.as_ref().is_some_and(same) {
                    self.forget();
                    self.made.clear();
                }
                self.clock.restart();
                self.layer = Some(Arc::new(layer));
            }
            0xb5 => {
                let (version, named) = header::version(&mut bits)?;
                self.version = version;
                // Nothing depends on the rest, so it does not have to be there.
                self.colors = header::colors(&mut bits, named).unwrap_or_default();
            }
            0xb3 => {
                let hours = bits.take(5)?;
                let minutes = bits.take(6)?;
                bits.one()?;
                let seconds = 60 * (60 * hours + minutes) + bits.take(6)?;
                self.clock.set(seconds.into());
            }
            _ => {}
        }
        Ok(())
    }

    fn forget(&mut self) {
        (self.older, self.newer) = (None, None);
    }

    /// What the stream says about its colors so far.
    pub fn colors(&self) -> Option<Colors> {
        self.colors
    }

    /// Decode a packet: one picture, or one together with those between it and the last one.
    /// They come out of [`shown`](Self::shown) once nothing before them is missing. An error
    /// only concerns this packet.
    pub fn decode(&mut self, packet: &[u8], time: i64) -> Result<(), Error> {
        self.order.begin(time);
        let mut result = Ok(());
        let mut pictures = 0;
        for (kind, data) in units(packet) {
            let done = if kind == 0xb6 {
                pictures += 1;
                if pictures > PACKED {
                    result = Err(Error::Damaged);
                    break;
                }
                self.picture(data)
            } else {
                self.header(kind, data)
            };
            result = result.and(done);
        }
        self.order.end(time);
        result
    }

    /// The next picture in the order in which they are shown.
    pub fn shown(&mut self) -> Option<Shown> {
        self.order.next()
    }

    /// There are no more packets, so nothing has to wait any longer. Packets from another
    /// place can follow, if they begin with a picture that needs no other.
    pub fn finish(&mut self) {
        self.order.finish();
        self.clock = Clock::default();
        self.forget();
    }

    fn picture(&mut self, data: &[u8]) -> Result<(), Error> {
        let layer = Arc::clone(self.layer.as_ref().ok_or(Error::Damaged)?);
        let mut bits = Bits::new(data);
        let head = Head::read(&mut bits, &layer, &self.tables)?;
        let time = self.clock.time(&layer, &head);
        if head.kind == Kind::Between {
            self.mixed = true;
            let (Some(older), Some(newer), true) = (&self.older, &self.newer, head.coded) else {
                // It belongs to pictures before the first one, or repeats the last one.
                self.order.skip();
                return Ok(());
            };
            let place = self
                .clock
                .between(older.time, time, newer.time, head.top_first);
            let old = canvas(&mut self.made, &layer);
            let around = [Some(older), Some(newer)];
            let task = self.painter(&layer, &head, around, place);
            let painted = task.paint(&mut bits, old);
            let picture = self.keep(painted.picture);
            self.order.show(picture, !painted.missing.is_empty());
            return Ok(());
        }
        if !head.coded {
            self.repeat(time);
            return Ok(());
        }

        if head.kind != Kind::Intra && self.newer.is_none() {
            self.order.release();
            self.order.skip();
            return Err(Error::Damaged);
        }
        let old = canvas(&mut self.made, &layer);
        let around = [self.newer.as_ref(), None];
        let task = self.painter(&layer, &head, around, Between::default());
        let painted = task.paint(&mut bits, old);
        let picture = self.keep(painted.picture);
        let damaged = !painted.missing.is_empty();
        self.older = self.newer.replace(Reference {
            picture: Arc::clone(&picture),
            traces: Arc::new(painted.traces),
            time,
        });
        self.order.wait(picture, damaged);
        if layer.prompt == Some(true) && !self.mixed {
            self.order.release();
        }
        Ok(())
    }

    fn keep(&mut self, picture: Picture) -> Arc<Picture> {
        let picture = Arc::new(picture);
        self.made.push(Arc::clone(&picture));
        if self.made.len() > MADE {
            self.made.remove(0);
        }
        picture
    }

    fn painter<'a>(
        &'a self,
        layer: &'a Layer,
        head: &'a Head,
        [before, after]: [Option<&'a Reference>; 2],
        time: Between,
    ) -> Painter<'a> {
        Painter {
            layer,
            head,
            tables: &self.tables,
            before,
            after,
            time,
        }
    }

    /// A picture without content. The last one stays for longer, and this one counts like a
    /// copy of it. An encoder that puts two pictures into one packet also sends an empty one
    /// after it, so that there are as many packets as pictures. Then the last one still
    /// waits, and gets the time of this packet.
    fn repeat(&mut self, time: i64) {
        self.order.release();
        self.order.skip();
        if let Some(last) = &self.newer {
            let copy = last.copy(time);
            self.older = self.newer.replace(copy);
        }
    }
}
