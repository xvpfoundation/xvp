//! Painting a picture, macroblock by macroblock: clauses 6.2.4, 6.2.5 and 7.6.

use super::block::{Manner, Reader, Weights};
use super::header::{Head, Kind, Sequence, skip_extra};
use super::motion::{self, Vector};
use super::predict::{ROOM, Spot, View};
use super::tables::{COLUMNS_FIRST, Distance, SCALES, Tables, ZIGZAG};
use crate::rows::{Target, take};
use crate::{Error, Picture, block::Samples};

/// Everything that goes into a frame, or into one of its fields.
pub(super) struct Painter<'a> {
    pub sequence: &'a Sequence,
    pub head: &'a Head,
    pub tables: &'a Tables,
    pub weights: &'a Weights,
    /// The references before and after this picture.
    pub around: [Option<&'a Picture>; 2],
    /// Whether the other field of the same frame is there already, and comes before this one
    /// as a reference.
    pub second: bool,
}

/// A frame on its way.
pub(super) struct Canvas {
    pub picture: Picture,
    /// Which macroblocks are there, of this field if the frame comes as two.
    seen: Vec<bool>,
    /// The place after the last one that is there.
    pub next: usize,
    /// How many may still come. Damaged parts can tell of the same ones again and again.
    work: usize,
}

/// What a macroblock hands on to the next one.
#[derive(Clone, Copy)]
struct State {
    scale: i32,
    /// The average of the last block of each component.
    averages: [i32; 3],
    /// The last vectors: for the first and the second one of a macroblock, before and after.
    last: [[Vector; 2]; 2],
    /// Which references the last macroblock was made from.
    sides: [bool; 2],
}

/// How many vectors a macroblock has for each reference.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// One.
    Whole,
    /// One for each field of a frame, or for the upper and the lower half of a field.
    Two,
    /// One that leads to both fields, and a small difference.
    Dual,
}

/// Samples that a macroblock takes from another picture.
#[derive(Clone, Copy)]
struct Step {
    /// Whether that is the one after this picture.
    after: bool,
    /// Which lines it takes there: all, or those of the upper or lower field.
    from: Option<bool>,
    /// Which lines it makes: all of a frame, or those of the upper or lower field.
    to: Option<bool>,
    /// The first of these lines, in halves of a macroblock.
    place: usize,
    /// Whether it is only half a macroblock high.
    short: bool,
    vector: Vector,
    /// Whether to mix the samples with those that are there.
    mix: bool,
}

/// How coarse each frequency is, in the order in which a picture stores them.
pub(super) fn weights(sequence: &Sequence, head: &Head) -> Weights {
    let order = if head.columns {
        &COLUMNS_FIRST
    } else {
        &ZIGZAG
    };
    let matrices = &sequence.matrices;
    std::array::from_fn(|i| order.map(|place| matrices[i][usize::from(place) % 64]))
}

/// The place in a block that goes down first, for each frequency of one that goes across
/// first.
const fn turned(order: [u8; 64]) -> [u8; 64] {
    let mut turned = [0; 64];
    let mut at = 0;
    while at < 64 {
        turned[at] = order[at] % 8 * 8 + order[at] / 8;
        at += 1;
    }
    turned
}

const ORDERS: [[u8; 64]; 2] = [turned(ZIGZAG), turned(COLUMNS_FIRST)];

impl Canvas {
    pub fn new(picture: Picture) -> Self {
        Self {
            picture,
            seen: Vec::new(),
            next: 0,
            work: 0,
        }
    }

    /// A macroblock is there.
    fn see(&mut self, at: usize) {
        if let Some(seen) = self.seen.get_mut(at) {
            *seen = true;
        }
    }

    /// Give a frame of which only one field came the lines of that twice.
    pub fn double(&mut self, lower: bool) {
        for plane in &mut self.picture.planes {
            for pair in plane.samples.chunks_exact_mut(2 * plane.stride) {
                let (upper, under) = pair.split_at_mut(plane.stride);
                if lower {
                    upper.copy_from_slice(under);
                } else {
                    under.copy_from_slice(upper);
                }
            }
        }
    }
}

impl Painter<'_> {
    /// How many macroblocks there are in a row, and how many rows.
    fn size(&self) -> (usize, usize) {
        let (across, down) = self.sequence.size();
        match self.head.lower {
            None => (across, down),
            Some(_) => (across, down / 2),
        }
    }

    fn column_and_row(&self, at: usize) -> (usize, usize) {
        let (across, _) = self.size();
        (at % across, at / across)
    }

    /// Begin with a frame or with one of its fields.
    pub fn begin(&self, canvas: &mut Canvas) {
        let (across, down) = self.size();
        canvas.seen.clear();
        canvas.seen.resize(across * down, false);
        canvas.next = 0;
        canvas.work = 2 * across * down;
    }

    /// How coarse the macroblocks are from here on.
    fn scale(&self, bits: &mut impl Reader) -> Result<i32, Error> {
        let number = bits.valid(5, |number| number > 0)? as usize;
        let scales = &SCALES[usize::from(self.head.steep)];
        Ok(scales[number % 32].into())
    }

    /// Decode a part of the picture. It begins somewhere in a row of macroblocks.
    pub fn slice(
        &self,
        bits: &mut impl Reader,
        row: usize,
        canvas: &mut Canvas,
    ) -> Result<(), Error> {
        let (across, down) = self.size();
        if row >= down {
            return Err(Error::Damaged);
        }
        let mut state = State {
            scale: self.scale(bits)?,
            averages: self.usual(),
            last: [[Vector::default(); 2]; 2],
            sides: [false; 2],
        };
        skip_extra(bits)?;
        // Only in MPEG-1 it can go on in the next row.
        let end = across * if self.sequence.old { down } else { row + 1 };
        let mut next = row * across;
        let mut begun = false;
        loop {
            bits.begin();
            let mut new = state;
            match self.step(bits, next..end, begun, &mut new, canvas) {
                Ok(at) => next = at + 1,
                Err(_) if bits.again() => continue,
                Err(error) => return Err(error),
            }
            (state, begun) = (new, true);
            canvas.next = next;
            if next == end || bits.ends() {
                return Ok(());
            }
        }
    }

    /// The average that a block builds on if there is no other one before it.
    fn usual(&self) -> [i32; 3] {
        [128 << self.head.precision; 3]
    }

    /// The next macroblock, and those before it that are not in the stream. Tells where it
    /// is.
    fn step(
        &self,
        bits: &mut impl Reader,
        places: std::ops::Range<usize>,
        begun: bool,
        state: &mut State,
        canvas: &mut Canvas,
    ) -> Result<usize, Error> {
        let strict = bits.is_strict();
        let may_skip = match self.head.kind {
            Kind::Intra | Kind::Averages => false,
            Kind::Predicted => true,
            // It goes on like the last one.
            Kind::Between => state.sides != [false; 2],
        };
        // In a good stream, a part begins where the last one ended.
        let good = |at: usize| match begun {
            true => at == places.start || may_skip,
            false => at == canvas.next || !strict,
        };
        let mut at = places.start;
        loop {
            let distance = bits.symbol(&self.tables.distance, |distance| match distance {
                Distance::Steps(steps) => {
                    let at = at + usize::from(steps) - 1;
                    at < places.end && good(at)
                }
                Distance::Far if begun => at + 33 < places.end && may_skip,
                Distance::Far => at + 33 < places.end && (at + 33 <= canvas.next || !strict),
                Distance::Filling => self.sequence.old,
            })?;
            match distance {
                Distance::Steps(steps) => break at += usize::from(steps) - 1,
                Distance::Far => at += 33,
                Distance::Filling => {}
            }
        }
        let skipped = if begun { places.start..at } else { at..at };
        if !strict {
            let work = canvas.work.checked_sub(1 + skipped.len());
            canvas.work = work.ok_or(Error::Damaged)?;
        }
        for at in skipped {
            self.skip(bits, at, state, canvas)?;
            canvas.see(at);
        }
        self.macroblock(bits, at, state, canvas)?;
        canvas.see(at);
        Ok(at)
    }

    /// A macroblock that is not in the stream: clause 7.6.6.
    fn skip(
        &self,
        bits: &impl Reader,
        at: usize,
        state: &mut State,
        canvas: &mut Canvas,
    ) -> Result<(), Error> {
        state.averages = self.usual();
        if self.head.kind != Kind::Between {
            state.last = Default::default();
            return self.take(bits, at, self.still(at), canvas);
        }
        let mut mix = false;
        for after in [false, true]
            .into_iter()
            .filter(|side| state.sides[usize::from(*side)])
        {
            let step = Step {
                after,
                vector: self.unit(state.last[0][usize::from(after)], after),
                mix,
                ..self.still(at)
            };
            self.take(bits, at, step, canvas)?;
            mix = true;
        }
        Ok(())
    }

    /// The same place in the picture before, or in the field with the same lines.
    fn still(&self, at: usize) -> Step {
        let (across, _) = self.size();
        Step {
            after: false,
            from: self.head.lower,
            to: self.head.lower,
            place: at / across * 2,
            short: false,
            vector: Vector::default(),
            mix: false,
        }
    }

    /// A vector in halves of a sample.
    fn unit(&self, vector: Vector, after: bool) -> Vector {
        let unit = if self.head.whole[usize::from(after)] {
            2
        } else {
            1
        };
        Vector {
            x: unit * vector.x,
            y: unit * vector.y,
        }
    }

    fn macroblock(
        &self,
        bits: &mut impl Reader,
        at: usize,
        state: &mut State,
        canvas: &mut Canvas,
    ) -> Result<(), Error> {
        let Self {
            head,
            tables,
            sequence,
            ..
        } = *self;
        let shape = bits.symbol(&tables.shapes[head.kind as usize], |_| true)?;
        let is_frame = head.lower.is_none();
        let is_free = is_frame && !head.plain;
        let moves = shape.sides != [false; 2];
        let mut way = Way::Whole;
        if moves && (is_free || !is_frame) {
            let usual = if is_frame { 2 } else { 1 };
            let number = bits.valid(2, |way| match way {
                0 => false,
                3 => head.kind == Kind::Predicted,
                _ => true,
            })?;
            way = match number {
                3 => Way::Dual,
                number if number == usual => Way::Whole,
                _ => Way::Two,
            };
        }
        let split = is_free && (shape.intra || shape.coded) && bits.flag()?;
        if shape.changes {
            state.scale = self.scale(bits)?;
        }
        if shape.intra {
            if head.helped {
                if !is_frame {
                    bits.flag()?;
                }
                let guess = state.last[0][0];
                let (vector, _) = self.vector(bits, guess, false, false)?;
                state.last[0][0] = vector;
                state.last[1][0] = vector;
                bits.one()?;
            } else {
                state.last = Default::default();
            }
            state.sides = [false; 2];
        } else {
            state.averages = self.usual();
            state.sides = shape.sides;
            for after in [false, true]
                .into_iter()
                .filter(|side| shape.sides[usize::from(*side)])
            {
                let mix = after && shape.sides[0];
                self.motion(bits, at, way, after, mix, state, canvas)?;
            }
            if !moves {
                state.last = Default::default();
                self.take(bits, at, self.still(at), canvas)?;
            }
        }

        // One bit for each block that has frequencies, the first one highest.
        let extra = if sequence.tall { 2 } else { 0 };
        let mut coded = 0;
        if shape.intra {
            coded = (1 << (6 + extra)) - 1;
        } else if shape.coded {
            // The standard only allows none for tall colors, and others never expect it.
            let strict = bits.is_strict();
            let any = |blocks| blocks > 0 || !strict || sequence.tall;
            coded = u32::from(bits.symbol(&tables.blocks, any)?) << extra;
            coded |= bits.valid(extra, |more| coded | more > 0 || !strict)?;
        }
        let manner = Manner {
            tables,
            old: sequence.old,
            bare: head.kind == Kind::Averages,
            precision: head.precision,
            other_codes: head.other_codes,
            order: &ORDERS[usize::from(head.columns)],
            weights: self.weights,
            scale: state.scale,
        };
        let place = self.column_and_row(at);
        for i in (0..6 + extra as usize).filter(|i| coded >> (5 + extra as usize - i) & 1 == 1) {
            let color = i > 3;
            let block = if shape.intra {
                let component = if color { 1 + i % 2 } else { 0 };
                manner.intra(bits, color, &mut state.averages[component])?
            } else {
                manner.inter(bits, color)?
            };
            let samples = block.samples();
            if let Some((to, stride)) = self.place(&mut canvas.picture, place, i, split) {
                samples.put(to, stride, !shape.intra);
            }
        }
        if head.kind == Kind::Averages {
            bits.one()?;
        }
        Ok(())
    }

    /// Read a vector, and the small differences that lead to another field.
    fn vector(
        &self,
        bits: &mut impl Reader,
        guess: Vector,
        after: bool,
        is_dual: bool,
    ) -> Result<(Vector, Vector), Error> {
        let reach = self.head.reach[usize::from(after)];
        let mut nudge = [0; 2];
        let mut both = [guess.x, guess.y];
        for ((number, reach), nudge) in both.iter_mut().zip(reach).zip(&mut nudge) {
            *number = motion::number(bits, self.tables, *number, reach)?;
            if is_dual {
                *nudge = bits.symbol(&self.tables.nudge, |_| true)?.into();
            }
        }
        let ([x, y], [right, below]) = (both, nudge);
        Ok((Vector { x, y }, Vector { x: right, y: below }))
    }

    /// Read the vectors to one of the references, and take the samples from there: clauses
    /// 7.6.2 and 7.6.3.
    #[expect(
        clippy::too_many_arguments,
        reason = "they are read one after the other"
    )]
    fn motion<R: Reader>(
        &self,
        bits: &mut R,
        at: usize,
        way: Way,
        after: bool,
        mix: bool,
        state: &mut State,
        canvas: &mut Canvas,
    ) -> Result<(), Error> {
        let side = usize::from(after);
        let own = self.head.lower;
        let is_frame = own.is_none();
        let still = Step {
            after,
            mix,
            ..self.still(at)
        };
        // A field of a frame has half the lines, so its vectors are half as long.
        let shrink = is_frame && way != Way::Whole;
        let read = |bits: &mut R, last: &mut Vector| {
            let guess = Vector {
                y: if shrink { last.y >> 1 } else { last.y },
                ..*last
            };
            let (vector, nudge) = self.vector(bits, guess, after, way == Way::Dual)?;
            *last = Vector {
                y: if shrink { 2 * vector.y } else { vector.y },
                ..vector
            };
            if bits.is_strict() && !motion::reaches(last.y, self.head.reach[side][1]) {
                return Err(Error::Damaged);
            }
            Ok::<_, Error>((self.unit(vector, after), nudge))
        };
        match way {
            Way::Whole => {
                let from = if is_frame { None } else { Some(bits.flag()?) };
                let (vector, _) = read(bits, &mut state.last[0][side])?;
                state.last[1][side] = state.last[0][side];
                self.take(
                    bits,
                    at,
                    Step {
                        from,
                        vector,
                        ..still
                    },
                    canvas,
                )
            }
            Way::Two => {
                for (second, last) in [false, true].into_iter().zip(&mut state.last) {
                    let from = Some(bits.flag()?);
                    let (vector, _) = read(bits, &mut last[side])?;
                    let place = if is_frame {
                        still.place / 2
                    } else {
                        still.place + usize::from(second)
                    };
                    let step = Step {
                        from,
                        to: own.or(Some(second)),
                        place,
                        short: true,
                        vector,
                        ..still
                    };
                    self.take(bits, at, step, canvas)?;
                }
                Ok(())
            }
            Way::Dual => {
                let (vector, nudge) = read(bits, &mut state.last[0][side])?;
                state.last[1][side] = state.last[0][side];
                for lower in [false, true] {
                    if own.is_some_and(|own| own != lower) {
                        continue;
                    }
                    // The other field is one or three fields away.
                    let is_far = is_frame && self.head.upper_first == lower;
                    let fields = if is_far { 3 } else { 1 };
                    let step = Step {
                        from: Some(lower),
                        to: Some(lower),
                        place: if is_frame {
                            still.place / 2
                        } else {
                            still.place
                        },
                        short: is_frame,
                        vector,
                        ..still
                    };
                    self.take(bits, at, step, canvas)?;
                    let step = Step {
                        from: Some(!lower),
                        vector: motion::other(vector, nudge, fields, lower),
                        mix: true,
                        ..step
                    };
                    self.take(bits, at, step, canvas)?;
                }
                Ok(())
            }
        }
    }

    /// Take samples from another picture, for brightness and colors.
    fn take(
        &self,
        bits: &impl Reader,
        at: usize,
        step: Step,
        canvas: &mut Canvas,
    ) -> Result<(), Error> {
        let (across, _) = self.size();
        let (_, down) = self.sequence.size();
        let tall = self.sequence.tall;
        let mut from = step.from;
        let mut source = self.around[usize::from(step.after)];
        if self.second && !step.after {
            if source.is_none() && !bits.is_strict() {
                // Without a picture before, the first field is all there is.
                from = self.head.lower.map(|lower| !lower);
            }
            if from != self.head.lower {
                source = None;
            } else if source.is_none() {
                return Err(Error::Damaged);
            }
        } else if source.is_none() {
            return Err(Error::Damaged);
        }
        for (i, plane) in canvas.picture.planes.iter_mut().enumerate() {
            let (width, height, vector) = match i {
                0 => (16, 16, step.vector),
                _ => (8, if tall { 16 } else { 8 }, step.vector.halved(tall)),
            };
            let (x, y) = (at % across * width, height / 2 * step.place);
            let spot = Spot {
                x: 2 * x as i32 + vector.x,
                y: 2 * y as i32 + vector.y,
                width,
                height: if step.short { height / 2 } else { height },
            };
            let lines = down * height;
            // Few blocks need it, so only those pay for it.
            let mut room;
            let (part, stride) = match source {
                Some(source) => {
                    let view = View::new(&source.planes[i], lines, from);
                    match view.part(spot) {
                        Some(part) => (part, view.stride),
                        None if bits.is_strict() => return Err(Error::Damaged),
                        None => {
                            room = [0; _];
                            view.copy(spot, &mut room);
                            (&room[..], ROOM)
                        }
                    }
                }
                None => {
                    let view = View::new(plane, lines, from);
                    if bits.is_strict() && !view.holds(spot) {
                        return Err(Error::Damaged);
                    }
                    room = [0; _];
                    view.copy(spot, &mut room);
                    (&room[..], ROOM)
                }
            };
            let (first, fields) = match step.to {
                None => (y, 1),
                Some(lower) => (2 * y + usize::from(lower), 2),
            };
            let target = Target {
                stride: fields * plane.stride,
                samples: plane
                    .samples
                    .get_mut(first * plane.stride + x..)
                    .unwrap_or_default(),
                width,
                height: spot.height,
                mix: step.mix,
            };
            take::<false>(part, stride, spot.between(), target);
        }
        Ok(())
    }

    /// Where a block of a macroblock is, and how far apart its lines are: four are for
    /// brightness, and one or two for each color. `split` says whether the first two have
    /// the lines of the upper field.
    fn place<'a>(
        &self,
        picture: &'a mut Picture,
        (column, row): (usize, usize),
        i: usize,
        split: bool,
    ) -> Option<(&'a mut [u8], usize)> {
        let (plane, right, below) = match i {
            0..4 => (0, i % 2, i / 2),
            _ => (1 + i % 2, 0, (i - 4) / 2),
        };
        let (width, height) = match plane {
            0 => (16, 16),
            _ => (8, if self.sequence.tall { 16 } else { 8 }),
        };
        let first = row * height;
        let (first, fields) = match self.head.lower {
            Some(lower) => (2 * (first + 8 * below) + usize::from(lower), 2),
            None if split && height == 16 => (first + below, 2),
            None => (first + 8 * below, 1),
        };
        let plane = &mut picture.planes[plane];
        let from = first * plane.stride + column * width + 8 * right;
        let samples = plane.samples.get_mut(from..)?;
        Some((samples, fields * plane.stride))
    }

    /// Show the picture before where a macroblock is missing, or gray. Tells whether there was
    /// one that anybody sees. Some encoders leave out a last row that only makes their number
    /// even.
    pub fn conceal(&self, bits: &impl Reader, canvas: &mut Canvas) -> bool {
        let (across, _) = self.size();
        let mut any = false;
        let seen = std::mem::take(&mut canvas.seen);
        let missing = seen.iter().enumerate().filter(|(_, seen)| !**seen);
        for (at, _) in missing {
            any |= 16 * (at / across) < self.sequence.height;
            let has_before = self.around[0].is_some() || self.second;
            let step = Step {
                after: !has_before,
                ..self.still(at)
            };
            if self.take(bits, at, step, canvas).is_err() {
                for i in 0..if self.sequence.tall { 8 } else { 6 } {
                    let place = self.column_and_row(at);
                    if let Some((to, stride)) = self.place(&mut canvas.picture, place, i, false) {
                        Samples::Flat(128).put(to, stride, false);
                    }
                }
            }
        }
        any
    }
}
