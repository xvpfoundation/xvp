//! Decoding a picture, macroblock by macroblock: clauses 6.2.6, 6.2.7 and 7.6.

use super::block::{self, Edge, Near};
use super::header::{Head, Kind, Layer, bits_below};
use super::motion::{self, Between, Motion, Trace, Traces, Vector};
use super::predict::{self, Room};
use super::tables::{Shape, Tables};
use super::warp::Warp;
use crate::{Error, Picture, bits::Source, block::Samples};
use std::sync::Arc;

/// A picture that others are made from.
#[derive(Clone)]
pub(super) struct Reference {
    pub picture: Arc<Picture>,
    pub traces: Arc<Vec<Trace>>,
    /// When it is shown, in ticks.
    pub time: i64,
}

impl Reference {
    /// What a picture that only repeats this one leaves.
    pub fn copy(&self, time: i64) -> Self {
        let trace = Trace {
            skipped: true,
            ..Trace::default()
        };
        Self {
            picture: Arc::clone(&self.picture),
            traces: Arc::new(vec![trace; self.traces.len()]),
            time,
        }
    }
}

/// Where a macroblock between two pictures takes its samples from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// It moves like the one in the picture after it.
    Direct,
    Before,
    After,
    Both,
}

/// What a macroblock hands on to the next one.
#[derive(Clone, Copy)]
struct State {
    scale: i32,
    /// The last vectors of a picture between two others, one for each field, from before
    /// and from after.
    last: [[Vector; 2]; 2],
}

/// How the lines and frequencies of a macroblock are stored.
#[derive(Clone, Copy)]
struct Residue {
    /// One bit for each block that has frequencies, the first one highest.
    coded: u32,
    /// Whether the blocks hold lines of one field each.
    split: bool,
}

/// What a macroblock without another picture leaves for others, and how coarse it is.
type Edges = Option<([Edge; 6], i32)>;

/// Everything that goes into one picture.
pub(super) struct Painter<'a> {
    pub layer: &'a Layer,
    pub head: &'a Head,
    pub tables: &'a Tables,
    /// The reference before this picture, and the one after it.
    pub before: Option<&'a Reference>,
    pub after: Option<&'a Reference>,
    pub time: Between,
}

/// A picture on its way.
struct Canvas<'a> {
    task: &'a Painter<'a>,
    warp: Option<Warp>,
    picture: Picture,
    traces: Vec<Trace>,
    /// One row of macroblocks and one more. The next one takes the place of the oldest.
    edges: Vec<Edges>,
    room: Room,
    /// The first macroblock of this part of the picture.
    first: usize,
    across: usize,
}

/// A finished picture.
pub(super) struct Painted {
    pub picture: Picture,
    pub traces: Vec<Trace>,
    /// The macroblocks that are not in the data. They show the last picture.
    pub missing: Vec<usize>,
}

impl Painter<'_> {
    /// Paint over an old picture of the same size.
    pub fn paint(&self, bits: &mut impl Source, picture: Picture) -> Painted {
        let (across, down) = self.layer.size();
        let total = across * down;
        let warp = (self.head.kind == Kind::Warped).then(|| Warp::new(self.layer, self.head));
        let mut canvas = Canvas {
            task: self,
            warp: warp.flatten(),
            picture,
            traces: match self.head.kind {
                Kind::Between => Vec::new(),
                _ => vec![Trace::default(); total],
            },
            edges: vec![None; across + 1],
            room: [0; _],
            first: 0,
            across,
        };
        let start = State {
            scale: self.head.scale as i32,
            last: [[Vector::default(); 2]; 2],
        };
        let zeros = self.head.zeros();
        let mut missing = vec![true; total];
        let mut state = start;
        let mut at = 0;
        // A damaged part can begin where the picture was already, and macroblocks without
        // data cost nothing. So a few bytes could ask for the same work again and again.
        let mut work = 2 * total;
        while at < total && work > 0 {
            work -= 1;
            let mut lost = false;
            // A macroblock that says nothing is also not a place for a new part. The part
            // comes right after what was said last, whichever number it has.
            let silent = canvas.is_silent(at);
            let may = self.layer.parts && at > canvas.first && !silent;
            let mut part = may && bits.marker(zeros);
            if !part {
                if at % across == 0 {
                    state.last = start.last;
                }
                bits.begin();
                let mut next = state;
                match canvas.macroblock(bits, at, &mut next) {
                    Ok(()) => {
                        missing[at] = false;
                        state = next;
                        at += 1;
                    }
                    Err(_) if bits.again() => work += 1,
                    Err(_) => {
                        missing[at] = true;
                        lost = true;
                        part = self.layer.parts && bits.recover(zeros);
                    }
                }
            }
            while part {
                match self.part(bits, at, total) {
                    Ok((place, scale)) => {
                        at = place;
                        canvas.first = place;
                        state = State { scale, ..start };
                        lost = false;
                        break;
                    }
                    Err(_) => {
                        lost = true;
                        part = bits.recover(zeros);
                    }
                }
            }
            if lost {
                break;
            }
        }
        let missing: Vec<_> = (0..total).filter(|&at| missing[at]).collect();
        missing.iter().for_each(|&at| canvas.conceal(at));
        Painted {
            picture: canvas.picture,
            traces: canvas.traces,
            missing,
        }
    }

    /// The head of a part: where it begins and how coarse it is.
    fn part(&self, bits: &mut impl Source, at: usize, total: usize) -> Result<(usize, i32), Error> {
        let strict = bits.is_strict();
        let place = bits.valid(bits_below(total as u32), |place| {
            let place = place as usize;
            place < total && (place == at || !strict)
        })?;
        let scale = bits.valid(5, |scale| scale > 0)?;
        if bits.flag()? {
            self.head.repeat(bits, self.layer, self.tables)?;
        }
        Ok((place as usize, scale as i32))
    }
}

impl Canvas<'_> {
    /// Whether a macroblock between two pictures is not in the stream, because the one at
    /// the same place in the picture after it was a copy.
    fn is_silent(&self, at: usize) -> bool {
        let after = self.task.after.and_then(|after| after.traces.get(at));
        after.is_some_and(|trace| trace.skipped)
    }

    fn macroblock(
        &mut self,
        bits: &mut impl Source,
        at: usize,
        state: &mut State,
    ) -> Result<(), Error> {
        match self.task.head.kind {
            Kind::Between => self.between(bits, at, state),
            _ => self.single(bits, at, state),
        }
    }

    /// A macroblock that needs no other picture, or only the one before.
    fn single(
        &mut self,
        bits: &mut impl Source,
        at: usize,
        state: &mut State,
    ) -> Result<(), Error> {
        let Painter {
            head,
            tables,
            layer,
            ..
        } = *self.task;
        let warped = head.kind == Kind::Warped;
        let first = loop {
            if head.kind != Kind::Intra && bits.flag()? {
                // Nothing but the place before, or the background.
                let motion = if warped {
                    Motion::Warp
                } else {
                    Motion::Whole(Vector::default())
                };
                self.check(bits, at, [Some(motion), None])?;
                self.take(at, [Some(motion), None], head.down)?;
                self.leave(at, motion, None);
                self.traces[at].skipped = !warped;
                return Ok(());
            }
            let codes = match head.kind {
                Kind::Intra => &tables.intra_head,
                _ => &tables.inter_head,
            };
            let first = bits.symbol(codes, |_| true)?;
            if first.shape != Shape::Filling {
                break first;
            }
        };
        let intra = first.shape == Shape::Intra;
        let warp = warped && first.shape == Shape::Whole && bits.flag()?;
        let edges = intra && bits.flag()?;
        let blocks = u32::from(bits.symbol(&tables.blocks, |_| true)?);
        let blocks = if intra { blocks } else { 15 - blocks };
        let coded = blocks << 2 | u32::from(first.colors);
        let averages = state.scale < head.threshold as i32;
        if first.changes {
            let change = [-1, -2, 1, 2][bits.take(2)? as usize];
            state.scale = (state.scale + change).clamp(1, 31);
        }
        let split = layer.interlaced && (intra || coded != 0) && bits.flag()?;
        let residue = Residue { coded, split };
        let manner = block::Manner {
            scale: state.scale,
            matrices: layer.matrices.as_ref(),
            columns: head.columns,
            averages,
            edges,
        };
        if intra {
            return self.intra(bits, at, manner, residue);
        }

        let fields = layer.interlaced && first.shape == Shape::Whole && !warp && bits.flag()?;
        let fields = fields
            .then(|| Ok([bits.flag()?, bits.flag()?]))
            .transpose()?;
        let traces = Traces {
            all: &self.traces,
            across: self.across,
            first: self.first,
        };
        let mut own = [Vector::default(); 4];
        let motion = if warp {
            Motion::Warp
        } else if let Some(fields) = fields {
            let guess = traces.guess(at, 0, &own);
            let guess = Vector {
                y: guess.y / 2,
                ..guess
            };
            let mut one = |lower| {
                let vector = motion::vector(bits, tables, guess, head.reach[0])?;
                Ok((vector, lower))
            };
            Motion::Fields([one(fields[0])?, one(fields[1])?])
        } else if first.shape == Shape::Four {
            for block in 0..4 {
                let guess = traces.guess(at, block, &own);
                own[block] = motion::vector(bits, tables, guess, head.reach[0])?;
            }
            Motion::Four(own)
        } else {
            let guess = traces.guess(at, 0, &own);
            Motion::Whole(motion::vector(bits, tables, guess, head.reach[0])?)
        };
        self.check(bits, at, [Some(motion), None])?;
        self.take(at, [Some(motion), None], head.down)?;
        self.add(bits, at, manner, residue)?;
        self.leave(at, motion, None);
        Ok(())
    }

    /// A macroblock between two pictures.
    fn between(
        &mut self,
        bits: &mut impl Source,
        at: usize,
        state: &mut State,
    ) -> Result<(), Error> {
        let Painter {
            head,
            tables,
            layer,
            ..
        } = *self.task;
        let after = self.task.after.ok_or(Error::Damaged)?;
        let trace = after.traces.get(at).ok_or(Error::Damaged)?;
        if self.is_silent(at) {
            let motion = Motion::Whole(Vector::default());
            return self.take(at, [Some(motion), None], false);
        }
        let mut side = Side::Direct;
        let mut coded = 0;
        let mut split = false;
        let mut fields = None;
        let mut delta = Vector::default();
        if !bits.flag()? {
            let bare = bits.flag()?;
            side = if bits.flag()? {
                Side::Direct
            } else if bits.flag()? {
                Side::Both
            } else if bits.flag()? {
                Side::After
            } else {
                bits.one()?;
                Side::Before
            };
            if !bare {
                coded = bits.take(6)?;
            }
            if side != Side::Direct && coded != 0 && bits.flag()? {
                let change = if bits.flag()? { 2 } else { -2 };
                state.scale = (state.scale + change).clamp(1, 31);
            }
            if layer.interlaced {
                split = coded != 0 && bits.flag()?;
                if side != Side::Direct && bits.flag()? {
                    let mut pair = |is: bool| -> Result<_, Error> {
                        Ok(if is {
                            [bits.flag()?, bits.flag()?]
                        } else {
                            [false; 2]
                        })
                    };
                    fields = Some([pair(side != Side::After)?, pair(side != Side::Before)?]);
                }
            }
            if side == Side::Direct {
                delta = motion::vector(bits, tables, delta, 1)?;
            }
        }
        let mut motions = [None; 2];
        if side == Side::Direct {
            motions = motion::direct(trace, delta, self.task.time).map(Some);
        } else {
            let used = [side != Side::After, side != Side::Before];
            for i in (0..2).filter(|&i| used[i]) {
                let last = &mut state.last[i];
                let mut read = |guess| motion::vector(bits, tables, guess, head.reach[i]);
                motions[i] = Some(if let Some(fields) = fields {
                    let mut both = [(Vector::default(), false); 2];
                    for (field, both) in both.iter_mut().enumerate() {
                        let guess = Vector {
                            y: last[field].y / 2,
                            ..last[field]
                        };
                        let vector = read(guess)?;
                        *both = (vector, fields[i][field]);
                        last[field] = Vector {
                            y: 2 * vector.y,
                            ..vector
                        };
                    }
                    Motion::Fields(both)
                } else {
                    let vector = read(last[0])?;
                    *last = [vector; 2];
                    Motion::Whole(vector)
                });
            }
        }
        self.check(bits, at, motions)?;
        self.take(at, motions, false)?;
        let manner = block::Manner {
            scale: state.scale,
            matrices: layer.matrices.as_ref(),
            columns: head.columns,
            averages: false,
            edges: false,
        };
        self.add(bits, at, manner, Residue { coded, split })
    }

    /// The column and the row of a macroblock.
    fn place(&self, at: usize) -> (i32, i32) {
        ((at % self.across) as i32, (at / self.across) as i32)
    }

    /// Keep a made-up stream away from what decoders do not agree on.
    fn check(
        &self,
        bits: &impl Source,
        at: usize,
        motions: [Option<Motion>; 2],
    ) -> Result<(), Error> {
        let (column, row) = self.place(at);
        let manner = predict::Manner {
            quarters: self.task.layer.quarters,
            down: false,
            mix: false,
            warp: self.warp.as_ref(),
        };
        let stays = |motion: &Motion| manner.stays(&self.picture, column, row, *motion);
        if bits.is_plain() && !motions.iter().flatten().all(stays) {
            return Err(Error::Damaged);
        }
        Ok(())
    }

    /// Take the samples of one other picture, or the middle of two.
    fn take(&mut self, at: usize, motions: [Option<Motion>; 2], down: bool) -> Result<(), Error> {
        let (column, row) = self.place(at);
        let mut manner = predict::Manner {
            quarters: self.task.layer.quarters,
            down,
            mix: false,
            warp: self.warp.as_ref(),
        };
        let sources = [self.task.before, self.task.after];
        for (motion, source) in motions.into_iter().zip(sources) {
            let Some(motion) = motion else { continue };
            let source = &source.ok_or(Error::Damaged)?.picture;
            manner.take(
                source,
                [column, row],
                motion,
                &mut self.picture,
                &mut self.room,
            );
            manner.mix = true;
        }
        Ok(())
    }

    /// Read the blocks of a macroblock that needs no other picture.
    fn intra(
        &mut self,
        bits: &mut impl Source,
        at: usize,
        manner: block::Manner,
        residue: Residue,
    ) -> Result<(), Error> {
        let near = |is: bool, back: usize| {
            let place = at.checked_sub(back).filter(|&at| is && at >= self.first)?;
            self.edges[place % (self.across + 1)].as_ref()
        };
        let inner = !at.is_multiple_of(self.across);
        let left = near(inner, 1);
        let above = near(true, self.across);
        let corner = near(inner, self.across + 1);
        let mut own = [Edge::default(); 6];
        for i in 0..6 {
            let pick = |from: Option<&([Edge; 6], i32)>, block: usize| {
                from.map(|(edges, scale)| (edges[block], *scale))
            };
            let this = |block: usize| Some((own[block], manner.scale));
            let near: Near = match i {
                0 => [pick(left, 1), pick(corner, 3), pick(above, 2)],
                1 => [this(0), pick(above, 2), pick(above, 3)],
                2 => [pick(left, 3), pick(left, 1), this(0)],
                3 => [this(2), this(0), this(1)],
                _ => [pick(left, i), pick(corner, i), pick(above, i)],
            };
            let coded = residue.coded >> (5 - i) & 1 == 1;
            let (block, edge) = manner.intra(bits, self.task.tables, near, i > 3, coded)?;
            own[i] = edge;
            let (to, stride) = place(&mut self.picture, at, i, residue.split);
            block.samples().put(to, stride, false);
        }
        let motion = Motion::Whole(Vector::default());
        self.leave(at, motion, Some((own, manner.scale)));
        Ok(())
    }

    /// Read what is different from the other pictures.
    fn add(
        &mut self,
        bits: &mut impl Source,
        at: usize,
        manner: block::Manner,
        residue: Residue,
    ) -> Result<(), Error> {
        for i in (0..6).filter(|i| residue.coded >> (5 - i) & 1 == 1) {
            let block = manner.inter(bits, self.task.tables)?;
            let (to, stride) = place(&mut self.picture, at, i, residue.split);
            block.samples().put(to, stride, true);
        }
        Ok(())
    }

    /// Keep what others need to know about a macroblock.
    fn leave(&mut self, at: usize, motion: Motion, edges: Edges) {
        self.edges[at % (self.across + 1)] = edges;
        self.traces[at] = Trace::new(motion);
        if let (Motion::Warp, Some(warp)) = (motion, &self.warp) {
            let (column, row) = self.place(at);
            let Painter { layer, head, .. } = self.task;
            let vector = warp.average(column, row, layer.quarters, head.reach[0]);
            self.traces[at].vectors = [vector; 4];
        }
    }

    /// Show what was there before where a macroblock is missing, or gray.
    fn conceal(&mut self, at: usize) {
        if self.task.before.is_some() {
            let motion = Motion::Whole(Vector::default());
            // Without a second picture this cannot fail.
            let _ = self.take(at, [Some(motion), None], false);
            return;
        }
        for i in 0..6 {
            let (to, stride) = place(&mut self.picture, at, i, false);
            Samples::Flat(128).put(to, stride, false);
        }
    }
}

/// The samples from where a block of a macroblock begins, and how many there are from one line
/// to the next. Four blocks are for brightness, and one for each color. `split` says whether
/// the first two have the lines of the upper field.
fn place(picture: &mut Picture, at: usize, i: usize, split: bool) -> (&mut [u8], usize) {
    let across = picture.planes[0].stride / 16;
    let (plane, size) = match i {
        0..4 => (&mut picture.planes[0], 16),
        _ => (&mut picture.planes[i - 3], 8),
    };
    let stride = plane.stride;
    let first = at / across * size * stride + at % across * size;
    let (from, step) = match i {
        0..4 if split => (first + i / 2 * stride + i % 2 * 8, 2 * stride),
        0..4 => (first + i / 2 * 8 * stride + i % 2 * 8, stride),
        _ => (first, stride),
    };
    (&mut plane.samples[from..], step)
}
