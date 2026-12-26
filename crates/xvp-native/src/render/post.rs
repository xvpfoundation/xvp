//! What the two halves of a player get, and which moment it belongs to.
//!
//! A phone stops an app that nobody looks at, for a second or for a week. The clock goes on
//! in that time, but playback did not. No thread can tell alone: maybe only this one was
//! late, and the film went on. So while anything goes on, each half wakes up every second.
//! If nobody was awake for longer, the app was stopped, and both of them have to know at
//! the same place between what came before that and what came after.

use super::Instant;
use crate::playback::Lane;
use std::time::Duration;

/// While playback runs or waits for something, each half wakes up at least this often.
pub(super) const BEAT: Duration = Duration::from_secs(1);
/// If nobody was awake for this long, the system has stopped the app.
const STOPPED: Duration = Duration::from_millis(2500);

/// Something from the inbox of a half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mail<T> {
    /// Somebody has sent this.
    Note(T),
    /// The system stopped the app here, and has let it go on only now.
    Stopped,
}

/// The inboxes of both halves.
#[derive(Debug)]
pub struct Post<T> {
    /// What nobody has read yet. It belongs to a moment if the app was stopped after it
    /// came.
    inboxes: [Vec<(Option<Instant>, Mail<T>)>; 2],
    /// When one of them was awake last.
    last: Option<Instant>,
}

impl<T> Default for Post<T> {
    fn default() -> Self {
        Self {
            inboxes: [Vec::new(), Vec::new()],
            last: None,
        }
    }
}

const fn index(lane: Lane) -> usize {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}

impl<T> Post<T> {
    /// Send something to one half.
    pub fn send(&mut self, lane: Lane, note: T) {
        self.inboxes[index(lane)].push((None, Mail::Note(note)));
    }

    /// Whether there is something for a half.
    pub fn has_mail(&self, lane: Lane) -> bool {
        !self.inboxes[index(lane)].is_empty()
    }

    /// A half is awake. It gets all that came in the meantime, each with the moment that it
    /// belongs to. Ask for this before anything else, and before sending something.
    pub fn collect(&mut self, lane: Lane, now: Instant, mail: &mut Vec<(Instant, Mail<T>)>) {
        let last = self.last.replace(now).unwrap_or(now);
        if now >= last + STOPPED {
            for inbox in &mut self.inboxes {
                // If somebody had read this, that would have been before the app was stopped.
                for (moment, _) in inbox.iter_mut() {
                    moment.get_or_insert(last);
                }
                inbox.push((Some(last), Mail::Stopped));
            }
        }
        let inbox = self.inboxes[index(lane)].drain(..);
        mail.extend(inbox.map(|(moment, letter)| (moment.unwrap_or(now), letter)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(milliseconds: i64) -> Instant {
        Instant::from_nanos(milliseconds * 1_000_000)
    }

    fn collect(post: &mut Post<char>, lane: Lane, now: i64) -> Vec<(Instant, Mail<char>)> {
        let mut mail = Vec::new();
        post.collect(lane, at(now), &mut mail);
        mail
    }

    #[test]
    fn mail_comes_in_its_order_and_only_once() {
        let mut post = Post::default();
        post.send(Lane::Sound, 'a');
        post.send(Lane::Picture, 'b');
        post.send(Lane::Sound, 'c');
        assert!(post.has_mail(Lane::Sound));
        let expected = [(at(70), Mail::Note('a')), (at(70), Mail::Note('c'))];
        assert_eq!(collect(&mut post, Lane::Sound, 70), expected);
        assert!(!post.has_mail(Lane::Sound));
        assert_eq!(collect(&mut post, Lane::Sound, 80), []);
        assert_eq!(
            collect(&mut post, Lane::Picture, 90),
            [(at(90), Mail::Note('b'))]
        );
    }

    #[test]
    fn whoever_is_late_alone_was_not_stopped() {
        let mut post = Post::default();
        post.send(Lane::Sound, 'a');
        for now in 0..60 {
            assert_eq!(collect(&mut post, Lane::Picture, now * 1000), []);
        }
        // The pictures went on, so this is simply late.
        assert_eq!(
            collect(&mut post, Lane::Sound, 59_500),
            [(at(59_500), Mail::Note('a'))]
        );
    }

    #[test]
    fn both_halves_learn_where_the_app_was_stopped() {
        let mut post = Post::default();
        collect(&mut post, Lane::Sound, 0);
        collect(&mut post, Lane::Picture, 900);
        post.send(Lane::Picture, 'a');
        post.send(Lane::Sound, 'b');
        // It goes on after an hour, and the sound is first.
        let expected = [(at(900), Mail::Note('b')), (at(900), Mail::Stopped)];
        assert_eq!(collect(&mut post, Lane::Sound, 3_600_000), expected);
        post.send(Lane::Picture, 'c');
        // It is stopped again before the other half could read anything.
        let expected = [
            (at(900), Mail::Note('a')),
            (at(900), Mail::Stopped),
            (at(3_600_000), Mail::Note('c')),
            (at(3_600_000), Mail::Stopped),
        ];
        assert_eq!(collect(&mut post, Lane::Picture, 7_200_000), expected);
        let expected = [(at(3_600_000), Mail::Stopped)];
        assert_eq!(collect(&mut post, Lane::Sound, 7_200_001), expected);
        assert_eq!(collect(&mut post, Lane::Sound, 7_201_000), []);
    }
}
