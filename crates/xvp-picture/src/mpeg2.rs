//! MPEG-1 and MPEG-2 video, as DVDs, recordings of television and old films have it: ISO/IEC
//! 11172-2, and the Main and 4:2:2 profiles of ISO/IEC 13818-2.
//!
//! Clauses without a name are those of 13818-2. Colors with twice the usual lines are made
//! smaller for whoever shows them. A stream that is scalable or has colors as wide as the
//! brightness is [`Error::Unsupported`].

mod block;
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

use crate::{Colors, Error, Picture, Plane, bits::Bits, bits::Source, bits::units};
use block::Weights;
use header::{Head, Kind, Sequence};
use order::{Order, Ready};
use paint::{Canvas, Painter};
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
    /// What its lines are like.
    pub fields: Fields,
}

/// What a picture says about its two fields. The upper one has the first line and every other
/// line after it, and the lower one has the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fields {
    /// Whether they show two moments, as a television camera takes them. Then the lines do
    /// not fit together where something moves.
    pub apart: bool,
    /// Whether the upper one is the earlier one.
    pub upper_first: bool,
    /// How long the picture stays on a television, in fields. Two is usual. Films have two and
    /// three in turn if they were stretched to more pictures a second.
    pub count: u8,
}

/// The most frames or fields in one packet. Files have one frame, or its two fields. Without a
/// limit, a damaged packet could ask for one with every few bytes.
const PACKED: usize = 4;

/// The most pictures to remember. More are in use only if somebody keeps them all.
const MADE: usize = 12;

/// Turns packets into pictures.
#[derive(Default)]
pub struct Decoder {
    tables: Tables,
    sequence: Option<Arc<Sequence>>,
    /// What the last picture was made with. A stream repeats it all the time, so this helps if
    /// a part of it gets damaged.
    last: Option<Arc<Sequence>>,
    /// The names of the colors, if the stream has some.
    names: Option<[u8; 3]>,
    /// The head of a picture of which nothing else has come yet.
    head: Option<Head>,
    /// Whether the first pictures of a group can do without the group before.
    closed: bool,
    /// The picture that is on its way.
    open: Option<Open>,
    /// The two last pictures that others are made from.
    older: Option<Arc<Picture>>,
    newer: Option<Arc<Picture>>,
    order: Order,
    /// The last pictures, those that are shown included. Once nobody looks at one any more,
    /// the next picture takes its memory.
    made: Vec<Arc<Picture>>,
    /// Whether there are pictures between two others. A stream can say that it has none,
    /// and be wrong.
    mixed: bool,
}

/// A picture on its way.
struct Open {
    sequence: Arc<Sequence>,
    head: Head,
    weights: Weights,
    fields: Fields,
    /// None if a picture is missing that this one needs.
    canvas: Option<Canvas>,
    around: [Option<Arc<Picture>>; 2],
    /// Whether it is a frame, or has got its second field.
    whole: bool,
    /// Whether that one can be made from the first field.
    second: bool,
    /// Whether it began in the packet that is being read.
    fresh: bool,
    /// Whether parts that come now belong to it.
    painting: bool,
    damaged: bool,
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
    let mut sequence: Option<Sequence> = None;
    // Everything about the stream is in front of the first picture.
    for (kind, data) in units(config).take_while(|(kind, _)| *kind != PICTURE) {
        let mut bits = Bits::new(data);
        match (kind, &mut sequence) {
            (SEQUENCE, _) => sequence = Some(Sequence::read(&mut bits)?),
            (EXTENSION, Some(sequence)) => match bits.take(4)? {
                1 => *sequence = sequence.extend(&mut bits)?,
                2 => drop(sequence.display(&mut bits)?),
                5 => return Err(Error::Unsupported),
                _ => {}
            },
            _ => {}
        }
    }
    Ok(sequence.map(|sequence| ([sequence.width, sequence.height], sequence.aspect())))
}

/// What a unit is. Those between a picture and this number are parts of one.
const PICTURE: u8 = 0;
const PARTS: std::ops::RangeInclusive<u8> = 1..=0xaf;
const SEQUENCE: u8 = 0xb3;
const EXTENSION: u8 = 0xb5;
const GROUP: u8 = 0xb8;

/// Samples from one line to the next, and how many lines there are, for brightness and
/// colors.
fn layout(sequence: &Sequence) -> [(usize, usize); 2] {
    let (across, down) = sequence.size();
    let tall = if sequence.tall { 16 } else { 8 };
    [(16 * across, 16 * down), (8 * across, tall * down)]
}

fn fits(picture: &Picture, layout: [(usize, usize); 2]) -> bool {
    let planes = picture.planes[..2].iter().zip(layout);
    let mut same = planes.map(|(plane, (stride, lines))| {
        plane.stride == stride && plane.samples.len() == stride * lines
    });
    same.all(|same| same)
}

/// A picture to paint over: an old one that nobody needs any more, or a new one.
fn canvas(made: &mut Vec<Arc<Picture>>, sequence: &Sequence) -> Picture {
    let layout = layout(sequence);
    made.retain(|old| fits(old, layout));
    let free = made.iter().position(|old| Arc::strong_count(old) == 1);
    let old = free.and_then(|at| Arc::into_inner(made.remove(at)));
    let blank = || {
        let [brightness, color] = layout.map(|(stride, lines)| Plane {
            stride,
            samples: vec![128; stride * lines],
        });
        [brightness, color.clone(), color]
    };
    Picture {
        width: sequence.width,
        height: sequence.height,
        planes: old.map_or_else(blank, |old| old.planes),
    }
}

/// The same picture with half of the lines of its colors. If the two fields show two moments,
/// each keeps its own.
fn halved(picture: &Picture, apart: bool) -> Picture {
    let color = |plane: &Plane| {
        let stride = plane.stride;
        let mut samples = Vec::with_capacity(plane.samples.len() / 2);
        let line = |at: usize| plane.samples.get(at * stride..).unwrap_or_default();
        for at in 0..plane.samples.len() / stride.max(1) / 2 {
            let (first, second) = if apart {
                (at / 2 * 4 + at % 2, at / 2 * 4 + at % 2 + 2)
            } else {
                (2 * at, 2 * at + 1)
            };
            let both = line(first).iter().zip(line(second)).take(stride);
            samples.extend(both.map(|(a, b)| a.midpoint(*b) + ((a ^ b) & 1)));
        }
        Plane { stride, samples }
    };
    let [brightness, blue, red] = &picture.planes;
    Picture {
        planes: [brightness.clone(), color(blue), color(red)],
        ..*picture
    }
}

impl Open {
    /// Whether a picture is the second field of this one. In another packet it needs the same
    /// number: clause 6.3.9. Otherwise, after a lost field, all others would find a wrong one.
    fn wants(&self, sequence: &Sequence, head: &Head) -> bool {
        let is_between = |head: &Head| head.kind == Kind::Between;
        !self.whole
            && (self.fresh || head.number == self.head.number)
            && head.lower == self.head.lower.map(|lower| !lower)
            && is_between(head) == is_between(&self.head)
            && layout(sequence) == layout(&self.sequence)
    }
}

impl Decoder {
    /// Read what a file says about the whole track, if it does so. A stream can also say
    /// it in its packets.
    pub fn configure(&mut self, config: &[u8]) -> Result<(), Error> {
        self.last = None;
        for (kind, data) in units(config) {
            self.header(kind, data)?;
        }
        Ok(())
    }

    fn header(&mut self, kind: u8, data: &[u8]) -> Result<(), Error> {
        let mut bits = Bits::new(data);
        match kind {
            SEQUENCE => {
                self.close();
                let sequence = Sequence::read(&mut bits)?;
                self.names = None;
                self.sequence = Some(Arc::new(sequence));
            }
            GROUP => {
                self.close();
                let (closed, broken) = header::group(&mut bits)?;
                self.closed = closed;
                if broken && !closed {
                    // Something else was before it when these pictures were made.
                    self.forget();
                }
            }
            PICTURE => {
                self.pause();
                self.head = None;
                self.head = Some(Head::read(&mut bits)?);
            }
            EXTENSION => match self.extension(&mut bits) {
                // A stream that was fine so far does not become another one. This is damage.
                Err(Error::Unsupported) if self.last.is_some() => return Err(Error::Damaged),
                Err(Error::Unsupported) => {
                    self.sequence = None;
                    return Err(Error::Unsupported);
                }
                done => done?,
            },
            _ => {}
        }
        Ok(())
    }

    /// What MPEG-2 adds to the header before it.
    fn extension(&mut self, bits: &mut Bits) -> Result<(), Error> {
        let kind = bits.take(4)?;
        let Some(sequence) = &mut self.sequence else {
            return Ok(());
        };
        match (kind, &mut self.head) {
            (1, None) => *sequence = Arc::new(sequence.extend(bits)?),
            (2, None) => self.names = Arc::make_mut(sequence).display(bits)?,
            // Numbers for the frequencies hold until the next head of the stream.
            (3, _) => Arc::make_mut(sequence).read_matrices(bits, true)?,
            (5, None) => return Err(Error::Unsupported),
            (8, Some(head)) => {
                let done = head.extend(bits);
                if done.is_err() {
                    self.head = None;
                }
                done?;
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
        self.names.map(|names| Colors {
            full: false,
            names: Some(names),
        })
    }

    /// Decode a packet: one picture, or one of its two fields. Pictures come out of
    /// [`shown`](Self::shown) once nothing before them is missing. An error only concerns
    /// this packet.
    pub fn decode(&mut self, packet: &[u8], time: i64) -> Result<(), Error> {
        self.order.begin(time);
        let mut result = Ok(());
        let mut pictures = 0;
        for (kind, data) in units(packet) {
            let done = if PARTS.contains(&kind) {
                self.part(kind, data)
            } else {
                pictures += usize::from(kind == PICTURE);
                if pictures > PACKED {
                    result = Err(Error::Damaged);
                    break;
                }
                self.header(kind, data)
            };
            result = result.and(done);
        }
        self.head = None;
        self.pause();
        match &mut self.open {
            Some(open) if open.whole => self.close(),
            Some(open) => open.fresh = false,
            None => {}
        }
        self.order.end(time, self.open.is_some());
        result
    }

    /// The next picture in the order in which they are shown.
    pub fn shown(&mut self) -> Option<Shown> {
        self.order.next()
    }

    /// There are no more packets, so nothing has to wait any longer. Packets from another
    /// place can follow, if they begin with a picture that needs no other.
    pub fn finish(&mut self) {
        self.close();
        self.order.finish();
        self.forget();
        self.head = None;
        self.closed = false;
    }

    /// What comes now does not belong to the picture that is on its way.
    fn pause(&mut self) {
        if let Some(open) = &mut self.open {
            open.painting = false;
        }
    }

    /// A part of a picture: one row of macroblocks, or less.
    fn part(&mut self, row: u8, data: &[u8]) -> Result<(), Error> {
        if let Some(head) = self.head.take() {
            self.begin(head)?;
        }
        // Without a picture, somebody has been told already.
        let Some(open) = self.open.as_mut().filter(|open| open.painting) else {
            return Ok(());
        };
        let Some(mut canvas) = open.canvas.take() else {
            return Ok(());
        };
        let mut bits = Bits::new(data);
        let mut row = usize::from(row) - 1;
        let mut done = Ok(());
        // Such a picture has more rows than there are numbers for parts: clause 6.2.4.
        if open.sequence.height > 2800 && !open.sequence.old {
            match bits.take(3) {
                Ok(more) => row += 128 * more as usize,
                Err(error) => done = Err(error),
            }
        }
        let task = open.painter(&self.tables);
        done = done.and_then(|()| task.slice(&mut bits, row, &mut canvas));
        // What is missing will show another picture.
        open.damaged |= done.is_err();
        open.canvas = Some(canvas);
        Ok(())
    }

    /// The first part of a picture is here. Where it is painted depends on its head.
    fn begin(&mut self, head: Head) -> Result<(), Error> {
        if let (Some(sequence), Some(last)) = (&self.sequence, &self.last)
            && sequence.old
            && head.extended
        {
            // The extension got lost.
            self.sequence = sequence.like(last).map(Arc::new);
        }
        let known = self.sequence.as_ref().filter(|it| it.old != head.extended);
        let Some(sequence) = known.map(Arc::clone) else {
            self.close();
            return Err(Error::Damaged);
        };
        self.last = Some(Arc::clone(&sequence));
        if let Some(open) = self.open.as_mut().filter(|it| it.wants(&sequence, &head)) {
            open.next(sequence, head, &self.tables);
            return Ok(());
        }
        self.close();
        let layout = layout(&sequence);
        if self
            .newer
            .as_ref()
            .is_some_and(|newer| !fits(newer, layout))
        {
            self.forget();
        }
        let (older, newer) = (self.older.clone(), self.newer.clone());
        let (around, possible) = match head.kind {
            Kind::Intra | Kind::Averages => ([newer, None], true),
            Kind::Predicted => {
                let possible = newer.is_some();
                ([newer, None], possible)
            }
            Kind::Between => {
                self.mixed = true;
                // The first ones of a closed group need nothing from before.
                let possible = newer.is_some() && (older.is_some() || self.closed);
                ([older, newer], possible)
            }
        };
        let canvas = possible.then(|| Canvas::new(canvas(&mut self.made, &sequence)));
        let mut open = Open {
            weights: paint::weights(&sequence, &head),
            fields: head.fields(&sequence),
            canvas,
            around,
            whole: head.lower.is_none(),
            second: false,
            fresh: true,
            painting: true,
            damaged: false,
            sequence,
            head,
        };
        open.start(&self.tables);
        self.open = Some(open);
        if !possible && head.kind == Kind::Predicted {
            return Err(Error::Damaged);
        }
        Ok(())
    }

    /// The picture that is on its way is over, whether it is whole or not.
    fn close(&mut self) {
        let Some(mut open) = self.open.take() else {
            return;
        };
        open.conceal(&self.tables);
        let is_between = open.head.kind == Kind::Between;
        let Some(mut canvas) = open.canvas else {
            if !is_between {
                self.order.release();
            }
            self.order.skip();
            return;
        };
        if let Some(lower) = open.head.lower.filter(|_| !open.whole) {
            canvas.double(lower);
            open.damaged = true;
        }
        let picture = Arc::new(canvas.picture);
        self.keep(&picture);
        let ready = Ready {
            picture: if open.sequence.tall {
                Arc::new(halved(&picture, open.fields.apart))
            } else {
                Arc::clone(&picture)
            },
            damaged: open.damaged,
            fields: open.fields,
        };
        if matches!(open.head.kind, Kind::Between | Kind::Averages) {
            self.order.show(ready);
            return;
        }
        self.older = self.newer.replace(picture);
        self.order.wait(ready);
        if open.sequence.prompt && !self.mixed {
            self.order.release();
        }
    }

    /// Remember a picture for its memory. One that nobody looks at is enough, and those that
    /// somebody looks at cost nothing.
    fn keep(&mut self, picture: &Arc<Picture>) {
        let mut free = 0;
        self.made.retain(|old| {
            free += usize::from(Arc::strong_count(old) == 1);
            Arc::strong_count(old) > 1 || free <= 1
        });
        self.made.push(Arc::clone(picture));
        if self.made.len() > MADE {
            self.made.remove(0);
        }
    }
}

impl Open {
    fn painter<'a>(&'a self, tables: &'a Tables) -> Painter<'a> {
        Painter {
            sequence: &self.sequence,
            head: &self.head,
            tables,
            weights: &self.weights,
            around: self.around.each_ref().map(Option::as_deref),
            second: self.second,
        }
    }

    /// Begin with a frame or a field of it.
    fn start(&mut self, tables: &Tables) {
        if let Some(mut canvas) = self.canvas.take() {
            self.painter(tables).begin(&mut canvas);
            self.canvas = Some(canvas);
        }
    }

    /// The first field is over, and this is the head of the second one.
    fn next(&mut self, sequence: Arc<Sequence>, head: Head, tables: &Tables) {
        self.conceal(tables);
        self.weights = paint::weights(&sequence, &head);
        self.sequence = sequence;
        self.head = head;
        self.whole = true;
        self.second = head.kind != Kind::Between;
        self.painting = true;
        self.start(tables);
    }

    /// Show something else where parts are missing.
    fn conceal(&mut self, tables: &Tables) {
        if let Some(mut canvas) = self.canvas.take() {
            let task = self.painter(tables);
            let missing = task.conceal(&Bits::new(&[]), &mut canvas);
            self.damaged |= missing;
            self.canvas = Some(canvas);
        }
    }
}
