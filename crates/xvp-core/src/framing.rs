//! How a viewer enlarges a picture and moves it, on every platform.

/// How a viewer enlarged a picture. The offsets are those of
/// [`viewport`](crate::display::viewport).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    /// How many times larger than the whole picture.
    pub zoom: f64,
    /// How far it is moved to the right, from -1 to 1.
    pub x: f64,
    /// The same downward.
    pub y: f64,
}

impl Framing {
    /// The whole picture.
    pub const WHOLE: Self = Self {
        zoom: 1.,
        x: 0.,
        y: 0.,
    };

    /// Enlarge around a point, which stays below the fingers, and then move by a distance.
    /// Points and distances are shares of the viewport from its middle, and down is positive.
    /// `picture` is the share of the viewport that the whole picture covers without zoom, so
    /// that nobody moves it into the bars beside it.
    pub fn change(self, zoom: f64, point: [f64; 2], by: [f64; 2], picture: [f64; 2]) -> Self {
        let zoom = if zoom.is_finite() {
            zoom.clamp(1., 8.)
        } else {
            self.zoom
        };
        let travel = (zoom - 1.) * 0.5;
        let offset = |pan: f64, axis: usize| {
            let old = pan * (self.zoom - 1.) * 0.5;
            let new = point[axis] - (point[axis] - old) / self.zoom * zoom + by[axis];
            let room = ((picture[axis].min(1.) * zoom - 1.) * 0.5).max(0.);
            if travel > 1e-9 && new.is_finite() {
                (new.clamp(-room, room) / travel).clamp(-1., 1.)
            } else {
                0.
            }
        };
        Self {
            zoom,
            x: offset(self.x, 0),
            y: offset(self.y, 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [f64; 2] = [1., 1.];
    const NONE: [f64; 2] = [0., 0.];

    /// Where a point of the picture is on the screen.
    fn place(framing: Framing, point: f64, pan: f64) -> f64 {
        point * framing.zoom + pan * (framing.zoom - 1.) * 0.5
    }

    #[test]
    fn the_point_below_the_fingers_stays() {
        let mut framing = Framing::WHOLE;
        let fingers = [0.3, -0.2];
        for zoom in [1.2, 1.7, 2.6, 4.] {
            framing = framing.change(zoom, fingers, NONE, ALL);
            assert!((place(framing, 0.3, framing.x) - 0.3).abs() < 1e-9);
            assert!((place(framing, -0.2, framing.y) + 0.2).abs() < 1e-9);
        }
        assert_eq!(framing.change(1., fingers, NONE, ALL), Framing::WHOLE);
    }

    #[test]
    fn it_never_shows_more_of_the_bars_than_it_has_to() {
        // A wide film covers 74 percent of the height.
        let wide = [1., 0.74];
        let framing = Framing::WHOLE.change(1.2, [0., 0.5], [0., 3.], wide);
        assert_eq!(framing.y, 0.);
        let framing = Framing::WHOLE.change(2., NONE, [0., 3.], wide);
        assert!((framing.y - (0.74 * 2. - 1.)).abs() < 1e-9);
        assert_eq!(
            Framing::WHOLE.change(2., NONE, [9., -9.], ALL),
            Framing {
                zoom: 2.,
                x: 1.,
                y: -1.
            }
        );
    }

    #[test]
    fn it_is_always_a_valid_viewport() {
        for zoom in [f64::NAN, f64::INFINITY, -1., 0., 1., 1. + 1e-12, 99.] {
            for value in [f64::NAN, f64::INFINITY, -7., 0., 7.] {
                let old = Framing {
                    zoom: 2.,
                    x: 0.5,
                    y: -0.5,
                };
                let new = old.change(zoom, [value, 0.1], [0.1, value], [1., 0.5]);
                assert!((1. ..=8.).contains(&new.zoom));
                assert!(new.x.abs() <= 1. && new.y.abs() <= 1., "{new:?}");
            }
        }
    }
}
