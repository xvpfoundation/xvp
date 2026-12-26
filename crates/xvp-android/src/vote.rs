//! What the display hears about the pictures, so that it can refresh in step with them.

/// See the [module](self).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vote {
    /// So many pictures a second come. Zero if none do.
    pub rate: f32,
    /// Whether the display may go dark for a moment to get there, as most TVs do.
    pub always: bool,
}

impl Vote {
    /// For so many pictures a second, or none if playback stands still. `film` is for something
    /// that is worth a dark moment.
    pub fn new(rate: f32, film: Option<f64>) -> Self {
        match film {
            // One dark moment at the start is fine, but not one more at each pause, at each
            // seek and with another quality.
            Some(film) => Self {
                rate: film as f32,
                always: true,
            },
            None => Self {
                rate,
                always: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_display_goes_dark_for_a_film_only_once() {
        let film = Vote {
            rate: 50.,
            always: true,
        };
        // It stands still, it has another quality, and it goes faster.
        for rate in [0., 25., 50., 75.] {
            assert_eq!(Vote::new(rate, Some(50.)), film);
        }
    }

    #[test]
    fn anything_else_follows_the_pictures_without_a_dark_moment() {
        for rate in [0., 30., 60.] {
            let always = false;
            assert_eq!(Vote::new(rate, None), Vote { rate, always });
        }
    }
}
