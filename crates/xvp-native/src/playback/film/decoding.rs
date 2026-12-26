//! When to decode each picture. The files only say when to present it.

use xvp_core::{
    order::{moment, sort_by_key},
    time::Time,
};

/// No codec puts more pictures than this between one that is decoded early and the
/// moment to present it.
pub const DEPTH: usize = 16;
/// Files round the times of pictures that touch by no more than this.
const ROUNDING: Time = Time::from_millis(1);
/// Earlier than any picture.
const NEVER: Time = Time::from_millis(i64::MIN);

/// Makes up decoding times that never go back and are never later than the presentation.
pub struct Decoding {
    /// How many pictures at most come before one and are presented after it.
    depth: usize,
    /// When the latest pictures start and end, in the order of presentation.
    latest: Vec<(Time, Time)>,
    last: Option<Time>,
}

impl Decoding {
    /// `held` is how many pictures wait for others at most, if somebody knows.
    pub fn new(held: Option<u32>) -> Self {
        let held = held.and_then(|held| usize::try_from(held).ok());
        Self {
            depth: held.unwrap_or(DEPTH).min(DEPTH),
            latest: Vec::new(),
            last: None,
        }
    }

    /// The time of the next picture in decoding order, which is presented from one moment
    /// until another one. `next` are the times of presentation of those that follow it, as
    /// far as they are known, and `all` tells whether there are no others.
    pub fn time(
        &mut self,
        (present, until): (Time, Time),
        next: impl Iterator<Item = Time>,
        all: bool,
    ) -> Time {
        let at = self.latest.partition_point(|latest| latest.0 <= present);
        // The header can be wrong.
        self.depth = self.depth.max(self.latest.len() - at).min(DEPTH);
        self.latest.insert(at, (present, until));
        if self.latest.len() > DEPTH + 1 {
            self.latest.remove(0);
        }
        // No picture that follows may be presented before this one is decoded.
        let known = |(count, first): (usize, Time), time: Time| (count + 1, first.min(time));
        let (count, first) = next.take(DEPTH).fold((0, present), known);
        let time = if all || count >= self.depth {
            first
        } else {
            first.min(self.latest[0].0)
        };
        let time = self.last.map_or(time, |last| time.max(last));
        self.last = Some(time);
        time
    }

    /// No unknown picture is presented before this. `next` are the last ones that are known
    /// of those to come.
    pub fn settled(&self, next: impl Iterator<Item = Time>) -> Time {
        let mut all: Vec<_> = self.latest.iter().map(|latest| latest.0).collect();
        all.extend(next);
        let last = all.len().checked_sub(self.depth + 1);
        sort_by_key(&mut all, |time| moment(*time));
        last.map_or(NEVER, |last| all[last])
    }

    /// The next picture after a time, of those that were decoded lately.
    pub fn after(&self, time: Time) -> Option<Time> {
        let later = self.latest.partition_point(|latest| latest.0 <= time);
        self.latest.get(later).map(|latest| latest.0)
    }

    /// Where a picture is missing between those that were decoded lately. It can still
    /// come.
    pub fn gap(&self) -> Option<Time> {
        let mut pairs = self.latest.windows(2);
        let gap = pairs.find(|pair| pair[1].0 > pair[0].1 + ROUNDING);
        gap.map(|pair| pair[0].1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The decoding times in a file of which this many samples ahead are known.
    fn times(pictures: &[i64], ahead: usize) -> Vec<i64> {
        let mut decoding = Decoding::new(None);
        let time = |i: usize| {
            let end = pictures.len().min(i + 1 + ahead);
            let next = pictures[i + 1..end].iter().map(|n| Time::from_millis(*n));
            let all = i + 1 + ahead >= pictures.len();
            let present = Time::from_millis(pictures[i]);
            let time = decoding.time((present, present + Time::from_millis(1)), next, all);
            (time.as_seconds() * 1000.).round() as i64
        };
        (0..pictures.len()).map(time).collect()
    }

    #[test]
    fn a_picture_is_decoded_before_all_that_need_it() {
        let film = [0, 3, 1, 2, 6, 4, 5, 7];
        assert_eq!(times(&film, 100), [0, 1, 1, 2, 4, 4, 5, 7]);
        // A picture on its own is decoded when it is presented.
        assert_eq!(times(&[5], 0), [5]);
    }

    #[test]
    fn decoding_never_goes_back_however_little_is_known() {
        // Groups of pictures with references in several layers.
        let group = [8, 4, 2, 1, 3, 6, 5, 7];
        let layers = (0..40).flat_map(|n| group.map(|at| n * 8 + at));
        let film: Vec<i64> = std::iter::once(0).chain(layers).collect();
        for ahead in [0, 1, 3, 15, 16, 17, 1000] {
            let times = times(&film, ahead);
            assert!(times.is_sorted(), "{ahead}");
            assert!(times.iter().zip(&film).all(|(d, p)| d <= p), "{ahead}");
            // What is not known costs no more than the deepest codec needs.
            let lag = film.iter().zip(&times).map(|(p, d)| p - d).max();
            assert!(lag.unwrap() <= 24, "{ahead}: {lag:?}");
        }
    }

    #[test]
    fn a_picture_that_is_still_to_come_leaves_a_gap() {
        let mut decoding = Decoding::new(None);
        let mut gap = |number: i64| {
            let at = Time::from_millis(number * 40);
            let until = at + Time::from_millis(40);
            decoding.time((at, until), std::iter::empty(), false);
            decoding.gap().map(|gap| (gap.as_seconds() * 25.).round())
        };
        let gaps = [0, 8, 4, 2, 1, 3, 6, 5, 7].map(&mut gap);
        let gaps = gaps.map(|gap| gap.unwrap_or(-1.));
        assert_eq!(gaps, [-1., 1., 1., 1., 3., 5., 5., 7., -1.]);
    }

    #[test]
    fn what_a_header_says_settles_pictures_sooner() {
        let at = |number: i64| Time::from_millis(number * 1_000);
        let settled = |held, film: &[i64]| {
            let mut decoding = Decoding::new(held);
            let (given, next) = film.split_at(film.len() / 2);
            for number in given {
                decoding.time((at(*number), at(*number)), std::iter::empty(), false);
            }
            decoding.settled(next.iter().map(|number| at(*number)))
        };
        // At most two pictures of these wait for others, and then number 7 can be next.
        let film = [0, 4, 2, 1, 3, 8, 6, 5];
        assert_eq!(settled(Some(2), &film), at(5));
        assert_eq!(settled(Some(0), &[0, 1, 2, 3]), at(3));
        // Nobody knows, or not enough of them are known.
        assert_eq!(settled(None, &film), NEVER);
        assert_eq!(settled(Some(2), &[0, 4]), NEVER);
        // The header lies. The first pictures show it.
        assert_eq!(settled(Some(0), &film), at(5));
        assert_eq!(settled(Some(u32::MAX), &film), NEVER);
    }

    #[test]
    fn times_that_make_no_sense_only_go_forward() {
        let film = [100, 0, 90, -50, 1_000_000, 3, i64::from(i32::MAX), 5];
        for ahead in [0, 2, 100] {
            assert!(times(&film, ahead).is_sorted());
        }
    }
}
