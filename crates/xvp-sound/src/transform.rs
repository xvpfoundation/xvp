//! From frequencies back to sound: the inverse transform of AC-3.
//!
//! It is the one of clause 6.9.4 in ETSI TS 102 366, built on a complex transform
//! of a quarter of the size.

use std::f64::consts::PI;

/// How many new samples one block brings.
pub(crate) const BLOCK: usize = 256;

type Complex = (f32, f32);

/// The real parts of complex values, and their imaginary ones. That way, a processor calculates
/// several of them at once.
type Parts<const N: usize> = [[f32; N]; 2];

/// What one size of the complex transform needs.
struct Turns<const N: usize> {
    /// The phase shift before and after it.
    shift: Parts<N>,
    /// Powers of its root of unity. Those that join groups of 1, 2, 4 and more values begin at
    /// the place with that number.
    roots: Parts<N>,
    /// Where each value comes from before the first step.
    order: [u8; N],
}

impl<const N: usize> Turns<N> {
    fn new() -> Self {
        let size = N as f64;
        let points = |angle: &dyn Fn(usize) -> f64| {
            [f64::cos, f64::sin].map(|part| std::array::from_fn(|at| part(angle(at)) as f32))
        };
        Self {
            shift: points(&|k| 2. * PI * (8. * k as f64 + 1.) / (32. * size) + PI),
            roots: points(&|at| {
                // Nothing takes the first one.
                let half = 1 << at.max(1).ilog2();
                let power = at.saturating_sub(half) * (N / 2 / half);
                2. * PI * power as f64 / size
            }),
            order: std::array::from_fn(|at| (at.reverse_bits() >> (N.leading_zeros() + 1)) as u8),
        }
    }

    /// Both phase shifts and the transform between them.
    fn run(&self, values: &mut [Complex; N]) {
        let mut parts = [values.map(|value| value.0), values.map(|value| value.1)];
        self.shift(&mut parts);
        let mut parts = parts.map(|part| self.order.map(|from| part[usize::from(from) % N]));
        let mut half = 1;
        while half < N {
            self.join(&mut parts, half);
            half *= 2;
        }
        self.shift(&mut parts);
        let [re, im] = parts;
        *values = std::array::from_fn(|i| (re[i], im[i]));
    }

    fn shift(&self, [re, im]: &mut Parts<N>) {
        let [cos, sin] = &self.shift;
        for i in 0..N {
            let (a, b) = (re[i], im[i]);
            re[i] = a * cos[i] - b * sin[i];
            im[i] = a * sin[i] + b * cos[i];
        }
    }

    /// Make one group of every two that have `half` values each.
    #[inline(always)]
    fn join(&self, [re, im]: &mut Parts<N>, half: usize) {
        let [cos, sin] = self.roots.each_ref().map(|part| &part[half..][..half]);
        let groups = re.chunks_exact_mut(2 * half);
        for (re, im) in groups.zip(im.chunks_exact_mut(2 * half)) {
            let ((re, re_far), (im, im_far)) = (re.split_at_mut(half), im.split_at_mut(half));
            for i in 0..half {
                let a = re_far[i] * cos[i] - im_far[i] * sin[i];
                let b = re_far[i] * sin[i] + im_far[i] * cos[i];
                (re_far[i], im_far[i]) = (re[i] - a, im[i] - b);
                (re[i], im[i]) = (re[i] + a, im[i] + b);
            }
        }
    }
}

pub(crate) struct Transform {
    window: [f32; BLOCK],
    long: Turns<{ BLOCK / 2 }>,
    short: Turns<{ BLOCK / 4 }>,
}

impl Transform {
    pub fn new() -> Self {
        Self {
            window: window(),
            long: Turns::new(),
            short: Turns::new(),
        }
    }

    /// Turn the frequencies of a block into samples. `rest` is the second half of
    /// the block before, and then of this one.
    pub fn run(
        &self,
        input: &[f32; BLOCK],
        split: bool,
        rest: &mut [f32; BLOCK],
        out: &mut Vec<f32>,
    ) {
        const N: usize = 2 * BLOCK;
        let mut y = [(0., 0.); N / 4];
        if split {
            // Two short blocks, whose values take turns.
            for (half, y) in y.as_chunks_mut::<{ N / 8 }>().0.iter_mut().enumerate() {
                for (k, y) in y.iter_mut().enumerate() {
                    *y = (input[2 * (N / 4 - 2 * k - 1) + half], input[4 * k + half]);
                }
                self.short.run(y);
            }
        } else {
            for (k, y) in y.iter_mut().enumerate() {
                *y = (input[N / 2 - 2 * k - 1], input[2 * k]);
            }
            self.long.run(&mut y);
        }
        // Where the four quarters of the result come from.
        let (first, second) = y.split_at(N / 8);
        let (a, b, c, d) = if split {
            (first, first, second, second)
        } else {
            (second, first, second, first)
        };
        let w = &self.window;
        let mut samples = [0.; BLOCK];
        let mut next = [0.; BLOCK];
        for n in 0..N / 8 {
            let back = N / 8 - n - 1;
            let (even, odd) = (2 * n, 2 * n + 1);
            // The other half of the complex values, read backward.
            let (a_back, b_back, c_back, d_back) = if split {
                (first[back].0, first[back].1, second[back].1, second[back].0)
            } else {
                (first[back].0, second[back].1, first[back].1, second[back].0)
            };
            samples[even] = -a[n].1 * w[even];
            samples[odd] = a_back * w[odd];
            samples[N / 4 + even] = -b[n].0 * w[N / 4 + even];
            samples[N / 4 + odd] = b_back * w[N / 4 + odd];
            next[even] = -c[n].0 * w[N / 2 - even - 1];
            next[odd] = c_back * w[N / 2 - odd - 1];
            next[N / 4 + even] = d[n].1 * w[N / 4 - even - 1];
            next[N / 4 + odd] = -d_back * w[N / 4 - odd - 1];
        }
        out.extend(
            samples
                .iter()
                .zip(&*rest)
                .map(|(new, old)| 2. * (new + old)),
        );
        *rest = next;
    }
}

/// The rising half of the window: one derived from a Kaiser-Bessel window with
/// alpha = 5. Table 6.33 of the standard shows it with five digits.
fn window() -> [f32; BLOCK] {
    let bessel = |x: f64| {
        let (mut sum, mut term, mut k) = (1., 1., 1.);
        while term > sum * 1e-17 {
            term *= (x / 2. / k) * (x / 2. / k);
            sum += term;
            k += 1.;
        }
        sum
    };
    let kaiser = |n: usize| {
        let place = 2. * n as f64 / BLOCK as f64 - 1.;
        bessel(5. * PI * (1. - place * place).max(0.).sqrt())
    };
    let whole: f64 = (0..=BLOCK).map(kaiser).sum();
    let mut sum = 0.;
    std::array::from_fn(|n| {
        sum += kaiser(n);
        (sum / whole).sqrt() as f32
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The definition in clause 7.2.3.1 of the standard for a windowed block. `turn`
    // is 0 for a long block, and -1 and 1 for the first and the second short one.
    fn forward(samples: &[f64], turn: f64) -> Vec<f64> {
        let n = samples.len() as f64;
        (0..samples.len() / 2)
            .map(|k| {
                let odd = 2. * k as f64 + 1.;
                let angle = |i: usize| {
                    2. * PI / (4. * n) * (2. * i as f64 + 1.) * odd + PI / 4. * odd * (1. + turn)
                };
                let sum: f64 = samples
                    .iter()
                    .enumerate()
                    .map(|(i, x)| x * angle(i).cos())
                    .sum();
                -2. / n * sum
            })
            .collect()
    }

    #[test]
    fn the_window_is_the_printed_one() {
        let window = window();
        for (at, value) in [
            (0, 0.00014),
            (9, 0.00187),
            (10, 0.0022),
            (19, 0.00706),
            (29, 0.01806),
        ] {
            assert!((window[at] - value).abs() < 6e-6, "{at}");
        }
        for n in 0..BLOCK {
            let power = window[n].powi(2) + window[BLOCK - 1 - n].powi(2);
            assert!((power - 1.).abs() < 1e-6, "{n}");
        }
    }

    // Encode and decode a sound in which long and short blocks follow each other.
    #[test]
    fn a_sound_comes_back_from_its_frequencies() {
        let transform = Transform::new();
        let sound: Vec<f64> = (0..BLOCK * 8)
            .map(|i| 0.4 * (i as f64 * 0.071).sin() + 0.3 * (i as f64 * 0.9).cos())
            .collect();
        let mut rest = [0.; BLOCK];
        let mut out = Vec::new();
        for (block, split) in [false, true, true, false, false, true, false]
            .iter()
            .enumerate()
        {
            let windowed: Vec<f64> = (0..2 * BLOCK)
                .map(|n| {
                    let place = n.min(2 * BLOCK - 1 - n);
                    sound[block * BLOCK + n] * f64::from(transform.window[place])
                })
                .collect();
            let values = if *split {
                let (first, second) = windowed.split_at(BLOCK);
                let halves = (forward(first, -1.), forward(second, 1.));
                halves
                    .0
                    .into_iter()
                    .zip(halves.1)
                    .flat_map(|(a, b)| [a, b])
                    .collect()
            } else {
                forward(&windowed, 0.)
            };
            let input = std::array::from_fn(|k| values[k] as f32);
            transform.run(&input, *split, &mut rest, &mut out);
        }
        for (n, (&found, &wanted)) in out.iter().zip(&sound).enumerate().skip(BLOCK) {
            assert!(
                (f64::from(found) - wanted).abs() < 1e-5,
                "{n}: {found} {wanted}"
            );
        }
    }
}
