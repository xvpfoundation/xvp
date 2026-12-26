//! Guessing a sample from those before it: sections 9.2.5 and 9.2.6.

use super::number::Number;

/// The most samples that a guess can look back at.
pub(super) const MOST: usize = 32;

/// The weights of the usual guesses, the one of the newest sample first. Each goes on with a
/// curve through so many samples.
pub(super) const USUAL: [&[i32]; 5] = [&[], &[1], &[2, -1], &[3, -3, 1], &[4, -6, 4, -1]];

/// Turn differences into samples with one of the usual guesses. The first samples are there.
pub(super) fn usual<N: Number>(order: usize, out: &mut [N]) {
    match order {
        0 => {}
        1 => sum_up::<1, N>(out),
        2 => sum_up::<2, N>(out),
        3 => sum_up::<3, N>(out),
        _ => sum_up::<4, N>(out),
    }
}

/// What a usual guess of some order leaves is the difference of differences and so on, so
/// many times. Summing them up as often needs no weights.
fn sum_up<const ORDER: usize, N: Number>(out: &mut [N]) {
    let Some((first, rest)) = out.split_first_chunk_mut::<ORDER>() else {
        return;
    };
    // The last sample, its difference to the one before, the difference of that and so on.
    let mut sums = [N::default(); ORDER];
    let mut row = *first;
    for (level, sum) in sums.iter_mut().enumerate() {
        *sum = row[ORDER - 1];
        for at in (level + 1..ORDER).rev() {
            row[at] = row[at].less(row[at - 1]);
        }
    }
    for out in rest {
        let mut next = *out;
        for sum in sums.iter_mut().rev() {
            *sum = sum.add(next);
            next = *sum;
        }
        *out = next;
    }
}

/// Turn differences into samples with weights that the stream chose, the one of the newest
/// sample first. The sum of all products loses its lowest bits.
pub(super) fn weighed<N: Number>(weights: &[i32], shift: u32, depth: u32, out: &mut [N]) {
    // The loudest samples with the least fitting signs give the largest sum on the way.
    let total: u64 = weights.iter().map(|w| u64::from(w.unsigned_abs())).sum();
    if depth <= 32 && total << (depth - 1) <= i32::MAX as u64 {
        padded::<i32, N>(weights, shift, out);
    } else {
        padded::<i64, N>(weights, shift, out);
    }
}

/// A compiler makes the most of loops with a length that it knows. Weights of zero fill the
/// others up, so a few lengths are enough.
fn padded<S: Number, N: Number>(weights: &[i32], shift: u32, out: &mut [N]) {
    match weights.len() {
        0..=4 => sum_products::<4, S, N>(weights, shift, out),
        5..=8 => sum_products::<8, S, N>(weights, shift, out),
        9..=12 => sum_products::<12, S, N>(weights, shift, out),
        13..=16 => sum_products::<16, S, N>(weights, shift, out),
        _ => sum_products::<MOST, S, N>(weights, shift, out),
    }
}

fn sum_products<const LEN: usize, S: Number, N: Number>(
    weights: &[i32],
    shift: u32,
    out: &mut [N],
) {
    // Here, the one of the oldest sample comes first, as in the samples.
    let mut all = [0; LEN];
    for (to, from) in all.iter_mut().rev().zip(weights) {
        *to = *from;
    }
    let one = |out: &mut [N], at: usize| {
        let (before, rest) = out.split_at_mut(at);
        let pairs = before.iter().rev().zip(all.iter().rev());
        let sum = pairs.fold(S::default(), |sum, (a, b)| {
            sum.add(S::keep(a.wide()).times(*b))
        });
        if let Some(out) = rest.first_mut() {
            *out = out.add(N::keep(sum.wide() >> shift));
        }
    };
    let len = out.len();
    // Near the start, there are fewer samples than weights.
    let start = len.min(LEN);
    (weights.len()..start).for_each(|at| one(out, at));
    let fours = (len - start) / 4;
    let &[third, second, first] = all.last_chunk().unwrap_or(&[0; 3]);
    for at in 0..fours {
        let (before, rest) = out.split_at_mut(start + 4 * at);
        let (Some(before), Some(four)) = (before.last_chunk::<LEN>(), rest.first_chunk_mut::<4>())
        else {
            return;
        };
        // All that four samples need from those before them comes at once.
        let mut sums = [S::default(); 4];
        for (samples, weight) in before.windows(4).zip(&all) {
            for (sum, sample) in sums.iter_mut().zip(samples) {
                *sum = sum.add(S::keep(sample.wide()).times(*weight));
            }
        }
        // Then each of them needs up to three that are only known now.
        let newest = before.last_chunk::<3>().copied().unwrap_or_default();
        let mut last = newest.map(|sample| S::keep(sample.wide()));
        for (out, sum) in four.iter_mut().zip(sums) {
            let [c, b, a] = last;
            let sum = sum
                .add(a.times(first))
                .add(b.times(second))
                .add(c.times(third));
            *out = out.add(N::keep(sum.wide() >> shift));
            last = [b, a, S::keep(out.wide())];
        }
    }
    (start + 4 * fours..len).for_each(|at| one(out, at));
}
