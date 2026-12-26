//! Made-up streams that use every part of the format, to compare with other decoders.
//!
//! Real files use few of the ways in which a macroblock can be stored. Here the decoder
//! itself asks for each value, and gets a random one that it accepts. So the stream is
//! always correct, and what the decoder made of it is known.

use super::clock::Clock;
use super::header::{Head, Kind, Layer, bits_below};
use super::motion::Between;
use super::paint::{Painter, Reference};
use super::tables::{INTER, INTRA, Tables, ZIGZAG};
use crate::{Error, Picture, bits::Codes, bits::Source};
use std::sync::Arc;

/// Which parts of the format a stream may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    /// Pictures between two others.
    pub between: bool,
    /// Lines of two fields.
    pub interlaced: bool,
    /// Vectors that count quarters of a sample.
    pub quarters: bool,
    /// A background that moves, with this many corners at most.
    pub warps: Option<usize>,
    /// A coarseness of its own for each frequency.
    pub matrices: bool,
    /// Pictures cut into parts.
    pub parts: bool,
    /// Pictures that last longer than others or repeat the last one, clocks of any speed,
    /// and a description of the stream in front of some key pictures.
    pub pauses: bool,
    /// Also what FFmpeg reads in a way of its own. Most of it was found by imitating it until
    /// all streams were the same.
    ///
    /// - Blocks of 8 by 8 with a vector of their own, and backgrounds that only move to a
    ///   side, where they begin beyond the part to show. The picture goes on to a whole
    ///   macroblock there. FFmpeg moves such a block back to where the part to show ends,
    ///   and then takes the wrong samples.
    /// - Lines of two fields with quarters of a sample. FFmpeg rounds the distance of the
    ///   colors down where it is an odd number of lines, and takes 16 samples as two blocks
    ///   of 8, which changes those in the middle.
    /// - A background that only moves to a side, and counts halves of a sample. FFmpeg takes
    ///   one too much from an average below zero, though there is nothing to round.
    /// - A background whose corners are told again in the middle of a picture.
    /// - Pictures between two others that are cut into parts, or made from one that is. A
    ///   part starts without vectors, but FFmpeg keeps that of the lower field, and
    ///   forgets one in the macroblock before the part.
    /// - Pictures that are more than 65,535 ticks apart. FFmpeg counts with 16 bits, and does
    ///   not show a picture between them that then seems to come after both.
    /// - Pictures of two fields whose time is rounded to that of another one. FFmpeg does
    ///   not show them.
    ///
    /// With more than one thread, FFmpeg also mixes up the times of pictures of two fields.
    pub odd: bool,
}

/// A made-up stream.
pub struct Made {
    /// What the stream says about itself.
    pub config: Vec<u8>,
    /// One for each picture, in the order in which they are decoded. Some have no picture and
    /// repeat the last one.
    pub packets: Vec<Vec<u8>>,
    /// The pictures in the order in which they are shown.
    pub pictures: Vec<Arc<Picture>>,
    /// What it uses.
    pub parts: Parts,
}

impl Made {
    /// All of it in one piece, as FFmpeg reads it from a file without a container.
    pub fn stream(&self) -> Vec<u8> {
        let mut stream = self.config.clone();
        stream.extend(self.packets.iter().flatten());
        stream
    }
}

/// Numbers that look random and are the same for the same seed.
pub(super) struct Dice(pub u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ value >> 31
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn one_in(&mut self, count: u64) -> bool {
        self.below(count) == 0
    }
}

/// Bits on their way to a packet.
#[derive(Clone, Default)]
pub(super) struct Pen {
    pub bytes: Vec<u8>,
    /// Bits of the last byte that are still free.
    free: u32,
}

impl Pen {
    pub fn write(&mut self, value: u32, count: u32) {
        for bit in (0..count).rev() {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            self.free -= 1;
            if let Some(last) = self.bytes.last_mut() {
                *last |= ((value >> bit & 1) as u8) << self.free;
            }
        }
    }

    /// Fill the byte. A whole one follows if it is full already.
    pub fn fill(&mut self) {
        self.write(0, 1);
        while self.free > 0 {
            self.write(1, 1);
        }
    }

    pub fn start(kind: u8) -> Self {
        Self {
            bytes: vec![0, 0, 1, kind],
            free: 0,
        }
    }
}

/// Answers the questions of the decoder.
struct Author<'a> {
    dice: &'a mut Dice,
    odd: bool,
    pen: Pen,
    before: Pen,
    tries: u32,
}

impl<'a> Author<'a> {
    fn new(dice: &'a mut Dice, pen: Pen, odd: bool) -> Self {
        let before = pen.clone();
        Self {
            dice,
            odd,
            pen,
            before,
            tries: 0,
        }
    }
}

impl Source for Author<'_> {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        let (first, limit) = (self.dice.next() as u32, 1 << count);
        let mut all = (0..limit).map(|i| first.wrapping_add(i) % limit);
        let value = all.find(|&value| test(value)).ok_or(Error::Damaged)?;
        self.pen.write(value, count);
        Ok(value)
    }

    fn symbol<T: Copy>(&mut self, codes: &Codes<T>, test: impl Fn(T) -> bool) -> Result<T, Error> {
        // Short codes are frequent, as in random bits.
        for _ in 0..200 {
            let at = self.dice.below(codes.list.len() as u64) as usize;
            let (code, length, value) = codes.list[at];
            if self.dice.one_in(1 << (length - 1).min(9)) && test(value) {
                self.pen.write(code, length);
                return Ok(value);
            }
        }
        Err(Error::Damaged)
    }

    fn marker(&mut self, zeros: u32) -> bool {
        let now = self.dice.one_in(12);
        if now {
            self.pen.fill();
            self.pen.write(1, zeros + 1);
        }
        now
    }

    fn begin(&mut self) {
        self.before = self.pen.clone();
        self.tries = 0;
    }

    fn again(&mut self) -> bool {
        self.tries += 1;
        self.pen = self.before.clone();
        assert!(self.tries < 10_000, "there is no way to go on");
        true
    }

    fn is_strict(&self) -> bool {
        true
    }

    fn is_plain(&self) -> bool {
        !self.odd
    }
}

/// Write what a stream says about itself.
pub(super) fn describe(layer: &Layer, dice: &mut Dice) -> Vec<u8> {
    let mut config = vec![0, 0, 1, 0xb0, 0xf5, 0, 0, 1, 0xb5];
    let mut pen = Pen::default();
    pen.write(0b1001_0001, 8); // the second version, first priority
    pen.write(0b0001, 4); // video
    pen.write(0, 1);
    pen.fill();
    config.extend(pen.bytes);
    config.extend([0, 0, 1, 0]);

    let mut pen = Pen::start(0x20);
    pen.write(0, 1);
    pen.write(17, 8);
    pen.write(0b1001_0001, 8);
    pen.write(1, 4);
    pen.write(0b1_01, 3);
    pen.write(layer.prompt.unwrap_or(false).into(), 1);
    pen.write(0, 1);
    pen.write(0b001, 3);
    pen.write(layer.clock, 16);
    pen.write(0b1_0_1, 3);
    pen.write(layer.width as u32, 13);
    pen.write(1, 1);
    pen.write(layer.height as u32, 13);
    pen.write(1, 1);
    pen.write(layer.interlaced.into(), 1);
    pen.write(1, 1);
    match layer.warps {
        None => pen.write(0, 2),
        Some((points, exact)) => {
            pen.write(2, 2);
            pen.write(points as u32, 6);
            pen.write(exact, 2);
            pen.write(0, 1);
        }
    }
    pen.write(0, 1);
    pen.write(layer.matrices.is_some().into(), 1);
    for (matrix, usual) in layer.matrices.iter().flatten().zip([INTRA, INTER]) {
        let own = *matrix != usual;
        pen.write(own.into(), 1);
        if own {
            let values = ZIGZAG.map(|place| matrix[usize::from(place)]);
            let last = values[63];
            // The rest can be left out once it is all the same.
            let count = 64 - values.iter().rev().take_while(|v| **v == last).count();
            let count = if dice.one_in(2) {
                64
            } else {
                (count + 1).min(64)
            };
            for value in &values[..count] {
                pen.write((*value).into(), 8);
            }
            if count < 64 {
                pen.write(0, 8);
            }
        }
    }
    pen.write(layer.quarters.into(), 1);
    pen.write(1, 1);
    pen.write((!layer.parts).into(), 1);
    pen.write(0, 4);
    pen.fill();
    config.extend(pen.bytes);
    config
}

/// Write the head of a picture.
pub(super) fn head(pen: &mut Pen, head: &Head, layer: &Layer, tables: &Tables) {
    let kind = match head.kind {
        Kind::Intra => 0,
        Kind::Predicted => 1,
        Kind::Between => 2,
        Kind::Warped => 3,
    };
    pen.write(kind, 2);
    for _ in 0..head.seconds {
        pen.write(1, 1);
    }
    pen.write(0b01, 2);
    pen.write(head.ticks, bits_below(layer.clock));
    pen.write(1, 1);
    pen.write(head.coded.into(), 1);
    if !head.coded {
        return;
    }
    if matches!(head.kind, Kind::Predicted | Kind::Warped) {
        pen.write(head.down.into(), 1);
    }
    let threshold = match head.threshold {
        32 => 0,
        0 => 7,
        scale => (scale - 11) / 2,
    };
    pen.write(threshold, 3);
    if layer.interlaced {
        pen.write(head.top_first.into(), 1);
        pen.write(head.columns.into(), 1);
    }
    if let (Kind::Warped, Some((points, _))) = (head.kind, layer.warps) {
        for &value in head.corners.iter().take(points).flatten() {
            let length = value
                .unsigned_abs()
                .checked_ilog2()
                .map_or(0, |bits| bits + 1);
            let code = tables
                .corner
                .list
                .iter()
                .find(|code| u32::from(code.2) == length);
            if let Some(&(code, bits, _)) = code {
                pen.write(code, bits);
            }
            let value = if value < 0 {
                value + (1 << length) - 1
            } else {
                value
            };
            pen.write(value as u32, length);
            pen.write(1, 1);
        }
    }
    pen.write(head.scale, 5);
    if head.kind != Kind::Intra {
        pen.write(head.reach[0], 3);
    }
    if head.kind == Kind::Between {
        pen.write(head.reach[1], 3);
    }
}

impl Parts {
    /// All of them.
    pub const ALL: Self = Self {
        between: true,
        interlaced: true,
        quarters: true,
        warps: Some(3),
        matrices: true,
        parts: true,
        pauses: true,
        odd: true,
    };

    /// All that FFmpeg reads as the standard says.
    pub const PLAIN: Self = Self {
        odd: false,
        ..Self::ALL
    };

    fn pick(self, dice: &mut Dice) -> Self {
        let mut some = |allowed: bool| dice.one_in(2) && allowed;
        let interlaced = some(self.interlaced);
        let warps = self.warps.filter(|_| some(true));
        let between = some(self.between);
        let alone = warps.is_none() && !between;
        Self {
            between,
            interlaced,
            quarters: some(self.quarters) && (self.odd || !interlaced),
            warps,
            matrices: some(self.matrices),
            parts: some(self.parts) && (self.odd || alone),
            pauses: some(self.pauses),
            odd: self.odd,
        }
    }
}

/// Make up a stream of so many pictures. The same seed gives the same one.
pub fn make(seed: u64, allowed: Parts, count: usize) -> Made {
    let dice = &mut Dice(seed);
    let parts = allowed.pick(dice);
    let tables = Tables::default();
    let step = 1 + dice.below(3) as u32;
    let (clock, step) = match dice.below(4) {
        0 if parts.pauses => (1, 1),
        1 if parts.pauses => (30_000, 1001),
        2 if parts.odd && parts.pauses => (65_535, 21_845 * step),
        2 if parts.pauses => (65_535, 65_535 / 15),
        _ => (25 * step, step),
    };
    let mut matrix = |usual: [u8; 64]| {
        if dice.one_in(2) {
            return usual;
        }
        let (first, slope) = (8 + dice.below(24), dice.below(8));
        std::array::from_fn(|at| (first + slope * (at / 8 + at % 8) as u64) as u8)
    };
    let matrices = parts.matrices.then(|| [matrix(INTRA), matrix(INTER)]);
    let warps = parts.warps.map(|points| {
        let points = dice.below(points as u64 + 1) as usize;
        let exact = dice.below(4) as u32;
        (points, exact.max((points < 2 && !parts.odd).into()))
    });
    let mut size = |most: u64| {
        let cut = 2 * dice.below(8) as usize;
        16 * (2 + dice.below(most - 1) as usize) - cut
    };
    let layer = Layer {
        width: size(6),
        height: size(5),
        aspect: (1, 1),
        prompt: Some(!parts.between),
        clock,
        interlaced: parts.interlaced,
        warps,
        matrices,
        quarters: parts.quarters,
        parts: parts.parts,
    };
    let config = describe(&layer, dice);

    let mut packets = Vec::new();
    let mut pictures: Vec<(i64, Arc<Picture>)> = Vec::new();
    let (mut older, mut newer): (Option<Reference>, Option<Reference>) = (None, None);
    let mut inner = Clock::default();
    let mut time = 0;
    // Pictures between others may not last shorter than the first of them since the stream
    // described itself. Rounding would put them on another one.
    let mut shortest = None;
    while packets.len() < count {
        // A picture that others are made from, then those between it and the last one.
        let gap = match (&newer, parts.between) {
            (Some(_), true) => 1 + dice.below(3) as usize,
            (Some(_), false) => 1,
            _ => 0,
        };
        // FFmpeg shows the last picture again if a stream ends with one without content.
        let ends = packets.len() + 1 == count;
        let empty = parts.pauses && gap == 1 && !ends && dice.one_in(4);
        let kind = match dice.below(8) {
            0 if !empty => Kind::Intra,
            _ if newer.is_none() => Kind::Intra,
            1..5 if warps.is_some() => Kind::Warped,
            _ => Kind::Predicted,
        };
        let mut packet = Vec::new();
        if parts.pauses && kind == Kind::Intra && newer.is_some() && dice.one_in(2) {
            packet.clone_from(&config);
            inner.restart();
            shortest = None;
        }
        let mut all = Vec::new();
        for _ in 0..gap {
            let least = match shortest {
                Some(least) if !parts.odd => least,
                _ => 1,
            };
            let lasts = least + if parts.pauses { dice.below(3) } else { 0 };
            if gap > 1 {
                shortest.get_or_insert(lasts);
            }
            time += lasts as i64 * i64::from(step);
            all.push(time);
        }
        let first = all.pop().unwrap_or(time);
        all.insert(0, first);
        for (at, time) in all.into_iter().enumerate() {
            let between = at > 0;
            let kind = if between { Kind::Between } else { kind };
            let ticks = i64::from(layer.clock);
            let base = if between { &older } else { &newer };
            let base = base.as_ref().map_or(0, |last| last.time / ticks);
            let reach = [1 + dice.below(3) as u32, 1 + dice.below(3) as u32];
            let mut corners = [[0; 2]; 3];
            let points = warps.map_or(0, |(points, _)| points);
            for value in corners.iter_mut().take(points).flatten() {
                *value = dice.below(33) as i32 - 16;
            }
            let shifts = corners[1..].iter().all(|corner| *corner == [0; 2]);
            if points > 1 && shifts && !parts.odd {
                corners[1][0] = 1;
            }
            let written = Head {
                kind,
                seconds: (time / ticks - base) as u32,
                ticks: (time % ticks) as u32,
                coded: !empty,
                down: kind != Kind::Intra && !between && dice.one_in(2),
                threshold: [32, 13, 15, 17, 19, 21, 23, 0][dice.below(8) as usize],
                top_first: layer.interlaced && dice.one_in(2),
                columns: layer.interlaced && dice.one_in(2),
                corners,
                scale: 1 + dice.below(31) as u32,
                reach,
            };
            assert_eq!(inner.time(&layer, &written), time);
            let mut pen = Pen::start(0xb6);
            head(&mut pen, &written, &layer, &tables);
            let last = newer.as_ref().filter(|_| empty);
            if let Some(repeated) = last {
                pen.fill();
                packets.push(pen.bytes);
                let copy = repeated.copy(time);
                older = newer.replace(copy);
                continue;
            }
            let mut author = Author::new(dice, pen, parts.odd);
            let place = match (&older, &newer) {
                (Some(older), Some(newer)) if between => {
                    inner.between(older.time, time, newer.time, written.top_first)
                }
                _ => Between::default(),
            };
            let task = Painter {
                layer: &layer,
                head: &written,
                tables: &tables,
                before: if between {
                    older.as_ref()
                } else {
                    newer.as_ref()
                },
                after: newer.as_ref().filter(|_| between),
                time: place,
            };
            let painted = task.paint(&mut author, Picture::new(layer.width, layer.height));
            assert_eq!(painted.missing, [0; 0], "a made-up picture is whole");
            author.pen.fill();
            packet.append(&mut author.pen.bytes);
            packets.push(std::mem::take(&mut packet));
            let picture = Arc::new(painted.picture);
            pictures.push((time, Arc::clone(&picture)));
            if !between {
                older = newer.replace(Reference {
                    picture,
                    traces: Arc::new(painted.traces),
                    time,
                });
            }
        }
    }
    pictures.sort_by_key(|(time, _)| *time);
    Made {
        config,
        packets,
        pictures: pictures.into_iter().map(|(_, picture)| picture).collect(),
        parts: Parts {
            warps: warps.map(|(points, _)| points),
            ..parts
        },
    }
}
