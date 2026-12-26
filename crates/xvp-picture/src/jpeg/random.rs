//! Made-up pictures that use every part of the format, to compare with other decoders.
//!
//! Cameras use few of the ways in which a picture can be stored. Here the decoder itself asks
//! for each value, and gets a random one that it accepts. So the picture is always correct, and
//! what the decoder made of it is known.

use super::bits::{Source, Step};
use super::codes::{Codes, REST, Use, signed};
use super::draft::{Draft, Room};
use super::header::{Frame, Part, Scan, Turn};
use super::paint::weave;
use super::tables::Tables;
use crate::{Error, Picture};

/// Which parts of the format a film may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    /// Scans that make a picture better.
    pub progressive: bool,
    /// Colors that are stored in any way, and brightness with less samples than colors. FFmpeg
    /// knows few of these, but `djpeg` sees the same.
    pub samplings: bool,
    /// Tables of its own, or none where the usual ones or the last ones count.
    pub tables: bool,
    /// Places where a decoder can begin again.
    pub restarts: bool,
    /// Scans with some of the components.
    pub scans: bool,
    /// Notes, bytes that only fill up, and more than one table in a segment.
    pub notes: bool,
    /// Pictures of two fields.
    pub fields: bool,
    /// Red, green and blue.
    pub rgb: bool,
    /// Also what FFmpeg reads in a way of its own:
    ///
    /// - It does not know the usual tables that say how coarse a picture is, and only the first
    ///   two of the usual codes.
    /// - It does not wait for a height that comes behind the first scan.
    /// - It does not look at the note that says which lines a field has. In an AVI file the
    ///   first one has the even lines, whatever it says. Progressive fields it mixes up.
    /// - Components that all have the same name are one and the same.
    pub odd: bool,
}

/// A made-up film.
pub struct Made {
    /// One for each picture.
    pub packets: Vec<Vec<u8>>,
    /// What they show.
    pub pictures: Vec<Picture>,
    /// How often each component occurs in a unit, across and down.
    pub often: Vec<[usize; 2]>,
    /// What it uses.
    pub parts: Parts,
}

/// Numbers that look random and are the same for the same seed.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ value >> 31
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for at in (1..items.len()).rev() {
            items.swap(at, self.below(at + 1));
        }
    }
}

/// Answers the questions of the decoder, and writes them down.
struct Author<'a> {
    dice: &'a mut Dice,
    bytes: &'a mut Vec<u8>,
    /// The bits of the byte that is not full yet, behind a one.
    byte: u32,
}

impl Author<'_> {
    fn write(&mut self, bits: u32, count: u32) {
        for place in (0..count).rev() {
            self.byte = self.byte << 1 | (bits >> place & 1);
            if self.byte > 0xff {
                self.bytes.push(self.byte as u8);
                if self.byte == 0x1ff {
                    self.bytes.push(0);
                }
                self.byte = 1;
            }
        }
    }

    /// Fill the last byte with ones.
    fn fill(&mut self) {
        while self.byte > 1 {
            self.write(1, 1);
        }
    }

    /// A code that passes a test, with what comes after it. Short ones are frequent, as in
    /// random bits.
    fn choose<T>(
        &mut self,
        codes: &Codes,
        mut try_one: impl FnMut(&mut Dice, u8) -> Option<(T, u32, u32)>,
    ) -> Result<T, Error> {
        let list = codes.list();
        for _ in 0..1000 {
            let (code, length, symbol) = self.dice.pick(&list);
            if self.dice.one_in(1 << (length - 1).min(7))
                && let Some((value, bits, count)) = try_one(self.dice, symbol)
            {
                self.write(code, length);
                self.write(bits, count);
                return Ok(value);
            }
        }
        // One that says that there is nothing always fits.
        for (code, length, symbol) in list {
            if let Some((value, bits, count)) = try_one(self.dice, symbol) {
                self.write(code, length);
                self.write(bits, count);
                return Ok(value);
            }
        }
        Err(Error::Damaged)
    }
}

impl Source for Author<'_> {
    const IS_MADE_UP: bool = true;

    fn difference(&mut self, codes: &Codes, test: impl Fn(i32) -> bool) -> Result<i32, Error> {
        self.choose(codes, |dice, size| {
            let size = u32::from(size);
            let bits = dice.below(1 << size) as u32;
            let value = signed(bits, size);
            test(value).then_some((value, bits, size))
        })
    }

    fn step(&mut self, codes: &Codes, test: impl Fn(Step) -> bool) -> Result<Step, Error> {
        self.choose(codes, |dice, symbol| {
            let (zeros, size) = (u32::from(symbol >> 4), u32::from(symbol & 15));
            let bits = dice.below(1 << size) as u32;
            let step = match (zeros, size) {
                (0, 0) => Step {
                    zeros: REST,
                    value: 0,
                },
                (1..15, 0) => return None,
                _ => Step {
                    zeros,
                    value: signed(bits, size),
                },
            };
            test(step).then_some((step, bits, size))
        })
    }

    fn symbol(&mut self, codes: &Codes, test: impl Fn(u8) -> bool) -> Result<u8, Error> {
        self.choose(codes, |_, symbol| test(symbol).then_some((symbol, 0, 0)))
    }

    fn take(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        let (first, limit) = (self.dice.next() as u32, 1 << count);
        let mut all = (0..limit).map(|i| first.wrapping_add(i) % limit);
        let bits = all.find(|bits| test(*bits)).ok_or(Error::Damaged)?;
        self.write(bits, count);
        Ok(bits)
    }

    fn is_within(&self) -> bool {
        true
    }

    fn restart(&mut self, number: usize) -> Option<usize> {
        self.fill();
        self.bytes.extend([0xff, 0xd0 + (number % 8) as u8]);
        Some(0)
    }
}

/// Codes for some symbols, with random lengths. The first symbols get the shortest ones.
fn random_codes(dice: &mut Dice, symbols: &[u8], task: Use) -> Codes {
    // Every split of a code makes two. One of the longest stays free, because no code may
    // consist of ones.
    let mut lengths = vec![0_usize];
    let is_deep = dice.one_in(3);
    while lengths.len() <= symbols.len() {
        let at = if is_deep && dice.one_in(3) {
            let open = (0..lengths.len()).filter(|at| lengths[*at] < 16);
            open.max_by_key(|at| lengths[*at]).unwrap_or(0)
        } else {
            dice.below(lengths.len())
        };
        // The rest has to fit as well.
        let least = lengths
            .iter()
            .map(|length| 1_u32 << (16 - length))
            .sum::<u32>();
        debug_assert_eq!(least, 1 << 16);
        if lengths[at] < 16 {
            lengths[at] += 1;
            lengths.push(lengths[at]);
        }
    }
    lengths.sort_unstable();
    lengths.pop();
    let mut counts = [0; 16];
    lengths.iter().for_each(|length| counts[length - 1] += 1);
    Codes::new(&counts, symbols, task).unwrap_or_default()
}

/// Write a segment.
fn write(bytes: &mut Vec<u8>, name: u8, body: &[u8]) {
    bytes.extend([0xff, name]);
    bytes.extend((body.len() as u16 + 2).to_be_bytes());
    bytes.extend(body);
}

/// How often each component occurs in a unit.
fn sampling(dice: &mut Dice, parts: Parts) -> Vec<[usize; 2]> {
    // The usual ones, which FFmpeg knows as well: 4:2:0, 4:2:2, 4:4:4, 4:4:0, 4:1:1 and gray.
    let usual = [[2, 2], [2, 1], [1, 1], [1, 2], [4, 1]];
    if !parts.samplings {
        return match dice.below(6) {
            5 => vec![[1, 1]],
            kind => vec![usual[kind], [1, 1], [1, 1]],
        };
    }
    loop {
        let mut any = || {
            [
                dice.pick(&[1, 1, 2, 2, 3, 4]),
                dice.pick(&[1, 1, 2, 2, 3, 4]),
            ]
        };
        let all = vec![any(), any(), any()];
        let whole = |way: usize| {
            let most = all.iter().map(|often| often[way]).max().unwrap_or(1);
            all.iter().all(|often| most % often[way] == 0)
        };
        if whole(0) && whole(1) {
            return all;
        }
    }
}

/// Scans that bring all of a picture, each frequency bit by bit: clause G.1.1.1.
fn better_scans(dice: &mut Dice, count: usize, fits: bool) -> Vec<Scan> {
    let turn = |part: usize| Turn {
        part,
        averages: 0,
        rest: 0,
    };
    let scan = |parts: &[usize], band, before, after| Scan {
        turns: parts.iter().map(|part| turn(*part)).collect(),
        band,
        before,
        after,
    };
    // Rows of scans, each of which has to stay in its order. They begin after the averages.
    let mut rows: Vec<Vec<Scan>> = Vec::new();
    let all: Vec<_> = (0..count).collect();
    let low = dice.below(4) as u32;
    let mut first = Vec::new();
    let mut averages = Vec::new();
    let together = count > 1 && fits && dice.one_in(2);
    let groups: Vec<&[usize]> = if together {
        vec![&all]
    } else {
        all.chunks(1).collect()
    };
    for group in groups {
        first.push(scan(group, [0, 0], None, low));
        averages.push(
            (0..low)
                .rev()
                .map(|low| scan(group, [0, 0], Some(low + 1), low))
                .collect(),
        );
    }
    rows.append(&mut averages);
    for part in 0..count {
        let mut from = 1;
        while from < 64 {
            let to = if dice.one_in(3) {
                63
            } else {
                from + dice.below(64 - from)
            };
            let low = dice.below(5) as u32;
            let mut row = vec![scan(&[part], [from, to], None, low)];
            row.extend(
                (0..low)
                    .rev()
                    .map(|low| scan(&[part], [from, to], Some(low + 1), low)),
            );
            // Nobody has to send all of it.
            if !dice.one_in(5) {
                rows.push(row);
            }
            from = to + 1;
        }
    }
    dice.shuffle(&mut first);
    let mut scans = first;
    let mut rows: Vec<_> = rows.into_iter().map(Vec::into_iter).collect();
    while !rows.is_empty() {
        let at = dice.below(rows.len());
        match rows[at].next() {
            Some(scan) => scans.push(scan),
            None => drop(rows.remove(at)),
        }
    }
    scans.truncate(90);
    scans
}

/// Scans that have all of some components.
fn whole_scans(dice: &mut Dice, count: usize, fits: bool, parts: Parts) -> Vec<Scan> {
    let mut all: Vec<_> = (0..count).collect();
    let alone = |all: &[usize]| all.iter().map(|part| vec![*part]).collect();
    let groups: Vec<Vec<usize>> = match dice.below(4) {
        0 if parts.scans && count > 1 => {
            // The order of scans is free, but not that of components in a scan.
            dice.shuffle(&mut all);
            alone(&all)
        }
        1 if parts.scans && count > 2 => vec![vec![0], vec![1, 2]],
        2 if parts.scans && count > 2 && fits => vec![vec![0, 1], vec![2]],
        _ if fits => vec![all],
        _ => alone(&all),
    };
    let scan = |group: Vec<usize>| Scan {
        turns: group
            .into_iter()
            .map(|part| Turn {
                part,
                averages: 0,
                rest: 0,
            })
            .collect(),
        band: [0, 63],
        before: None,
        after: 0,
    };
    groups.into_iter().map(scan).collect()
}

/// What stays from one picture to the next.
struct Studio<'a> {
    dice: &'a mut Dice,
    parts: Parts,
    tables: Tables,
    /// The tables that a decoder has without the film: codes for averages and for the rest.
    /// FFmpeg only knows two of each.
    known: [[bool; 4]; 2],
}

impl Studio<'_> {
    /// Notes, and bytes that only fill up.
    fn note(&mut self, bytes: &mut Vec<u8>) {
        if !self.parts.notes || !self.dice.one_in(3) {
            return;
        }
        let name = self.dice.pick(&[0xe1, 0xe2, 0xe5, 0xed, 0xef, 0xfe]);
        // What looks like a picture inside of a note is not one.
        let mut body = vec![0xff, 0xd8, 0xff, 0xda, 0, 4, 0xff, 0xd9];
        body.truncate(self.dice.below(9));
        for _ in 0..self.dice.below(3) {
            bytes.push(0xff);
        }
        write(bytes, name, &body);
    }

    /// Write tables that say how coarse each frequency is.
    fn steps(&mut self, bytes: &mut Vec<u8>, used: &[usize], is_baseline: bool) {
        let mut body = Vec::new();
        for &table in used {
            let kind = self.dice.below(4);
            let (first, slope) = (1 + self.dice.below(20), self.dice.below(6));
            let steps = std::array::from_fn(|at| match kind {
                0 => 1 + self.dice.below(255) as u16,
                1 if !is_baseline => 1 + self.dice.below(1000) as u16,
                2 => 1,
                _ => (first + slope * at / 2) as u16,
            });
            self.tables.steps[table] = steps;
            let is_wide =
                steps.iter().any(|step| *step > 255) || !is_baseline && self.dice.one_in(3);
            body.push((u8::from(is_wide) << 4) | table as u8);
            for step in steps {
                let both = step.to_be_bytes();
                body.extend(if is_wide { &both[..] } else { &both[1..] });
            }
            if !self.parts.notes || self.dice.one_in(2) {
                write(bytes, 0xdb, &std::mem::take(&mut body));
            }
        }
        if !body.is_empty() {
            write(bytes, 0xdb, &body);
        }
    }

    /// Write codes for the averages, or for the rest.
    fn codes(&mut self, bytes: &mut Vec<u8>, task: Use, table: usize, is_better: bool) {
        let mut symbols: Vec<u8> = match task {
            Use::Averages => (0..12).collect(),
            Use::Rest => (0..=255)
                .filter(|symbol| {
                    let (zeros, size) = (symbol >> 4, symbol & 15);
                    size <= 10 && (size > 0 || zeros == 0 || zeros == 15 || is_better)
                })
                .collect(),
        };
        self.dice.shuffle(&mut symbols);
        if task == Use::Rest {
            // Few of them are enough, if a block can end.
            let count = 2 + self.dice.below(symbols.len() - 2);
            symbols.truncate(count);
            symbols.retain(|symbol| *symbol != 0);
            symbols.insert(self.dice.below(symbols.len().min(6)), 0);
        }
        let codes = random_codes(self.dice, &symbols, task);
        let mut body = vec![(u8::from(task == Use::Rest) << 4) | table as u8];
        let list = codes.list();
        body.extend(
            (1..=16).map(|length| list.iter().filter(|code| code.1 == length).count() as u8),
        );
        body.extend(list.iter().map(|code| code.2));
        write(bytes, 0xc4, &body);
        self.known[usize::from(task == Use::Rest)][table] = true;
        match task {
            Use::Averages => self.tables.averages[table] = codes,
            Use::Rest => self.tables.rest[table] = codes,
        }
    }

    /// Make up a picture and write it down.
    fn picture(&mut self, frame: &Frame, is_rgb: bool, field: Option<usize>) -> (Vec<u8>, Picture) {
        let parts = self.parts;
        let mut bytes = vec![0xff, 0xd8];
        if let Some(field) = field {
            let mut note = b"AVI1".to_vec();
            note.resize(14, 0);
            note[4] = 1 + field as u8;
            write(&mut bytes, 0xe0, &note);
        }
        if is_rgb {
            write(&mut bytes, 0xee, b"Adobe\0\x64\0\0\0\0\0");
        }
        self.note(&mut bytes);
        let mut frame = frame.clone();
        let can_progress = parts.progressive && (parts.odd || !parts.fields);
        frame.progressive = can_progress && self.dice.one_in(2);
        let is_baseline = !frame.progressive && self.dice.one_in(2);
        // Baseline pictures have no more than two tables of each kind.
        let tables = if is_baseline { 2 } else { 4 };
        for part in &mut frame.parts {
            part.steps = if parts.tables {
                self.dice.below(4)
            } else {
                part.steps
            };
        }
        let mut used: Vec<_> = frame.parts.iter().map(|part| part.steps).collect();
        used.sort_unstable();
        used.dedup();
        // Without any table of its own, a film has the usual ones all the time. FFmpeg does not
        // know those that say how coarse something is.
        let is_new = |studio: &mut Self| parts.tables && !studio.dice.one_in(3);
        if !parts.odd || is_new(self) {
            self.steps(&mut bytes, &used, is_baseline);
        }
        self.note(&mut bytes);

        let name = match (frame.progressive, is_baseline) {
            (true, _) => 0xc2,
            (_, true) => 0xc0,
            _ => 0xc1,
        };
        let is_late = parts.odd && self.dice.one_in(4);
        let lines = |frame: &Frame| (frame.height as u16).to_be_bytes();
        let mut body = vec![8];
        body.extend(if is_late { [0, 0] } else { lines(&frame) });
        body.extend((frame.width as u16).to_be_bytes());
        body.push(frame.parts.len() as u8);
        for part in &frame.parts {
            let often = (part.often[0] << 4 | part.often[1]) as u8;
            body.extend([part.name, often, part.steps as u8]);
        }
        write(&mut bytes, name, &body);

        let interval = if parts.restarts && self.dice.one_in(2) {
            1 + self.dice.below(3 * frame.units()[0])
        } else {
            0
        };
        if interval > 0 {
            write(&mut bytes, 0xdd, &(interval as u16).to_be_bytes());
        }
        let blocks: usize = frame
            .parts
            .iter()
            .map(|part| part.often[0] * part.often[1])
            .sum();
        let (count, fits) = (frame.parts.len(), blocks <= 10);
        let scans = if frame.progressive {
            better_scans(self.dice, count, fits)
        } else {
            whole_scans(self.dice, count, fits, parts)
        };
        let canvas = Picture::new(frame.width, frame.height);
        let mut draft = Draft::new(frame.clone(), is_rgb, canvas, Room::default());
        for (number, mut scan) in scans.into_iter().enumerate() {
            self.note(&mut bytes);
            for at in 0..scan.turns.len() {
                let part = scan.turns[at].part;
                let mut table = |usual: usize| match parts.tables {
                    true => self.dice.below(tables),
                    false => usual,
                };
                (scan.turns[at].averages, scan.turns[at].rest) =
                    (table(part.min(1)), table(part.min(1)));
                let turn = scan.turns[at];
                // Codes for bits that make a picture better are never the usual ones.
                let needs = frame.progressive || !self.known[1][turn.rest];
                if (is_new(self) || needs) && scan.band[1] > 0 {
                    self.codes(&mut bytes, Use::Rest, turn.rest, frame.progressive);
                }
                let needs = !parts.tables && frame.progressive || !self.known[0][turn.averages];
                if (is_new(self) || needs) && scan.band[0] == 0 && scan.before.is_none() {
                    self.codes(&mut bytes, Use::Averages, turn.averages, false);
                }
            }
            let mut body = vec![scan.turns.len() as u8];
            for turn in &scan.turns {
                // What a scan has no use for is zero. The lower bits of averages have no codes.
                let has_averages = scan.band[0] == 0 && scan.before.is_none();
                let averages = if has_averages { turn.averages } else { 0 };
                let rest = if scan.band[1] == 0 { 0 } else { turn.rest };
                body.extend([frame.parts[turn.part].name, (averages << 4 | rest) as u8]);
            }
            let high = scan.before.unwrap_or(0);
            body.extend(scan.band.map(|at| at as u8));
            body.push((high << 4 | scan.after) as u8);
            write(&mut bytes, 0xda, &body);
            let mut author = Author {
                dice: self.dice,
                bytes: &mut bytes,
                byte: 1,
            };
            let done = draft.scan(&mut author, &scan, &self.tables, interval);
            assert_eq!(done, Ok(()), "a scan that nobody would write");
            author.fill();
            if number == 0 && is_late {
                write(&mut bytes, 0xdc, &lines(&frame));
            }
        }
        self.note(&mut bytes);
        bytes.extend([0xff, 0xd9]);
        let (picture, is_damaged, _) = draft.finish(None);
        assert!(!is_damaged, "a made-up picture has no holes");
        (bytes, picture)
    }
}

impl Parts {
    /// All of them.
    pub const ALL: Self = Self {
        progressive: true,
        samplings: true,
        tables: true,
        restarts: true,
        scans: true,
        notes: true,
        fields: true,
        rgb: true,
        odd: true,
    };

    /// All that FFmpeg reads as the standard says.
    pub const PLAIN: Self = Self {
        samplings: false,
        odd: false,
        ..Self::ALL
    };

    fn pick(self, dice: &mut Dice) -> Self {
        let mut some = |is_allowed: bool| dice.one_in(2) && is_allowed;
        Self {
            progressive: some(self.progressive),
            samplings: some(self.samplings),
            tables: some(self.tables),
            restarts: some(self.restarts),
            scans: some(self.scans),
            notes: some(self.notes),
            fields: some(self.fields),
            rgb: some(self.rgb),
            odd: some(self.odd),
        }
    }
}

/// Make up a film of so many pictures. The same seed gives the same one.
pub fn make(seed: u64, allowed: Parts, count: usize) -> Made {
    let dice = &mut Dice(seed);
    let parts = allowed.pick(dice);
    let mut often = sampling(dice, parts);
    if parts.rgb {
        often = vec![if parts.samplings { often[0] } else { [1, 1] }; 3];
    }
    let most = |way: usize| often.iter().map(|often| often[way]).max().unwrap_or(1);
    let (across, down) = (most(0), most(1));
    // A few units, the last of which are not full.
    let mut side =
        |most: usize| 8 * most * dice.below((8 / most).max(2)) + 1 + dice.below(8 * most);
    let (width, height) = (side(across), side(down));
    // FFmpeg does not take a single line for a field.
    let height = if parts.fields && !parts.odd {
        height.max(2)
    } else {
        height
    };
    // Some cameras give the same name to all of them, though the standard does not allow it.
    // Only one scan with all of them can do without different names.
    let all = [[1, 2, 3], [0, 1, 2], *b"YUV", [7, 7, 7]];
    let names = dice.pick(if parts.odd { &all } else { &all[..3] });
    let blocks: usize = often.iter().map(|often| often[0] * often[1]).sum();
    let is_one = !parts.scans && !parts.progressive && blocks <= 10;
    let list = often.iter().zip(names).enumerate();
    let frame = Frame {
        width,
        height,
        progressive: false,
        parts: list
            .map(|(at, (often, name))| Part {
                name: if is_one { name } else { at as u8 + 1 },
                often: *often,
                steps: at.min(1),
            })
            .collect(),
    };
    // The note says which lines come first. FFmpeg does not look at it.
    let first = if parts.odd { dice.below(2) } else { 1 };
    let mut studio = Studio {
        dice,
        parts,
        tables: Tables::default(),
        known: [[true, true, parts.odd, parts.odd]; 2],
    };
    let (mut packets, mut pictures) = (Vec::new(), Vec::new());
    for _ in 0..count {
        if !parts.fields {
            let (packet, picture) = studio.picture(&frame, parts.rgb, None);
            packets.push(packet);
            pictures.push(picture);
            continue;
        }
        let [one, two] = [first, 1 - first].map(|f| studio.picture(&frame, parts.rgb, Some(f)));
        let mut fields = [&one.1, &two.1];
        fields.rotate_left(first);
        pictures.push(weave(fields, Picture::new(width, 2 * height)));
        packets.push([one.0, two.0].concat());
    }
    Made {
        packets,
        pictures,
        often,
        parts,
    }
}
