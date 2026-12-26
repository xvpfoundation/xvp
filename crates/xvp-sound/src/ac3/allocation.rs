//! How finely each value of a block is stored: clause 6.2.
//!
//! The stream does not say it. The decoder works out from the exponents which
//! frequencies hide others, exactly as the encoder did, in steps of 1/128 of 6 dB.

use super::tables::{BANDS, GAIN, HEARING};
use crate::{Error, bits::Source};
use std::ops::Range;

/// How far loud frequencies hide the ones above them, for all channels of a block.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    slow_decay: i32,
    fast_decay: i32,
    slow_gain: i32,
    knee: i32,
    floor: i32,
}

impl Model {
    /// The one of a frame that has none: clause E.1.2.4.
    pub const USUAL: Self = Self::new(2, 1, 1, 2, 7);

    /// Tables 6.6 to 6.10.
    const fn new(slow: usize, fast: usize, gain: usize, knee: usize, floor: usize) -> Self {
        Self {
            slow_decay: [0x0f, 0x11, 0x13, 0x15][slow],
            fast_decay: [0x3f, 0x53, 0x67, 0x7b][fast],
            slow_gain: [0x540, 0x4d8, 0x478, 0x410][gain],
            knee: [0x000, 0x700, 0x900, 0xb00][knee],
            floor: [0x2f0, 0x2b0, 0x270, 0x230, 0x1f0, 0x170, 0x0f0, -0x800][floor],
        }
    }

    pub fn read(bits: &mut impl Source) -> Result<Self, Error> {
        let mut code = |count| Ok(bits.take(count)? as usize);
        Ok(Self::new(code(2)?, code(2)?, code(2)?, code(2)?, code(3)?))
    }
}

/// What the stream says about a single channel.
#[derive(Clone, Debug)]
pub struct Tuning {
    /// Table 6.11.
    pub fast_gain: i32,
    /// How far all values of the channel are above what the model suggests.
    pub offset: i32,
    /// How much louder a sound may hide in each band, counted from the first one of the
    /// track, if the frame says so.
    pub delta: Option<[i32; 50]>,
    /// Whether that counts now. A block can leave it out, and a later one can go
    /// back to it.
    pub uses_delta: bool,
    /// What the shared channel inherits from the frequencies below it.
    pub leak: Option<(i32, i32)>,
}

impl Tuning {
    /// What a stream uses that says nothing: clause 7.2.12.
    pub const USUAL_GAIN: i32 = 0x280;

    pub const fn new() -> Self {
        Self {
            fast_gain: Self::USUAL_GAIN,
            offset: 0,
            delta: None,
            uses_delta: false,
            leak: None,
        }
    }

    pub fn set_gain(&mut self, code: u32) {
        self.fast_gain = 0x80 * (code as i32 + 1);
    }

    pub fn set_offset(&mut self, coarse: i32, fine: i32) {
        self.offset = ((coarse - 15) * 16 + fine) * 4;
    }

    /// Read how much louder a sound may hide, for a track that starts at a frequency.
    ///
    /// The code in clause 6.2.2.6 counts the bands from zero. The decoders of Apple and
    /// FFmpeg count them from the first one of the track, so that is what works.
    pub fn read_delta(&mut self, bits: &mut impl Source, start: usize) -> Result<(), Error> {
        let mut delta = [0; 50];
        let count = 50 - band_of(start);
        let mut band = 0;
        for _ in 0..=bits.take(3)? {
            band += bits.valid(5, |skip| band + (skip as usize) < count)? as usize;
            let end = band + bits.valid(4, |length| band + length as usize <= count)? as usize;
            let code = bits.take(3)? as i32;
            delta[band..end].fill(128 * if code >= 4 { code - 3 } else { code - 4 });
            band = end;
        }
        self.delta = Some(delta);
        Ok(())
    }
}

/// Set the levels in a range of frequencies.
pub fn allocate(
    exponents: &[u8; 256],
    range: Range<usize>,
    (model, tuning, rate): (&Model, &Tuning, usize),
    table: &[u8; 64],
    levels: &mut [u8; 256],
) {
    let power = |at: usize| 3072 - (i32::from(exponents[at]) << 7);
    let first = band_of(range.start);
    let last = band_of(range.end - 1) + 1;
    let within = |band: usize| {
        range.start.max(usize::from(BANDS[band]))..range.end.min(usize::from(BANDS[band + 1]))
    };
    // The power of each band.
    let mut loud = [0; 51];
    for (band, loud) in loud.iter_mut().enumerate().take(last).skip(first) {
        *loud = within(band).map(power).reduce(add).unwrap_or(0);
    }
    let mask = mask(&loud, first..last, model, tuning);
    for band in first..last {
        let mut mask = mask[band];
        if loud[band] < model.knee {
            mask += (model.knee - loud[band]) >> 2;
        }
        mask = mask.max(i32::from(HEARING[rate][band]));
        if let Some(delta) = tuning.delta.filter(|_| tuning.uses_delta) {
            mask += delta[band - first];
        }
        mask = ((mask - tuning.offset - model.floor).max(0) & 0x1fe0) + model.floor;
        for at in within(band) {
            levels[at] = table[((power(at) - mask) >> 5).clamp(0, 63) as usize];
        }
    }
}

fn band_of(at: usize) -> usize {
    BANDS.partition_point(|&start| usize::from(start) <= at) - 1
}

/// The logarithm of the sum of two powers: clause 6.2.2.3.
fn add(a: i32, b: i32) -> i32 {
    a.max(b) + i32::from(GAIN[((a - b).abs() >> 1).min(255) as usize])
}

/// What the sound of a block hides in each band: clause 6.2.2.4.
fn mask(loud: &[i32; 51], bands: Range<usize>, model: &Model, tuning: &Tuning) -> [i32; 50] {
    let mut mask = [0; 50];
    // How much less the lowest frequencies hide.
    let mut low = 0;
    let (mut fast, mut slow) = tuning.leak.unwrap_or_default();
    let mut next = bands.start;
    // The channel for low effects ends after seven bands, with none to compare to.
    let ends = |band: usize| bands.end == 7 && band == 6;
    if bands.start == 0 {
        // At first each band hides only itself, until they get louder.
        while next < 7 {
            if !ends(next) {
                low = lower(low, loud[next], loud[next + 1], next);
            }
            fast = loud[next] - tuning.fast_gain;
            slow = loud[next] - model.slow_gain;
            mask[next] = fast - low;
            next += 1;
            if next > 2 && !ends(next - 1) && loud[next - 1] <= loud[next] {
                break;
            }
        }
    }
    for band in next..bands.end {
        if bands.start == 0 && band < 22 {
            if !ends(band) {
                low = lower(low, loud[band], loud[band + 1], band);
            }
        } else {
            low = 0;
        }
        fast = (fast - model.fast_decay).max(loud[band] - tuning.fast_gain);
        slow = (slow - model.slow_decay).max(loud[band] - model.slow_gain);
        mask[band] = (fast - low).max(slow);
    }
    mask
}

fn lower(low: i32, here: i32, above: i32, band: usize) -> i32 {
    if band >= 20 {
        (low - 128).max(0)
    } else if here + 256 == above {
        if band < 7 { 384 } else { 320 }
    } else if here > above {
        (low - 64).max(0)
    } else {
        low
    }
}
