//! Lifecycle of one streaming source. Reopening its connection preserves
//! playback intent, decoder fallback and the rolling retry budget. A live
//! source rejoins at its edge. A finite one resumes where it stopped.
//! The host performs I/O only in response to a returned [Command].

use crate::recovery::{Health, Progress, Recovery, is_brief, permanent};
use std::time::Duration;

/// Connection state reported to the controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    /// Opening a source for the first time.
    #[default]
    Loading,
    /// The user paused, possibly while disconnected.
    Paused,
    /// A play request is waiting for output.
    Buffering,
    /// Output is advancing.
    Playing,
    /// A retry is scheduled or a new connection is starting.
    Reconnecting,
    /// A finite stream finished naturally.
    Ended,
    /// The session cannot continue.
    Error,
}

/// An effect to run after committing a state transition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    /// No new I/O is needed.
    None,
    /// Start the current output device.
    Play,
    /// Pause a connected device and cancel monitoring.
    Pause,
    /// Drop the current connection and cancel any pending timer.
    Disconnect,
    /// Open a new connection immediately.
    Open,
    /// Close the connection and schedule the next attempt.
    Wait(Duration),
    /// The error is terminal.
    Fail,
    /// No further attempts are allowed in the rolling window.
    Exhausted,
}

/// How far behind the place where a decoder gave up to go on, each time that it
/// does. At first not at all, because the next download can be whole.
const DETOURS: [Duration; 4] = [
    Duration::ZERO,
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(12),
];
/// So little of a film is not worth another connection.
const REST: Duration = Duration::from_millis(500);
/// A decoder that gives up this soon does so for the same reason.
const SAME: Duration = Duration::from_secs(20);

/// A broadcast that was paused for longer than this has fallen too far behind. For a
/// shorter time, what waits on the connection is worth more than a new one.
const BEHIND: Duration = Duration::from_secs(3);

/// How much media an output may refuse, without steady playback in between,
/// before the stream as a whole is at fault.
const REFUSALS: u32 = 8;

/// State and retry policy for one live or on-demand streaming URL.
#[derive(Default)]
pub struct Session {
    state: State,
    requested: bool,
    ready: bool,
    live: bool,
    disconnected: bool,
    attempts: u32,
    endpoint: u8,
    switch_pending: bool,
    budget: Recovery,
    progress: Progress,
    resume: Option<Duration>,
    /// Where a decoder first gave up, and how often it has since.
    broken: Option<(Duration, usize)>,
    /// How much media the output refused since playback was last steady.
    refusals: u32,
    /// Whether the live source keeps nothing that a viewer could go back to.
    broadcast: bool,
    /// When playback stopped for a viewer who paused.
    paused: Option<Duration>,
}

impl Session {
    /// Current user-visible status.
    pub fn state(&self) -> State {
        self.state
    }

    /// Whether a play request is still in effect.
    pub fn requested(&self) -> bool {
        self.requested
    }

    /// Stay interactive during network retries after the first picture.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Whether this presentation can be rejoined at the live edge.
    pub fn live(&self) -> bool {
        self.live
    }

    /// A manifest may change from a live window to a completed presentation.
    pub fn set_live(&mut self, live: bool) {
        self.live = live;
    }

    /// Where a replacement connection to a finite presentation must start.
    /// Set by an interruption and cleared once output advances again. A live
    /// presentation has none and rejoins at its edge.
    pub fn resume(&self) -> Option<Duration> {
        self.resume
    }

    /// A seek while disconnected moves the point where playback resumes.
    pub fn relocate(&mut self, position: Duration) {
        if self.resume.is_some() {
            self.resume = Some(position);
        }
    }

    /// Count connection attempts, excluding the initial load and decoder changes.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// Zero for the primary, otherwise the selected backup in host order.
    pub fn endpoint(&self) -> u8 {
        self.endpoint
    }

    /// Use a shorter deadline once the stream has proven playable. A backup of one
    /// that never opened has as much time as that one.
    pub fn open_timeout(&self) -> Duration {
        let proven = self.ready && self.state == State::Reconnecting;
        Duration::from_secs(if proven { 8 } else { 20 })
    }

    /// The first picture of this connection is available.
    pub fn loaded(&mut self, now: Duration) -> Command {
        self.loaded_as(now, self.live)
    }

    /// Accept a native reader's live/finite classification together with
    /// readiness. Late callbacks must not change how a retry is resumed.
    pub fn loaded_as(&mut self, now: Duration, live: bool) -> Command {
        // Waiting and opening share a UI state. Only retry() can move
        // from the former to the latter. An earlier reader may still fire.
        if self.disconnected || !matches!(self.state, State::Loading | State::Reconnecting) {
            return Command::None;
        }
        self.live = live;
        self.ready = true;
        self.disconnected = false;
        self.broadcast = false;
        if self.requested {
            // Opening a replacement may itself take longer than the stall
            // deadline. Start the new observation window on the play command.
            self.progress = Progress::new(now, Duration::ZERO);
            self.state = State::Buffering;
            Command::Play
        } else {
            self.state = State::Paused;
            Command::None
        }
    }

    /// The live source that was just opened has no window, only what the server sends
    /// now. After a longer pause its connection holds old media, and the next play
    /// opens another one.
    pub fn joined_broadcast(&mut self, now: Duration) {
        self.broadcast = true;
        self.paused = (!self.requested).then_some(now);
    }

    /// The device lost its network, or has one again. Meanwhile a stream that played is
    /// not given up, and it goes on as soon as the network is back.
    pub fn network(&mut self, now: Duration, away: bool) -> Command {
        let waits = self.disconnected && self.state == State::Reconnecting;
        if self.budget.network(away) && waits {
            self.retry(now)
        } else {
            Command::None
        }
    }

    /// An active presentation can acquire a finite duration at the end of
    /// an event broadcast. Only the current, connected reader can report
    /// that change. It must not restart playback or spend a retry.
    pub fn finish_broadcast(&mut self) {
        if self.ready
            && !self.disconnected
            && matches!(
                self.state,
                State::Paused | State::Buffering | State::Playing
            )
        {
            self.live = false;
        }
    }

    /// Reopen the same source with a different video decoder. This is a
    /// capability failure, independent of the network retry budget.
    pub fn fallback(&mut self) {
        if self.state == State::Error || self.disconnected {
            return;
        }
        self.ready = false;
        self.state = State::Loading;
    }

    /// Pause cancels a pending retry. Resuming a disconnected stream opens a
    /// new connection. That one is free, because the viewer asked for it.
    /// [`Command::Open`] can also come while a broadcast is connected.
    pub fn toggle(&mut self, now: Duration) -> Command {
        if !self.ready || self.state == State::Error {
            return Command::None;
        }
        self.requested = !self.requested;
        if !self.requested {
            self.disconnected |= self.state == State::Reconnecting;
            self.state = State::Paused;
            self.paused = Some(now);
            if self.disconnected {
                Command::Disconnect
            } else {
                Command::Pause
            }
        } else if !self.disconnected && self.state == State::Reconnecting {
            // The source opens for a viewer who was paused. It plays once it is there.
            Command::None
        } else if self.disconnected {
            if self.state == State::Ended {
                // Like any other film that is over, it begins again.
                self.resume = Some(Duration::ZERO);
            }
            self.reopen()
        } else if self.is_behind(now) {
            self.reopen()
        } else {
            self.progress = Progress::new(now, Duration::ZERO);
            self.state = State::Buffering;
            Command::Play
        }
    }

    /// Whether a paused broadcast went on for too long without its viewer.
    fn is_behind(&self, now: Duration) -> bool {
        let late = |since: Duration| now.saturating_sub(since) > BEHIND;
        self.live && self.broadcast && self.paused.is_some_and(late)
    }

    /// Ignore stale device callbacks after a pause or disconnect.
    pub fn playing(&mut self, now: Duration, position: Duration) -> bool {
        if self.state != State::Buffering || !self.requested || !self.ready {
            return false;
        }
        self.state = State::Playing;
        self.progress = Progress::new(now, position);
        self.resume = None;
        self.live
    }

    /// A temporary underflow keeps the watchdog and play request active.
    pub fn waiting(&mut self) {
        if self.requested && self.state == State::Playing {
            self.state = State::Buffering;
        }
    }

    /// Check progress against an independent clock. A timer firing after a
    /// pause cannot cause a new connection.
    ///
    /// Only a live playhead can stall. A finite one that stops is buffering,
    /// and its reader reports a lost source itself. Sustained progress resets
    /// the backoff for both.
    pub fn stalled(&mut self, now: Duration, position: Duration) -> bool {
        if !matches!(self.state, State::Playing | State::Buffering) {
            return false;
        }
        match self.progress.observe(now, position) {
            Health::Healthy => {
                self.budget.recovered(now);
                self.refusals = 0;
            }
            Health::Stalled => return self.live,
            Health::Pending => {}
        }
        false
    }

    /// Seeking away from the end makes a finite item playable at the new position.
    pub fn repositioned(&mut self) {
        if self.state == State::Ended {
            self.state = State::Paused;
        }
    }

    /// A finite presentation can replay from its beginning. A live one
    /// should reconnect when the server closes its response.
    pub fn ended(&mut self, now: Duration) -> Command {
        if !matches!(
            self.state,
            State::Paused | State::Buffering | State::Playing
        ) || self.disconnected
        {
            return Command::None;
        }
        if self.live {
            return self.interrupted(now, None, Duration::ZERO);
        }
        self.requested = false;
        self.resume = None;
        self.state = State::Ended;
        Command::None
    }

    fn fail(&mut self, command: Command) -> Command {
        self.requested = false;
        self.ready = false;
        self.resume = None;
        self.state = State::Error;
        command
    }

    /// The decoder rejected the media. A live presentation continues on a new
    /// connection with newer media. A finite one is loaded again, and then goes
    /// on behind the broken place. If nothing plays there either, the error is
    /// final. If the film has nothing behind it, up to its `end` if the host knows
    /// that, it is over.
    pub fn rejected(
        &mut self,
        now: Duration,
        position: Duration,
        end: Option<Duration>,
    ) -> Command {
        if self.state == State::Ended {
            return Command::None;
        }
        if self.live {
            return self.interrupted(now, None, Duration::ZERO);
        }
        let near = |(place, _): &(Duration, usize)| position.abs_diff(*place) <= SAME;
        let (place, times) = self.broken.filter(near).unwrap_or((position, 0));
        let Some(detour) = DETOURS.get(times) else {
            return self.fail(Command::Fail);
        };
        let next = place + *detour;
        if times > 0 && self.ready && end.is_some_and(|end| next + REST >= end) {
            self.requested = false;
            self.disconnected = true;
            self.resume = end;
            self.state = State::Ended;
            return Command::Disconnect;
        }
        self.broken = Some((place, times + 1));
        self.resume = Some(next);
        match self.interrupted(now, None, position) {
            // The viewer has to know that the media is at fault.
            Command::Exhausted => Command::Fail,
            command => command,
        }
    }

    /// The output refused a piece of media and lost everything that it had. The
    /// host knows which piece, so a new connection can load it again or do
    /// without it. The network is fine, so there is nothing to wait for.
    pub fn refused(&mut self, position: Duration) -> Command {
        if self.disconnected || matches!(self.state, State::Error | State::Ended) {
            return Command::None;
        }
        self.refusals += 1;
        if self.refusals > REFUSALS {
            return self.fail(Command::Fail);
        }
        if self.ready {
            self.state = State::Reconnecting;
            if !self.live {
                self.resume.get_or_insert(position);
            }
        }
        self.attempts = self.attempts.saturating_add(1);
        Command::Open
    }

    /// Decide whether a lost connection can be recovered. Access failures
    /// and missing resources never incur repeated network requests, and a
    /// source that never produced a picture is not retried. `position` is
    /// the playhead, where a finite presentation resumes.
    pub fn interrupted(
        &mut self,
        now: Duration,
        status: Option<u16>,
        position: Duration,
    ) -> Command {
        if !self.ready || permanent(status) {
            return self.fail(Command::Fail);
        }
        if !self.live {
            // A second failure before output advances keeps the first position.
            self.resume.get_or_insert(position);
        }
        self.disconnected = true;
        if !self.requested {
            self.state = State::Paused;
            return Command::Disconnect;
        }
        let Some(delay) = self.budget.delay(now) else {
            return self.fail(Command::Exhausted);
        };
        self.state = State::Reconnecting;
        Command::Wait(delay)
    }

    /// Opt in to a host-selected backup after a transient server error or
    /// silence. Never infer permission from a parser error, denied access or
    /// missing status. A new endpoint shares the original retry budget.
    /// Before readiness it may open without a play request.
    ///
    /// Only the host's own clock can tell that a source is `silent`. It ran out
    /// before the source opened or answered a request, or a live playhead stood
    /// still for too long. That is what a status of 408 or 504 says, without
    /// anybody there to send it. Whoever denies access sends an answer.
    pub fn interrupted_with_backup(
        &mut self,
        now: Duration,
        status: Option<u16>,
        position: Duration,
        silent: bool,
        backups: u8,
    ) -> Command {
        if self.disconnected || matches!(self.state, State::Error | State::Ended) {
            return Command::None;
        }
        let eligible = self.endpoint < backups.min(2)
            && (status.is_some_and(is_brief) || (silent && status.is_none()));
        if !eligible {
            return self.interrupted(now, status, position);
        }
        if self.ready {
            let action = self.interrupted(now, status, position);
            self.switch_pending = matches!(action, Command::Wait(_) | Command::Disconnect);
            return action;
        }
        let Some(delay) = self.budget.delay(now) else {
            return self.fail(Command::Exhausted);
        };
        self.switch_pending = true;
        self.disconnected = true;
        self.state = State::Reconnecting;
        Command::Wait(delay)
    }

    /// A viewer who does not play goes to a position after the connection was given up.
    /// That is a reason to open the source again. It costs nothing of the budget, because
    /// nothing tries again by itself afterwards.
    pub fn revisit(&mut self, position: Duration) -> Command {
        if !self.disconnected || !self.ready || self.requested || self.state != State::Paused {
            return Command::None;
        }
        if std::mem::take(&mut self.switch_pending) {
            self.endpoint += 1;
        }
        self.resume = Some(position);
        self.attempts = self.attempts.saturating_add(1);
        self.state = State::Reconnecting;
        self.disconnected = false;
        Command::Open
    }

    /// Charge the budget only when a replacement connection actually opens.
    pub fn retry(&mut self, now: Duration) -> Command {
        if !self.disconnected || (!self.requested && (self.ready || !self.switch_pending)) {
            return Command::None;
        }
        if self.budget.delay(now).is_none() {
            return self.fail(Command::Exhausted);
        }
        self.budget.started(now);
        self.reopen()
    }

    fn reopen(&mut self) -> Command {
        if std::mem::take(&mut self.switch_pending) {
            self.endpoint += 1;
        }
        self.attempts = self.attempts.saturating_add(1);
        self.state = State::Reconnecting;
        self.disconnected = false;
        Command::Open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Duration as D;
    const NOW: D = D::ZERO;

    fn active() -> Session {
        let mut session = Session::default();
        session.set_live(true);
        assert_eq!(session.loaded(NOW), Command::None);
        assert_eq!(session.toggle(NOW), Command::Play);
        assert!(session.playing(NOW, NOW));
        session
    }

    #[test]
    fn a_paused_viewer_opens_the_source_again_by_going_somewhere() {
        let mut session = active();
        session.set_live(false);
        assert_eq!(session.revisit(NOW), Command::None);
        assert!(matches!(
            session.interrupted(NOW, None, NOW),
            Command::Wait(_)
        ));
        // Somebody who plays has a retry on its way.
        assert_eq!(session.revisit(NOW), Command::None);
        assert_eq!(session.toggle(NOW), Command::Disconnect);
        let there = D::from_secs(40);
        assert_eq!(session.revisit(there), Command::Open);
        assert_eq!(session.state(), State::Reconnecting);
        assert_eq!(session.resume(), Some(there));
        assert_eq!(session.revisit(there), Command::None);
        // It fails again, and nothing follows by itself.
        assert_eq!(session.interrupted(NOW, None, there), Command::Disconnect);
        assert_eq!(session.retry(NOW), Command::None);
        assert_eq!(session.revisit(there), Command::Open);
        // Who presses play meanwhile waits for the same connection.
        assert_eq!(session.toggle(NOW), Command::None);
        assert_eq!(session.loaded(NOW), Command::Play);
    }

    #[test]
    fn backups_keep_the_start_paused_and_pay_for_actual_opens_only() {
        let mut session = Session::default();
        for index in 0..2 {
            let at = D::from_secs(index * 3);
            let delay = D::from_secs(index + 1);
            let failed = session.interrupted_with_backup(at, Some(503), NOW, false, 3);
            assert_eq!(failed, Command::Wait(delay));
            assert_eq!(u64::from(session.endpoint()), index);
            assert_eq!(session.retry(at + delay), Command::Open);
            assert_eq!(session.retry(at + delay), Command::None);
            assert_eq!(u64::from(session.attempts()), index + 1);
        }
        assert_eq!(session.endpoint(), 2);
        assert_eq!(session.loaded(D::from_secs(8)), Command::None);
        assert_eq!(session.state(), State::Paused);
    }

    #[test]
    fn backups_do_not_mask_denials_or_bad_inputs() {
        for status in [None, Some(401), Some(403), Some(404), Some(429)] {
            let mut session = Session::default();
            assert_eq!(
                session.interrupted_with_backup(NOW, status, NOW, false, 1),
                Command::Fail
            );
            assert_eq!(session.retry(NOW), Command::None);
            assert_eq!(session.endpoint(), 0);
        }
    }

    #[test]
    fn backups_take_over_from_a_server_that_is_silent() {
        // It never opened. Nobody has to press play for the next one.
        let mut session = Session::default();
        let mut at = session.open_timeout();
        for index in 1..=2 {
            let command = session.interrupted_with_backup(at, None, NOW, true, 2);
            assert_eq!(command, Command::Wait(D::from_secs(index)));
            at += D::from_secs(index);
            assert_eq!(session.retry(at), Command::Open);
            assert_eq!(u64::from(session.endpoint()), index);
            assert_eq!(session.open_timeout(), D::from_secs(20));
            at += session.open_timeout();
        }
        // There is no other one.
        let command = session.interrupted_with_backup(at, None, NOW, true, 2);
        assert_eq!((command, session.endpoint()), (Command::Fail, 2));

        // In a film that played, before and after a denial.
        let place = D::from_secs(31);
        let mut film = active();
        film.set_live(false);
        let command = film.interrupted_with_backup(NOW, None, place, true, 1);
        assert_eq!(command, Command::Wait(D::from_secs(1)));
        assert_eq!(film.retry(D::from_secs(1)), Command::Open);
        assert_eq!((film.endpoint(), film.resume()), (1, Some(place)));
        let mut denied = active();
        let command = denied.interrupted_with_backup(NOW, Some(403), place, true, 1);
        assert_eq!((command, denied.endpoint()), (Command::Fail, 0));
    }

    #[test]
    fn a_delivery_network_without_its_server_hands_over_to_a_backup() {
        for (status, endpoint) in [(502, 1), (507, 1), (522, 1), (530, 1), (501, 0), (505, 0)] {
            let mut session = active();
            session.interrupted_with_backup(NOW, Some(status), NOW, false, 1);
            session.retry(D::from_secs(1));
            assert_eq!(session.endpoint(), endpoint, "{status}");
        }
    }

    #[test]
    fn paused_recovery_waits_for_play_and_keeps_the_latest_seek() {
        let mut session = active();
        session.set_live(false);
        session.toggle(NOW);
        assert_eq!(
            session.interrupted_with_backup(NOW, Some(502), D::from_secs(5), false, 1),
            Command::Disconnect
        );
        session.relocate(D::from_secs(12));
        assert_eq!(session.retry(NOW), Command::None);
        assert_eq!(session.endpoint(), 0);
        assert_eq!(session.toggle(D::from_secs(2)), Command::Open);
        assert_eq!(session.endpoint(), 1);
        assert_eq!(session.resume(), Some(D::from_secs(12)));
        assert_eq!(session.loaded(D::from_secs(2)), Command::Play);
    }

    #[test]
    fn a_stalled_live_stream_switches_only_once_per_attempt() {
        let mut session = active();
        let at = D::from_secs(6);
        assert!(session.stalled(at, NOW));
        assert_eq!(
            session.interrupted_with_backup(at, None, NOW, true, 1),
            Command::Wait(D::from_secs(1))
        );
        assert_eq!(
            session.interrupted_with_backup(at, None, NOW, true, 1),
            Command::None
        );
        assert_eq!(session.retry(at + D::from_secs(1)), Command::Open);
        assert_eq!(session.endpoint(), 1);
        assert_eq!(session.attempts(), 1);
    }

    #[test]
    fn initial_buffering_does_not_charge_system_uptime() {
        let mut session = Session::default();
        let now = D::from_secs(86400);
        session.set_live(true);
        session.loaded(now);
        assert_eq!(session.toggle(now), Command::Play);
        assert!(!session.stalled(now, D::ZERO));
        assert!(session.stalled(now + D::from_secs(5), D::ZERO));
        session.interrupted(now, None, NOW);
        let retry = now + D::from_secs(10);
        assert_eq!(session.retry(retry), Command::Open);
        assert_eq!(session.loaded(retry + D::from_secs(7)), Command::Play);
        assert!(!session.stalled(retry + D::from_secs(11), D::ZERO));
        assert!(session.stalled(retry + D::from_secs(12), D::ZERO));
    }

    #[test]
    fn pause_while_waiting_does_not_consume_a_retry() {
        let mut session = active();
        assert_eq!(session.ended(NOW), Command::Wait(D::from_secs(1)));
        assert_eq!(session.toggle(NOW), Command::Disconnect);
        assert_eq!(session.retry(D::from_secs(1)), Command::None);
        assert_eq!(session.attempts(), 0);
        assert_eq!(session.toggle(D::from_secs(2)), Command::Open);
        assert_eq!(session.attempts(), 1);
        assert_eq!(session.loaded(D::from_secs(2)), Command::Play);
        assert_eq!(session.loaded(D::from_secs(2)), Command::None);
    }

    #[test]
    fn lost_device_preserves_intent_without_consuming_the_retry_budget() {
        let mut session = active();
        session.fallback();
        assert!(!session.ready());
        assert_eq!(session.loaded(NOW), Command::Play);
        assert_eq!(session.attempts(), 0);
    }

    #[test]
    fn no_retries_before_readiness_or_after_permanent_failure() {
        let mut session = Session::default();
        session.set_live(true);
        assert_eq!(session.interrupted(NOW, None, NOW), Command::Fail);
        for status in [401, 403, 404, 410] {
            let mut session = active();
            assert_eq!(session.interrupted(NOW, Some(status), NOW), Command::Fail);
            assert_eq!(session.retry(NOW), Command::None);
            assert!(!session.requested());
        }
    }

    #[test]
    fn on_demand_eof_is_replayable() {
        let mut session = active();
        session.set_live(false);
        assert_eq!(session.ended(NOW), Command::None);
        assert_eq!(session.state(), State::Ended);
        assert_eq!(session.toggle(NOW), Command::Play);
    }

    #[test]
    fn on_demand_interruption_resumes_at_the_playhead() {
        let mut session = active();
        session.set_live(false);
        let at = D::from_secs(95);
        assert_eq!(session.resume(), None);
        assert_eq!(
            session.interrupted(NOW, Some(503), at),
            Command::Wait(D::from_secs(1))
        );
        assert_eq!(session.state(), State::Reconnecting);
        assert_eq!(session.resume(), Some(at));
        assert_eq!(session.retry(D::from_secs(1)), Command::Open);
        // The replacement fails before any output. Keep the original position.
        assert_eq!(
            session.interrupted(D::from_secs(2), None, D::ZERO),
            Command::Wait(D::from_secs(2))
        );
        assert_eq!(session.resume(), Some(at));
        // A seek while disconnected moves the resume point.
        session.relocate(D::from_secs(30));
        assert_eq!(session.retry(D::from_secs(4)), Command::Open);
        assert_eq!(session.loaded(D::from_secs(5)), Command::Play);
        assert_eq!(session.resume(), Some(D::from_secs(30)));
        assert!(!session.playing(D::from_secs(5), D::from_secs(30)));
        assert_eq!(session.resume(), None);
        session.relocate(D::from_secs(60));
        assert_eq!(session.resume(), None);
        // An on-demand playhead that stops advancing is buffering, not a stall.
        assert!(!session.stalled(D::from_secs(60), D::from_secs(30)));
    }

    #[test]
    fn sustained_on_demand_playback_resets_the_backoff() {
        let mut session = active();
        session.set_live(false);
        let mut now = NOW;
        for delay in [1, 2] {
            assert_eq!(
                session.interrupted(now, None, NOW),
                Command::Wait(D::from_secs(delay))
            );
            now += D::from_secs(delay);
            assert_eq!(session.retry(now), Command::Open);
            assert_eq!(session.loaded(now), Command::Play);
            session.playing(now, NOW);
        }
        // Eleven seconds of steady progress.
        for second in 1..=11 {
            assert!(!session.stalled(now + D::from_secs(second), D::from_secs(second)));
        }
        now += D::from_secs(12);
        assert_eq!(
            session.interrupted(now, None, D::from_secs(11)),
            Command::Wait(D::from_secs(1))
        );
    }

    #[test]
    fn on_demand_recovery_respects_pause_denial_and_the_budget() {
        let mut session = active();
        session.set_live(false);
        assert_eq!(session.toggle(NOW), Command::Pause);
        assert_eq!(
            session.interrupted(NOW, None, D::from_secs(7)),
            Command::Disconnect
        );
        assert_eq!(session.state(), State::Paused);
        assert_eq!(session.toggle(D::from_secs(9)), Command::Open);
        assert_eq!(session.resume(), Some(D::from_secs(7)));
        // The viewer asked for this one. Those that follow by themselves count.
        let mut now = D::from_secs(9);
        for _ in 0..5 {
            let Command::Wait(delay) = session.interrupted(now, None, NOW) else {
                panic!("expected a retry");
            };
            now += delay;
            assert_eq!(session.retry(now), Command::Open);
        }
        assert_eq!(session.interrupted(now, None, NOW), Command::Exhausted);
        assert_eq!(session.resume(), None);

        let mut denied = active();
        denied.set_live(false);
        assert_eq!(denied.interrupted(NOW, Some(403), NOW), Command::Fail);
    }

    #[test]
    fn a_broadcast_joins_again_at_now_after_a_longer_pause() {
        let after = |seconds: f64| {
            let mut session = active();
            session.joined_broadcast(NOW);
            let at = D::from_secs(60);
            assert_eq!(session.toggle(at), Command::Pause);
            (session.toggle(at + D::from_secs_f64(seconds)), session)
        };
        // A quick pause goes on at once.
        assert_eq!(after(3.0).0, Command::Play);
        let (command, mut session) = after(3.1);
        assert_eq!(command, Command::Open);
        assert_eq!(session.state(), State::Reconnecting);
        assert_eq!(session.resume(), None);
        assert_eq!(session.loaded(D::from_secs(70)), Command::Play);
        // The next connection has to say again what it is.
        session.toggle(D::from_secs(80));
        assert_eq!(session.toggle(D::from_secs(200)), Command::Play);
        // A window keeps what the viewer missed.
        let mut window = active();
        window.toggle(NOW);
        assert_eq!(window.toggle(D::from_secs(600)), Command::Play);
    }

    #[test]
    fn a_broadcast_that_opened_for_nobody_is_not_kept_either() {
        let mut session = Session::default();
        assert_eq!(session.loaded_as(NOW, true), Command::None);
        session.joined_broadcast(NOW);
        assert_eq!(session.toggle(D::from_secs(90)), Command::Open);
    }

    #[test]
    fn a_stream_outlasts_the_network_and_goes_on_with_it() {
        let mut session = active();
        let mut now = D::from_secs(10);
        assert_eq!(session.network(now, true), Command::None);
        for _ in 0..100 {
            let Command::Wait(delay) = session.interrupted(now, None, NOW) else {
                panic!("a stream was given up");
            };
            now += delay;
            assert_eq!(session.retry(now), Command::Open);
        }
        assert!(matches!(
            session.interrupted(now, None, NOW),
            Command::Wait(_)
        ));
        now += D::from_secs(2);
        assert_eq!(session.network(now, false), Command::Open);
        // The timer that is still on its way has nothing left to do.
        assert_eq!(session.retry(now + D::from_secs(13)), Command::None);
        assert_eq!(session.network(now, false), Command::None);
        assert_eq!(session.loaded(now), Command::Play);
        // Who paused meanwhile stays paused, and what plays goes on.
        assert_eq!(session.network(now, true), Command::None);
        assert_eq!(session.network(now, false), Command::None);
        session.interrupted(now, None, NOW);
        session.toggle(now);
        session.network(now, true);
        assert_eq!(session.network(now, false), Command::None);
        assert_eq!(session.state(), State::Paused);
    }

    #[test]
    fn a_rejected_decode_goes_on_with_newer_media_live() {
        let mut live = active();
        let command = live.rejected(NOW, D::from_secs(60), None);
        assert_eq!(command, Command::Wait(D::from_secs(1)));
        assert_eq!(live.resume(), None);
    }

    #[test]
    fn refused_media_opens_the_stream_again_at_once() {
        let place = D::from_secs(60);
        // Before the first picture, and without a wish to play.
        let mut film = Session::default();
        assert_eq!(film.refused(NOW), Command::Open);
        assert_eq!((film.state(), film.resume()), (State::Loading, None));
        assert_eq!(film.loaded(NOW), Command::None);
        assert_eq!(film.state(), State::Paused);
        assert_eq!(film.refused(place), Command::Open);
        assert_eq!(film.state(), State::Reconnecting);
        assert_eq!(film.loaded(NOW), Command::None);
        assert_eq!(film.resume(), Some(place));
        // In the middle of a film. The first of many places counts.
        let mut film = active();
        film.set_live(false);
        for at in 0..REFUSALS {
            let command = film.refused(place + D::from_secs(at.into()));
            assert_eq!((command, film.resume()), (Command::Open, Some(place)));
            assert_eq!(film.loaded(NOW), Command::Play);
        }
        assert_eq!(film.refused(place), Command::Fail);
        assert_eq!(film.refused(place), Command::None);
        // Live goes on where live is by then.
        let mut live = active();
        assert_eq!(live.refused(place), Command::Open);
        assert_eq!(live.resume(), None);
        // A connection that is gone already has nothing to refuse.
        let mut lost = active();
        lost.interrupted(NOW, None, place);
        assert_eq!(lost.refused(place), Command::None);
        // Steady playback proves the rest of the stream.
        let mut film = active();
        film.set_live(false);
        for _ in 0..2 * REFUSALS {
            assert_eq!(film.refused(place), Command::Open);
            film.loaded(NOW);
            film.playing(NOW, place);
            for second in 0..60 {
                film.stalled(D::from_secs(second), place + D::from_secs(second));
            }
        }
    }

    #[test]
    fn a_rejected_decode_goes_on_behind_the_broken_place_on_demand() {
        let mut film = active();
        film.set_live(false);
        let place = D::from_secs(60);
        for detour in DETOURS {
            assert!(matches!(film.rejected(NOW, place, None), Command::Wait(_)));
            assert_eq!(film.resume(), Some(place + detour));
            assert_eq!(film.retry(NOW), Command::Open);
            film.loaded(NOW);
            film.playing(NOW, place + detour);
        }
        assert_eq!(film.rejected(NOW, place, None), Command::Fail);
        assert_eq!(film.state(), State::Error);
        // Another broken place much later is another matter.
        let mut film = active();
        film.set_live(false);
        for place in [60, 600].map(D::from_secs) {
            film.rejected(NOW, place, None);
            assert_eq!(film.resume(), Some(place));
            film.retry(NOW);
            film.loaded(NOW);
            film.playing(NOW, place);
        }
        // Media that never played is of no use at all.
        let mut film = Session::default();
        assert_eq!(film.rejected(NOW, NOW, None), Command::Fail);
    }

    #[test]
    fn a_film_that_is_broken_up_to_its_end_is_over() {
        let mut film = active();
        film.set_live(false);
        let (place, end) = (D::from_millis(57_800), Some(D::from_secs(60)));
        let reopen = |film: &mut Session| {
            // The next download can be whole.
            assert!(matches!(film.rejected(NOW, place, end), Command::Wait(_)));
            assert_eq!(film.resume(), Some(place));
            film.retry(NOW);
            film.loaded(NOW);
            // But nothing worth seeing comes behind this one.
            assert_eq!(film.rejected(NOW, place, end), Command::Disconnect);
        };
        reopen(&mut film);
        assert_eq!((film.state(), film.resume()), (State::Ended, end));
        assert_eq!(film.rejected(NOW, place, end), Command::None);
        // It plays again from the start, or from where the viewer goes.
        assert_eq!(film.toggle(NOW), Command::Open);
        assert_eq!(film.resume(), Some(NOW));
        let mut film = active();
        film.set_live(false);
        reopen(&mut film);
        film.relocate(D::from_secs(7));
        film.repositioned();
        assert_eq!(film.state(), State::Paused);
        assert_eq!(film.toggle(NOW), Command::Open);
        assert_eq!(film.resume(), Some(D::from_secs(7)));
    }

    #[test]
    fn delayed_playing_and_watchdog_callbacks_cannot_restart_a_pause() {
        let mut session = active();
        session.waiting();
        assert_eq!(session.toggle(NOW), Command::Pause);
        assert!(!session.playing(NOW, NOW));
        assert!(!session.stalled(D::from_secs(10), NOW));
        assert_eq!(session.state(), State::Paused);
    }

    #[test]
    fn retired_callbacks_cannot_skip_a_retry_or_revive_a_failed_source() {
        let mut session = active();
        session.set_live(false);
        let at = D::from_secs(31);
        assert_eq!(
            session.interrupted(NOW, None, at),
            Command::Wait(D::from_secs(1))
        );
        assert_eq!(session.loaded(NOW), Command::None);
        assert_eq!(session.ended(NOW), Command::None);
        assert_eq!(session.state(), State::Reconnecting);
        assert_eq!(session.retry(D::from_secs(1)), Command::Open);
        // Callbacks before readiness cannot consume the resume point.
        assert_eq!(session.ended(NOW), Command::None);
        assert_eq!(session.state(), State::Reconnecting);
        session.playing(D::from_secs(1), NOW);
        assert_eq!(session.resume(), Some(at));
        assert_eq!(session.loaded(D::from_secs(1)), Command::Play);
        assert_eq!(session.interrupted(at, Some(403), at), Command::Fail);
        session.fallback();
        assert_eq!(session.loaded(at), Command::None);
        assert_eq!(session.ended(at), Command::None);
        assert_eq!(session.state(), State::Error);
        assert!(!session.ready());
    }
}
