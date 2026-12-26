//! The subtitles of European television, by the standard EN 300 743.
//!
//! A *page* names the regions of the screen that are to be seen. A *region* is an area with
//! a background, on which objects are painted, and it has a list of colors. All of that
//! stays until a page begins anew, so that a later packet only sends what is different. A
//! page also says after how many seconds it is over if nothing else comes.

use super::{
    picture::{Color, Colors, Dots, Effort, MOST, Picture, Plane, color, multiplied},
    pictures::Screen,
};
use crate::time::Time;

/// More regions than this do not fit on a screen.
const REGIONS: usize = 32;
/// The most objects of a region.
const OBJECTS: usize = 256;
/// The size of a screen, unless the stream names another one.
const SCREEN: (u32, u32) = (720, 576);

/// An area with its own colors.
struct Region {
    id: u8,
    /// Bits for each pixel: 2, 4 or 8.
    depth: u8,
    palette: u8,
    dots: Dots,
    /// The objects on it, and where they lie.
    objects: Vec<(u16, usize, usize)>,
}

/// The colors for pixels of 2, 4 and 8 bits.
struct Palette {
    id: u8,
    two: [Color; 4],
    four: [Color; 16],
    eight: Box<Colors>,
}

/// What is to be seen: a region and its upper left corner, each.
struct Page {
    /// In seconds.
    lasts: u8,
    regions: Vec<(u8, usize, usize)>,
}

/// See the [module](self).
pub struct Reader {
    film: Option<f64>,
    /// The page of this track, and one that several tracks share.
    pages: Option<[u16; 2]>,
    size: (u32, u32),
    /// Where the window for subtitles begins on the screen.
    window: (usize, usize),
    page: Option<Page>,
    regions: Vec<Region>,
    palettes: Vec<Palette>,
    effort: Effort,
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..)?.first_chunk()?;
    Some(u16::from_be_bytes(*bytes))
}

impl Reader {
    /// The description has the numbers of both pages, if it is there.
    pub fn new(description: &[u8], film: Option<f64>) -> Self {
        let pages = (half(description, 0), half(description, 2));
        Self {
            film,
            pages: match pages {
                (Some(own), Some(shared)) => Some([own, shared]),
                _ => None,
            },
            size: SCREEN,
            window: (0, 0),
            page: None,
            regions: Vec::new(),
            palettes: Vec::new(),
            effort: Effort::default(),
        }
    }

    /// Forget all that has come.
    pub fn restart(&mut self) {
        *self = Self {
            pages: self.pages,
            ..Self::new(&[], self.film)
        };
    }

    /// Take the next packet, which counts from `start` on.
    pub fn read(&mut self, data: &[u8], start: Time, end: Option<Time>) -> Vec<Screen> {
        self.effort = Effort::default();
        let mut screens = Vec::new();
        // A broadcast puts a number for this kind of data in front.
        let mut rest = data.strip_prefix(&[0x20, 0]).unwrap_or(data);
        let mut news = false;
        while let [0x0f, kind, page @ .., _, _] =
            rest.first_chunk::<6>().copied().unwrap_or_default()
        {
            let size = half(rest, 4).unwrap_or_default();
            let Some((body, next)) = rest[6..].split_at_checked(size.into()) else {
                break;
            };
            rest = next;
            let page = u16::from_be_bytes(page);
            if self.pages.is_some_and(|pages| !pages.contains(&page)) {
                continue;
            }
            match kind {
                0x10 => news |= self.page(body).is_some(),
                0x11 => news |= self.region(body).is_some(),
                0x12 => news |= self.colors(body).is_some(),
                0x13 => news |= self.object(body).is_some(),
                0x14 => news |= self.display(body).is_some(),
                0x80 => {
                    let screen = std::mem::take(&mut news).then(|| self.show(start, end));
                    screens.extend(screen.flatten());
                }
                _ => {}
            }
        }
        // Some do not mark the end.
        if news {
            screens.extend(self.show(start, end));
        }
        screens
    }

    fn show(&mut self, start: Time, end: Option<Time>) -> Option<Screen> {
        let page = self.page.as_ref()?;
        let plane = Plane::new(self.size.0, self.size.1, self.film);
        let effort = &mut self.effort;
        let picture = |(id, x, y): &(u8, usize, usize)| {
            let region = self.regions.iter().find(|region| region.id == *id)?;
            effort.draw(region.dots.all.len())?;
            let at = (self.window.0 + x, self.window.1 + y);
            let palettes = &mut self.palettes.iter();
            let colors = palettes.find(|palette| palette.id == region.palette);
            let colors = match colors {
                Some(palette) => palette.colors(region.depth),
                None => Palette::usual(0).colors(region.depth),
            };
            Picture::new(&plane, at, &region.dots, &colors)
        };
        let over = Time::from_millis(i64::from(page.lasts) * 1000);
        let over = (over > Time::ZERO).then(|| start + over);
        Some(Screen {
            start,
            end: [over, end].into_iter().flatten().min(),
            pictures: plane.show(page.regions.iter().filter_map(picture).collect()),
        })
    }

    fn page(&mut self, data: &[u8]) -> Option<()> {
        let &[lasts, state, ref regions @ ..] = data else {
            return None;
        };
        if state >> 2 & 3 == 2 {
            self.regions.clear();
            self.palettes.clear();
        }
        let regions = regions.as_chunks::<6>().0.iter().take(REGIONS);
        let regions = regions.map(|&[id, _, a, b, c, d]| {
            let place = [[a, b], [c, d]].map(u16::from_be_bytes);
            (id, place[0].into(), place[1].into())
        });
        self.page = Some(Page {
            lasts,
            regions: regions.collect(),
        });
        Some(())
    }

    fn region(&mut self, data: &[u8]) -> Option<()> {
        let &[id, state, _, _, _, _, depth, palette, eight, others] = data.first_chunk()?;
        let (width, height) = (half(data, 2)?.into(), half(data, 4)?.into());
        let (depth, background) = match depth >> 2 & 7 {
            1 => (2, others >> 2 & 3),
            2 => (4, others >> 4),
            3 => (8, eight),
            _ => return None,
        };
        let is_filled = state & 8 != 0;
        let mut others = self.regions.iter();
        let known = others.position(|region| {
            let size = (region.dots.width, region.dots.height);
            (region.id, size, region.depth) == (id, (width, height), depth)
        });
        let at = if let Some(at) = known {
            if is_filled {
                self.effort.spend(width * height)?;
                self.regions[at].dots.all.fill(background);
            }
            at
        } else {
            self.regions.retain(|region| region.id != id);
            let used: usize = self.regions.iter().map(|old| old.dots.all.len()).sum();
            if self.regions.len() >= REGIONS || used + width * height > MOST {
                return None;
            }
            let background = if is_filled { background } else { 0 };
            self.regions.push(Region {
                id,
                depth,
                palette,
                dots: Dots::new(width, height, background, &mut self.effort)?,
                objects: Vec::new(),
            });
            self.regions.len() - 1
        };
        let region = &mut self.regions[at];
        region.palette = palette;
        region.objects.clear();
        let mut rest = &data[10..];
        while let Some(&[a, b, kind, c, d, e]) = rest.first_chunk() {
            let part = |high: u8, low: u8| usize::from(u16::from_be_bytes([high & 15, low]));
            let object = (u16::from_be_bytes([a, b]), part(kind, c), part(d, e));
            if region.objects.len() < OBJECTS {
                region.objects.push(object);
            }
            // Letters have two colors here.
            let size = if matches!(kind >> 6, 1 | 2) { 8 } else { 6 };
            rest = rest.get(size..).unwrap_or_default();
        }
        Some(())
    }

    fn colors(&mut self, data: &[u8]) -> Option<()> {
        let (&id, mut rest) = data.split_first()?;
        rest = rest.get(1..)?;
        let known = self.palettes.iter().position(|palette| palette.id == id);
        let at = known.unwrap_or_else(|| {
            self.palettes.push(Palette::usual(id));
            self.palettes.len() - 1
        });
        let palette = &mut self.palettes[at];
        while let [number, kind, tail @ ..] = rest {
            // A long entry or a short one.
            let (y, cr, cb, clear);
            if kind & 1 != 0 {
                [y, cr, cb, clear] = *tail.first_chunk()?;
                rest = &tail[4..];
            } else {
                let &[a, b] = tail.first_chunk()?;
                (y, cr) = (a & 0xfc, (a & 3) << 6 | (b & 0xc0) >> 2);
                (cb, clear) = ((b & 0x3c) << 2, b << 6);
                rest = &tail[2..];
            }
            // A brightness of zero means that nothing is there.
            let opacity = if y == 0 { 0 } else { 255 - clear };
            let color = color(y, cb, cr, opacity, false);
            let number = usize::from(*number);
            if kind & 0x80 != 0 && number < 4 {
                palette.two[number] = color;
            }
            if kind & 0x40 != 0 && number < 16 {
                palette.four[number] = color;
            }
            if kind & 0x20 != 0 {
                palette.eight[number] = color;
            }
        }
        Some(())
    }

    /// Which part of the screen is for subtitles.
    fn display(&mut self, data: &[u8]) -> Option<()> {
        let state = *data.first()?;
        let size = (half(data, 1)?, half(data, 3)?);
        self.size = (u32::from(size.0) + 1, u32::from(size.1) + 1);
        self.window = (0, 0);
        if state & 8 != 0 {
            self.window = (half(data, 5)?.into(), half(data, 9)?.into());
        }
        Some(())
    }

    /// Paint an object on every region that has it.
    fn object(&mut self, data: &[u8]) -> Option<()> {
        let id = half(data, 0)?;
        let state = *data.get(2)?;
        // Letters would need the font of the receiver.
        if state >> 2 & 3 != 0 {
            return None;
        }
        let (even, odd) = (half(data, 3)?.into(), half(data, 5)?.into());
        let data = data.get(7..)?;
        let (even, rest) = data.split_at_checked(even)?;
        // Without lines of their own, the odd ones repeat the even ones.
        let odd = if odd == 0 { even } else { rest.get(..odd)? };
        let has_hole = state & 2 != 0;
        // Each bit is looked at, and the longest run has 284 pixels in two bytes.
        let bytes = even.len() + odd.len();
        for region in &mut self.regions {
            self.effort.spend(region.objects.len())?;
            let pixels = region.dots.all.len().min(142 * bytes);
            for (_, x, y) in region.objects.iter().filter(|object| object.0 == id) {
                self.effort.spend(8 * bytes + pixels)?;
                for (line, field) in [even, odd].into_iter().enumerate() {
                    let mut brush = Brush {
                        dots: &mut region.dots,
                        depth: region.depth,
                        left: *x,
                        x: *x,
                        y: y + line,
                        has_hole,
                    };
                    brush.paint(field);
                }
            }
        }
        Some(())
    }
}

impl Palette {
    /// The colors that a receiver has before a stream sends others.
    fn usual(id: u8) -> Self {
        let bit = |number: usize, at: u32| (number >> at & 1) as u8;
        // Red, green and blue have a bit each, from this one on.
        let part = |number: usize, at: u32, much: u8| {
            [at, at + 1, at + 2].map(|at| bit(number, at) * much)
        };
        let sum = |a: [u8; 3], b: [u8; 3], more: u8| {
            std::array::from_fn(|at| a[at].saturating_add(b[at]).saturating_add(more))
        };
        let four = std::array::from_fn(|number| match number {
            0 => [0; 4],
            1..8 => multiplied(part(number, 0, 255), 255),
            _ => multiplied(part(number, 0, 127), 255),
        });
        let eight = std::array::from_fn(|number| match number & 0x88 {
            0 if number == 0 => [0; 4],
            0 if number < 8 => multiplied(part(number, 0, 255), 63),
            0x80 => multiplied(sum(part(number, 0, 43), part(number, 4, 85), 127), 255),
            0x88 => multiplied(sum(part(number, 0, 43), part(number, 4, 85), 0), 255),
            half => {
                let color = sum(part(number, 0, 85), part(number, 4, 170), 0);
                multiplied(color, if half == 0 { 255 } else { 127 })
            }
        });
        Self {
            id,
            two: [[0; 4], [255; 4], [0, 0, 0, 255], [127, 127, 127, 255]],
            four,
            eight: Box::new(eight),
        }
    }

    fn colors(&self, depth: u8) -> Colors {
        let mut colors = [[0; 4]; 256];
        match depth {
            2 => colors[..4].copy_from_slice(&self.two),
            4 => colors[..16].copy_from_slice(&self.four),
            _ => colors = *self.eight,
        }
        colors
    }
}

/// Paints one half of an object, which is every second line.
struct Brush<'a> {
    dots: &'a mut Dots,
    depth: u8,
    left: usize,
    x: usize,
    y: usize,
    /// Whether pixels with the number 1 leave what is there.
    has_hole: bool,
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Option<usize> {
        let mut value = 0;
        for _ in 0..count {
            let byte = usize::from(*self.data.get(self.at / 8)?);
            value = value << 1 | byte >> (7 - self.at % 8) & 1;
            self.at += 1;
        }
        Some(value)
    }

    /// How many pixels have which number. None at the end of a row.
    fn run(&mut self, depth: u8) -> Option<(usize, usize)> {
        let dot = self.take(depth.into())?;
        if dot > 0 {
            return Some((1, dot));
        }
        match depth {
            2 => self.two(),
            4 => self.four(),
            _ => {
                let has_dot = self.take(1)? == 1;
                let count = self.take(7)?;
                let dot = if has_dot { self.take(8)? } else { 0 };
                (has_dot || count > 0).then_some((count, dot))
            }
        }
    }

    fn two(&mut self) -> Option<(usize, usize)> {
        if self.take(1)? == 1 {
            return Some((self.take(3)? + 3, self.take(2)?));
        }
        if self.take(1)? == 1 {
            return Some((1, 0));
        }
        match self.take(2)? {
            0 => None,
            1 => Some((2, 0)),
            2 => Some((self.take(4)? + 12, self.take(2)?)),
            _ => Some((self.take(8)? + 29, self.take(2)?)),
        }
    }

    fn four(&mut self) -> Option<(usize, usize)> {
        if self.take(1)? == 0 {
            let count = self.take(3)?;
            return (count > 0).then_some((count + 2, 0));
        }
        if self.take(1)? == 0 {
            return Some((self.take(2)? + 4, self.take(4)?));
        }
        match self.take(2)? {
            0 => Some((1, 0)),
            1 => Some((2, 0)),
            2 => Some((self.take(4)? + 9, self.take(4)?)),
            _ => Some((self.take(8)? + 25, self.take(4)?)),
        }
    }
}

impl Brush<'_> {
    fn paint(&mut self, data: &[u8]) {
        // What the numbers of few bits are in more of them.
        let mut two_to_four = [0, 7, 8, 15];
        let mut two_to_eight = [0, 0x77, 0x88, 0xff];
        let mut four_to_eight: [u8; 16] = std::array::from_fn(|dot| dot as u8 * 0x11);
        let mut bits = Bits { data, at: 0 };
        while let Some(kind) = bits.take(8) {
            match kind {
                0x10..=0x12 => {
                    let depth = 2 << (kind & 3);
                    while let Some((count, dot)) = bits.run(depth) {
                        let dot = match (depth, self.depth) {
                            (2, 4) => two_to_four[dot],
                            (2, 8) => two_to_eight[dot],
                            (4, 8) => four_to_eight[dot],
                            (_, 8) => dot as u8,
                            (_, own) => dot as u8 & ((1 << own) - 1),
                        };
                        self.fill(count, dot);
                    }
                    bits.at = bits.at.next_multiple_of(8);
                }
                0x20 => two_to_four.fill_with(|| bits.take(4).unwrap_or_default() as u8),
                0x21 => two_to_eight.fill_with(|| bits.take(8).unwrap_or_default() as u8),
                0x22 => four_to_eight.fill_with(|| bits.take(8).unwrap_or_default() as u8),
                0xf0 => (self.x, self.y) = (self.left, self.y + 2),
                _ => {}
            }
        }
    }

    fn fill(&mut self, count: usize, dot: u8) {
        let from = self.x;
        self.x += count;
        if self.has_hole && dot == 1 {
            return;
        }
        let line = self.dots.all.chunks_exact_mut(self.dots.width).nth(self.y);
        if let Some(line) = line {
            let until = self.x.min(line.len());
            line[from.min(until)..until].fill(dot);
        }
    }
}

/// Writes such subtitles, for tests.
#[cfg(test)]
pub mod studio {
    pub fn segment(kind: u8, page: u16, body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u16).to_be_bytes();
        [&[0x0f, kind][..], &page.to_be_bytes(), &size, body].concat()
    }

    /// The states of a page.
    pub const NORMAL: u8 = 0;
    pub const AGAIN: u8 = 1;
    pub const NEW: u8 = 2;

    pub fn page(lasts: u8, state: u8, regions: &[(u8, u16, u16)]) -> Vec<u8> {
        let mut body = vec![lasts, state << 2];
        for (id, x, y) in regions {
            body.extend([*id, 0]);
            body.extend([x.to_be_bytes(), y.to_be_bytes()].concat());
        }
        segment(0x10, 1, &body)
    }

    /// A region with a background, and objects on it.
    pub fn region(
        id: u8,
        size: (u16, u16),
        depth: u8,
        background: Option<u8>,
        objects: &[(u16, u16, u16)],
    ) -> Vec<u8> {
        let mut body = vec![id, if background.is_some() { 8 } else { 0 }];
        body.extend([size.0.to_be_bytes(), size.1.to_be_bytes()].concat());
        let dot = background.unwrap_or_default();
        body.extend([depth.ilog2() as u8 * 0x24, 0, dot, dot << 4 | dot << 2]);
        for (object, x, y) in objects {
            body.extend(object.to_be_bytes());
            body.extend([x.to_be_bytes(), y.to_be_bytes()].concat());
        }
        segment(0x11, 1, &body)
    }

    /// Bits in a row, and zeros up to the next byte.
    #[derive(Default)]
    pub struct Row {
        bytes: Vec<u8>,
        used: usize,
    }

    impl Row {
        fn put(&mut self, value: usize, count: usize) {
            for at in (0..count).rev() {
                if self.used.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let bit = (value >> at & 1) as u8;
                *self.bytes.last_mut().unwrap() |= bit << (7 - self.used % 8);
                self.used += 1;
            }
        }

        /// A run, in the shortest form that there is for so many.
        fn run(&mut self, depth: u8, mut count: usize, dot: usize) {
            while count > 0 {
                let (parts, taken): (Vec<(usize, usize)>, usize) = match (depth, dot, count) {
                    (2, 0, 1) => (vec![(0b0001, 4)], 1),
                    (2, 0, 2) => (vec![(0b00_0001, 6)], 2),
                    (2, _, 3..=10) => (vec![(0b001, 3), (count - 3, 3), (dot, 2)], count),
                    (2, _, 12..=27) => (vec![(0b10, 6), (count - 12, 4), (dot, 2)], count),
                    (2, _, 29..) => {
                        let taken = count.min(284);
                        (vec![(0b11, 6), (taken - 29, 8), (dot, 2)], taken)
                    }
                    (4, 0, 1) => (vec![(0b1100, 8)], 1),
                    (4, 0, 2) => (vec![(0b1101, 8)], 2),
                    (4, 0, 3..9) => (vec![(0, 5), (count - 2, 3)], count),
                    (4, _, 4..=7) => (vec![(0b10, 6), (count - 4, 2), (dot, 4)], count),
                    (4, _, 9..=24) => (vec![(0b1110, 8), (count - 9, 4), (dot, 4)], count),
                    (4, _, 25..) => {
                        let taken = count.min(280);
                        (vec![(0b1111, 8), (taken - 25, 8), (dot, 4)], taken)
                    }
                    (8, 0, _) => {
                        let taken = count.min(127);
                        (vec![(0, 9), (taken, 7)], taken)
                    }
                    (8, _, 3..) => {
                        let taken = count.min(127);
                        (vec![(1, 9), (taken, 7), (dot, 8)], taken)
                    }
                    (2, 0, _) => (vec![(0b0001, 4)], 1),
                    (4, 0, _) => (vec![(0b1100, 8)], 1),
                    _ => (vec![(dot, depth.into())], 1),
                };
                parts
                    .iter()
                    .for_each(|(value, size)| self.put(*value, *size));
                count -= taken;
            }
        }
    }

    /// Every second line, in codes of this many bits.
    fn field(width: usize, dots: &[u8], first: usize, depth: u8) -> Vec<u8> {
        let lines = dots.chunks(width).skip(first).step_by(2);
        let lines = lines.map(|line| {
            let mut row = Row::default();
            for run in line.chunk_by(|a, b| a == b) {
                row.run(depth, run.len(), run[0].into());
            }
            row.put(0, if depth == 8 { 16 } else { 8 });
            let kind = 0x10 + depth.ilog2() as u8 - 1;
            [&[kind], &row.bytes[..], &[0xf0]].concat()
        });
        lines.collect::<Vec<_>>().concat()
    }

    /// An object with codes of so many bits.
    pub fn object(id: u16, width: usize, dots: &[u8], depth: u8) -> Vec<u8> {
        let (even, odd) = (field(width, dots, 0, depth), field(width, dots, 1, depth));
        let sizes = [even.len() as u16, odd.len() as u16].map(u16::to_be_bytes);
        let body = [&id.to_be_bytes()[..], &[0], &sizes.concat(), &even, &odd].concat();
        segment(0x13, 1, &body)
    }

    pub fn end() -> Vec<u8> {
        segment(0x80, 1, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::{studio::*, *};
    use std::sync::Arc;

    const NOW: Time = Time::from_millis(5_000);

    fn reader() -> Reader {
        Reader::new(&[], None)
    }

    fn read(reader: &mut Reader, parts: &[Vec<u8>]) -> Vec<Arc<Picture>> {
        let mut screens = reader.read(&parts.concat(), NOW, None);
        assert_eq!(screens.len(), 1);
        let screen = screens.remove(0);
        assert_eq!(screen.start, NOW);
        screen.pictures
    }

    /// Runs of all lengths, in lines that are all different, with numbers below this.
    fn pattern(width: usize, height: usize, dots: usize) -> Vec<u8> {
        let mut all = Vec::new();
        for line in 0..height {
            let lengths = [1, 2, 3, 4, 7, 8, 9, 10, 11, 12, 27, 28, 29, 130, 290];
            let mut lengths = lengths.iter().cycle().skip(line);
            let mut row = Vec::new();
            while row.len() < width {
                let dot = (row.len() + line) % dots;
                row.extend(std::iter::repeat_n(dot as u8, *lengths.next().unwrap()));
            }
            all.extend(&row[..width]);
        }
        all
    }

    #[test]
    fn every_kind_of_run_comes_out_as_it_went_in() {
        for (depth, dots) in [(2, 4), (4, 16), (8, 256)] {
            let dots = pattern(701, 40, dots);
            let mut reader = reader();
            let set = [
                page(5, NEW, &[(0, 0, 0)]),
                region(0, (701, 40), depth, Some(0), &[(9, 0, 0)]),
                object(9, 701, &dots, depth),
                end(),
            ];
            read(&mut reader, &set);
            assert!(reader.regions[0].dots.all == dots, "{depth}");
        }
    }

    #[test]
    fn a_page_shows_its_regions_until_its_time_is_over() {
        let set = [
            page(5, NEW, &[(0, 100, 400), (1, 100, 500)]),
            region(0, (200, 50), 2, Some(1), &[]),
            region(1, (300, 50), 4, Some(15), &[]),
            end(),
        ];
        let packet = [&[0x20, 0][..], &set.concat(), &[0xff]].concat();
        let screens = reader().read(&packet, NOW, None);
        assert_eq!(screens.len(), 1);
        assert_eq!(screens[0].end, Some(NOW + Time::from_millis(5_000)));
        let [first, second] = &screens[0].pictures[..] else {
            panic!("two regions");
        };
        assert_eq!((first.width, second.width), (200, 300));
        assert_eq!(second.place.left, 100. / 720.);
        assert_eq!(second.place.top, 500. / 576.);
        // The colors that every receiver knows: white, and a dark grey.
        assert_eq!(first.pixels()[..4], [255; 4]);
        assert_eq!(second.pixels()[..4], [127, 127, 127, 255]);
        // The file knows better how long it lasts.
        let end = Some(Time::from_millis(6_000));
        assert_eq!(reader().read(&packet, NOW, end)[0].end, end);
    }

    #[test]
    fn a_few_bytes_cannot_ask_for_endless_work() {
        let large = |color: u8| region(0, (2048, 2048), 8, Some(color), &[(1, 0, 0); 256]);
        let mut reader = reader();
        // The same region everywhere.
        let set = [page(5, NEW, &[(0, 0, 0); 32]), large(1), end()];
        assert!(read(&mut reader, &set).len() < 5);
        // Filled again and again.
        let all: Vec<_> = (1..=100).flat_map(large).collect();
        reader.read(&all, NOW, None);
        assert!(reader.regions[0].dots.all[0] < 5);
        // An object that is everywhere, or that nobody has.
        for id in [1, 2] {
            reader.read(&object(id, 500, &[7; 500 * 100], 8).repeat(200), NOW, None);
            assert!(reader.effort.spend(MOST).is_none(), "{id}");
        }
        // Many screens, each with a small picture.
        let small = [
            page(5, NEW, &[(0, 0, 0)]),
            region(0, (1, 1), 8, Some(1), &[]),
        ]
        .concat();
        let many: Vec<_> = (0..90_000)
            .flat_map(|_| [&small[..], &end()].concat())
            .collect();
        let screens = reader.read(&many, NOW, None);
        let pictures: usize = screens.iter().map(|screen| screen.pictures.len()).sum();
        assert!((1..20_000).contains(&pictures), "{pictures}");
        // The next packet is as good as any other.
        assert_eq!(read(&mut reader, &[small, end()]).len(), 1);
    }

    #[test]
    fn a_later_packet_only_sends_what_is_new() {
        let mut reader = reader();
        let shown = [
            page(5, NEW, &[(0, 0, 0)]),
            region(0, (20, 10), 2, Some(0), &[(1, 2, 2), (2, 10, 2)]),
            object(1, 4, &[1; 16], 2),
            end(),
        ];
        assert_eq!(read(&mut reader, &shown)[0].width, 4);
        // A second word beside the first one, and then nothing.
        let more = [
            page(5, NORMAL, &[(0, 0, 0)]),
            object(2, 4, &[1; 16], 2),
            end(),
        ];
        assert_eq!(read(&mut reader, &more)[0].width, 12);
        assert!(read(&mut reader, &[page(5, NORMAL, &[]), end()]).is_empty());
        assert_eq!(
            read(&mut reader, &[page(5, AGAIN, &[(0, 0, 0)])])[0].width,
            12
        );
        // A new page knows nothing of that.
        assert!(read(&mut reader, &[page(5, NEW, &[(0, 0, 0)])]).is_empty());
    }

    #[test]
    fn colors_come_from_the_stream() {
        // Number, kinds of pixels, brightness, two differences and transparency.
        let long = [0, 0, 1, 0x81, 81, 240, 90, 0];
        let short = [2, 0x80, 0xeb & 0xfc | 2, 0x20, 3, 0x80, 0, 0];
        let colors = segment(0x12, 1, &[&long[..], &short].concat());
        let set = [
            page(5, NEW, &[(0, 0, 0)]),
            region(0, (4, 2), 2, Some(0), &[(1, 0, 0)]),
            colors,
            object(1, 4, &[1, 2, 3, 3, 1, 2, 3, 3], 2),
        ];
        let picture = &read(&mut reader(), &set)[0];
        assert_eq!(picture.width, 2);
        assert_eq!(picture.pixels()[..8], [254, 0, 0, 255, 252, 252, 252, 255]);
    }

    #[test]
    fn a_stream_can_name_its_screen_and_a_window_in_it() {
        let sizes = [1919u16, 1079, 240, 1679, 100, 979].map(u16::to_be_bytes);
        let set = [
            segment(0x14, 1, &[&[8][..], &sizes.concat()].concat()),
            page(5, NEW, &[(0, 10, 20)]),
            region(0, (192, 108), 2, Some(1), &[]),
        ];
        let place = read(&mut reader(), &set)[0].place;
        assert_eq!([place.left, place.top], [250. / 1920., 120. / 1080.]);
        assert_eq!([place.width, place.height], [0.1, 0.1]);
    }

    #[test]
    fn other_pages_of_the_same_stream_are_for_others() {
        let foreign = segment(0x10, 7, &[5, 8, 0, 0, 0, 0, 0, 0]);
        let set = [
            page(5, NEW, &[(0, 0, 0)]),
            region(0, (4, 2), 2, Some(1), &[]),
            foreign,
        ];
        let mut own = Reader::new(&[0, 1, 0, 2, 0x10], None);
        assert_eq!(read(&mut own, &set).len(), 1);
        own.restart();
        assert!(own.page.is_none() && own.pages == Some([1, 2]));
        assert!(
            Reader::new(&[0, 3, 0, 3], None)
                .read(&set.concat(), NOW, None)
                .is_empty()
        );
    }

    #[test]
    fn an_object_can_leave_holes_and_use_fewer_bits_than_its_region() {
        let mut holes = object(1, 4, &[1, 2, 3, 0], 2);
        holes[6 + 2] = 2;
        let set = [
            page(5, NEW, &[(0, 0, 0)]),
            region(0, (4, 1), 8, Some(5), &[(1, 0, 0)]),
            // With a map in front that says what the numbers mean.
            segment(
                0x13,
                1,
                &[0, 1, 0, 0, 9, 0, 0, 0x21, 1, 5, 6, 7, 0x10, 0x1b, 0, 0xf0],
            ),
        ];
        let mut mapped = reader();
        read(&mut mapped, &set);
        assert_eq!(mapped.regions[0].dots.all, [1, 6, 7, 5]);
        let mut plain = reader();
        let region = region(0, (4, 1), 2, Some(3), &[(1, 0, 0)]);
        read(&mut plain, &[page(5, NEW, &[(0, 0, 0)]), region, holes]);
        assert_eq!(plain.regions[0].dots.all, [3, 2, 3, 0]);
    }

    #[test]
    fn data_that_makes_no_sense_fills_no_memory() {
        let mut reader = reader();
        for id in 0..=255 {
            let large = region(id, (4096, 2304), 8, None, &[]);
            reader.read(&large, NOW, None);
            let small = region(id, (9, 9), 2, None, &[(1, 4000, 4000); 1000]);
            reader.read(&small, NOW, None);
            let odd = segment(0x11, 1, &[id, 0, 0, 0, 0, 9, 0x24, 0, 0, 0]);
            reader.read(&odd, NOW, None);
            reader.read(&object(1, 9, &[1; 81], 8), NOW, None);
        }
        let used: usize = reader.regions.iter().map(|old| old.dots.all.len()).sum();
        assert!(used <= MOST && reader.regions.len() <= REGIONS);
        let set = [
            page(5, NEW, &[(0, 0, 0)]),
            region(0, (20, 10), 2, Some(0), &[(1, 2, 2)]),
            object(1, 4, &[1; 16], 2),
            end(),
        ];
        let set = set.concat();
        for end in 0..set.len() {
            assert!(Reader::new(&[], None).read(&set[..end], NOW, None).len() <= 1);
        }
    }
}
