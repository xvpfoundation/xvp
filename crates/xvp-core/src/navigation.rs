//! Navigation metadata for one finite presentation. Times are in seconds.
//! Labels and positions are viewer data, never part of quality reports.

use crate::decimal;

/// One explicit, half-open skip interval supplied by the application.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    /// First position at which skipping is offered.
    pub start: f64,
    /// Exclusive end and destination of the skip.
    pub end: f64,
    /// Role used to label the action.
    pub kind: Kind,
}

/// Explicit roles. Do not infer skip behavior from translated chapter titles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Opening sequence.
    Intro,
    /// Closing credits.
    Credits,
}

/// Application-supplied intervals in playback order.
#[derive(Default)]
pub struct Markers(Vec<Marker>);

impl Markers {
    /// Append one interval in playback order. Reject overlaps, out-of-bounds
    /// positions and more than 32 entries without changing the existing list.
    pub fn push(&mut self, duration: f64, next: Marker) -> Result<(), &'static str> {
        if self.0.len() >= 32
            || !duration.is_finite()
            || !next.start.is_finite()
            || !next.end.is_finite()
            || next.start < 0.
            || next.end <= next.start
            || next.end > duration
            || self.0.last().is_some_and(|last| last.end > next.start)
        {
            return Err("Expected up to 32 ordered, non-overlapping intervals within the media.");
        }
        self.0.push(next);
        Ok(())
    }

    /// Index of the interval containing the current position, if any.
    pub fn active(&self, position: f64) -> Option<usize> {
        self.0
            .iter()
            .position(|m| (m.start..m.end).contains(&position))
    }
}

/// A viewer-selected position. A repeated save at exactly this time renames it.
#[derive(Debug)]
pub struct Bookmark {
    /// Media time in seconds, strictly before the end.
    pub position: f64,
    /// Single-line viewer label of at most 256 UTF-8 bytes.
    pub label: String,
}

/// Up to 64 bookmarks ordered by position for one media item.
#[derive(Default)]
pub struct Bookmarks(Vec<Bookmark>);

impl Bookmarks {
    /// Insert or rename a bookmark and return its index in the sorted list.
    /// An invalid position, invalid label or full list leaves all entries intact.
    pub fn add(
        &mut self,
        duration: f64,
        position: f64,
        label: &str,
    ) -> Result<usize, &'static str> {
        if !duration.is_finite() || !(0.0..duration).contains(&position) {
            return Err("Choose a bookmark within the media.");
        }
        if label.len() > 256 || label.chars().any(char::is_control) {
            return Err("Use a single-line bookmark label of at most 256 UTF-8 bytes.");
        }
        match self
            .0
            .binary_search_by(|b| b.position.total_cmp(&position.max(0.)))
        {
            Ok(i) => {
                self.0[i].label = label.to_owned();
                Ok(i)
            }
            Err(i) if self.0.len() < 64 => {
                self.0.insert(
                    i,
                    Bookmark {
                        position: position.max(0.),
                        label: label.to_owned(),
                    },
                );
                Ok(i)
            }
            _ => Err("Too many bookmarks."),
        }
    }

    /// Borrow the current entries in playback order.
    pub fn entries(&self) -> &[Bookmark] {
        &self.0
    }

    /// Remove the entry at the current index. Return false for a stale index outside the list.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.0.len() {
            return false;
        }
        self.0.remove(index);
        true
    }
}

/// A saved position must match the same edition. A completed title starts over.
pub fn resume(duration: f64, saved: f64, position: f64) -> Option<f64> {
    (duration.is_finite()
        && duration > 0.
        && duration == saved
        && (0.0..=duration).contains(&position))
    .then_some(if position == duration { 0. } else { position })
}

/// Whether a viewer wants to go on here another day. Nobody looks for their place in a song or
/// in a short clip, right after the start, or in the closing credits. Sound of ten minutes or
/// more is a podcast or a book.
pub fn is_worth_resuming(duration: f64, position: f64, is_sound: bool) -> bool {
    let least = if is_sound { 600. } else { 180. };
    duration >= least && position >= 10. && position < duration - (duration * 0.03).max(15.)
}

/// A position as somebody types it: `90`, `1:30` or `1:02:03`, in seconds.
pub fn typed_position(text: &str) -> Option<f64> {
    let plain: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '\u{660}'..='\u{669}' => (b'0' + (c as u32 - 0x660) as u8) as char,
            '\u{6f0}'..='\u{6f9}' => (b'0' + (c as u32 - 0x6f0) as u8) as char,
            ',' | '\u{66b}' => '.',
            c => c,
        })
        .collect();
    let parts: Vec<_> = plain.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total = 0.;
    for (index, part) in parts.iter().enumerate() {
        // Signs, exponents and “inf” are numbers for the parser and not for people.
        let is_number = part.starts_with(|c: char| c.is_ascii_digit())
            && part.chars().all(|c| c.is_ascii_digit() || c == '.');
        let value = is_number.then(|| decimal::number(part)).flatten()?;
        if index > 0 && value >= 60. {
            return None;
        }
        total = total * 60. + value;
    }
    Some(total)
}

/// Navigate a finite queue. A zero direction is a natural end, where
/// repeat-one applies. Explicit skips wrap only with repeat-all. Unknown
/// repeat modes behave like off.
pub fn queue_destination(
    count: usize,
    current: usize,
    direction: i32,
    repeat: &str,
) -> Option<usize> {
    if current >= count || !(-1..=1).contains(&direction) {
        return None;
    }
    match (direction, repeat) {
        (0, "one") => Some(current),
        (-1, "all") if current == 0 => Some(count - 1),
        (-1, _) => current.checked_sub(1),
        _ if current + 1 < count => Some(current + 1),
        (_, "all") => Some(0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_kept_only_where_somebody_goes_on() {
        assert!(is_worth_resuming(5400., 60., false));
        assert!(is_worth_resuming(240., 60., false));
        assert!(!is_worth_resuming(240., 60., true));
        assert!(is_worth_resuming(3600., 60., true));
        assert!(!is_worth_resuming(5400., 5., false));
        assert!(!is_worth_resuming(5400., 5300., false));
        assert!(!is_worth_resuming(170., 60., false));
        assert!(!is_worth_resuming(f64::NAN, 60., false));
        assert!(!is_worth_resuming(5400., f64::NAN, false));
    }

    #[test]
    fn positions_are_read_as_people_type_them() {
        assert_eq!(typed_position(" 90 "), Some(90.));
        assert_eq!(typed_position("1:30"), Some(90.));
        assert_eq!(typed_position("1:02:03.5"), Some(3723.5));
        assert_eq!(typed_position("0:01,5"), Some(1.5));
        assert_eq!(typed_position("١:٣٠"), Some(90.));
        for wrong in ["", ":", "1:60", "1:2:3:4", "-5", "inf", "1e3", "a", "1:"] {
            assert_eq!(typed_position(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn queue_boundaries_and_repeat_intent() {
        let target = queue_destination;
        for count in 0..=32 {
            for mode in ["one", "all", "off", ""] {
                assert_eq!(target(count, count, 0, mode), None);
                for i in 0..count {
                    let next = if mode == "all" {
                        Some((i + 1) % count)
                    } else {
                        (i + 1 < count).then_some(i + 1)
                    };
                    let prior = if mode == "all" {
                        Some((i + count - 1) % count)
                    } else {
                        i.checked_sub(1)
                    };
                    assert_eq!(target(count, i, 1, mode), next);
                    assert_eq!(target(count, i, -1, mode), prior);
                    assert_eq!(
                        target(count, i, 0, mode),
                        if mode == "one" { Some(i) } else { next }
                    );
                    assert_eq!(target(count, i, 2, mode), None);
                }
            }
        }
        assert_eq!(target(usize::MAX, usize::MAX - 1, 1, "all"), Some(0));
    }

    #[test]
    fn exact_boundaries_and_atomic_rejection() {
        let mut m = Markers::default();
        let intro = Marker {
            start: 0.,
            end: 1.,
            kind: Kind::Intro,
        };
        m.push(2., intro).unwrap();
        for start in [-1., 0.5, 2., f64::NAN] {
            assert!(
                m.push(
                    2.,
                    Marker {
                        start,
                        end: 2.,
                        ..intro
                    }
                )
                .is_err()
            );
        }
        m.push(
            2.,
            Marker {
                start: 1.,
                end: 2.,
                kind: Kind::Credits,
            },
        )
        .unwrap();
        assert_eq!(m.active(0.), Some(0));
        assert_eq!(m.active(1.), Some(1));
        assert_eq!(m.active(2.), None);
        assert_eq!(m.active(f64::NAN), None);
    }

    #[test]
    fn bounded_bookmarks_remain_sorted_and_editable_at_capacity() {
        let mut b = Bookmarks::default();
        for i in (0..64).rev() {
            assert_eq!(b.add(90., i.into(), "花"), Ok(0));
        }
        assert!(b.add(90., 80., "").is_err());
        assert_eq!(b.add(90., -0., "Beginning"), Ok(0));
        assert_eq!(b.entries()[0].label, "Beginning");
        assert!(!b.remove(64));
        assert!(b.remove(2));
        for label in ["\r", &"花".repeat(86)] {
            assert!(b.add(90., 2., label).is_err());
        }
        assert_eq!(b.add(90., 2., "🎵"), Ok(2));
    }

    #[test]
    fn reject_other_editions_and_invalid_resume_points() {
        assert_eq!(resume(4., 4., 3.), Some(3.));
        assert_eq!(resume(4., 4., 4.), Some(0.));
        assert_eq!(resume(4., 5., 3.), None);
        for bad in [f64::INFINITY, f64::NAN, -1., 5.] {
            assert_eq!(resume(4., 4., bad), None);
        }
    }
}
