//! The window of the synthesis filter: Table B.3.

/// The first half of the table, in steps of 1/65536. The other half mirrors it.
const HALF: [i32; 257] = [
    0, -1, -1, -1, -1, -1, -1, -2, -2, -2, -2, -3, -3, -4, -4, -5, //
    -5, -6, -7, -7, -8, -9, -10, -11, -13, -14, -16, -17, -19, -21, -24, -26, //
    -29, -31, -35, -38, -41, -45, -49, -53, -58, -63, -68, -73, -79, -85, -91, -97, //
    -104, -111, -117, -125, -132, -139, -147, -154, -161, -169, -176, -183, -190, -196, -202, -208,
    213, 218, 222, 225, 227, 228, 228, 227, 224, 221, 215, 208, 200, 189, 177, 163, //
    146, 127, 106, 83, 57, 29, -2, -36, -72, -111, -153, -197, -244, -294, -347, -401, //
    -459, -519, -581, -645, -711, -779, -848, -919, -991, -1064, -1137, -1210, -1283, -1356, -1428,
    -1498, -1567, -1634, -1698, -1759, -1817, -1870, -1919, -1962, -2001, -2032, -2057, -2075,
    -2085, -2087, -2080, -2063, //
    2037, 2000, 1952, 1893, 1822, 1739, 1644, 1535, 1414, 1280, 1131, 970, 794, 605, 402,
    185, //
    -45, -288, -545, -814, -1095, -1388, -1692, -2006, -2330, -2663, -3004, -3351, -3705, -4063,
    -4425, -4788, -5153, -5517, -5879, -6237, -6589, -6935, -7271, -7597, -7910, -8209, -8491,
    -8755, -8998, -9219, -9416, -9585, -9727, -9838, -9916, -9959, -9966, -9935, -9863, -9750,
    -9592, -9389, -9139, -8840, -8492, -8092, -7640, -7134, //
    6574, 5959, 5288, 4561, 3776, 2935, 2037, 1082, 70, -998, -2122, -3300, -4533, -5818, -7154,
    -8540, -9975, -11455, -12980, -14548, -16155, -17799, -19478, -21189, -22929, -24694, -26482,
    -28289, -30112, -31947, -33791, -35640, -37489, -39336, -41176, -43006, -44821, -46617, -48390,
    -50137, -51853, -53534, -55178, -56778, -58333, -59838, -61289, -62684, -64019, -65290, -66494,
    -67629, -68692, -69679, -70590, -71420, -72169, -72835, -73415, -73908, -74313, -74630, -74856,
    -74992, 75038,
];

/// A value of the table, in the same steps.
pub const fn at(place: usize) -> i32 {
    match place {
        0..=256 => HALF[place],
        // The sign changes every 64 values, and only there both halves agree in it.
        _ if place.is_multiple_of(64) => HALF[512 - place],
        _ => -HALF[512 - place],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table without its changes of sign: what a low-pass filter looks like.
    fn curve() -> Vec<f64> {
        let sign = |place: usize| {
            if (place / 64).is_multiple_of(2) {
                1.
            } else {
                -1.
            }
        };
        let value = |place| sign(place) * f64::from(at(place)) / 65536.;
        (0..512).map(value).collect()
    }

    #[test]
    fn the_window_is_the_printed_one() {
        for (place, printed) in [
            (0, 0.),
            (1, -0.000_015_259),
            (64, 0.003_250_122),
            (128, 0.031_082_153),
            (192, 0.100_311_279),
            (256, 1.144_989_014),
            (257, 1.144_287_109),
            (320, 0.100_311_279),
            (511, 0.000_015_259),
        ] {
            assert!(
                (f64::from(at(place)) / 65536. - printed).abs() < 1e-9,
                "{place}"
            );
        }
    }

    // A wrong digit would make a bend.
    #[test]
    fn the_window_is_smooth() {
        for (place, near) in curve().windows(4).enumerate() {
            let bend = near[3] - 3. * near[2] + 3. * near[1] - near[0];
            assert!(bend.abs() < 9. / 65536., "{place}: {bend}");
        }
    }

    // What a band loses, its neighbor has, so nothing of a sound gets lost.
    #[test]
    fn the_window_keeps_the_power_of_a_sound() {
        let curve = curve();
        for start in 0..32 {
            for shift in 0..4 {
                let products = (start..512 - 128 * shift).step_by(32);
                let sum: f64 = products.map(|n| curve[n] * curve[n + 128 * shift]).sum();
                let wanted = if shift == 0 { 2. } else { 0. };
                assert!((sum - wanted).abs() < 5e-5, "{start}, {shift}: {sum}");
            }
        }
    }
}
