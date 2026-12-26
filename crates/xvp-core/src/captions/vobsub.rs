//! The subtitles of DVDs, which go by the name VobSub.
//!
//! Each packet is a picture with four colors, in runs of one color, and a list of commands
//! with a time each: where it lies, which of the sixteen colors of the disc it has, when it
//! appears and when it goes. It needs no other packet. The colors of the disc are not in
//! there but in the description of the track.

use super::{
    picture::{Color, Dots, Effort, Picture, Plane, color, multiplied, shape},
    pictures::Screen,
};
use crate::{
    file::Track,
    time::{Time, Timescale},
};
use std::sync::Arc;

/// The clock of a disc, and how many of its ticks the commands count in.
const CLOCK: u32 = 90_000;
const STEP: u64 = 1024;
/// Nobody writes more lists of commands into a packet.
const LISTS: usize = 256;
/// Nobody blends a subtitle in more steps. Each is a picture of its own.
const SCREENS: usize = 32;

/// See the [module](self).
pub struct Reader {
    /// The shape of the film.
    film: Option<f64>,
    /// How many lines the screen has if the file does not say it.
    lines: u32,
    size: Option<(u32, u32)>,
    /// The sixteen colors of the disc.
    palette: Option<[[u8; 3]; 16]>,
    /// Four others that the viewer of a file with subtitles chose, with their opacity.
    custom: Option<[Color; 4]>,
}

/// What the commands have said so far. Colors and opacities are in the order of the numbers
/// that pixels have.
#[derive(Clone, Copy, Default, PartialEq)]
struct State {
    is_on: bool,
    colors: [u8; 4],
    opacities: [u8; 4],
    /// Left, right, top and bottom, all of them inside.
    area: Option<[usize; 4]>,
    /// Where the even and the odd lines begin in the packet.
    fields: (usize, usize),
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..)?.first_chunk()?;
    Some(u16::from_be_bytes(*bytes))
}

impl Reader {
    /// The description is the head of an `.idx` file. The size is that of the area for
    /// subtitles, if the file states it elsewhere.
    pub fn new(description: &[u8], size: Option<(u32, u32)>, film: Option<&Track>) -> Self {
        let mut reader = Self {
            film: shape(film),
            lines: film.map_or(480, lines),
            size,
            palette: None,
            custom: None,
        };
        let text = String::from_utf8_lossy(description);
        text.lines()
            .for_each(|line| reader.line(line).unwrap_or_default());
        reader
    }

    /// A line of an `.idx` file.
    fn line(&mut self, line: &str) -> Option<()> {
        let hex = |text: &str| {
            let number = u32::from_str_radix(text.trim(), 16).ok()?;
            let [_, red, green, blue] = number.to_be_bytes();
            Some([red, green, blue])
        };
        let (name, value) = line.split_once(':')?;
        match name.trim() {
            "size" => {
                let (width, height) = value.trim().split_once('x')?;
                let size = (width.trim().parse().ok()?, height.trim().parse().ok()?);
                let fits = |side: u32| (1..=4096).contains(&side);
                self.size = Some(size).filter(|size| fits(size.0) && fits(size.1));
            }
            "palette" => {
                let mut palette = [[0; 3]; 16];
                for (to, text) in palette.iter_mut().zip(value.split(',')) {
                    *to = hex(text)?;
                }
                self.palette = Some(palette);
            }
            "custom colors" => {
                let value = value.trim().strip_prefix("ON")?;
                let (seen, colors) = value.split_once("colors:")?;
                let seen = seen.split_once("tridx:")?.1.trim().trim_end_matches(',');
                let mut custom = [[0; 4]; 4];
                let all = custom.iter_mut().zip(colors.split(','));
                for ((to, text), transparent) in all.zip(seen.chars()) {
                    let opacity = if transparent == '1' { 0 } else { 255 };
                    *to = multiplied(hex(text)?, opacity);
                }
                self.custom = Some(custom);
            }
            _ => {}
        }
        Some(())
    }

    /// Take a packet that counts from `start` on.
    pub fn read(&self, data: &[u8], start: Time, end: Option<Time>) -> Vec<Screen> {
        let mut screens = Vec::new();
        let mut state = State::default();
        let mut shown = state;
        let clock = Timescale::new(CLOCK).map(|clock| move |ticks: u64| clock.time(ticks));
        let (Some(clock), Some(first)) = (clock, half(data, 2)) else {
            return screens;
        };
        let mut at = usize::from(first);
        let mut effort = Effort::default();
        for _ in 0..LISTS {
            let (Some(date), Some(next)) = (half(data, at), half(data, at + 2)) else {
                break;
            };
            state.follow(data.get(at + 4..).unwrap_or_default());
            if state != shown && (state.is_on || shown.is_on) && screens.len() < SCREENS {
                let pictures = state.is_on.then(|| self.draw(data, &state, &mut effort));
                screens.push(Screen {
                    start: start + clock(u64::from(date) * STEP),
                    end: end.filter(|_| state.is_on),
                    pictures: pictures.flatten().unwrap_or_default(),
                });
                shown = state;
            }
            // The last one points at itself.
            if usize::from(next) <= at {
                break;
            }
            at = next.into();
        }
        screens
    }

    fn draw(&self, data: &[u8], state: &State, effort: &mut Effort) -> Option<Vec<Arc<Picture>>> {
        let [left, right, top, bottom] = state.area?;
        let (width, height) = (
            (right + 1).checked_sub(left)?,
            (bottom + 1).checked_sub(top)?,
        );
        let mut dots = Dots::new(width, height, 0, effort)?;
        let (even, odd) = state.fields;
        for (first, from) in [(0, even), (1, odd)] {
            let lines = dots.all.chunks_exact_mut(width).skip(first).step_by(2);
            unpack(data, from, lines);
        }
        let mut colors = [[0; 4]; 256];
        let opacity = state.opacities.map(|part| part * 17);
        let own = self.palette.map(|palette| {
            let color = |at: usize| palette[usize::from(state.colors[at])];
            std::array::from_fn(|at| multiplied(color(at), opacity[at]))
        });
        let four = self.custom.or(own).unwrap_or_else(|| guess(&dots, opacity));
        colors[..4].copy_from_slice(&four);
        let lines = if bottom < 480 { self.lines } else { 576 };
        let (width, height) = self.size.unwrap_or((720, lines));
        let plane = Plane::new(width, height, self.film);
        let picture = Picture::new(&plane, (left, top), &dots, &colors)?;
        Some(plane.show(vec![picture]))
    }
}

/// The lines of the disc that a film comes from: 576 in Europe and 480 in America. The film
/// can have lost its black bars since, but not its speed.
fn lines(film: &Track) -> u32 {
    let has_speed = |speed: f64| (film.rate - speed).abs() < 0.1;
    let is_european = film.height == 576 || has_speed(25.) || has_speed(50.);
    if is_european { 576 } else { 480 }
}

impl State {
    /// Carry out a list of commands.
    fn follow(&mut self, mut data: &[u8]) -> Option<()> {
        // Four numbers of four bits, the last pixel first.
        let four = |data: &[u8]| {
            let all = half(data, 0)?;
            Some([all, all >> 4, all >> 8, all >> 12].map(|part| (part & 15) as u8))
        };
        // Two numbers of twelve bits.
        let two = |data: &[u8]| {
            let [a, b, c] = data.first_chunk()?.map(usize::from);
            Some([a << 4 | b >> 4, (b & 15) << 8 | c])
        };
        loop {
            let (command, rest) = data.split_first()?;
            let size = match command {
                // The first one means that it has to be seen, whatever the viewer chose.
                0 | 1 => {
                    self.is_on = true;
                    0
                }
                2 => {
                    self.is_on = false;
                    0
                }
                3 => {
                    self.colors = four(rest)?;
                    2
                }
                4 => {
                    self.opacities = four(rest)?;
                    2
                }
                5 => {
                    let ([left, right], [top, bottom]) = (two(rest)?, two(rest.get(3..)?)?);
                    self.area = Some([left, right, top, bottom]);
                    6
                }
                6 => {
                    self.fields = (half(rest, 0)?.into(), half(rest, 2)?.into());
                    4
                }
                // Other colors for a part of the picture, as karaoke has them.
                7 => half(rest, 0)?.max(2).into(),
                _ => return None,
            };
            data = rest.get(size..)?;
        }
    }
}

/// The colors of a disc, as a program stream and MP4 have them, in the words of an `.idx`
/// file. Each has a byte that says nothing, a brightness and two differences.
pub fn describe(disc: &[u8]) -> Vec<u8> {
    let colors = disc.as_chunks().0.iter().take(16);
    let colors = colors.map(|[_, y, cr, cb]| {
        let [red, green, blue, _] = color(*y, *cb, *cr, 255, false);
        format!("{red:02x}{green:02x}{blue:02x}")
    });
    let colors: Vec<_> = colors.collect();
    format!("palette: {}\n", colors.join(", ")).into_bytes()
}

/// Unpack every second line, from here on in the data.
fn unpack<'a>(data: &[u8], from: usize, lines: impl Iterator<Item = &'a mut [u8]>) -> Option<()> {
    let mut at = 2 * from;
    let mut next = || {
        let byte = *data.get(at / 2)?;
        at += 1;
        Some(u16::from(if at % 2 == 1 { byte >> 4 } else { byte & 15 }))
    };
    let mut lines = lines.peekable();
    while let Some(mut rest) = lines.next() {
        let mut parts = 0;
        while !rest.is_empty() {
            // The smaller a number is, the more parts it has.
            let mut code = next()?;
            parts += 1;
            for least in [0x4, 0x10, 0x40] {
                if code >= least {
                    break;
                }
                code = code << 4 | next()?;
                parts += 1;
            }
            let count = match usize::from(code >> 2) {
                0 => rest.len(),
                count => count.min(rest.len()),
            };
            let (run, tail) = rest.split_at_mut(count);
            run.fill((code & 3) as u8);
            rest = tail;
        }
        // Each line begins with a byte of its own.
        if parts % 2 == 1 && lines.peek().is_some() {
            next()?;
        }
    }
    Some(())
}

/// Colors for a packet from a file that does not have them. Letters are light, and what
/// lies between them and the film is dark.
fn guess(dots: &Dots, opacity: [u8; 4]) -> [Color; 4] {
    let (mut edges, mut counts) = ([0; 4], [0; 4]);
    for line in dots.all.chunks_exact(dots.width) {
        for pair in line.windows(2) {
            let [a, b] = [pair[0], pair[1]].map(usize::from);
            counts[b] += 1;
            if opacity[a] == 0 && opacity[b] > 0 {
                edges[b] += 1;
            }
        }
    }
    let seen = || (0..4).filter(|at| opacity[*at] > 0 && counts[*at] > 0);
    let edge = seen().max_by_key(|at| edges[*at]);
    let edge = edge.filter(|_| seen().count() > 1);
    let fill = seen().filter(|at| Some(*at) != edge);
    let fill = fill.max_by_key(|at| counts[*at]);
    std::array::from_fn(|at| {
        let light = match Some(at) {
            at if at == edge => 0,
            at if at == fill => 255,
            _ => 128,
        };
        multiplied([light; 3], opacity[at])
    })
}

/// Writes such subtitles, for tests.
#[cfg(test)]
pub mod studio {
    /// The head of an `.idx` file for a plane of this size.
    pub fn index(width: u32, height: u32) -> Vec<u8> {
        let mut colors = ["808080"; 16];
        (colors[1], colors[2], colors[3]) = ("ff0000", "00ff00", "0000ff");
        let colors = colors.join(", ");
        format!("# VobSub\nsize: {width}x{height}\norg: 0, 0\npalette: {colors}\n").into_bytes()
    }

    /// Four bits each.
    fn packed(parts: &[u8]) -> Vec<u8> {
        let pairs = parts.chunks(2);
        let bytes = pairs.map(|pair| pair[0] << 4 | pair.get(1).copied().unwrap_or(0));
        bytes.collect()
    }

    fn line(dots: &[u8]) -> Vec<u8> {
        let mut parts = Vec::new();
        for run in dots.chunk_by(|a, b| a == b) {
            let mut rest = run.len();
            while rest > 0 {
                let count = rest.min(255);
                rest -= count;
                let code = count << 2 | usize::from(run[0]);
                let size = match count {
                    0..4 => 1,
                    4..16 => 2,
                    16..64 => 3,
                    _ => 4,
                };
                parts.extend((0..size).rev().map(|at| (code >> (4 * at) & 15) as u8));
            }
        }
        packed(&parts)
    }

    /// A picture that appears at once and goes after so many steps of 1024 ticks.
    pub fn packet(width: usize, dots: &[u8], at: (usize, usize), steps: Option<u16>) -> Vec<u8> {
        let field = |first: usize| {
            let lines = dots.chunks(width).skip(first).step_by(2);
            lines.flat_map(line).collect::<Vec<_>>()
        };
        let (even, odd) = (field(0), field(1));
        let odd_at = 4 + even.len();
        let control = odd_at + odd.len();
        let area = [
            (at.0, at.0 + width - 1),
            (at.1, at.1 + dots.len() / width - 1),
        ];
        let area = area.map(|(from, until)| {
            let all = (from << 12 | until) as u32;
            all.to_be_bytes()[1..].to_vec()
        });
        // Pixels with a zero are not seen, and the others have the first colors of the disc.
        let mut show = vec![1, 3, 0x32, 0x10, 4, 0xff, 0xf0, 5];
        show.extend(area.concat());
        show.push(6);
        show.extend(4u16.to_be_bytes());
        show.extend((odd_at as u16).to_be_bytes());
        show.push(255);
        let hide_at = control + 4 + show.len();
        let next = if steps.is_some() { hide_at } else { control };
        let mut packet = [&[0; 2], &(control as u16).to_be_bytes()[..], &even, &odd].concat();
        packet.extend([0, 0]);
        packet.extend((next as u16).to_be_bytes());
        packet.extend(show);
        if let Some(steps) = steps {
            packet.extend(steps.to_be_bytes());
            packet.extend((hide_at as u16).to_be_bytes());
            packet.extend([2, 255]);
        }
        let size = (packet.len() as u16).to_be_bytes();
        packet[..2].copy_from_slice(&size);
        packet
    }
}

#[cfg(test)]
mod tests {
    use super::{studio::*, *};
    use crate::file::Kind;

    const NOW: Time = Time::from_millis(5_000);

    /// Runs of all lengths, in lines that are all different.
    fn pattern(width: usize, height: usize) -> Vec<u8> {
        let mut dots = Vec::new();
        for line in 0..height {
            let mut lengths = [1, 3, 4, 15, 16, 63, 64, 255, 300]
                .iter()
                .cycle()
                .skip(line);
            let mut all = Vec::new();
            while all.len() < width {
                let dot = (all.len() + line) as u8 % 4;
                all.extend(std::iter::repeat_n(dot, *lengths.next().unwrap()));
            }
            dots.extend(&all[..width]);
        }
        dots
    }

    fn reader() -> Reader {
        Reader::new(&index(720, 576), None, None)
    }

    #[test]
    fn a_picture_appears_and_goes_when_its_commands_say_so() {
        let dots = pattern(601, 33);
        let packet = packet(601, &dots, (60, 500), Some(90));
        let screens = reader().read(&packet, NOW, None);
        let [shown, over] = &screens[..] else {
            panic!("two screens");
        };
        assert_eq!((shown.start, shown.end), (NOW, None));
        assert_eq!(over.start, NOW + Time::from_millis(1_024));
        assert!(over.pictures.is_empty());
        let picture = &shown.pictures[0];
        assert_eq!((picture.width, picture.height), (601, 33));
        assert_eq!(picture.place.left, 60. / 720.);
        assert_eq!(picture.place.top, 500. / 576.);
        let colors = [[0; 4], [255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        let expected = dots.iter().flat_map(|dot| colors[usize::from(*dot)]);
        assert!(picture.pixels().into_iter().eq(expected));
    }

    #[test]
    fn a_picture_without_an_end_stays_until_the_file_says_so() {
        let packet = packet(8, &[1; 32], (0, 0), None);
        let end = Some(Time::from_millis(9_000));
        let screens = reader().read(&packet, NOW, end);
        assert_eq!((screens.len(), screens[0].end), (1, end));
    }

    #[test]
    fn a_disc_that_does_not_say_its_size_has_the_lines_of_its_film() {
        let top = |height: u32, rate: f64, at: usize| {
            let film = Track {
                width: 720,
                height,
                aspect: (0, 0),
                rate,
                ..Track::new(Kind::Video, 1000)
            };
            let packet = packet(8, &[1; 32], (0, at), None);
            let screens = Reader::new(b"", None, Some(&film)).read(&packet, NOW, None);
            screens[0].pictures[0].place.top
        };
        // The lowest line, in America and in Europe.
        assert_eq!(top(480, 29.97, 440), 440. / 480.);
        assert_eq!(top(576, 25., 530), 530. / 576.);
        assert_eq!(top(576, 0., 440), 440. / 576.);
        // A film with other lines than its disc.
        assert_eq!(top(480, 25., 440), 440. / 576.);
        assert_eq!(top(480, 23.976, 530), 530. / 576.);
    }

    #[test]
    fn a_few_bytes_cannot_ask_for_endless_work() {
        // Lists of commands that show another part of a large picture each.
        let list = |number: usize| {
            let next = (4 + 19 * (number + 1)) as u16;
            let mut list = vec![0, number as u8];
            list.extend(next.to_be_bytes());
            list.extend([1, 3, 0x11, 0x11, 4, 0xff, 0xff, 5]);
            let right = 2_000 + number;
            list.extend(&(right as u32).to_be_bytes()[1..]);
            list.extend([0, 0x07, 0xff, 255]);
            list
        };
        let lists: Vec<_> = (0..30).flat_map(list).collect();
        let packet = [&[0, 0, 0, 4][..], &lists].concat();
        let screens = reader().read(&packet, NOW, None);
        assert_eq!(screens.len(), 30);
        let seen = screens.iter().filter(|screen| !screen.pictures.is_empty());
        assert!((1..5).contains(&seen.count()));
    }

    #[test]
    fn colors_come_from_the_file_or_from_the_disc_or_are_guessed() {
        let packet = packet(4, &[0, 2, 1, 2, 0, 2, 1, 2], (0, 0), None);
        let pixels = |description: &[u8]| {
            let reader = Reader::new(description, None, None);
            let screens = reader.read(&packet, NOW, None);
            let pixels = screens[0].pictures[0].pixels();
            [&pixels[..4], &pixels[4..8]].map(|color| [color[0], color[1], color[2]])
        };
        assert_eq!(pixels(&index(720, 576)), [[0, 255, 0], [255, 0, 0]]);
        // As a disc has them: nothing, and then a brightness and two differences.
        let mut disc = [0, 16, 128, 128].repeat(16);
        disc[4..12].copy_from_slice(&[0, 235, 128, 128, 0, 81, 240, 90]);
        assert_eq!(pixels(&describe(&disc)), [[254, 0, 0], [255; 3]]);
        // What touches the film is dark.
        assert_eq!(pixels(b""), [[0; 3], [255; 3]]);
        let custom = b"custom colors: ON, tridx: 1000, colors: 000000, 0000ff, 010203, 000000";
        assert_eq!(pixels(custom), [[1, 2, 3], [0, 0, 255]]);
        let unused = [
            &index(720, 576)[..],
            b"custom colors: OFF, tridx: 0, colors: 0",
        ];
        assert_eq!(pixels(&unused.concat()), [[0, 255, 0], [255, 0, 0]]);
    }

    #[test]
    fn data_that_makes_no_sense_shows_nothing() {
        let whole = packet(601, &pattern(601, 33), (60, 500), Some(90));
        for end in 0..whole.len() {
            assert!(reader().read(&whole[..end], NOW, None).len() <= 2);
        }
        // Lists of commands that go in a circle or on for ever.
        let mut circle = whole.clone();
        let control = usize::from(half(&whole, 2).unwrap());
        circle[control + 2..][..2].copy_from_slice(&[0, 4]);
        assert!(reader().read(&circle, NOW, None).len() <= 1);
        let blink = |at: usize| [0, 0, (at >> 8) as u8, at as u8, 1 + (at / 6 % 2) as u8, 255];
        let lists = (0..9_000).flat_map(|number| blink(4 + 6 * (number + 1)));
        let long = [&[0, 0, 0, 4][..], &lists.collect::<Vec<_>>()].concat();
        assert_eq!(reader().read(&long, NOW, None).len(), SCREENS);
        // An area that ends before it begins, or that is larger than any screen.
        for area in [[0xff, 0xf0, 0], [0, 0x0f, 0xff]] {
            let mut odd = whole.clone();
            let at = control + 4 + 8;
            odd[at..at + 3].copy_from_slice(&area);
            let screens = reader().read(&odd, NOW, None);
            assert!(screens.iter().all(|screen| screen.pictures.len() <= 1));
        }
        for description in [
            "size: 0x9",
            "size: 9",
            "size: 99999x1",
            "palette: x",
            "palette",
        ] {
            let reader = Reader::new(description.as_bytes(), None, None);
            assert_eq!((reader.size, reader.palette), (None, None));
        }
    }
}
