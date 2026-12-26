//! Hand damaged and hostile MPEG-1 and MPEG-2 streams to the decoder.
//!
//! Every input follows from its number, so a failure names all that it takes to see it
//! again. `XVP_INPUTS` asks for more than the usual few, and `XVP_INPUT` for just one.

#[path = "../../xvp-core/tests/damaged/change.rs"]
mod change;
#[path = "packets/mpeg2.rs"]
mod packets;

use change::{Random, damage};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use xvp_picture::mpeg2::{Decoder, Shown, describe};

/// The limit is generous, because the test also runs on busy machines.
const PATIENCE: Duration = Duration::from_secs(10);

/// Streams that other decoders agree on.
static STREAMS: LazyLock<Vec<Vec<u8>>> = LazyLock::new(|| {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/alike_mpeg2");
    let files = std::fs::read_dir(folder).unwrap();
    let paths = files.map(|file| file.unwrap().path());
    let mut paths: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|end| end == "m2v"))
        .collect();
    paths.sort();
    let streams = paths.iter().map(|path| std::fs::read(path).unwrap());
    streams.collect()
});

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// Run a check for many numbers, and say which one fails.
fn try_all(name: &str, usual: u64, check: impl Fn(&mut Random, &mut Decoder)) {
    let count = number("XVP_INPUTS").unwrap_or(usual);
    let all = number("XVP_INPUT").map_or(0..count, |only| only..only + 1);
    for input in all {
        let begin = Instant::now();
        let run = AssertUnwindSafe(|| {
            let random = &mut Random::new(name, input);
            let mut decoder = Decoder::default();
            check(random, &mut decoder);
            recovers(random, decoder);
        });
        assert!(catch_unwind(run).is_ok(), "{name}: input {input} failed");
        let took = begin.elapsed();
        assert!(took < PATIENCE, "{name}: input {input} took {took:?}");
    }
}

/// Decode packets with their times. Whatever they hold, each time comes out once at most,
/// and every picture is complete.
fn play(decoder: &mut Decoder, packets: &[(i64, &[u8])]) -> Vec<Shown> {
    let mut left: Vec<i64> = Vec::new();
    let mut all = Vec::new();
    for at in 0..=packets.len() {
        match packets.get(at) {
            Some((time, packet)) => {
                left.push(*time);
                let _ = decoder.decode(packet, *time);
            }
            None => decoder.finish(),
        }
        while let Some(shown) = decoder.shown() {
            let place = left.iter().position(|time| *time == shown.time);
            left.swap_remove(place.expect("nobody gave this time"));
            let picture = &shown.picture;
            assert!(picture.width > 0 && picture.height > 0);
            for (plane, shrink) in picture.planes.iter().zip([1, 2, 2]) {
                assert!(plane.stride * shrink >= picture.width);
                let lines = plane.samples.len() / plane.stride;
                assert!(lines * shrink >= picture.height);
                assert!(plane.samples.len() <= 4096 * 4096 + 16 * 4096);
            }
            all.push(shown);
        }
    }
    all
}

/// Nothing of what was wrong stays: a good stream looks as if it was the first one.
fn recovers(random: &mut Random, mut used: Decoder) {
    let stream = random.pick(&STREAMS);
    let packets: Vec<_> = (0..).zip(packets::packets(stream)).collect();
    let again = play(&mut used, &packets);
    let first = play(&mut Decoder::default(), &packets);
    assert_eq!(again.len(), first.len());
    for (again, first) in again.iter().zip(&first) {
        assert!(again.time == first.time && again.damaged == first.damaged);
        assert!(Arc::ptr_eq(&again.picture, &first.picture) || again.picture == first.picture);
    }
}

#[test]
fn damaged_streams_show_what_is_left() {
    try_all("stream", 600, |random, decoder| {
        let [stream, other] = [random.pick(&STREAMS), random.pick(&STREAMS)];
        let stream = damage(random, stream, other);
        let _ = describe(&stream);
        let packets: Vec<_> = (0..).zip(packets::packets(&stream)).collect();
        play(decoder, &packets);
    });
}

#[test]
fn damaged_packets_show_what_is_left() {
    try_all("packets", 600, |random, decoder| {
        let [stream, other] = [random.pick(&STREAMS), random.pick(&STREAMS)];
        let mut packets = Vec::new();
        for (time, packet) in packets::packets(stream).into_iter().enumerate() {
            // Lost, twice, cut short, in another order, with one of another film, or at a
            // time that makes no sense.
            let time = match random.below(12) {
                0 => i64::MIN,
                1 => i64::MAX,
                2 => random.any() as i64,
                _ => time as i64,
            };
            match random.below(8) {
                0 if time > 0 => {}
                1 => packets.extend([(time, packet.to_vec()), (time, packet.to_vec())]),
                2 => packets.push((time, packet[..random.below(packet.len())].to_vec())),
                3 => packets.insert(random.below(packets.len()), (time, packet.to_vec())),
                4 => packets.push((time, damage(random, packet, other))),
                5 => packets.push((
                    time,
                    [packet, *random.pick(&packets::packets(other))].concat(),
                )),
                _ => packets.push((time, packet.to_vec())),
            }
        }
        let packets: Vec<_> = packets.iter().map(|(time, all)| (*time, &**all)).collect();
        play(decoder, &packets);
    });
}

#[test]
fn noise_is_not_a_picture() {
    try_all("noise", 600, |random, decoder| {
        // Often it follows a good beginning, and start codes make it look like more.
        let stream = random.pick(&STREAMS);
        let good = packets::packets(stream);
        let begin = if random.once_in(4) {
            0
        } else {
            random.below(good.len())
        };
        let mut packets = good[..begin].concat();
        for _ in 0..random.below(12) {
            let kind = *random.pick(&[0, 0, 1, 2, 3, 4, 0xaf, 0xb3, 0xb5, 0xb5, 0xb7, 0xb8]);
            packets.extend([0, 0, 1, kind]);
            let zeros = random.below(4);
            for _ in 0..random.below(200) {
                let byte = random.any();
                // Many zeros are the marker of a part.
                let dark = (byte >> 8) as usize % 4 < zeros;
                packets.push(if dark { 0 } else { byte as u8 });
            }
        }
        let packets: Vec<_> = (0..).zip(packets::packets(&packets)).collect();
        play(decoder, &packets);
    });
}
