//! Made-up streams that use every part of the format, to compare with other decoders.
//!
//! Real files use few of the ways in which a macroblock can be stored. Here the decoder
//! itself asks for each value, and gets a random one that it accepts. So the stream is
//! always correct, and what the decoder made of it is known.

use super::block::Reader;
use super::header::{Head, Kind, Sequence};
use super::paint::{self, Canvas, Painter};
use super::tables::{ESCAPE, Events, Tables, ZIGZAG};
use super::{Fields, canvas};
use crate::{Error, Picture, bits::Bits, bits::Codes, bits::Source};
use std::sync::Arc;

/// Which parts of the format a stream may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    /// MPEG-1 instead of MPEG-2. That knows nothing of the next three.
    pub old: bool,
    /// Macroblocks that treat the lines of two fields differently.
    pub interlaced: bool,
    /// Frames that come as two pictures, one for each field.
    pub fields: bool,
    /// Colors with as many lines as the brightness.
    pub tall: bool,
    /// Pictures between two others.
    pub between: bool,
    /// A coarseness of its own for each frequency.
    pub matrices: bool,
    /// Every frequency. Without it, a block has one value for all samples, and nothing is left
    /// that decoders may round differently.
    pub frequencies: bool,
}

/// A made-up stream.
pub struct Made {
    /// What the stream says about itself.
    pub config: Vec<u8>,
    /// One for each frame, in the order in which they are decoded.
    pub packets: Vec<Vec<u8>>,
    /// The frames in the order in which they are shown. Tall colors still have all lines.
    pub pictures: Vec<(Arc<Picture>, Fields)>,
    /// What it uses.
    pub parts: Parts,
}

impl Made {
    /// All of it in one piece, as FFmpeg reads it from a file without a container.
    pub fn stream(&self) -> Vec<u8> {
        let mut stream = self.config.clone();
        stream.extend(self.packets.iter().flatten());
        // FFmpeg waits for more unless it is told that this was all.
        stream.extend([0, 0, 1, 0xb7]);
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

    pub fn below(&mut self, limit: u64) -> u64 {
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
    /// Bits of the last byte that are still free. They stay zeros.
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
    parts: Parts,
    pen: Pen,
    before: Pen,
    tries: u32,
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
        // Only a rare one may be left.
        let right = codes.list.iter().find(|(.., value)| test(*value));
        let &(code, length, value) = right.ok_or(Error::Damaged)?;
        self.pen.write(code, length);
        Ok(value)
    }

    fn marker(&mut self, _zeros: u32) -> bool {
        false
    }

    fn begin(&mut self) {
        self.before = self.pen.clone();
        self.tries = 0;
    }

    fn again(&mut self) -> bool {
        self.tries += 1;
        self.pen = self.before.clone();
        assert!(self.tries < 20_000, "there is no way to go on");
        true
    }

    fn is_strict(&self) -> bool {
        true
    }
}

impl Reader for Author<'_> {
    fn step(
        &mut self,
        codes: &Events,
        first: bool,
        old: bool,
        test: impl Fn(u32, i32) -> bool,
    ) -> Result<Option<(u32, i32)>, Error> {
        for _ in 0..200 {
            let sign = 1 - 2 * self.dice.below(2) as i32;
            match self.dice.below(12) {
                0..3 if !first => break,
                3 => {
                    let run = self.dice.below(64).min(self.dice.below(64)) as u32;
                    let most = 1 << (1 + self.dice.below(if old { 8 } else { 11 }));
                    let level = sign * (1 + self.dice.below(most - 1) as i32);
                    if test(run, level) {
                        let (code, length) = ESCAPE;
                        self.pen.write(code, length);
                        self.pen.write(run, 6);
                        match (old, level) {
                            (false, _) => self.pen.write(level as u32 & 0xfff, 12),
                            (true, -127..128) => self.pen.write(level as u32 & 0xff, 8),
                            (true, 128..) => self.pen.write(level as u32, 16),
                            (true, _) => self.pen.write(0x8000 | level as u32 & 0xff, 16),
                        }
                        return Ok(Some((run, level)));
                    }
                }
                _ => {
                    let at = self.dice.below(codes.list.len() as u64) as usize;
                    let (code, length, run, level) = codes.list[at];
                    let signed = sign * level as i32;
                    if self.dice.one_in(1 << (length - 1).min(9)) && test(run, signed) {
                        if first && (run, level) == (0, 1) {
                            self.pen.write(1, 1);
                        } else {
                            self.pen.write(code, length);
                        }
                        self.pen.write(u32::from(sign < 0), 1);
                        return Ok(Some((run, signed)));
                    }
                }
            }
        }
        if first {
            return Err(Error::Damaged);
        }
        let (code, length) = codes.end;
        self.pen.write(code, length);
        Ok(None)
    }

    fn ends(&mut self) -> bool {
        self.dice.one_in(12)
    }

    fn is_even(&self) -> bool {
        !self.parts.frequencies
    }
}

/// Numbers for the frequencies, or a sign that nothing changes.
fn matrix(pen: &mut Pen, matrix: Option<[u8; 64]>) {
    pen.write(matrix.is_some().into(), 1);
    if let Some(matrix) = matrix {
        for place in ZIGZAG {
            pen.write(matrix[usize::from(place)].into(), 8);
        }
    }
}

/// Write what a stream says about itself, without its frequencies.
pub(super) fn describe(sequence: &Sequence, matrices: [Option<[u8; 64]>; 2]) -> Vec<u8> {
    let mut pen = Pen::start(super::SEQUENCE);
    pen.write(sequence.width as u32 % 4096, 12);
    pen.write(sequence.height as u32 % 4096, 12);
    pen.write(sequence.ratio, 4);
    pen.write(3, 4);
    pen.write(0x3_ffff, 18);
    pen.write(1, 1);
    pen.write(112 << 1, 11);
    for own in matrices {
        matrix(&mut pen, own);
    }
    let mut config = pen.bytes;
    if sequence.old {
        return config;
    }
    let mut pen = Pen::start(super::EXTENSION);
    pen.write(1, 4);
    pen.write(if sequence.tall { 0x85 } else { 0x48 }, 8);
    pen.write(sequence.progressive.into(), 1);
    pen.write(if sequence.tall { 2 } else { 1 }, 2);
    pen.write(sequence.width as u32 / 4096, 2);
    pen.write(sequence.height as u32 / 4096, 2);
    pen.write(0, 12);
    pen.write(1, 1);
    pen.write(0, 8);
    pen.write(sequence.prompt.into(), 1);
    pen.write(0, 7);
    config.extend(pen.bytes);
    if let Some([width, height]) = sequence.window {
        let mut pen = Pen::start(super::EXTENSION);
        pen.write(2, 4);
        pen.write(0b1011, 4);
        pen.write(0x05_06_07, 24);
        pen.write(width, 14);
        pen.write(1, 1);
        pen.write(height, 14);
        config.extend(pen.bytes);
    }
    config
}

/// Write the head of a group.
pub(super) fn group(closed: bool, broken: bool) -> Vec<u8> {
    let mut pen = Pen::start(super::GROUP);
    pen.write(1 << 12, 25);
    pen.write(closed.into(), 1);
    pen.write(broken.into(), 1);
    pen.bytes
}

/// Write the head of a picture.
pub(super) fn head(head: &Head) -> Vec<u8> {
    let mut pen = Pen::start(super::PICTURE);
    pen.write(head.number, 10);
    let (kind, sides) = match head.kind {
        Kind::Intra => (1, 0),
        Kind::Predicted => (2, 1),
        Kind::Between => (3, 2),
        Kind::Averages => (4, 0),
    };
    pen.write(kind, 3);
    pen.write(0xffff, 16);
    for side in 0..sides {
        pen.write(head.whole[side].into(), 1);
        pen.write(
            if head.extended {
                7
            } else {
                head.reach[side][0]
            },
            3,
        );
    }
    pen.write(0, 1);
    let mut bytes = pen.bytes;
    if !head.extended {
        return bytes;
    }
    let mut pen = Pen::start(super::EXTENSION);
    pen.write(8, 4);
    for reach in head.reach.as_flattened() {
        pen.write(*reach, 4);
    }
    pen.write(head.precision, 2);
    pen.write(head.lower.map_or(3, |lower| 1 + u32::from(lower)), 2);
    let flags = [
        head.upper_first,
        head.plain,
        head.helped,
        head.steep,
        head.other_codes,
        head.columns,
        head.repeated,
        head.at_once,
        head.at_once,
        false,
    ];
    for flag in flags {
        pen.write(flag.into(), 1);
    }
    bytes.extend(pen.bytes);
    bytes
}

impl Parts {
    /// All of them.
    pub const ALL: Self = Self {
        old: true,
        interlaced: true,
        fields: true,
        tall: true,
        between: true,
        matrices: true,
        frequencies: true,
    };

    fn pick(self, dice: &mut Dice) -> Self {
        let mut some = |allowed: bool| allowed && dice.one_in(2);
        let old = some(self.old);
        Self {
            old,
            interlaced: some(self.interlaced) && !old,
            fields: some(self.fields) && !old,
            tall: some(self.tall) && !old,
            between: some(self.between),
            matrices: some(self.matrices),
            frequencies: some(self.frequencies),
        }
    }
}

/// A stream on its way.
struct Studio<'a> {
    dice: &'a mut Dice,
    parts: Parts,
    tables: Tables,
    sequence: Sequence,
    /// The two last pictures that others are made from.
    older: Option<Arc<Picture>>,
    newer: Option<Arc<Picture>>,
}

impl Studio<'_> {
    /// Values for the head of a frame or a field that the format allows.
    fn head(&mut self, kind: Kind, lower: Option<bool>, at_once: bool, upper_first: bool) -> Head {
        let (parts, dice) = (self.parts, &mut *self.dice);
        let mut head = Head::new(kind);
        let sides = match kind {
            Kind::Predicted => 1,
            Kind::Between => 2,
            _ => 0,
        };
        // Most often about as far as a small picture is large.
        let mut far = |most: u64| (1 + dice.below(most).min(dice.below(most))) as u32;
        if parts.old {
            for side in 0..sides {
                head.reach[side] = [far(7); 2];
                // FFmpeg forgets this for macroblocks that are left out between two pictures.
                head.whole[side] = kind == Kind::Predicted && far(4) == 1;
            }
            return head;
        }
        let helped = far(6) == 5;
        for side in 0..sides.max(usize::from(helped)) {
            head.reach[side] = [far(9), far(9)];
        }
        for reach in head.reach.iter_mut().skip(sides.max(usize::from(helped))) {
            *reach = [15; 2];
        }
        Head {
            lower,
            precision: dice.below(4) as u32,
            upper_first,
            plain: lower.is_none() && (!parts.interlaced || at_once),
            helped,
            steep: dice.one_in(2),
            other_codes: dice.one_in(2),
            columns: dice.one_in(2),
            repeated: at_once && dice.one_in(4),
            at_once,
            extended: true,
            ..head
        }
    }

    /// Write a frame, or both of its fields.
    fn frame(&mut self, kind: Kind, place: u32) -> (Vec<u8>, Arc<Picture>, Fields) {
        let is_split = self.parts.fields && self.dice.one_in(2);
        let at_once = self.sequence.progressive || !is_split && self.dice.one_in(4);
        let mut upper_first = self.sequence.progressive || self.dice.one_in(2);
        let lower_first = is_split && !upper_first;
        // Fields come one after the other, so nothing has to say which is the first.
        upper_first &= !is_split;
        let mut packet = Vec::new();
        let picture = canvas(&mut Vec::new(), &self.sequence);
        let mut canvas = Canvas::new(picture);
        let mut fields = None;
        for second in 0..if is_split { 2 } else { 1 } {
            let kind = match kind {
                Kind::Intra if second > 0 && self.dice.one_in(2) => Kind::Predicted,
                kind => kind,
            };
            let lower = is_split.then_some(lower_first != (second > 0));
            let written = Head {
                number: place,
                ..self.head(kind, lower, at_once, upper_first)
            };
            fields.get_or_insert(written.fields(&self.sequence));
            packet.extend(head(&written));
            if self.parts.matrices && !self.parts.old && self.dice.one_in(3) {
                self.change_matrices(&mut packet);
            }
            let (older, newer) = (self.older.as_deref(), self.newer.as_deref());
            let task = Painter {
                sequence: &self.sequence,
                head: &written,
                tables: &self.tables,
                weights: &paint::weights(&self.sequence, &written),
                around: match kind {
                    Kind::Between => [older, newer],
                    _ => [newer, None],
                },
                second: second > 0 && kind != Kind::Between,
            };
            task.begin(&mut canvas);
            let (across, down) = self.sequence.size();
            let total = across * down / if is_split { 2 } else { 1 };
            while canvas.next < total {
                let row = canvas.next / across;
                let pen = Pen::start(row as u8 + 1);
                let mut author = Author {
                    dice: self.dice,
                    parts: self.parts,
                    before: pen.clone(),
                    pen,
                    tries: 0,
                };
                let done = task.slice(&mut author, row, &mut canvas);
                assert_eq!(done, Ok(()), "a made-up picture is whole");
                packet.extend(author.pen.bytes);
            }
        }
        let picture = Arc::new(canvas.picture);
        if kind != Kind::Between {
            self.older = self.newer.replace(Arc::clone(&picture));
        }
        let usual = Head::new(kind).fields(&self.sequence);
        (packet, picture, fields.unwrap_or(usual))
    }

    /// New numbers for the frequencies in front of a picture.
    fn change_matrices(&mut self, packet: &mut Vec<u8>) {
        let mut pen = Pen::start(super::EXTENSION);
        pen.write(3, 4);
        for color in [false, true] {
            for _ in 0..2 {
                let own = (self.dice.one_in(2) && (self.sequence.tall || !color))
                    .then(|| slope(self.dice));
                matrix(&mut pen, own);
            }
        }
        let mut bits = Bits::new(&pen.bytes[4..]);
        let read = bits
            .take(4)
            .and_then(|_| self.sequence.read_matrices(&mut bits, true));
        assert_eq!(read, Ok(()));
        packet.extend(pen.bytes);
    }
}

/// Numbers that grow with the frequency.
fn slope(dice: &mut Dice) -> [u8; 64] {
    let (first, across, down) = (8 + dice.below(24), dice.below(9), dice.below(9));
    std::array::from_fn(|at| (first + across * (at as u64 % 8) + down * (at as u64 / 8)) as u8)
}

/// Make up a stream of so many frames. The same seed gives the same one.
pub fn make(seed: u64, allowed: Parts, count: usize) -> Made {
    let dice = &mut Dice(seed);
    let parts = allowed.pick(dice);
    let progressive = !parts.interlaced && !parts.fields && (parts.old || dice.one_in(2));
    let mut size = |most: u64, step: u64| {
        let cut = step * dice.below(16 / step);
        (16 * (2 + dice.below(most - 1)) - cut) as usize
    };
    let mut width = size(6, 2);
    let mut height = size(5, if progressive { 2 } else { 4 });
    if dice.one_in(12) {
        // Wide enough that a part can begin beyond what one code can say.
        (width, height) = (16 * (34 + dice.below(40)) as usize, 32);
    }
    let blank = Sequence {
        width,
        height,
        ratio: 1 + dice.below(4) as u32,
        window: dice.one_in(2).then_some([width as u32, height as u32 / 2]),
        old: parts.old,
        progressive,
        tall: parts.tall,
        prompt: !parts.between && !parts.old && dice.one_in(2),
        matrices: [[0; 64]; 4],
    };
    let own = [(); 2].map(|()| (parts.matrices && dice.one_in(2)).then(|| slope(dice)));
    let config = describe(&blank, own);
    let sequence = Sequence::read(&mut Bits::new(&config[4..]));
    let Ok(Sequence { matrices, .. }) = sequence else {
        unreachable!("the head of a made-up stream is right");
    };
    let mut studio = Studio {
        dice,
        parts,
        tables: Tables::default(),
        sequence: Sequence { matrices, ..blank },
        older: None,
        newer: None,
    };

    let mut packets = Vec::new();
    let mut pictures = Vec::new();
    let mut waiting = None;
    let mut place = 0;
    while packets.len() < count {
        // A picture that others are made from, then those between it and the last one.
        let dice = &mut *studio.dice;
        let starts = studio.newer.is_none() || dice.one_in(6);
        let kind = if starts { Kind::Intra } else { Kind::Predicted };
        // Nothing is before the first ones, so they are made from the one after them alone.
        let gap = if parts.between {
            dice.below(3) as u32
        } else {
            0
        };
        let mut packet = Vec::new();
        if starts && studio.newer.is_some() && dice.one_in(2) {
            // The stream tells again what it is, and forgets all other numbers.
            packet.clone_from(&config);
            studio.sequence.matrices = matrices;
        }
        if starts {
            packet.extend(group(studio.newer.is_none(), false));
            place = 0;
        }
        let (bytes, picture, fields) = studio.frame(kind, place + gap);
        packet.extend(bytes);
        packets.push(packet);
        pictures.extend(waiting.replace((picture, fields)));
        for between in 0..gap {
            let (bytes, picture, fields) = studio.frame(Kind::Between, place + between);
            packets.push(bytes);
            pictures.push((picture, fields));
        }
        place += gap + 1;
    }
    pictures.extend(waiting);
    Made {
        config,
        packets,
        pictures,
        parts,
    }
}
