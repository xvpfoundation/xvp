//! Stable sorting by one number.
//!
//! The standard sort is compiled again for every element type. Sorting the
//! keys alone needs it once, and moves large elements only to their final
//! place. Most lists here arrive in order and cost a single pass.

use crate::time::Time;

/// A key that orders like `f64::total_cmp`.
pub fn rank(value: f64) -> u64 {
    let bits = value.to_bits();
    // Negative numbers order backwards by their bits, below the others.
    bits ^ ((bits.cast_signed() >> 63).cast_unsigned() | 1 << 63)
}

/// A key that orders like the number, which can be negative.
pub fn signed(value: i64) -> u64 {
    value.cast_unsigned() ^ 1 << 63
}

/// A key that orders like the time.
pub fn moment(time: Time) -> u64 {
    signed(time.units())
}

/// Limit a number to an interval. The standard `clamp` panics with a message
/// that prints both bounds, which alone adds 20 KB of float printing to the web
/// build. An empty interval gives its end.
pub fn within(value: f64, start: f64, end: f64) -> f64 {
    value.max(start).min(end)
}

/// Sort by a key. Elements with equal keys keep their order.
pub fn sort_by_key<T>(items: &mut [T], key: impl Fn(&T) -> u64) {
    if items.is_sorted_by_key(&key) {
        return;
    }
    let keys = items.iter().map(key).zip(0_usize..).collect();
    let mut places = places(keys);
    for at in 0..items.len() {
        while places[at] != at {
            let place = places[at];
            items.swap(at, place);
            places.swap(at, place);
        }
    }
}

/// Where each element belongs.
fn places(mut keys: Vec<(u64, usize)>) -> Vec<usize> {
    keys.sort_unstable();
    let mut places = vec![0; keys.len()];
    for (place, (_, from)) in keys.into_iter().enumerate() {
        places[from] = place;
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_rank_like_their_total_order() {
        let mut values = [
            f64::NEG_INFINITY,
            -2.5,
            -f64::MIN_POSITIVE,
            -0.,
            0.,
            1e-9,
            3.,
            f64::INFINITY,
            f64::NAN,
        ];
        assert!(values.is_sorted_by_key(|v| rank(*v)));
        values.reverse();
        sort_by_key(&mut values, |v| rank(*v));
        assert!(values.is_sorted_by(|a, b| a.total_cmp(b).is_le()));
    }

    #[test]
    fn times_rank_from_the_past_to_the_future() {
        let mut units = [i64::MIN, -705_600_000, -1, 0, 1, 705_600_000, i64::MAX];
        assert!(units.is_sorted_by_key(|v| signed(*v)));
        units.reverse();
        let mut times = units.map(Time::from_units);
        sort_by_key(&mut times, |v| moment(*v));
        assert!(times.is_sorted());
    }

    #[test]
    fn limits_numbers_without_a_panic() {
        assert_eq!([-1., 2., 9.].map(|n| within(n, 0., 5.)), [0., 2., 5.]);
        assert_eq!(within(1., 5., 0.), 0.);
    }

    #[test]
    fn sorts_like_the_standard_stable_sort() {
        let mut seed = 3_u32;
        for len in 0..120 {
            let mut items: Vec<_> = (0..len)
                .map(|at| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    (u64::from(seed >> 16 & 31), at.to_string())
                })
                .collect();
            let mut expected = items.clone();
            expected.sort_by_key(|v| v.0);
            sort_by_key(&mut items, |v| v.0);
            assert_eq!(items, expected);
        }
    }
}
