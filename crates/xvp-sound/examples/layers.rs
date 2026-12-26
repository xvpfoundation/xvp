//! Compare the decoder for layers I and II of MPEG audio with FFmpeg's, sample by sample.
//!
//! With numbers, it makes up streams that use everything the format has: the first one, and
//! how many. `XVP_KEEP` names a folder for those that differ.
//!
//!     cargo run -r -p xvp-sound --features lab --example layers -- 1 1000
//!
//! With paths, it reads plain streams, and says how fast that went.
//!
//!     cargo run -r -p xvp-sound --features lab --example layers -- song.mp2

use std::sync::atomic::{AtomicU64, Ordering};
use std::{env, fs, path::Path, process::Command, sync::Mutex, thread, time::Instant};
use xvp_sound::mpeg::{Decoder, packet_len, random::*};

/// Both count with 32 bits, and FFmpeg rounds the values of the bands before that. In loud
/// music each is up to 2e-6 away from the exact sample.
const ENOUGH: f64 = 5e-6;

/// So many samples hear what was before them.
const PAST: usize = 480;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let numbers: Vec<u64> = args.iter().map_while(|text| text.parse().ok()).collect();
    let wrong = if let [first, count] = numbers[..] {
        make_up(first, count)
    } else {
        let files = args.iter().map(|path| {
            let data = fs::read(path).unwrap();
            let start = Instant::now();
            let (samples, seconds) = play(&data);
            let speed = seconds / start.elapsed().as_secs_f64();
            let layer = if data[1] >> 1 & 3 == 3 { "mp1" } else { "mp2" };
            let other = ffmpeg(layer, Path::new(path));
            // FFmpeg leaves out frames at the start until two in a row have the same mode.
            let late = samples.len().saturating_sub(other.len());
            let past = if late > 0 { 2 * PAST } else { 0 };
            let outcome = compare(
                samples.get(late + past..).unwrap_or(&[]),
                other.get(past..).unwrap_or(&[]),
            );
            println!("{path}: {seconds:.1} s, {speed:.0}x, {outcome:?}");
            u64::from(outcome.is_err())
        });
        files.sum()
    };
    assert_eq!(wrong, 0, "some differ");
}

fn make_up(first: u64, count: u64) -> u64 {
    let folder = env::temp_dir().join(format!("xvp-layers-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let next = AtomicU64::new(first);
    let (worst, wrong) = (Mutex::new(0_f64), AtomicU64::new(0));
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let seeds = std::iter::repeat_with(|| next.fetch_add(1, Ordering::Relaxed));
                for seed in seeds.take_while(|seed| *seed < first + count) {
                    // FFmpeg does not know the others.
                    let shape = Shape::new(seed % (Shape::COUNT / 2));
                    let frames = stream(shape, 30, seed);
                    let data = [silence(&frames[0]), frames.concat()].concat();
                    let path = folder.join(format!("{seed}.{}", shape.codec()));
                    fs::write(&path, &data).unwrap();
                    match compare(&play(&data).0, &ffmpeg(shape.codec(), &path)) {
                        Ok(most) => {
                            let mut worst = worst.lock().unwrap();
                            *worst = worst.max(most);
                        }
                        Err(text) => {
                            wrong.fetch_add(1, Ordering::Relaxed);
                            println!("{seed}: {shape:?} {text}");
                            if let Ok(keep) = env::var("XVP_KEEP") {
                                let name = path.file_name().unwrap();
                                fs::copy(&path, Path::new(&keep).join(name)).unwrap();
                            }
                        }
                    }
                    fs::remove_file(&path).unwrap();
                }
            });
        }
    });
    fs::remove_dir_all(&folder).unwrap();
    let wrong = wrong.into_inner();
    let worst = worst.into_inner().unwrap();
    println!(
        "{} of {count} are the same, up to {worst:.1e}",
        count - wrong
    );
    wrong
}

/// A frame like this one, without any sound. FFmpeg starts to read where two in a row are of
/// the same kind.
fn silence(frame: &[u8]) -> Vec<u8> {
    let mut silent = vec![0; frame.len()];
    silent[..4].copy_from_slice(&frame[..4]);
    // It has no checksum.
    silent[1] |= 1;
    silent
}

/// All samples of a stream, those of one moment next to each other, and how long it lasts.
fn play(mut data: &[u8]) -> (Vec<f32>, f64) {
    let mut decoder = Decoder::default();
    let (mut out, mut seconds) = (Vec::new(), 0.);
    while let Some(len) = packet_len(data) {
        let (packet, rest) = data.split_at(len.min(data.len()));
        data = rest;
        let Ok(sound) = decoder.decode(packet) else {
            println!("a frame of {len} bytes failed");
            continue;
        };
        seconds += sound.len() as f64 / f64::from(sound.rate);
        if let [(_, left), (_, right)] = &sound.channels[..] {
            out.extend(left.iter().zip(right).flat_map(|(a, b)| [a, b]));
        } else {
            out.extend(&sound.channels[0].1);
        }
    }
    (out, seconds)
}

fn ffmpeg(codec: &str, path: &Path) -> Vec<f32> {
    // Its other decoder for the same counts with whole numbers.
    let decoder = format!("{codec}float");
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "mp3", "-c:a", &decoder, "-i"])
        .arg(path)
        .args(["-f", "f32le", "-"])
        .output();
    let out = output.unwrap().stdout;
    let (samples, _) = out.as_chunks::<4>();
    samples
        .iter()
        .map(|&four| f32::from_le_bytes(four))
        .collect()
}

/// The largest difference, in relation to the loudest sample if that is more than one.
fn compare(own: &[f32], other: &[f32]) -> Result<f64, String> {
    if own.len() != other.len() {
        return Err(format!("{} samples here, {} there", own.len(), other.len()));
    }
    let loudest = other
        .iter()
        .fold(1_f32, |most, sample| most.max(sample.abs()));
    let differences = own
        .iter()
        .zip(other)
        .map(|(a, b)| f64::from((a - b).abs() / loudest));
    let (at, most) =
        differences.enumerate().fold(
            (0, 0.),
            |most, next| {
                if next.1 > most.1 { next } else { most }
            },
        );
    if most <= ENOUGH {
        Ok(most)
    } else {
        Err(format!(
            "differs by {most:.1e} at sample {at}, the loudest is {loudest}"
        ))
    }
}
