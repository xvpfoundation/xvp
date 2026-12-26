//! The kind of the IMA, whose steps come from a table.

use super::sound;

/// The sizes of a step.
const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const LAST: usize = STEPS.len() - 1;

/// For each step, and then for each number of four bits: how far away the next sample is.
const MOVES: [[i32; 16]; STEPS.len()] = {
    let mut moves = [[0; 16]; STEPS.len()];
    let mut at = 0;
    while at < 16 * STEPS.len() {
        let (step, code) = (STEPS[at / 16], at % 16);
        // The lowest three bits stand for a half, a quarter and an eighth of twice the step,
        // and each part is rounded down on its own.
        let mut size = step >> 3;
        let mut bit = 0;
        while bit < 3 {
            if code & (4 >> bit) > 0 {
                size += step >> bit;
            }
            bit += 1;
        }
        moves[at / 16][code] = if code < 8 { size } else { -size };
        at += 1;
    }
    moves
};

/// Where a channel is.
#[derive(Clone, Copy)]
pub(super) struct Voice {
    sample: i32,
    /// The number of its step.
    step: usize,
}

impl Voice {
    /// The next sample. Only the lowest four bits count.
    #[inline(always)]
    fn next(&mut self, code: u8) -> i32 {
        let code = usize::from(code & 15);
        let moves = &MOVES[self.step.min(LAST)];
        self.sample = (self.sample + moves[code]).clamp(-32768, 32767);
        // Four small numbers lead to the step before, and the others to one further on.
        let (small, up) = (code & 7 < 4, 2 * (code & 3) + 2);
        self.step = if small {
            self.step.saturating_sub(1)
        } else {
            (self.step + up).min(LAST)
        };
        self.sample
    }

    /// The two samples of a byte. The lower half comes first.
    #[inline(always)]
    fn two(&mut self, byte: u8) -> [f32; 2] {
        [byte, byte >> 4].map(|code| sound(self.next(code)))
    }
}

/// Decode a block of a WAV file. Each channel has a header with its first sample and the
/// number of its step, and then they take turns with four bytes.
pub(super) fn block(data: &[u8], channels: usize) -> Option<Vec<Vec<f32>>> {
    let (heads, data) = data.split_at_checked(4 * channels)?;
    let heads = heads.as_chunks::<4>().0.iter().enumerate();
    let channel = |(at, &[low, high, step, _]): (usize, &[u8; 4])| {
        let sample = i16::from_le_bytes([low, high]).into();
        let step = usize::from(step);
        let mut voice = (step <= LAST).then_some(Voice { sample, step })?;
        let mut out = Vec::with_capacity(1 + 2 * data.len() / channels);
        out.push(sound(sample));
        for turn in data.chunks_exact(4 * channels) {
            let bytes = turn.as_chunks::<4>().0.get(at)?;
            out.extend(bytes.iter().flat_map(|byte| voice.two(*byte)));
        }
        Some(out)
    };
    heads.map(channel).collect()
}

/// Decode packets of QuickTime, with 34 bytes for each channel. The first two of them say
/// where it should be by now, but the last seven bits of the sample are not there.
pub(super) fn packets(data: &[u8], voices: &mut [Option<Voice>]) -> Option<Vec<Vec<f32>>> {
    const SIZE: usize = 34;
    let (parts, []) = data.as_chunks::<SIZE>() else {
        return None;
    };
    if parts.is_empty() || !parts.len().is_multiple_of(voices.len()) {
        return None;
    }
    let count = voices.len();
    let channel = |(at, last): (usize, &mut Option<Voice>)| {
        let mut out = Vec::with_capacity(64 * parts.len() / count);
        for part in parts.iter().skip(at).step_by(count) {
            let (&head, bytes) = part.split_first_chunk()?;
            let head = i16::from_be_bytes(head);
            let step = usize::from(head as u16 & 127);
            let sample = i32::from(head) & !127;
            // Going on from the exact sample is better, if that can be the one that is meant.
            let same = last.filter(|last| last.step == step && (last.sample - sample).abs() < 128);
            let mut voice = same.or((step <= LAST).then_some(Voice { sample, step }))?;
            out.extend(bytes.iter().flat_map(|byte| voice.two(*byte)));
            *last = Some(voice);
        }
        Some(out)
    };
    voices.iter_mut().enumerate().map(channel).collect()
}
