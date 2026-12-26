use super::{Decoder, PATIENCE, packet_len, random::*};
use crate::Place;
use std::sync::LazyLock;

/// One stream of each layout, plain and enhanced, with noise and everything else.
static STREAMS: LazyLock<Vec<(Shape, Vec<u8>)>> = LazyLock::new(|| {
    let make = |seed: u64| {
        let (enhanced, mode) = (!seed.is_multiple_of(3), (seed / 3 % 8) as usize);
        let shape = Shape {
            enhanced,
            rate: (seed % 3) as usize,
            mode,
            low: seed / 8 % 2 == 1,
            exact: false,
            // Two more channels in the back and two at the sides.
            extra: (seed % 3 == 2).then_some(0x1a00),
        };
        (shape, stream(shape, 4, seed + 1))
    };
    (0..48).map(make).collect()
});

fn packets(mut data: &[u8]) -> Vec<&[u8]> {
    let mut packets = Vec::new();
    while let Some(len) = packet_len(data) {
        let (packet, rest) = data.split_at(len.min(data.len()));
        packets.push(packet);
        data = rest;
    }
    packets
}

#[test]
fn every_layout_plays_all_its_channels() {
    for (shape, data) in STREAMS.iter() {
        let packets = packets(data);
        assert_eq!(packets.len(), 4, "{shape:?}");
        assert_eq!(packets.concat(), *data);
        let mut decoder = Decoder::default();
        for packet in packets {
            let sound = decoder.decode(packet).unwrap();
            assert_eq!(sound.rate, [48_000, 44_100, 32_000][shape.rate]);
            assert!([256, 512, 768, 1536].contains(&sound.len()));
            let mut count = [2, 1, 2, 3, 3, 4, 4, 5][shape.mode] + usize::from(shape.low);
            if shape.extra.is_some() {
                let places = [
                    Place::BackLeft,
                    Place::BackRight,
                    Place::SideLeft,
                    Place::SideRight,
                ];
                let has = |place| sound.channels.iter().any(|(other, _)| *other == place);
                assert!(places.into_iter().all(has), "{shape:?}");
                count = count.max(4);
            }
            assert!(sound.channels.len() >= count, "{shape:?}");
            for (_, samples) in &sound.channels {
                assert_eq!(samples.len(), sound.len());
                assert!(samples.iter().all(|sample| sample.is_finite()));
            }
        }
    }
}

#[test]
fn a_stream_sounds_the_same_every_time() {
    let (_, data) = &STREAMS[23];
    let play = || {
        let mut decoder = Decoder::default();
        let sounds = packets(data).into_iter().map(|p| decoder.decode(p));
        sounds.collect::<Result<Vec<_>, _>>().unwrap()
    };
    assert_eq!(play(), play());
}

/// Broken packets are refused or play, and those behind them play as before.
#[test]
fn damage_ends_with_the_packet() {
    let mut random = Random(7);
    let mut next = move |below: usize| random.next() as usize % below;
    let mut refused = 0;
    for (shape, data) in STREAMS.iter() {
        let packets = packets(data);
        for _ in 0..12 {
            let mut decoder = Decoder::default();
            let mut broken = packets[0].to_vec();
            match next(3) {
                0 => broken.truncate(next(broken.len())),
                1 => {
                    for _ in 0..=next(8) {
                        let at = next(broken.len());
                        broken[at] ^= 1 << next(8);
                    }
                }
                _ => {
                    let at = next(broken.len());
                    broken[at..].fill(next(256) as u8);
                }
            }
            refused += usize::from(decoder.decode(&broken).is_err());
            for packet in &packets[1..] {
                assert!(decoder.decode(packet).is_ok(), "{shape:?}");
            }
        }
    }
    assert!(refused > 100, "only {refused} were refused");
}

#[test]
fn a_wrong_checksum_counts_once_the_stream_has_had_right_ones() {
    let (_, data) = &STREAMS[0];
    let packets = packets(data);
    let mut broken = packets[1].to_vec();
    *broken.last_mut().unwrap() ^= 1;
    let mut decoder = Decoder::default();
    // How many are refused until the decoder gives up on the checksums.
    let mut refused = |right: usize| {
        for _ in 0..right {
            assert!(decoder.decode(packets[0]).is_ok());
        }
        let outcomes: Vec<_> = (0..12).map(|_| decoder.decode(&broken)).collect();
        let refused = outcomes.iter().take_while(|sound| sound.is_err()).count();
        assert!(outcomes[refused..].iter().all(Result::is_ok));
        refused
    };
    // This writer may not know how, and is right once by accident.
    assert_eq!(refused(0), 0);
    assert_eq!(refused(1), 1);
    assert_eq!(refused(2), PATIENCE as usize);
    assert_eq!(refused(12), PATIENCE as usize);
}

#[test]
fn nothing_else_is_taken_for_a_packet() {
    for data in [
        &b""[..],
        b"\x0b",
        b"\x0b\x77",
        b"RIFF    WAVEfmt ",
        &[0; 64],
        &[255; 64],
    ] {
        assert_eq!(packet_len(data), None);
        assert!(Decoder::default().decode(data).is_err());
    }
}
