//! Compare our MPEG-1 and MPEG-2 decoder with FFmpeg on made-up streams.
//!
//!     cargo run -r -p xvp-picture --features lab --example sketch_mpeg2 -- [first] [count] [parts]
//!
//! `parts` names what the streams may use, such as `between,fields`. Without it they use
//! everything. `XVP_KEEP` names a directory for the streams that differ.

#[path = "../tests/ffmpeg/mpeg2.rs"]
mod ffmpeg;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use xvp_picture::mpeg2::random::{Parts, make};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, usual: u64| args.get(at).map_or(usual, |s| s.parse().unwrap());
    let (first, count) = (number(0, 1), number(1, 100));
    let parts = args.get(2).map_or(Parts::ALL, |names| parts(names));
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
    Parts {
        old: has("old"),
        interlaced: has("interlaced"),
        fields: has("fields"),
        tall: has("tall"),
        between: has("between"),
        matrices: has("matrices"),
        frequencies: has("frequencies"),
    }
}

fn compare(seed: u64, parts: Parts) -> Result<(), String> {
    let made = make(seed, parts, 8);
    ffmpeg::compare(&made).map_err(|text| {
        if let Ok(folder) = std::env::var("XVP_KEEP") {
            std::fs::write(format!("{folder}/{seed}.m2v"), made.stream()).unwrap();
        }
        let (first, _) = &made.pictures[0];
        format!("{}x{} {:?}{text}", first.width, first.height, made.parts)
    })
}
