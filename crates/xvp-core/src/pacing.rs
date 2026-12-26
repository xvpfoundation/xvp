//! Picture pacing against the display.
//!
//! An audio clock advances in blocks of samples and a display paints on a
//! fixed grid. Comparing a raw clock reading with a picture timestamp at each
//! refresh therefore moves pictures between neighbouring refreshes at random,
//! which shows as judder even when no picture is late.
//!
//! The pacer turns the platform's raw readings into the instant at which a
//! picture painted during this refresh becomes visible, measured on the audio
//! clock and corrected for the delay before sound is heard. It also keeps the
//! presentation threshold away from the point in the refresh cycle at which
//! pictures fall due, so timing noise cannot change which refresh a picture
//! lands on.

use crate::order::within;
use std::time::Duration;

/// Infer a TV content rate from consecutive video presentation times in
/// microseconds. A skipped picture, rate change or ambiguous fit withholds
/// the hint. A renderer can retry with a later window of submitted frames.
pub fn content_rate(pts: &[i64]) -> Option<f32> {
    high_refresh_content_rate(pts).filter(|rate| *rate <= 60.)
}

/// Include 100, 119.88 and 120 fps on hosts with high-rate callback support.
/// Keep the TV and browser rate sets unchanged until separately validated.
pub fn high_refresh_content_rate(pts: &[i64]) -> Option<f32> {
    const RATES: [(i128, i128); 11] = [
        (24_000, 1001),
        (24, 1),
        (25, 1),
        (30_000, 1001),
        (30, 1),
        (50, 1),
        (60_000, 1001),
        (60, 1),
        (100, 1),
        (120_000, 1001),
        (120, 1),
    ];
    if pts.len() < 24 || pts[0] < 0 || pts.last() == Some(&i64::MAX) {
        return None;
    }
    // Permit a millisecond of quantization only on a common millisecond
    // grid (including a shifted origin). Otherwise allow up to one tick
    // of a 10 kHz track clock, covering common MP4 and 90 kHz TS clocks.
    let coarse = pts.iter().all(|time| time % 1000 == pts[0] % 1000);
    let mut matched = None;
    for (num, den) in RATES {
        let period = 1_000_000 * den;
        // 25 and 50 fps fall exactly on the grid, even in coarse tracks.
        let tolerance = if coarse && period % (1000 * num) != 0 {
            1000
        } else {
            100
        };
        // Compare the entire sequence against one shared phase. Checking
        // individual intervals or the mean alone can accept drift or VFR.
        // Keep the rate rational until the final platform conversion.
        let (mut low, mut high) = (0, 0);
        let fits = pts.iter().enumerate().all(|(index, &time)| {
            let elapsed = i128::from(time) - i128::from(pts[0]);
            let phase = elapsed * num - index as i128 * period;
            low = low.min(phase);
            high = high.max(phase);
            high - low <= tolerance * num
        });
        if fits {
            if matched.is_some() {
                return None;
            }
            matched = Some(num as f32 / den as f32);
        }
    }
    matched
}

/// Lowest host-supported display rate with an integral number of refreshes
/// per picture. Tolerate rounded NTSC mode labels, not 24 versus 23.976.
pub fn matching_rate(content: f32, speed: f64, modes: &[f64]) -> Option<f64> {
    let target = f64::from(content) * speed;
    if !(1.0..=240.).contains(&target) || modes.len() > 64 {
        return None;
    }
    modes
        .iter()
        .copied()
        .filter(|hz| (15.0..=1000.).contains(hz))
        .filter(|hz| {
            let count = (hz / target).round();
            count >= 1. && (hz - count * target).abs() <= hz * 0.0005
        })
        .min_by(f64::total_cmp)
}

/// Raw readings taken by the platform at the start of one display refresh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refresh {
    /// The display's own timestamp for this refresh.
    pub display: Duration,
    /// The same monotonic clock, read together with the audio clock.
    pub wall: Duration,
    /// Seconds between handing a sample to the audio device and hearing it.
    pub latency: f64,
}

/// Refresh timestamps kept to measure the interval. Thirty-two spans cover
/// half a second at 60 Hz, which follows a change of display within a second.
const HISTORY: usize = 33;
/// Refresh intervals from 1000 Hz down to 15 Hz. Anything else is a pause.
const INTERVALS: std::ops::RangeInclusive<f64> = 0.001..=1. / 15.;
/// Spans required before a new measurement replaces the previous interval.
const WARMUP: usize = 8;
/// Refreshes that may be missed before the history restarts.
const MISSED: f64 = 12.;
/// The audio clock is tracked by the largest recent difference from the wall
/// clock. Two buckets of this length bound the search to the last second.
const BUCKET: f64 = 0.5;
/// A change in the clock difference larger than this is a discontinuity,
/// such as a stalled or replaced audio device, and not block granularity.
const DISCONTINUITY: f64 = 0.05;
/// Reported output delays beyond this are treated as measurement errors.
const MAX_LATENCY: f64 = 0.4;

/// Accept host calibration only within the pacer's supported device range.
pub fn valid_output_latency(seconds: f64) -> bool {
    (0.0..=MAX_LATENCY).contains(&seconds)
}

/// Browsers report the output delay in coarse steps and alternate between
/// neighbouring values, 24 and 32 ms in Chrome. A change up to this size is
/// followed slowly. A larger one is a new output device and applies at once.
const LATENCY_STEP: f64 = 0.02;
/// Seconds over which a small change in the reported delay is absorbed.
const LATENCY_SETTLE: f64 = 4.;
/// Distance kept between the threshold and the phase at which pictures fall
/// due, as a fraction of the refresh interval.
const MARGIN: f64 = 0.25;

/// Converts raw refresh readings into presentation deadlines.
#[derive(Debug)]
pub struct Pacer {
    /// Recent refresh timestamps in seconds, oldest first.
    history: [f64; HISTORY],
    filled: usize,
    /// Seconds between refreshes, kept across pauses as a starting estimate.
    interval: Option<f64>,
    /// This refresh's time with the timestamp noise removed.
    grid: f64,
    /// Do not reverse a display prediction when its measured rate rises.
    next_display: Option<f64>,
    offset: Offset,
    /// The output delay in use, which follows the reported one smoothly.
    latency: Option<f64>,
    /// Earliest presentation before the deadline, as a fraction of a refresh.
    threshold: f64,
    deadline: Option<Duration>,
}

/// The largest recent value of `audio - wall` once the device advances.
/// A running block clock lags between updates. The first reading can
/// instead lead by a whole refresh while the device is starting.
#[derive(Debug)]
struct Offset {
    first: Option<Duration>,
    current: f64,
    previous: f64,
    started: f64,
}

impl Offset {
    const EMPTY: Self = Self {
        first: None,
        current: f64::NEG_INFINITY,
        previous: f64::NEG_INFINITY,
        started: 0.,
    };

    fn get(&self) -> f64 {
        self.current.max(self.previous)
    }

    fn observe(&mut self, wall: f64, audio: Duration) -> Option<f64> {
        let value = audio.as_secs_f64() - wall;
        let known = self.get();
        if known.is_finite() && (value - known).abs() > DISCONTINUITY {
            *self = Self::EMPTY;
        }
        if !self.get().is_finite() {
            // Use the initial pair for this tick only. Do not extrapolate
            // from it on later ticks until the clock actually advances.
            match self.first.replace(audio) {
                None => return Some(value),
                Some(first) if audio <= first => return None,
                Some(_) => self.first = None,
            }
            self.started = wall;
        } else if wall - self.started >= BUCKET {
            self.previous = self.current;
            self.current = f64::NEG_INFINITY;
            self.started = wall;
        }
        self.current = self.current.max(value);
        Some(self.get())
    }
}

impl Default for Pacer {
    fn default() -> Self {
        Self {
            history: [0.; HISTORY],
            filled: 0,
            interval: None,
            grid: 0.,
            next_display: None,
            offset: Offset::EMPTY,
            latency: None,
            threshold: 0.5,
            deadline: None,
        }
    }
}

impl Pacer {
    /// Record one refresh. `audio` is the raw audio clock, read together
    /// with [`Refresh::wall`], and `steady` says whether that clock is
    /// running. Pass no refresh when a timer drives this tick instead of the
    /// display. A stopped clock, a repeated first block and a timer tick
    /// leave this tick without a projected deadline.
    pub fn observe(&mut self, audio: Duration, refresh: Option<Refresh>, steady: bool) {
        self.deadline = None;
        if !steady {
            // A stopped clock falls behind the wall clock without limit.
            self.offset = Offset::EMPTY;
        }
        let Some(refresh) = refresh else {
            return;
        };
        let interval = self.measure(refresh.display.as_secs_f64());
        if !steady {
            return;
        }
        let wall = refresh.wall.as_secs_f64();
        let Some(offset) = self.offset.observe(wall, audio) else {
            return;
        };
        let Some(interval) = interval else {
            return;
        };
        let reported = if refresh.latency.is_finite() {
            within(refresh.latency, 0., MAX_LATENCY)
        } else {
            0.
        };
        let latency = match self.latency {
            // Zero switches compensation off (e.g. a confirmed silent
            // file). Smooth jitter only between actual delay measurements.
            Some(held) if held > 0. && reported > 0. && (reported - held).abs() <= LATENCY_STEP => {
                held + (reported - held) * (interval / LATENCY_SETTLE).min(1.)
            }
            _ => reported,
        };
        self.latency = Some(latency);
        // A picture painted now is visible from the following refresh. The
        // refresh timestamp and the wall reading share one clock.
        let next = (self.grid + interval).max(self.next_display.unwrap_or_default());
        self.next_display = Some(next);
        let visible = next + offset - latency;
        self.deadline = Duration::try_from_secs_f64(visible.max(0.)).ok();
    }

    /// Track the refresh interval and a noise-free time for this refresh.
    ///
    /// Browsers round or delay refresh timestamps by up to a few milliseconds
    /// and skip refreshes under load. A line fitted through the recent
    /// timestamps, counted in whole refreshes, removes both effects.
    fn measure(&mut self, display: f64) -> Option<f64> {
        if let Some(last) = self.filled.checked_sub(1).map(|i| self.history[i]) {
            let gap = display - last;
            if gap == 0. {
                // A second tick within the same refresh adds no information.
                return self.interval;
            }
            let limit = MISSED * self.interval.unwrap_or(*INTERVALS.end());
            if !(0. ..=limit).contains(&gap) {
                // The display paused or its clock changed. Keep the interval
                // as an estimate and measure the new timestamps from scratch.
                self.filled = 0;
                self.next_display = None;
            }
        }
        if self.filled == HISTORY {
            self.history.copy_within(1.., 0);
            self.filled -= 1;
        }
        self.history[self.filled] = display;
        self.filled += 1;
        self.grid = display;
        let spans = self.filled - 1;
        if spans < WARMUP {
            return self.interval;
        }
        let history = &self.history[..self.filled];
        let mut deltas = [0.; HISTORY - 1];
        for (delta, pair) in deltas.iter_mut().zip(history.windows(2)) {
            *delta = pair[1] - pair[0];
        }
        // The median ignores the long spans left by missed refreshes.
        let mut sorted = deltas;
        let sorted = &mut sorted[..spans];
        for at in 1..spans {
            for at in (0..at).rev() {
                if sorted[at] <= sorted[at + 1] {
                    break;
                }
                sorted.swap(at, at + 1);
            }
        }
        let median = sorted[spans / 2];
        if !INTERVALS.contains(&median) {
            self.interval = None;
            return None;
        }
        // A persistent mode switch can look like repeated missed
        // callbacks (e.g. 120 to 60 Hz). Four consecutive spans on a
        // different grid are stronger evidence than the old median.
        // Allow millisecond timestamp rounding, but ignore isolated gaps.
        const RUN: usize = 4;
        let recent = &deltas[spans - RUN..spans];
        let step = recent.iter().sum::<f64>() / RUN as f64;
        if INTERVALS.contains(&step)
            && (step - median).abs() > (median * 0.1).max(0.00125)
            && recent.iter().all(|d| (d - step).abs() <= 0.001)
        {
            self.history.copy_within(spans - RUN..=spans, 0);
            self.filled = RUN + 1;
            self.interval = Some(step);
            self.threshold = 0.5;
            return self.interval;
        }
        // Least squares over (refresh number, timestamp), relative to the
        // oldest entry so the sums keep their precision.
        let (mut index, mut elapsed) = (0., 0.);
        let (mut sx, mut sy, mut sxx, mut sxy) = (0., 0., 0., 0.);
        for delta in &deltas[..spans] {
            index += (delta / median).round().max(1.);
            elapsed += delta;
            sx += index;
            sy += elapsed;
            sxx += index * index;
            sxy += index * elapsed;
        }
        let n = self.filled as f64;
        let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
        if !INTERVALS.contains(&slope) {
            self.interval = Some(median);
            return self.interval;
        }
        let fitted = history[0] + (sy - slope * sx) / n + slope * index;
        // A mixed-rate window has no single line. Avoid extrapolating
        // its residual into the next frame before the new grid settles.
        if (fitted - display).abs() <= 0.001 {
            self.grid = fitted;
        }
        self.interval = Some(slope);
        self.interval
    }

    /// The audio clock reading at which a picture painted during this
    /// refresh is seen, once the refresh interval has been measured.
    pub fn deadline(&self) -> Option<Duration> {
        self.deadline
    }

    /// The measured refresh interval in seconds.
    pub fn interval(&self) -> Option<f64> {
        self.interval
    }

    /// How far ahead of the deadline the next picture may be presented.
    /// `lead` is the output time in seconds until that picture falls due and
    /// is negative when it is overdue.
    ///
    /// A fixed threshold of half a refresh shows every picture on its nearest
    /// refresh, but a picture that falls due exactly half way between two
    /// refreshes then alternates between them. The threshold therefore moves
    /// away from the phase at which pictures arrive, and only as far as
    /// needed, so cadence changes by one refresh at most when the audio and
    /// display clocks drift a quarter of a refresh apart.
    pub fn early(&mut self, lead: f64) -> Duration {
        let Some(interval) = self.interval else {
            return Duration::ZERO;
        };
        if lead.is_finite() {
            let phase = lead.rem_euclid(interval) / interval;
            let threshold = self.threshold;
            if phase <= threshold && phase > threshold - MARGIN {
                self.threshold = (phase + MARGIN).min(1. - MARGIN);
            } else if phase > threshold && phase < threshold + MARGIN {
                self.threshold = (phase - MARGIN).max(MARGIN);
            }
        }
        Duration::from_secs_f64(self.threshold * interval)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timestamps(num: u32, den: u32, clock: u32) -> [i64; 128] {
        std::array::from_fn(|i| {
            let ticks = (i as f64 * f64::from(clock) * f64::from(den) / f64::from(num)).round();
            7_000_123 + (ticks * 1e6 / f64::from(clock)).round() as i64
        })
    }

    #[test]
    fn distinct_broadcast_rates_lock_on_measured_timestamps() {
        for (num, den) in [
            (24_000, 1001),
            (24, 1),
            (25, 1),
            (30_000, 1001),
            (30, 1),
            (50, 1),
            (60_000, 1001),
            (60, 1),
        ] {
            for clock in [1_000_000, 90_000, 12_288, 1_000] {
                let pts = timestamps(num, den, clock);
                let expected = Some(num as f32 / den as f32);
                assert_eq!(content_rate(&pts[..23]), None);
                if clock != 1000 {
                    assert_eq!(content_rate(&pts[..24]), expected);
                }
                assert_eq!(content_rate(&pts), expected);
                assert_eq!(content_rate(&pts[61..]), expected);
            }
        }
    }

    #[test]
    fn fast_sources_need_unambiguous_consecutive_timestamps() {
        for (num, den) in [(100, 1), (120_000, 1001), (120, 1)] {
            for clock in [1_000_000, 90_000, 12_288, 1_000] {
                let mut pts = timestamps(num, den, clock);
                assert_eq!(content_rate(&pts), None);
                assert_eq!(high_refresh_content_rate(&pts[..23]), None);
                assert_eq!(
                    high_refresh_content_rate(&pts),
                    Some(num as f32 / den as f32)
                );
                pts[72] = pts[73];
                assert_eq!(high_refresh_content_rate(&pts), None);
            }
        }
        assert_eq!(
            high_refresh_content_rate(&timestamps(120, 1, 1000)[..24]),
            None
        );
    }

    #[test]
    fn millisecond_timestamps_wait_out_ambiguous_fractional_rates() {
        let pts = timestamps(60_000, 1001, 1000);
        assert_eq!(content_rate(&pts[..24]), None);
        assert_eq!(content_rate(&pts[..48]), Some(60_000. / 1001.));
        assert_eq!(content_rate(&timestamps(60, 1, 1000)[..48]), Some(60.));
    }

    #[test]
    fn missing_frames_discontinuities_and_variable_intervals_never_use_the_mean() {
        assert_eq!(content_rate(&[]), None);
        assert_eq!(content_rate(&timestamps(27, 1, 1_000_000)), None);
        let pts = timestamps(25, 1, 1000);
        for changed in [i64::MIN, i64::MAX, pts[31], pts[32] + 1000, pts[32] - 200] {
            let mut unstable = pts;
            unstable[32] = changed;
            assert_eq!(content_rate(&unstable), None);
        }
        let mut jumped = pts;
        for time in &mut jumped[32..] {
            *time += 40_000;
        }
        assert_eq!(content_rate(&jumped), None);
        let mut variable = pts;
        for time in variable.iter_mut().step_by(2) {
            *time += 4_000;
        }
        assert_eq!(content_rate(&variable), None);
    }

    const HZ60: f64 = 1. / 60.;
    const HZ120: f64 = 1. / 120.;

    fn secs(t: f64) -> Duration {
        Duration::from_secs_f64(t)
    }

    /// Feed one refresh whose audio clock equals the wall clock, rounded
    /// down to whole blocks of `block` seconds.
    fn observe(pacer: &mut Pacer, display: f64, wall: f64, block: f64, latency: f64) {
        let audio = if block > 0. {
            (wall / block).floor() * block
        } else {
            wall
        };
        let refresh = Refresh {
            display: secs(display),
            wall: secs(wall),
            latency,
        };
        pacer.observe(secs(audio), Some(refresh), true);
    }

    fn deadline(pacer: &Pacer) -> f64 {
        pacer.deadline().unwrap().as_secs_f64()
    }

    #[test]
    fn only_a_moving_device_seeds_the_offset_after_a_restart() {
        let mut pacer = Pacer::default();
        for n in 0..30 {
            let time = 1. + f64::from(n) * HZ60;
            observe(&mut pacer, time, time, 0., 0.);
        }
        let input = |tick: u32| {
            let time = secs(2. + f64::from(tick) * HZ60);
            Some(Refresh {
                display: time,
                wall: time,
                latency: 0.,
            })
        };
        // A discontinuity, then a repeated block for longer than the
        // normal discontinuity threshold. This must not restart projection.
        for n in 0..7 {
            pacer.observe(secs(0.5), input(n), true);
            assert_eq!(pacer.deadline().is_some(), n == 0);
        }
        pacer.observe(secs(0.51), input(7), true);
        assert!((deadline(&pacer) - (0.51 + HZ60)).abs() < 1e-6);
        // Losing the device on a timer tick must also discard its offset.
        pacer.observe(secs(0.51), None, false);
        pacer.observe(secs(0.52), input(8), true);
        pacer.observe(secs(0.525), input(9), true);
        assert!((deadline(&pacer) - (0.525 + HZ60)).abs() < 1e-6);
        // A real missed callback must still catch up in one tick.
        pacer.observe(secs(0.525 + 3. * HZ60), input(12), true);
        assert!((deadline(&pacer) - (0.525 + 4. * HZ60)).abs() < 1e-6);
    }

    #[test]
    fn a_primed_block_clock_keeps_projecting_between_device_updates() {
        for hz in [120, 240] {
            let interval = 1. / f64::from(hz);
            let mut pacer = Pacer::default();
            for n in 0u32..128 {
                let elapsed = f64::from(n) * interval;
                let wall = secs(1. + elapsed);
                let sample = Refresh {
                    display: wall,
                    wall,
                    latency: 0.,
                };
                // Start on a block boundary with a warm display estimate.
                let samples = n.saturating_sub(24) * (48_000 / hz);
                let audio = secs(f64::from(samples / 256 * 256) / 48_000.);
                pacer.observe(audio, Some(sample), n >= 24);
                if n >= 40 {
                    let expected = elapsed - 23. * interval;
                    assert!(
                        (deadline(&pacer) - expected).abs() < 0.0002,
                        "tick {n} at {interval}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_blocky_audio_clock_yields_evenly_spaced_deadlines() {
        let mut pacer = Pacer::default();
        for n in 0..240 {
            let display = 1. + f64::from(n) * HZ120;
            // Chrome advances the clock 256 samples at a time: 5.3 ms.
            observe(&mut pacer, display, display + 0.0004, 256. / 48000., 0.);
            assert_eq!(pacer.deadline().is_some(), n as usize >= WARMUP);
            if n >= 16 {
                // One refresh after the timestamp, although the raw clock
                // reads up to 5.3 ms behind and differs at every refresh.
                let error = deadline(&pacer) - (display + HZ120);
                assert!(error.abs() < 0.0002, "refresh {n}: {error}");
            }
        }
        assert!((pacer.interval().unwrap() - HZ120).abs() < 1e-9);
    }

    #[test]
    fn output_latency_delays_pictures_and_unreasonable_values_are_bounded() {
        let run = |latency: f64| {
            let mut pacer = Pacer::default();
            for n in 0..60 {
                let display = 1. + f64::from(n) * HZ60;
                observe(&mut pacer, display, display, 0., latency);
            }
            deadline(&pacer)
        };
        assert!(super::valid_output_latency(0.));
        assert!(super::valid_output_latency(MAX_LATENCY));
        for value in [-0.001, 0.401, f64::NAN, f64::INFINITY] {
            assert!(!super::valid_output_latency(value));
        }
        let direct = run(0.);
        assert!((direct - run(0.032) - 0.032).abs() < 1e-6);
        assert!((direct - run(9.) - MAX_LATENCY).abs() < 1e-6);
        assert!((direct - run(f64::NAN)).abs() < 1e-6);
        assert!((direct - run(-1.)).abs() < 1e-6);
    }

    #[test]
    fn a_reported_latency_that_alternates_does_not_move_the_deadline() {
        let mut pacer = Pacer::default();
        let mut display = 1.;
        for _ in 0..30 {
            display += HZ120;
            observe(&mut pacer, display, display, 0., 0.032);
        }
        let mut step = |pacer: &mut Pacer, latency: f64| {
            display += HZ120;
            observe(pacer, display, display, 0., latency);
            deadline(pacer) - display
        };
        // Chrome reports 32 ms and, for a few refreshes at a time, 24 ms.
        // The deadline settles near the average without ever jumping.
        let steady = step(&mut pacer, 0.032);
        let mut previous = steady;
        for n in 0..600 {
            let moved = step(&mut pacer, if n % 40 < 3 { 0.024 } else { 0.032 });
            assert!((moved - previous).abs() < 0.00003, "refresh {n}: {moved}");
            assert!((moved - steady).abs() < 0.001, "refresh {n}: {moved}");
            previous = moved;
        }
        // A lasting change is adopted within a few seconds.
        for _ in 0..2400 {
            step(&mut pacer, 0.024);
        }
        assert!((step(&mut pacer, 0.024) - steady - 0.008).abs() < 0.001);
        // Bluetooth headphones add far more and apply immediately.
        assert!((step(&mut pacer, 0.2) - steady + 0.168).abs() < 1e-6);
    }

    #[test]
    fn noisy_timestamps_and_missed_refreshes_do_not_move_the_grid() {
        let mut pacer = Pacer::default();
        let mut worst: f64 = 0.;
        // Safari rounds timestamps to a millisecond. Every seventh refresh
        // is missed as well.
        for n in (0..400).filter(|n| n % 7 != 3) {
            let exact = 2. + f64::from(n) * HZ60;
            observe(&mut pacer, (exact * 1000.).round() / 1000., exact, 0., 0.);
            if n > 60 {
                worst = worst.max((deadline(&pacer) - (exact + HZ60)).abs());
            }
        }
        assert!((pacer.interval().unwrap() - HZ60).abs() < 2e-5);
        // Rounding moves each raw timestamp by up to 0.5 ms.
        assert!(worst < 0.0003, "{worst}");
    }

    #[test]
    fn match_integral_cadence_at_playback_speed_only() {
        let modes = [120., 60., 50., 48., 59.94, 23.976, 24.];
        assert_eq!(matching_rate(24., 1., &modes), Some(24.));
        assert_eq!(matching_rate(24., 2., &modes), Some(48.));
        assert_eq!(matching_rate(24., 1.25, &modes), Some(60.));
        assert_eq!(matching_rate(24000. / 1001., 1., &modes), Some(23.976));
        assert_eq!(matching_rate(60000. / 1001., 1., &[60., 120.]), None);
        assert_eq!(matching_rate(25., 1., &[f64::NAN, 60., 50.]), Some(50.));
        assert_eq!(matching_rate(30., 0., &modes), None);
        assert_eq!(matching_rate(30., 1., &[60.; 65]), None);
    }

    #[test]
    fn sustained_rate_changes_relock_without_a_pause() {
        let mut pacer = Pacer::default();
        let mut time: f64 = 1.;
        let mut worst: f64 = 0.;
        let mut backwards: f64 = 0.;
        let mut previous: f64 = 0.;
        for hz in [60., 120., 60., 50., 24., 120., 50., 60.] {
            let step = 1. / hz;
            let mut error: f64 = 0.;
            for n in 0..64 {
                time += step;
                let display = (time * 1000.).round() / 1000.;
                observe(&mut pacer, display, time, 0., 0.);
                if let Some(prediction) = pacer.deadline() {
                    let predicted = prediction.as_secs_f64();
                    if n >= WARMUP {
                        error = error.max((predicted - (time + step)).abs());
                    }
                    backwards = backwards.max(previous - predicted);
                    previous = predicted;
                }
            }
            eprintln!("{hz} Hz worst after warmup {error:.6} s");
            worst = worst.max(error);
        }
        assert!(worst < 0.001, "error {worst}, backwards {backwards}");
        assert_eq!(backwards, 0.);
    }

    #[test]
    fn pauses_and_clock_changes_restart_measurement() {
        let mut pacer = Pacer::default();
        let mut display = 1.;
        for _ in 0..30 {
            observe(&mut pacer, display, display, 0., 0.);
            display += HZ120;
        }
        assert!(pacer.deadline().is_some());
        // A timer tick has no deadline and keeps the measurement.
        pacer.observe(secs(display), None, true);
        assert_eq!(pacer.deadline(), None);
        assert!(pacer.interval().is_some());
        // Playback resumes on another display. The old interval serves
        // until the new one has been measured.
        display += 3.;
        for n in 0..30 {
            observe(&mut pacer, display, display, 0., 0.);
            let expected = if n < WARMUP { HZ120 } else { HZ60 };
            assert!((pacer.interval().unwrap() - expected).abs() < 1e-9, "{n}");
            assert!(
                (deadline(&pacer) - (display + expected)).abs() < 1e-6,
                "{n}"
            );
            display += HZ60;
        }
        // The audio device stalls for 200 ms. The deadline follows at once.
        let refresh = Refresh {
            display: secs(display),
            wall: secs(display),
            latency: 0.,
        };
        pacer.observe(secs(display - 0.2), Some(refresh), true);
        assert!((deadline(&pacer) - (display + HZ60 - 0.2)).abs() < 1e-6);
        // A suspended audio clock gives no deadline, and resuming starts
        // from the first new reading instead of the stale difference.
        pacer.observe(secs(display - 0.2), Some(refresh), false);
        assert_eq!(pacer.deadline(), None);
        display += 5.;
        observe(&mut pacer, display, display, 0., 0.);
        assert!((deadline(&pacer) - (display + HZ60)).abs() < 1e-6);
    }

    /// Present pictures of a fixed duration and return how many refreshes
    /// each one stayed on screen.
    fn cadence(
        hz: f64,
        frame: f64,
        phase: f64,
        drift: f64,
        noise: f64,
        refreshes: u32,
    ) -> Vec<u32> {
        let mut pacer = Pacer::default();
        for n in 0..30 {
            let display = f64::from(n) * hz;
            observe(&mut pacer, display, display, 0., 0.);
        }
        let mut next = 0u32;
        let mut shown = Vec::new();
        let mut held = 0;
        for n in 0..refreshes {
            // A deterministic stand-in for clock noise of up to `noise`.
            let jitter = (f64::from(n * 7919 % 100) / 50. - 1.) * noise;
            let clock = f64::from(n) * hz * (1. + drift) + jitter;
            let lead = phase * hz + f64::from(next) * frame - clock;
            held += 1;
            if lead <= pacer.early(lead).as_secs_f64() {
                next += 1;
                shown.push(std::mem::take(&mut held));
            }
        }
        shown.split_off(2)
    }

    #[test]
    fn a_picture_due_between_two_refreshes_keeps_one_cadence() {
        // 30 fps on 120 Hz with 1 ms of clock noise. With a fixed threshold
        // a picture due half way between two refreshes stays on screen for
        // three, four or five of them at random.
        for phase in [0., 0.25, 0.5, 0.75, 0.999] {
            let shown = cadence(HZ120, 4. * HZ120, phase, 0., 0.001, 2400);
            assert!(shown.iter().all(|&n| n == 4), "phase {phase}: {shown:?}");
        }
        // 60 and 24 fps on 120 Hz, then 30 and 60 fps on 60 Hz.
        for (hz, refreshes) in [(HZ120, 2), (HZ120, 5), (HZ60, 2), (HZ60, 1)] {
            let shown = cadence(hz, f64::from(refreshes) * hz, 0.5, 0., 0.001, 1200);
            assert!(
                shown.iter().all(|&n| n == refreshes),
                "{refreshes}: {shown:?}"
            );
        }
    }

    #[test]
    fn clock_drift_costs_one_refresh_at_a_time() {
        // The audio clock runs 0.05% fast and crosses a whole refresh every
        // 16.7 s. In a minute the cadence slips about four times, each time
        // by one refresh, and never bounces back.
        let shown = cadence(HZ120, 4. * HZ120, 0.5, 0.0005, 0.0008, 7200);
        let slips: Vec<_> = shown.iter().filter(|&&n| n != 4).collect();
        assert!((3..=5).contains(&slips.len()), "{slips:?}");
        assert!(slips.iter().all(|&&n| n == 3), "{slips:?}");
    }

    #[test]
    fn uneven_ratios_alternate_between_the_two_nearest_counts() {
        // 50 fps on 120 Hz averages 2.4 refreshes for each picture, and
        // 24 fps on 60 Hz averages 2.5.
        for (hz, frame, mean) in [(HZ120, 0.02, 2.4), (HZ60, 1. / 24., 2.5)] {
            let shown = cadence(hz, frame, 0.3, 0., 0.0005, 2400);
            assert!(shown.iter().all(|&n| n == 2 || n == 3), "{shown:?}");
            let total: u32 = shown.iter().sum();
            assert!((f64::from(total) / shown.len() as f64 - mean).abs() < 0.01);
        }
    }

    #[test]
    fn no_measured_interval_allows_no_early_presentation() {
        let mut pacer = Pacer::default();
        assert_eq!(pacer.early(0.003), Duration::ZERO);
        assert_eq!(pacer.deadline(), None);
    }
}
