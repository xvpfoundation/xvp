//! How fast a sound device really is.
//!
//! No clock counts exactly like another one. Almost all devices are off by less than a
//! thousandth, and a line that bends a little makes up for that. But some are off by several
//! percent, such as those of emulators. Whoever does not know that corrects the position
//! again and again, and the pictures stumble each time.

use super::clock::Instant;
use xvp_core::time::Time;

// All of these are in seconds, or parts of one.

/// A device can be in a hurry at first, because it fills what comes behind it.
const HURRY: f64 = 0.1;
/// What it said counts half as much after this time.
const HALF: f64 = 4.;
/// It has to be off for at least so long.
const SPAN: f64 = 0.8;
/// A line makes up for this much by itself.
const LEAST: f64 = 0.004;
/// Whatever is further off than this is no clock.
const MOST: f64 = 0.12;
/// It has to be so many times more than the noise. Under load, any device can stumble for a
/// moment, and with half of this, a third of them would seem to be slow afterwards.
const CLEAR: f64 = 16.;
/// Nobody is more exact than this.
const NOISE: f64 = 0.0005;
/// If it is off by so much more than a moment before, it was interrupted.
const STEP: f64 = 0.025;

/// See the [module](self).
#[derive(Clone, Debug)]
pub struct Pace {
    value: f64,
    /// When the device began, or its speed changed.
    start: Instant,
    /// The first word that counts.
    first: Option<(Instant, Time)>,
    /// When the last one was, in seconds after the first, and by how much the device was
    /// ahead then.
    last: [f64; 2],
    /// So much of that comes from interruptions.
    lost: f64,
    /// The words count less and less, and this is how much all of them count together.
    weight: f64,
    /// When they were on average, and by how much the device was ahead then.
    mean: [f64; 2],
    /// How far they are from that: the times, both together, and the distances.
    spread: [f64; 3],
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            value: 1.,
            start: Instant::default(),
            first: None,
            last: [0.; 2],
            lost: 0.,
            weight: 0.,
            mean: [0.; 2],
            spread: [0.; 3],
        }
    }
}

impl Pace {
    /// How much sound the device plays in the time in which another one plays one second of
    /// it. This is exactly 1 unless the device is clearly different.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The device begins at this moment, or plays at another speed from then on. It is still
    /// the same device.
    pub fn begin(&mut self, start: Instant) {
        *self = Self {
            value: self.value,
            start,
            ..Self::default()
        };
    }

    /// The device has played up to here at a moment, at this speed. Returns whether that has
    /// changed the opinion about it.
    pub fn hear(&mut self, heard: Time, at: Instant, rate: f64) -> bool {
        let seconds = |from: Instant| at.since(from) as f64 / 1e9;
        if seconds(self.start) < HURRY || rate <= 0. {
            return false;
        }
        let (from, begin) = *self.first.get_or_insert((at, heard));
        let time = seconds(from);
        let ahead = (heard - begin).as_seconds() / rate - time;
        let passed = (time - self.last[0]).max(0.);
        let step = ahead - self.last[1];
        self.last = [time, ahead];
        if step.abs() > STEP + MOST * passed {
            self.lost += step;
        }
        let ahead = ahead - self.lost;
        let fade = 0.5_f64.powf(passed / HALF);
        self.weight = self.weight * fade + 1.;
        let [x, y] = [time - self.mean[0], ahead - self.mean[1]];
        self.mean[0] += x / self.weight;
        self.mean[1] += y / self.weight;
        let [right, up] = [time - self.mean[0], ahead - self.mean[1]];
        let more = [x * right, x * up, y * up];
        for (spread, more) in self.spread.iter_mut().zip(more) {
            *spread = *spread * fade + more;
        }
        self.judge()
    }

    fn judge(&mut self) -> bool {
        let [times, both, distances] = self.spread;
        // That long it was, if the words came evenly.
        let span = (12. * times / self.weight).sqrt();
        if span < SPAN {
            return false;
        }
        let off = both / times;
        let noise = ((distances - off * both).max(0.) / self.weight).sqrt();
        let is_clear = (1. + off - self.value).abs() * span >= CLEAR * noise.max(NOISE);
        let value = if off.abs() < LEAST { 1. } else { 1. + off };
        let is_other = (value - self.value).abs() >= LEAST && off.abs() <= MOST;
        if is_clear && is_other {
            self.value = value;
        }
        is_clear && is_other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::testing::Dice;

    const START: Instant = Instant::from_nanos(7_000_000_000);
    /// What the emulator of Android 8 said: how many frames of a 48,000th of a second it had
    /// played, after how many tenths of a millisecond.
    const SLOW: &str = "64@12 1088@274 2112@275 3136@377 4160@483 5184@623 6208@715 7232@967 \
        8256@1197 9280@1436 10304@1684 11328@1938 13376@2443 14400@2563 15424@2832 16448@3061 \
        17472@3362 18496@3503 19520@3751 20544@4021 21568@4244 22592@4475 23616@4747 \
        24640@4898 25664@5200 26688@5465 27712@5589 28736@5869 29760@6122 30784@6380 \
        31808@6528 32832@6865 33856@6986 34880@7343 35904@7494 36928@7746 37952@7986 \
        38976@8218 40000@8493 41024@8605 42048@8852 43072@9079 44096@9352 45120@9612 \
        46144@9851 47168@10006 48192@10274 49216@10501 50240@10756 51264@11020 52288@11283 \
        53312@11405 54336@11642 55360@11885 56384@12162 57408@12382 58432@12612 59456@12880 \
        60480@13119 61504@13358 62528@13595 64576@14092 65600@14229 66624@14455 67648@14695 \
        68672@14946 69696@15188 70720@15403 71744@15655 72768@15941 73792@16043 74816@16281 \
        75840@16545 76864@16807 77888@17062 78912@17285 79936@17514 80960@17780 81984@18010";
    /// And that of Android 17.
    const GOOD: &str = "4@8 734@160 1315@281 1881@399 2459@520 3342@704 4390@922 5558@1165 \
        6581@1379 7674@1606 8781@1837 9813@2052 11018@2303 12025@2513 13080@2732 14176@2961 \
        15284@3191 16463@3437 17510@3655 18536@3869 19625@4096 20705@4321 21840@4557 \
        22904@4779 24008@5009 25054@5227 26243@5475 27284@5692 28372@5918 29404@6133 \
        30546@6371 31745@6621 32677@6815 33927@7076 34880@7274 35934@7494 37109@7738 \
        38162@7958 39273@8189 40302@8404 41420@8637 42491@8860 43662@9104 44671@9314 \
        45736@9536 47166@9834 47951@9997 48995@10215 50093@10443 51211@10676 52295@10902 \
        53386@11129 54484@11358 55556@11581 56611@11801 57761@12041 58781@12253 60031@12514 \
        61197@12757 62048@12934 63307@13196 64206@13384 65425@13638 66472@13856 67528@14076 \
        68583@14295 69737@14536 70814@14760 71820@14970 73001@15216 74050@15434 75099@15653";

    fn words(text: &str) -> impl Iterator<Item = (Time, Instant)> {
        text.split_whitespace().map(|word| {
            let (frames, tenths) = word.split_once('@').unwrap();
            let [frames, tenths] = [frames, tenths].map(|text| text.parse::<i64>().unwrap());
            let heard = Time::from_units(frames * (Time::PER_SECOND / 48_000));
            (heard, START.shifted(tenths * 100_000))
        })
    }

    fn dice(seed: u64) -> Dice {
        Dice(0x9e37_79b9_7f4a_7c15 ^ seed)
    }

    /// Something between nothing and one.
    fn part(dice: &mut Dice) -> f64 {
        dice.roll(1_000_000) as f64 / 1e6
    }

    fn begun() -> Pace {
        let mut pace = Pace::default();
        pace.begin(START);
        pace
    }

    #[test]
    fn a_slow_device_is_known_after_a_second() {
        let mut pace = begun();
        let mut known = None;
        for (heard, at) in words(SLOW) {
            if pace.hear(heard, at, 1.) {
                known.get_or_insert(at.since(START) / 1_000_000);
            }
        }
        assert!((0.9..0.95).contains(&pace.value()), "{}", pace.value());
        assert!(known.is_some_and(|after| after < 1200), "{known:?}");
    }

    #[test]
    fn a_good_device_is_never_doubted() {
        let mut pace = begun();
        for (heard, at) in words(GOOD) {
            assert!(!pace.hear(heard, at, 1.));
        }
        assert_eq!(pace.value().to_bits(), 1_f64.to_bits());
    }

    /// A device whose words are off by up to so many milliseconds in both directions. `pace`
    /// says how fast it is at a time, and `lost` how much sound it did not play until then.
    fn play(
        dice: &mut Dice,
        seconds: f64,
        rate: f64,
        noise: f64,
        mut played: impl FnMut(f64) -> f64,
    ) -> (Pace, u32) {
        let mut pace = begun();
        let (mut time, mut changes) = (0.02, 0);
        // It is asked all the time, or only now and then.
        let gap = if part(dice) < 0.5 { 0.03 } else { 0.25 };
        while time < seconds {
            let jitter = (part(dice) - 0.5) * 2. * noise / 1000.;
            let heard = Time::from_seconds((played(time) + jitter).max(0.) * rate).unwrap();
            let at = START.shifted((time * 1e9) as i64);
            changes += u32::from(pace.hear(heard, at, rate));
            time += 0.01 + part(dice) * gap;
        }
        (pace, changes)
    }

    #[test]
    fn neither_noise_nor_interruptions_make_a_device_slow() {
        for seed in 1..=300 {
            let dice = &mut dice(seed);
            let noise = part(dice) * 12.;
            let drift = 1. + (part(dice) - 0.5) * 0.002;
            let count = dice.roll(6);
            let lost: Vec<_> = (0..count)
                .map(|_| (part(dice) * 10., 0.05 + part(dice) * 0.4))
                .collect();
            let (pace, changes) = play(dice, 12., 1., noise, |time| {
                let all = lost.iter().filter(|(when, _)| time > *when);
                time * drift - all.map(|(_, lost)| lost).sum::<f64>()
            });
            let is_right = pace.value() == 1. && changes == 0;
            assert!(is_right, "{seed}: {} {lost:?} {noise}", pace.value());
        }
    }

    #[test]
    fn whatever_the_speed_the_device_is_as_slow_or_fast_as_it_is() {
        for seed in 1..=300 {
            let dice = &mut dice(seed);
            let (rate, noise) = (0.25 + part(dice) * 3.75, part(dice) * 5.);
            let real = if part(dice) < 0.5 { 0.9 } else { 1.03 } + part(dice) * 0.07;
            let (pace, changes) = play(dice, 6., rate, noise, |time| time * real);
            let off = (pace.value() - real).abs();
            assert!(off < 0.015, "{seed}: {} instead of {real}", pace.value());
            assert!((1..=6).contains(&changes), "{seed}: {changes}");
        }
    }

    #[test]
    fn a_device_that_stumbles_for_a_moment_is_not_slow() {
        for seed in 1..=300 {
            let dice = &mut dice(seed);
            // It plays at three quarters of its speed or less for half a second.
            let (from, much) = (0.1 + part(dice) * 5., 0.25 + part(dice) * 0.5);
            let (pace, changes) = play(dice, 8., 1., 3., |time| {
                time - (time - from).clamp(0., 0.5) * much
            });
            let is_right = pace.value() == 1. && changes == 0;
            assert!(is_right, "{seed}: {} {from} {much}", pace.value());
        }
    }

    #[test]
    fn a_device_can_get_better() {
        for seed in 1..=100 {
            let dice = &mut dice(seed);
            let (pace, _) = play(dice, 40., 1., 4., |time| time - time.min(6.) * 0.08);
            assert_eq!(pace.value().to_bits(), 1_f64.to_bits(), "{seed}");
        }
    }

    #[test]
    fn it_is_still_the_same_device_after_a_seek() {
        let mut pace = begun();
        for (heard, at) in words(SLOW) {
            pace.hear(heard, at, 1.);
        }
        let known = pace.value();
        pace.begin(START.shifted(9_000_000_000));
        assert_eq!(pace.value().to_bits(), known.to_bits());
    }
}
