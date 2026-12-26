//! Print what the file readers say about a file, to compare it with another reader.

use roxmltree as _; // Linked through the library, unused in this example.
use std::io::{Read, Seek, SeekFrom};
use xvp_core::file::{Opening, Step};

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let from: f64 = std::env::args()
        .nth(2)
        .map_or(f64::MIN, |s| s.parse().unwrap());
    let mut disk = std::fs::File::open(&path).unwrap();
    let size = disk.metadata().unwrap().len();
    let mut total = 0;
    let mut load = |offset: u64, count: usize| {
        let mut bytes = vec![0; count];
        disk.seek(SeekFrom::Start(offset)).unwrap();
        disk.read_exact(&mut bytes).unwrap();
        total += count;
        bytes
    };
    let mut opening = Opening::new(size);
    opening.nearby();
    opening.equipped();
    let mut step = opening.start();
    let file = loop {
        match step {
            Step::Read { offset, count } => step = opening.provide(&load(offset, count)),
            Step::Done(file) => break file,
        }
    };
    let Some(file) = file else {
        println!("declined");
        return;
    };
    let about = file.about();
    println!(
        "F {} {:.6} {:.6}",
        file.format(),
        about.duration,
        about.origin
    );
    for (i, t) in about.tracks.iter().enumerate() {
        println!(
            "T {i} {} {}x{} {}:{} {:.3} {} {} {} {} {} {:?}",
            t.codec,
            t.width,
            t.height,
            t.aspect.0,
            t.aspect.1,
            t.rate,
            t.profile,
            t.level,
            t.sample_rate,
            t.channels,
            t.config.len(),
            t.language
        );
        let Some(mut cursor) = file.seek(i, from) else {
            continue;
        };
        loop {
            match file.next(&mut cursor) {
                Step::Read { offset, count } => cursor.provide(&load(offset, count)),
                Step::Done(Some(s)) => println!(
                    "S {i} {:.6} {:.6} {} {} {} {}",
                    t.seconds(s.time),
                    s.duration as f64 / f64::from(t.scale),
                    s.size,
                    s.offset,
                    u8::from(s.key),
                    u8::from(s.more)
                ),
                Step::Done(None) => break,
            }
        }
    }
    eprintln!("{total} of {size}");
}
