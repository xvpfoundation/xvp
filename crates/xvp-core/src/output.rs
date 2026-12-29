//! Decoded media for a single seek. The queue retains opaque platform
//! handles. Dropping a picture releases its frame and dropping a scheduled
//! audio handle stops playback. No pixel or sample data crosses this API.

use crate::FrameAction;
use crate::pacing::Refresh;
use crate::playback::{Buffers, Phase, Playback, Queue};
use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

/// Platform operations invoked during a refresh.
pub trait Output {
    /// A frame handle, released after presentation or discard.
    type Picture;
    /// Decoded sound that can be rescheduled at another speed.
    type Audio;
    /// A cancel-on-drop handle for a scheduled sound.
    type Scheduled;
    /// Output device failure.
    type Error;

    /// Paint one picture before releasing the handle.
    fn draw(&self, picture: &Self::Picture) -> Result<(), Self::Error>;

    /// Schedule audio at an absolute output time, skipping the initial
    /// `trim` seconds of media. Both arguments are in seconds.
    fn schedule(
        &self,
        audio: &Self::Audio,
        when: f64,
        trim: f64,
    ) -> Result<Self::Scheduled, Self::Error>;
}

struct Picture<V> {
    pts: Duration,
    frame: V,
}

struct Clip<A, S> {
    pts: f64,
    end: f64,
    buffer: A,
    scheduled: Option<S>,
}

/// Reasons to abandon a malformed or unbounded stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    /// The timestamp or sample duration cannot be represented.
    InvalidTime,
    /// The next live picture is too far from the previous timestamp.
    Discontinuity,
    /// A decoder continued to deliver frames beyond the reserved headroom.
    VideoOverflow,
    /// Audio has run too far ahead of video.
    AudioOverflow,
}

/// Reader backpressure and presentation for one seek epoch.
pub struct Presentation<O: Output> {
    epoch: u32,
    target: f64,
    origin: Option<f64>,
    live: bool,
    last_video: Option<f64>,
    cadence: VecDeque<i64>,
    content_rate: Option<f32>,
    indexed: Option<Duration>,
    displayed: Option<Duration>,
    previous: Option<Duration>,
    audio_origin: Option<f64>,
    audio_delay: f64,
    audio_tick: f64,
    pictures: VecDeque<Picture<O::Picture>>,
    sounds: VecDeque<Clip<O::Audio, O::Scheduled>>,
    video_done: bool,
    audio_seen: bool,
    audio_done: bool,
    dropped: u32,
    last_playing_tick: Option<Duration>,
    video_refill_until: Option<Duration>,
    joining: bool,
    join_deadline: Option<Duration>,
    join_refill_until: Option<Duration>,
    join_rechecked: bool,
}

impl<O: Output> Presentation<O> {
    /// A file provides its absolute time origin. A live response establishes
    /// its own origin at decode time, before the first picture is shown.
    pub fn new(epoch: u32, target: f64, origin: Option<f64>) -> Self {
        Self {
            epoch,
            target,
            origin,
            live: origin.is_none(),
            last_video: None,
            cadence: VecDeque::new(),
            content_rate: None,
            indexed: None,
            displayed: None,
            previous: None,
            audio_origin: None,
            audio_delay: 0.,
            audio_tick: 0.,
            pictures: VecDeque::new(),
            sounds: VecDeque::new(),
            video_done: false,
            audio_seen: false,
            audio_done: false,
            dropped: 0,
            last_playing_tick: None,
            video_refill_until: None,
            joining: false,
            join_deadline: None,
            join_refill_until: None,
            join_rechecked: false,
        }
    }

    /// Absolute timestamp at which the demuxer should start a file reader.
    /// Only the relative playhead is nonnegative. A transport stream spanning
    /// a timestamp wrap can begin several seconds before absolute time zero.
    pub fn start(&self) -> f64 {
        self.origin.unwrap_or_default() + self.target.max(0.)
    }

    /// A decoder can return sample durations with more precision than the
    /// container timestamps. Allow one tick of rounding between two packet
    /// edges, never more than a millisecond. Unknown clocks stay exact.
    pub fn set_audio_tick(&mut self, micros: f64) {
        if !self.live && !self.audio_seen && micros > 0. && micros <= 1000. {
            self.audio_tick = micros / 1e6;
        }
    }

    /// Shift audio in media seconds. Configure before starting the readers.
    pub fn set_audio_delay(&mut self, seconds: f64) -> bool {
        if self.live || !(-0.2..=0.2).contains(&seconds) || !self.sounds.is_empty() {
            return false;
        }
        self.audio_delay = seconds;
        true
    }

    /// An independent file keeps its own demux clock. Map its origin to
    /// media zero without moving the primary video's seek or presentation.
    pub fn set_audio_origin(&mut self, origin: f64) -> bool {
        if self.live || self.audio_seen || !origin.is_finite() {
            return false;
        }
        self.audio_origin = Some(origin);
        true
    }

    /// Seek earlier for delayed audio so samples that overlap the target survive.
    pub fn audio_start(&self) -> f64 {
        let origin = self.audio_origin.or(self.origin).unwrap_or_default();
        (origin + self.target.max(0.) - self.audio_delay).max(origin)
    }

    /// Last known preceding timestamp. With no history, seek to the final
    /// microsecond before this frame and let preroll find its predecessor.
    pub fn previous_frame(&self) -> Option<f64> {
        if self.live {
            return None;
        }
        let current = self.displayed?;
        let previous = self
            .previous
            .filter(|pts| *pts < current)
            .or_else(|| current.checked_sub(Duration::from_micros(1)))?;
        Some(previous.as_secs_f64())
    }

    /// Consume the next distinct presentation timestamp without reopening
    /// readers. Leave the picture for the normal draw path on the next refresh.
    pub fn step(&mut self, clock: &mut Playback) -> bool {
        let Some(current) = self.displayed else {
            return false;
        };
        let Some(next) = self.pictures.iter().find(|p| p.pts > current) else {
            return false;
        };
        clock.step(self.epoch, next.pts)
    }

    /// Advance only through continuous, already decoded media at a remote
    /// join. Return true to refill before the first draw. Readers may wake
    /// independently and the first two pictures rarely cover a cold join.
    pub fn align_join(&mut self, clock: &mut Playback, elapsed: Duration) -> bool {
        if self.live || self.displayed.is_some() || !clock.current(self.epoch) {
            return false;
        }
        self.joining = true;
        let Ok(target) = Duration::try_from_secs_f64(self.target) else {
            return false;
        };
        let current = clock.queue_position(Duration::ZERO).as_secs_f64();
        let mut until = Duration::ZERO;
        self.buffered(clock, Duration::ZERO, |range| {
            if range.start <= current + 0.001
                && let Ok(end) = Duration::try_from_secs_f64(range.end)
            {
                until = end;
            }
        });
        let Some(lag) = clock.align_join(self.buffers(), target, elapsed, until) else {
            return false;
        };
        // A busy worker may require several passes to cover a second of
        // media. Allow a short refill while the covering picture advances.
        // The overall deadline is fixed at the first opportunity to prime.
        let deadline = *self
            .join_deadline
            .get_or_insert_with(|| elapsed.saturating_add(Duration::from_millis(300)));
        let refill = self
            .join_refill_until
            .get_or_insert_with(|| elapsed.saturating_add(Duration::from_millis(120)));
        if lag <= Duration::from_millis(30) || elapsed >= deadline || until.is_zero() {
            return false;
        }
        if elapsed >= *refill {
            // After a blocked event loop, the refresh can run ahead of
            // already queued worker messages. Recheck a late video edge
            // once, within the original deadline. Never cross an audio gap.
            if self.join_rechecked
                || elapsed - *refill < Duration::from_millis(40)
                || self.video_done
                || self.pictures.back().is_none_or(|p| p.pts != until)
            {
                return false;
            }
            self.join_rechecked = true;
            *refill = elapsed.saturating_add(Duration::from_millis(35));
        }
        if clock.queue_position(Duration::ZERO).as_secs_f64() > current {
            *refill = elapsed.saturating_add(Duration::from_millis(120));
        }
        // Release obsolete pictures within the normal surface budget.
        // Retain the covering frame, including across a real sound gap.
        let position = clock.queue_position(Duration::ZERO);
        while self.pictures.get(1).is_some_and(|p| p.pts <= position) {
            self.previous = self.pictures.pop_front().map(|p| p.pts);
            self.dropped = self.dropped.saturating_add(1);
        }
        while self
            .sounds
            .front()
            .is_some_and(|c| c.end <= position.as_secs_f64())
        {
            self.sounds.pop_front();
        }
        true
    }

    /// Stop feeding the video decoder at the high watermark. In-flight
    /// pictures may still arrive while the host stops reading packets.
    pub fn video_room(&self) -> bool {
        self.pictures.len() < if self.live { 8 } else { 6 }
    }

    /// Permit one seven-picture refill before the first synchronized draw.
    /// Two retained pictures plus two transfers (four and three) fit the
    /// existing nine-surface ownership bound. A normal pull still stops at six.
    pub fn join_refill_room(&self) -> bool {
        self.join_deadline.is_some() && self.displayed.is_none() && self.pictures.len() <= 2
    }

    /// File audio readers are independent. A live reader cannot wait on
    /// audio because video packets may be behind it on the same connection.
    pub fn audio_room(&self) -> bool {
        self.live || self.sounds.len() < 48
    }

    /// Mark the video reader as drained after flushing its decoder.
    pub fn finish_video(&mut self) {
        self.video_done = true;
    }

    /// An absent or exhausted audio track must not stall video.
    pub fn finish_audio(&mut self) {
        self.audio_done = true;
    }

    /// Visit buffered intervals in media seconds, excluding consumed media
    /// and seek preroll. No allocation or media handles are needed. A picture
    /// covers the time until the next queued presentation timestamp.
    pub fn buffered(&self, clock: &Playback, now: Duration, mut emit: impl FnMut(Range<f64>)) {
        if !clock.current(self.epoch) || matches!(clock.phase(), Phase::Ended | Phase::Empty) {
            return;
        }
        let mut start = clock.queue_position(now).as_secs_f64();
        let mut limit = clock.duration().unwrap_or(Duration::MAX).as_secs_f64();
        let mut video_end = start;
        if !clock.audio_only() {
            let Some(first) = self
                .displayed
                .or_else(|| self.pictures.front().map(|p| p.pts))
            else {
                return;
            };
            start = start.max(first.as_secs_f64());
            video_end = self
                .pictures
                .back()
                .map_or(first, |p| p.pts)
                .as_secs_f64()
                .min(limit);
            if !self.video_done || self.live {
                limit = video_end;
            }
        }
        if start >= limit {
            return;
        }
        // A broadcast can carry video alone. As in Playback::advance,
        // interleaved audio cannot block its video cursor.
        if self.live {
            emit(start..limit);
            return;
        }

        // Intersect queued clips with the required video interval. Merge
        // timestamp rounding at millisecond precision, preserving real gaps.
        let mut pending: Option<Range<f64>> = None;
        for clip in &self.sounds {
            let next = clip.pts.max(start)..clip.end.min(limit);
            if next.start >= next.end {
                continue;
            }
            if let Some(range) = &mut pending {
                if next.start <= range.end + 0.001 {
                    range.end = range.end.max(next.end);
                    continue;
                }
                emit(range.clone());
            }
            pending = Some(next);
        }
        // A missing or shorter audio track lets the remaining video drain.
        // Likewise, audio can continue past a flushed video decoder.
        if self.audio_done && video_end > start {
            let tail = pending.get_or_insert(start..start);
            tail.end = tail.end.max(video_end);
        }
        if let Some(range) = pending {
            emit(range);
        }
    }

    fn timestamp(&mut self, micros: f64) -> Result<f64, QueueError> {
        if !micros.is_finite() {
            return Err(QueueError::InvalidTime);
        }
        let seconds = micros / 1e6;
        Ok(seconds - *self.origin.get_or_insert(seconds))
    }

    /// Retain the latest picture before the target, followed by every
    /// picture after it. This bounds preroll memory even on a long GOP.
    pub fn picture(&mut self, micros: f64, frame: O::Picture) -> Result<(), QueueError> {
        self.picture_with_previous(micros, frame, None)
    }

    /// A decoder can suppress earlier pictures during preroll. The absolute
    /// timestamp of the last suppressed frame preserves exact backward steps.
    pub fn picture_with_previous(
        &mut self,
        micros: f64,
        frame: O::Picture,
        previous: Option<f64>,
    ) -> Result<(), QueueError> {
        let mut pts = self.timestamp(micros)?;
        if self.live {
            if (pts - self.last_video.unwrap_or_default()).abs() > 3.0 {
                return Err(QueueError::Discontinuity);
            }
            // Audio can decode first while the video decoder primes. If
            // picture zero precedes that audio, clamping the first few
            // pictures to zero makes them replace each other. No sound can
            // be scheduled before the first live picture. Rebase once,
            // preserving the absolute deadlines of every queued block.
            if self.last_video.is_none() && pts < 0. {
                for clip in &mut self.sounds {
                    clip.pts -= pts;
                    clip.end -= pts;
                }
                self.origin = Some(micros / 1e6);
                pts = 0.;
            }
            self.last_video = Some(pts);
        } else if pts <= self.target {
            self.previous = self.pictures.pop_back().map(|p| p.pts);
            if self.previous.is_none()
                && self.displayed.is_none()
                && let Some(prior) = previous
            {
                self.previous = self
                    .timestamp(prior)
                    .ok()
                    .filter(|&time| time < pts)
                    .and_then(|time| Duration::try_from_secs_f64(time).ok());
            }
        }
        if self.pictures.len() >= 32 {
            return Err(QueueError::VideoOverflow);
        }
        let pts = Duration::try_from_secs_f64(pts.max(0.0)).map_err(|_| QueueError::InvalidTime)?;
        // Use decoder timestamps, independent of presentation skips. Wait
        // for a full window so millisecond 59.94 and 60 can be distinguished.
        if !self.live && pts.as_secs_f64() >= self.target {
            if self.cadence.len() == 48 {
                self.cadence.pop_front();
            }
            self.cadence.push_back(micros.round() as i64);
            if self.cadence.len() == 48 {
                self.content_rate = crate::pacing::content_rate(self.cadence.make_contiguous());
            }
        }
        self.pictures.push_back(Picture { pts, frame });
        Ok(())
    }

    /// Stable source frames per second in this seek epoch, before speed changes.
    pub fn content_rate(&self) -> Option<f32> {
        self.content_rate
    }

    /// A file index can confirm the seek picture before the decoder returns
    /// its successor. Use the same timestamp rounding as the picture queue.
    pub fn indexed_picture(&mut self, micros: f64) {
        self.indexed = self.origin.and_then(|origin| {
            let at = micros / 1e6 - origin;
            (at >= 0. && at <= self.target)
                .then(|| Duration::try_from_secs_f64(at).ok())
                .flatten()
        });
    }

    /// The frame covering a file seek, once the index, the next timestamp or
    /// end of input confirms it. Before the first timestamp, use the first frame.
    pub fn preview(&self) -> Option<&O::Picture> {
        if self.live {
            return None;
        }
        let newest = self.pictures.back()?;
        if !self.video_done
            && newest.pts.as_secs_f64() < self.target
            && self.indexed != Some(newest.pts)
        {
            return None;
        }
        self.pictures.front().map(|picture| &picture.frame)
    }

    /// Keep a clip that overlaps the target so the scheduler can trim its
    /// leading samples precisely. Decoder timestamps are in microseconds.
    pub fn sound(
        &mut self,
        micros: f64,
        duration: f64,
        buffer: O::Audio,
    ) -> Result<(), QueueError> {
        if !duration.is_finite() || duration <= 0.0 {
            return Err(QueueError::InvalidTime);
        }
        let mut pts = match self.audio_origin {
            Some(origin) if micros.is_finite() => micros / 1e6 - origin,
            Some(_) => return Err(QueueError::InvalidTime),
            None => self.timestamp(micros)?,
        } + self.audio_delay;
        // Anchor to the previous *sample* end, never add rounded packet
        // durations. A larger cut or an empty queue establishes a new anchor.
        if self.audio_tick > 0.
            && let Some(previous) = self.sounds.back()
            && (pts - previous.end).abs() <= self.audio_tick + 1e-10
        {
            pts = previous.end;
        }
        self.audio_seen = true;
        let end = pts + duration;
        if end <= self.target {
            return Ok(());
        }
        if self.sounds.len() >= 96 {
            return Err(QueueError::AudioOverflow);
        }
        self.sounds.push_back(Clip {
            pts,
            end,
            buffer,
            scheduled: None,
        });
        Ok(())
    }

    /// Change a file section without interrupting earlier scheduled sound.
    /// A clip crossing either the old or the new boundary needs a fresh stop
    /// time. A retired queue must never change the active transport.
    pub fn set_audio_end(&mut self, clock: &mut Playback, end: Option<Duration>) {
        if self.live || !clock.current(self.epoch) {
            return;
        }
        let previous = clock.audio_end();
        clock.set_audio_end(end);
        let current = clock.audio_end();
        if previous != current
            && let Some(bound) = previous.min(current)
        {
            self.video_refill_until = None;
            self.last_playing_tick = None;
            for clip in &mut self.sounds {
                if clip.end > bound.as_secs_f64() {
                    clip.scheduled = None;
                }
            }
        }
    }

    /// Cancel scheduled playback but retain the decoded audio for resume.
    pub fn silence(&mut self) {
        self.last_playing_tick = None;
        self.video_refill_until = None;
        for clip in &mut self.sounds {
            clip.scheduled = None;
        }
    }

    /// Forget queued sound so that the caller can supply it again, processed
    /// for another speed. Pictures and the state of both readers stay.
    pub fn clear_sound(&mut self) {
        self.silence();
        self.sounds.clear();
    }

    /// Seconds of media from the first queued sound to the last.
    pub fn sound_span(&self) -> f64 {
        match (self.sounds.front(), self.sounds.back()) {
            (Some(first), Some(last)) => last.end - first.pts,
            _ => 0.,
        }
    }

    fn buffers(&self) -> Buffers {
        Buffers {
            video: Queue {
                depth: self.pictures.len(),
                finished: self.video_done,
            },
            audio: Queue {
                depth: self.sounds.len(),
                finished: self.audio_done,
            },
        }
    }

    fn present(&mut self, clock: &mut Playback, now: Duration, output: &O) -> Result<(), O::Error> {
        while let Some(picture) = self.pictures.front() {
            let next = self.pictures.get(1).map(|p| p.pts);
            match clock.frame(self.epoch, now, picture.pts, next) {
                FrameAction::Hold => break,
                FrameAction::Discard => {
                    self.previous = Some(picture.pts);
                    self.dropped = self.dropped.saturating_add(1);
                    self.pictures.pop_front();
                }
                FrameAction::Present => {
                    output.draw(&picture.frame)?;
                    self.previous = self.previous.max(self.displayed);
                    self.displayed = Some(picture.pts);
                    self.pictures.pop_front();
                    // A second draw before paint would overwrite this one.
                    break;
                }
            }
        }
        Ok(())
    }

    fn schedule(&mut self, clock: &Playback, now: Duration, output: &O) -> Result<(), O::Error> {
        for clip in &mut self.sounds {
            if clip.scheduled.is_some() {
                continue;
            }
            let Some(offset) = clock.audio_offset(now, clip.pts) else {
                break;
            };
            let trim = (-offset).max(0.0);
            if trim < clip.end - clip.pts {
                let when = clock.audio_start(now).as_secs_f64() + offset.max(0.0);
                clip.scheduled = Some(output.schedule(&clip.buffer, when, trim)?);
            }
        }
        Ok(())
    }

    // A long gap between host callbacks can exhaust the picture queue before
    // the reader has a chance to refill it. Stopping scheduled audio on the
    // first callback would cut a playing tone in two. Leave that audio alone
    // briefly, only when it already covers the entire recovery interval.
    fn awaiting_video(&mut self, clock: &Playback, now: Duration) -> bool {
        const LATE: Duration = Duration::from_millis(100);
        const REFILL: Duration = Duration::from_millis(50);
        if self.live || clock.audio_only() || self.video_done || !self.pictures.is_empty() {
            self.video_refill_until = None;
            return false;
        }
        if let Some(deadline) = self.video_refill_until {
            return now < deadline;
        }
        let Some(last) = self.last_playing_tick else {
            return false;
        };
        if now.saturating_sub(last) < LATE {
            return false;
        }
        let deadline = now.saturating_add(REFILL);
        let target = clock.position(deadline);
        if clock
            .audio_stop(now)
            .is_none_or(|end| deadline.as_secs_f64() >= end)
        {
            return false;
        }
        let mut through = clock.position(now).as_secs_f64();
        for clip in &self.sounds {
            if clip.scheduled.is_none() || clip.pts > through + 0.000_002 {
                return false;
            }
            through = through.max(clip.end);
            if through >= target.as_secs_f64() {
                self.video_refill_until = Some(deadline);
                return true;
            }
        }
        false
    }

    /// Make all decisions for a display refresh using one clock sample.
    /// `ready` says whether the output clock is running, and `display`
    /// carries the display's timing when it drives this refresh. A stale
    /// reader cannot cause a new transport to start or stop.
    pub fn refresh(
        &mut self,
        clock: &mut Playback,
        now: Duration,
        ready: bool,
        mut display: Option<Refresh>,
        output: &O,
    ) -> Result<(), O::Error> {
        if !clock.current(self.epoch) {
            return Ok(());
        }
        // Only a finished file reader that never produced audio confirms
        // silent video. A drained queue can still be audible on the device.
        if !self.live
            && !clock.audio_only()
            && self.audio_done
            && !self.audio_seen
            && let Some(sample) = &mut display
        {
            sample.latency = 0.;
        }
        clock.observe(now, display, ready);
        if clock.phase() == Phase::Ended {
            return Ok(());
        }
        let position = clock.queue_position(now).as_secs_f64();
        while self.sounds.front().is_some_and(|clip| clip.end <= position) {
            self.sounds.pop_front();
        }
        // The picture on screen counts toward priming, but not toward
        // what remains to play once the clock starts.
        let mut buffers = self.buffers();
        buffers.video.depth += usize::from(self.displayed.is_some());
        let mut span = 0.;
        if self.target > 0.
            && !self.joining
            && !self.live
            && self.last_playing_tick.is_none()
            && clock.requested()
            && (4..8).contains(&buffers.audio.depth)
            && buffers.video.depth >= 4
        {
            self.buffered(clock, now, |range| {
                if range.start <= position + 0.001 {
                    span = range.end - position;
                }
            });
        }
        if !clock.prepare_with_span(buffers, span) {
            // A join can still move the target. An ordinary file seek can
            // show its confirmed picture while the sound fills up.
            if !self.joining
                && self.target > 0.
                && self.displayed.is_none()
                && self.preview().is_some()
            {
                self.present(clock, now, output)?;
            }
            return Ok(());
        }
        self.present(clock, now, output)?;
        let running = clock.phase() == Phase::Playing;
        if running && ready && self.awaiting_video(clock, now) {
            return Ok(());
        }
        clock.advance(now, self.buffers(), ready);
        if clock.phase() == Phase::Playing {
            self.last_playing_tick = Some(now);
            self.schedule(clock, now, output)?;
        } else if running {
            self.silence();
        }
        Ok(())
    }

    /// Number of pictures discarded since the previous read.
    pub fn take_dropped(&mut self) -> u32 {
        std::mem::take(&mut self.dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    // A native output using integer frame IDs. No browser types or media data.
    #[derive(Default)]
    struct Recorder(RefCell<Vec<u32>>);

    impl Output for Recorder {
        type Picture = u32;
        type Audio = ();
        type Scheduled = ();
        type Error = std::convert::Infallible;
        fn draw(&self, frame: &u32) -> Result<(), Self::Error> {
            self.0.borrow_mut().push(*frame);
            Ok(())
        }
        fn schedule(&self, _: &(), _: f64, _: f64) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[test]
    fn sample_clock_corrects_only_rounding_inside_the_declared_tick() {
        let duration = 1024. / 44100.;
        let mut queue = Presentation::<Recorder>::new(1, 0., Some(0.));
        queue.set_audio_tick(1000.);
        for n in 0..80 {
            let ideal = f64::from(n) * duration;
            queue
                .sound((ideal * 1000.).round() * 1000., duration, ())
                .unwrap();
            assert!((queue.sounds.back().unwrap().pts - ideal).abs() < 1e-10);
        }
        let cut = duration * 80. + 0.0011;
        queue.sound(cut * 1e6, duration, ()).unwrap();
        assert!((queue.sounds.back().unwrap().pts - cut).abs() < 1e-10);
        for tick in [0., f64::NAN, 1e6 / 48000., 1001.] {
            let mut queue = Presentation::<Recorder>::new(1, 0., Some(0.));
            queue.set_audio_tick(tick);
            queue.sound(0., duration, ()).unwrap();
            queue.sound(23000., duration, ()).unwrap();
            assert_eq!(queue.sounds.back().unwrap().pts, 0.023);
        }
    }

    #[test]
    fn replaced_sound_keeps_the_clock_running() {
        let (mut clock, mut queue) = file_with_audio(false);
        queue.picture(120_000., 2).unwrap();
        queue.finish_audio();
        assert!((queue.sound_span() - 1.).abs() < 1e-9);
        queue.clear_sound();
        assert_eq!(queue.sound_span(), 0.);
        // The caller supplies the rest again before the next refresh.
        for n in 4..40 {
            queue.sound(f64::from(n) * 25_000., 0.025, ()).unwrap();
        }
        queue
            .refresh(
                &mut clock,
                Duration::from_millis(100),
                true,
                None,
                &Recorder::default(),
            )
            .unwrap();
        assert_eq!(clock.phase(), Phase::Playing);
        assert!(queue.sounds.front().unwrap().scheduled.is_some());
    }

    fn file_with_audio(gap: bool) -> (Playback, Presentation<Recorder>) {
        let mut clock = Playback::new(Some(Duration::from_secs(5)));
        let mut queue = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        queue.picture(0., 0).unwrap();
        queue.picture(33_333., 1).unwrap();
        for n in 0..40 {
            if !gap || n != 19 {
                queue.sound(f64::from(n) * 25_000., 0.025, ()).unwrap();
            }
        }
        clock.toggle(Duration::ZERO);
        queue
            .refresh(&mut clock, Duration::ZERO, true, None, &Recorder::default())
            .unwrap();
        assert_eq!(clock.phase(), Phase::Playing);
        assert!(queue.sounds.back().unwrap().scheduled.is_none());
        (clock, queue)
    }

    #[test]
    fn only_a_continuous_reserve_on_both_tracks_can_restart_a_file_seek_early() {
        for (rate, gap, count, playing) in [
            (1., false, 6, true),
            (1., true, 6, false),
            (1., false, 3, false),
            (2., false, 6, false),
        ] {
            let mut clock = Playback::new(Some(Duration::from_secs(8)));
            let epoch = clock.seek(Duration::from_secs(5));
            let mut queue = Presentation::<Recorder>::new(epoch, 5., Some(0.));
            clock.set_rate(Duration::ZERO, rate);
            clock.toggle(Duration::ZERO);
            for n in 0..count {
                queue
                    .picture(5_000_000. + f64::from(n) * 16_667., n)
                    .unwrap();
            }
            for n in 0..5 {
                if !gap || n != 2 {
                    queue
                        .sound(5_000_000. + f64::from(n) * 20_000., 0.02, ())
                        .unwrap();
                }
            }
            queue
                .refresh(&mut clock, Duration::ZERO, true, None, &Recorder::default())
                .unwrap();
            assert_eq!(clock.phase() == Phase::Playing, playing);
        }
    }

    #[test]
    fn delayed_refresh_keeps_scheduled_sound_during_bounded_picture_refill() {
        let (mut clock, mut queue) = file_with_audio(false);
        let output = Recorder::default();
        for ms in [450, 480, 499] {
            queue
                .refresh(&mut clock, Duration::from_millis(ms), true, None, &output)
                .unwrap();
            assert_eq!(clock.phase(), Phase::Playing);
            assert!(queue.sounds.front().unwrap().scheduled.is_some());
        }
        queue
            .refresh(&mut clock, Duration::from_millis(500), true, None, &output)
            .unwrap();
        assert_eq!(clock.phase(), Phase::Buffering);
        assert!(queue.sounds.iter().all(|clip| clip.scheduled.is_none()));
        assert_eq!(
            clock.position(Duration::from_secs(3)),
            Duration::from_millis(500)
        );
    }

    #[test]
    fn a_second_late_refresh_cannot_renew_the_refill_interval() {
        let (mut clock, mut queue) = file_with_audio(false);
        let output = Recorder::default();
        for ms in [450, 900] {
            queue
                .refresh(&mut clock, Duration::from_millis(ms), true, None, &output)
                .unwrap();
        }
        // There is no independent host timer. Stop at this callback, never
        // rewind to the deadline and play a second copy of elapsed sound.
        assert_eq!(clock.phase(), Phase::Buffering);
        assert_eq!(
            clock.position(Duration::from_secs(3)),
            Duration::from_millis(900)
        );
        assert!(queue.video_refill_until.is_none());
        assert!(queue.sounds.iter().all(|clip| clip.scheduled.is_none()));
    }

    #[test]
    fn a_refilled_picture_queue_keeps_the_audio_clock_running() {
        let (mut clock, mut queue) = file_with_audio(false);
        let output = Recorder::default();
        queue
            .refresh(&mut clock, Duration::from_millis(450), true, None, &output)
            .unwrap();
        queue.picture(466_667., 2).unwrap();
        queue.picture(500_000., 3).unwrap();
        queue
            .refresh(&mut clock, Duration::from_millis(467), true, None, &output)
            .unwrap();
        assert_eq!(clock.phase(), Phase::Playing);
        assert_eq!(
            clock.position(Duration::from_millis(480)),
            Duration::from_millis(480)
        );
        assert_eq!(output.0.borrow().last(), Some(&2));
        assert!(queue.video_refill_until.is_none());
    }

    #[test]
    fn a_gap_short_tick_or_unavailable_output_cannot_defer_an_underflow() {
        for (gap, ms, ready) in [
            (true, 450, true),
            (false, 50, true),
            (false, 450, false),
            (false, 760, true),
        ] {
            let (mut clock, mut queue) = file_with_audio(gap);
            queue
                .refresh(
                    &mut clock,
                    Duration::from_millis(ms),
                    ready,
                    None,
                    &Recorder::default(),
                )
                .unwrap();
            assert_eq!(clock.phase(), Phase::Buffering);
            assert!(queue.sounds.iter().all(|clip| clip.scheduled.is_none()));
        }
    }

    #[test]
    fn pause_and_seek_retire_pending_picture_refill() {
        let (mut clock, mut queue) = file_with_audio(false);
        let output = Recorder::default();
        let now = Duration::from_millis(450);
        queue.refresh(&mut clock, now, true, None, &output).unwrap();
        assert!(queue.video_refill_until.is_some());
        clock.toggle(now);
        queue.silence();
        assert_eq!(clock.phase(), Phase::Paused);
        assert!(queue.video_refill_until.is_none());
        assert!(queue.sounds.iter().all(|clip| clip.scheduled.is_none()));
        clock.seek(Duration::from_secs(2));
        queue
            .refresh(&mut clock, Duration::from_millis(460), true, None, &output)
            .unwrap();
        assert_eq!(clock.phase(), Phase::Loading);
        assert_eq!(
            clock.position(Duration::from_secs(4)),
            Duration::from_secs(2)
        );
    }

    fn ranges(queue: &Presentation<Recorder>, clock: &Playback, second: u64) -> Vec<Range<f64>> {
        let mut result = Vec::new();
        queue.buffered(clock, Duration::from_secs(second), |r| result.push(r));
        result
    }

    #[test]
    fn external_sound_rebases_both_seek_and_presentation_to_the_primary_timeline() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        let mut q =
            Presentation::<Recorder>::new(clock.seek(Duration::from_secs(2)), 2., Some(-1.));
        assert!(!q.set_audio_origin(f64::NAN));
        assert!(q.set_audio_origin(3.5));
        assert!(q.set_audio_delay(0.125));
        assert_eq!(q.start(), 1.);
        assert_eq!(q.audio_start(), 5.375);
        q.picture(1e6, 0).unwrap();
        q.picture(1.5e6, 1).unwrap();
        q.sound(5.25e6, 0.125, ()).unwrap();
        assert!(q.sounds.is_empty());
        q.sound(5.375e6, 0.25, ()).unwrap();
        assert!(!q.set_audio_origin(0.));
        assert_eq!(ranges(&q, &clock, 0), [2.0..2.25]);
        let mut live = Presentation::<Recorder>::new(1, 0., None);
        assert!(!live.set_audio_origin(3.));
    }

    #[test]
    fn staggered_join_refills_without_compounding_the_correction() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        let mut q = Presentation::<Recorder>::new(clock.seek(Duration::from_secs(1)), 1., Some(0.));
        clock.toggle(Duration::ZERO);
        for i in 0..40 {
            q.sound(1e6 + f64::from(i) * 20_000., 0.02, ()).unwrap();
        }
        let mut next = 0;
        for (elapsed, end, wait, position) in [
            (260, 2, true, 1040),
            (300, 6, true, 1240),
            (330, 10, false, 1330),
        ] {
            for i in next..end {
                q.picture(1e6 + f64::from(i) * 50_000., i).unwrap();
            }
            next = end;
            assert_eq!(
                q.align_join(&mut clock, Duration::from_millis(elapsed)),
                wait
            );
            assert_eq!(
                clock.queue_position(Duration::ZERO),
                Duration::from_millis(position)
            );
            assert_eq!(clock.position(Duration::ZERO), Duration::from_secs(1));
            assert_eq!(q.video_room(), wait);
        }
        let output = Recorder::default();
        q.refresh(&mut clock, Duration::ZERO, true, None, &output)
            .unwrap();
        assert_eq!(clock.position(Duration::ZERO), Duration::from_millis(1330));
        assert_eq!(*output.0.borrow(), [6]);
        assert_eq!(q.take_dropped(), 6);
        assert_eq!(clock.phase(), Phase::Playing);
    }

    #[test]
    fn join_progress_belongs_to_the_queue_until_output_is_ready() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        let mut q = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        clock.toggle(Duration::ZERO);
        q.finish_audio();
        for i in 0..6 {
            q.picture(f64::from(i) * 50_000., i).unwrap();
        }
        let now = Duration::from_millis(400);
        assert!(q.align_join(&mut clock, now));
        assert_eq!(clock.position(now), Duration::ZERO);
        assert_eq!(clock.queue_position(now), Duration::from_millis(240));
        assert_eq!(clock.audio_stop(now), Some(8.16));
        // A newer seek discards both the reader cursor and its audio cutoff.
        clock.seek(Duration::from_secs(3));
        assert!(!q.align_join(&mut clock, now));
        assert_eq!(clock.queue_position(now), Duration::from_secs(3));
        assert_eq!(clock.audio_stop(now), Some(5.4));
        let out = Recorder::default();
        q.refresh(&mut clock, now, true, None, &out).unwrap();
        assert!(out.0.borrow().is_empty());
    }

    #[test]
    fn late_join_refresh_gives_pending_video_one_bounded_turn() {
        for delivered in [true, false] {
            let mut clock = Playback::new(Some(Duration::from_secs(8)));
            let mut q = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
            clock.toggle(Duration::ZERO);
            q.finish_audio();
            q.picture(0., 0).unwrap();
            q.picture(50_000., 1).unwrap();
            assert!(q.align_join(&mut clock, Duration::from_millis(300)));
            assert!(q.align_join(&mut clock, Duration::from_millis(510)));
            assert_eq!(
                clock.queue_position(Duration::ZERO),
                Duration::from_millis(40)
            );
            if delivered {
                for i in 2..=11 {
                    q.picture(f64::from(i) * 50_000., i).unwrap();
                    if !q.video_room() {
                        assert!(q.align_join(&mut clock, Duration::from_millis(515)));
                    }
                }
                assert!(!q.align_join(&mut clock, Duration::from_millis(530)));
                assert_eq!(
                    clock.queue_position(Duration::ZERO),
                    Duration::from_millis(530)
                );
            } else {
                assert!(!q.align_join(&mut clock, Duration::from_millis(545)));
                assert!(!q.align_join(&mut clock, Duration::from_millis(590)));
            }
        }
    }

    #[test]
    fn split_join_reserves_seven_slots_only_with_two_or_fewer_retained() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        let mut q = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        clock.toggle(Duration::ZERO);
        q.finish_audio();
        q.picture(0., 0).unwrap();
        q.picture(50_000., 1).unwrap();
        assert!(!q.join_refill_room());
        let elapsed = Duration::from_millis(300);
        assert!(q.align_join(&mut clock, elapsed));
        assert!(q.join_refill_room());
        for i in 2..6 {
            q.picture(f64::from(i) * 50_000., i).unwrap();
            assert!(!q.join_refill_room());
        }
        assert!(!q.video_room());
        assert!(q.align_join(&mut clock, elapsed));
        assert!(q.join_refill_room());
        q.picture(300_000., 6).unwrap();
        q.picture(350_000., 7).unwrap();
        assert!(!q.align_join(&mut clock, elapsed));
        q.refresh(&mut clock, Duration::ZERO, true, None, &Recorder::default())
            .unwrap();
        assert!(!q.join_refill_room());
    }

    #[test]
    fn slow_join_stops_refilling_after_three_hundred_milliseconds() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        let mut q = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        clock.toggle(Duration::ZERO);
        q.finish_audio();
        q.picture(0., 0).unwrap();
        for i in 1..=5 {
            q.picture(f64::from(i) * 50_000., i).unwrap();
            let elapsed = Duration::from_millis(750 + 75 * u64::from(i - 1));
            assert_eq!(q.align_join(&mut clock, elapsed), i < 5);
        }
        assert_eq!(
            clock.queue_position(Duration::ZERO),
            Duration::from_millis(240)
        );
        q.refresh(&mut clock, Duration::ZERO, true, None, &Recorder::default())
            .unwrap();
        assert_eq!(q.take_dropped(), 4);
    }

    #[test]
    fn joining_a_running_leader_accounts_for_decode_without_crossing_a_gap() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        let mut q = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        let delay = Duration::from_millis(200);
        for i in 0..6 {
            q.picture(f64::from(i) * 50_000., i).unwrap();
        }
        clock.toggle(Duration::ZERO);
        q.align_join(&mut clock, delay);
        assert_eq!(clock.position(delay), Duration::ZERO); // Unprimed audio
        for i in 0..20 {
            if i != 6 {
                q.sound(f64::from(i) * 20_000., 0.02, ()).unwrap();
            }
        }
        clock.toggle(Duration::ZERO);
        q.align_join(&mut clock, delay);
        assert_eq!(clock.position(delay), Duration::ZERO); // Cancelled
        clock.toggle(Duration::ZERO);
        assert!(q.align_join(&mut clock, delay));
        assert_eq!(clock.queue_position(delay), Duration::from_millis(110));
        assert!(!q.align_join(&mut clock, Duration::from_millis(320)));
        assert_eq!(clock.queue_position(delay), Duration::from_millis(110));
        let output = Recorder::default();
        q.refresh(&mut clock, delay, true, None, &output).unwrap();
        assert_eq!(*output.0.borrow(), [2]);
        assert_eq!(q.take_dropped(), 2);
        q.align_join(&mut clock, delay);
        assert_eq!(clock.position(delay), Duration::from_millis(110));
        clock.seek(Duration::from_secs(1));
        q.align_join(&mut clock, delay);
        assert_eq!(clock.position(delay), Duration::from_secs(1));
    }

    #[test]
    fn buffered_intersects_tracks_after_seek_and_preserves_audio_gaps() {
        let mut clock = Playback::new(Some(Duration::from_secs(30)));
        let epoch = clock.seek(Duration::from_secs(10));
        let mut queue = Presentation::<Recorder>::new(epoch, 10., Some(2.));
        queue.picture(11.9e6, 0).unwrap();
        queue.picture(13.5e6, 1).unwrap();
        assert!(ranges(&queue, &clock, 0).is_empty());
        queue.sound(11.75e6, 0.5, ()).unwrap();
        queue.sound(12.2505e6, 0.2495, ()).unwrap();
        queue.sound(13e6, 1., ()).unwrap();
        assert_eq!(ranges(&queue, &clock, 0), [10.0..10.5, 11.0..11.5]);
        queue.finish_video();
        assert_eq!(ranges(&queue, &clock, 0), [10.0..10.5, 11.0..12.0]);
        clock.seek(Duration::from_secs(20));
        assert!(ranges(&queue, &clock, 0).is_empty());
    }

    #[test]
    fn buffered_follows_the_playhead_and_stops_at_the_last_queued_picture() {
        let mut clock = Playback::new(Some(Duration::from_secs(60)));
        let mut queue = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        queue.picture(0., 0).unwrap();
        queue.picture(2e6, 1).unwrap();
        queue.finish_audio();
        queue.finish_video();
        clock.toggle(Duration::ZERO);
        queue
            .refresh(&mut clock, Duration::ZERO, true, None, &Recorder::default())
            .unwrap();
        assert_eq!(ranges(&queue, &clock, 1), [1.0..2.0]);
        assert!(ranges(&queue, &clock, 2).is_empty());
    }

    #[test]
    fn buffered_audio_uses_delayed_samples_and_trims_padding_at_eof() {
        let mut clock = Playback::audio_file(Duration::from_secs(2));
        let mut queue = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(5.));
        queue.finish_video();
        assert!(queue.set_audio_delay(0.125));
        queue.sound(5e6, 1., ()).unwrap();
        queue.sound(6e6, 1., ()).unwrap();
        queue.finish_audio();
        assert_eq!(ranges(&queue, &clock, 0), [0.125..2.0]);
        clock.toggle(Duration::ZERO);
        for sec in [0, 2] {
            queue
                .refresh(
                    &mut clock,
                    Duration::from_secs(sec),
                    true,
                    None,
                    &Recorder::default(),
                )
                .unwrap();
        }
        assert_eq!(clock.phase(), Phase::Ended);
        assert!(ranges(&queue, &clock, 2).is_empty());
    }

    #[test]
    fn live_preroll_keeps_video_before_the_first_decoded_audio_timestamp() {
        let mut clock = Playback::new(None);
        let mut queue = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., None);
        let output = Recorder::default();
        for micros in [63_000., 84_333.] {
            queue.sound(micros, 0.021333, ()).unwrap();
        }
        // The TS audio decoder delivered two blocks before WebCodecs
        // emitted its first picture. Both track origins must stay aligned.
        for n in 0..4 {
            queue.picture(21_333. + f64::from(n) * 41_667., n).unwrap();
        }
        queue
            .refresh(&mut clock, Duration::ZERO, true, None, &output)
            .unwrap();
        assert_eq!(*output.0.borrow(), [0]);
        assert_eq!(queue.take_dropped(), 0);
        assert_eq!(queue.pictures[0].pts, Duration::from_micros(41_667));
        assert!((queue.sounds[0].pts - 0.041667).abs() < 1e-9);
        assert!((queue.sounds[1].end - 0.084333).abs() < 1e-9);
        assert!(queue.sound(-1e6, 0.021333, ()).is_ok());
        assert_eq!(queue.sounds.len(), 2);
    }

    #[test]
    fn buffered_broadcast_uses_the_first_decoded_clock_and_does_not_require_audio() {
        let mut clock = Playback::new(None);
        let mut queue = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., None);
        queue.picture(950e6, 0).unwrap();
        assert!(ranges(&queue, &clock, 0).is_empty());
        queue.picture(950.5e6, 1).unwrap();
        assert_eq!(ranges(&queue, &clock, 0), [0.0..0.5]);
    }

    #[test]
    fn indexed_preview_does_not_wait_for_the_following_packet() {
        let mut queue = Presentation::<Recorder>::new(0, 0.1, Some(1.));
        queue.indexed_picture(1.04e6);
        queue.picture(1e6, 0).unwrap();
        assert_eq!(queue.preview(), None);
        queue.picture(1.04e6, 1).unwrap();
        assert_eq!(queue.preview(), Some(&1));
    }

    #[test]
    fn preview_uses_presentation_time_with_a_nonzero_origin() {
        let mut queue = Presentation::<Recorder>::new(0, 0.1, Some(1.));
        assert_eq!(queue.preview(), None);
        queue.picture(1e6, 0).unwrap();
        queue.picture(1.04e6, 1).unwrap();
        assert_eq!(queue.preview(), None);
        queue.picture(1.15e6, 2).unwrap();
        assert_eq!(queue.preview(), Some(&1));

        let mut tail = Presentation::<Recorder>::new(0, 5., Some(1.));
        tail.picture(5.96e6, 3).unwrap();
        tail.finish_video();
        assert_eq!(tail.preview(), Some(&3));
    }

    #[test]
    fn a_seek_shows_the_confirmed_picture_while_the_sound_is_still_on_its_way() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        clock.toggle(Duration::ZERO);
        let target = Duration::from_millis(1_025);
        let mut queue = Presentation::<Recorder>::new(clock.seek(target), 1.025, Some(0.));
        let recorder = Recorder::default();
        for n in 0..=2 {
            queue.picture(980_000. + f64::from(n) * 40_000., n).unwrap();
            queue
                .refresh(&mut clock, Duration::ZERO, true, None, &recorder)
                .unwrap();
            if n < 2 {
                assert!(recorder.0.borrow().is_empty());
            }
        }
        assert_eq!(*recorder.0.borrow(), [1]);
        assert_eq!(clock.phase(), Phase::Buffering);
        assert_eq!(clock.position(Duration::from_secs(1)), target);
        for n in 0..8 {
            queue
                .sound(1_025_000. + f64::from(n) * 25_000., 0.025, ())
                .unwrap();
        }
        queue
            .refresh(&mut clock, Duration::from_secs(1), true, None, &recorder)
            .unwrap();
        assert_eq!(*recorder.0.borrow(), [1]);
        assert_eq!(clock.phase(), Phase::Playing);
        assert!(queue.sounds.front().unwrap().scheduled.is_some());
    }

    #[test]
    fn software_preroll_keeps_the_previous_timestamp_for_an_off_grid_seek() {
        let mut clock = Playback::new(Some(Duration::from_secs(8)));
        let epoch = clock.seek(Duration::from_millis(5770));
        let mut queue = Presentation::<Recorder>::new(epoch, 5.77, Some(2.));
        queue
            .picture_with_previous(7_750_000., 1, Some(7_708_333.))
            .unwrap();
        queue.picture(7_791_667., 2).unwrap();
        queue.finish_audio();
        let recorder = Recorder::default();
        queue
            .refresh(&mut clock, Duration::ZERO, false, None, &recorder)
            .unwrap();
        assert_eq!(*recorder.0.borrow(), [1]);
        assert_eq!(queue.previous_frame(), Some(5.708333));
        assert!(queue.step(&mut clock));
        queue
            .refresh(&mut clock, Duration::ZERO, false, None, &recorder)
            .unwrap();
        assert_eq!(queue.previous_frame(), Some(5.75));
    }

    #[test]
    fn only_a_valid_earlier_preroll_timestamp_can_replace_the_step_fallback() {
        for prior in [f64::NAN, f64::INFINITY, -1_000_001., 0., 1.] {
            let mut clock = Playback::new(Some(Duration::from_secs(2)));
            let epoch = clock.seek(Duration::from_secs(1));
            let mut queue = Presentation::<Recorder>::new(epoch, 1., Some(-1.));
            queue.picture_with_previous(0., 1, Some(prior)).unwrap();
            queue.finish_video();
            queue.finish_audio();
            queue
                .refresh(
                    &mut clock,
                    Duration::ZERO,
                    false,
                    None,
                    &Recorder::default(),
                )
                .unwrap();
            assert_eq!(queue.previous_frame(), Some(0.999999));
        }
    }

    #[test]
    fn step_uses_distinct_pts_and_rejects_stale_epochs() {
        let mut clock = Playback::new(Some(Duration::from_secs(2)));
        let epoch = clock.seek(Duration::ZERO);
        let mut queue = Presentation::<Recorder>::new(epoch, 0., Some(1.));
        for (pts, id) in [(1e6, 0), (1.04e6, 1), (1.15e6, 2)] {
            queue.picture(pts, id).unwrap();
        }
        queue.finish_audio();
        let recorder = Recorder::default();
        for expected in [0, 40, 150] {
            if expected > 0 {
                assert!(queue.step(&mut clock));
            }
            queue
                .refresh(&mut clock, Duration::ZERO, false, None, &recorder)
                .unwrap();
            assert_eq!(
                clock.position(Duration::ZERO),
                Duration::from_millis(expected)
            );
        }
        assert_eq!(*recorder.0.borrow(), [0, 1, 2]);
        assert_eq!(queue.previous_frame(), Some(0.04));
        assert!(!queue.step(&mut clock));
        queue.picture(1.2e6, 3).unwrap();
        clock.seek(Duration::ZERO);
        assert!(!queue.step(&mut clock));
    }

    // Measure the draw time of a 250 ms picture on a 100 Hz display.
    // Leave the audio reader pending until the display clock has warmed up.
    fn second_draw_ms(live: bool, clip: Option<f64>, latency: f64) -> u64 {
        let mut clock = Playback::new((!live).then_some(Duration::from_secs(2)));
        let mut queue =
            Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., (!live).then_some(0.));
        let recorder = Recorder::default();
        for id in 0..4 {
            queue.picture(f64::from(id) * 250_000., id).unwrap();
        }
        clock.toggle(Duration::ZERO);
        for ms in (0..=600).step_by(10) {
            if ms == 120 {
                if let Some(duration) = clip {
                    queue.sound(0., duration, ()).unwrap();
                }
                queue.finish_audio();
            }
            let now = Duration::from_millis(ms);
            let display = Refresh {
                display: now,
                wall: now,
                latency,
            };
            queue
                .refresh(&mut clock, now, true, Some(display), &recorder)
                .unwrap();
            if recorder.0.borrow().len() == 2 {
                assert_eq!(*recorder.0.borrow(), [0, 1]);
                return ms - if live { 0 } else { 120 };
            }
        }
        panic!("second picture never drawn");
    }

    #[test]
    fn silent_files_ignore_device_latency_but_broadcasts_keep_it() {
        assert_eq!(second_draw_ms(false, None, 0.), 240);
        assert_eq!(second_draw_ms(false, None, 0.010), 240);
        assert_eq!(second_draw_ms(false, None, 0.150), 240);
        assert_eq!(second_draw_ms(true, None, 0.150), 390);
    }

    #[test]
    fn audio_latency_survives_reader_warmup_and_the_last_clip() {
        // The confirmed audio track retains its device compensation.
        assert_eq!(second_draw_ms(false, Some(1.), 0.010), 250);
        assert_eq!(second_draw_ms(false, Some(1.), 0.150), 390);
        // This clip leaves the queue at 200 ms but is audible until 350 ms.
        assert_eq!(second_draw_ms(false, Some(0.2), 0.150), 390);
    }

    #[test]
    fn a_repeated_startup_clock_does_not_skip_the_second_picture() {
        let mut clock = Playback::new(Some(Duration::from_secs(2)));
        let mut queue = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        let recorder = Recorder::default();
        for id in 0..9 {
            queue
                .picture((f64::from(id) * 1e6 / 60.).round(), id)
                .unwrap();
        }
        queue.sound(0., 2., ()).unwrap();
        queue.finish_audio();
        // 4K60 trace in microseconds. The preview warms the display estimate
        // before Web Audio reports running. Its first block spans two ticks.
        for display in [
            1_220_700, 1_237_400, 1_254_000, 1_270_700, 1_304_032, 1_320_700, 1_337_300, 1_354_000,
        ] {
            let time = Duration::from_micros(display);
            let sample = Refresh {
                display: time,
                wall: time,
                latency: 0.005333,
            };
            queue
                .refresh(&mut clock, Duration::ZERO, false, Some(sample), &recorder)
                .unwrap();
        }
        assert_eq!(*recorder.0.borrow(), [0]);
        clock.toggle(Duration::from_micros(5333));
        for (display, wall, audio, latency, last) in [
            (1_370_700, 1_371_400, 5_333, 0.005333, 0),
            (1_387_300, 1_389_600, 5_333, 0.005333, 0),
            (1_404_000, 1_404_300, 21_333, 0.032, 0),
            (1_420_700, 1_423_000, 42_667, 0.032, 1),
            (1_437_300, 1_438_300, 58_667, 0.032, 2),
            (1_454_000, 1_456_000, 74_667, 0.032, 3),
        ] {
            let sample = Refresh {
                display: Duration::from_micros(display),
                wall: Duration::from_micros(wall),
                latency,
            };
            queue
                .refresh(
                    &mut clock,
                    Duration::from_micros(audio),
                    true,
                    Some(sample),
                    &recorder,
                )
                .unwrap();
            assert_eq!(recorder.0.borrow().last(), Some(&last), "display {display}");
            assert_eq!(queue.take_dropped(), 0);
        }
        assert_eq!(*recorder.0.borrow(), [0, 1, 2, 3]);
    }

    /// Play 30 fps pictures against a 120 Hz display and an audio clock that
    /// advances 10 ms at a time. Return the refresh number at which each
    /// picture was drawn and the wall time of media position zero.
    fn drawn_at(paced: bool, latency: f64) -> (Vec<u32>, f64) {
        let mut clock = Playback::new(Some(Duration::from_secs(60)));
        let mut queue = Presentation::<Recorder>::new(clock.seek(Duration::ZERO), 0., Some(0.));
        let recorder = Recorder::default();
        let (mut pictures, mut sounds) = (0u32, 0u32);
        let mut draws = Vec::new();
        let mut now = Duration::ZERO;
        clock.toggle(now);
        for refresh in 0..600u32 {
            while queue.video_room() {
                queue
                    .picture(f64::from(pictures) / 30. * 1e6, pictures)
                    .unwrap();
                pictures += 1;
            }
            while queue.audio_room() {
                queue
                    .sound(f64::from(sounds) * 0.02 * 1e6, 0.02, ())
                    .unwrap();
                sounds += 1;
            }
            let wall = 5. + f64::from(refresh) / 120.;
            now = Duration::from_secs_f64((wall / 0.01).floor() * 0.01);
            let display = paced.then(|| Refresh {
                display: Duration::from_secs_f64(wall),
                wall: Duration::from_secs_f64(wall),
                latency,
            });
            queue
                .refresh(&mut clock, now, true, display, &recorder)
                .unwrap();
            // Pictures are numbered in order and none may be skipped.
            draws.resize(recorder.0.borrow().len(), refresh);
        }
        assert_eq!(queue.take_dropped(), 0);
        assert_eq!(
            *recorder.0.borrow(),
            (0..draws.len() as u32).collect::<Vec<_>>()
        );
        (draws, (now - clock.position(now)).as_secs_f64())
    }

    #[test]
    fn a_display_reading_gives_every_picture_the_same_number_of_refreshes() {
        // Skip the start, where the pacer is still measuring the display.
        let holds = |draws: &[u32]| -> Vec<u32> {
            draws[20..]
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .collect()
        };
        // Reading the block-based clock directly moves pictures between
        // neighbouring refreshes: three, four or five refreshes each.
        let (unpaced, _) = drawn_at(false, 0.);
        assert!(holds(&unpaced).iter().any(|&n| n != 4));
        let (paced, start) = drawn_at(true, 0.);
        assert!(holds(&paced).iter().all(|&n| n == 4), "{:?}", holds(&paced));
        // A picture is visible from the refresh after it is drawn, which is
        // within three quarters of a refresh of the moment it falls due.
        for (picture, refresh) in paced.iter().enumerate().skip(20) {
            let visible = 5. + f64::from(refresh + 1) / 120.;
            let due = start + picture as f64 / 30.;
            assert!((visible - due).abs() <= 0.76 / 120., "{picture}");
        }
        // Output latency delays every picture by the same amount.
        let (delayed, _) = drawn_at(true, 4. / 120.);
        for picture in 20..100 {
            assert_eq!(delayed[picture], paced[picture] + 4);
        }
    }

    #[test]
    fn both_readers_preserve_signed_timestamps_across_a_transport_wrap() {
        let origin = Some(-2.75);
        let mut opening = Presentation::<Recorder>::new(0, 0., origin);
        assert_eq!(opening.start(), -2.75);
        assert_eq!(opening.audio_start(), -2.75);
        // A delayed track may read earlier, but never before the source.
        assert!(opening.set_audio_delay(0.125));
        assert_eq!(opening.audio_start(), -2.75);

        for (target, absolute) in [(1., -1.75), (2.75, 0.), (3.25, 0.5)] {
            let mut queue = Presentation::<Recorder>::new(1, target, origin);
            assert_eq!(queue.start(), absolute);
            assert!(queue.set_audio_delay(0.125));
            assert_eq!(queue.audio_start(), absolute - 0.125);
            queue.sound(queue.audio_start() * 1e6, 0.02, ()).unwrap();
            queue.picture(queue.start() * 1e6, 7).unwrap();
            assert_eq!(queue.sounds[0].pts, target);
            assert_eq!(queue.pictures[0].pts.as_secs_f64(), target);
        }
    }

    #[test]
    fn delayed_audio_retains_overlapping_preroll() {
        let mut queue = Presentation::<Recorder>::new(1, 2., Some(1.));
        assert!(!queue.set_audio_delay(f64::NAN));
        assert!(queue.set_audio_delay(0.2));
        assert_eq!(queue.audio_start(), 2.8);
        queue.sound(2.85e6, 0.02, ()).unwrap();
        assert!((queue.sounds[0].pts - 2.05).abs() < 1e-6);
        assert!(!queue.set_audio_delay(-0.2));
    }

    #[test]
    fn long_preroll_keeps_only_the_last_picture_before_a_seek() {
        let mut clock = Playback::new(Some(Duration::from_secs(60)));
        let epoch = clock.seek(Duration::from_secs(20));
        let mut queue = Presentation::<Recorder>::new(epoch, 20.0, Some(12.0));
        assert_eq!(queue.start(), 32.0);
        for id in 0..=2001 {
            queue.picture(12e6 + f64::from(id) * 10000.0, id).unwrap();
        }
        assert_eq!(queue.buffers().video.depth, 2);
        queue.finish_audio();
        let recorder = Recorder::default();
        queue
            .refresh(&mut clock, Duration::ZERO, false, None, &recorder)
            .unwrap();
        assert_eq!(*recorder.0.borrow(), [2000]);
    }

    #[test]
    fn a_live_timeline_uses_one_origin_for_both_tracks() {
        let mut queue = Presentation::<Recorder>::new(1, 0., None);
        queue.sound(12e6, 0.2, ()).unwrap();
        queue.picture(12.1e6, 1).unwrap();
        assert_eq!(queue.pictures[0].pts, Duration::from_millis(100));
        assert_eq!(queue.picture(8e6, 2), Err(QueueError::Discontinuity));
        assert_eq!(queue.sound(f64::NAN, 0.2, ()), Err(QueueError::InvalidTime));
    }

    #[test]
    fn decoder_bursts_have_a_hard_limit_beyond_the_high_watermark() {
        let mut queue = Presentation::<Recorder>::new(1, 0., None);
        for index in 0..32 {
            queue.picture(f64::from(index) * 10000., index).unwrap();
        }
        assert!(!queue.video_room());
        assert_eq!(queue.picture(330000., 33), Err(QueueError::VideoOverflow));
        for index in 0..96 {
            queue.sound(f64::from(index) * 10000., 0.01, ()).unwrap();
        }
        assert_eq!(
            queue.sound(960000., 0.01, ()),
            Err(QueueError::AudioOverflow)
        );
    }
}
