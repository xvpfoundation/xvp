use super::{
    Decoder,
    random::{self, Reader},
};
use crate::{Error, Place, Sound};

fn play(decoder: &mut Decoder, packets: &[(Vec<u8>, u32)]) -> Vec<Sound> {
    let sounds = packets.iter().map(|(packet, samples)| {
        let sound = decoder.decode(packet).unwrap();
        assert_eq!(sound.len(), *samples as usize);
        sound
    });
    sounds.collect()
}

#[test]
fn every_stream_plays_all_its_channels() {
    for seed in 0..50 {
        let readers = [Reader::Everybody, Reader::Apple, Reader::Ffmpeg];
        let stream = random::stream(seed, readers[seed as usize % 3]);
        let mut decoder = Decoder::new(&stream.config).unwrap();
        for sound in play(&mut decoder, &stream.packets) {
            assert_eq!(sound.rate, stream.rate);
            assert_eq!(sound.channels.len(), stream.channels as usize);
            assert!(sound.channels.is_sorted_by_key(|(place, _)| *place));
            let all = sound.channels.iter().flat_map(|(_, samples)| samples);
            assert!(all.copied().all(|sample| (-1. ..=1.).contains(&sample)));
        }
    }
}

#[test]
fn damage_ends_with_the_packet() {
    let mut random = crate::made::Random::new(1);
    let mut refused = 0;
    for seed in 0..15 {
        let stream = random::stream(seed, Reader::Apple);
        let expected = play(&mut Decoder::new(&stream.config).unwrap(), &stream.packets);
        let mut decoder = Decoder::new(&stream.config).unwrap();
        for ((packet, _), expected) in stream.packets.iter().zip(expected) {
            for _ in 0..20 {
                let mut broken = packet.clone();
                let at = random.below(packet.len() as u32) as usize;
                match random.below(3) {
                    0 => broken.truncate(at),
                    1 => broken[at] ^= 1 << random.below(8),
                    _ => broken[at..].fill(random.any() as u8),
                }
                refused += usize::from(decoder.decode(&broken).is_err());
            }
            assert!(decoder.decode(packet) == Ok(expected), "{seed}");
        }
    }
    assert!(refused > 100, "only {refused} were refused");
}

#[test]
fn a_packet_without_its_end_is_damaged() {
    for seed in 0..20 {
        let stream = random::stream(seed, Reader::Everybody);
        let mut decoder = Decoder::new(&stream.config).unwrap();
        for (packet, _) in &stream.packets {
            // What says that nothing follows, and the bits up to a whole byte, fit into two.
            for len in [packet.len() - 2, packet.len() / 2, 1, 0] {
                assert_eq!(
                    decoder.decode(&packet[..len]),
                    Err(Error::Damaged),
                    "{seed}"
                );
            }
        }
    }
}

/// The cookie of a stream with so many channels, and packets of 16 samples.
fn cookie(channels: u8, depth: u8) -> Vec<u8> {
    let start = [0, 0, 0, 16, 0, depth, 40, 10, 14, channels, 0, 255];
    [&start[..], &[0; 8], &48_000_u32.to_be_bytes()].concat()
}

/// Writes bits, the first one in the highest place.
#[derive(Default)]
struct Writer(Vec<bool>);

impl Writer {
    fn write(&mut self, count: u32, value: u32) -> &mut Self {
        self.0
            .extend((0..count).rev().map(|at| value >> at & 1 == 1));
        self
    }

    fn bytes(&self) -> Vec<u8> {
        let byte = |bits: &[bool]| {
            let set = bits.iter().enumerate().filter(|(_, bit)| **bit);
            set.map(|(at, _)| 0x80 >> at).sum()
        };
        self.0.chunks(8).map(byte).collect()
    }
}

/// A packet whose first channel is one, the next one two and so on, without compression.
fn numbers(elements: &[u32]) -> Vec<u8> {
    let mut writer = Writer::default();
    let mut number = 0;
    for &element in elements {
        let count = if element == 1 { 2 } else { 1 };
        writer
            .write(3, element)
            .write(4, 0)
            .write(12, 0)
            .write(4, 1);
        for _ in 0..16 {
            (1..=count).for_each(|at| _ = writer.write(16, number + at));
        }
        number += count;
    }
    writer.write(3, 7).bytes()
}

#[test]
fn channels_play_where_apple_puts_them() {
    use Place::*;
    type Heard<'a> = &'a [(Place, i32)];
    let all: [(&[u32], Heard); 8] = [
        (&[0], &[(Center, 1)]),
        (&[1], &[(Left, 1), (Right, 2)]),
        (&[0, 1], &[(Left, 2), (Right, 3), (Center, 1)]),
        (
            &[0, 1, 0],
            &[(Left, 2), (Right, 3), (Center, 1), (BackCenter, 4)],
        ),
        (
            &[0, 1, 1],
            &[
                (Left, 2),
                (Right, 3),
                (Center, 1),
                (BackLeft, 4),
                (BackRight, 5),
            ],
        ),
        (
            &[0, 1, 1, 3],
            &[
                (Left, 2),
                (Right, 3),
                (Center, 1),
                (Low, 6),
                (BackLeft, 4),
                (BackRight, 5),
            ],
        ),
        (
            &[0, 1, 1, 0, 3],
            &[
                (Left, 2),
                (Right, 3),
                (Center, 1),
                (Low, 7),
                (BackLeft, 4),
                (BackRight, 5),
                (BackCenter, 6),
            ],
        ),
        (
            &[0, 1, 1, 1, 3],
            &[
                (Left, 4),
                (Right, 5),
                (Center, 1),
                (Low, 8),
                (BackLeft, 6),
                (BackRight, 7),
                (LeftOfCenter, 2),
                (RightOfCenter, 3),
            ],
        ),
    ];
    for (count, (elements, expected)) in (1..).zip(all) {
        let mut decoder = Decoder::new(&cookie(count, 16)).unwrap();
        let sound = decoder.decode(&numbers(elements)).unwrap();
        let heard = sound
            .channels
            .iter()
            .map(|(place, all)| (*place, (all[15] * 32768.) as i32));
        assert_eq!(heard.collect::<Vec<_>>(), expected);
    }
}

#[test]
fn a_packet_has_all_channels_and_no_more() {
    let mut decoder = Decoder::new(&cookie(3, 16)).unwrap();
    for elements in [&[0, 1][..], &[1, 0], &[0, 0, 0], &[3, 1]] {
        assert_eq!(
            decoder.decode(&numbers(elements)).unwrap().channels.len(),
            3
        );
    }
    // Too few, two where one is missing, and kinds that nobody uses.
    for elements in [&[][..], &[0], &[1], &[0, 0], &[1, 1], &[2, 1], &[5, 1]] {
        assert_eq!(
            decoder.decode(&numbers(elements)),
            Err(Error::Damaged),
            "{elements:?}"
        );
    }
    // The end is not needed.
    let packet = numbers(&[0, 1]);
    assert!(decoder.decode(&packet[..packet.len() - 1]).is_ok());
    assert!(decoder.decode(&packet[..packet.len() - 2]).is_err());
}

#[test]
fn bytes_that_are_not_sound_are_left_out() {
    let mut writer = Writer::default();
    writer.write(3, 6).write(4, 0);
    // One that goes on with the next whole byte, which is one bit away, and one that does not.
    writer
        .write(3, 4)
        .write(4, 0)
        .write(1, 1)
        .write(8, 2)
        .write(1, 1)
        .write(16, 0xffff);
    writer
        .write(3, 4)
        .write(4, 5)
        .write(1, 0)
        .write(8, 255)
        .write(8, 1);
    (0..256).for_each(|_| _ = writer.write(8, 0xff));
    // A little to fill, and more than four bits can say.
    writer.write(3, 6).write(4, 2).write(16, 0xffff);
    writer.write(3, 6).write(4, 15).write(8, 1);
    (0..15).for_each(|_| _ = writer.write(8, 0xff));
    // A short element of one sample.
    writer
        .write(3, 0)
        .write(16, 0)
        .write(4, 9)
        .write(32, 1)
        .write(16, 0x4000);
    let mut decoder = Decoder::new(&cookie(1, 16)).unwrap();
    let sound = decoder.decode(&writer.bytes()).unwrap();
    assert_eq!(sound.channels, [(Place::Center, vec![0.5])]);
}

#[test]
fn a_packet_can_be_shorter_but_never_longer() {
    let play = |samples: u32| {
        let mut writer = Writer::default();
        writer
            .write(3, 0)
            .write(16, 0)
            .write(4, 9)
            .write(32, samples);
        (0..samples.min(20)).for_each(|_| _ = writer.write(16, 1));
        let sound = Decoder::new(&cookie(1, 16))
            .unwrap()
            .decode(&writer.bytes());
        sound.map(|sound| sound.len())
    };
    assert_eq!(play(1), Ok(1));
    assert_eq!(play(16), Ok(16));
    for samples in [0, 17, 0x1_0000, 0x1_0001, u32::MAX] {
        assert_eq!(play(samples), Err(Error::Damaged), "{samples}");
    }
}

#[test]
fn a_file_that_packs_nothing_needs_no_numbers_for_the_code() {
    let mut cookie = cookie(1, 16);
    cookie[6..9].fill(0);
    let mut decoder = Decoder::new(&cookie).unwrap();
    let sound = decoder.decode(&numbers(&[0])).unwrap();
    assert_eq!(sound.channels, [(Place::Center, vec![1. / 32768.; 16])]);
    // There is no code without low bits, so this packet belongs to something else.
    let mut writer = Writer::default();
    writer.write(3, 0).write(20, 0).write(32, 0);
    (0..64).for_each(|_| _ = writer.write(8, 0));
    assert_eq!(decoder.decode(&writer.bytes()), Err(Error::Damaged));
    cookie[8] = 14;
    let mut decoder = Decoder::new(&cookie).unwrap();
    assert!(decoder.decode(&writer.bytes()).is_ok());
}

#[test]
fn both_parts_of_a_packet_are_equally_long() {
    let play = |second: u32| {
        let mut writer = Writer::default();
        writer
            .write(3, 0)
            .write(16, 0)
            .write(4, 9)
            .write(32, 2)
            .write(32, 0);
        writer
            .write(3, 1)
            .write(16, 0)
            .write(4, 9)
            .write(32, second);
        (0..2 * second).for_each(|_| _ = writer.write(16, 0));
        Decoder::new(&cookie(3, 16))
            .unwrap()
            .decode(&writer.bytes())
            .is_ok()
    };
    assert!(play(2));
    assert!(!play(1) && !play(3));
}

#[test]
fn samples_have_all_their_bits() {
    let play = |depth: u8, sample: u32| {
        let mut writer = Writer::default();
        writer
            .write(3, 0)
            .write(16, 0)
            .write(4, 9)
            .write(32, 1)
            .write(depth.into(), sample);
        let sound = Decoder::new(&cookie(1, depth))
            .unwrap()
            .decode(&writer.bytes());
        sound.unwrap().channels[0].1[0]
    };
    for depth in [16, 20, 24, 32] {
        assert_eq!(play(depth, 1), 1. / (1_u32 << (depth - 1)) as f32);
        assert_eq!(play(depth, u32::MAX), -1. / (1_u32 << (depth - 1)) as f32);
        assert_eq!(play(depth, 1 << (depth - 1)), -1.);
    }
    assert_eq!(play(24, 0x7f_ffff), 1. - 1. / (1 << 23) as f32);
}
