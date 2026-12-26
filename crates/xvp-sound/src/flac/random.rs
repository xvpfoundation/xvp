//! Made-up streams that use every part of the format.
//!
//! The decoder itself writes them. It reads from a source that answers most questions with
//! random values, and those about samples with what leads to a sound that was chosen before.

use super::{
    Decoder, checksum,
    codes::Codes,
    header::{Header, Info, Pair},
    number::Number,
};
use crate::{
    Error,
    bits::Source,
    made::{Answers, Random},
};

pub use crate::made::Stream;

/// Write a stream with a few frames. The same number always gives the same one.
pub fn stream(seed: u64) -> Stream {
    make(seed).0
}

/// A stream, and the samples of each channel in each of its frames.
pub(super) fn make(seed: u64) -> (Stream, Vec<Vec<Vec<i64>>>) {
    let mut random = Random::new(seed);
    let info = info(&mut random);
    let variable = info.least != info.most;
    let mut decoder = Decoder::new(&block(&info, 0)).expect("that is what it reads");
    let (mut packets, mut sounds) = (Vec::new(), Vec::new());
    let mut place = Place {
        frame: 0,
        sample: 0,
    };
    let last = 1 + random.below(6);
    for at in 0..=last {
        // Only the last frame can be shorter than all others.
        let ends = at == last && random.once_in(2);
        let least = if ends { 1 } else { info.least };
        let info = Info { least, ..info };
        let tries =
            std::iter::repeat_with(|| frame(&mut decoder, &info, variable, place, &mut random));
        let mut made = tries.filter_map(Result::ok);
        let (packet, sound) = made.next().expect("one of them fits");
        let samples = sound[0].len() as u32;
        packets.push((packet, samples));
        sounds.push(sound);
        place.frame += 1;
        place.sample += u64::from(samples);
    }
    let stream = Stream {
        rate: info.rate,
        channels: info.channels,
        depth: info.depth,
        most: info.most,
        config: block(&info, place.sample),
        packets,
    };
    (stream, sounds)
}

/// Where a frame is in its stream.
#[derive(Clone, Copy)]
struct Place {
    frame: u64,
    sample: u64,
}

/// What a stream says about all of its frames.
fn info(random: &mut Random) -> Info {
    let rates = [
        1, 8_000, 11_025, 16_000, 22_050, 24_000, 32_000, 37_800, 44_100, 48_000, 88_200, 96_000,
        176_400, 192_000, 255_000, 352_800, 384_000, 655_350, 768_000, 1_048_575,
    ];
    let depth = if random.once_in(3) {
        4 + random.below(29)
    } else {
        random.pick(&[8, 12, 16, 16, 20, 24, 24, 32, 32])
    };
    let usual = [192, 256, 512, 576, 1024, 1152, 2048, 2304, 4096, 4608];
    let most = match random.below(3) {
        0 => random.pick(&usual),
        1 => 16 + random.below(300),
        _ => 16 * (1 + random.below(60)),
    };
    let channels = if random.once_in(2) {
        2
    } else {
        1 + random.below(8)
    };
    Info {
        least: if random.once_in(3) { 16 } else { most },
        most,
        rate: random.pick(&rates),
        channels,
        depth,
    }
}

/// The first block of a stream: section 8.2.
fn block(info: &Info, samples: u64) -> Vec<u8> {
    let mut block = Vec::new();
    block.extend((info.least as u16).to_be_bytes());
    block.extend((info.most as u16).to_be_bytes());
    // The sizes of frames and a checksum of all samples can stay unknown.
    block.extend([0; 6]);
    let bits = info.rate << 12 | (info.channels - 1) << 9 | (info.depth - 1) << 4;
    block.extend((u64::from(bits) << 32 | samples).to_be_bytes());
    block.resize(34, 0);
    block
}

fn frame(
    decoder: &mut Decoder,
    info: &Info,
    variable: bool,
    place: Place,
    random: &mut Random,
) -> Result<(Vec<u8>, Vec<Vec<i64>>), Error> {
    let number = if variable { place.sample } else { place.frame };
    let mut maker = Maker::new(Random::new(random.any().into()), number);
    let header = Header::read(&mut maker, info)?;
    if header.variable != variable {
        return Err(Error::Damaged);
    }
    let sum = checksum::short(maker.answers.bytes());
    maker.answers.write(8, sum.into());
    let sound = sound(&header, random);
    for (at, channel) in pack(&header, &sound).into_iter().enumerate() {
        maker.sound = channel;
        maker = (0..2000)
            .find_map(|_| {
                let mut next = maker.clone();
                next.answers.random = Random::new(random.any().into());
                next.unused = 0;
                decoder.channel(&header, at, &mut next).ok()?;
                Some(next)
            })
            .ok_or(Error::Damaged)?;
    }
    let mut packet = maker.answers.bytes().to_vec();
    packet.extend(checksum::long(&packet).to_be_bytes());
    Ok((packet, sound))
}

/// The samples of all channels.
fn sound(header: &Header, random: &mut Random) -> Vec<Vec<i64>> {
    let len = header.samples as usize;
    let mut all: Vec<Vec<i64>> = Vec::new();
    // Channels often have the same low bits without a use.
    let zeros = random.once_in(3).then(|| random.below(header.depth));
    for _ in 0..header.channels {
        let bits = header.depth - zeros.unwrap_or(0);
        let mut channel = random.sound(len, bits);
        channel
            .iter_mut()
            .for_each(|sample| *sample <<= header.depth - bits);
        all.push(channel);
    }
    // Two channels are often alike.
    if let [first, second] = &mut all[..]
        && random.once_in(2)
    {
        second.clone_from(first);
        let at = random.below(header.samples) as usize;
        second[at] = random.signed(header.depth);
    }
    all
}

/// The same samples in the way that a frame packs them.
fn pack(header: &Header, sound: &[Vec<i64>]) -> Vec<Vec<i64>> {
    let mut all = sound.to_vec();
    if let [first, second] = &mut all[..] {
        for (a, b) in first.iter_mut().zip(second) {
            let (left, right) = (*a, *b);
            (*a, *b) = match header.pair {
                Pair::Apart => (left, right),
                Pair::LeftSide => (left, left - right),
                Pair::SideRight => (left - right, right),
                Pair::MidSide => ((left + right) >> 1, left - right),
            };
        }
    }
    all
}

/// Writes a frame.
#[derive(Clone)]
struct Maker {
    answers: Answers,
    /// The number of the frame, or of its first sample.
    number: u64,
    /// What a channel has to sound like, and how many low bits are left out.
    sound: Vec<i64>,
    unused: u32,
    /// How the next samples differ from the guesses, in turn.
    differences: Vec<i64>,
}

impl Maker {
    fn new(random: Random, number: u64) -> Self {
        Self {
            answers: Answers::new(random),
            number,
            sound: Vec::new(),
            unused: 0,
            differences: Vec::new(),
        }
    }

    /// How many bits the next differences need with their sign.
    fn needed(&self, count: usize) -> u32 {
        let next = self.differences[..count].iter();
        next.map(|value| 65 - (value ^ value >> 63).leading_zeros())
            .max()
            .unwrap_or(1)
    }
}

impl Source for Maker {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        self.answers.valid(count, test)
    }

    fn skip(&mut self, count: usize) -> Result<(), Error> {
        self.answers.skip(count)
    }

    fn is_strict(&self) -> bool {
        true
    }
}

impl Codes for Maker {
    fn number(&mut self, _variable: bool) -> Result<(), Error> {
        if self.number < 0x80 {
            self.answers.write(8, self.number);
            return Ok(());
        }
        // Each byte after the first one has six bits.
        let more = (1..7).find(|more| self.number >> (5 * more + 6) == 0);
        let more = more.ok_or(Error::Damaged)?;
        self.answers.write(more + 1, u64::MAX);
        self.answers.write(1, 0);
        self.answers.write(6 - more, self.number >> (6 * more));
        for at in (0..more).rev() {
            self.answers.write(2, 0b10);
            self.answers.write(6, self.number >> (6 * at));
        }
        Ok(())
    }

    fn sample(&mut self, depth: u32) -> Result<i64, Error> {
        // All of them have to be the same.
        let first = self.sound[0];
        if self.sound.iter().any(|sample| *sample != first) {
            return Err(Error::Damaged);
        }
        let sample = first >> self.unused;
        self.answers.write(depth, sample as u64);
        Ok(sample)
    }

    fn samples<N: Number>(&mut self, depth: u32, out: &mut [N]) -> Result<(), Error> {
        for sample in &mut self.sound {
            *sample >>= self.unused;
        }
        for (out, sample) in out.iter_mut().zip(&self.sound) {
            self.answers.write(depth, *sample as u64);
            *out = N::keep(*sample);
        }
        Ok(())
    }

    fn zeros(&mut self) -> Result<u32, Error> {
        let set = self.sound.iter().fold(0, |all, sample| all | sample);
        let count = self.answers.random.below(set.trailing_zeros().min(32));
        if set & 1 == 1 {
            return Err(Error::Damaged);
        }
        self.unused = count + 1;
        self.answers.write(count, 0);
        self.answers.write(1, 1);
        Ok(count)
    }

    fn aim(&mut self, weights: &[i32], shift: u32) -> Result<(), Error> {
        let windows = self.sound.windows(weights.len() + 1);
        let difference = |window: &[i64]| {
            let (next, before) = window.split_last()?;
            let products = before.iter().rev().zip(weights);
            let sum: i64 = products.map(|(a, b)| a * i64::from(*b)).sum();
            Some(next - (sum >> shift)).filter(|it| it.unsigned_abs() < 1 << 31)
        };
        let all: Option<_> = windows.map(difference).collect();
        self.differences = all.ok_or(Error::Damaged)?;
        Ok(())
    }

    fn parameter(&mut self, width: u32, count: usize) -> Result<u32, Error> {
        let most = (1 << width) - 1;
        let plain = self.answers.random.once_in(6) && self.needed(count) <= 31;
        let low = if plain {
            most
        } else {
            // A few more or less than the best number.
            let near = self.needed(count) + self.answers.random.below(4);
            let least = self.needed(count).saturating_sub(7);
            near.saturating_sub(4).clamp(least, most.max(least + 1) - 1)
        };
        if low > most {
            return Err(Error::Damaged);
        }
        self.answers.write(width, low.into());
        Ok(low)
    }

    fn width(&mut self, count: usize) -> Result<u32, Error> {
        let next = &self.differences[..count];
        let needed = if next.iter().all(|value| *value == 0) {
            0
        } else {
            self.needed(count)
        };
        let width = needed + self.answers.random.below(32 - needed);
        self.answers.write(5, width.into());
        Ok(width)
    }

    fn plain<N: Number>(&mut self, width: u32, out: &mut [N]) -> Result<(), Error> {
        let count = out.len();
        for (out, value) in out.iter_mut().zip(self.differences.drain(..count)) {
            self.answers.write(width, value as u64);
            *out = N::keep(value);
        }
        Ok(())
    }

    fn rice<N: Number>(&mut self, low: u32, out: &mut [N]) -> Result<(), Error> {
        let count = out.len();
        for (out, value) in out.iter_mut().zip(self.differences.drain(..count)) {
            let folded = (value << 1 ^ value >> 63) as u64;
            for _ in 0..folded >> low {
                self.answers.write(1, 0);
            }
            self.answers.write(1, 1);
            self.answers.write(low, folded);
            *out = N::keep(value);
        }
        Ok(())
    }
}
