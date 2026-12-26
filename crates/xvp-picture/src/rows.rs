//! Rows of samples, as MPEG-2 and MPEG-4 take them from another picture.

/// Samples next to each other, as a processor takes them in one step. `DOWN` says where halves
/// go.
pub(crate) trait Row: Copy {
    /// Those from a place on. Whoever asks has made sure that they are there.
    fn load(from: &[u8], at: usize) -> Self;

    fn store(self, to: &mut [u8]);

    fn middle<const DOWN: bool>(self, other: Self) -> Self;

    fn middle_of_four<const DOWN: bool>(all: [Self; 4]) -> Self;

    /// What lies halfway between the fourth and the fifth of eight neighbors: clause 7.6.2.2
    /// of MPEG-4.
    fn halfway<const DOWN: bool>(near: [Self; 8]) -> Self;
}

impl Row for [u8; 16] {
    #[inline(always)]
    fn load(from: &[u8], at: usize) -> Self {
        let samples = from.get(at..).and_then(|from| from.first_chunk());
        samples.copied().unwrap_or_default()
    }

    #[inline(always)]
    fn store(self, to: &mut [u8]) {
        if let Some(to) = to.first_chunk_mut() {
            *to = self;
        }
    }

    // In this form it stays within a byte, and processors have an instruction for it.
    #[inline(always)]
    fn middle<const DOWN: bool>(self, other: Self) -> Self {
        std::array::from_fn(|i| {
            let (a, b) = (self[i], other[i]);
            if DOWN {
                (a & b) + ((a ^ b) >> 1)
            } else {
                (a | b) - ((a ^ b) >> 1)
            }
        })
    }

    #[inline(always)]
    fn middle_of_four<const DOWN: bool>([a, b, c, d]: [Self; 4]) -> Self {
        let round = if DOWN { 1 } else { 2 };
        let mut middle = [0; 16];
        for i in 0..16 {
            let sum = u16::from(a[i]) + u16::from(b[i]) + u16::from(c[i]) + u16::from(d[i]);
            middle[i] = ((sum + round) >> 2) as u8;
        }
        middle
    }

    #[inline(always)]
    fn halfway<const DOWN: bool>(near: [Self; 8]) -> Self {
        let mut halfway = [0; 16];
        for i in 0..16 {
            let pair = |a: usize, b: usize| i16::from(near[a][i]) + i16::from(near[b][i]);
            let sum = 20 * pair(3, 4) + 3 * pair(1, 6) - 6 * pair(2, 5) - pair(0, 7);
            halfway[i] = ((sum + 16 - i16::from(DOWN)) >> 5).clamp(0, 255) as u8;
        }
        halfway
    }
}

/// The same byte eight times.
const fn eight(byte: u8) -> u64 {
    u64::from_ne_bytes([byte; 8])
}

/// The same number in each of four places of 16 bits.
const fn four(number: u16) -> u64 {
    number as u64 * 0x0001_0001_0001_0001
}

/// Eight samples in one number. No sum of two goes beyond its byte.
impl Row for u64 {
    #[inline(always)]
    fn load(from: &[u8], at: usize) -> Self {
        let samples = from.get(at..).and_then(|from| from.first_chunk());
        samples.map_or(0, |samples| Self::from_ne_bytes(*samples))
    }

    #[inline(always)]
    fn store(self, to: &mut [u8]) {
        if let Some(to) = to.first_chunk_mut() {
            *to = self.to_ne_bytes();
        }
    }

    #[inline(always)]
    fn middle<const DOWN: bool>(self, other: Self) -> Self {
        let half = ((self ^ other) & eight(0xfe)) >> 1;
        if DOWN {
            (self & other) + half
        } else {
            (self | other) - half
        }
    }

    #[inline(always)]
    fn middle_of_four<const DOWN: bool>(all: [Self; 4]) -> Self {
        // The two lowest bits of each byte have a sum of their own.
        let high = all.map(|row| (row & eight(0xfc)) >> 2);
        let low = all.map(|row| row & eight(3));
        let round = eight(if DOWN { 1 } else { 2 });
        let carried = low[0] + low[1] + low[2] + low[3] + round;
        high[0] + high[1] + high[2] + high[3] + ((carried >> 2) & eight(3))
    }

    #[inline(always)]
    fn halfway<const DOWN: bool>([a, b, c, d, e, f, g, h]: [Self; 8]) -> Self {
        // Every other sample, with room for 16 bits.
        let part = |shift: u32| {
            let pair = |a: u64, b: u64| (a >> shift & four(255)) + (b >> shift & four(255));
            // The result can be below zero. With 128 more it never is.
            let round = four(128 * 32 + 16 - DOWN as u16);
            let sum = round + 20 * pair(d, e) + 3 * pair(b, g) - 6 * pair(c, f) - pair(a, h);
            // Take them away again. The highest bit stays where that leaves something.
            let result = (sum >> 5 & four(0x07ff)) + four(0x8000 - 128);
            let result = result & ((result >> 15 & four(1)) * 0x7fff);
            let over = (result + four(0x8000 - 256)) >> 15 & four(1);
            (result | (over * 255)) & four(255)
        };
        part(0) | part(8) << 8
    }
}

/// Where to put a block, and how.
pub(crate) struct Target<'a> {
    pub samples: &'a mut [u8],
    /// Samples from one line to the next.
    pub stride: usize,
    /// 8 or 16.
    pub width: usize,
    pub height: usize,
    /// Whether to mix them half and half with those that are there.
    pub mix: bool,
}

/// Take a block, or what is halfway to the samples on the right, below, or both. Those have to
/// be there, too. `DOWN` says where halves go.
#[inline(always)]
pub(crate) fn take<const DOWN: bool>(
    from: &[u8],
    stride: usize,
    between: (bool, bool),
    to: Target,
) {
    if to.width == 16 {
        choose::<[u8; 16], 16, 17, DOWN>(from, stride, between, to);
    } else {
        choose::<u64, 8, 9, DOWN>(from, stride, between, to);
    }
}

/// The same for blocks that are one row of `W` samples wide. `MORE` is one sample more.
#[inline(always)]
fn choose<R: Row, const W: usize, const MORE: usize, const DOWN: bool>(
    from: &[u8],
    stride: usize,
    between: (bool, bool),
    to: Target,
) {
    // Each way has a loop of its own, so that nothing is asked for every line. Without
    // anything between, nothing rounds.
    let take = match (between, to.mix) {
        ((false, false), false) => rows::<R, W, false, false, false, false>,
        ((false, false), true) => rows::<R, W, false, false, false, true>,
        ((false, true), false) => rows::<R, W, false, true, DOWN, false>,
        ((false, true), true) => rows::<R, W, false, true, DOWN, true>,
        ((true, false), false) => rows::<R, MORE, true, false, DOWN, false>,
        ((true, false), true) => rows::<R, MORE, true, false, DOWN, true>,
        ((true, true), false) => rows::<R, MORE, true, true, DOWN, false>,
        ((true, true), true) => rows::<R, MORE, true, true, DOWN, true>,
    };
    take(from, stride, to);
}

/// So many rows, or the middle of them and what is to the right, below, or both. `N` is how
/// many samples of a line that takes, and `MIX` is that of the [`Target`].
#[inline(never)]
fn rows<
    R: Row,
    const N: usize,
    const RIGHT: bool,
    const BELOW: bool,
    const DOWN: bool,
    const MIX: bool,
>(
    mut from: &[u8],
    stride: usize,
    to: Target,
) {
    let mut to_go = to.samples;
    for _ in 0..to.height {
        // Pieces of a known size need no more checks.
        let Some(line) = from.first_chunk::<N>() else {
            return;
        };
        from = from.get(stride..).unwrap_or_default();
        let below = if BELOW { from.first_chunk() } else { None }.unwrap_or(line);
        let taken = match (RIGHT, BELOW) {
            (false, false) => R::load(line, 0),
            (true, false) => R::load(line, 0).middle::<DOWN>(R::load(line, 1)),
            (false, true) => R::load(line, 0).middle::<DOWN>(R::load(below, 0)),
            (true, true) => R::middle_of_four::<DOWN>([
                R::load(line, 0),
                R::load(line, 1),
                R::load(below, 0),
                R::load(below, 1),
            ]),
        };
        let taken = if MIX {
            R::load(to_go, 0).middle::<false>(taken)
        } else {
            taken
        };
        taken.store(to_go);
        to_go = to_go.get_mut(to.stride..).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples<R: Row>(row: R) -> [u8; 16] {
        let mut samples = [0; 16];
        row.store(&mut samples);
        samples
    }

    /// Compare rows of `W` samples with one sample after the other.
    fn check<R: Row, const W: usize, const DOWN: bool>() {
        let mut state = 1_u64;
        // Samples that look random, and often are as dark or as bright as they can be.
        let mut random = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005) + 1;
            let value = state >> 40;
            match value % 4 {
                0 => 0,
                1 => 255,
                _ => (value >> 8) as u8,
            }
        };
        for _ in 0..10_000 {
            let all: [[u8; 16]; 8] = std::array::from_fn(|_| std::array::from_fn(|_| random()));
            let rows = all.map(|samples| R::load(&samples, 0));
            let two = samples(rows[0].middle::<DOWN>(rows[1]));
            let four = samples(R::middle_of_four::<DOWN>([
                rows[0], rows[1], rows[2], rows[3],
            ]));
            let filtered = samples(R::halfway::<DOWN>(rows));
            let less = i32::from(DOWN);
            for i in 0..W {
                let v: [i32; 8] = all.map(|samples| samples[i].into());
                assert_eq!(i32::from(two[i]), (v[0] + v[1] + 1 - less) >> 1);
                let sum = v[0] + v[1] + v[2] + v[3];
                assert_eq!(i32::from(four[i]), (sum + 2 - less) >> 2);
                let sum = 20 * (v[3] + v[4]) - 6 * (v[2] + v[5]) + 3 * (v[1] + v[6]);
                let expected = (sum - (v[0] + v[7]) + 16 - less) >> 5;
                assert_eq!(i32::from(filtered[i]), expected.clamp(0, 255), "{v:?}");
            }
        }
    }

    #[test]
    fn many_at_once_are_like_one_after_the_other() {
        check::<u64, 8, false>();
        check::<u64, 8, true>();
        check::<[u8; 16], 16, false>();
        check::<[u8; 16], 16, true>();
    }

    /// The middle of two and of four rows, whose samples are all the same.
    fn middles<R: Row, const DOWN: bool>(all: [u8; 4]) -> (u8, u8) {
        let rows = all.map(|sample| R::load(&[sample; 16], 0));
        (
            samples(rows[0].middle::<DOWN>(rows[1]))[0],
            samples(R::middle_of_four::<DOWN>(rows))[0],
        )
    }

    #[test]
    fn halves_go_where_they_should() {
        let edges = [0, 1, 2, 3, 127, 128, 252, 253, 254, 255];
        let both = |at: usize| (edges[at % 10], edges[at / 10 % 10]);
        for at in 0..10_000 {
            let ((a, b), (c, d)) = (both(at), both(at / 100));
            let sum = u16::from(a) + u16::from(b);
            let four = sum + u16::from(c) + u16::from(d);
            let up = (((sum + 1) >> 1) as u8, ((four + 2) >> 2) as u8);
            assert_eq!(middles::<u64, false>([a, b, c, d]), up);
            assert_eq!(middles::<[u8; 16], false>([a, b, c, d]), up);
            let down = ((sum >> 1) as u8, ((four + 1) >> 2) as u8);
            assert_eq!(middles::<u64, true>([a, b, c, d]), down);
            assert_eq!(middles::<[u8; 16], true>([a, b, c, d]), down);
        }
    }
}
