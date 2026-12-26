//! Compare our JPEG decoder with FFmpeg on made-up pictures.
//!
//!     cargo run -r -p xvp-picture --features lab --example sketch_jpeg -- [first] [count] [parts]
//!
//! `parts` names what the films may use, such as `progressive,restarts`. Without it they use
//! everything that FFmpeg reads as the standard says. `XVP_KEEP` names a directory for the
//! films that differ.

#[path = "../tests/ffmpeg/jpeg.rs"]
mod ffmpeg;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use xvp_picture::jpeg::random::{Parts, make};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, usual: u64| args.get(at).map_or(usual, |s| s.parse().unwrap());
    let (first, count) = (number(0, 1), number(1, 100));
    let parts = args.get(2).map_or(Parts::PLAIN, |names| parts(names));
    let next = AtomicU64::new(first);
    let (sender, results) = mpsc::channel();
    let threads = std::thread::available_parallelism().map_or(1, |all| all.get().min(6));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let (sender, next) = (sender.clone(), &next);
            scope.spawn(move || {
                let seeds = std::iter::repeat_with(|| next.fetch_add(1, Ordering::Relaxed));
                for seed in seeds.take_while(|seed| *seed < first + count) {
                    if let Err(text) = compare(seed, parts) {
                        sender.send((seed, text)).unwrap();
                    }
                }
            });
        }
    });
    drop(sender);
    let mut wrong: Vec<_> = results.into_iter().collect();
    wrong.sort();
    for (seed, text) in &wrong {
        println!("{seed}: {text}");
    }
    println!("{} of {count} are the same", count - wrong.len() as u64);
    std::process::exit((!wrong.is_empty()).into());
}

fn parts(names: &str) -> Parts {
    let has = |name: &str| names.split(',').any(|part| part == name);
    Parts {
        progressive: has("progressive"),
        samplings: has("samplings"),
        tables: has("tables"),
        restarts: has("restarts"),
        scans: has("scans"),
        notes: has("notes"),
        fields: has("fields"),
        rgb: has("rgb"),
        odd: has("odd"),
    }
}

fn compare(seed: u64, parts: Parts) -> Result<(), String> {
    let made = make(seed, parts, 4);
    let film = ffmpeg::Film {
        packets: &made.packets,
        often: &made.often,
        is_rgb: made.parts.rgb,
        has_fields: made.parts.fields,
        pictures: &made.pictures.iter().collect::<Vec<_>>(),
    };
    ffmpeg::compare(&film).map_err(|text| {
        let (first, often) = (&made.pictures[0], &made.often);
        let (width, height) = (first.width, first.height);
        if let Ok(folder) = std::env::var("XVP_KEEP") {
            let avi = ffmpeg::avi(&made.packets, [width, height]);
            std::fs::write(format!("{folder}/{seed}.avi"), avi).unwrap();
        }
        format!("{width}x{height} {often:?} {:?} {text}", made.parts)
    })
}
