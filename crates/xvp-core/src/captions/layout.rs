//! Collision policy for measured text boxes in picture coordinates.
use super::Direction;
use crate::order::within;

/// One measured cue, stack or region, in the same units as the visible picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CueBox {
    /// Left and top of the box relative to the visible picture.
    pub origin: [f64; 2],
    /// Width and height after shaping and wrapping.
    pub size: [f64; 2],
}

impl CueBox {
    fn overlap(self, other: Self) -> f64 {
        let length = |i: usize| {
            let end = (self.origin[i] + self.size[i]).min(other.origin[i] + other.size[i]);
            let depth = end - self.origin[i].max(other.origin[i]);
            // Fractional browser transforms can round the same edge in
            // opposite directions. A subpixel sliver must not reverse the
            // order of adjacent lines. Keep this independent of display units.
            if depth <= self.size[i].min(other.size[i]) / 1024. {
                0.
            } else {
                depth
            }
        };
        length(0) * length(1)
    }

    /// Keep earlier boxes fixed. Prefer the nearest open line in the writing
    /// direction, then try sliding along that line. If neither axis has room,
    /// minimize the covered area. Work depends on cue count, never pixel count.
    pub fn place(mut self, picture: [f64; 2], direction: Direction, occupied: &[Self]) -> Self {
        let limit = |i: usize| (picture[i] - self.size[i]).max(0.);
        for i in 0..2 {
            self.origin[i] = within(self.origin[i], 0., limit(i));
        }
        let covered = |candidate: Self| occupied.iter().map(|b| candidate.overlap(*b)).sum::<f64>();
        let mut best = self;
        let mut score = (covered(self), false, 0.);
        let block = usize::from(direction == Direction::Horizontal);
        for axis in [block, 1 - block] {
            if score.0 == 0. {
                break;
            }
            // The nearest free position must touch a blocker or picture edge.
            let mut try_at = |position: f64| {
                let mut candidate = self;
                let origin = within(position, 0., limit(axis));
                candidate.origin[axis] = origin;
                let cost = (
                    covered(candidate),
                    axis != block,
                    (origin - self.origin[axis]).abs(),
                );
                if cost < score {
                    score = cost;
                    best = candidate;
                }
            };
            for other in occupied {
                let before = other.origin[axis] - self.size[axis];
                let after = other.origin[axis] + other.size[axis];
                if direction == Direction::Left {
                    try_at(before);
                    try_at(after);
                } else {
                    try_at(after);
                    try_at(before);
                }
            }
            try_at(0.);
            try_at(limit(axis));
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::{CueBox, Direction::*};

    fn box_at(x: f64, y: f64) -> CueBox {
        CueBox {
            origin: [x, y],
            size: [40., 20.],
        }
    }

    #[test]
    fn preserve_clear_anchors_and_stack_away_from_edges() {
        let frame = [100., 100.];
        let first = box_at(5., 80.);
        let clear = box_at(50., 80.);
        assert_eq!(clear.place(frame, Horizontal, &[first]), clear);
        let next = box_at(6., 79.).place(frame, Horizontal, &[first]);
        assert_eq!(next, box_at(6., 60.));
        assert_eq!(
            box_at(9., 81.).place(frame, Horizontal, &[first, next]),
            box_at(9., 40.)
        );
    }

    #[test]
    fn adjacent_fractional_lines_do_not_swap_when_measured_independently() {
        let frame = [100., 100.];
        let above = box_at(5., 60.001);
        let last = box_at(5., 80.);
        assert_eq!(last.place(frame, Horizontal, &[above]), last);
        let collision = box_at(5., 60.25);
        assert_ne!(last.place(frame, Horizontal, &[collision]), last);
    }

    #[test]
    fn respect_vertical_progression_and_try_the_other_axis() {
        let frame = [140., 100.];
        let first = box_at(50., 20.);
        assert_eq!(first.place(frame, Left, &[first]), box_at(10., 20.));
        assert_eq!(first.place(frame, Right, &[first]), box_at(90., 20.));
        assert_eq!(
            first.place([140., 40.], Horizontal, &[first, box_at(50., 0.)]),
            box_at(90., 20.)
        );
    }

    #[test]
    fn crowded_layout_keeps_text_inside_and_minimizes_overlap() {
        let first = box_at(0., 0.);
        let next = first.place([40., 35.], Horizontal, &[first]);
        assert_eq!(next, box_at(0., 15.));
        assert_eq!(next.place([30., 10.], Horizontal, &[]), first);
    }
}
