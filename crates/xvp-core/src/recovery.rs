//! A retry is charged when a replacement connection starts. A cancelled timer is free.
use std::time::Duration;

const WINDOW: Duration = Duration::from_secs(600);
const DELAYS: [u32; 5] = [1, 2, 4, 8, 15];
/// Who plays for this long after the last new connection gets the whole budget back.
const PROVEN: Duration = Duration::from_secs(60);
/// How often to ask while the device says that it has no network. It can be wrong, for
/// example about a server on the same device.
const AWAY: Duration = Duration::from_secs(15);

/// Time until a previously scheduled reopen is eligible. A positive path
/// update never skips backoff. An explicitly unavailable path can postpone
/// the same attempt by at most five seconds. Unknown or on-demand routes
/// must be tried normally. Repeated notifications cannot extend the window.
pub fn handoff_wait_ms(backoff_ms: u32, elapsed_ms: u64, unavailable: bool) -> u32 {
    let grace = if unavailable { 5_000 } else { 0 };
    backoff_ms
        .saturating_add(grace)
        .saturating_sub(u32::try_from(elapsed_ms).unwrap_or(u32::MAX))
}

/// Waits between attempts at one media request, in milliseconds. Queued
/// media covers the six seconds they span, so a brief outage is not visible.
const REQUEST_DELAYS: [u64; 5] = [150, 400, 1000, 2000, 2500];

/// Whether a server that answers with this can be back in a moment. Delivery networks have
/// numbers of their own for a server that is away, and those count like 500.
pub fn is_brief(status: u16) -> bool {
    matches!(status, 408 | 500 | 502..=504 | 506..=599)
}

/// Backoff for a single media resource while the existing decoder keeps playing.
/// A missing status denotes a transport failure. Other HTTP errors, including
/// access and range failures, go directly to the session's recovery policy.
pub fn request_delay(status: Option<u16>, retries: u32) -> Option<Duration> {
    if !status.is_none_or(is_brief) {
        return None;
    }
    let delay = REQUEST_DELAYS.get(usize::try_from(retries).ok()?)?;
    Some(Duration::from_millis(*delay))
}

/// The same while a stream plays. Nobody notices for `unseen`, because that much is still
/// ready, so there is no harm in asking on. A train leaves its tunnel, and playback never
/// stopped. The last attempt comes when the media ends.
pub fn unseen_delay(status: Option<u16>, retries: u32, unseen: Duration) -> Option<Duration> {
    let last = REQUEST_DELAYS.len() - 1;
    let last = u32::try_from(last).unwrap_or(u32::MAX);
    if retries <= last {
        return request_delay(status, retries);
    }
    let least = request_delay(status, 0)?;
    let delay = request_delay(status, last)?;
    (unseen >= least).then(|| delay.min(unseen))
}

/// Backstop for opening a file and for the first frames after a seek. Every
/// request and codec call has its own shorter deadline. This one ends a load
/// that keeps working without ever producing a picture.
pub const LOAD_DEADLINE: Duration = Duration::from_secs(45);

/// Whether repeating a request with this status can never succeed. The
/// resource is missing or the viewer has no access to it.
pub fn permanent(status: Option<u16>) -> bool {
    matches!(status, Some(401 | 403 | 404 | 410))
}

/// Rolling budget for one live session. Callers supply a monotonic clock.
#[derive(Default)]
pub struct Recovery {
    starts: [Option<Duration>; DELAYS.len()],
    consecutive: usize,
    away: bool,
}

impl Recovery {
    /// Return the next backoff without consuming a retry. Five starts in the
    /// preceding ten minutes exhaust the budget and return `None`. Without a
    /// network nothing is exhausted, because no server had a chance to answer.
    pub fn delay(&self, now: Duration) -> Option<Duration> {
        if self.away {
            return Some(AWAY);
        }
        if self
            .starts
            .iter()
            .all(|start| start.is_some_and(|time| now.saturating_sub(time) < WINDOW))
        {
            return None;
        }
        let step = self.consecutive.min(DELAYS.len() - 1);
        Some(Duration::from_secs(DELAYS[step].into()))
    }

    /// Record the actual connection attempt, even if it fails immediately. One
    /// without a network is free.
    pub fn started(&mut self, now: Duration) {
        if self.away {
            return;
        }
        self.starts.rotate_left(1);
        self.starts[DELAYS.len() - 1] = Some(now);
        self.consecutive = self.consecutive.saturating_add(1);
    }

    /// Only sustained playback resets the backoff. The rolling cap still applies to
    /// a stream that breaks again soon. One that played for a minute since its last
    /// connection starts afresh.
    pub fn recovered(&mut self, now: Duration) {
        self.consecutive = 0;
        let last = self.starts[DELAYS.len() - 1];
        if last.is_some_and(|start| now.saturating_sub(start) >= PROVEN) {
            self.starts = Default::default();
        }
    }

    /// The device lost its network, or has one again. True if it came back just now.
    /// What failed before that says nothing about the server.
    pub fn network(&mut self, away: bool) -> bool {
        let back = self.away && !away;
        if back {
            *self = Self::default();
        }
        self.away = away;
        back
    }
}

/// Playback between two failures that counts as a recovery.
const SETTLED: Duration = Duration::from_secs(30);

/// Budget for reopening the readers of a finite source at the playhead.
///
/// A reader fails after its own request retries. The file is still there, so
/// the player waits and opens new readers where playback stopped. Decoder
/// choices are unaffected: a network failure says nothing about a codec.
#[derive(Default)]
pub struct Reopen {
    budget: Recovery,
    last: Option<Duration>,
    pending: bool,
    attempts: u32,
}

impl Reopen {
    /// Plan a replacement without charging the timer. A second track losing
    /// the same connection also needs only one pair of replacement readers.
    pub fn plan(&mut self, now: Duration, status: Option<u16>) -> Option<Duration> {
        self.pending = false;
        if permanent(status) {
            return None;
        }
        if self
            .last
            .is_some_and(|last| now.saturating_sub(last) >= SETTLED)
        {
            self.budget.recovered(now);
        }
        let delay = self.budget.delay(now)?;
        self.pending = true;
        Some(delay)
    }

    /// Charge once, immediately before starting the planned replacement.
    pub fn started(&mut self, now: Duration) -> bool {
        if !std::mem::take(&mut self.pending) {
            return false;
        }
        self.budget.started(now);
        self.attempts = self.attempts.saturating_add(1);
        self.last = Some(now);
        true
    }

    /// Number of actual reader replacements over this source lifetime.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// Reserve and charge a retry immediately for an unconditional reopen.
    /// Hosts with cancellable waits should use [Self::plan] and [Self::started].
    pub fn failed(&mut self, now: Duration, status: Option<u16>) -> Option<Duration> {
        let delay = self.plan(now, status)?;
        self.started(now);
        self.last = Some(now + delay);
        Some(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_flaps_never_reset_or_bypass_the_original_delay() {
        assert_eq!(handoff_wait_ms(1000, 0, false), 1000);
        assert_eq!(handoff_wait_ms(1000, 500, true), 5500);
        assert_eq!(handoff_wait_ms(1000, 501, false), 499);
        assert_eq!(handoff_wait_ms(1000, 1000, true), 5000);
        assert_eq!(handoff_wait_ms(1000, 1400, false), 0);
        assert_eq!(handoff_wait_ms(1000, 5999, true), 1);
        assert_eq!(handoff_wait_ms(1000, 6000, true), 0);
        assert_eq!(handoff_wait_ms(u32::MAX, u64::MAX, true), 0);
    }

    #[test]
    fn a_stream_asks_on_while_nobody_notices() {
        let [none, long] = [Duration::ZERO, Duration::from_secs(9)];
        for retries in 0..5 {
            let delay = request_delay(None, retries);
            assert!(delay.is_some());
            assert_eq!(unseen_delay(None, retries, none), delay);
            assert_eq!(unseen_delay(Some(503), retries, long), delay);
        }
        for retries in [5, 6, 1000, u32::MAX] {
            assert_eq!(unseen_delay(None, retries, long), request_delay(None, 4));
            // The last one comes when the media ends.
            let little = Duration::from_millis(700);
            assert_eq!(unseen_delay(Some(500), retries, little), Some(little));
            assert_eq!(
                unseen_delay(None, retries, Duration::from_millis(100)),
                None
            );
            assert_eq!(unseen_delay(None, retries, none), None);
            assert_eq!(unseen_delay(Some(403), retries, long), None);
        }
    }

    #[test]
    fn simultaneous_readers_and_cancelled_timers_cannot_double_charge() {
        let mut reopen = Reopen::default();
        for i in 0..5 {
            let now = Duration::from_secs(i * 20);
            assert!(!reopen.started(now));
            let delay = reopen.plan(now, None).unwrap();
            assert_eq!(reopen.plan(now, Some(503)), Some(delay));
            assert_eq!(u64::from(reopen.attempts()), i);
            assert!(reopen.started(now + delay));
            assert!(!reopen.started(now + delay));
        }
        assert_eq!(reopen.attempts(), 5);
        assert_eq!(reopen.plan(Duration::from_secs(100), None), None);
        let expired = WINDOW + Duration::from_secs(1);
        assert!(reopen.plan(expired, None).is_some());
        assert_eq!(reopen.plan(expired, Some(403)), None);
        assert!(!reopen.started(expired));
    }

    #[test]
    fn requests_retry_only_transient_failures_within_a_bounded_schedule() {
        for status in [
            None,
            Some(408),
            Some(500),
            Some(502),
            Some(503),
            Some(504),
            Some(522),
        ] {
            let delays: Vec<_> = (0..8).map_while(|n| request_delay(status, n)).collect();
            assert_eq!(delays.len(), REQUEST_DELAYS.len());
            assert_eq!(delays[0], Duration::from_millis(150));
            assert!(delays.windows(2).all(|pair| pair[0] <= pair[1]));
            assert!(delays.iter().sum::<Duration>() <= Duration::from_secs(7));
            assert_eq!(request_delay(status, u32::MAX), None);
        }
        for status in [200, 206, 400, 401, 403, 404, 416, 429, 501, 505, 600] {
            assert_eq!(request_delay(Some(status), 0), None);
        }
    }

    #[test]
    fn readers_reopen_with_backoff_until_the_budget_is_spent() {
        let mut reopen = Reopen::default();
        let mut now = Duration::ZERO;
        for delay in DELAYS {
            let wait = reopen.failed(now, None).unwrap();
            assert_eq!(wait, Duration::from_secs(delay.into()));
            now += wait + Duration::from_secs(1);
        }
        assert_eq!(reopen.failed(now, Some(503)), None);
        // The oldest attempt leaves the window.
        assert!(reopen.failed(WINDOW, None).is_some());
    }

    #[test]
    fn settled_playback_resets_the_reopen_backoff_and_denials_are_final() {
        let mut reopen = Reopen::default();
        assert_eq!(
            reopen.failed(Duration::ZERO, None),
            Some(Duration::from_secs(1))
        );
        // Thirty seconds of playback after the replacement opened.
        let later = Duration::from_secs(31);
        assert_eq!(
            reopen.failed(later, Some(502)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            reopen.failed(later + Duration::from_secs(5), None),
            Some(Duration::from_secs(2))
        );
        for status in [401, 403, 404, 410] {
            assert_eq!(Reopen::default().failed(Duration::ZERO, Some(status)), None);
        }
    }

    #[test]
    fn cancelled_retry_and_recovered_sessions_preserve_the_window() {
        let mut budget = Recovery::default();
        for (i, delay) in DELAYS.into_iter().enumerate() {
            let time = Duration::from_secs(i as u64 * 30);
            let planned = budget.delay(time);
            assert_eq!(planned, Some(Duration::from_secs(delay.into())));
            assert_eq!(budget.delay(time), planned);
            budget.started(time);
        }
        // The last one was at 120 seconds, which is not a minute ago.
        budget.recovered(Duration::from_secs(179));
        assert_eq!(budget.delay(Duration::from_secs(599)), None);
        assert_eq!(budget.delay(WINDOW), Some(Duration::from_secs(1)));
        budget.started(WINDOW);
        assert_eq!(budget.delay(WINDOW), None);
    }

    #[test]
    fn a_minute_of_playback_gives_the_whole_budget_back() {
        let mut budget = Recovery::default();
        let second = Duration::from_secs(1);
        // A server that hangs up every 90 seconds, for hours.
        for drop in 1..200 {
            let now = Duration::from_secs(drop * 90);
            assert_eq!(budget.delay(now), Some(second));
            budget.started(now + second);
            budget.recovered(now + 11 * second);
            budget.recovered(now + 61 * second);
        }
        // One that hangs up every half minute is given up.
        let mut budget = Recovery::default();
        for drop in 1..=5 {
            let now = Duration::from_secs(drop * 30);
            assert_eq!(budget.delay(now), Some(second));
            budget.started(now + second);
            budget.recovered(now + 21 * second);
        }
        assert_eq!(budget.delay(Duration::from_secs(180)), None);
    }

    #[test]
    fn without_a_network_nothing_counts_and_nothing_is_given_up() {
        let mut budget = Recovery::default();
        let mut now = Duration::ZERO;
        for _ in 0..4 {
            now += budget.delay(now).unwrap();
            budget.started(now);
        }
        assert!(!budget.network(true));
        for _ in 0..1000 {
            assert_eq!(budget.delay(now), Some(AWAY));
            now += AWAY;
            budget.started(now);
            assert!(!budget.network(true));
        }
        assert!(budget.network(false));
        assert!(!budget.network(false));
        assert_eq!(budget.delay(now), Some(Duration::from_secs(1)));
    }
}

/// A renderer may stop producing pictures while the media clock still runs.
/// Sample on ordinary position reports, only during visible, buffered playback.
#[derive(Default)]
pub struct PictureProgress {
    last: Option<(Duration, Duration, u32)>,
    repaired: Option<Duration>,
    steady: u8,
}

impl PictureProgress {
    /// A pause, jump, loss of visibility or underflow invalidates both clocks.
    pub fn reset(&mut self) {
        self.last = None;
        self.steady = 0;
    }

    /// Whether a local reposition is warranted. A moving clock needs
    /// evidence of recent cadence. A stopped clock must also have lost
    /// the decoder, and must not retry at the same position.
    pub fn frozen(&mut self, now: Duration, position: Duration, frames: u32) -> bool {
        let sample = (now, position, frames);
        let Some((before, at, count)) = self.last else {
            self.last = Some(sample);
            return false;
        };
        let elapsed = now.saturating_sub(before);
        let moved = position.saturating_sub(at);
        if position == at && frames == count {
            if !position.is_zero()
                && frames > 0
                && elapsed >= Duration::from_millis(500)
                && self.repaired != Some(position)
            {
                self.repaired = Some(position);
                self.reset();
                return true;
            }
            return false;
        }
        if moved.is_zero() || moved.abs_diff(elapsed) > Duration::from_millis(150) || frames < count
        {
            self.reset();
            self.last = Some(sample);
        } else if frames > count {
            self.repaired = None;
            let motion = u128::from(frames - count) * 1000 >= moved.as_millis() * 12;
            // The last batch can be short when the renderer stops.
            self.steady = if motion {
                (self.steady + 1).min(3)
            } else {
                self.steady.saturating_sub(1)
            };
            self.last = Some(sample);
        } else if elapsed.min(moved) >= Duration::from_millis(500) {
            let frozen = self.steady >= 2 && elapsed < Duration::from_millis(1000);
            if frozen {
                self.repaired = Some(position);
            }
            self.reset();
            return frozen;
        }
        false
    }
}

/// Sample a live playhead against a monotonic wall clock. A stalled audio
/// context can freeze media time, so it cannot also measure the stall.
#[derive(Default)]
pub struct Progress {
    last_advance: Duration,
    position: Duration,
    healthy_since: Option<Duration>,
}

/// A live connection may be progressing, stable enough to reset the backoff,
/// or stalled long enough to reconnect.
#[derive(Debug, PartialEq, Eq)]
pub enum Health {
    /// Keep monitoring without changing the reconnect delay.
    Pending,
    /// Ten seconds of sustained progress have elapsed.
    Healthy,
    /// The playhead has not advanced in five seconds.
    Stalled,
}

impl Progress {
    /// Reset the observation window after opening or resuming a connection.
    pub fn new(now: Duration, position: Duration) -> Self {
        Self {
            last_advance: now,
            position,
            healthy_since: None,
        }
    }

    /// Compare successive observations without charging paused time.
    pub fn observe(&mut self, now: Duration, position: Duration) -> Health {
        if position < self.position {
            // A live rewind establishes a new baseline. It cannot certify
            // uninterrupted forward playback or inherit the old high-water mark.
            *self = Self::new(now, position);
            return Health::Pending;
        }
        if position > self.position {
            self.last_advance = now;
            self.position = position;
            let since = self.healthy_since.get_or_insert(now);
            if now.saturating_sub(*since) >= Duration::from_secs(10) {
                self.healthy_since = Some(now);
                return Health::Healthy;
            }
        } else if now.saturating_sub(self.last_advance) >= Duration::from_secs(5) {
            return Health::Stalled;
        } else {
            self.healthy_since = None;
        }
        Health::Pending
    }
}

#[cfg(test)]
mod monitor_tests {
    use super::*;
    use Duration as D;

    #[test]
    fn a_moving_clock_with_a_frozen_picture_needs_one_local_seek() {
        let mut watch = PictureProgress::default();
        for n in 0..10_u32 {
            let t = D::from_millis(250 * u64::from(n));
            assert_eq!(watch.frozen(t, t + D::from_secs(35), n.min(2) * 6), n == 4);
        }
    }

    #[test]
    fn a_partial_batch_at_the_freeze_keeps_the_recent_cadence() {
        let mut watch = PictureProgress::default();
        for (n, frames) in [101, 107, 116, 122, 128, 131, 131, 131]
            .into_iter()
            .enumerate()
        {
            let at = D::from_millis(251 * n as u64);
            assert_eq!(watch.frozen(at, at, frames), n == 7);
        }
    }

    #[test]
    fn a_stopped_clock_gets_one_attempt_until_the_picture_moves() {
        let mut watch = PictureProgress::default();
        for n in 0..10 {
            let at = D::from_millis(n * 300);
            let seconds = if n < 5 { 2 } else { 3 };
            let frames = if n < 5 { 24 } else { 48 };
            let repair = watch.frozen(at, D::from_secs(seconds), frames);
            assert_eq!(repair, n == 2 || n == 7);
            if repair {
                watch.reset();
            }
        }
        watch.reset();
        for n in 0..5 {
            assert!(!watch.frozen(D::from_millis(n * 300), D::ZERO, 0));
        }
    }

    #[test]
    fn sparse_frames_and_clock_jumps_are_not_decoder_failures() {
        for (rate, jump, pause) in [(1, 0, false), (6, 2000, false), (6, 0, true)] {
            let mut watch = PictureProgress::default();
            for n in 0..10_u32 {
                if pause && n == 3 {
                    watch.reset();
                }
                let t = D::from_millis(250 * u64::from(n));
                let at = if n < 3 { t } else { t + D::from_millis(jump) };
                assert!(!watch.frozen(t, at, n.min(2) * rate));
            }
        }
    }

    #[test]
    fn stall_watchdog_starts_from_the_last_advance() {
        let mut monitor = Progress::new(D::ZERO, D::ZERO);
        assert_eq!(
            monitor.observe(D::from_secs(3), D::from_secs(1)),
            Health::Pending
        );
        assert_eq!(
            monitor.observe(D::from_millis(7999), D::from_secs(1)),
            Health::Pending
        );
        assert_eq!(
            monitor.observe(D::from_secs(8), D::from_secs(1)),
            Health::Stalled
        );
    }

    #[test]
    fn a_rewind_resets_the_progress_baseline_and_stall_deadline() {
        let mut monitor = Progress::new(D::ZERO, D::from_secs(80));
        for second in 1..10 {
            monitor.observe(D::from_secs(second), D::from_secs(80 + second));
        }
        for second in 10..17 {
            assert_eq!(
                monitor.observe(D::from_secs(second), D::from_secs(second)),
                Health::Pending
            );
        }
        assert_eq!(
            monitor.observe(D::from_secs(21), D::from_secs(16)),
            Health::Stalled
        );
    }

    #[test]
    fn only_uninterrupted_progress_counts_as_recovery() {
        let mut monitor = Progress::new(D::ZERO, D::ZERO);
        for second in 1..10 {
            let time = D::from_secs(second);
            assert_eq!(monitor.observe(time, time), Health::Pending);
        }
        assert_eq!(
            monitor.observe(D::from_secs(10), D::from_secs(9)),
            Health::Pending
        );
        for second in 11..21 {
            let time = D::from_secs(second);
            assert_eq!(monitor.observe(time, time), Health::Pending);
        }
        assert_eq!(
            monitor.observe(D::from_secs(21), D::from_secs(21)),
            Health::Healthy
        );
    }
}
