//! Single-rate field interpolation and 2:3 field pairing. Work on
//! active bytes only, before vertical chroma resampling or scaling.
use crate::telecine::FieldAction;

/// The first field of a stored picture. Row zero belongs to Top.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum First {
    /// Use the even-indexed rows first, starting at row zero.
    Top,
    /// Use the odd-indexed rows first, starting at row one.
    Bottom,
}

/// Storage for the second field of one plane. Use a fresh instance per
/// plane and per seek. The owner validates pixel format and field order.
#[derive(Default)]
pub struct Plane {
    width: usize,
    retained: Vec<u8>,
}

impl Plane {
    /// A missing action means interpolate from the selected field. Otherwise
    /// follow the film cadence. Input must have one byte per component and
    /// an equal number of lines per field. Rows exclude any stride padding.
    pub fn process(
        &mut self,
        rows: &mut [&mut [u8]],
        first: First,
        action: Option<FieldAction>,
    ) -> bool {
        let height = rows.len();
        if !(2..=8192).contains(&height) || !height.is_multiple_of(2) {
            return false;
        }
        let width = rows[0].len();
        if width == 0
            || width > 4 * 8192
            || width * height > 4 * 4096 * 2304
            || rows.iter().any(|row| row.len() != width)
        {
            return false;
        }
        let second = usize::from(first == First::Top);
        match action {
            Some(FieldAction::Picture | FieldAction::Skip) => self.retained.is_empty(),
            Some(FieldAction::Retain) => {
                if !self.retained.is_empty()
                    || self
                        .retained
                        .try_reserve_exact(width * (height / 2))
                        .is_err()
                {
                    return false;
                }
                self.width = width;
                for line in rows.iter().skip(second).step_by(2) {
                    self.retained.extend_from_slice(line);
                }
                true
            }
            Some(FieldAction::Weave) => {
                if self.width != width || self.retained.len() != width * (height / 2) {
                    return false;
                }
                for (line, saved) in rows
                    .iter_mut()
                    .skip(second)
                    .step_by(2)
                    .zip(self.retained.chunks_exact(width))
                {
                    line.copy_from_slice(saved);
                }
                self.retained.clear();
                true
            }
            None => {
                for y in (second..height).step_by(2) {
                    let (above, rest) = rows.split_at_mut(y);
                    let (out, below) = rest.split_at_mut(1);
                    match (above.last(), below.first()) {
                        (Some(a), Some(b)) => {
                            for ((dst, &x), &z) in out[0].iter_mut().zip(a.iter()).zip(b.iter()) {
                                *dst = (u16::from(x) + u16::from(z)).div_ceil(2) as u8;
                            }
                        }
                        (Some(line), None) | (None, Some(line)) => out[0].copy_from_slice(line),
                        (None, None) => return false,
                    }
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_repeat_and_midpoints_round_up_without_overflow() {
        for (first, expected) in [
            (First::Top, [250, 253, 255, 255]),
            (First::Bottom, [4, 4, 5, 6]),
        ] {
            let mut rows = [[250, 42], [4, 42], [255, 42], [6, 42]];
            let mut active: Vec<_> = rows.iter_mut().map(|row| &mut row[..1]).collect();
            assert!(Plane::default().process(&mut active, first, None));
            assert_eq!(rows, expected.map(|n| [n, 42]));
        }
    }

    #[test]
    fn weave_requires_a_matching_unused_second_field() {
        for first in [First::Top, First::Bottom] {
            let mut plane = Plane::default();
            let weave = Some(FieldAction::Weave);
            let mut source = [[1u8; 2], [2; 2], [3; 2], [4; 2]];
            let mut rows: Vec<_> = source.iter_mut().map(|r| r.as_mut_slice()).collect();
            assert!(!plane.process(&mut rows, first, weave));
            assert!(plane.process(&mut rows, first, Some(FieldAction::Retain)));
            assert!(!plane.process(&mut rows[..2], first, weave));
            assert!(!plane.process(&mut rows[..3], first, weave));
            for row in &mut rows {
                row.fill(0);
            }
            assert!(plane.process(&mut rows, first, weave));
            assert!(!plane.process(&mut rows, first, weave));
            let expected = if first == First::Top {
                [0, 2, 0, 4]
            } else {
                [1, 0, 3, 0]
            };
            assert_eq!(source, expected.map(|n| [n; 2]));
        }
    }
}
