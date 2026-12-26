//! Map deliberate directional gestures and remote input in screen coordinates.
//! The caller owns focus, filters disabled controls and supplies visible rectangles.

/// Positive x points right. Positive y points down.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Decrease horizontal position.
    Left,
    /// Increase horizontal position.
    Right,
    /// Decrease vertical position.
    Up,
    /// Increase vertical position.
    Down,
}

impl Direction {
    /// Reject ambiguous diagonals, small movements and long presses.
    pub fn swipe(dx: f64, dy: f64, seconds: f64) -> Option<Self> {
        if !dx.is_finite() || !dy.is_finite() || !(0.0..=0.75).contains(&seconds) {
            return None;
        }
        let x = dx.abs();
        let y = dy.abs();
        if x >= 40. && x >= 1.5 * y {
            Some(if dx < 0. { Self::Left } else { Self::Right })
        } else if y >= 40. && y >= 1.5 * x {
            Some(if dy < 0. { Self::Up } else { Self::Down })
        } else {
            None
        }
    }

    /// Find a neighbor among 1–128 left/top/width/height rectangles.
    /// Favor overlapping rows or columns, then distance to the nearest
    /// edge with a penalty for sideways travel. Ties follow document order.
    pub fn neighbor(self, source: usize, rects: &[[f64; 4]]) -> Option<usize> {
        if rects.len() > 128 {
            return None;
        }
        let axes = |[x, y, w, h]: [f64; 4]| {
            if ![x, y, w, h].iter().all(|n| n.is_finite() && n.abs() < 1e8) || w <= 0. || h <= 0. {
                return None;
            }
            Some(match self {
                Self::Left => [-x - w, y, w, h],
                Self::Right => [x, y, w, h],
                Self::Up => [-y - h, x, h, w],
                Self::Down => [y, x, h, w],
            })
        };
        let [x, y, w, h] = axes(*rects.get(source)?)?;
        rects
            .iter()
            .enumerate()
            .filter_map(|(i, &rect)| {
                let [u, v, a, b] = axes(rect)?;
                if u + a / 2. <= x + w / 2. {
                    return None;
                }
                let outside = v >= y + h || y >= v + b;
                let gap = (u - (x + w)).max(0.);
                let offset = (v + b / 2.) - (y + h / 2.);
                Some((outside, gap * gap + 4. * offset * offset, i))
            })
            .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
            .map(|entry| entry.2)
    }
}

#[cfg(test)]
mod tests {
    use super::Direction::*;

    #[test]
    fn deliberate_swipes_only() {
        for (x, y, want) in [
            (40., 2., Right),
            (-60., 40., Left),
            (1., -40., Up),
            (0., 80., Down),
        ] {
            assert_eq!(super::Direction::swipe(x, y, 0.75), Some(want));
        }
        for (x, y, t) in [
            (10., 0., 0.1),
            (60., 50., 0.3),
            (80., 0., 0.8),
            (f64::INFINITY, 0., 0.1),
        ] {
            assert_eq!(super::Direction::swipe(x, y, t), None);
        }
    }

    #[test]
    fn directional_focus_skips_zero_area_and_prefers_the_same_row() {
        let grid = [
            [0., 0., 30., 20.],
            [40., 20., 30., 20.],
            [100., 0., 50., 20.],
            [40., 0., 0., 10.],
        ];
        assert_eq!(Right.neighbor(0, &grid), Some(2));
        assert_eq!(Left.neighbor(2, &grid), Some(0));
        assert_eq!(Down.neighbor(0, &grid), Some(1));
        assert_eq!(Up.neighbor(1, &grid), Some(0));
        assert_eq!(Left.neighbor(0, &grid), None);
        assert_eq!(Up.neighbor(4, &grid), None);
        assert_eq!(Right.neighbor(0, &[[0., 0., 10., 10.]; 129]), None);
    }
}
