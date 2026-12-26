//! Ask the `ffmpeg` program what it sees in an MPEG-1 or MPEG-2 stream, and compare it with
//! our pictures.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use xvp_picture::{Picture, mpeg2::random::Made};

/// How far a sample may be off. Decoders round after turning frequencies into samples, and
/// pictures that are made from others keep that.
const FAR: u8 = 8;

/// The most exact way that FFmpeg has to turn frequencies into samples.
const WAY: &str = "faani";

/// Say where FFmpeg sees other pictures, if it does. Without frequencies there is nothing to
/// round, so every sample has to be the same.
pub fn compare(made: &Made) -> Result<(), String> {
    let format = if made.parts.tall {
        "yuv422p"
    } else {
        "yuv420p"
    };
    let far = if made.parts.frequencies { FAR } else { 0 };
    let ours = made.pictures.iter();
    let ours: Vec<_> = ours
        .map(|(picture, _)| packed(picture, made.parts.tall))
        .collect();
    differences(
        &decode(&made.stream(), format),
        &ours,
        &made.pictures[0].0,
        far,
    )
}

/// The part to show, plane after plane without gaps.
fn packed(picture: &Picture, tall: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, plane) in picture.planes.iter().enumerate() {
        let (across, down) = if i > 0 {
            (2, 2 - usize::from(tall))
        } else {
            (1, 1)
        };
        for line in plane
            .samples
            .chunks_exact(plane.stride)
            .take(picture.height.div_ceil(down))
        {
            out.extend_from_slice(&line[..picture.width.div_ceil(across)]);
        }
    }
    out
}

/// The pictures of a stream as FFmpeg decodes it, one after the other. Without its code for
/// single kinds of processors it does the same on all of them.
fn decode(stream: &[u8], format: &str) -> Vec<u8> {
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-cpuflags", "0"])
        .args(["-threads", "1", "-idct", WAY, "-ec", "0"])
        .args(["-f", "mpegvideo", "-i", "pipe:0", "-vf", "setpts=N/25/TB"])
        .args(["-fps_mode", "passthrough", "-f", "rawvideo"])
        .args(["-pix_fmt", format, "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("FFmpeg is needed for this");
    let mut input = ffmpeg.stdin.take().unwrap();
    let stream = stream.to_vec();
    let writer = std::thread::spawn(move || drop(input.write_all(&stream)));
    let mut out = Vec::new();
    let mut output = ffmpeg.stdout.take().unwrap();
    output.read_to_end(&mut out).unwrap();
    writer.join().unwrap();
    ffmpeg.wait().unwrap();
    out
}

fn differences(theirs: &[u8], ours: &[Vec<u8>], first: &Picture, far: u8) -> Result<(), String> {
    let mut text = String::new();
    let size = ours[0].len();
    if theirs.len() != size * ours.len() {
        text += &format!("\n  {} pictures of {}", theirs.len() / size, ours.len());
    }
    for (at, (ours, theirs)) in ours.iter().zip(theirs.chunks(size)).enumerate() {
        let off = |i: usize| ours[i].abs_diff(theirs[i]);
        let total: usize = (0..theirs.len()).map(|i| usize::from(off(i))).sum();
        let worst = (0..theirs.len()).map(off).max().unwrap_or(0);
        if worst > far || total * 2 > size {
            let place = (0..size).find(|&i| off(i) > far).unwrap_or(0);
            let width = first.width;
            let place = if place < width * first.height {
                format!("macroblock {},{}", place % width / 16, place / width / 16)
            } else {
                "the colors".into()
            };
            let mean = total as f64 / size as f64;
            text +=
                &format!("\n  picture {at}: up to {worst}, {mean:.3} on average, first in {place}");
        }
    }
    if text.is_empty() { Ok(()) } else { Err(text) }
}
