//! Guessing a sample from those before it, with weights that learn from every miss.

/// This many weights stand for none at all: each sample is guessed to be the one before it.
pub(super) const REPEAT: usize = 31;

/// Turn differences into samples of so many bits. The weight of the newest sample comes
/// first.
pub(super) fn undo(weights: &[i16], shift: u32, bits: u32, out: &mut [i32]) {
    let free = 32 - bits;
    let order = weights.len();
    match order {
        0 => return,
        REPEAT => return repeat(free, out),
        _ => {}
    }
    // The first ones have too few samples before them for more than that.
    let first = out.len().min(order + 1);
    repeat(free, out.get_mut(..first).unwrap_or_default());
    // From here on, the one of the oldest sample comes first, as in the samples.
    let mut all = [0; REPEAT];
    let all = all.get_mut(..order).unwrap_or_default();
    for (to, from) in all.iter_mut().rev().zip(weights) {
        *to = *from;
    }
    // A compiler makes the most of loops with a length that it knows. These are the ones that
    // encoders use.
    if let Ok(four) = <&mut [i16; 4]>::try_from(&mut *all) {
        learn(four, shift, free, out);
    } else if let Ok(six) = <&mut [i16; 6]>::try_from(&mut *all) {
        learn(six, shift, free, out);
    } else if let Ok(eight) = <&mut [i16; 8]>::try_from(&mut *all) {
        learn(eight, shift, free, out);
    } else {
        learn(all, shift, free, out);
    }
}

/// The sample before is the guess.
fn repeat(free: u32, out: &mut [i32]) {
    let mut out = out.iter_mut();
    let Some(mut last) = out.next().map(|first| *first) else {
        return;
    };
    for out in out {
        last = last.wrapping_add(*out) << free >> free;
        *out = last;
    }
}

/// The guess is the sample right before all others that count, and how each of these differs
/// from it, times its weight. After a miss, each weight moves by one towards what would have
/// been closer, the one of the oldest sample first, until that makes up for the miss.
#[inline(always)]
fn learn<W: AsMut<[i16]> + ?Sized>(weights: &mut W, shift: u32, free: u32, out: &mut [i32]) {
    let weights = weights.as_mut();
    let order = weights.len();
    let half = if shift > 0 { 1 << (shift - 1) } else { 0 };
    for at in order + 1..out.len() {
        let (before, rest) = out.split_at_mut(at);
        let (Some((base, before)), Some(out)) = (
            before.get(at - order - 1..).and_then(<[i32]>::split_first),
            rest.first_mut(),
        ) else {
            return;
        };
        let pairs = before.iter().zip(&*weights);
        let products = pairs.map(|(a, b)| a.wrapping_sub(*base).wrapping_mul((*b).into()));
        let sum = products.fold(half, i32::wrapping_add) >> shift;
        let mut miss = *out;
        *out = miss.wrapping_add(*base).wrapping_add(sum) << free >> free;
        let sign = miss.signum();
        if sign == 0 {
            continue;
        }
        for (place, (sample, weight)) in (1..).zip(before.iter().zip(&mut *weights)) {
            let far = sample.wrapping_sub(*base);
            *weight = weight.wrapping_add((sign * far.signum()) as i16);
            let part = far.wrapping_abs().wrapping_mul(sign) >> shift;
            miss = miss.wrapping_sub(part.wrapping_mul(place));
            if miss.wrapping_mul(sign) <= 0 {
                break;
            }
        }
    }
}
