//! Hand damaged and hostile packets to the decoders for FLAC, ALAC and ADPCM.
//!
//! Every input follows from its number, so a failure names all that it takes to see it
//! again. `XVP_INPUTS` asks for more than the usual few, and `XVP_INPUT` for just one.

#[path = "../../xvp-core/tests/damaged/change.rs"]
mod change;
mod streams;

use change::{Random, damage};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::LazyLock,
    time::{Duration, Instant},
};
use streams::{Decoder, Stream, mixed, print};
use xvp_sound::Error;

/// The limit is generous, because the test also runs on busy machines.
const PATIENCE: Duration = Duration::from_secs(10);

static STREAMS: LazyLock<Vec<Stream>> = LazyLock::new(streams::all);

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// Run a check for many numbers, and say which one fails.
fn try_all(name: &str, usual: u64, check: impl Fn(&mut Random)) {
    let count = number("XVP_INPUTS").unwrap_or(usual);
    let all = number("XVP_INPUT").map_or(0..count, |only| only..only + 1);
    for input in all {
        let begin = Instant::now();
        let run = AssertUnwindSafe(|| check(&mut Random::new(name, input)));
        assert!(catch_unwind(run).is_ok(), "{name}: input {input} failed");
        let took = begin.elapsed();
        assert!(took < PATIENCE, "{name}: input {input} took {took:?}");
    }
}

/// Decode packets. Whatever they hold, what comes out is sound, and a packet that is not
/// fine is damaged. Anything else would end a film.
fn play(decoder: &mut Decoder, packets: &[Vec<u8>]) {
    for packet in packets {
        match decoder.decode(packet) {
            Ok(sound) => {
                assert!((1..=8).contains(&sound.channels.len()));
                assert!((1..=65_536).contains(&sound.len()));
                assert!(
                    sound
                        .channels
                        .iter()
                        .all(|(_, all)| all.len() == sound.len())
                );
                assert!(sound.channels.is_sorted_by(|(a, _), (b, _)| a < b));
                assert!(mixed(&sound).all(|sample| sample.abs() <= 1.));
            }
            Err(error) => assert_eq!(error, Error::Damaged),
        }
    }
}

/// Nothing of what was wrong stays: the good stream sounds as if nothing had happened.
fn recovers(decoder: &mut Decoder, stream: &Stream) {
    decoder.reset();
    for (packet, expected) in &stream.packets {
        let sound = decoder.decode(packet).unwrap();
        assert_eq!(print(mixed(&sound)), *expected, "{}", stream.name);
    }
}

fn decoder(stream: &Stream) -> Decoder {
    Decoder::new(stream.kind(), &stream.config, stream.channels, stream.rate).unwrap()
}

#[test]
fn damaged_packets_cost_nothing_but_themselves() {
    try_all("packets", 600, |random| {
        let [stream, other] = [random.pick(&STREAMS), random.pick(&STREAMS)];
        let mut packets = Vec::new();
        for (packet, _) in &stream.packets {
            let other = &random.pick(&other.packets).0;
            // Lost, twice, cut short, in another order, or with one of another kind.
            match random.below(8) {
                0 => {}
                1 => packets.extend([packet.clone(), packet.clone()]),
                2 => packets.push(packet[..random.below(packet.len())].to_vec()),
                3 => packets.insert(random.below(packets.len()), packet.clone()),
                4 => packets.push([&packet[..], other].concat()),
                5 => packets.push(other.clone()),
                _ => packets.push(damage(random, packet, other)),
            }
        }
        let mut decoder = decoder(stream);
        play(&mut decoder, &packets);
        recovers(&mut decoder, stream);
    });
}

#[test]
fn a_damaged_configuration_is_refused_or_plays() {
    try_all("configuration", 600, |random| {
        let [stream, other] = [random.pick(&STREAMS), random.pick(&STREAMS)];
        let config = damage(random, &stream.config, &other.config);
        let (channels, rate) = if random.once_in(4) {
            (random.below(12), random.any() as u32)
        } else {
            (stream.channels, stream.rate)
        };
        if let Some(mut decoder) = Decoder::new(stream.kind(), &config, channels, rate) {
            let packets: Vec<_> = stream
                .packets
                .iter()
                .map(|(packet, _)| packet.clone())
                .collect();
            play(&mut decoder, &packets);
        }
    });
}

#[test]
fn noise_ends_with_the_packet() {
    try_all("noise", 600, |random| {
        let stream = random.pick(&STREAMS);
        let mut packets = Vec::new();
        for _ in 0..1 + random.below(6) {
            // Often it follows a good beginning, and many zeros or ones are special.
            let good = &random.pick(&stream.packets).0;
            let mut packet = good[..random.below(good.len().min(60))].to_vec();
            let (fill, often) = (*random.pick(&[0, 0xff]), random.below(5));
            for _ in 0..random.below(3000) {
                let is_filled = random.below(4) < often;
                packet.push(if is_filled { fill } else { random.any() as u8 });
            }
            packets.push(packet);
        }
        let mut decoder = decoder(stream);
        play(&mut decoder, &packets);
        recovers(&mut decoder, stream);
    });
}
