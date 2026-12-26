//! A picture on its way: the scans that make it, and what is left to do after them.

use super::bits::Source;
use super::codes::Codes;
use super::header::{Frame, Scan};
use super::paint::{Fit, Hole, conceal, mix};
use super::scan::{Better, Block, is_flat, run, whole};
use super::tables::{Tables, ZIGZAG};
use super::transform::invert;
use crate::{Error, Picture, Plane};

/// So many blocks can the scans of one picture have together. A scan costs a look at every
/// block, even if there is almost nothing in its data. This is enough for ten scans of the
/// largest picture with all of its colors.
const LOOKS: usize = 1 << 24;

/// Memory that one picture leaves for the next one.
#[derive(Default)]
pub(super) struct Room {
    /// Components that are not stored as a [`Picture`] has them.
    pub planes: [Plane; 3],
    /// The frequencies of every component, until the last scan has made them better.
    pub blocks: [Vec<Block>; 3],
}

/// See the [module](self).
pub(super) struct Draft {
    frame: Frame,
    is_rgb: bool,
    picture: Picture,
    room: Room,
    /// How coarse each component is. It counts what was so when its first scan began.
    steps: [Option<[u16; 64]>; 3],
    /// Whether a scan had the averages of a component. All others only make them better.
    has_averages: [bool; 3],
    looks: usize,
    holes: Vec<Hole>,
    /// Whether something is wrong that leaves no hole.
    is_damaged: bool,
}

/// A component that a scan reads.
struct Lane<'a> {
    part: usize,
    codes: [&'a Codes; 2],
    steps: &'a [u16; 64],
    /// How many blocks of it a unit has, across and down.
    often: [usize; 2],
}

/// Keep memory for exactly so many. A damaged size can ask for hundreds of times as much as a
/// film needs, and nothing of that should stay.
fn fit<T: Copy>(all: &mut Vec<T>, count: usize, value: T) {
    if all.len() != count {
        *all = vec![value; count];
    }
}

/// Write eight lines of a block. Those beyond the plane only fill up the last unit.
#[inline(always)]
fn put(plane: &mut Plane, [x, y]: [usize; 2], samples: &[[u8; 8]; 8]) {
    let stride = plane.stride;
    let from = 8 * (y * stride + x);
    if 8 * x >= stride {
        return;
    }
    let Some(area) = plane.samples.get_mut(from..) else {
        return;
    };
    for (line, samples) in area.chunks_mut(stride).zip(samples) {
        if let Some(line) = line.first_chunk_mut() {
            *line = *samples;
        }
    }
}

impl Draft {
    /// Begin with what a picture says about itself, on an old one of the same size.
    pub fn new(frame: Frame, is_rgb: bool, picture: Picture, mut room: Room) -> Self {
        let units = frame.units();
        for (index, part) in frame.parts.iter().enumerate() {
            let [across, down] = [0, 1].map(|way| units[way] * part.often[way]);
            let is_apart = is_rgb || !Fit::new(&frame, index).is_same();
            let plane = &mut room.planes[index];
            plane.stride = 8 * across;
            fit(
                &mut plane.samples,
                if is_apart { 64 * across * down } else { 0 },
                128,
            );
            let blocks = &mut room.blocks[index];
            fit(
                blocks,
                if frame.progressive { across * down } else { 0 },
                [0; 64],
            );
            blocks.fill([0; 64]);
        }
        Self {
            frame,
            is_rgb,
            picture,
            room,
            steps: [None; 3],
            has_averages: [false; 3],
            looks: 0,
            holes: Vec::new(),
            is_damaged: false,
        }
    }

    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// The blocks of a component that belong to the picture, across and down.
    fn blocks(&self, part: usize) -> [usize; 2] {
        let size = self.frame.size(&self.frame.parts[part]);
        size.map(|samples| samples.div_ceil(8))
    }

    /// The units of a scan, across and down: clause A.2. A component alone has no more blocks
    /// than it needs.
    pub fn units(&self, scan: &Scan) -> [usize; 2] {
        match &scan.turns[..] {
            [turn] => self.blocks(turn.part),
            _ => self.frame.units(),
        }
    }

    /// Whether a component belongs into the plane of the picture as it is.
    fn is_direct(&self, part: usize) -> bool {
        !self.is_rgb && Fit::new(&self.frame, part).is_same()
    }

    /// Decode a scan.
    pub fn scan(
        &mut self,
        bits: &mut impl Source,
        scan: &Scan,
        tables: &Tables,
        interval: usize,
    ) -> Result<(), Error> {
        for turn in &scan.turns {
            let table = self.frame.parts[turn.part].steps;
            self.steps[turn.part].get_or_insert(tables.steps[table]);
        }
        let steps = self.steps;
        let is_alone = scan.turns.len() == 1;
        let lanes = scan.turns.iter().filter_map(|turn| {
            Some(Lane {
                part: turn.part,
                codes: [&tables.averages[turn.averages], &tables.rest[turn.rest]],
                steps: steps[turn.part].as_ref()?,
                often: match is_alone {
                    true => [1, 1],
                    false => self.frame.parts[turn.part].often,
                },
            })
        });
        let lanes: Vec<_> = lanes.collect();
        let [across, down] = self.units(scan);
        let total = across * down;
        let blocks = lanes.iter().map(|lane| lane.often[0] * lane.often[1]);
        self.looks += total * blocks.sum::<usize>();
        if self.looks > LOOKS {
            return Err(Error::Damaged);
        }
        let has_averages = scan.band[0] == 0 && scan.before.is_none();
        for turn in &scan.turns {
            self.has_averages[turn.part] |= has_averages;
        }
        let missing = if self.frame.progressive {
            self.better(bits, scan, &lanes, [across, total], interval)
        } else {
            self.whole(bits, &lanes, [across, total], interval)
        };
        self.is_damaged |= !missing.is_empty();
        // What a later scan would have made better is worse than it could be, but not a hole.
        if !has_averages {
            return Ok(());
        }
        let mut planes = [self.is_rgb; 3];
        scan.turns.iter().for_each(|turn| planes[turn.part] = true);
        let most = self.frame.most().map(|most| 8 * most);
        let unit = match &scan.turns[..] {
            [turn] => Fit::new(&self.frame, turn.part).block(),
            _ => most,
        };
        self.holes.extend(missing.into_iter().map(|units| Hole {
            planes,
            unit,
            across,
            units,
        }));
        Ok(())
    }

    /// Decode a scan that has all of its blocks.
    fn whole(
        &mut self,
        bits: &mut impl Source,
        lanes: &[Lane],
        [across, total]: [usize; 2],
        interval: usize,
    ) -> Vec<std::ops::Range<usize>> {
        let direct = [0, 1, 2].map(|part| part < self.frame.parts.len() && self.is_direct(part));
        let [one, two, three] = &mut self.picture.planes;
        let [four, five, six] = &mut self.room.planes;
        let mut planes = [
            if direct[0] { one } else { four },
            if direct[1] { two } else { five },
            if direct[2] { three } else { six },
        ];
        let mut block = [0; 64];
        run(bits, total, interval, |bits, state, at, _| {
            let (x, y) = (at % across, at / across);
            for (turn, lane) in lanes.iter().enumerate() {
                let plane = &mut *planes[lane.part % 3];
                for down in 0..lane.often[1] {
                    for right in 0..lane.often[0] {
                        block = [0; 64];
                        let last = whole(bits, state, turn, lane.codes, lane.steps, &mut block)?;
                        let place = [x * lane.often[0] + right, y * lane.often[1] + down];
                        put(plane, place, &invert(&block, last));
                    }
                }
            }
            Ok(1)
        })
    }

    /// Decode a scan that makes the picture better.
    fn better(
        &mut self,
        bits: &mut impl Source,
        scan: &Scan,
        lanes: &[Lane],
        [across, total]: [usize; 2],
        interval: usize,
    ) -> Vec<std::ops::Range<usize>> {
        let codes: Vec<_> = lanes.iter().map(|lane| lane.codes).collect();
        let coarsest = |lane: &Lane| lane.steps.iter().max().copied().unwrap_or(1);
        let better = Better {
            scan,
            codes: &codes,
            coarsest: lanes.iter().map(coarsest).max().unwrap_or(1).into(),
        };
        // A component has as many blocks in a line as all units need.
        let units = self.frame.units()[0];
        let parts = &self.frame.parts;
        let blocks = &mut self.room.blocks;
        run(bits, total, interval, |bits, state, at, left| {
            let (x, y) = (at % across, at / across);
            if let ([lane], true) = (lanes, scan.band[0] > 0) {
                let line = units * parts[lane.part].often[0];
                let block = blocks[lane.part].get_mut(y * line + x);
                let block = block.ok_or(Error::Damaged)?;
                let before = *block;
                let result = better.band(bits, state, block, left);
                if result.is_err() {
                    // What broken data has made of it is worse than what was there.
                    *block = before;
                }
                return result;
            }
            for (turn, lane) in lanes.iter().enumerate() {
                let line = units * parts[lane.part].often[0];
                for down in 0..lane.often[1] {
                    for right in 0..lane.often[0] {
                        let place = (y * lane.often[1] + down) * line + x * lane.often[0] + right;
                        let block = blocks[lane.part].get_mut(place).ok_or(Error::Damaged)?;
                        better.average(bits, state, turn, block)?;
                    }
                }
            }
            Ok(1)
        })
    }

    /// Turn the frequencies of a component into samples, now that nothing follows.
    fn develop(&mut self, part: usize) {
        let Some(steps) = self.steps[part] else {
            return;
        };
        let mut places = [0_u16; 64];
        for (place, step) in ZIGZAG.into_iter().zip(steps) {
            places[usize::from(place) % 64] = step;
        }
        let is_direct = self.is_direct(part);
        let line = self.frame.units()[0] * self.frame.parts[part].often[0];
        let [across, down] = self.blocks(part);
        let plane = if is_direct {
            &mut self.picture.planes[part]
        } else {
            &mut self.room.planes[part]
        };
        let lines = self.room.blocks[part].chunks(line.max(1));
        for (y, blocks) in lines.enumerate().take(down) {
            for (x, block) in blocks.iter().enumerate().take(across) {
                let mut worth = [0; 64];
                for (worth, (value, step)) in worth.iter_mut().zip(block.iter().zip(&places)) {
                    *worth = value.wrapping_mul(*step as i16);
                }
                let last = if is_flat(block) { 0 } else { 63 };
                put(plane, [x, y], &invert(&worth, last));
            }
        }
    }

    /// The finished picture, and whether some of it is missing. That shows the last one.
    pub fn finish(mut self, last: Option<&Picture>) -> (Picture, bool, Room) {
        let count = self.frame.parts.len();
        for part in 0..count {
            if self.frame.progressive {
                self.develop(part);
            }
            if !self.has_averages[part] {
                // No scan has it, or only details without anything below them.
                let mut planes = [self.is_rgb; 3];
                planes[part] = true;
                self.holes.push(Hole {
                    planes,
                    unit: [self.picture.width, self.picture.height].map(|n| n.next_multiple_of(16)),
                    across: 1,
                    units: 0..1,
                });
            }
        }
        if self.is_rgb {
            mix(&self.room.planes, &mut self.picture);
        } else {
            for (part, plane) in self.picture.planes.iter_mut().enumerate().take(count) {
                let fit = Fit::new(&self.frame, part);
                if !fit.is_same() {
                    let size = self.frame.size(&self.frame.parts[part]);
                    fit.apply(&self.room.planes[part], size, plane);
                }
            }
        }
        for plane in &mut self.picture.planes[count..] {
            plane.samples.fill(128);
        }
        for hole in &self.holes {
            conceal(&mut self.picture, last, hole);
        }
        let is_damaged = self.is_damaged || !self.holes.is_empty();
        (self.picture, is_damaged, self.room)
    }
}
