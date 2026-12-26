//! Bounded, per-source quality accounting. No addresses, free text, media
//! timestamps or device identifiers enter the event stream.
use std::collections::VecDeque;
use std::time::Duration;

/// An observed state change or host action. All times are elapsed durations
/// from the opening of a single source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// Started opening the source.
    Open,
    /// The first preview or audio buffer was ready.
    Ready,
    /// Playback was requested.
    Play,
    /// The transport reported active playback.
    Playing,
    /// User paused or the OS stopped playback.
    Paused,
    /// New timeline position requested.
    Seek,
    /// Output device or decoder path changed.
    Switch,
    /// Playback needs more data.
    Buffering,
    /// The current connection was lost.
    Reconnecting,
    /// Reached the end of the source.
    Ended,
    /// Terminal playback failure.
    Error,
    /// The player closed.
    Closed,
}

/// Keep counters for the whole source and only a bounded recent trace.
pub const TRACE_LIMIT: usize = 128;

/// Rolling quality counters for one open. The caller reports state transitions
/// using one monotonic clock, even across a seek or a connection replacement.
#[derive(Clone, Default)]
pub struct Quality {
    trace: VecDeque<(Duration, Event)>,
    discarded: u64,
    ready: Option<Duration>,
    first_play: Option<Duration>,
    startup: Option<Duration>,
    running: bool,
    waiting: Option<Duration>,
    stalls: u64,
    elapsed_stalls: Duration,
    /// Since when it plays without a break.
    plays: Option<Duration>,
    played: Duration,
    seeks: u64,
}

impl Quality {
    /// Record one event. Out-of-order samples cannot move the clock backwards.
    /// Delays for startup, seeking, pause and explicit output changes are
    /// separate from interruptions to already advancing playback.
    pub fn record(&mut self, now: Duration, event: Event) {
        use Event::*;
        let now = if let Some(&(last, previous)) = self.trace.back() {
            if previous == Closed || (previous == event && !matches!(event, Seek | Switch)) {
                return;
            }
            now.max(last)
        } else {
            now
        };
        if self.trace.len() == TRACE_LIMIT {
            self.trace.pop_front();
            self.discarded = self.discarded.saturating_add(1);
        }
        self.trace.push_back((now, event));
        if !matches!(event, Buffering | Reconnecting)
            && let Some(start) = self.waiting.take()
        {
            self.elapsed_stalls = self
                .elapsed_stalls
                .saturating_add(now.saturating_sub(start));
        }
        if !matches!(event, Playing | Play | Ready)
            && let Some(start) = self.plays.take()
        {
            self.played = self.played.saturating_add(now.saturating_sub(start));
        }
        match event {
            Ready => {
                self.ready.get_or_insert(now);
            }
            Play => {
                self.first_play.get_or_insert(now);
            }
            Playing => {
                self.running = true;
                self.plays.get_or_insert(now);
                if let Some(start) = self.first_play.take() {
                    self.startup.get_or_insert(now.saturating_sub(start));
                }
            }
            Buffering | Reconnecting => {
                if self.running && self.waiting.is_none() {
                    self.stalls = self.stalls.saturating_add(1);
                    self.waiting = Some(now);
                }
            }
            Paused | Seek | Switch | Ended | Error | Closed => {
                self.running = false;
                self.first_play = None;
                if event == Seek {
                    self.seeks = self.seeks.saturating_add(1);
                }
            }
            Open => {}
        }
    }

    /// Events retained in chronological order.
    pub fn trace(&self) -> impl ExactSizeIterator<Item = &(Duration, Event)> {
        self.trace.iter()
    }

    /// Number of events removed from the rolling trace.
    pub fn discarded(&self) -> u64 {
        self.discarded
    }

    /// Time to the first successful open.
    pub fn ready(&self) -> Option<Duration> {
        self.ready
    }

    /// Time between the first successful play request and playing.
    pub fn startup(&self) -> Option<Duration> {
        self.startup
    }

    /// Number of seek requests, including superseded requests.
    pub fn seeks(&self) -> u64 {
        self.seeks
    }

    /// Interruptions observed after playback started.
    pub fn stalls(&self) -> u64 {
        self.stalls
    }

    /// How long it has played, without pauses and waiting.
    pub fn played(&self, now: Duration) -> Duration {
        self.played.saturating_add(
            self.plays
                .map_or(Duration::ZERO, |start| now.saturating_sub(start)),
        )
    }

    /// Accumulated waiting time, including an ongoing interruption.
    pub fn stalled(&self, now: Duration) -> Duration {
        self.elapsed_stalls.saturating_add(
            self.waiting
                .map_or(Duration::ZERO, |start| now.saturating_sub(start)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Event::*, *};
    use Duration as D;

    #[test]
    fn one_interruption_spans_reconnect_and_buffering() {
        let mut quality = Quality::default();
        for (i, event) in [
            Open,
            Ready,
            Play,
            Buffering,
            Playing,
            Buffering,
            Reconnecting,
            Buffering,
        ]
        .into_iter()
        .enumerate()
        {
            quality.record(D::from_secs(i as u64), event);
        }
        assert_eq!(quality.ready(), Some(D::from_secs(1)));
        assert_eq!(quality.startup(), Some(D::from_secs(2)));
        assert_eq!(quality.stalls(), 1);
        assert_eq!(quality.stalled(D::from_secs(8)), D::from_secs(3));
        assert_eq!(quality.played(D::from_secs(8)), D::from_secs(1));
        quality.record(D::from_secs(9), Playing);
        quality.record(D::from_secs(12), Buffering);
        quality.record(D::from_secs(14), Paused);
        assert_eq!(quality.stalls(), 2);
        assert_eq!(quality.stalled(D::from_secs(33)), D::from_secs(6));
        assert_eq!(quality.played(D::from_secs(33)), D::from_secs(4));
        // Another request to play changes nothing while it plays.
        quality.record(D::from_secs(40), Playing);
        quality.record(D::from_secs(41), Play);
        assert_eq!(quality.played(D::from_secs(43)), D::from_secs(7));
    }

    #[test]
    fn transport_commands_do_not_inflate_stall_time() {
        let mut quality = Quality::default();
        for (i, event) in [
            Open, Ready, Play, Paused, Play, Playing, Seek, Buffering, Playing, Switch, Buffering,
            Playing, Ended, Closed, Playing,
        ]
        .into_iter()
        .enumerate()
        {
            quality.record(D::from_secs(i as u64), event);
        }
        assert_eq!(quality.startup(), Some(D::from_secs(1)));
        assert_eq!(quality.stalls(), 0);
        assert_eq!(quality.seeks(), 1);
        assert_eq!(quality.trace().last().unwrap().1, Closed);
    }

    #[test]
    fn storm_retains_totals_and_monotonic_time_with_fixed_storage() {
        let mut quality = Quality::default();
        quality.record(D::from_secs(5), Open);
        for _ in 0..10_000 {
            quality.record(D::from_secs(1), Seek);
        }
        assert_eq!(quality.trace().len(), TRACE_LIMIT);
        assert!(quality.trace().all(|&(at, _)| at == D::from_secs(5)));
        assert_eq!(quality.discarded(), 10_001 - TRACE_LIMIT as u64);
        assert_eq!(quality.seeks(), 10_000);
    }
}
