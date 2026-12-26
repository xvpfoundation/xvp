//! Ten bands of an octave each, between the tape and a sound device.
//!
//! A change is heard as soon as the device has played what it has. The tape stays as it was
//! decoded, so another device can go on from it.

use std::{f64::consts::TAU, ops::Range};
use xvp_native::render::{Depth, Shape};

/// The middle of each band in Hz.
const CENTERS: [f64; 10] = [
    31.25, 62.5, 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
/// Filter so many bytes at once.
const SIZE: usize = 16 << 10;

/// How many decibels louder each band is.
pub type Gains = [f32; CENTERS.len()];

/// See the [module](self).
pub struct Equalizer {
    shape: Shape,
    gains: Gains,
    filter: Filter,
    /// Filtered sound. It stays at one place, because a device remembers that.
    memory: Box<[u8]>,
}

#[derive(Clone)]
struct Filter {
    bank: Bank,
    /// The bands before the last change, and for how many frames they are still heard. A
    /// sudden change would click.
    old: Option<(Bank, u32)>,
}

impl Filter {
    fn new(gains: Gains, shape: Shape) -> Self {
        let bank = Bank::new(gains, shape);
        Self { bank, old: None }
    }
}

impl Equalizer {
    /// There is no old sound to come from.
    pub fn new(shape: Shape, gains: Gains) -> Self {
        Self {
            shape,
            gains,
            filter: Filter::new(gains, shape),
            memory: vec![0; SIZE / shape.frame() * shape.frame()].into(),
        }
    }

    /// The bands are so loud from now on.
    pub fn set(&mut self, gains: Gains) {
        if self.gains != gains {
            self.gains = gains;
            let bank = Bank::new(gains, self.shape);
            let old = std::mem::replace(&mut self.filter.bank, bank);
            self.filter.old = Some((old, self.fade()));
        }
    }

    /// Whether the sound goes through as it is.
    pub fn is_idle(&self) -> bool {
        self.filter.bank.bands.is_empty() && self.filter.old.is_none()
    }

    /// The device has forgotten everything, and something else follows.
    pub fn clear(&mut self) {
        self.filter = Filter::new(self.gains, self.shape);
    }

    /// Filter sound for a device. `write` gives it a part of some memory, and tells how much
    /// of that it took. The result is how much it took in all.
    pub fn write(
        &mut self,
        sound: &[u8],
        mut write: impl FnMut(&[u8], Range<usize>) -> Option<usize>,
    ) -> Option<usize> {
        let mut took = 0;
        for part in sound.chunks(self.memory.len()) {
            let before = self.filter.clone();
            self.filter(part);
            let count = write(&self.memory, 0..part.len())?;
            took += count;
            if count < part.len() {
                // Something else can come in the place of the rest, so that was never here.
                self.filter = before;
                self.filter(&part[..count]);
                break;
            }
        }
        Some(took)
    }

    fn filter(&mut self, sound: &[u8]) {
        self.memory[..sound.len()].copy_from_slice(sound);
        match self.shape.depth {
            Depth::Short => self.filter_samples(
                sound.len(),
                |bytes: [u8; 2]| f64::from(i16::from_ne_bytes(bytes)),
                // This stops at the largest number.
                |sample| (sample.round() as i16).to_ne_bytes(),
            ),
            Depth::Float => self.filter_samples(
                sound.len(),
                |bytes: [u8; 4]| f64::from(f32::from_ne_bytes(bytes)),
                |sample| (sample as f32).to_ne_bytes(),
            ),
        }
    }

    fn filter_samples<const N: usize>(
        &mut self,
        size: usize,
        read: impl Fn([u8; N]) -> f64,
        write: impl Fn(f64) -> [u8; N],
    ) {
        let fade = f64::from(self.fade());
        let Filter { bank, old: last } = &mut self.filter;
        for frame in self.memory[..size].chunks_exact_mut(self.shape.frame()) {
            for (channel, sample) in frame.as_chunks_mut::<N>().0.iter_mut().enumerate() {
                let input = read(*sample);
                let mut output = bank.filter(input, channel);
                if let Some((old, left)) = last {
                    let share = f64::from(*left) / fade;
                    output += (old.filter(input, channel) - output) * share;
                }
                *sample = write(output);
            }
            *last = last.take().and_then(|(old, left)| {
                let left = left.checked_sub(1).filter(|left| *left > 0)?;
                Some((old, left))
            });
        }
    }

    /// The frames of 5 ms.
    fn fade(&self) -> u32 {
        (self.shape.rate.get() / 200).max(1)
    }
}

#[derive(Clone)]
struct Bank {
    bands: Vec<Band>,
    /// How much quieter everything is, so that the loudest band is as loud as before.
    volume: f64,
}

impl Bank {
    fn new(gains: Gains, shape: Shape) -> Self {
        let rate = f64::from(shape.rate.get());
        let bands = CENTERS.into_iter().zip(gains);
        let bands = bands.filter(|(center, gain)| *gain != 0. && center * 2. < rate);
        let bands = bands.map(|(center, gain)| Band::new(center / rate, gain.into(), shape));
        let bands: Vec<_> = bands.collect();
        // Next to each other, bands add up.
        let heard = CENTERS.iter().filter(|center| **center * 2. < rate);
        let loudness = heard.map(|center| {
            let bands = bands.iter().map(|band| band.response(center / rate));
            bands.product::<f64>()
        });
        let volume = 1. / loudness.fold(1., f64::max);
        Self { bands, volume }
    }

    fn filter(&mut self, input: f64, channel: usize) -> f64 {
        let bands = self.bands.iter_mut();
        bands.fold(input * self.volume, |sample, band| {
            band.filter(sample, channel)
        })
    }
}

/// A peaking filter of the Audio EQ Cookbook in the transposed direct form II. There `b1` and
/// `a1` are the same.
#[derive(Clone)]
struct Band {
    b0: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    state: Vec<[f64; 2]>,
}

impl Band {
    /// `center` is a part of the sample rate.
    fn new(center: f64, gain: f64, shape: Shape) -> Self {
        let (sin, cos) = (TAU * center).sin_cos();
        let a = 10_f64.powf(gain / 40.);
        // This is one octave.
        let alpha = sin / (2. * std::f64::consts::SQRT_2);
        let norm = 1. / (1. + alpha / a);
        Self {
            b0: (1. + alpha * a) * norm,
            b2: (1. - alpha * a) * norm,
            a1: -2. * cos * norm,
            a2: (1. - alpha / a) * norm,
            state: vec![[0.; 2]; shape.channels as usize],
        }
    }

    fn filter(&mut self, input: f64, channel: usize) -> f64 {
        let [first, second] = &mut self.state[channel];
        let output = self.b0 * input + *first;
        *first = self.a1 * (input - output) + *second;
        *second = self.b2 * input - self.a2 * output;
        output
    }

    /// How much louder it makes a tone, as a factor.
    fn response(&self, tone: f64) -> f64 {
        let size = |zero: f64, one: f64, two: f64| {
            let (sin, cos) = (TAU * tone).sin_cos();
            let (sin2, cos2) = (2. * TAU * tone).sin_cos();
            (zero + one * cos + two * cos2).hypot(one * sin + two * sin2)
        };
        size(self.b0, self.a1, self.b2) / size(1., self.a1, self.a2)
    }
}

#[cfg(test)]
mod tests;
