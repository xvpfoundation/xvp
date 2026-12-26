use super::*;
use xvp_core::time::Timescale;

const SHAPE: Shape = Shape {
    rate: Timescale::new(48_000).unwrap(),
    channels: 2,
    speakers: 0,
    depth: Depth::Float,
};

fn bytes(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|sample| sample.to_ne_bytes())
        .collect()
}

fn samples(bytes: &[u8]) -> Vec<f32> {
    let samples = bytes.as_chunks::<4>().0.iter();
    samples.map(|sample| f32::from_ne_bytes(*sample)).collect()
}

/// Half a second of a tone on the left, and nothing on the right.
fn tone(hertz: f64) -> Vec<u8> {
    let frames = (0..24_000).map(|frame| (TAU * hertz * f64::from(frame) / 48_000.).sin() as f32);
    bytes(
        &frames
            .flat_map(|sample| [sample / 2., 0.])
            .collect::<Vec<_>>(),
    )
}

/// What a device hears that takes at most so many bytes at once.
fn play(equalizer: &mut Equalizer, sound: &[u8], mut takes: impl FnMut() -> usize) -> Vec<u8> {
    let mut heard = Vec::new();
    while heard.len() < sound.len() {
        let before = heard.len();
        let took = equalizer.write(&sound[before..], |memory, part| {
            let part = &memory[part];
            let took = takes().min(part.len());
            heard.extend_from_slice(&part[..took]);
            Some(took)
        });
        assert_eq!(took, Some(heard.len() - before));
    }
    heard
}

/// How much louder a tone is after the first half, in decibels. Nothing may get to the right.
fn gain(equalizer: &mut Equalizer, hertz: f64) -> f64 {
    let heard = samples(&play(equalizer, &tone(hertz), || usize::MAX));
    let half = heard[24_000..].as_chunks::<2>().0;
    assert!(half.iter().all(|[_, right]| *right == 0.));
    let power = half.iter().map(|[left, _]| f64::from(*left).powi(2));
    // The power of the tone itself is 1/8.
    10. * (power.sum::<f64>() / half.len() as f64 * 8.).log10()
}

#[test]
fn a_band_is_as_loud_as_somebody_wants_it() {
    for (band, center) in CENTERS.into_iter().enumerate() {
        for wanted in [-12., -4.5, 0., 6.] {
            let mut gains = [0.; 10];
            gains[band] = wanted;
            let mut equalizer = Equalizer::new(SHAPE, gains);
            // Nothing gets louder than it was, so everything else gets quieter.
            let expected = f64::from(wanted.min(0.));
            let heard = gain(&mut equalizer, center);
            assert!(
                (heard - expected).abs() < 0.1,
                "{center} Hz: {heard} for {wanted}"
            );
            let other = CENTERS[(band + 5) % 10];
            let quieter = gain(&mut equalizer, other);
            let expected = f64::from(-wanted.max(0.));
            assert!((quieter - expected).abs() < 0.3, "{other} Hz: {quieter}");
        }
    }
}

#[test]
fn the_loudest_sound_stays_in_its_limits() {
    for center in CENTERS {
        let mut equalizer = Equalizer::new(SHAPE, [12.; 10]);
        assert!(gain(&mut equalizer, center) < 0.1);
    }
}

#[test]
fn a_band_above_the_sound_does_nothing() {
    let mut gains = [0.; 10];
    gains[9] = 12.;
    let rate = Timescale::new(32_000).unwrap();
    assert!(Equalizer::new(Shape { rate, ..SHAPE }, gains).is_idle());
}

#[test]
fn a_device_can_take_as_little_as_it_wants() {
    let (sound, gains) = (tone(440.), [3., -3., 6., 0., 0., 1., 2., -12., 0.5, 9.]);
    let whole = play(&mut Equalizer::new(SHAPE, gains), &sound, || usize::MAX);
    let mut number = 7_u32;
    let some = || {
        number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (number >> 16) as usize % 3000 / SHAPE.frame() * SHAPE.frame()
    };
    assert!(play(&mut Equalizer::new(SHAPE, gains), &sound, some) == whole);
}

#[test]
fn what_a_device_did_not_take_leaves_nothing_behind() {
    let (sound, other) = (tone(440.), tone(1000.));
    let mut equalizer = Equalizer::new(SHAPE, [6.; 10]);
    let mut heard = Vec::new();
    // It is busy, then it takes a little, and each time it gets something else after that.
    for takes in [0, 8, 0, 4000] {
        let took = equalizer.write(&other, |memory, part| {
            heard.extend_from_slice(&memory[part][..takes]);
            Some(takes)
        });
        assert_eq!(took, Some(takes));
    }
    heard.extend(play(&mut equalizer, &sound, || usize::MAX));
    let whole = [&other[..8], &other[..4000], &sound].concat();
    let expected = play(&mut Equalizer::new(SHAPE, [6.; 10]), &whole, || usize::MAX);
    assert!(heard == expected);
}

#[test]
fn a_change_does_not_click_and_ends() {
    let sound = tone(1000.);
    let mut equalizer = Equalizer::new(SHAPE, [0.; 10]);
    assert!(equalizer.is_idle());
    let step = |bytes: &[u8]| {
        let samples = samples(bytes);
        let left = samples.as_chunks::<2>().0;
        let steps = left.windows(2).map(|pair| (pair[1][0] - pair[0][0]).abs());
        steps.fold(0., f32::max)
    };
    let usual = step(&sound);
    let mut heard = Vec::new();
    for gains in [[-12.; 10], [0.; 10]] {
        equalizer.set(gains);
        assert!(!equalizer.is_idle());
        heard.extend(play(&mut equalizer, &sound, || usize::MAX));
    }
    assert!(step(&heard) <= usual * 1.05, "{} {usual}", step(&heard));
    // Then nobody needs it any more.
    assert!(equalizer.is_idle());
    assert!(heard.ends_with(&sound[sound.len() / 2..]));
}

#[test]
fn whole_numbers_sound_the_same() {
    let shape = Shape {
        depth: Depth::Short,
        ..SHAPE
    };
    let gains = [0., 0., 3., 0., -12., 6., 0., 0., 0., 0.];
    let sound = tone(1000.);
    let whole = samples(&sound).into_iter();
    let whole: Vec<_> = whole.map(|sample| (sample * 32768.) as i16).collect();
    let whole = whole
        .into_iter()
        .flat_map(i16::to_ne_bytes)
        .collect::<Vec<_>>();
    let heard = play(&mut Equalizer::new(shape, gains), &whole, || usize::MAX);
    let expected = play(&mut Equalizer::new(SHAPE, gains), &sound, || usize::MAX);
    let pairs = heard.as_chunks::<2>().0.iter().zip(samples(&expected));
    for (heard, expected) in pairs {
        let heard = f32::from(i16::from_ne_bytes(*heard));
        assert!((heard - expected * 32768.).abs() < 4.);
    }
}
