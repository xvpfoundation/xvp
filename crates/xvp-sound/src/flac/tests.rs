use super::{Decoder, random};
use crate::{Error, Place, Sound};

/// Samples as they are in a [`Sound`].
fn heard(sound: &[Vec<i64>], depth: u32) -> Vec<Vec<f32>> {
    let quietest = 1. / (1_u64 << (depth - 1)) as f32;
    let samples = |channel: &Vec<i64>| channel.iter().map(|&it| it as f32 * quietest).collect();
    sound.iter().map(samples).collect()
}

fn samples(sound: Sound) -> Vec<Vec<f32>> {
    sound
        .channels
        .into_iter()
        .map(|(_, samples)| samples)
        .collect()
}

#[test]
fn every_stream_gives_the_samples_that_it_was_made_from() {
    for seed in 0..80 {
        let (stream, sounds) = random::make(seed);
        let mut decoder = Decoder::new(&stream.config).unwrap();
        for ((packet, _), expected) in stream.packets.iter().zip(&sounds) {
            let sound = decoder.decode(packet).unwrap();
            assert_eq!(sound.rate, stream.rate);
            assert!(samples(sound) == heard(expected, stream.depth), "{seed}");
        }
    }
}

#[test]
fn a_damaged_frame_costs_nothing_but_itself() {
    let mut refused = 0;
    for seed in 0..15 {
        let (stream, sounds) = random::make(seed);
        let mut decoder = Decoder::new(&stream.config).unwrap();
        let mut random = crate::made::Random::new(seed);
        for ((packet, _), expected) in stream.packets.iter().zip(&sounds) {
            for _ in 0..20 {
                let mut broken = packet.clone();
                let at = random.below(packet.len() as u32) as usize;
                match random.below(3) {
                    0 => broken.truncate(at),
                    1 => broken[at] ^= 1 << random.below(8),
                    _ => broken[at..].fill(random.any() as u8),
                }
                if broken != *packet {
                    assert_eq!(decoder.decode(&broken), Err(Error::Damaged));
                    refused += 1;
                }
            }
            let sound = decoder.decode(packet).unwrap();
            assert!(samples(sound) == heard(expected, stream.depth), "{seed}");
        }
    }
    assert!(refused > 400);
}

/// One channel after the other that has nothing but its number in it.
fn numbers(channels: u8) -> (Vec<u8>, Vec<u8>) {
    let mut config = vec![0; 34];
    config[10..14]
        .copy_from_slice(&(48_000 << 12 | u32::from(channels - 1) << 9 | 7 << 4).to_be_bytes());
    // Eight bits, and 192 samples that are all the same.
    let mut packet = vec![0xff, 0xf8, 0x1a, (channels - 1) << 4 | 2, 0];
    packet.push(super::checksum::short(&packet));
    packet.extend((1..=channels).flat_map(|number| [0, number]));
    packet.extend(super::checksum::long(&packet).to_be_bytes());
    (config, packet)
}

fn places(sound: &Sound) -> Vec<Place> {
    let numbers = sound.channels.iter().map(|(_, samples)| samples[0] * 128.);
    assert!(numbers.eq((1..=sound.channels.len()).map(|number| number as f32)));
    sound.channels.iter().map(|(place, _)| *place).collect()
}

#[test]
fn channels_play_where_the_standard_says() {
    use Place::*;
    let all: [&[Place]; 8] = [
        &[Center],
        &[Left, Right],
        &[Left, Right, Center],
        &[Left, Right, BackLeft, BackRight],
        &[Left, Right, Center, BackLeft, BackRight],
        &[Left, Right, Center, Low, BackLeft, BackRight],
        &[Left, Right, Center, Low, BackCenter, SideLeft, SideRight],
        &[
            Left, Right, Center, Low, BackLeft, BackRight, SideLeft, SideRight,
        ],
    ];
    for (count, expected) in (1..).zip(all) {
        let (config, packet) = numbers(count);
        let sound = Decoder::new(&config).unwrap().decode(&packet).unwrap();
        assert_eq!(places(&sound), expected);
    }
}

#[test]
fn a_mask_says_where_channels_play() {
    use Place::*;
    let play = |mask: u32, count: u8| {
        let (config, packet) = numbers(count);
        let mut decoder = Decoder::new(&config).unwrap().with_mask(mask);
        places(&decoder.decode(&packet).unwrap())
    };
    assert_eq!(play(0x33, 4), [Left, Right, BackLeft, BackRight]);
    assert_eq!(play(0x107, 4), [Left, Right, Center, BackCenter]);
    assert_eq!(play(0x5003, 4), [Left, Right, TopFrontLeft, TopFrontRight]);
    // The channels behind those that have a place are not for playing.
    assert_eq!(play(3, 4), [Left, Right]);
    // No place at all, and more than there are channels.
    assert_eq!(play(0, 2), [Left, Right]);
    assert_eq!(play(0x33, 2), [Left, Right]);
}

#[test]
fn a_frame_can_differ_from_the_start_of_its_stream() {
    // That has two channels behind the listener, with 16 bits at another rate.
    let mut config = vec![0; 34];
    config[10..14].copy_from_slice(&(44_100_u32 << 12 | 1 << 9 | 15 << 4).to_be_bytes());
    let mut decoder = Decoder::new(&config).unwrap().with_mask(0x30);
    for channels in [6, 1, 2, 8] {
        let sound = decoder.decode(&numbers(channels).1).unwrap();
        assert_eq!(sound.rate, 48_000);
        let places = places(&sound);
        assert_eq!(places.len(), channels.into());
        assert_eq!(places[0] == Place::BackLeft, channels == 2);
    }
}

#[test]
fn samples_of_32_bits_go_to_the_nearest_number() {
    let mut config = vec![0; 34];
    config[10..14].copy_from_slice(&(48_000_u32 << 12 | 31 << 4).to_be_bytes());
    let play = |sample: i32| {
        let mut packet = vec![0xff, 0xf8, 0x1a, 7 << 1, 0];
        packet.push(super::checksum::short(&packet));
        packet.push(0);
        packet.extend(sample.to_be_bytes());
        packet.extend(super::checksum::long(&packet).to_be_bytes());
        let mut decoder = Decoder::new(&config).unwrap();
        samples(decoder.decode(&packet).unwrap())[0][191]
    };
    assert_eq!(play(i32::MIN), -1.);
    assert_eq!(play(i32::MAX), 1.);
    assert_eq!(play(1 << 30), 0.5);
    assert_eq!(play(1), 1. / (1_u32 << 31) as f32);
}

#[test]
fn nothing_else_is_taken_for_a_frame() {
    let mut decoder = Decoder::new(&numbers(2).0).unwrap();
    for data in [
        &b""[..],
        b"\xff",
        b"\xff\xf8",
        b"fLaC\0\0\0\x22",
        &[0; 64],
        &[255; 64],
    ] {
        assert_eq!(decoder.decode(data), Err(Error::Damaged));
    }
    assert!(Decoder::new(b"").is_none());
    assert!(Decoder::new(&[0; 33]).is_none());
}
