//! Which speaker each channel belongs to, and a mix for players that know only the
//! usual layouts.
//!
//! Browsers mix mono, stereo, quadraphonic sound and 5.1 for the speakers of a
//! device. Of any other layout they drop the channels that the device has no speaker
//! for. On two speakers that takes the center away, and the dialogue with it.

use std::f32::consts::FRAC_1_SQRT_2 as HALF;

/// The places of the channels, as one bit each. The channels come in the order of
/// the bits, which is the one that WAV files and FFmpeg use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Speakers(u64);

const LEFT: u32 = 0;
const RIGHT: u32 = 1;
const CENTER: u32 = 2;
const LOW: u32 = 3;
const BACK_LEFT: u32 = 4;
const BACK_RIGHT: u32 = 5;
const SIDE_LEFT: u32 = 9;
const SIDE_RIGHT: u32 = 10;

const STEREO: u64 = 0b11;
const BACK: u64 = 0b11 << BACK_LEFT;
const SIDES: u64 = 0b11 << SIDE_LEFT;
const LEFT_RIGHT_CENTER: u64 = 0b111;
const FRONT: u64 = 0b1111;
const BACK_CENTER: u64 = 1 << 8;

/// The channels of 5.1, in order.
const SURROUND: [u32; 6] = [LEFT, RIGHT, CENTER, LOW, SIDE_LEFT, SIDE_RIGHT];

/// Where the sound of a place goes, and how loud. A place between two speakers
/// shares its power among them.
const fn shares(place: u32) -> &'static [(u32, f32)] {
    match place {
        LEFT => &[(LEFT, 1.)],
        RIGHT => &[(RIGHT, 1.)],
        CENTER => &[(CENTER, 1.)],
        // The second one is for low sound too.
        LOW | 35 => &[(LOW, 1.)],
        // At the sides, at the back, and at the sides again but aimed at the listener.
        SIDE_LEFT | BACK_LEFT | 33 => &[(SIDE_LEFT, 1.)],
        SIDE_RIGHT | BACK_RIGHT | 34 => &[(SIDE_RIGHT, 1.)],
        // Between the center and the front speakers.
        6 => &[(LEFT, HALF), (CENTER, HALF)],
        7 => &[(RIGHT, HALF), (CENTER, HALF)],
        // Between the front speakers and the sides.
        31 => &[(LEFT, HALF), (SIDE_LEFT, HALF)],
        32 => &[(RIGHT, HALF), (SIDE_RIGHT, HALF)],
        // The center of the back, of the top, and of the top at the back.
        8 | 11 | 16 => &[(SIDE_LEFT, HALF), (SIDE_RIGHT, HALF)],
        // The rest of the top: at the front, at the back and at the sides.
        12 => &[(LEFT, HALF)],
        13 => &[(CENTER, HALF)],
        14 => &[(RIGHT, HALF)],
        15 | 36 => &[(SIDE_LEFT, HALF)],
        17 | 37 => &[(SIDE_RIGHT, HALF)],
        // A stereo mix that somebody made before.
        29 => &[(LEFT, 1.)],
        30 => &[(RIGHT, 1.)],
        _ => &[],
    }
}

impl Speakers {
    /// The places that a file states. None if it does not state one for each channel.
    pub fn stated(places: u64, channels: usize) -> Option<Self> {
        (channels > 0 && places.count_ones() as usize == channels).then_some(Self(places))
    }

    /// Where a codec puts so many channels if nobody says otherwise.
    pub fn usual(codec: &str, channels: usize) -> Option<Self> {
        Some(Self(match channels {
            1 => 1 << CENTER,
            2 => STEREO,
            3 => LEFT_RIGHT_CENTER,
            4 if codec == "aac" => LEFT_RIGHT_CENTER | BACK_CENTER,
            4 => STEREO | BACK,
            5 => LEFT_RIGHT_CENTER | BACK,
            6 => FRONT | BACK,
            7 => FRONT | BACK_CENTER | SIDES,
            8 => FRONT | BACK | SIDES,
            _ => return None,
        }))
    }

    /// The places, as one bit each.
    pub const fn places(self) -> u64 {
        self.0
    }

    /// Whether browsers mix these channels for the speakers of the device.
    fn is_usual(self) -> bool {
        const FOUR: [u64; 2] = [STEREO | BACK, STEREO | SIDES];
        const SIX: [u64; 2] = [FRONT | BACK, FRONT | SIDES];
        self.0.count_ones() == 1
            || self.0 == STEREO
            || FOUR.contains(&self.0)
            || SIX.contains(&self.0)
    }

    /// Mix samples, one channel after the other, to 5.1. None if browsers can play them
    /// as they are.
    pub fn mix(self, samples: &[f32]) -> Option<Vec<f32>> {
        let length = samples.len() / self.0.count_ones() as usize;
        if self.is_usual() || length == 0 {
            return None;
        }
        // Speakers at the back share the sides with those that are there already.
        let has = |places: u64| self.0 & places != 0;
        let crowded = has(SIDES) && has(BACK | 0b11 << 33);
        let mut out = vec![0.; SURROUND.len() * length];
        let places = (0..u64::BITS).filter(|place| self.0 >> place & 1 == 1);
        for (place, channel) in places.zip(samples.chunks_exact(length)) {
            for &(to, share) in shares(place) {
                let moved = crowded && share == 1. && to >= SIDE_LEFT;
                let gain = if moved { HALF } else { share };
                let at = SURROUND.iter().position(|&place| place == to);
                let at = at.expect("every share goes to one of the six");
                for (out, sample) in out[at * length..][..length].iter_mut().zip(channel) {
                    *out += gain * sample;
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What comes out if the first channel is as loud as 1, the next as 2, then 4.
    fn mixed(places: u64) -> Option<Vec<f32>> {
        let channels = places.count_ones();
        let samples: Vec<_> = (0..channels).flat_map(|i| [0., (1 << i) as f32]).collect();
        let out = Speakers::stated(places, channels as usize)?.mix(&samples)?;
        assert_eq!(out.len(), 12);
        assert!(out.iter().step_by(2).all(|&sample| sample == 0.));
        Some(out.into_iter().skip(1).step_by(2).collect())
    }

    fn usual(codec: &str, channels: usize) -> u64 {
        Speakers::usual(codec, channels).unwrap().0
    }

    #[test]
    fn browsers_get_usual_layouts_as_they_are() {
        for channels in [1, 2, 4, 6] {
            assert_eq!(mixed(usual("flac", channels)), None, "{channels}");
        }
        assert_eq!(mixed(FRONT | SIDES), None);
        assert_eq!(mixed(1 << LEFT), None);
    }

    #[test]
    fn nothing_gets_lost_in_other_layouts() {
        let of = |codec, channels| mixed(usual(codec, channels)).unwrap();
        assert_eq!(of("flac", 3), [1., 2., 4., 0., 0., 0.]);
        assert_eq!(of("aac", 4), [1., 2., 4., 0., 8. * HALF, 8. * HALF]);
        assert_eq!(of("flac", 5), [1., 2., 4., 0., 8., 16.]);
        let sides = [32. + 16. * HALF, 64. + 16. * HALF];
        assert_eq!(of("flac", 7), [1., 2., 4., 8., sides[0], sides[1]]);
        let sides = [16. * HALF + 64. * HALF, 32. * HALF + 128. * HALF];
        assert_eq!(of("flac", 8), [1., 2., 4., 8., sides[0], sides[1]]);
    }

    #[test]
    fn a_place_keeps_its_power() {
        let known = (0..18).chain(29..38);
        for place in known {
            // The top sounds softer from below, unless two speakers share it.
            let power: f32 = shares(place).iter().map(|(_, gain)| gain * gain).sum();
            let top = matches!(place, 12..=15 | 17 | 36 | 37);
            let wanted = if top { 0.5 } else { 1. };
            assert!((power - wanted).abs() < 1e-6, "{place}");
        }
    }

    #[test]
    fn places_have_to_match_the_channels() {
        assert_eq!(Speakers::stated(0, 0), None);
        assert_eq!(Speakers::stated(0, 2), None);
        assert_eq!(Speakers::stated(0b111, 2), None);
        assert_eq!(Speakers::usual("flac", 9), None);
        let none = Speakers::stated(0b111, 3).unwrap().mix(&[]);
        assert_eq!(none, None);
    }
}
