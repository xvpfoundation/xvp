//! Write made-up AC-3 streams, one per shape, for a comparison of decoders.
//!
//! `cargo run --release -p xvp-sound --features lab --example invent -- folder count`
//!
//! A third argument asks for one shape only: `ac3` or `eac3` and the number of the
//! channel mode, with a comma between them. A fourth one adds a part with more channels to
//! Enhanced AC-3, and says where they belong, such as 512 for two in the back.

use std::{env, fs, io, path::Path, thread};
use xvp_sound::ac3::random::{Shape, stream};

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let folder = args
        .next()
        .ok_or_else(|| io::Error::other("which folder?"))?;
    let count: u64 = args
        .next()
        .and_then(|count| count.parse().ok())
        .unwrap_or(32);
    let folder = Path::new(&folder);
    let only = args.next().map(|only| {
        let (kind, mode) = only.split_once(',').expect("a kind and a mode");
        (kind == "eac3", mode.parse().expect("a number"))
    });
    let extra = args.next().map(|places| places.parse().expect("a number"));
    thread::scope(|scope| {
        for seed in 0..count {
            scope.spawn(move || {
                let (enhanced, mode) = only.unwrap_or((seed % 2 == 1, (seed / 2 % 8) as usize));
                let shape = Shape {
                    enhanced,
                    rate: (seed / 2 % 3) as usize,
                    mode,
                    low: seed / 16 % 2 == 1,
                    exact: true,
                    extra: extra.filter(|_| enhanced),
                };
                let end = if shape.enhanced { "eac3" } else { "ac3" };
                let name = format!("{seed:03}-{}-{}.{end}", shape.mode, u8::from(shape.low));
                fs::write(folder.join(name), stream(shape, 20, seed + 1))
            });
        }
    });
    Ok(())
}
