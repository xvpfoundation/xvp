//! Ten octave bands on the decoder worker's interleaved PCM. The audio
//! renderer never takes a lock or runs a filter.
use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

const CENTERS: [f64; 10] = [
    31.25, 62.5, 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
pub type Gains = [i8; 10];

#[derive(Default)]
pub struct Settings(Mutex<Gains>);

impl Settings {
    pub fn set(&self, gains: Gains) -> bool {
        if !gains.iter().all(|gain| (-12..=12).contains(gain)) {
            return false;
        }
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = gains;
        true
    }
}

#[derive(Default)]
struct Band {
    b0: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    state: [[f64; 2]; 6],
}

impl Band {
    // Peaking EQ, one octave between adjacent center frequencies.
    // Normalizing a0 gives b1 == a1 in transposed direct form II.
    fn new(hz: f64, rate: u32, db: i8) -> Self {
        let (sin, cos) = (TAU * hz / f64::from(rate)).sin_cos();
        let a = 10f64.powf(f64::from(db) / 40.);
        let alpha = sin / (2. * std::f64::consts::SQRT_2);
        let norm = 1. / (1. + alpha / a);
        Self {
            b0: (1. + alpha * a) * norm,
            b2: (1. - alpha * a) * norm,
            a1: -2. * cos * norm,
            a2: (1. - alpha / a) * norm,
            ..Self::default()
        }
    }

    fn filter(&mut self, input: f64, channel: usize) -> f64 {
        let [z1, z2] = &mut self.state[channel];
        let output = self.b0 * input + *z1;
        *z1 = self.a1 * (input - output) + *z2;
        *z2 = self.b2 * input - self.a2 * output;
        output
    }

    /// How much louder a tone gets, with its frequency as an angle per sample.
    fn response(&self, angle: f64) -> f64 {
        let size = |first: f64, last: f64| {
            let (sin, cos) = angle.sin_cos();
            // The middle factor turns by one step less than the last and one more than the first.
            ((first + last) * cos + self.a1).hypot((first - last) * sin)
        };
        size(self.b0, self.b2) / size(1., self.a2)
    }
}

#[derive(Default)]
struct Bank {
    bands: Vec<Band>,
    /// What the loudest tone needs to stay below full scale.
    level: f64,
    gains: Gains,
}

impl Bank {
    fn new(gains: Gains, rate: u32) -> Self {
        let bands: Vec<_> = CENTERS
            .into_iter()
            .zip(gains)
            .filter(|(hz, db)| *db != 0 && *hz * 2. < f64::from(rate))
            .map(|(hz, db)| Band::new(hz, rate, db))
            .collect();
        // Neighbors add up, so the largest gain alone says too little. Look at twelve tones in
        // each octave, the centers among them.
        let tones = (-12..).map(|step| CENTERS[0] * 2f64.powf(f64::from(step) / 12.));
        let peak = tones
            .take_while(|hz| hz * 2. < f64::from(rate))
            .map(|hz| TAU * hz / f64::from(rate))
            .map(|angle| bands.iter().map(|band| band.response(angle)).product())
            .fold(1., f64::max);
        Self {
            bands,
            level: 1. / peak,
            gains,
        }
    }

    fn filter(&mut self, input: f64, channel: usize) -> f64 {
        self.bands
            .iter_mut()
            .fold(input * self.level, |x, band| band.filter(x, channel))
    }
}

pub struct Equalizer {
    settings: Arc<Settings>,
    format: (u32, usize),
    current: Bank,
    previous: Option<Bank>,
    fade: usize,
}

impl Equalizer {
    pub fn new(settings: Arc<Settings>) -> Self {
        Self {
            settings,
            format: (0, 0),
            current: Bank::default(),
            previous: None,
            fade: 0,
        }
    }

    pub fn reset(&mut self) {
        self.format = (0, 0);
        self.previous = None;
        self.current = Bank::default();
    }

    pub fn process(&mut self, samples: &mut [i16], rate: u32, channels: usize) {
        if !(4000..=384000).contains(&rate) || !matches!(channels, 1 | 2 | 6) {
            return;
        }
        // If a concurrent edit is in progress, pick it up on the next block.
        let gains = self
            .settings
            .0
            .try_lock()
            .map_or(self.current.gains, |g| *g);
        let fade_length = rate as usize / 200;
        if self.format != (rate, channels) {
            self.format = (rate, channels);
            self.current = Bank::new(gains, rate);
            self.previous = None;
        } else if gains != self.current.gains && self.previous.is_none() {
            self.previous = Some(std::mem::replace(&mut self.current, Bank::new(gains, rate)));
            self.fade = fade_length;
        }
        if self.current.bands.is_empty() && self.previous.is_none() {
            return;
        }
        for frame in samples.chunks_exact_mut(channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let x = f64::from(*sample);
                let mut y = self.current.filter(x, channel);
                if let Some(previous) = &mut self.previous {
                    y += (previous.filter(x, channel) - y) * self.fade as f64 / fade_length as f64;
                }
                // The sum of many tones can still get louder. The cast stops at the PCM limits.
                *sample = y.round() as i16;
            }
            if self.previous.is_some() {
                self.fade -= 1;
                if self.fade == 0 {
                    self.previous = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_is_bit_exact_and_out_of_band_filters_are_skipped() {
        let mut eq = Equalizer::new(Arc::default());
        let mut pcm = [i16::MIN, 0, 1, i16::MAX];
        let original = pcm;
        eq.process(&mut pcm, 48000, 2);
        assert_eq!(pcm, original);
        let mut gains = [0; 10];
        gains[9] = 12;
        assert!(eq.settings.set(gains));
        assert!(!eq.settings.set([13; 10]));
        eq.process(&mut pcm, 8000, 2);
        assert_eq!(pcm, original);
        assert!(eq.current.bands.is_empty());
    }

    #[test]
    fn a_loud_tone_stays_below_full_scale_whatever_its_frequency() {
        for gains in [
            [4, 5, 3, 1, 0, 0, 0, 0, 0, 0],
            [6; 10],
            [12; 10],
            [-12, 12, 12, -12, 0, 3, 12, 12, 12, -4],
        ] {
            let mut loudest = 0;
            for step in 0..60 {
                let angle = TAU * 30. * 2f64.powf(f64::from(step) / 6.4) / 48000.;
                let mut eq = Equalizer::new(Arc::default());
                assert!(eq.settings.set(gains));
                // The tone rises slowly, since a sudden start is not a single tone.
                let mut pcm: Vec<_> = (0..24000)
                    .flat_map(|i| {
                        let i = f64::from(i);
                        [(32000. * (i / 12000.).min(1.) * (angle * i).sin()) as i16; 2]
                    })
                    .collect();
                eq.process(&mut pcm, 48000, 2);
                loudest = loudest.max(pcm.iter().map(|x| x.unsigned_abs()).max().unwrap());
            }
            assert!((31000..32600).contains(&loudest), "{gains:?}: {loudest}");
        }
    }

    #[test]
    fn one_khz_gain_is_accurate_and_channels_are_independent() {
        let mut eq = Equalizer::new(Arc::default());
        let mut pcm = vec![0; 4800 * 6];
        for gain in [6, -6, 0] {
            let mut gains = [0; 10];
            gains[5] = gain;
            assert!(eq.settings.set(gains));
            for (i, frame) in pcm.as_chunks_mut::<6>().0.iter_mut().enumerate() {
                frame[4] = (4000. * (TAU * i as f64 / 48.).sin()) as i16;
            }
            eq.process(&mut pcm, 48000, 6);
            let peak = pcm[2400 * 6..].iter().copied().max().unwrap();
            // Only what gets quieter changes the level of the loudest tone.
            assert!(
                (f64::from(peak) - 4000. * 10f64.powf(f64::from(gain.min(0)) / 20.)).abs() < 3.
            );
            assert!(pcm.iter().enumerate().all(|(i, x)| i % 6 == 4 || *x == 0));
        }
        eq.reset();
        assert!(eq.previous.is_none());
    }
}
