use super::{
    Decoder,
    random::{self, Kind},
};
use crate::{Error, Place, Sound};

/// The samples of all channels as they were before somebody made fractions of them.
fn numbers(sound: Result<Sound, Error>) -> Vec<Vec<i32>> {
    let sound = sound.unwrap();
    let whole = |sample: &f32| (sample * 32768.) as i32;
    sound
        .channels
        .iter()
        .map(|(_, samples)| samples.iter().map(whole).collect())
        .collect()
}

fn ima(packet: &[u8]) -> Vec<i32> {
    numbers(Decoder::ima(1, 8_000).unwrap().decode(packet)).remove(0)
}

fn microsoft(config: &[u8], packet: &[u8]) -> Vec<i32> {
    let mut decoder = Decoder::microsoft(1, 8_000, config).unwrap();
    numbers(decoder.decode(packet)).remove(0)
}

#[test]
fn a_block_begins_with_a_sample_and_goes_on_in_steps() {
    // The sizes of the first steps.
    const STEPS: [i32; 24] = [
        7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    ];
    let (mut sample, mut step) = (100_i32, 8_i32);
    let mut expected = vec![sample];
    // The lowest bit is a quarter of the step, the next one a half, then all of it, and the
    // sign. An eighth comes on top.
    for code in [0, 8, 1, 4, 12, 2, 15, 7] {
        let size = STEPS[step as usize];
        let parts = [(4, size), (2, size >> 1), (1, size >> 2)];
        let parts = parts.iter().filter(|(bit, _)| code & bit > 0);
        let far = (size >> 3) + parts.map(|(_, part)| part).sum::<i32>();
        sample += if code & 8 > 0 { -far } else { far };
        step = (step + [-1, -1, -1, -1, 2, 4, 6, 8][code & 7]).max(0);
        expected.push(sample);
    }
    assert_eq!(expected[..4], [100, 102, 101, 105]);
    // The lower four bits of a byte come first.
    assert_eq!(ima(&[100, 0, 8, 0, 0x80, 0x41, 0x2c, 0x7f]), expected);
}

#[test]
fn samples_and_steps_stay_in_their_range() {
    // Up from the last step, and down from the largest sample.
    let block = |sample: i16, step, codes| {
        let [low, high] = sample.to_le_bytes();
        ima(&[low, high, step, 0, codes, codes, codes, codes])
    };
    assert_eq!(block(32000, 88, 0x77), [&[32000][..], &[32767; 8]].concat());
    assert_eq!(
        block(-32000, 88, 0xff),
        [&[-32000][..], &[-32768; 8]].concat()
    );
    // The smallest step does not get smaller. An eighth of it is nothing.
    assert_eq!(block(5, 0, 0x00), [5; 9]);
    assert_eq!(block(5, 1, 0x00), [5, 6, 6, 6, 6, 6, 6, 6, 6]);
}

#[test]
fn channels_take_turns_with_four_bytes() {
    let heads = [[1, 0, 40, 0], [2, 0, 88, 0], [3, 0, 88, 0]].concat();
    let turn = [[0; 4], [0x77; 4], [0xff; 4]].concat();
    let block = [&heads[..], &turn, &turn].concat();
    let mut decoder = Decoder::ima(3, 8_000).unwrap();
    let sound = decoder.decode(&block).unwrap();
    let places: Vec<_> = sound.channels.iter().map(|(place, _)| *place).collect();
    assert_eq!(places, [Place::Left, Place::Right, Place::Center]);
    let sound = numbers(Ok(sound));
    assert_eq!(sound.iter().map(Vec::len).collect::<Vec<_>>(), [17; 3]);
    assert_eq!(
        sound.iter().map(|all| all[0]).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(
        sound[0][1..]
            .iter()
            .all(|sample| (1..32767).contains(sample))
    );
    assert_eq!(sound[1][1..], [32767; 16]);
    assert_eq!(sound[2][1..], [-32768; 16]);
}

#[test]
fn the_last_block_can_be_shorter() {
    let whole = [1, 0, 20, 0, 1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(ima(&whole).len(), 17);
    // Bytes of a turn that does not end are left out.
    for len in 8..12 {
        assert_eq!(ima(&whole[..len]), ima(&whole)[..9]);
    }
    assert_eq!(ima(&whole[..4]), [1]);
    let whole = [0, 16, 0, 1, 0, 2, 0, 0x11, 0x11, 0x11];
    assert_eq!(microsoft(&[], &whole).len(), 8);
    assert_eq!(microsoft(&[], &whole[..8]), microsoft(&[], &whole)[..4]);
    assert_eq!(microsoft(&[], &whole[..7]), [2, 1]);
}

#[test]
fn a_header_that_nobody_writes_is_damage() {
    let mut ima = Decoder::ima(1, 8_000).unwrap();
    assert!(ima.decode(&[0, 0, 88, 0]).is_ok());
    for packet in [&[0, 0, 89, 0][..], &[0, 0, 88], &[]] {
        assert_eq!(ima.decode(packet), Err(Error::Damaged));
    }
    let mut microsoft = Decoder::microsoft(1, 8_000, &[]).unwrap();
    assert!(microsoft.decode(&[6, 0, 0, 0, 0, 0, 0]).is_ok());
    for packet in [&[7, 0, 0, 0, 0, 0, 0][..], &[6, 0, 0, 0, 0, 0], &[]] {
        assert_eq!(microsoft.decode(packet), Err(Error::Damaged));
    }
    let mut quicktime = Decoder::quicktime(1, 8_000).unwrap();
    let packet = |step| [&[0, step][..], &[0; 32]].concat();
    assert!(quicktime.decode(&packet(88)).is_ok());
    assert!(quicktime.decode(&packet(88).repeat(3)).is_ok());
    for packet in [packet(89), packet(127), packet(88)[..33].to_vec(), vec![]] {
        assert_eq!(quicktime.decode(&packet), Err(Error::Damaged));
    }
}

#[test]
fn a_block_of_microsoft_guesses_from_two_samples() {
    // The step is 16, the newer sample 100 and the older one 40. The second pair of weights
    // goes on in the same direction: 160, then with one step less, and so on.
    let block = |codes: &[u8]| microsoft(&[], &[&[1, 16, 0, 100, 0, 40, 0], codes].concat());
    assert_eq!(block(&[0x0f, 0x10]), [40, 100, 160, 204, 264, 324]);
    // Large numbers make the step larger: 16, 48, 144.
    assert_eq!(block(&[0x88])[2..], [160 - 128, 32 - 68 - 8 * 48]);
}

#[test]
fn a_guess_is_rounded_down() {
    // Three quarters of the newer sample, and one of the older one.
    let guess = |newer: i16, older: i16| {
        let [a, b] = newer.to_le_bytes();
        let [c, d] = older.to_le_bytes();
        microsoft(&[], &[3, 16, 0, a, b, c, d, 0])[2]
    };
    assert_eq!(guess(7, 0), 5);
    assert_eq!(guess(-7, 0), -6);
    assert_eq!(guess(-8, 0), -6);
    assert_eq!(guess(0, -1), -1);
}

#[test]
fn two_channels_share_the_bytes_of_microsoft() {
    let block = [2, 0, 16, 0, 32, 0, 1, 0, 2, 0, 3, 0, 4, 0, 0x12, 0xe4];
    let mut decoder = Decoder::microsoft(2, 8_000, &[]).unwrap();
    // The steps of the second one: 32, and 230 / 256 of that.
    let sound = numbers(decoder.decode(&block));
    assert_eq!(sound[0], [3, 1, 16, -32]);
    assert_eq!(sound[1], [4, 2, 2 + 2 * 32, 2 + 2 * 32 + 4 * 28]);
}

#[test]
fn a_file_brings_its_own_weights() {
    let config = |count: u16, pairs: &[[i16; 2]]| {
        let head = [500_u16.to_le_bytes(), count.to_le_bytes()].concat();
        let pairs = pairs
            .iter()
            .flatten()
            .flat_map(|weight| weight.to_le_bytes());
        head.into_iter().chain(pairs).collect::<Vec<_>>()
    };
    let block = |number: u8| [number, 16, 0, 100, 0, 50, 0, 0];
    let own = config(2, &[[128, 0], [0, -256]]);
    assert_eq!(microsoft(&own, &block(0))[2], 50);
    assert_eq!(microsoft(&own, &block(1))[2], -50);
    let mut decoder = Decoder::microsoft(1, 8_000, &own).unwrap();
    assert_eq!(decoder.decode(&block(2)), Err(Error::Damaged));
    // Without any, or with fewer than there should be, the usual ones have to do.
    for config in [config(0, &[]), config(3, &[[128, 0]]), vec![1], vec![]] {
        assert_eq!(microsoft(&config, &block(0))[2], 100);
        assert_eq!(
            microsoft(&config, &block(5))[2],
            (100 * 460 - 50 * 208) >> 8
        );
    }
}

#[test]
fn numbers_without_an_end_stay_in_range() {
    // Steps that grow with each number, and weights and samples as large as they get.
    let config = [&[0, 0, 1, 0][..], &[0, 128, 0, 128]].concat();
    let block = [&[0, 255, 127, 0, 128, 0, 128][..], &[0x88; 500]].concat();
    let sound = microsoft(&config, &block);
    assert_eq!(sound.len(), 1002);
    assert_eq!(sound[2], 32767);
    let block = [&[0, 0, 128, 0, 128, 0, 128][..], &[0x88; 500]].concat();
    assert_eq!(microsoft(&[], &block).len(), 1002);
}

#[test]
fn packets_of_quicktime_go_on_where_the_last_one_ended() {
    let mut decoder = Decoder::quicktime(1, 8_000).unwrap();
    let packet = |sample: i16, step: u16, codes: u8| {
        let head = (sample as u16 & !127 | step).to_be_bytes();
        [&head[..], &[codes; 32]].concat()
    };
    // Small steps up from zero: 1 from the second step, and nothing from the first one.
    let mut play = |packet: &[u8]| numbers(decoder.decode(packet)).remove(0);
    let first = play(&packet(0, 1, 0x00));
    assert_eq!(first, [1; 64]);
    // The header can only say zero, but it was one.
    assert_eq!(play(&packet(0, 0, 0x00)), [1; 64]);
    // Another step, or a sample far away, and nothing is as it was.
    assert_eq!(play(&packet(0, 2, 0x00))[..2], [1, 2]);
    assert_eq!(play(&packet(256, 0, 0x00)), [256; 64]);
    assert_eq!(play(&packet(128, 0, 0x00)), [128; 64]);
    assert_eq!(play(&packet(128, 1, 0x00)), [129; 64]);
    // After a jump there is no last packet, and neither after damage.
    decoder.reset();
    let mut play = |packet: &[u8]| numbers(decoder.decode(packet)).remove(0);
    assert_eq!(play(&packet(128, 0, 0x00)), [128; 64]);
    assert_eq!(play(&packet(128, 1, 0x00)), [129; 64]);
    assert!(decoder.decode(&[1, 2, 3]).is_err());
    assert_eq!(numbers(decoder.decode(&packet(128, 0, 0x00)))[0], [128; 64]);
}

#[test]
fn channels_of_quicktime_take_turns_with_whole_packets() {
    let part = |sample: u8, codes: u8| [&[sample, 0][..], &[codes; 32]].concat();
    let parts = [part(1, 0), part(2, 0), part(1, 0), part(2, 0)].concat();
    let mut decoder = Decoder::quicktime(2, 8_000).unwrap();
    assert_eq!(
        numbers(decoder.decode(&parts)),
        [vec![256; 128], vec![512; 128]]
    );
    assert_eq!(decoder.decode(&parts[..3 * 34]), Err(Error::Damaged));
}

#[test]
fn only_so_many_channels_have_a_place() {
    assert!(Decoder::ima(8, 8_000).is_some() && Decoder::ima(9, 8_000).is_none());
    assert!(Decoder::ima(0, 8_000).is_none() && Decoder::ima(1, 0).is_none());
    assert!(Decoder::microsoft(2, 1, &[]).is_some() && Decoder::microsoft(3, 1, &[]).is_none());
    assert!(Decoder::quicktime(2, 1).is_some() && Decoder::quicktime(9, 1).is_none());
    let mono = Decoder::ima(1, 8_000).unwrap().decode(&[0; 8]).unwrap();
    assert_eq!((mono.rate, mono.channels[0].0), (8_000, Place::Center));
}

#[test]
fn every_stream_has_the_samples_that_it_says() {
    let kinds = [
        Kind::Ima,
        Kind::Microsoft { is_apple: true },
        Kind::QuickTime,
    ];
    for (seed, kind) in (0..300).zip(kinds.into_iter().cycle()) {
        let stream = random::stream(seed, kind);
        let (channels, rate) = (stream.channels as usize, stream.rate);
        let mut decoder = match kind {
            Kind::Ima => Decoder::ima(channels, rate),
            Kind::Microsoft { .. } => Decoder::microsoft(channels, rate, &stream.config),
            Kind::QuickTime => Decoder::quicktime(channels, rate),
        };
        for (packet, samples) in &stream.packets {
            let sound = decoder.as_mut().unwrap().decode(packet).unwrap();
            assert_eq!(sound.channels.len(), channels);
            assert!(
                sound
                    .channels
                    .iter()
                    .all(|(_, all)| all.len() == *samples as usize)
            );
        }
    }
}

#[test]
fn a_packet_can_have_several_blocks() {
    // What a header says about them: how many samples each has, and the weights of one kind.
    let config = |samples: u16| {
        let weights = [1_i16, 256, 0].map(i16::to_le_bytes).concat();
        [&samples.to_le_bytes()[..], &weights].concat()
    };
    let block = |start: u8, head: &[u8], size: usize| {
        let body = (0..size).map(|at| start.wrapping_mul(31).wrapping_add(at as u8 * 7));
        head.iter().copied().chain(body).collect::<Vec<_>>()
    };
    for channels in [1, 2] {
        // Two bytes for each channel, and the step. Eight bytes are 16 samples of one.
        let ima = |start| block(start, &[start, 0, 9, 0].repeat(channels), 8 * channels);
        let one = || Decoder::ima(channels, 8_000).unwrap();
        check(one, &config(17), [ima(1), ima(2), ima(3)]);
        // The numbers of the weights, and then the step and two samples.
        let microsoft = |start: u8| {
            let head = [vec![0; channels], [start, 0].repeat(3 * channels)].concat();
            block(start, &head, 8 * channels)
        };
        let one = || Decoder::microsoft(channels, 8_000, &config(18)).unwrap();
        check(one, &config(18), [microsoft(1), microsoft(2), microsoft(3)]);
    }
}

/// The blocks sound the same in one packet as each on its own, also if the last one is shorter.
#[track_caller]
fn check(decoder: impl Fn() -> Decoder, config: &[u8], blocks: [Vec<u8>; 3]) {
    let [first, second, last] = &blocks;
    let last = &last[..last.len() - 8];
    let mut expected = vec![Vec::new(); decoder().places.len()];
    for block in [first, second, last] {
        let part = numbers(decoder().decode(block));
        for (all, part) in expected.iter_mut().zip(part) {
            all.extend(part);
        }
    }
    let packet = [first, second, last].concat();
    assert_eq!(
        numbers(decoder().with_blocks(config).decode(&packet)),
        expected
    );
    // A header without the number, or with one that cannot be right.
    let whole = numbers(decoder().decode(&packet));
    for wrong in [&[][..], &[0, 0], &[1, 0], &[0xff, 0xff]] {
        assert_eq!(numbers(decoder().with_blocks(wrong).decode(&packet)), whole);
    }
}

#[test]
fn a_wrong_number_of_samples_does_not_tear_a_block_apart() {
    // Every byte in the middle would be a step that does not exist.
    let packet = [&[100, 0, 8, 0][..], &[0xf7; 24]].concat();
    let one = || Decoder::ima(1, 8_000).unwrap();
    let whole = numbers(one().decode(&packet));
    assert_eq!(numbers(one().with_blocks(&[9, 0]).decode(&packet)), whole);
}
