//! Ask the `ffmpeg` program what it sees in a stream, and compare it with our pictures.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use xvp_picture::Picture;

/// How far a sample may be off. Decoders round after turning frequencies into samples, and
/// pictures that are made from others keep that.
const FAR: u8 = 12;

/// FFmpeg has several ways to turn frequencies into samples. The first one is the most
/// exact. They differ in how they round halves, which can change most of a flat picture by
/// one, so it is enough to agree with one of them.
const WAYS: [&str; 3] = ["faani", "int", "simple"];

/// Say where FFmpeg sees other pictures, if it does.
pub fn compare<'a>(
    stream: &[u8],
    pictures: impl Iterator<Item = &'a Picture> + Clone,
) -> Result<(), String> {
    let mut first = Ok(());
    for way in WAYS {
        let result = differences(&decode(stream, way), pictures.clone());
        if result.is_ok() {
            return result;
        }
        first = first.and(result);
    }
    first
}

/// The pictures of a stream as FFmpeg decodes it, one after the other. With more than one
/// thread, it mixes up the times of pictures with two fields. Without its code for single
/// kinds of processors it does the same on all of them.
fn decode(stream: &[u8], way: &str) -> Vec<u8> {
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-cpuflags", "0"])
        .args(["-threads", "1", "-idct", way, "-ec", "0"])
        .args(["-f", "m4v", "-i", "pipe:0", "-vf", "setpts=N/25/TB"])
        .args(["-fps_mode", "passthrough", "-f", "rawvideo"])
        .args(["-pix_fmt", "yuv420p", "pipe:1"])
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

fn differences<'a>(
    theirs: &[u8],
    pictures: impl Iterator<Item = &'a Picture> + Clone,
) -> Result<(), String> {
    let mut text = String::new();
    let Some(first) = pictures.clone().next() else {
        return Err("no pictures".into());
    };
    let (size, count) = (first.packed().len(), pictures.clone().count());
    if theirs.len() != size * count {
        text += &format!("\n  {} pictures of {count}", theirs.len() / size);
    }
    for (at, (picture, theirs)) in pictures.zip(theirs.chunks(size)).enumerate() {
        let ours = picture.packed();
        let far = |i: usize| ours[i].abs_diff(theirs[i]);
        let total: usize = (0..size).map(|i| usize::from(far(i))).sum();
        let worst = (0..size).map(far).max().unwrap_or(0);
        if worst > FAR || total * 2 > size {
            let place = (0..size).find(|&i| far(i) > FAR).unwrap_or(0);
            let width = picture.width;
            let place = if place < width * picture.height {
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
