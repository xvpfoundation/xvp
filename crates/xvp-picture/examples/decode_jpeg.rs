//! Decode a row of JPEG pictures without a container, and say how long it takes.
//!
//!     cargo run -r -p xvp-picture --example decode_jpeg -- <input.mjpeg> [output.yuv]

#[path = "../tests/packets/jpeg.rs"]
mod packets;

use std::io::Write;
use std::time::{Duration, Instant};
use xvp_picture::jpeg::Decoder;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&args[0]).unwrap();
    let packets = packets::pictures(&data);
    let mut out = args.get(1).map(|path| std::fs::File::create(path).unwrap());
    let mut decoder = Decoder::default();
    let (mut count, mut damaged) = (0, 0);
    let mut spent = Duration::ZERO;
    for (at, packet) in packets.iter().enumerate() {
        let start = Instant::now();
        if let Err(error) = decoder.decode(packet, at as i64) {
            eprintln!("packet {at}: {error}");
        }
        spent += start.elapsed();
        while let Some(shown) = decoder.shown() {
            count += 1;
            damaged += usize::from(shown.damaged);
            if let Some(out) = &mut out {
                out.write_all(&shown.picture.packed()).unwrap();
            }
        }
    }
    let rate = f64::from(count) / spent.as_secs_f64();
    let bits = data.len() as f64 * 8. / f64::from(count) * 30. / 1e6;
    println!("{count} pictures, {damaged} damaged, {rate:.0} per second, {bits:.0} Mbit/s at 30");
}
