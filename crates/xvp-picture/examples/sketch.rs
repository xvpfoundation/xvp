//! Compare our decoder with FFmpeg on made-up streams.
//!
//!     cargo run -r -p xvp-picture --features lab --example sketch -- [first] [count] [parts]
//!
//! `parts` names what the streams may use, such as `between,quarters`. Without it they use
//! everything that FFmpeg reads as the standard says. `XVP_KEEP` names a directory for the
//! streams that differ.

#[path = "../tests/ffmpeg/mod.rs"]
mod ffmpeg;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use xvp_picture::mpeg4::random::{Parts, make};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, usual: u64| args.get(at).map_or(usual, |s| s.parse().unwrap());
    let (first, count) = (number(0, 1), number(1, 100));
    let parts = args.get(2).map_or(Parts::PLAIN, |names| parts(names));
    let next = AtomicU64::new(first);
    let (sender, results) = mpsc::channel();
    let threads = std::thread::available_parallelism().map_or(1, |all| all.get());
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
    let warps = names.split(',').find_map(|part| part.strip_prefix("warps"));
    Parts {
        between: has("between"),
        interlaced: has("interlaced"),
        quarters: has("quarters"),
        warps: warps.map(|points| points.parse().unwrap()),
        matrices: has("matrices"),
        parts: has("parts"),
        pauses: has("pauses"),
        odd: has("odd"),
    }
}

fn compare(seed: u64, parts: Parts) -> Result<(), String> {
    let made = make(seed, parts, 8);
    let stream = made.stream();
    let pictures = made.pictures.iter().map(|picture| &**picture);
    ffmpeg::compare(&stream, pictures).map_err(|text| {
        if let Ok(folder) = std::env::var("XVP_KEEP") {
            std::fs::write(format!("{folder}/{seed}.m4v"), &stream).unwrap();
        }
        let first = &made.pictures[0];
        format!("{}x{} {:?}{text}", first.width, first.height, made.parts)
    })
}
