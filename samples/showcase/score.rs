//! Offline stereo synthesis for Night Signal. The score uses 20 bars of 4/4 at 80 BPM.
//! Calls, water and physical sounds also form the alternate, score-free mix.
use std::f32::consts::TAU;
use std::fs::File;
use std::io::{self, BufWriter, Write};

const RATE: usize = 48_000;
const BEAT: f32 = 60.0 / 80.0;
const BAR: f32 = 4.0 * BEAT;
const SECONDS: f32 = 20.0 * BAR;
const LENGTH: usize = (SECONDS * RATE as f32) as usize;
type Frame = [f32; 2];

struct Mix(Vec<Frame>);

fn pitch(midi: i32) -> f32 {
    440.0 * 2.0_f32.powf((midi - 69) as f32 / 12.0)
}

fn ramp(t: f32, seconds: f32) -> f32 {
    let x = (t / seconds).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f32 / (u32::MAX as f32 * 0.5) - 1.0
    }
}

impl Mix {
    fn silent() -> Self {
        Self(vec![[0.0; 2]; LENGTH])
    }

    fn add(&mut self, start: f32, duration: f32, pan: f32, mut sample: impl FnMut(f32) -> f32) {
        let gains = [(1.0 - pan).sqrt(), (1.0 + pan).sqrt()];
        let first = (start * RATE as f32).round() as usize;
        let count = (duration * RATE as f32).round() as usize;
        for (i, frame) in self.0[first..].iter_mut().take(count).enumerate() {
            let time = i as f32 / RATE as f32;
            let value = sample(time) * ramp(duration - time, 0.06);
            frame[0] += value * gains[0];
            frame[1] += value * gains[1];
        }
    }

    fn bell(&mut self, at: f32, note: i32, pan: f32, gain: f32) {
        let hz = pitch(note);
        self.add(at, 4.0, pan, |t| {
            let phase = TAU * hz * t;
            let body = phase.sin() + 0.26 * (phase * 1.003).sin();
            // The first flexural modes of a free bronze tube are inharmonic.
            // A soft mallet rolls off the bright upper modes rapidly.
            let strike = (phase * 2.756).sin() * 0.19
                + (phase * 5.404).sin() * 0.056
                + (phase * 0.5).sin() * 0.32;
            gain * ramp(t, 0.008) * (body * (-1.69 * t).exp() + strike * (-6.2 * t).exp())
        });
    }

    // A little downward catch before the pitch settles is Mum's signature.
    // Integrate instantaneous frequency so the scoop never resets the phase.
    fn whistle(&mut self, at: f32, note: i32, length: f32, pan: f32, gain: f32) {
        let hz = pitch(note);
        let mut rng = Noise((at * 1711.) as u32);
        let (mut phase, mut air) = (0.0, 0.0);
        self.add(at, length, pan, |t| {
            let vibrato = 0.009 * ramp(t, 0.22) * (t * 32.).sin();
            let catch =
                if note == 78 { 0.047 } else { 0.006 } * (-((t - 0.39) / 0.061).powi(2)).exp();
            let slide = 0.099 * (-t * 32.).exp() + 0.038 * ramp(t - length + 0.18, 0.18);
            air += 0.38 * (rng.next() - air);
            phase += TAU * hz * (1. + vibrato - slide - catch + 0.0014 * air) / RATE as f32;
            phase %= TAU;
            let breath = ramp(t, 0.065) * ramp(length - t, 0.19);
            gain * breath
                * (0.79 + 0.21 * (-t * 5.).exp())
                * (phase.sin()
                    + 0.103 * (2. * phase).sin()
                    + 0.029 * (3. * phase).sin()
                    + 0.054 * air)
        });
    }

    fn strings(&mut self, at: f32, duration: f32, note: i32, pan: f32, gain: f32) {
        let hz = pitch(note);
        for (i, ratio) in [0.9962, 1.0003, 1.0041].into_iter().enumerate() {
            let offset = i as f32;
            let skew = 2.8 * offset + pan * 5.2 + hz;
            self.add(
                at + 0.013 * offset,
                duration,
                pan * 0.68 + 0.27 * (offset - 1.),
                |t| {
                    let v = (0.11 + 0.00029 * hz) * (t * (28.2 + offset * 2.7) + skew).sin();
                    let p = TAU * hz * ratio * t + skew + v + 0.39 * (t * 3.1 + skew).sin();
                    let swell = ramp(t, 0.64 + offset * 0.11) * ramp(duration - t, 1.19);
                    let bow = 0.86 + 0.12 * (t * 2. + skew).cos();
                    let body = p.sin() + 0.47 * (2. * p).sin() + 0.218 * (3. * p + 0.6).sin();
                    let rosin =
                        0.135 * (4. * p).sin() + 0.093 * (5. * p).sin() + 0.056 * (7. * p).sin();
                    gain * swell * bow * (body + rosin * bow * swell)
                },
            );
        }
    }

    // Slightly stretched piano strings, a felt attack and a longer soundboard tail.
    fn piano(&mut self, at: f32, note: i32, pan: f32, gain: f32) {
        let hz = pitch(note);
        let mut rng = Noise(note as u32 + 615);
        let mut hammer = 0.;
        self.add(at, 3.8, pan, |t| {
            let p = TAU * t * hz;
            hammer += 0.163 * (rng.next() - hammer);
            let sustain = (-t * (0.84 + 0.0013 * hz)).exp();
            let unison = p.sin() + 0.57 * (p * 1.00147).sin();
            let belly =
                0.62 * (2.0006 * p).sin() + 0.26 * (3.0021 * p).sin() + 0.11 * (4.005 * p).sin();
            let strike = 0.11 * (5.011 * p).sin() + 0.086 * (6.021 * p).sin() + 0.22 * hammer;
            gain * ramp(t, 0.006)
                * sustain
                * (unison + belly * (-1.42 * t).exp() + strike * (-17. * t).exp())
        });
    }

    fn flutter(&mut self, at: f32, pan: f32, gain: f32) {
        let mut rng = Noise(8721 + (at * RATE as f32) as u32);
        let (mut air, mut bass) = (0., 0.);
        self.add(at, 0.33, pan, |t| {
            air += 0.127 * (rng.next() - air);
            bass += 0.021 * (air - bass);
            gain * ramp(t, 0.065) * (-t * 11.).exp() * (air + 2.7 * bass)
        });
    }

    fn beat(&mut self, at: f32, gain: f32) {
        self.add(at, 0.61, 0.0, |t| {
            let phase = TAU * (47.0 * t + 2.7 * (1.0 - (-36.0 * t).exp()));
            gain * ramp(t, 0.002) * (-8.2 * t).exp() * phase.sin()
        });
    }

    // Four mutually coupled delay lines with a low-pass loss at each reflection.
    fn reverb(&mut self, wet: f32) {
        let mut lines = [2039, 2663, 3011, 3527].map(|size| vec![0.0; size]);
        let mut low = [0.0; 4];
        for (i, frame) in self.0.iter_mut().enumerate() {
            let [l, r] = *frame;
            let sum = low.iter().sum::<f32>() * 0.5;
            for (j, delay) in lines.iter_mut().enumerate() {
                let k = i % delay.len();
                let next = low[j] + 0.28 * (delay[k] - low[j]);
                delay[k] = [l, r, -r, l][j] + 0.79 * (sum - low[j]);
                low[j] = next;
            }
            frame[0] += wet * (low[0] + low[1]);
            frame[1] += wet * (low[3] - low[2]);
        }
    }

    fn write(&self, path: &str) -> io::Result<()> {
        let mut out = BufWriter::new(File::create(path)?);
        for (i, frame) in self.0.iter().enumerate() {
            let t = i as f32 / RATE as f32;
            let gain = ramp(t, 0.055) * ramp(SECONDS - t, BAR);
            for sample in frame {
                out.write_all(&(gain * sample).to_le_bytes())?;
            }
        }
        out.flush()
    }
}

fn lighthouse() -> Mix {
    let mut scene = Mix::silent();
    // The melody changes hands. In the memory Mum sings it alone.
    for (offset, note, length) in [(0., 74, 0.52), (BEAT, 81, 0.62), (3. * BEAT, 78, 0.91)] {
        scene.whistle(3. + offset - 0.052, note, length, 0.28, 0.115);
    }
    scene.whistle(5.58, 86, 0.26, -0.36, 0.048);
    // Gear teeth pass the escapement every 4.5 film frames.
    let mut gear = Noise(395);
    for tooth in 0..35 {
        let at = 12. + 0.1875 * tooth as f32;
        let velocity = 0.009 + 0.003 * gear.next();
        let pan = 0.14 - 0.008 * tooth as f32;
        scene.add(at, 0.097, pan, |t| {
            velocity
                * ramp(t, 0.001)
                * (-73. * t).exp()
                * (gear.next() + 0.73 * (TAU * 714. * t).sin() + 0.59 * (TAU * 197. * t).sin())
        });
    }
    for (at, pan) in [
        (15., -0.39),
        (15.75, -0.31),
        (17.25, -0.19),
        (27., -0.39),
        (27.75, -0.31),
    ] {
        scene.add(at, 0.16, pan, |t| {
            0.047
                * ramp(t, 0.002)
                * (-36. * t).exp()
                * ((TAU * 183. * t).sin() + 0.26 * (TAU * 491. * t).sin())
        });
    }
    for at in [15., 27.] {
        scene.bell(at, 74, -0.39, 0.143);
        scene.bell(at + BEAT, 81, -0.31, 0.119);
    }
    scene.bell(17.25, 78, -0.19, 0.156);
    // The third bell and the first turquoise frame both land at 31.500 s.
    scene.bell(31.5, 78, 0.49, 0.139);
    scene.whistle(31.505, 78, 1.21, 0.52, 0.108);

    for beat in 0..5 {
        scene.bell(
            36. + beat as f32 * 1.5,
            [74, 81, 78, 86, 81][beat],
            (beat as f32 * 2.7).sin() * 0.64,
            0.054,
        );
    }
    // A duet on the rail. The chick catches the second note and Mum resolves it.
    scene.whistle(44.948, 74, 0.51, 0.29, 0.106);
    scene.whistle(45.689, 81, 0.55, -0.28, 0.094);
    scene.whistle(46.62, 86, 0.23, -0.29, 0.054);
    scene.whistle(47.19, 78, 0.88, 0.21, 0.11);
    for at in [6.43, 44.96, 45.26, 48.55] {
        let pan = if at == 44.96 { 0.4 } else { -0.21 };
        scene.flutter(at - 0.079, pan, 0.067);
        scene.add(at, 0.27, pan, |t| {
            0.078
                * ramp(t, 0.002)
                * (-36. * t).exp()
                * ((TAU * 164. * t).sin() + 0.38 * (TAU * 417. * t).sin())
        });
    }
    for i in 0..8 {
        scene.flutter(
            42.15 + i as f32 * TAU / 17.,
            0.78 - i as f32 * 0.054,
            0.054 + i as f32 * 0.019,
        );
    }
    // Bubbles from the chimney rise in pitch as the light goes out.
    let mut random = Noise(1078);
    for i in 0..19 {
        let hz = 590. + 356. * random.next();
        let pan = 0.27 + 0.18 * random.next();
        scene.add(
            7.54 + i as f32 * 0.22 + 0.09 * random.next(),
            0.18,
            pan,
            |t| 0.022 * ramp(t, 0.006) * (-33. * t).exp() * (TAU * hz * t * (1. + t * 1.2)).sin(),
        );
    }
    scene.reverb(0.156);
    for side in [-0.74, 0.74] {
        let mut rng = Noise(if side < 0.0 { 253 } else { 5577 });
        let (mut air, mut shore, mut roll) = (0.0, 0.0, 0.0);
        scene.add(0.0, SECONDS, side, |t| {
            let white = rng.next();
            air += 0.24 * (white - air);
            shore += 0.025 * (white - shore);
            roll += 0.005 * (shore - roll);
            let wave = 0.5 + 0.5 * (1.14 * t + side * 0.4 + 0.42 * (2.5 * t).sin()).cos();
            let dip = ramp(t - 7.25, 0.39) * ramp(12.26 - t, 0.57);
            let hush = ramp(t - 28.04, 0.94) * ramp(33.27 - t, 1.51);
            let swell = 0.79 * (-((t - 35.84) * 2.1).powi(2)).exp()
                + 0.48 * (-((t - 7.39) * 3.1).powi(2)).exp();
            let level = (0.23 + 0.51 * wave + swell) * (1. - 0.87 * hush);
            level
                * ((0.012 * air + 0.086 * shore) * (1. - 0.97 * dip) + (0.183 + dip * 0.44) * roll)
        });
    }
    scene
}

fn score() -> Mix {
    let mut music = Mix::silent();
    // One harmony per bar. The rest after the two-note call
    // leaves the answering bell exposed before the full ensemble returns.
    let chords = [
        [38, 57, 61, 64, 66],
        [38, 54, 57, 62, 69],
        [35, 54, 57, 62, 66],
        [31, 50, 57, 59, 66],
        [38, 54, 57, 64, 69],
        [38, 57, 61, 66, 69],
        [33, 52, 57, 61, 64],
        [35, 54, 57, 62, 66],
        [31, 50, 57, 59, 66],
        [38, 54, 57, 62, 66],
        [0; 5],
        [33, 52, 57, 61, 64],
        [35, 54, 57, 62, 66],
        [31, 50, 57, 59, 66],
        [38, 54, 57, 64, 69],
        [33, 52, 57, 61, 64],
        [35, 54, 57, 62, 66],
        [31, 50, 57, 59, 66],
        [38, 54, 57, 61, 64],
        [38, 54, 57, 62, 69],
    ];
    for (bar, chord) in chords.into_iter().enumerate() {
        if chord[0] == 0 {
            continue;
        }
        let at = bar as f32 * BAR;
        let gain = match bar {
            0..=1 => 0.39,
            2..=3 => 0.65,
            4..=7 => 0.79,
            8 => 0.93,
            9 => 0.26,
            11 => 0.88,
            12..=14 => 1.11,
            15 => 0.61,
            16..=17 => 0.84,
            _ => 0.49,
        };
        let duration = if bar == 9 { 1.75 } else { BAR + 1.24 };
        for (i, note) in chord.into_iter().enumerate() {
            let pan = [0.0, -0.52, 0.38, -0.16, 0.58][i];
            music.strings(
                at,
                duration,
                note,
                pan,
                gain * if i == 0 { 0.034 } else { 0.018 },
            );
        }
        if bar != 9 {
            music.piano(at, chord[0] + 12, -0.21, 0.079);
            music.piano(at + 0.022, chord[2], 0.13, 0.047);
        }
        if (4..9).contains(&bar) || (11..15).contains(&bar) {
            let pattern = if bar % 2 == 0 {
                [1, 2, 3, 4, 3, 2, 4, 3]
            } else {
                [1, 3, 2, 4, 3, 4, 2, 3]
            };
            for (i, key) in pattern.into_iter().enumerate() {
                let offset = i as f32 * BEAT / 2.0 + [0., 0.012, -0.005, 0.007][i % 4];
                let velocity = [0.041, 0.016, 0.027, 0.019][i % 4];
                music.piano(
                    at + offset,
                    chord[key] + 12,
                    (i as f32).sin() * 0.47,
                    gain * velocity,
                );
            }
        }
        if (12..15).contains(&bar) {
            music.beat(at, gain * 0.145);
            music.beat(at + 2.5 * BEAT, gain * 0.079);
            music.piano(at, chord[0], 0., gain * 0.091);
        }
    }
    // The response climbs out of the low register, then leaves space for the duet.
    for (beat, note) in [
        (0., 62),
        (1.54, 69),
        (2.5, 66),
        (8., 69),
        (9.48, 66),
        (10., 62),
        (12., 59),
        (14.5, 62),
        (15., 64),
        (16., 66),
        (18., 69),
        (24., 76),
        (26.5, 73),
        (28., 71),
        (30.5, 69),
        (32., 66),
        (34., 62),
        (44., 64),
        (45.5, 69),
        (46., 71),
        (47., 73),
        (48., 74),
        (49.5, 78),
        (50., 81),
        (51., 83),
        (52., 83),
        (54.5, 81),
        (55., 79),
        (56., 78),
        (58., 76),
        (59., 74),
        (64., 74),
        (65.5, 69),
        (67., 66),
        (68., 62),
        (71., 59),
        (72., 62),
        (73., 69),
        (75., 66),
        (76., 62),
        (76.04, 69),
        (76.09, 74),
    ] {
        music.piano(
            beat * BEAT,
            note,
            0.09,
            if beat >= 76. { 0.035 } else { 0.061 },
        );
    }
    for (beat, note) in [(72., 74), (73., 81), (75., 78)] {
        music.whistle(
            beat * BEAT,
            note,
            if note == 78 { 1.16 } else { 0.64 },
            0.13,
            0.073,
        );
    }
    for (beat, note, len) in [
        (44., 69, 2.),
        (46., 73, 2.),
        (48., 74, 3.),
        (51., 78, 1.5),
        (52., 79, 3.),
        (55., 81, 2.),
        (56., 78, 2.5),
        (58., 76, 1.5),
        (59., 74, 3.),
        (64., 66, 3.7),
        (67., 64, 1.7),
        (68., 62, 4.2),
    ] {
        music.strings(beat * BEAT - 0.33, len * BEAT + 0.96, note, -0.19, 0.027);
    }
    music.reverb(0.149);
    music
}

fn main() -> io::Result<()> {
    let mut scene = lighthouse();
    scene.write("coast.f32")?;
    for (frame, music) in scene.0.iter_mut().zip(score().0) {
        for channel in 0..2 {
            frame[channel] = (1.41 * (frame[channel] + music[channel])).tanh();
        }
    }
    scene.write("mix.f32")
}
