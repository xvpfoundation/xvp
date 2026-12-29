//! Playback state for one source. The host owns the frame and audio handles.
//! It reports queue depths and end-of-stream signals to this state machine.
//! No platform callback or timer runs inside a transition.

use crate::pacing::{Pacer, Refresh};
use crate::{FrameAction, Timeline};
use std::time::Duration;

/// An empty queue needs more data unless its reader has finished.
#[derive(Clone, Copy, Debug, Default)]
pub struct Queue {
    /// Number of decoded outputs still retained by the host.
    pub depth: usize,
    /// Whether this reader has emitted its final output.
    pub finished: bool,
}

impl Queue {
    fn ready(self, minimum: usize) -> bool {
        self.finished || self.depth >= minimum
    }
}

/// A snapshot of both queues at the same clock reading.
#[derive(Clone, Copy, Debug, Default)]
pub struct Buffers {
    /// Decoded video pictures.
    pub video: Queue,
    /// Decoded audio buffers, including any scheduled for later playback.
    pub audio: Queue,
}

/// What the host can display while waiting for the next refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for the first picture of a paused seek.
    Loading,
    /// A preview is available and the clock is stopped.
    Paused,
    /// The output clock drives the playhead.
    Playing,
    /// Playback was requested but a queue needs data.
    Buffering,
    /// A finite source reached its duration.
    Ended,
    /// The required track produced no output for this seek.
    Empty,
}

/// One playback clock and the user's intent across multiple seeks.
pub struct Playback {
    timeline: Timeline,
    live: bool,
    audio_only: bool,
    audio_end: Option<Duration>,
    requested: bool,
    primed: bool,
    join_cursor: Option<Duration>,
    presented: bool,
    phase: Phase,
    pacer: Pacer,
    calibration: Option<Duration>,
    start_lead: Duration,
    // Audio submitted before pause may still be travelling to the sink.
    // Keep its clock mapping, capped at the pause instant, for video only.
    draining: Option<(Timeline, Duration)>,
}

/// Early presentation allowed when no display paces the refresh. An audio
/// clock advances in blocks, so a picture may be due just beyond the last
/// reading. Eight milliseconds is under half a 60 Hz refresh.
const UNPACED: Duration = Duration::from_millis(8);

impl Playback {
    /// A finite source has a known duration. A live source has no end time.
    pub fn new(duration: Option<Duration>) -> Self {
        Self {
            timeline: Timeline::new(duration.unwrap_or(Duration::MAX)),
            live: duration.is_none(),
            audio_only: false,
            audio_end: duration,
            requested: false,
            primed: false,
            join_cursor: None,
            presented: false,
            phase: Phase::Loading,
            pacer: Pacer::default(),
            calibration: None,
            start_lead: Duration::ZERO,
            draining: None,
        }
    }

    /// A finite, sound-only source primes on decoded audio. A missing picture
    /// in an ordinary video remains a decoder failure, even with usable sound.
    pub fn audio_file(duration: Duration) -> Self {
        Self {
            audio_only: true,
            ..Self::new(Some(duration))
        }
    }

    /// Live audio has no duration and cannot prime on a video queue.
    pub fn radio() -> Self {
        Self {
            audio_only: true,
            ..Self::new(None)
        }
    }

    /// Check that a reader belongs to the most recent seek.
    pub fn current(&self, epoch: u32) -> bool {
        self.timeline.epoch == epoch
    }

    /// Whether the host should keep requesting refreshes, even if paused.
    pub fn needs_tick(&self) -> bool {
        self.requested || !self.primed || self.draining.is_some()
    }

    /// The last state produced by a command or refresh.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether playback is requested, including while buffering.
    pub fn requested(&self) -> bool {
        self.requested
    }

    /// Media time in the current seek epoch. During a remote join this
    /// stays at the requested seek until the output can prime.
    pub fn position(&self, now: Duration) -> Duration {
        self.timeline.position(now)
    }

    /// The finite endpoint of the media timeline, if known.
    pub fn duration(&self) -> Option<Duration> {
        (!self.live).then_some(self.timeline.duration)
    }

    // A cold join can discard several batches before the first picture.
    // Only the readers and the first audio cutoff need this private cursor.
    pub(crate) fn queue_position(&self, now: Duration) -> Duration {
        self.join_cursor.unwrap_or_else(|| self.position(now))
    }

    /// Whether playback requires only audio samples.
    pub fn audio_only(&self) -> bool {
        self.audio_only
    }

    /// Change speed without advancing a paused or buffering playhead.
    pub fn set_rate(&mut self, now: Duration, rate: f64) -> bool {
        let at = if self.timeline.running {
            self.audio_start(now)
        } else {
            now
        };
        self.timeline.set_rate(at, rate)
    }

    /// Reserve up to 50 ms for submitting the first file samples to a
    /// separate render thread. A stopped timeline stays at its current
    /// media time until that thread reaches the scheduled start.
    pub fn with_start_lead(mut self, lead: Duration) -> Self {
        if !self.live {
            self.start_lead = lead.min(Duration::from_millis(50));
        }
        self
    }

    /// A signed media trim cannot also encode an output delay. Keep the
    /// start instant independent so a seek into a packet can use both.
    pub(crate) fn audio_start(&self, now: Duration) -> Duration {
        if self.timeline.running {
            self.timeline.anchor.clock.max(now)
        } else if self.requested {
            now.saturating_add(self.start_lead)
        } else {
            now
        }
    }

    /// Override the estimated sink latency on a finite audiovisual file.
    /// The override also applies to refreshes without display timestamps.
    pub fn calibrate(&mut self, seconds: Option<f64>) -> bool {
        if let Some(value) = seconds
            && (self.live || self.audio_only || !crate::pacing::valid_output_latency(value))
        {
            return false;
        }
        let latency = seconds.map(Duration::from_secs_f64);
        if latency != self.calibration {
            self.draining = None;
            self.calibration = latency;
        }
        true
    }

    /// Toggle user intent. Return true when replay needs fresh readers at zero.
    pub fn toggle(&mut self, now: Duration) -> bool {
        self.requested = !self.requested;
        if !self.requested {
            if self.phase == Phase::Playing
                && let Some(delay) = self.calibration
                && !delay.is_zero()
                && self.draining.is_none()
            {
                let mut tail = self.timeline.clone();
                tail.duration = tail.position(now);
                self.draining = Some((tail, now.saturating_add(delay)));
            }
            // A pause during a seek freezes intent. It cannot certify the
            // previous epoch's picture as the new paused preview.
            self.stop(
                now,
                if self.primed {
                    Phase::Paused
                } else {
                    Phase::Loading
                },
            );
        }
        self.requested && self.phase == Phase::Ended
    }

    fn stop(&mut self, now: Duration, phase: Phase) {
        self.timeline.set_running(now, false);
        self.phase = phase;
    }

    /// Clamp a seek to the last readable millisecond. Pausing or seeking
    /// mid-buffer must never start the output clock before priming finishes.
    pub fn seek(&mut self, target: Duration) -> u32 {
        self.draining = None;
        self.primed = false;
        self.join_cursor = None;
        self.presented = false;
        self.phase = if self.requested {
            Phase::Buffering
        } else {
            Phase::Loading
        };
        let last = self
            .timeline
            .duration
            .saturating_sub(Duration::from_millis(1));
        self.timeline.seek(target.min(last))
    }

    /// Check startup watermarks before choosing a picture. An interleaved
    /// broadcast cannot wait for audio because it may never contain any.
    pub fn prepare(&mut self, queues: Buffers) -> bool {
        self.prepare_with_span(queues, 0.)
    }

    /// A finite seek can use a measured reserve shared by both tracks. Never
    /// take the length of one audio packet as evidence about the picture.
    pub(crate) fn prepare_with_span(&mut self, queues: Buffers, span: f64) -> bool {
        if self.primed {
            return true;
        }
        let required = if self.audio_only {
            queues.audio
        } else {
            queues.video
        };
        if required.finished && required.depth == 0 {
            self.phase = Phase::Empty;
            return false;
        }
        let covered = !self.live
            && !self.audio_only
            && queues.audio.depth >= 4
            && queues.video.depth >= 4
            && span >= 0.080 * self.timeline.rate.max(1.);
        if !covered && !self.enough_to_prime(queues) {
            return false;
        }
        if let Some(position) = self.join_cursor.take() {
            self.timeline.anchor.media = position;
        }
        self.primed = true;
        self.phase = Phase::Paused;
        true
    }

    fn enough_to_prime(&self, queues: Buffers) -> bool {
        (self.audio_only || queues.video.ready(if self.live { 4 } else { 2 }))
            && ((self.live && !self.audio_only) || queues.audio.ready(8))
    }

    /// Compensate for preparation time once, before the first picture and
    /// audio deadline after a remote seek. Never change a running clock.
    pub(crate) fn align_join(
        &mut self,
        queues: Buffers,
        target: Duration,
        elapsed: Duration,
        until: Duration,
    ) -> Option<Duration> {
        if self.primed || !self.requested || self.live || !self.enough_to_prime(queues) {
            return None;
        }
        let current = self.queue_position(Duration::ZERO);
        // A slow worker can spend most of a second just reaching its
        // first packet. Use the same two-second bound as follower samples.
        let delta = elapsed
            .min(Duration::from_secs(2))
            .mul_f64(self.timeline.rate);
        let limit = until
            .min(self.timeline.duration)
            .saturating_sub(Duration::from_millis(10));
        // Each pass estimates the same remote sample, never the offset
        // from the previous correction.
        let desired = target.saturating_add(delta).min(self.timeline.duration);
        let cursor = desired.min(limit).max(current);
        self.join_cursor = Some(cursor);
        Some(desired.saturating_sub(cursor))
    }

    /// Record the raw clock readings for this refresh before any picture is
    /// considered. `now` is the output clock and `steady` says whether it is
    /// running. Without a display reading, pictures fall back to `now`.
    pub fn observe(&mut self, now: Duration, refresh: Option<Refresh>, steady: bool) {
        if !steady
            || self
                .draining
                .as_ref()
                .is_some_and(|(_, until)| now >= *until)
        {
            self.draining = None;
        }
        let refresh = refresh.map(|mut sample| {
            if let Some(delay) = self.calibration {
                sample.latency = delay.as_secs_f64();
            }
            sample
        });
        self.pacer.observe(now, refresh, steady);
    }

    /// Recent callback cadence for a running display-driven clock.
    pub fn refresh_rate(&self) -> Option<f64> {
        self.pacer.deadline()?;
        self.pacer.interval().map(f64::recip)
    }

    /// Decide what to do with the oldest queued picture. With a display
    /// reading the picture is judged at the instant it would be seen. Allow
    /// a single preview after seeking across a gap in the timestamps. A
    /// discarded picture never counts as that preview.
    pub fn frame(
        &mut self,
        epoch: u32,
        now: Duration,
        pts: Duration,
        mut next: Option<Duration>,
    ) -> FrameAction {
        let delayed = now.saturating_sub(self.calibration.unwrap_or_default());
        if let Some((tail, _)) = &self.draining {
            return tail.frame(epoch, delayed, Duration::ZERO, pts, next);
        }
        let (now, early) = match self.pacer.deadline() {
            Some(seen) if self.phase == Phase::Playing => {
                let early = self.pacer.early(self.timeline.lead(seen, pts));
                // Compare both short and long measured routes at the same
                // audio block. Bound projection to the nearest refresh and
                // never paint past submitted audio. A pause at this instant
                // would otherwise retain a picture from the future.
                if self.calibration.is_some() {
                    (
                        seen.min(delayed).saturating_add(early).min(now),
                        Duration::ZERO,
                    )
                } else {
                    // When a change leaves one refresh per picture, two
                    // pictures can become due on this tick. Preserve the
                    // current one if the successor is only due at predicted
                    // paint time (within timestamp rounding). A genuinely
                    // late successor must still retire this picture.
                    if let (Some(successor), Some(interval)) = (next, self.pacer.interval())
                        && self.presented
                        && successor > pts
                        && ((successor - pts).as_secs_f64() / self.timeline.rate - interval).abs()
                            <= 0.001
                        && self.timeline.lead(seen, successor) >= -0.001
                    {
                        next = None;
                    }
                    (seen, early)
                }
            }
            _ if self.phase == Phase::Playing && self.calibration.is_some() => {
                (delayed, Duration::ZERO)
            }
            _ if self.phase == Phase::Playing && !self.live && self.start_lead > Duration::ZERO => {
                // While measuring the display, block rounding and submission
                // lead can put the next picture just inside the early window.
                // Permit an early draw but only discard for an already due
                // successor. Otherwise a single block can skip a whole frame.
                next = next.filter(|&time| time <= self.timeline.position(now));
                (now, UNPACED)
            }
            _ => (now, UNPACED),
        };
        match self.timeline.frame(epoch, now, early, pts, next) {
            FrameAction::Discard => FrameAction::Discard,
            FrameAction::Hold if self.presented => FrameAction::Hold,
            _ => {
                self.presented = true;
                FrameAction::Present
            }
        }
    }

    /// Advance within an existing decoder epoch while paused. The next
    /// timestamp comes from the picture queue, including on variable-rate media.
    pub(crate) fn step(&mut self, epoch: u32, pts: Duration) -> bool {
        if self.live
            || self.requested
            || !self.current(epoch)
            || self.phase != Phase::Paused
            || !self.presented
            || pts >= self.timeline.duration
        {
            return false;
        }
        self.draining = None;
        self.timeline.anchor.media = pts;
        true
    }

    /// After presentation, advance only when both active tracks have data.
    /// A track that has ended cannot starve the remaining one.
    pub fn advance(&mut self, now: Duration, queues: Buffers, output_ready: bool) {
        if !self.primed || !self.requested {
            return;
        }
        if !self.live && self.position(now) >= self.timeline.duration {
            // Keep the last pictures eligible until the last submitted audio
            // has reached the sink, including when both readers are finished.
            if output_ready
                && let Some(delay) = self.calibration
                && self.position(now.saturating_sub(delay)) < self.timeline.duration
            {
                return;
            }
            self.requested = false;
            self.stop(now, Phase::Ended);
        } else if !output_ready
            || (!self.audio_only && !queues.video.ready(1))
            || ((!self.live || self.audio_only) && !queues.audio.ready(1))
        {
            self.stop(now, Phase::Buffering);
        } else if self.phase != Phase::Playing {
            let start = if queues.audio.depth > 0 {
                self.audio_start(now)
            } else {
                now
            };
            self.timeline.set_running(start, true);
            self.phase = Phase::Playing;
        }
    }

    pub(crate) fn audio_end(&self) -> Option<Duration> {
        self.audio_end
    }

    pub(crate) fn set_audio_end(&mut self, end: Option<Duration>) {
        self.audio_end = self
            .duration()
            .map(|duration| end.unwrap_or(duration).min(duration));
    }

    /// Absolute output time to stop a buffer that straddles the endpoint.
    /// Use the same clock reading as the refresh that schedules it.
    pub fn audio_stop(&self, now: Duration) -> Option<f64> {
        let left = self.audio_end?.saturating_sub(self.queue_position(now));
        Some(self.audio_start(now).as_secs_f64() + left.as_secs_f64() / self.timeline.rate)
    }

    /// A positive offset is output seconds to wait. A negative offset is
    /// media seconds to trim. Stop scanning at the scheduling horizon.
    pub fn audio_offset(&self, now: Duration, pts: f64) -> Option<f64> {
        let position = self.position(now);
        if self
            .audio_end
            .is_some_and(|end| pts >= end.as_secs_f64() || position >= end)
        {
            return None;
        }
        let delta = pts - position.as_secs_f64();
        let wait = delta / self.timeline.rate;
        // File readers can keep decoding audio while the video queue is full.
        // Schedule existing buffers far enough ahead for a delayed host refresh.
        // Broadcasts interleave both tracks and keep the smaller live window.
        let horizon = if self.live { 0.35 } else { 0.75 };
        if !pts.is_finite() || wait > horizon {
            return None;
        }
        Some(if delta < 0.0 { delta } else { wait })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Duration as D;
    const ZERO: D = D::ZERO;

    fn buffered(video: usize, audio: usize) -> Buffers {
        Buffers {
            video: Queue {
                depth: video,
                finished: false,
            },
            audio: Queue {
                depth: audio,
                finished: false,
            },
        }
    }

    #[test]
    fn submission_lead_keeps_trim_and_stop_on_one_clock() {
        let ms = D::from_millis;
        let mut clock = Playback::audio_file(ms(2000)).with_start_lead(ms(10));
        clock.seek(ms(500));
        assert!(clock.prepare(buffered(0, 8)));
        clock.toggle(ms(200));
        let end = clock.audio_stop(ms(200));
        clock.advance(ms(200), buffered(0, 8), true);
        assert_eq!(clock.audio_start(ms(200)), ms(210));
        assert_eq!(clock.audio_offset(ms(200), 0.25), Some(-0.25));
        assert_eq!(clock.audio_stop(ms(205)), end);
        assert_eq!(end, Some(1.71));
        assert_eq!(clock.position(ms(205)), ms(500));
        assert!(clock.set_rate(ms(205), 2.));
        assert_eq!(clock.position(ms(210)), ms(500));
        assert_eq!(clock.position(ms(220)), ms(520));
        clock.toggle(ms(220));
        clock.toggle(ms(300));
        clock.advance(ms(300), buffered(0, 8), true);
        clock.toggle(ms(303));
        assert_eq!(clock.position(ms(350)), ms(520));
    }

    #[test]
    fn zero_delay_never_paints_past_an_immediate_pause() {
        let ms = D::from_millis;
        let mut clock = Playback::new(Some(ms(2000)));
        assert!(clock.calibrate(Some(0.)));
        let epoch = clock.seek(ZERO);
        assert!(clock.prepare(buffered(2, 8)));
        clock.toggle(ZERO);
        clock.advance(ZERO, buffered(2, 8), true);
        assert_eq!(clock.frame(epoch, ZERO, ZERO, None), FrameAction::Present);
        for n in 1..=30 {
            let time = ms(n * 16);
            clock.observe(
                time,
                Some(Refresh {
                    display: time,
                    wall: time,
                    latency: 0.1,
                }),
                true,
            );
        }
        let now = ms(480);
        assert!(clock.pacer.deadline().unwrap() > now);
        assert_eq!(clock.frame(epoch, now, ms(490), None), FrameAction::Hold);
        clock.toggle(now);
        assert_eq!(clock.frame(epoch, now, ms(490), None), FrameAction::Hold);
        assert!(!clock.needs_tick());
    }

    #[test]
    fn suspending_the_sink_cancels_the_paused_tail() {
        let mut clock = Playback::new(Some(D::from_secs(2)));
        assert!(clock.calibrate(Some(0.4)));
        clock.seek(ZERO);
        assert!(clock.prepare(buffered(2, 8)));
        clock.toggle(ZERO);
        clock.advance(ZERO, buffered(2, 8), true);
        let now = D::from_secs(1);
        clock.toggle(now);
        assert!(clock.needs_tick());
        clock.observe(now, None, false);
        assert!(!clock.needs_tick());
        assert_eq!(clock.position(now), now);
    }

    #[test]
    fn calibrated_pause_drains_only_the_submitted_interval() {
        let ms = D::from_millis;
        let mut clock = Playback::new(Some(ms(2000)));
        assert!(clock.calibrate(Some(0.12)));
        assert!(!clock.calibrate(Some(f64::NAN)));
        let epoch = clock.seek(ZERO);
        assert!(clock.prepare(buffered(2, 8)));
        clock.toggle(ZERO);
        clock.advance(ZERO, buffered(2, 8), true);
        clock.toggle(ms(1000));
        assert_eq!(clock.position(ms(1200)), ms(1000));
        assert!(!clock.requested());
        for stamp in [880, 920, 960, 1000] {
            assert!(clock.needs_tick());
            let now = ms(stamp + 120);
            clock.observe(now, None, true);
            assert_eq!(
                clock.frame(epoch, now, ms(stamp), Some(ms(stamp + 40))),
                FrameAction::Present
            );
            assert_eq!(
                clock.frame(epoch, now, ms(stamp + 40), None),
                FrameAction::Hold
            );
        }
        assert!(!clock.needs_tick());
        clock.toggle(ms(1200));
        clock.advance(ms(1200), buffered(2, 8), true);
        clock.toggle(ms(1500));
        assert!(clock.needs_tick());
        clock.seek(ms(700));
        assert!(clock.prepare(buffered(2, 8)));
        assert!(!clock.needs_tick());
        assert_eq!(
            clock.frame(epoch, ms(1500), ms(960), None),
            FrameAction::Discard
        );
    }

    #[test]
    fn calibrated_end_waits_for_the_last_picture_at_double_speed() {
        let ms = D::from_millis;
        let mut clock = Playback::new(Some(ms(2000)));
        assert!(clock.calibrate(Some(0.12)));
        assert!(clock.set_rate(ZERO, 2.));
        let epoch = clock.seek(ZERO);
        assert!(clock.prepare(buffered(2, 8)));
        clock.toggle(ZERO);
        clock.advance(ZERO, buffered(2, 8), true);
        clock.advance(ms(1000), buffered(0, 0), true);
        assert_eq!(clock.phase(), Phase::Playing);
        assert_eq!(
            clock.frame(epoch, ms(1100), ms(1960), None),
            FrameAction::Present
        );
        clock.advance(ms(1120), buffered(0, 0), true);
        assert_eq!(clock.phase(), Phase::Ended);
    }

    #[test]
    fn pause_while_waiting_for_new_readers_does_not_publish_a_stale_preview() {
        let mut clock = Playback::new(Some(D::from_secs(8)));
        clock.seek(ZERO);
        assert!(clock.prepare(buffered(2, 8)));
        clock.toggle(ZERO);
        clock.seek(D::from_secs(3));
        clock.toggle(ZERO);
        assert!(!clock.requested());
        assert_eq!(clock.phase(), Phase::Loading);
        assert!(!clock.prepare(buffered(0, 0)));
        assert_eq!(clock.phase(), Phase::Loading);
        assert!(clock.prepare(buffered(2, 8)));
        assert_eq!(clock.phase(), Phase::Paused);
        assert_eq!(clock.position(D::from_secs(2)), D::from_secs(3));
    }

    #[test]
    fn radio_waits_for_audio_and_freezes_at_underflow() {
        let mut clock = Playback::radio();
        clock.seek(ZERO);
        assert_eq!(clock.duration(), None);
        assert!(!clock.prepare(buffered(0, 7)));
        assert!(clock.prepare(buffered(0, 8)));
        clock.toggle(ZERO);
        clock.advance(ZERO, buffered(0, 8), true);
        clock.advance(D::from_secs(2), buffered(0, 0), true);
        assert_eq!(clock.phase(), Phase::Buffering);
        assert_eq!(clock.position(D::from_secs(6)), D::from_secs(2));
    }

    #[test]
    fn underflow_and_suspended_output_freeze_the_same_clock() {
        let mut player = Playback::new(Some(D::from_secs(12)));
        player.seek(ZERO);
        player.toggle(ZERO);
        assert!(!player.prepare(buffered(2, 7)));
        assert!(player.prepare(buffered(2, 8)));
        player.advance(ZERO, buffered(1, 8), true);
        player.advance(D::from_secs(1), buffered(1, 0), true);
        assert_eq!(player.phase(), Phase::Buffering);
        player.advance(D::from_secs(4), buffered(2, 8), false);
        assert_eq!(player.position(D::from_secs(6)), D::from_secs(1));
        player.advance(D::from_secs(6), buffered(2, 8), true);
        assert_eq!(player.position(D::from_secs(7)), D::from_secs(2));
    }

    #[test]
    fn late_first_picture_after_seek_is_previewed_only_once() {
        let mut player = Playback::new(Some(D::from_secs(5)));
        let old = player.seek(ZERO);
        let epoch = player.seek(D::from_secs(3));
        let next = D::from_secs(4);
        assert_eq!(player.frame(old, ZERO, next, None), FrameAction::Discard);
        assert_eq!(player.frame(epoch, ZERO, next, None), FrameAction::Present);
        assert_eq!(player.frame(epoch, ZERO, next, None), FrameAction::Hold);
    }

    #[test]
    fn ended_tracks_release_priming_and_replay_starts_a_new_epoch() {
        let mut player = Playback::new(Some(D::from_secs(4)));
        player.seek(D::MAX);
        assert_eq!(player.position(ZERO), D::from_millis(3999));
        let mut tail = buffered(1, 0);
        tail.video.finished = true;
        tail.audio.finished = true;
        assert!(player.prepare(tail));
        assert!(!player.needs_tick());
        player.toggle(ZERO);
        player.advance(ZERO, tail, true);
        player.advance(D::from_millis(2), tail, true);
        assert_eq!(player.phase(), Phase::Ended);
        assert!(!player.requested());
        assert!(player.toggle(D::from_secs(3)));
        player.seek(ZERO);
        assert_eq!(player.phase(), Phase::Buffering);
        tail.video.depth = 0;
        assert!(!player.prepare(tail));
        assert_eq!(player.phase(), Phase::Empty);
    }

    #[test]
    fn audio_files_prime_and_recover_without_a_video_reader() {
        let mut clock = Playback::audio_file(D::from_secs(5));
        clock.seek(ZERO);
        assert!(!clock.prepare(buffered(0, 7)));
        assert!(clock.prepare(buffered(0, 8)));
        clock.toggle(ZERO);
        clock.advance(ZERO, buffered(0, 8), true);
        clock.advance(D::from_secs(1), buffered(0, 0), true);
        assert_eq!(clock.phase(), Phase::Buffering);
        clock.advance(D::from_secs(2), buffered(0, 1), true);
        assert_eq!(clock.position(D::from_secs(3)), D::from_secs(2));
        clock.seek(D::from_secs(4));
        let mut tail = buffered(0, 1);
        tail.audio.finished = true;
        assert!(clock.prepare(tail));
        clock.advance(ZERO, tail, true);
        clock.advance(D::from_secs(1), tail, true);
        assert_eq!(clock.phase(), Phase::Ended);
        assert!(clock.toggle(D::from_secs(1)));
        clock.seek(ZERO);
        tail.audio.depth = 0;
        assert!(!clock.prepare(tail));
        assert_eq!(clock.phase(), Phase::Empty);
    }

    #[test]
    fn silent_broadcast_never_waits_for_audio() {
        let mut player = Playback::new(None);
        assert!(!player.prepare(buffered(3, 0)));
        assert!(player.prepare(buffered(4, 0)));
        player.toggle(ZERO);
        player.advance(ZERO, buffered(3, 0), true);
        assert_eq!(player.phase(), Phase::Playing);
    }

    #[test]
    fn file_end_and_section_limit_follow_seek_speed_and_delay() {
        let mut clock = Playback::new(Some(D::from_secs(3)));
        clock.seek(D::from_secs(2));
        clock.set_rate(ZERO, 2.);
        let at = D::from_secs(8);
        assert_eq!(clock.audio_stop(at), Some(8.5));
        assert_eq!(clock.audio_offset(at, 3.0), None);
        assert_eq!(clock.audio_offset(at, 2.95 + 0.2), None);
        clock.set_audio_end(Some(D::from_millis(2400)));
        assert_eq!(clock.audio_stop(at), Some(8.2));
        assert!(clock.audio_offset(at, 2.39).is_some());
        assert_eq!(clock.audio_offset(at, 2.4), None);
        clock.seek(D::from_millis(2410));
        assert_eq!(clock.audio_offset(at, 2.39), None);
        clock.set_audio_end(None);
        assert!(clock.audio_offset(at, 2.5).is_some());
        clock.set_audio_end(Some(D::from_secs(4)));
        assert_eq!(clock.audio_offset(at, 3.01), None);
        let mut live = Playback::new(None);
        live.set_audio_end(Some(D::ZERO));
        assert_eq!(live.audio_stop(at), None);
        assert_eq!(live.audio_offset(at, 0.1), Some(0.1));
    }

    #[test]
    fn file_scheduling_is_bounded_in_output_seconds() {
        let mut player = Playback::new(Some(D::from_secs(8)));
        for speed in [0.5, 1., 2.] {
            assert!(player.set_rate(ZERO, speed));
            assert_eq!(player.audio_offset(ZERO, 0.75 * speed), Some(0.75));
            assert_eq!(player.audio_offset(ZERO, 0.751 * speed), None);
        }
    }

    #[test]
    fn schedule_accounts_for_speed_and_negative_source_timestamps() {
        let mut player = Playback::new(None);
        player.set_rate(ZERO, 2.0);
        assert_eq!(player.audio_offset(ZERO, -0.01), Some(-0.01));
        assert_eq!(player.audio_offset(ZERO, 0.5), Some(0.25));
        assert_eq!(player.audio_offset(ZERO, 0.71), None);
        assert_eq!(player.audio_offset(ZERO, f64::NAN), None);
        player.set_rate(ZERO, 0.5);
        assert_eq!(player.audio_offset(ZERO, -0.125), Some(-0.125));
        assert_eq!(player.audio_offset(ZERO, 0.125), Some(0.25));
    }
}
