//! Made-up streams that use every part of the format.
//!
//! The decoder itself writes them: it reads from a source that answers every question with a
//! random value, and that writes the answers down. Another decoder must then hear the same.

use super::{
    Decoder,
    codes::Codes,
    cookie::Info,
    element::{Element, Guess},
    kind,
};
use crate::{
    Error,
    bits::Source,
    made::{Answers, Random, Stream},
};
use std::collections::VecDeque;

/// What says that a packet has nothing more.
const END: u32 = 7;

/// Which elements the packets have for so many channels. There is no other way.
const ELEMENTS: [&[u32]; 8] = [
    &[kind::SINGLE],
    &[kind::PAIR],
    &[kind::SINGLE, kind::PAIR],
    &[kind::SINGLE, kind::PAIR, kind::SINGLE],
    &[kind::SINGLE, kind::PAIR, kind::PAIR],
    &[kind::SINGLE, kind::PAIR, kind::PAIR, kind::LOW],
    &[
        kind::SINGLE,
        kind::PAIR,
        kind::PAIR,
        kind::SINGLE,
        kind::LOW,
    ],
    &[kind::SINGLE, kind::PAIR, kind::PAIR, kind::PAIR, kind::LOW],
];

/// Who can read a stream. No encoder writes what only one of them knows.
#[derive(Clone, Copy, PartialEq)]
pub enum Reader {
    /// Every decoder reads it in the same way.
    Everybody,
    /// FFmpeg refuses weights and shifts that make no sense, as many weights as a packet has
    /// samples, and bytes that are not sound, or has a way of its own with them. It counts
    /// zeros in another code if the mean of the differences is zero.
    Apple,
    /// Apple forgets low bits that are kept apart, unless samples have at least 24.
    Ffmpeg,
}

/// Write a stream with a few packets. The same number always gives the same one.
pub fn stream(seed: u64, reader: Reader) -> Stream {
    let mut random = Random::new(seed);
    let any = random.any();
    let depth = random.pick(&[16, 20, 24, 32]);
    let channels = random.pick(&[2, 1 + any % 8]);
    // The fewest samples, the slowest speed, the smallest mean and the lowest limit.
    let [few, slow, small, least] = if reader == Reader::Apple {
        [1, 1, 0, 1]
    } else {
        [32, 4, 1, 9]
    };
    let samples = random.pick(&[4096, 4096, 512, 1024, 2048, few + any % 1009]);
    let rate = random.pick(&[8_000, 44_100, 48_000, 96_000, 192_000, 1 + any % 400_009]);
    let mut cookie = samples.to_be_bytes().to_vec();
    // Every encoder uses the first one of these numbers.
    let speed = random.pick(&[40, 40, 40, slow + any % 252]);
    let mean = random.pick(&[10, 10, 10, small + any % 250]);
    // Without any low bits there is no code, and all elements have their samples as they are.
    // That is rare enough for one of them, and FFmpeg has no such pair with 32 bits.
    let is_plain = channels <= 2 && depth < 32 && random.once_in(8);
    let limit = random.pick(&[14, 14, 14, least + any % 13]);
    let limit = if is_plain { 0 } else { limit };
    cookie.extend([
        0,
        depth as u8,
        speed as u8,
        mean as u8,
        limit as u8,
        channels as u8,
    ]);
    cookie.extend([0, 255, 0, 0, 0, 0, 0, 0, 0, 0]);
    cookie.extend(rate.to_be_bytes());
    let mut decoder = Decoder::new(&cookie).expect("that is what it reads");
    let packets = 1 + random.below(5);
    let packets = (0..packets).map(|_| packet(&mut decoder, channels, reader, &mut random));
    Stream {
        rate,
        channels,
        depth,
        most: samples,
        packets: packets.collect(),
        config: cookie,
    }
}

fn packet(
    decoder: &mut Decoder,
    channels: u32,
    reader: Reader,
    random: &mut Random,
) -> (Vec<u8>, u32) {
    loop {
        let mut elements = VecDeque::from(ELEMENTS[channels as usize - 1].to_vec());
        if reader == Reader::Apple {
            let at = random.below(elements.len() as u32) as usize;
            elements.insert(at, random.pick(&[kind::DATA, kind::FILL]));
        }
        let mut maker = Maker {
            answers: Answers::new(Random::new(random.any().into())),
            elements,
            reader,
            sound: Vec::new(),
            low: VecDeque::new(),
            is_plain: false,
            depth: 0,
            codes: VecDeque::new(),
            more: 0,
        };
        if decoder.read(&mut maker).is_ok() {
            maker.answers.write(3, END.into());
            let samples = decoder.channels[0].len() as u32;
            return (maker.answers.bytes().to_vec(), samples);
        }
    }
}

/// Writes a packet.
struct Maker {
    answers: Answers,
    /// What the packet has to have, in turn.
    elements: VecDeque<u32>,
    reader: Reader,
    /// What the channels of an element have to sound like, without their low bits.
    sound: Vec<Vec<i64>>,
    /// The low bits, or all bits of samples without compression, in turn.
    low: VecDeque<i64>,
    is_plain: bool,
    /// How many bits the samples have that are guessed.
    depth: u32,
    /// The differences of the next channel, as numbers without a sign.
    codes: VecDeque<u32>,
    /// One if zeros were counted just now.
    more: u32,
}

/// The lowest bits of a number, with the highest one of them as its sign.
fn wrap(value: i64, bits: u32) -> i64 {
    value << (64 - bits) >> (64 - bits)
}

/// How samples differ from what a guess makes of those before them. This is the decoder the
/// other way around, and as plain as it can be.
fn differences(sound: &[i64], weights: &[i16], shift: u32, bits: u32) -> Option<Vec<i64>> {
    let order = weights.len();
    let mut weights: Vec<i64> = weights.iter().map(|weight| i64::from(*weight)).collect();
    let mut out = Vec::new();
    for (at, &sample) in sound.iter().enumerate() {
        if at == 0 || order == 0 {
            out.push(sample);
            continue;
        }
        if at <= order || order == 31 {
            out.push(wrap(sample - sound[at - 1], bits));
            continue;
        }
        let base = sound[at - order - 1];
        let far: Vec<i64> = (1..=order).map(|back| sound[at - back] - base).collect();
        let half = if shift == 0 { 0 } else { 1 << (shift - 1) };
        let sum = half + far.iter().zip(&weights).map(|(a, b)| a * b).sum::<i64>();
        // Decoders have different ways to run out of bits here.
        i32::try_from(sum).ok()?;
        let miss = wrap(sample - base - (sum >> shift), bits);
        out.push(miss);
        let mut rest = miss;
        for back in (0..order).rev() {
            if rest * miss.signum() <= 0 {
                break;
            }
            weights[back] += miss.signum() * far[back].signum();
            i16::try_from(weights[back]).ok()?;
            rest -= (order - back) as i64 * ((miss.signum() * far[back].abs()) >> shift);
        }
    }
    Some(out)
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
    fn element(&mut self) -> Result<u32, Error> {
        let next = self.elements.pop_front().ok_or(Error::Damaged)?;
        self.answers.write(3, next.into());
        Ok(next)
    }

    fn align(&mut self) -> Result<(), Error> {
        self.answers.align();
        Ok(())
    }

    fn begin(&mut self, element: &Element, info: &Info, channels: usize) -> Result<(), Error> {
        // FFmpeg also refuses two whole channels with 32 bits.
        let is_known = match self.reader {
            Reader::Everybody => element.depth <= 32 && (element.low == 0 || info.depth >= 24),
            Reader::Apple => element.low == 0 || info.depth >= 24,
            Reader::Ffmpeg => element.depth <= 32,
        };
        if !is_known {
            return Err(Error::Damaged);
        }
        let random = &mut self.answers.random;
        let len = element.samples as usize;
        let mut sound: Vec<_> = (0..channels)
            .map(|_| random.sound(len, info.depth))
            .collect();
        // Two channels are often alike.
        if let [first, second] = &mut sound[..]
            && random.once_in(2)
        {
            let noise = random.sound(len, 4);
            let pairs = second.iter_mut().zip(first.iter().zip(noise));
            pairs.for_each(|(second, (first, noise))| *second = first ^ (noise & 7));
        }
        let mask = if element.is_plain {
            -1
        } else {
            (1 << element.low) - 1
        };
        let all = (0..len).flat_map(|at| sound.iter().map(move |channel| channel[at] & mask));
        self.low = all.collect();
        self.is_plain = element.is_plain;
        self.depth = element.depth;
        for channel in &mut sound {
            channel
                .iter_mut()
                .for_each(|sample| *sample >>= element.low);
        }
        self.sound = sound;
        Ok(())
    }

    fn sample(&mut self, bits: u32) -> Result<i32, Error> {
        let sample = self.low.pop_front().ok_or(Error::Damaged)?;
        self.answers.write(bits, sample as u64);
        Ok(sample as i32)
    }

    fn mix(&mut self) -> Result<(u32, i32), Error> {
        let random = &mut self.answers.random;
        let shift = random.below(if self.reader == Reader::Apple { 32 } else { 12 });
        let weight = if random.once_in(4) {
            0
        } else {
            random.signed(8)
        };
        // FFmpeg has no weights below zero.
        let weight = if self.reader == Reader::Apple {
            weight
        } else {
            weight & 127
        };
        self.answers.write(8, shift.into());
        self.answers.write(8, weight as u64);
        if let [first, second] = &mut self.sound[..]
            && weight != 0
        {
            for (a, b) in first.iter_mut().zip(second) {
                (*a, *b) = (*b + (((*a - *b) * weight) >> shift), *a - *b);
                if wrap(*a, self.depth) != *a {
                    return Err(Error::Damaged);
                }
            }
        }
        Ok((shift, weight as i32))
    }

    fn guess(&mut self) -> Result<Guess, Error> {
        loop {
            let mut next = self.answers.clone();
            next.random = Random::new(self.answers.random.any().into());
            let guess = Guess::read(&mut Weights(&mut next))?;
            // FFmpeg refuses a shift of zero. It guesses twice only if all four bits are set,
            // and has another code for zeros if the first one never learns.
            let known = guess.shift > 0 && matches!(guess.twice, 0 | 15) && guess.factor > 0;
            if self.reader == Reader::Apple || known {
                self.answers = next;
                return Ok(guess);
            }
        }
    }

    fn low(&mut self, bits: u32) -> Result<u16, Error> {
        Ok(self.sample(bits)? as u16)
    }

    fn aim(&mut self, channel: usize, guess: &Guess, depth: u32) -> Result<(), Error> {
        let sound = &self.sound[channel];
        let once = differences(sound, guess.weights(), guess.shift, depth);
        let mut all = once.ok_or(Error::Damaged)?;
        if guess.twice > 0 {
            all = differences(&all, &[0; 31], 0, depth).ok_or(Error::Damaged)?;
        }
        let fold = |value: i64| (value << 1 ^ value >> 63) as u32;
        self.codes = all.into_iter().map(fold).collect();
        self.more = 0;
        Ok(())
    }

    fn code(&mut self, low: u32, scale: u32, bits: u32) -> Result<u32, Error> {
        let value = self.codes.pop_front().ok_or(Error::Damaged)? - self.more;
        self.more = 0;
        self.write(value, low, scale, bits);
        Ok(value)
    }

    fn zeros(&mut self, low: u32, scale: u32) -> Result<u32, Error> {
        let count = self
            .codes
            .iter()
            .take_while(|code| **code == 0)
            .count()
            .min(0xffff);
        self.codes.drain(..count);
        self.more = u32::from(count < 0xffff);
        self.write(count as u32, low, scale, 16);
        Ok(count as u32)
    }
}

impl Maker {
    fn write(&mut self, value: u32, low: u32, scale: u32, bits: u32) {
        let (high, rest) = (value / scale, value % scale);
        // A large number comes as it is, and any other can.
        if high > 8 || self.answers.random.once_in(100) {
            self.answers.write(9, u64::MAX);
            self.answers.write(bits, value.into());
            return;
        }
        self.answers.write(high, u64::MAX);
        self.answers.write(1, 0);
        match (low, rest) {
            (1, _) => {}
            (_, 0) => self.answers.write(low - 1, 0),
            _ => self.answers.write(low, u64::from(rest) + 1),
        }
    }
}

/// Weights that look random would often be too heavy for loud samples. These are not.
struct Weights<'a>(&'a mut Answers);

impl Source for Weights<'_> {
    fn valid(&mut self, count: u32, test: impl Fn(u32) -> bool) -> Result<u32, Error> {
        self.0.valid(count, test)
    }

    fn skip(&mut self, count: usize) -> Result<(), Error> {
        self.0.skip(count)
    }

    fn signed(&mut self, count: u32) -> Result<i32, Error> {
        let bits = self.0.random.below(count + 1);
        let weight = self.0.random.signed(bits);
        self.0.write(count, weight as u64);
        Ok(weight as i32)
    }
}
