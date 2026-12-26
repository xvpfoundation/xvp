//! Made-up streams. Any four bits are a valid number, so only the headers need care.

use crate::made::{Random, Stream};

/// The three kinds.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one of the IMA in WAV.
    Ima,
    /// The one of Microsoft.
    Microsoft {
        /// FFmpeg does not know the weights of a file, and rounds guesses below zero up. Apple
        /// loses its way if steps grow without an end. A stream has nothing that one of them
        /// does not read.
        is_apple: bool,
    },
    /// The one of the IMA in QuickTime.
    QuickTime,
}

/// The weights that every file of Microsoft's kind is said to have.
const USUAL: [i16; 14] = [
    256, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232,
];

/// Write a stream with a few packets. The same number always gives the same one.
pub fn stream(seed: u64, kind: Kind) -> Stream {
    let mut random = Random::new(seed);
    let channels = 1 + random.below(2);
    let rate = random.pick(&[8_000, 11_025, 22_050, 44_100, 48_000]);
    let (head, first, turn) = match kind {
        Kind::Ima => (4, 1, 4),
        Kind::Microsoft { .. } => (7, 2, 1),
        Kind::QuickTime => (2, 0, 32),
    };
    // Apple only reads blocks of the usual sizes.
    let any = head + turn * (1 + random.below(300));
    let block = random.pick(&[256, 256, 512, 1024, any]);
    let turns = if kind == Kind::QuickTime {
        1
    } else {
        (block - head) / turn
    };
    let size = channels * turns * turn;
    let samples = first + 2 * turns * turn;
    let mut config = (samples as u16).to_le_bytes().to_vec();
    let mut weights = USUAL.to_vec();
    if let Kind::Microsoft { is_apple } = kind {
        // A file can bring more.
        let more = if is_apple { 2 * random.below(5) } else { 0 };
        weights.extend((0..more).map(|_| random.signed(10) as i16));
        config.extend((weights.len() as u16 / 2).to_le_bytes());
        config.extend(weights.iter().flat_map(|weight| weight.to_le_bytes()));
    }
    let packets = (0..1 + random.below(20)).map(|_| {
        let mut packet = vec![0; (head * channels) as usize];
        for at in 0..channels as usize {
            let (sample, step) = (random.signed(16) as i16, random.below(89) as u8);
            match kind {
                Kind::Ima => {
                    let [low, high] = sample.to_le_bytes();
                    packet[4 * at..][..4].copy_from_slice(&[low, high, step, 0]);
                }
                Kind::Microsoft { is_apple } => {
                    let last = if is_apple {
                        weights.len() as u32 / 2
                    } else {
                        3
                    };
                    packet[at] = random.below(last) as u8;
                    let step = random.below(3000) as i16;
                    let older = random.signed(16) as i16;
                    let halves = [step, sample, older].into_iter().enumerate();
                    for (row, half) in halves {
                        let place = channels as usize * (1 + 2 * row) + 2 * at;
                        packet[place..][..2].copy_from_slice(&half.to_le_bytes());
                    }
                }
                Kind::QuickTime => packet.clear(),
            }
        }
        // Large numbers in a row soon reach the end of what 16 bits can say.
        let is_tame = kind == Kind::Microsoft { is_apple: true };
        let large = random.below(if is_tame { 3 } else { 9 });
        for at in 0..size {
            if kind == Kind::QuickTime && at % 32 == 0 {
                let head = random.any() as u16 & !127 | random.below(89) as u16;
                packet.extend(head.to_be_bytes());
            }
            let mut code = || {
                let size = if random.once_in(1 + large) && !is_tame {
                    8
                } else {
                    1 + large.min(7)
                };
                let value = random.below(size);
                // Microsoft counts down from zero, and the others have a bit for the sign.
                let is_down = random.once_in(2);
                let down = if matches!(kind, Kind::Microsoft { .. }) {
                    15 - value
                } else {
                    8 | value
                };
                (if is_down { down } else { value }) as u8
            };
            packet.push(code() | code() << 4);
        }
        (packet, samples)
    });
    Stream {
        rate,
        channels,
        depth: 16,
        most: samples,
        packets: packets.collect(),
        config,
    }
}
