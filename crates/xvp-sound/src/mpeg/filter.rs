//! From 32 bands back to sound: the synthesis filter of clause 2.4.3.2 and Figure A.2.
//!
//! Each step takes one value of every band and gives 32 samples. The standard describes it
//! with a transform of 32 into 64 values and a window over the last 16 of these. The 64
//! values are the same 32 twice, in another order and with other signs, and those 32 come
//! from a fast cosine transform. What is left is a sum of 16 products for a sample.
//!
//! Four steps at a time go through the same arithmetic, which processors do at once. All
//! layers of the format have the same filter.

use super::window;
use std::{array, f32::consts::FRAC_1_SQRT_2};

/// How many samples a step gives, and how many bands it takes.
pub const BANDS: usize = 32;

/// The same value of four steps.
type Four = [f32; 4];

/// How many steps before the current one a sample still hears, with one to spare.
const PAST: usize = 16;

/// The most steps at once: as many as layer III has in half a frame. Those that fill up the
/// last four need room, too.
const MOST: usize = 20;

/// The filter of one channel.
#[derive(Clone)]
pub struct Filter {
    /// The transformed values of the steps before and of the current ones, one row for each
    /// frequency.
    rows: [[f32; PAST + MOST]; BANDS],
}

impl Default for Filter {
    /// Nothing was heard yet.
    fn default() -> Self {
        Self {
            rows: [[0.; PAST + MOST]; BANDS],
        }
    }
}

impl Filter {
    /// Turn some steps, at most 18, into 32 samples each.
    pub fn run<const STEPS: usize>(
        &mut self,
        bands: &[[f32; STEPS]; BANDS],
        out: &mut [[f32; BANDS]; STEPS],
    ) {
        const { assert!(STEPS <= 18) };
        for at in (0..STEPS).step_by(4) {
            // The last four can be more than there are. Nobody hears the others.
            let four = |band: &[f32; STEPS]| {
                array::from_fn(|lane| band.get(at + lane).copied().unwrap_or(0.))
            };
            let turned = cosines_32(array::from_fn(|band| four(&bands[band])));
            for (row, four) in self.rows.iter_mut().zip(&turned) {
                row[PAST + at..][..4].copy_from_slice(four);
            }
        }
        for (place, window) in WINDOW.iter().enumerate() {
            let (even, odd) = rows_of(place);
            let (even, odd) = (&self.rows[even], &self.rows[odd]);
            let mut line = [0.; STEPS];
            for (pair, &[a, b]) in window.iter().enumerate() {
                let even = &even[PAST - 2 * pair..][..STEPS];
                let odd = &odd[PAST - 2 * pair - 1..][..STEPS];
                for ((sum, even), odd) in line.iter_mut().zip(even).zip(odd) {
                    *sum += even * a + odd * b;
                }
            }
            for (samples, sum) in out.iter_mut().zip(line) {
                samples[place] = sum;
            }
        }
        for row in &mut self.rows {
            row.copy_within(STEPS..STEPS + PAST, 0);
        }
    }
}

/// Which two rows a sample is made of: one in the steps that are an even number back, and one
/// in the others.
const fn rows_of(place: usize) -> (usize, usize) {
    let even = match place {
        0..16 => 16 + place,
        // It would be row 32, which is always zero. The window ignores what is here instead.
        16 => 0,
        _ => 48 - place,
    };
    (even, place.abs_diff(16))
}

/// What the two rows of each sample are multiplied with, for eight pairs of steps.
const WINDOW: [[[f32; 2]; 8]; BANDS] = {
    let mut out = [[[0.; 2]; 8]; BANDS];
    let mut place = 0;
    while place < BANDS {
        let sign = match place {
            0..16 => 1.,
            16 => 0.,
            _ => -1.,
        };
        let mut pair = 0;
        while pair < 8 {
            out[place][pair] = [
                sign * window::at(64 * pair + place) as f32 / 65536.,
                -window::at(64 * pair + 32 + place) as f32 / 65536.,
            ];
            pair += 1;
        }
        place += 1;
    }
    out
};

fn add(a: Four, b: Four) -> Four {
    array::from_fn(|lane| a[lane] + b[lane])
}

/// The cosine transform of some values from two of half the size, a method of B. G. Lee. The
/// sums of the first and the last value, the second and the last but one and so on give the
/// even results. Their differences give the odd ones.
macro_rules! cosines {
    ($name:ident, $size:literal, $half:ident, $factors:expr) => {
        #[inline(always)]
        fn $name(values: [Four; $size]) -> [Four; $size] {
            /// Half of one over the cosine of each odd part of a quarter turn.
            const FACTORS: [f32; $size / 2] = $factors;
            let sums = array::from_fn(|at| add(values[at], values[$size - 1 - at]));
            let differences = array::from_fn(|at| {
                let (first, last) = (values[at], values[$size - 1 - at]);
                array::from_fn(|lane| (first[lane] - last[lane]) * FACTORS[at])
            });
            let (even, odd) = ($half(sums), $half(differences));
            array::from_fn(|at| match odd.get(at / 2 + 1) {
                _ if at % 2 == 0 => even[at / 2],
                Some(next) => add(odd[at / 2], *next),
                None => odd[at / 2],
            })
        }
    };
}

cosines!(cosines_2, 2, cosines_1, [FRAC_1_SQRT_2]);
cosines!(cosines_4, 4, cosines_2, [0.5411961, 1.306563]);
cosines!(
    cosines_8,
    8,
    cosines_4,
    [0.5097956, 0.6013449, 0.8999762, 2.5629155]
);
cosines!(
    cosines_16,
    16,
    cosines_8,
    [
        0.5024193,
        0.5224986,
        0.566_944_06,
        0.6468218,
        0.7881546,
        1.0606777,
        1.7224471,
        5.1011486
    ]
);
cosines!(
    cosines_32,
    32,
    cosines_16,
    [
        0.500603, 0.50547096, 0.5154473, 0.5310426, 0.5531039, 0.582935, 0.6225041, 0.6748083,
        0.7445363, 0.8393496, 0.9725682, 1.1694399, 1.4841646, 2.057781, 3.4076084, 10.190008
    ]
);

fn cosines_1(values: [Four; 1]) -> [Four; 1] {
    values
}

/// The filter as the standard draws it, with more digits than anybody needs.
#[cfg(test)]
pub struct Slow {
    values: Vec<f64>,
}

#[cfg(test)]
impl Slow {
    pub fn new() -> Self {
        Self {
            values: vec![0.; 1024],
        }
    }

    pub fn step(&mut self, bands: [f64; BANDS]) -> [f64; BANDS] {
        self.values.truncate(1024 - 64);
        let turned = (0..64).map(|i| {
            let angle =
                |k: usize| f64::from((16 + i) * (2 * k as u32 + 1)) * std::f64::consts::PI / 64.;
            (0..BANDS).map(|k| angle(k).cos() * bands[k]).sum::<f64>()
        });
        self.values.splice(0..0, turned);
        array::from_fn(|j| {
            let part = |i: usize| {
                let from = i / 2 * 128 + i % 2 * 96;
                self.values[from + j] * f64::from(window::at(32 * i + j)) / 65536.
            };
            (0..16).map(part).sum()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// Values that look random, between -1 and 1.
    fn noise(state: &mut u64) -> f32 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (*state >> 32) as u32 as i32 as f32 / (1_u32 << 31) as f32
    }

    #[test]
    fn the_transform_is_the_one_of_the_definition() {
        let mut state = 1;
        let values: [Four; 32] = array::from_fn(|_| array::from_fn(|_| noise(&mut state)));
        for (k, found) in cosines_32(values).iter().enumerate() {
            for lane in 0..4 {
                let term = |n: usize| {
                    let angle = PI * (2 * n + 1) as f64 * k as f64 / 64.;
                    f64::from(values[n][lane]) * angle.cos()
                };
                let wanted: f64 = (0..32).map(term).sum();
                assert!(
                    (f64::from(found[lane]) - wanted).abs() < 1e-5,
                    "{k}, {lane}"
                );
            }
        }
    }

    #[test]
    fn the_filter_is_the_one_of_the_standard() {
        let (mut fast, mut slow) = (Filter::default(), Slow::new());
        let mut state = 5;
        for part in 0..12 {
            let bands: [[f32; 12]; BANDS] =
                array::from_fn(|_| array::from_fn(|_| noise(&mut state)));
            let mut out = [[0.; BANDS]; 12];
            fast.run(&bands, &mut out);
            for (step, found) in out.iter().enumerate() {
                let wanted = slow.step(array::from_fn(|band| f64::from(bands[band][step])));
                for (found, wanted) in found.iter().zip(wanted) {
                    let error = (f64::from(*found) - wanted).abs();
                    assert!(error < 1e-5, "{part}, {step}: {found} {wanted}");
                }
            }
        }
    }

    // Layer III would bring 18 at once.
    #[test]
    fn it_does_not_matter_how_many_steps_come_at_once() {
        let mut state = 9;
        let bands: [[f32; 36]; BANDS] = array::from_fn(|_| array::from_fn(|_| noise(&mut state)));
        fn run<const STEPS: usize>(bands: &[[f32; 36]; BANDS]) -> Vec<f32> {
            let mut filter = Filter::default();
            let parts = (0..36 / STEPS).flat_map(|part| {
                let mut out = [[0.; BANDS]; STEPS];
                let bands =
                    array::from_fn(|band| array::from_fn(|at| bands[band][part * STEPS + at]));
                filter.run(&bands, &mut out);
                out.concat()
            });
            parts.collect()
        }
        let twelve = run::<12>(&bands);
        assert_eq!(twelve.len(), 36 * BANDS);
        assert_eq!(twelve, run::<18>(&bands));
        assert_eq!(twelve, run::<1>(&bands));
        assert_eq!(twelve, run::<6>(&bands));
    }
}
