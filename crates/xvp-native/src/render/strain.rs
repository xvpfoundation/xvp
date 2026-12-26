//! Whether the device keeps up with the pictures.

use super::{clock::Instant, pictures::Counts};
use std::time::Duration;

/// The first moments after any change tell nothing.
const SETTLE: Duration = Duration::from_secs(2);
/// Then look at so much of the film.
const LOOK: Duration = Duration::from_secs(4);
/// With fewer pictures than this, a single one would count too much.
const FEW: u64 = 60;
/// One in so many can come too late.
const PART: u64 = 4;

/// Looks at one stretch of a film after the other.
#[derive(Debug, Default)]
pub(super) struct Strain {
    since: Option<Instant>,
    before: Counts,
}

impl Strain {
    /// Something has changed. What came before does not count any more.
    pub fn reset(&mut self) {
        self.since = None;
    }

    /// Whether too many pictures came too late. Ask again and again while the film plays.
    pub fn is_too_much(&mut self, counts: Counts, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now + SETTLE);
        if now <= since {
            self.before = counts;
        }
        if now < since + LOOK {
            return false;
        }
        self.since = Some(now);
        let before = std::mem::replace(&mut self.before, counts);
        let late = (counts.late + counts.dropped) - (before.late + before.dropped);
        let all = (counts.shown + counts.dropped + counts.spare)
            - (before.shown + before.dropped + before.spare);
        all > FEW && late * PART > all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Instant = Instant::from_nanos(3_000_000_000);

    /// Play for some seconds. So many of ten pictures are late.
    fn play(strain: &mut Strain, counts: &mut Counts, from: u64, late: u64) -> Vec<u64> {
        let mut told = Vec::new();
        for picture in 0..30 * 20 {
            let at = from * 1000 + picture * 33;
            counts.shown += 1;
            counts.late += u64::from(picture % 10 < late);
            if strain.is_too_much(*counts, START + Duration::from_millis(at)) {
                told.push(at / 1000);
            }
        }
        told
    }

    #[test]
    fn a_few_late_pictures_are_normal() {
        let (mut strain, mut counts) = (Strain::default(), Counts::default());
        assert!(play(&mut strain, &mut counts, 0, 2).is_empty());
        // The start of a film does not count.
        strain.reset();
        counts.late += 500;
        assert!(play(&mut strain, &mut counts, 20, 0).is_empty());
    }

    #[test]
    fn a_device_that_does_not_keep_up_says_so_again_and_again() {
        let (mut strain, mut counts) = (Strain::default(), Counts::default());
        assert_eq!(play(&mut strain, &mut counts, 0, 4), [6, 10, 14, 18]);
    }

    #[test]
    fn a_film_with_few_pictures_never_does() {
        let mut strain = Strain::default();
        for second in 0..60 {
            let counts = Counts {
                shown: second * 10,
                late: second * 10,
                ..Counts::default()
            };
            let now = START + Duration::from_secs(second);
            assert!(!strain.is_too_much(counts, now));
        }
    }
}
