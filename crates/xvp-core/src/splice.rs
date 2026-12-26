//! One timeline for a broadcast whose clock jumps.
//!
//! A channel that inserts an advert, starts its encoder again or counts to the end of its
//! clock goes on with other times. A player that takes them as they are waits for a moment
//! that never comes.

/// The times of one track never go back. This much is left to those that are a little off.
const BACK: f64 = 0.5;
/// A track can be silent for a while. After a longer time than this the clock has jumped.
const AHEAD: f64 = 10.0;

/// Moves the times behind a jump to where the ones before it end. See the [module](self).
#[derive(Clone, Copy, Debug, Default)]
pub struct Splice {
    offset: f64,
    /// What each track had last. One that is not at the jump yet has another one.
    own: [f64; 2],
    /// Where each track goes on.
    next: [Option<f64>; 2],
}

impl Splice {
    /// What to add to the times of the next packet, in seconds. Only the picture (0) and the
    /// sound (1) tell of a jump. The packets of all others follow them.
    pub fn offset(&mut self, track: usize, at: f64, duration: f64) -> f64 {
        let Some(&next) = self.next.get(track).filter(|_| at.is_finite()) else {
            return self.offset;
        };
        let offset = next.map_or(self.offset, |next| self.find(track, at, next));
        let duration = if duration.is_finite() {
            duration.clamp(0., AHEAD)
        } else {
            0.
        };
        self.own[track] = offset;
        self.next[track] = Some(at + offset + duration);
        offset
    }

    fn find(&mut self, track: usize, at: f64, next: f64) -> f64 {
        let own = self.own[track];
        if (at + own - next).abs() <= BACK {
            return own;
        }
        // Where the track is that is further. One that was silent comes back there.
        let end = self.next.iter().flatten().fold(next, |a, b| a.max(*b));
        let fits = |offset: &f64| {
            let at = at + offset;
            at >= next - BACK && (at < next + AHEAD || (-BACK..AHEAD).contains(&(at - end)))
        };
        let far = |offset: &f64| (at + offset - end).abs();
        let known = [self.offset, own].into_iter().filter(fits);
        known
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap_or_else(|| {
                // Behind both tracks, so that nothing plays over the end of the other one.
                self.offset = end - at;
                self.offset
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Send pictures and sound of a stretch, and say where they land.
    fn send(splice: &mut Splice, from: f64, seconds: f64) -> Vec<(usize, f64)> {
        let count = (seconds * 25.) as usize;
        let moments = (0..count).map(|n| from + n as f64 / 25.);
        let both = moments.flat_map(|at| [(0, at), (1, at)]);
        both.map(|(track, at)| (track, at + splice.offset(track, at, 0.04)))
            .collect()
    }

    fn goes_on(landed: &[(usize, f64)]) -> bool {
        [0, 1].iter().all(|track| {
            let own: Vec<_> = landed.iter().filter(|(t, _)| t == track).collect();
            own.windows(2)
                .all(|pair| (0.0..0.2).contains(&(pair[1].1 - pair[0].1)))
        })
    }

    #[test]
    fn a_clock_that_jumps_goes_on() {
        let end_of_clock = (1_u64 << 33) as f64 / 90_000.;
        for next in [0., 50., 95., 500., end_of_clock] {
            let mut splice = Splice::default();
            let mut landed = send(&mut splice, 100., 5.);
            landed.extend(send(&mut splice, next, 5.));
            landed.extend(send(&mut splice, 100., 5.));
            assert!(goes_on(&landed), "{next}");
        }
    }

    #[test]
    fn a_track_that_is_behind_the_jump_keeps_its_place() {
        let mut splice = Splice::default();
        send(&mut splice, 100., 5.);
        // The picture is already behind the jump, and the sound is not.
        assert_eq!(splice.offset(0, 0., 0.04), 105.);
        assert_eq!(splice.offset(1, 105., 0.04), 0.);
        assert_eq!(splice.offset(0, 0.04, 0.04), 105.);
        assert_eq!(splice.offset(1, 0.04, 0.04), 105.);
        // Subtitles follow.
        assert_eq!(splice.offset(2, 0.04, 0.), 105.);
    }

    #[test]
    fn a_short_jump_back_leaves_no_hole() {
        let mut splice = Splice::default();
        let mut landed = Vec::new();
        // The same five seconds again and again. The sound comes a little later in the stream.
        for round in 0..4 {
            for n in 0..125 {
                let at = 100. + f64::from(n) / 25.;
                landed.push((0, at + splice.offset(0, at, 0.04)));
                if round > 0 || n >= 5 {
                    let at = 100. + f64::from((n + 120) % 125) / 25.;
                    landed.push((1, at + splice.offset(1, at, 0.04)));
                }
            }
        }
        assert!(goes_on(&landed));
    }

    #[test]
    fn a_track_that_was_silent_comes_back_in_step() {
        for silence in [6., 15., 200.] {
            for (jump, offset) in [(None, 0.), (Some(0.), 105.), (Some(100.), 5.)] {
                let mut splice = Splice::default();
                send(&mut splice, 100., 5.);
                let from = jump.unwrap_or(105.);
                let count = (silence * 25.) as usize;
                for n in 0..count {
                    let at = from + n as f64 / 25.;
                    assert_eq!(splice.offset(0, at, 0.04), offset, "{silence} {jump:?}");
                }
                let landed = send(&mut splice, from + silence, 5.);
                for (n, (_, at)) in landed.iter().enumerate() {
                    let wanted = 105. + silence + (n / 2) as f64 / 25.;
                    assert!(
                        (at - wanted).abs() < 0.01,
                        "{silence} {jump:?} {at} {wanted}"
                    );
                }
            }
        }
    }

    #[test]
    fn what_belongs_to_the_broadcast_stays() {
        let mut splice = Splice::default();
        send(&mut splice, 100., 5.);
        // A still picture for some seconds, times that are a little off, and none at all.
        for (track, at) in [(0, 112.), (1, 104.8), (1, f64::NAN), (1, 105.)] {
            assert_eq!(splice.offset(track, at, 0.04), 0.);
        }
    }
}
