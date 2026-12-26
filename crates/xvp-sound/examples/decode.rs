//! Decode a plain AC-3 stream, and compare it with what another decoder made of it:
//! 32-bit samples, all channels next to each other. A third path gets our samples.
//!
//! `ffmpeg -i in.ac3 -f f32le other.f32`
//! `cargo run --release -p xvp-sound --example decode -- in.ac3 other.f32`

use std::{env, fs, io, time::Instant};
use xvp_sound::ac3::{Decoder, packet_len};

fn main() -> io::Result<()> {
    let mut paths = env::args().skip(1);
    let input = paths
        .next()
        .ok_or_else(|| io::Error::other("which stream?"))?;
    let data = fs::read(&input)?;
    let mut data = &data[..];
    let mut decoder = Decoder::default();
    let mut out = Vec::new();
    let mut places = Vec::new();
    let (mut packets, mut failed, mut seconds) = (0, 0, 0.);
    let start = Instant::now();
    while let Some(len) = packet_len(data) {
        let (packet, rest) = data.split_at(len.min(data.len()));
        data = rest;
        packets += 1;
        match decoder.decode(packet) {
            Ok(sound) => {
                seconds += sound.len() as f64 / f64::from(sound.rate);
                places = sound.channels.iter().map(|(place, _)| *place).collect();
                for at in 0..sound.len() {
                    out.extend(sound.channels.iter().map(|(_, channel)| channel[at]));
                }
            }
            Err(error) => {
                failed += 1;
                eprintln!("packet {packets}: {error}");
            }
        }
    }
    let speed = seconds / start.elapsed().as_secs_f64();
    println!("{input}: {packets} packets, {failed} failed, {seconds:.2} s, {speed:.0}x");
    let Some(other) = paths.next() else {
        return Ok(());
    };
    if let Some(own) = paths.next() {
        let bytes = out.iter().flat_map(|sample: &f32| sample.to_le_bytes());
        fs::write(own, bytes.collect::<Vec<_>>())?;
    }
    let other = fs::read(other)?;
    let (other, _) = other.as_chunks::<4>();
    let other: Vec<f32> = other
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect();
    if other.len() != out.len() {
        println!("  {} samples here, {} there", out.len(), other.len());
    }
    for (at, place) in places.iter().enumerate() {
        let pairs = || {
            let own = out.iter().zip(&other).skip(at).step_by(places.len());
            own.map(|(&a, &b)| (f64::from(a), f64::from(b)))
        };
        let power: f64 = pairs().map(|(_, b)| b * b).sum();
        let noise: f64 = pairs().map(|(a, b)| (a - b) * (a - b)).sum();
        let most = pairs().map(|(a, b)| (a - b).abs()).fold(0., f64::max);
        let level = 10. * (power / noise).log10();
        println!("  {place:?}: {level:.1} dB above the difference, at most {most:.1e}");
        let values: Vec<_> = pairs().collect();
        // A quiet block after a loud one still has the rounding of the loud one.
        let mean = power * 256. / values.len() as f64;
        let wrong = values.chunks(256).position(|block| {
            let power: f64 = block.iter().map(|(_, b)| b * b).sum();
            let noise: f64 = block.iter().map(|(a, b)| (a - b) * (a - b)).sum();
            noise > 1e-9 * (power + mean)
        });
        if let Some(block) = wrong {
            println!("    first different in block {block}, frame {}", block / 6);
        }
    }
    Ok(())
}
