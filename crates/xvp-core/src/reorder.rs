//! Puts decoded pictures into the order in which a viewer sees them.
//!
//! A file stores a picture behind all that it refers to, and some refer to later ones. An
//! output that decodes by itself puts them in order. A host that has to change the
//! pictures between the decoder and the screen, for example to turn them, does it with
//! this.

use crate::time::Time;

/// When a picture is decoded and shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// When to decode it. It is not shown before that, and neither is any picture that
    /// comes later in the file.
    pub decode: Time,
    /// When to show it.
    pub present: Time,
    /// Whether everything that is shown comes after it, whatever follows in the file.
    pub at_once: bool,
}

struct Waiting<T> {
    run: u32,
    place: Place,
    picture: T,
}

/// Pictures that wait for others, which come later in the file and earlier on the screen.
pub struct Reorder<T> {
    waiting: Vec<Waiting<T>>,
    /// Counts how often the decoder began anew.
    run: u32,
    /// When the last picture that came is decoded.
    reach: Time,
    /// The run and the time of the last picture that left.
    last: Option<(u32, Time)>,
}

impl<T> Default for Reorder<T> {
    fn default() -> Self {
        Self {
            waiting: Vec::new(),
            run: 0,
            reach: Time::ZERO,
            last: None,
        }
    }
}

impl<T> Reorder<T> {
    /// The decoder begins anew, so all pictures from here on come after the ones before.
    pub fn begin(&mut self) {
        self.run += 1;
    }

    /// Add a picture that is to be shown, in the order of decoding.
    pub fn push(&mut self, place: Place, picture: T) {
        self.reach = place.decode;
        self.waiting.push(Waiting {
            run: self.run,
            place,
            picture,
        });
    }

    /// How many pictures wait.
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// Whether no picture waits.
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Take the next picture for the screen, once no other one can come before it. `held`
    /// says how many wait at most, if the track tells, see [`crate::file::Track::held`].
    /// With `all`, nothing follows.
    pub fn next(&mut self, held: Option<u32>, all: bool) -> Option<T> {
        loop {
            let waiting = self.waiting.iter().enumerate();
            let (at, first) = waiting.min_by_key(|(_, one)| (one.run, one.place.present))?;
            let count = self.waiting.iter().filter(|one| one.run == self.run);
            let certain = match held {
                Some(held) => count.count() > held as usize,
                None => first.place.present <= self.reach,
            };
            if !(all || certain || first.run != self.run || first.place.at_once) {
                return None;
            }
            let Waiting {
                run,
                place,
                picture,
            } = self.waiting.swap_remove(at);
            // A file that says less than it does would make the film go back for a moment.
            let late = |&(last, time): &(u32, Time)| last == run && place.present <= time;
            if self.last.as_ref().is_none_or(|last| !late(last)) {
                self.last = Some((run, place.present));
                return Some(picture);
            }
        }
    }

    /// Forget all of them, for a viewer who goes somewhere else.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(decode: i64, present: i64) -> Place {
        Place {
            decode: Time::from_millis(decode),
            present: Time::from_millis(present),
            at_once: false,
        }
    }

    // Six pictures: the third and the fourth refer to the second, and are shown before it.
    const FILM: [(i64, i64); 6] = [(0, 0), (0, 120), (40, 40), (80, 80), (120, 160), (160, 200)];

    fn shown(film: &[(i64, i64)], held: Option<u32>) -> Vec<(usize, i64)> {
        let mut order = Reorder::default();
        let mut shown = Vec::new();
        for (count, &(decode, present)) in film.iter().enumerate() {
            order.push(place(decode, present), present);
            shown.extend(std::iter::from_fn(|| order.next(held, false)).map(|at| (count, at)));
        }
        let rest = std::iter::from_fn(|| order.next(held, true));
        shown.extend(rest.map(|at| (film.len(), at)));
        assert!(order.is_empty());
        shown
    }

    #[test]
    fn a_picture_leaves_once_no_other_can_come_before_it() {
        // After how many others each one leaves.
        let told = [(1, 0), (2, 40), (3, 80), (4, 120), (5, 160), (6, 200)];
        assert_eq!(shown(&FILM, Some(1)), told);
        // Without a word from the track, the times tell the same.
        let timed = [(0, 0), (2, 40), (3, 80), (4, 120), (5, 160), (6, 200)];
        assert_eq!(shown(&FILM, None), timed);
        // More than needed only takes longer.
        let late = shown(&FILM, Some(3));
        assert!(late.iter().map(|one| one.1).eq([0, 40, 80, 120, 160, 200]));
        assert_eq!(late[0].0, 3);
    }

    #[test]
    fn a_track_that_says_too_little_never_goes_back() {
        let times = shown(&FILM, Some(0));
        assert!(times.iter().map(|one| one.1).eq([0, 120, 160, 200]));
    }

    #[test]
    fn a_new_beginning_sends_everything_before_it_first() {
        let mut order = Reorder::default();
        order.push(place(0, 0), "one");
        order.push(place(40, 200), "two");
        order.begin();
        order.push(place(0, 40), "new");
        assert_eq!(order.len(), 3);
        assert_eq!(order.next(Some(2), false), Some("one"));
        assert_eq!(order.next(Some(2), false), Some("two"));
        assert_eq!(order.next(Some(2), false), None);
        // The one that a viewer waits for does not wait.
        order.clear();
        let wanted = Place {
            at_once: true,
            ..place(0, 40)
        };
        order.push(wanted, "wanted");
        order.push(place(40, 160), "later");
        assert_eq!(order.next(Some(2), false), Some("wanted"));
        assert_eq!(order.next(Some(2), false), None);
        assert_eq!(order.next(Some(2), true), Some("later"));
        assert_eq!(order.next(Some(2), true), None);
    }
}
