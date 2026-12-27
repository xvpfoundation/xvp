//! Exact media time.
//!
//! Every track counts in its own unit, such as 1/90,000 or 1/48,000 of a
//! second. [`Timescale`] names that unit, and [`Timescale::time`] is the only
//! place where a count becomes a [`Time`] that all tracks share.
//!
//! [`Time`] is a whole number of 1/705,600,000 seconds. That unit divides evenly
//! by the clocks that media uses, so the same moment on two tracks is equal, not
//! merely close. A count that does not divide evenly, such as one of
//! microseconds, is rounded once, by less than a nanosecond. Always convert the
//! original count, and that error never adds up.
//!
//! Three rules keep a timeline exact:
//!
//! 1. Round positions, and get lengths by subtracting them. Neighbors then meet
//!    without a hole or an overlap.
//! 2. Use seconds as a floating-point number only where a host needs them.
//! 3. [`Time`] is a position or a length on the media timeline. How long to wait
//!    on a real clock is a [`std::time::Duration`].

use crate::decimal;
use std::{
    fmt,
    iter::Sum,
    num::NonZeroU32,
    ops::{Add, AddAssign, Neg, Sub, SubAssign},
    time::Duration,
};

/// A position or a length on the media timeline. It can be negative.
///
/// The range is 414 years in both directions, enough for a stream whose clock
/// began in 1900. Arithmetic stops at the ends of that range.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(i64);

impl Time {
    /// Units in one second. Divides evenly by 24, 25, 30, 48, 50, 60, 90, 100
    /// and 120, by the NTSC rates such as 30,000/1,001, by 90,000, by 1,000 and
    /// by the audio rates from 8 to 192 kHz.
    pub const PER_SECOND: i64 = 705_600_000;
    /// The start of the timeline, or no time at all.
    pub const ZERO: Self = Self(0);
    /// Later than any media, for a limit that does not exist.
    pub const MAX: Self = Self(i64::MAX);

    /// Whole milliseconds, exactly.
    pub const fn from_millis(milliseconds: i64) -> Self {
        Self(milliseconds.saturating_mul(Self::PER_SECOND / 1000))
    }

    /// Whole microseconds, rounded to the nearest unit.
    pub const fn from_micros(microseconds: i64) -> Self {
        let whole = microseconds.div_euclid(1_000_000);
        let rest = microseconds.rem_euclid(1_000_000) * Self::PER_SECOND;
        let units = whole.saturating_mul(Self::PER_SECOND);
        Self(units.saturating_add((rest + 500_000) / 1_000_000))
    }

    /// The nearest time to a number of seconds from a host. Nothing if it is not
    /// a number or lies outside the range.
    pub fn from_seconds(seconds: f64) -> Option<Self> {
        let units = (seconds * Self::PER_SECOND as f64).round();
        // The upper end is the first number that no longer fits.
        const END: f64 = 9_223_372_036_854_775_808.;
        (-END..END).contains(&units).then_some(Self(units as i64))
    }

    /// The nearest number of seconds for a host.
    pub fn as_seconds(self) -> f64 {
        // A floating-point number holds this many units exactly, 147 days.
        const EXACT: u64 = 1 << 53;
        if self.0.unsigned_abs() <= EXACT {
            return self.0 as f64 / Self::PER_SECOND as f64;
        }
        let whole = self.0.div_euclid(Self::PER_SECOND);
        let rest = self.0.rem_euclid(Self::PER_SECOND);
        whole as f64 + rest as f64 / Self::PER_SECOND as f64
    }

    /// The time that [`Time::units`] took apart.
    pub const fn from_units(units: i64) -> Self {
        Self(units)
    }

    /// The exact value, in units of which [`Time::PER_SECOND`] make a second.
    pub const fn units(self) -> i64 {
        self.0
    }

    /// Half of a length.
    pub const fn half(self) -> Self {
        Self(self.0 / 2)
    }

    /// Whether two times differ by no more than a tolerance. For sources that
    /// round the same moment differently, never to hide an inexact calculation.
    pub fn is_near(self, other: Self, tolerance: Self) -> bool {
        self.0.abs_diff(other.0) <= tolerance.0.max(0).cast_unsigned()
    }
}

/// Seconds, with as many decimals as they need.
impl fmt::Debug for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Self::MAX {
            return f.write_str("Time::MAX");
        }
        let sign = if self.0 < 0 { "-" } else { "" };
        let units = self.0.unsigned_abs();
        let second = Self::PER_SECOND.cast_unsigned();
        let nanoseconds = (units % second * 1_000_000_000 + second / 2) / second;
        let carry = nanoseconds / 1_000_000_000;
        let decimals = format!("{:09}", nanoseconds % 1_000_000_000);
        let decimals = decimals.trim_end_matches('0');
        let point = if decimals.is_empty() { "" } else { "." };
        write!(f, "{sign}{}{point}{decimals}s", units / second + carry)
    }
}

/// How far the media moves in this time at normal speed.
impl From<Duration> for Time {
    fn from(duration: Duration) -> Self {
        let nanoseconds = i128::try_from(duration.as_nanos()).unwrap_or(i128::MAX);
        Timescale::NANOSECONDS.time(nanoseconds)
    }
}

impl Add for Time {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl Sub for Time {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

impl Neg for Time {
    type Output = Self;
    fn neg(self) -> Self {
        Self(self.0.saturating_neg())
    }
}

impl AddAssign for Time {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl SubAssign for Time {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl Sum for Time {
    fn sum<I: Iterator<Item = Self>>(times: I) -> Self {
        times.fold(Self::ZERO, Add::add)
    }
}

/// How many ticks a clock counts in one second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timescale(NonZeroU32);

impl Timescale {
    /// Whole seconds, the default of a DASH manifest.
    pub const SECONDS: Self = Self(NonZeroU32::MIN);
    /// Decimals of a second in a text manifest.
    pub const NANOSECONDS: Self = Self(NonZeroU32::new(1_000_000_000).unwrap());
    /// The unit of [`Time`], which loses nothing.
    pub(crate) const EXACT: Self = Self(NonZeroU32::new(Time::PER_SECOND as u32).unwrap());

    /// A clock with this many ticks per second, unless that is zero.
    pub const fn new(ticks_per_second: u32) -> Option<Self> {
        match NonZeroU32::new(ticks_per_second) {
            Some(ticks) => Some(Self(ticks)),
            None => None,
        }
    }

    /// Ticks per second.
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The time of a tick. The only place where media time is rounded, to the
    /// nearest unit. Beyond the range of [`Time`], it gives the nearest end.
    ///
    /// ```
    /// use xvp_core::time::Timescale;
    /// let [video, audio] = [90_000, 48_000].map(|n| Timescale::new(n).unwrap());
    /// assert_eq!(video.time(180_000), audio.time(96_000));
    /// ```
    pub fn time(self, tick: impl Into<i128>) -> Time {
        self.nearest(tick.into())
    }

    fn nearest(self, tick: i128) -> Time {
        let scale = i128::from(self.get());
        let units = tick.saturating_mul(2 * i128::from(Time::PER_SECOND));
        saturate(units.saturating_add(scale).div_euclid(2 * scale))
    }

    /// Whether [`Self::time`] can represent this tick.
    pub fn covers(self, tick: impl Into<i128>) -> bool {
        let limit = i128::from(i64::MAX / Time::PER_SECOND) * i128::from(self.get());
        (-limit..=limit).contains(&tick.into())
    }

    /// The last tick that is not after this time.
    ///
    /// It agrees with [`Self::time`]: the time of any tick gives that tick back,
    /// even where the time was rounded. A clock finer than the unit of [`Time`]
    /// has several ticks at one time, and this is the last of them.
    pub fn floor(self, time: Time) -> i64 {
        saturate(self.before_half(2 * i128::from(time.0) + 1) - 1).0
    }

    /// The first tick that is not before this time. The counterpart of
    /// [`Self::floor`].
    pub fn ceil(self, time: Time) -> i64 {
        saturate(self.before_half(2 * i128::from(time.0) - 1)).0
    }

    /// The first tick at or after a point between two units, given in halves.
    fn before_half(self, halves: i128) -> i128 {
        let unit = 2 * i128::from(Time::PER_SECOND);
        -(-halves * i128::from(self.get())).div_euclid(unit)
    }
}

fn saturate(units: i128) -> Time {
    let end = if units < 0 { i64::MIN } else { i64::MAX };
    Time(i64::try_from(units).unwrap_or(end))
}

/// Read a decimal number of seconds from a manifest, in nanoseconds. More than
/// nine decimals are rounded. Add up the results and convert the sum with
/// [`Timescale::NANOSECONDS`], and a long list stays exact.
pub(crate) fn nanoseconds(text: &str) -> Option<i64> {
    const SECOND: i64 = 1_000_000_000;
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || whole.len() > 10 || !digits(whole) || !digits(fraction) {
        // Exponents and signs are rare. Accept what others accept.
        let value = (decimal::number(text)? * SECOND as f64).round();
        return (value.abs() < 9e18).then_some(value as i64);
    }
    let digit = |b: u8| i64::from(b - b'0');
    let whole = whole.bytes().fold(0, |n, b| n * 10 + digit(b));
    let mut decimals = fraction.bytes().map(digit);
    let mut rest = 0;
    for _ in 0..9 {
        rest = rest * 10 + decimals.next().unwrap_or(0);
    }
    rest += i64::from(decimals.next().is_some_and(|next| next >= 5));
    whole.checked_mul(SECOND)?.checked_add(rest)
}

/// Seconds in the tests of this crate.
#[cfg(test)]
pub(crate) fn seconds(value: f64) -> Time {
    Time::from_seconds(value).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scale(ticks: u32) -> Timescale {
        Timescale::new(ticks).unwrap()
    }

    /// Clocks found in real files, from whole seconds to the finest allowed.
    const SCALES: [u32; 24] = [
        1,
        10,
        24,
        25,
        30,
        600,
        1000,
        8000,
        11_025,
        12_800,
        15_360,
        22_050,
        24_000,
        30_000,
        44_100,
        48_000,
        60_000,
        90_000,
        96_000,
        120_000,
        192_000,
        1_000_000,
        10_000_000,
        u32::MAX,
    ];

    /// Repeatable numbers of every size.
    fn numbers() -> impl Iterator<Item = i64> {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        (0..20_000).map(move |i| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.cast_signed() >> (i % 63)
        })
    }

    #[test]
    fn one_unit_fits_every_common_clock() {
        for clock in [
            24, 25, 30, 48, 50, 60, 90, 100, 120, 600, 1000, 8000, 11_025, 12_000, 16_000, 22_050,
            24_000, 32_000, 44_100, 48_000, 64_000, 88_200, 90_000, 96_000, 176_400, 192_000,
        ] {
            assert_eq!(Time::PER_SECOND % clock, 0, "{clock}");
        }
        for rate in [24_000, 30_000, 60_000, 120_000] {
            assert_eq!(Time::PER_SECOND * 1001 % rate, 0, "{rate}/1001");
        }
    }

    #[test]
    fn the_same_moment_is_equal_on_every_track() {
        // One hour of 29.97 fps video, and the sound and the 90 kHz clock of the
        // same moment. A tenth of a second has no exact floating-point value.
        assert_eq!(
            scale(30_000).time(1001 * 30_000),
            scale(48_000).time(1001 * 48_000)
        );
        assert_eq!(scale(10).time(1), scale(90_000).time(9000));
        assert_eq!(Time::from_millis(100), scale(44_100).time(4410));
        let tenths: Time = (0..36_000).map(|_| scale(10).time(1)).sum();
        assert_eq!(tenths, Timescale::SECONDS.time(3600));
        assert_ne!((0..36_000).map(|_| 0.1).sum::<f64>(), 3600.);
    }

    #[test]
    fn neighbors_meet_even_where_a_tick_is_rounded() {
        let clock = scale(1_000_000);
        let edge = |n: i64| clock.time(n * 33_367);
        let total: Time = (0..100_000).map(|n| edge(n + 1) - edge(n)).sum();
        assert_eq!(total, edge(100_000));
        // Rounding is off by less than a nanosecond, however long the stream.
        let exact = Timescale::NANOSECONDS.time(100_000 * 33_367_000_i64);
        assert!(total.is_near(exact, Time(1)));
    }

    #[test]
    fn every_tick_survives_the_round_trip() {
        for clock in SCALES.map(scale) {
            let coarse = i64::from(clock.get()) <= Time::PER_SECOND;
            for tick in numbers().filter(|&t| clock.covers(t)) {
                let time = clock.time(tick);
                let (first, last) = (clock.ceil(time), clock.floor(time));
                assert!((first..=last).contains(&tick), "{tick} at {clock:?}");
                if coarse {
                    assert_eq!((first, last), (tick, tick), "at {clock:?}");
                }
            }
        }
    }

    #[test]
    fn floor_and_ceil_surround_any_time() {
        for clock in SCALES.map(scale) {
            for time in numbers().map(|n| Time(n / 4)) {
                let (below, above) = (clock.floor(time), clock.ceil(time));
                if i64::from(clock.get()) < Time::PER_SECOND {
                    assert!(clock.time(below) <= time && time <= clock.time(above));
                    assert!(clock.time(below + 1) > time && clock.time(above - 1) < time);
                    assert!((0..=1).contains(&(above - below)));
                }
            }
        }
    }

    #[test]
    fn a_length_in_text_never_gains_a_tick() {
        // As a floating-point number, 16.1 x 1000 is a little over 16,100.
        assert!((16.1_f64 * 1000.).ceil() > 16_100.);
        for text in ["16.1", "32.7", "64.4", "0.1", "7199.9", "86399.999"] {
            let time = Timescale::NANOSECONDS.time(nanoseconds(text).unwrap());
            let milliseconds: i64 = text.replace('.', "").parse().unwrap();
            let decimals = text.split_once('.').unwrap().1.len() as u32;
            let milliseconds = milliseconds * 10_i64.pow(3 - decimals);
            for clock in [1000, 48_000, 90_000, 10_000_000].map(scale) {
                let ticks = milliseconds * i64::from(clock.get()) / 1000;
                assert_eq!(
                    (clock.floor(time), clock.ceil(time)),
                    (ticks, ticks),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn times_outside_the_range_stop_at_its_ends() {
        assert_eq!(Timescale::SECONDS.time(u64::MAX), Time::MAX);
        assert_eq!(Timescale::SECONDS.time(i64::MIN), Time(i64::MIN));
        assert!(!Timescale::SECONDS.covers(u64::MAX));
        assert!(scale(10_000_000).covers(u64::MAX / 2000));
        assert_eq!(Time::MAX + Time::from_millis(1), Time::MAX);
        assert_eq!(Time::from_micros(i64::MAX), Time::MAX);
        assert_eq!(Time::from_micros(-1_500_000), Time::from_millis(-1500));
        assert_eq!(-Time(i64::MIN), Time::MAX);
        assert_eq!(Time::from(Duration::MAX), Time::MAX);
        assert_eq!(
            Time::from(Duration::from_millis(250)),
            Time::from_millis(250)
        );
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.4e10, -1.4e10] {
            assert_eq!(Time::from_seconds(bad), None, "{bad}");
        }
    }

    #[test]
    fn seconds_for_a_host_are_the_nearest_number() {
        for (ticks, clock) in [(1, 3), (1, 10), (1001, 30_000), (7, 90_000), (-1, 48_000)] {
            let time = scale(clock).time(ticks);
            let nearest = ticks as f64 / f64::from(clock);
            assert_eq!(time.as_seconds(), nearest);
            assert_eq!(Time::from_seconds(time.as_seconds()), Some(time));
        }
        // A clock that began in 1970, and one frame later.
        let now = scale(90_000).time(1_700_000_000_i64 * 90_000 + 3600);
        assert_eq!(now.as_seconds(), 1_700_000_000.04);
    }

    #[test]
    fn decimals_are_read_exactly() {
        for (text, expected) in [
            ("9.97667", Some(9_976_670_000)),
            ("10", Some(10_000_000_000)),
            ("0.000000001", Some(1)),
            ("6.", Some(6_000_000_000)),
            (".5", Some(500_000_000)),
            ("1e-3", Some(1_000_000)),
            ("0.33333333333333", Some(333_333_333)),
            ("1700000000.0400000006", Some(1_700_000_000_040_000_001)),
            ("0.9999999999", Some(1_000_000_000)),
            ("9999999999", None),
            ("-1", Some(-1_000_000_000)),
            ("", None),
            (".", None),
            ("1.2.3", None),
            ("inf", None),
            ("NaN", None),
            ("1e300", None),
        ] {
            assert_eq!(nanoseconds(text), expected, "{text:?}");
        }
    }

    #[test]
    fn debug_prints_seconds() {
        let text = |t: Time| format!("{t:?}");
        assert_eq!(text(Time::ZERO), "0s");
        assert_eq!(text(Time::from_millis(-1500)), "-1.5s");
        assert_eq!(text(scale(90_000).time(1)), "0.000011111s");
        assert_eq!(text(Timescale::SECONDS.time(1) - Time(1)), "0.999999999s");
        assert_eq!(text(Time::MAX), "Time::MAX");
    }
}
