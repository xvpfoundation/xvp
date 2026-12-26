//! Ask the `ffmpeg` program what it sees in a film of JPEG pictures, and compare it with ours.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use xvp_picture::Picture;

/// FFmpeg has several ways to turn frequencies into samples. They differ in how they round, so
/// it is enough to agree with one of them.
const WAYS: [&str; 3] = ["faani", "int", "simple"];

/// How far a sample may be off after that, and how many of 100 samples. A block that is all the
/// same can lie just between two values.
const FAR: u8 = 1;
const OFTEN: usize = 20;

/// A film to compare.
pub struct Film<'a> {
    pub packets: &'a [Vec<u8>],
    /// How often each component occurs in a unit, across and down.
    pub often: &'a [[usize; 2]],
    /// Whether they are red, green and blue.
    pub is_rgb: bool,
    /// Whether every picture consists of two fields.
    pub has_fields: bool,
    pub pictures: &'a [&'a Picture],
}

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut all = [&name[..], &(body.len() as u32).to_le_bytes(), body].concat();
    all.resize(all.len().next_multiple_of(2), 0);
    all
}

fn list(kind: &[u8; 4], name: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
    chunk(kind, &[&name[..], &parts.concat()].concat())
}

/// The packets in an AVI file, which says how large the whole pictures are.
pub fn avi(packets: &[Vec<u8>], [width, height]: [usize; 2]) -> Vec<u8> {
    let numbers = |all: &[u32]| {
        all.iter()
            .flat_map(|n| n.to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let (width, height, count) = (width as u32, height as u32, packets.len() as u32);
    let main = numbers(&[
        40_000,
        0,
        0,
        0x10,
        count,
        0,
        1,
        1 << 20,
        width,
        height,
        0,
        0,
        0,
        0,
    ]);
    let mut stream = b"vidsMJPG".to_vec();
    stream.extend(numbers(&[
        0,
        0,
        0,
        1,
        25,
        0,
        count,
        1 << 20,
        u32::MAX,
        0,
        0,
        0,
    ]));
    let mjpg = u32::from_le_bytes(*b"MJPG");
    let size = width * height * 3;
    let format = numbers(&[40, width, height, 1 | 24 << 16, mjpg, size, 0, 0, 0, 0]);
    let stream = [chunk(b"strh", &stream), chunk(b"strf", &format)];
    let head = [chunk(b"avih", &main), list(b"LIST", b"strl", &stream)];
    let movie: Vec<_> = packets
        .iter()
        .map(|packet| chunk(b"00dc", packet))
        .collect();
    let mut index = Vec::new();
    let mut at = 4;
    for (packet, chunk) in packets.iter().zip(&movie) {
        index.extend(b"00dc");
        index.extend(numbers(&[0x10, at, packet.len() as u32]));
        at += chunk.len() as u32;
    }
    let parts = [
        list(b"LIST", b"hdrl", &head),
        list(b"LIST", b"movi", &movie),
        chunk(b"idx1", &index),
    ];
    list(b"RIFF", b"AVI ", &parts)
}

/// FFmpeg's name for how the samples are stored, if it knows it.
fn format(film: &Film) -> Option<&'static str> {
    Some(match film.often {
        [[1, 1], [1, 1], [1, 1]] if film.is_rgb => "gbrp",
        [_] => "gray",
        [[2, 2], [1, 1], [1, 1]] => "yuvj420p",
        [[2, 1], [1, 1], [1, 1]] => "yuvj422p",
        [[1, 1], [1, 1], [1, 1]] => "yuvj444p",
        [[1, 2], [1, 1], [1, 1]] => "yuvj440p",
        [[4, 1], [1, 1], [1, 1]] => "yuvj411p",
        _ => return None,
    })
}

/// The pictures as FFmpeg decodes them, one after the other. Without its code for single kinds
/// of processors it does the same on all of them.
fn decode(file: &[u8], format: &str, way: &str) -> Vec<u8> {
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-cpuflags", "0", "-threads", "1"])
        .args(["-idct", way, "-ec", "0", "-f", "avi", "-i", "pipe:0"])
        .args(["-fps_mode", "passthrough", "-f", "rawvideo"])
        .args(["-pix_fmt", format, "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("FFmpeg is needed for this");
    let mut input = ffmpeg.stdin.take().unwrap();
    let file = file.to_vec();
    let writer = std::thread::spawn(move || drop(input.write_all(&file)));
    let mut out = Vec::new();
    ffmpeg.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    writer.join().unwrap();
    ffmpeg.wait().unwrap();
    out
}

/// Some of a picture: samples, and how many are in a line.
type Plane = (Vec<u8>, usize);

/// One plane of a picture with half the colors in both directions, made of one that has them
/// at every `step` samples. A sample belongs to the middle of those that share it. Where that
/// is between two, it is the middle of both.
fn half((plane, across): &Plane, step: [usize; 2], shown: [usize; 2]) -> Plane {
    let size = [*across, plane.len() / across];
    let near = |way: usize, at: usize| {
        let middle = 2 * at + 1;
        let place = middle / step[way];
        let first = if middle.is_multiple_of(step[way]) {
            place - 1
        } else {
            place
        };
        [first, place].map(|place| place.min(size[way] - 1))
    };
    let [width, height] = shown.map(|side| side.div_ceil(2));
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (across, down) = (near(0, x), near(1, y));
            let four = down
                .iter()
                .flat_map(|y| across.map(|x| plane[y * size[0] + x]));
            let sum: usize = four.map(usize::from).sum();
            out.push(((sum + 2) / 4) as u8);
        }
    }
    (out, width)
}

/// Red, green and blue as brightness and two colors: ITU-T T.871, clause 7.
fn mixed([r, g, b]: [f64; 3]) -> [f64; 3] {
    let bright = 0.299 * r + 0.587 * g + 0.114 * b;
    let [blue, red] = [(b - bright) / 1.772, (r - bright) / 1.402];
    [bright, blue + 128., red + 128.]
}

/// A picture of green, blue and red in the form of ours.
fn mix(planes: &[Plane], [width, height]: [usize; 2]) -> Vec<Plane> {
    let at = |x: usize, y: usize| y.min(height - 1) * width + x.min(width - 1);
    let pixel = |at: usize| mixed([2, 0, 1].map(|plane: usize| f64::from(planes[plane].0[at])));
    let bright = (0..width * height).map(|at| pixel(at)[0].round() as u8);
    let mut out = vec![(bright.collect(), width)];
    let [across, down] = [width, height].map(|side| side.div_ceil(2));
    for color in 1..3 {
        let sample = |place: usize| {
            let (x, y) = (2 * (place % across), 2 * (place / across));
            let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            let sum: f64 = four.map(|at| pixel(at)[color]).iter().sum();
            (sum / 4.).round() as u8
        };
        out.push(((0..across * down).map(sample).collect(), across));
    }
    out
}

/// FFmpeg's planes of a picture, or of one of its fields, in the form of ours.
fn like_ours(film: &Film, planes: &[Plane], shown: [usize; 2]) -> Vec<Plane> {
    if film.is_rgb {
        return mix(planes, shown);
    }
    let [across, down] = shown.map(|side| side.div_ceil(2));
    let color = |at: usize| match planes.get(at) {
        Some(plane) => half(plane, film.often[0], shown),
        None => (vec![128; across * down], across),
    };
    vec![planes[0].clone(), color(1), color(2)]
}

/// What FFmpeg has made of one picture, in the form of ours. What follows is for the next one.
fn next<'a>(theirs: &'a [u8], film: &Film, shown: [usize; 2]) -> Option<(Vec<u8>, &'a [u8])> {
    let step = if film.is_rgb { [1, 1] } else { film.often[0] };
    let mut rest = theirs;
    let mut planes = Vec::new();
    for at in 0..film.often.len() {
        let step = if at == 0 { [1, 1] } else { step };
        let [across, down] = [0, 1].map(|way| shown[way].div_ceil(step[way]));
        let (plane, next) = rest.split_at_checked(across * down)?;
        planes.push((plane.to_vec(), across));
        rest = next;
    }
    if !film.has_fields {
        let planes = like_ours(film, &planes, shown);
        return Some((planes.into_iter().flat_map(|plane| plane.0).collect(), rest));
    }
    // The colors of each field are its own.
    let fields = [0, 1].map(|field| {
        let lines = |(plane, across): &Plane| {
            let lines = plane.chunks(*across).skip(field).step_by(2);
            let mut lines = lines.flatten().copied().collect::<Vec<u8>>();
            lines.resize(lines.len().max(*across), 0);
            (lines, *across)
        };
        let planes: Vec<_> = planes.iter().map(lines).collect();
        like_ours(film, &planes, [shown[0], shown[1] / 2])
    });
    let mut out = Vec::new();
    for (at, (top, bottom)) in fields[0].iter().zip(&fields[1]).enumerate() {
        for line in 0..shown[1].div_ceil(1 + at.min(1)) {
            let (samples, across) = [top, bottom][line % 2];
            out.extend(&samples[line / 2 * across..][..*across]);
        }
    }
    Some((out, rest))
}

/// Say where FFmpeg sees other pictures, if it does.
pub fn compare(film: &Film) -> Result<(), String> {
    let format = format(film).ok_or("FFmpeg does not know this sampling")?;
    let Some(first) = film.pictures.first() else {
        return Err("no pictures".into());
    };
    let file = avi(film.packets, [first.width, first.height]);
    let mut worst = Ok(());
    for way in WAYS {
        let result = differences(film, &decode(&file, format, way));
        if result.is_ok() {
            return result;
        }
        worst = worst.and(result.map_err(|text| format!("{way}{text}")));
    }
    worst
}

fn differences(film: &Film, theirs: &[u8]) -> Result<(), String> {
    let mut text = String::new();
    let mut rest = theirs;
    for (at, picture) in film.pictures.iter().enumerate() {
        let shown = [picture.width, picture.height];
        let Some((theirs, left)) = next(rest, film, shown) else {
            text += &format!("\n  {at} pictures of {}", film.pictures.len());
            break;
        };
        rest = left;
        let ours = picture.packed();
        let far = |i: usize| ours[i].abs_diff(theirs[i]);
        let worst = (0..ours.len()).map(far).max().unwrap_or(0);
        let count = (0..ours.len()).filter(|&i| far(i) > 0).count();
        // Few samples can be off by chance, and small pictures have few.
        if worst > FAR || count * 100 > ours.len() * OFTEN + 6400 {
            let place = (0..ours.len()).find(|&i| far(i) > FAR).unwrap_or(0);
            let place = if place < shown[0] * shown[1] {
                format!("{},{}", place % shown[0], place / shown[0])
            } else {
                "the colors".into()
            };
            let of = ours.len();
            text += &format!("\n  picture {at}: up to {worst}, {count} of {of}, first in {place}");
        }
    }
    if !rest.is_empty() {
        text += &format!("\n  {} bytes too many", rest.len());
    }
    if text.is_empty() { Ok(()) } else { Err(text) }
}
