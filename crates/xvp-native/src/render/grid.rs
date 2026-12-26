//! Which refresh of the display shows a picture.
//!
//! A display changes its picture at fixed moments. A picture that is due in between goes
//! to one of its neighbors. If that were always the nearest, the ones that are due half
//! way between two would go to either of them by chance, and a movement that is even in
//! the film would stutter on the screen. So the border between the two neighbors keeps
//! away from the moments at which pictures are due.

use super::clock::Instant;
use std::time::Duration;

/// How far the border stays away from what is due, as a part of a refresh.
const MARGIN: f64 = 0.25;
/// Displays between 10 and 1000 refreshes a second. Everything else is a mistake.
const PERIODS: std::ops::RangeInclusive<f64> = 1e6..=1e8;
/// What the display told so long ago, in nanoseconds, may not be true any more.
const OLD: i64 = 1_500_000_000;

/// The refreshes of the display.
#[derive(Debug, Default)]
pub struct Grid {
    known: Option<Known>,
    /// The last refresh that got a picture.
    taken: Option<Instant>,
}

#[derive(Clone, Copy, Debug)]
struct Known {
    /// One of the refreshes.
    refresh: Instant,
    /// Nanoseconds from one to the next.
    period: f64,
    /// A picture that is due before this part of a refresh is over goes to its beginning,
    /// and any other one to the next.
    border: f64,
    /// Whether the display said the same twice. Systems let an app see only a part of the
    /// refreshes at times.
    is_sure: bool,
}

/// What becomes of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// It is seen from this refresh on.
    At(Instant),
    /// It would share a refresh with the picture before it, so nobody would see one of
    /// them.
    Shared,
}

impl Grid {
    /// The display began a refresh at this moment, and will do so again after each period.
    pub fn observe(&mut self, refresh: Instant, period: Duration) {
        let period = period.as_nanos() as f64;
        if !PERIODS.contains(&period) {
            return;
        }
        let same = |known: &Known| (known.period - period).abs() < period * 0.005;
        let same = self.known.filter(same);
        self.known = Some(Known {
            refresh,
            period,
            border: same.map_or(0.5, |known| known.border),
            is_sure: same.is_some(),
        });
    }

    /// The time between two refreshes, once it is known.
    pub fn period(&self) -> Option<Duration> {
        self.known
            .map(|known| Duration::from_nanos(known.period as u64))
    }

    /// Nothing that was placed before counts any more.
    pub fn clear(&mut self) {
        self.taken = None;
    }

    /// Find the refresh for the next picture, which is due at a moment. A refresh before
    /// the soonest one is over for it.
    pub fn place(&mut self, due: Instant, soonest: Instant) -> Place {
        let Some(known) = &mut self.known else {
            return Place::At(due.max(soonest));
        };
        let distance = due.since(known.refresh) as f64 / known.period;
        let (whole, phase) = (distance.floor(), distance - distance.floor());
        let early = phase <= known.border;
        if early && phase > known.border - MARGIN {
            known.border = (phase + MARGIN).min(1. - MARGIN);
        } else if !early && phase < known.border + MARGIN {
            known.border = (phase - MARGIN).max(MARGIN);
        }
        let count = if early { whole } else { whole + 1. };
        let over = (soonest.since(known.refresh) as f64 / known.period).ceil();
        let count = count.max(over);
        let refresh = known.refresh.shifted((count * known.period).round() as i64);
        // The refreshes are counted anew after each observation, so they differ a little.
        let after = |taken: Instant| refresh.since(taken) as f64 > known.period * 0.5;
        let is_sure = known.is_sure && due.since(known.refresh) < OLD;
        if !is_sure || self.taken.is_none_or(after) {
            self.taken = Some(refresh);
            Place::At(refresh)
        } else {
            Place::Shared
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Play pictures on a display, and count the refreshes from each one to the next.
    /// `noise` is by how many microseconds the clock is off at each picture.
    fn play(pictures: f64, display: f64, start: f64, noise: &[f64], count: usize) -> Vec<i64> {
        let period = 1e9 / display;
        let mut grid = Grid::default();
        let mut shown = Vec::new();
        for n in 0..count {
            let due = start * period + n as f64 * 1e9 / pictures;
            // The display tells about itself twice a second.
            if n % (pictures as usize / 2) == 0 {
                let refresh = (due / period).floor() * period;
                let refresh = Instant::from_nanos(refresh.round() as i64);
                grid.observe(refresh, Duration::from_nanos(period.round() as u64));
            }
            let due = due + noise[n % noise.len()] * 1000.;
            let due = Instant::from_nanos(due as i64);
            if let Place::At(refresh) = grid.place(due, LONG_AGO) {
                shown.push(refresh.nanos() as f64 / period);
            }
        }
        shown
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).round() as i64)
            .collect()
    }

    const LONG_AGO: Instant = Instant::from_nanos(i64::MIN / 2);
    const NOISE: [f64; 7] = [900., -1100., 300., -700., 1200., 0., -400.];

    #[test]
    fn a_rate_that_fits_the_display_is_perfectly_even() {
        for (pictures, display, steps) in [
            (30., 60., 2),
            (60., 60., 1),
            (24., 120., 5),
            (25., 50., 2),
            (50., 50., 1),
            (30., 90., 3),
            (60., 120., 2),
        ] {
            // Wherever the pictures are due between two refreshes, and exactly half way.
            for start in [0., 0.1, 0.25, 0.4, 0.49, 0.5, 0.51, 0.75, 0.99] {
                let shown = play(pictures, display, start, &NOISE, 400);
                // The border settles with the first pictures.
                let uneven = shown.iter().skip(2).filter(|&&n| n != steps).count();
                assert_eq!(uneven, 0, "{pictures} on {display} from {start}: {shown:?}");
            }
        }
    }

    #[test]
    fn film_on_sixty_refreshes_takes_two_and_three_in_turn() {
        for start in [0., 0.1, 0.24, 0.25, 0.3, 0.45, 0.5, 0.8] {
            let shown = play(24., 60., start, &NOISE, 400);
            let turns = shown[4..].windows(2).all(|pair| pair[0] + pair[1] == 5);
            assert!(turns, "from {start}: {shown:?}");
        }
    }

    #[test]
    fn other_rates_never_differ_by_more_than_one_refresh() {
        for (pictures, display) in [(25., 60.), (50., 60.), (24., 50.), (24., 90.)] {
            for start in [0., 0.2, 0.5, 0.7] {
                let shown = play(pictures, display, start, &NOISE, 400);
                let least = (display / pictures).floor() as i64;
                let fits = shown.iter().all(|&n| n == least || n == least + 1);
                assert!(fits, "{pictures} on {display} from {start}: {shown:?}");
            }
        }
    }

    #[test]
    fn slow_drift_costs_one_refresh_at_a_time() {
        // 59.94 pictures on 60 refreshes: one is seen twice every 16.7 seconds.
        let shown = play(60_000. / 1001., 60., 0.3, &NOISE, 6000);
        let doubled = shown.iter().filter(|&&n| n == 2).count();
        assert!((5..=7).contains(&doubled), "{doubled}");
        assert!(shown.iter().all(|&n| n == 1 || n == 2));
    }

    #[test]
    fn more_pictures_than_refreshes_leave_some_out() {
        // The first half second is for making sure that the display is so slow.
        let shown = play(60., 50., 0.2, &NOISE, 630);
        let shown = &shown[30..];
        assert!(shown.iter().all(|&n| n == 1 || n == 2), "{shown:?}");
        assert!((495..=501).contains(&shown.len()), "{}", shown.len());
        let shown = play(120., 60., 0.5, &[0.], 660);
        let shown = &shown[60..];
        assert!(shown.iter().all(|&n| n == 1), "{shown:?}");
        assert!((299..=301).contains(&shown.len()), "{}", shown.len());
    }

    #[test]
    fn without_a_display_a_picture_goes_where_it_is_due() {
        let mut grid = Grid::default();
        let due = Instant::from_nanos(1234);
        assert_eq!(grid.place(due, LONG_AGO), Place::At(due));
        let soonest = Instant::from_nanos(5000);
        assert_eq!(grid.place(due, soonest), Place::At(soonest));
        // Nonsense changes nothing.
        grid.observe(due, Duration::ZERO);
        grid.observe(due, Duration::from_secs(1));
        assert_eq!(grid.period(), None);
        assert_eq!(grid.place(due, LONG_AGO), Place::At(due));
    }

    #[test]
    fn a_new_start_can_use_the_same_refresh_again() {
        let mut grid = known();
        let due = Instant::from_nanos(16_000_000);
        assert_eq!(grid.place(due, LONG_AGO), Place::At(due));
        assert_eq!(grid.place(due, LONG_AGO), Place::Shared);
        grid.clear();
        assert_eq!(grid.place(due, LONG_AGO), Place::At(due));
    }

    /// A display that told twice about itself.
    fn known() -> Grid {
        let mut grid = Grid::default();
        for _ in 0..2 {
            grid.observe(Instant::default(), Duration::from_millis(16));
        }
        grid
    }

    #[test]
    fn a_late_picture_gets_the_first_refresh_that_is_left() {
        let at = |n: i64| Instant::from_nanos(n * 16_000_000);
        let mut grid = known();
        let soonest = at(4).shifted(1);
        assert_eq!(grid.place(at(1), soonest), Place::At(at(5)));
        assert_eq!(grid.place(at(6), soonest), Place::At(at(6)));
    }

    #[test]
    fn nothing_is_left_out_unless_the_display_is_known_well() {
        let due = Instant::from_nanos(16_000_000);
        let twice = |grid: &mut Grid, due| [0; 2].map(|_| grid.place(due, LONG_AGO));
        // It told only once.
        let mut grid = Grid::default();
        grid.observe(Instant::default(), Duration::from_millis(16));
        assert_eq!(twice(&mut grid, due), [Place::At(due); 2]);
        // Or another thing than before.
        let mut grid = known();
        grid.observe(Instant::default(), Duration::from_millis(32));
        assert!(
            twice(&mut grid, due)
                .iter()
                .all(|place| *place != Place::Shared)
        );
        // Or long ago.
        let late = Instant::from_nanos(1_600_000_000);
        assert_eq!(twice(&mut known(), late), [Place::At(late); 2]);
    }
}
