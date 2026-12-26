//! The kind of Microsoft, which guesses each sample from the two before it.

use super::sound;

/// The weights that every file is said to have, for the newer sample and for the older one.
const USUAL: [[i32; 2]; 7] = [
    [256, 0],
    [512, -256],
    [0, 0],
    [192, 64],
    [240, 0],
    [460, -208],
    [392, -232],
];

/// What a number does to the step, times 256.
const GROW: [i32; 16] = [
    230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
];

/// Read the weights from what the header of a file has for this codec: the samples of a
/// block, how many pairs there are, and those.
pub(super) fn weights(config: &[u8]) -> Vec<[i32; 2]> {
    let halves = config.as_chunks::<2>().0;
    let count = halves
        .get(1)
        .map_or(0, |count| u16::from_le_bytes(*count).into());
    let pairs = halves.get(2..).unwrap_or_default().as_chunks::<2>().0;
    match pairs.get(..count) {
        Some(pairs) if count > 0 => {
            let number = |half| i16::from_le_bytes(half).into();
            pairs.iter().map(|pair| pair.map(number)).collect()
        }
        _ => USUAL.to_vec(),
    }
}

/// Where a channel is.
#[derive(Clone, Copy, Default)]
struct Voice {
    weights: [i32; 2],
    step: i32,
    newer: i32,
    older: i32,
}

impl Voice {
    /// The next sample. Only the lowest four bits count.
    #[inline(always)]
    fn next(&mut self, code: u8) -> i32 {
        // Weights from a damaged file can be too large for 32 bits.
        let [newer, older] = self.weights.map(i64::from);
        let sum = i64::from(self.newer) * newer + i64::from(self.older) * older;
        // Rounded down, as Apple has it. FFmpeg rounds towards zero.
        let guess = (sum >> 8) as i32;
        let far = i32::from((code << 4).cast_signed() >> 4);
        let sample = (guess + far * self.step).clamp(-32768, 32767);
        let step = (self.step * GROW[usize::from(code & 15)]) >> 8;
        // More than that would not fit the next time.
        self.step = step.clamp(16, i32::MAX / 768);
        (self.older, self.newer) = (self.newer, sample);
        sample
    }
}

/// Decode a block for one or two channels. Its header has first the numbers of the weights,
/// then all steps, all newer samples, and all older ones.
pub(super) fn block(data: &[u8], channels: usize, weights: &[[i32; 2]]) -> Option<Vec<Vec<f32>>> {
    let (picked, rest) = data.split_at_checked(channels)?;
    let (head, data) = rest.split_at_checked(6 * channels)?;
    let half = |at: usize| {
        let half = head.as_chunks::<2>().0.get(at)?;
        Some(i32::from(i16::from_le_bytes(*half)))
    };
    let mut voices = [Voice::default(); 2];
    let mut out = Vec::with_capacity(channels);
    for (at, (voice, picked)) in voices.iter_mut().zip(picked).enumerate() {
        *voice = Voice {
            weights: *weights.get(usize::from(*picked))?,
            step: half(at)?,
            newer: half(channels + at)?,
            older: half(2 * channels + at)?,
        };
        let mut samples = Vec::with_capacity(2 + 2 * data.len() / channels);
        samples.extend([voice.older, voice.newer].map(sound));
        out.push(samples);
    }
    // The upper half of a byte comes first, and two channels share each one.
    let [first, second] = &mut voices;
    match &mut out[..] {
        [one] => {
            one.extend(
                data.iter()
                    .flat_map(|byte| [byte >> 4, *byte].map(|code| sound(first.next(code)))),
            );
        }
        [left, right] => {
            left.extend(data.iter().map(|byte| sound(first.next(byte >> 4))));
            right.extend(data.iter().map(|byte| sound(second.next(*byte))));
        }
        _ => return None,
    }
    Some(out)
}
