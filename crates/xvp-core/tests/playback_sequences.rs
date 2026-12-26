//! Reproducible, bounded event permutations for transport state machines.
//! The default seed set runs in every workspace test. No network or wall time.

use roxmltree as _; // Linked through the library, unused in this integration test.
use std::time::Duration;
use xvp_core::recovery::Reopen;
use xvp_core::stream::{Command, Session, State};
use xvp_core::sync::{Follower, Sample};

struct Events(u64);

impl Events {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) % n
    }

    fn time(&mut self) -> Duration {
        Duration::from_micros(self.next(60_000_000))
    }
}

fn seeds() -> std::ops::Range<u64> {
    let count = std::env::var("XVP_SEQUENCE_COUNT").map_or(512, |value| {
        value.parse::<u64>().expect("integer sequence count")
    });
    assert!((512..=100_000).contains(&count));
    0..count
}

#[test]
fn latest_seek_survives_stale_events_and_exactly_one_backup_opens() {
    for seed in seeds() {
        let mut events = Events(seed);
        let mut stream = Session::default();
        let now = events.time();
        let mut target = events.time();
        stream.loaded_as(now, false);
        let playing = events.next(2) == 1;
        if playing {
            assert_eq!(stream.toggle(now), Command::Play);
            stream.playing(now, target);
        }
        let status = [408, 500, 502, 503, 504][events.next(5) as usize];
        let command = stream.interrupted_with_backup(now, Some(status), target, false, 2);
        if playing {
            assert_eq!(command, Command::Wait(Duration::from_secs(1)));
            assert_eq!(stream.toggle(now), Command::Disconnect);
        } else {
            assert_eq!(command, Command::Disconnect);
        }
        let mut at = now;
        for _ in 0..64 {
            at += Duration::from_millis(events.next(100));
            match events.next(8) {
                0 => assert_eq!(stream.retry(at), Command::None),
                1 => assert_eq!(stream.loaded_as(at, true), Command::None),
                2 => assert!(!stream.playing(at, events.time())),
                3 => stream.waiting(),
                4 => assert_eq!(
                    stream.interrupted_with_backup(at, Some(503), events.time(), false, 2),
                    Command::None
                ),
                _ => {
                    target = events.time();
                    stream.relocate(target);
                }
            }
            assert_eq!(stream.state(), State::Paused, "seed {seed}");
            assert_eq!(stream.resume(), Some(target), "seed {seed}");
            assert!(!stream.requested() && !stream.live());
            assert_eq!((stream.attempts(), stream.endpoint()), (0, 0));
        }
        assert_eq!(stream.toggle(at), Command::Open);
        assert_eq!(stream.retry(at), Command::None);
        assert_eq!((stream.attempts(), stream.endpoint()), (1, 1));
        assert_eq!(stream.resume(), Some(target));
        assert_eq!(stream.loaded_as(at, false), Command::Play);
        stream.playing(at, target);
        assert_eq!(stream.resume(), None);
        assert_eq!(stream.state(), State::Playing);
    }
}

#[test]
fn reader_budget_matches_a_history_of_actual_starts() {
    for seed in seeds() {
        let mut events = Events(seed);
        let mut reader = Reopen::default();
        let mut starts = Vec::new();
        // The starts before this one no longer count.
        let mut fresh = 0;
        let mut at = 0;
        for _ in 0..128 {
            at += match events.next(8) {
                0 => 600,
                1 => 599,
                2 => 30,
                _ => events.next(13),
            };
            let now = Duration::from_secs(at);
            let permanent = events.next(10) == 0;
            // It played since the last one.
            if !permanent && starts.last().is_some_and(|&start| at - start >= 60) {
                fresh = starts.len();
            }
            let recent = starts[fresh..].iter().filter(|&&start| at - start < 600);
            let allowed = !permanent && recent.count() < 5;
            let status = Some(if permanent { 403 } else { 503 });
            let plan = reader.plan(now, status);
            assert_eq!(plan.is_some(), allowed, "seed {seed} at {at}");
            if events.next(2) == 0 {
                assert_eq!(reader.plan(now, status), plan);
            }
            if events.next(4) == 0 {
                // A terminal response cancels a pre-existing retry plan.
                assert_eq!(reader.plan(now, Some(410)), None);
            } else if let Some(wait) = plan {
                at += wait.as_secs();
                assert!(reader.started(Duration::from_secs(at)));
                starts.push(at);
            }
            assert!(!reader.started(Duration::from_secs(at)));
            assert_eq!(reader.attempts() as usize, starts.len());
        }
    }
}

#[test]
fn out_of_order_or_expired_samples_cannot_replace_the_leader() {
    for seed in seeds() {
        let mut events = Events(seed);
        let mut follower = Follower::default();
        for sequence in 1..=64 {
            let position = events.time().as_secs_f64();
            let remote = Sample {
                sequence,
                position,
                duration: 60.,
                playing: events.next(2) == 0,
                rate: 0.5 + events.next(1501) as f64 / 1000.,
            };
            let now = f64::from(sequence);
            let local = events.time().as_secs_f64();
            let late = Sample {
                sequence: sequence + 100,
                ..remote
            };
            assert!(follower.accept(late, 2.001, 60., local, now).is_none());
            let age = events.next(2001) as f64 / 1000.;
            let update = follower.accept(remote, age, 60., local, now).unwrap();
            assert!(
                update.drift.is_finite() && update.drift.abs() <= 60.,
                "seed {seed}"
            );
            if let Some(goal) = update.target {
                assert!((0.0..60.).contains(&goal));
                assert!((goal - local - update.drift).abs() < 1e-10);
            }
            let old = Sample {
                sequence: events.next(u64::from(sequence) + 1) as u32,
                ..remote
            };
            assert!(follower.accept(old, 0., 60., local, now).is_none());
        }
    }
}

#[path = "playback_sequences/audio.rs"]
mod audio;
