//! Optional live catch-up. The edge is the latest common media timestamp,
//! not the wall time of a camera. Never discard a picture to reduce latency.
use std::time::Duration;

/// Hysteresis for normal-speed playback on a moving live window.
#[derive(Default)]
pub struct LiveRate {
    late_since: Option<Duration>,
    accelerating: bool,
}

impl LiveRate {
    /// Return the playback rate for a normal-speed viewer following live.
    /// Pass zero buffer on pause, discontinuity or loss of the live window.
    /// Ignore brief jumps when a playlist publishes a new segment.
    pub fn sample(
        &mut self,
        now: Duration,
        target: Duration,
        behind: Duration,
        buffered: Duration,
    ) -> f64 {
        let excess = behind.saturating_sub(target);
        if target.is_zero()
            || buffered < Duration::from_secs(1)
            || excess <= Duration::from_millis(250)
        {
            *self = Self::default();
        } else if !self.accelerating {
            if excess < Duration::from_secs(1) || buffered < Duration::from_secs(2) {
                self.late_since = None;
            } else {
                let since = *self.late_since.get_or_insert(now);
                self.accelerating = now.saturating_sub(since) >= Duration::from_secs(1);
            }
        }
        if self.accelerating { 1.05 } else { 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(rate: &mut LiveRate, now: u64, behind: u64, buffer: u64) -> f64 {
        rate.sample(
            Duration::from_millis(now),
            Duration::from_secs(3),
            Duration::from_millis(behind),
            Duration::from_millis(buffer),
        )
    }

    #[test]
    fn ignore_a_single_playlist_jump_then_follow_a_sustained_delay() {
        let mut rate = LiveRate::default();
        assert_eq!(sample(&mut rate, 0, 4200, 3000), 1.);
        assert_eq!(sample(&mut rate, 300, 3900, 3000), 1.);
        assert_eq!(sample(&mut rate, 500, 5300, 3200), 1.);
        assert_eq!(sample(&mut rate, 1499, 4301, 2201), 1.);
        assert_eq!(sample(&mut rate, 1500, 4300, 2200), 1.05);
        assert_eq!(sample(&mut rate, 2000, 3775, 1675), 1.05);
        assert_eq!(sample(&mut rate, 2500, 3250, 1150), 1.);
    }

    #[test]
    fn buffer_pressure_and_disabled_following_reset_the_observation() {
        let mut rate = LiveRate::default();
        for buffer in [999, 0] {
            assert_eq!(sample(&mut rate, 0, 5500, 3000), 1.);
            assert_eq!(sample(&mut rate, 1000, 4500, 2000), 1.05);
            assert_eq!(sample(&mut rate, 1100, 4400, buffer), 1.);
            assert_eq!(sample(&mut rate, 2300, 5100, 1700), 1.);
        }
    }
}
