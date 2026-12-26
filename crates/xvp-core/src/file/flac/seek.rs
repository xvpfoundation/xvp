//! Find the place where playing should begin.

/// Closer than this, it is quicker to read on than to look for a better place.
pub const NEAR: u64 = 128 * 1024;
/// More looks than any search takes.
const MAX_LOOKS: usize = 64;

/// A place in the file, and the sample that is heard from there on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub at: u64,
    pub time: u64,
}

/// What to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Look for a frame from this place on.
    Look(u64),
    /// Go from frame to frame, beginning at this place.
    Walk(u64),
    /// Go on to the next frame.
    Stay,
    /// Begin with the frame that was found.
    Take,
}

/// A search for the frame with a sample.
///
/// Sound takes nearly the same number of bytes every second. So each look tries the place
/// where the frame should be, or a little before it. If that moves the same end of the
/// range again and again, the sound is not as even as that. Then every look goes further
/// from this end, at most to the middle, which bounds their number.
///
/// Once the place is near, the search goes there frame by frame. If that way is much
/// longer than it seemed, more looks are quicker.
pub struct Hunt {
    /// The sample to hear.
    goal: u64,
    /// A frame that begins early enough, and a place from where on none does.
    low: Point,
    high: Point,
    /// The usual length of a frame, and what is near for this file.
    frame: u64,
    near: u64,
    /// Where the goal should be, and where the last look for it began.
    place: u64,
    tried: u64,
    looks: usize,
    /// How many looks in a row moved the low end, or the high one if this is negative.
    row: i32,
    /// Where the search began to go from frame to frame.
    walk: Option<u64>,
}

impl Hunt {
    /// Start between the first frame and the end of the sound. `frame` is how many bytes a
    /// frame usually has.
    pub fn new(goal: u64, low: Point, high: Point, frame: u64) -> Self {
        Self {
            goal,
            low,
            high,
            frame,
            near: NEAR.max(3 * frame),
            place: low.at,
            tried: low.at,
            looks: 0,
            row: 0,
            walk: None,
        }
    }

    /// Where the goal should be, as far as the search knows.
    pub fn place(&self) -> u64 {
        self.place
    }

    /// The first move. The index of the file says which points are around the goal. It can
    /// be wrong, so it only helps to guess.
    pub fn start(&mut self, index: &[Point]) -> Move {
        let next = index.partition_point(|point| point.time <= self.goal);
        let low = next.checked_sub(1).and_then(|last| index.get(last));
        let (low, high) = (low.unwrap_or(&self.low), index.get(next));
        self.go(*low, *high.unwrap_or(&self.high))
    }

    /// The next move, after the last one led to this frame with so many samples, or to
    /// none.
    pub fn go_on(&mut self, found: Option<Point>, samples: u32) -> Move {
        let early = found.filter(|point| point.time <= self.goal);
        match (early, self.walk) {
            (Some(point), _) if self.goal - point.time < samples.into() => return Move::Take,
            // The right one is missing, so this is the best.
            (None, Some(_)) => return Move::Take,
            (Some(point), Some(from)) => {
                self.low = point;
                if point.at.saturating_sub(from) <= 2 * self.near || self.looks >= MAX_LOOKS {
                    return Move::Stay;
                }
                // As far as after several looks.
                self.row = self.row.max(0) + 3;
            }
            (Some(point), None) => {
                self.low = point;
                self.row = self.row.max(0) + 1;
            }
            (None, None) => {
                self.high.at = self.tried;
                self.high.time = found.map_or(self.high.time, |point| point.time);
                self.row = self.row.min(0) - 1;
            }
        }
        self.looks += 1;
        self.go(self.low, self.high)
    }

    // Go to where the goal lies between two points, or further if that failed before.
    fn go(&mut self, low: Point, high: Point) -> Move {
        let place = place(self.goal, low, high);
        let middle = low.at.midpoint(high.at);
        // Twice in a row can be by chance.
        let more = 4_u64.saturating_pow(self.row.unsigned_abs().saturating_sub(2));
        let place = if self.row > 0 {
            // What seemed to be near was not.
            let least = self.walk.map_or(0, |_| self.near);
            let way = (place - low.at).max(least).saturating_mul(more);
            place.max(middle.min(low.at.saturating_add(way)))
        } else {
            let way = high.at.saturating_sub(place).saturating_mul(more);
            place.min(middle.max(high.at.saturating_sub(way)))
        };
        self.place = place.min(self.high.at).max(self.low.at);
        if self.place - self.low.at <= self.near || self.looks >= MAX_LOOKS {
            self.walk = Some(self.low.at);
            // The last look ended there.
            let is_here = self.row > 0;
            return if is_here {
                Move::Stay
            } else {
                Move::Walk(self.low.at)
            };
        }
        self.walk = None;
        // The nearer one tells how far off the place can be. Then it takes up to one frame
        // to see the next one.
        let way = self.place.saturating_sub(low.at);
        let rest = high.at.saturating_sub(self.place);
        let early = way.min(rest) / 16 + NEAR / 8 + self.frame * 3 / 2;
        let at = low.at + way.saturating_sub(early);
        // Neither end is worth another look.
        self.tried = at.clamp(self.low.at + 1, self.high.at - 1);
        Move::Look(self.tried)
    }
}

/// Where the goal lies between two points, if every sample takes as many bytes.
fn place(goal: u64, low: Point, high: Point) -> u64 {
    let bytes = high.at.saturating_sub(low.at);
    let samples = high.time.saturating_sub(low.time);
    let part = goal.saturating_sub(low.time).min(samples);
    let way = (u128::from(bytes) * u128::from(part)).checked_div(samples.into());
    // Without any samples between them, it can be anywhere.
    let way = way.and_then(|way| u64::try_from(way).ok()).unwrap_or(bytes);
    low.at + way
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLES: u64 = 4096;

    /// Frames with these sizes, and the end of the last one.
    fn frames(sizes: impl Iterator<Item = u64>) -> (Vec<Point>, Point) {
        let mut next = Point { at: 100, time: 0 };
        let mut all = Vec::new();
        for size in sizes {
            all.push(next);
            next = Point {
                at: next.at + size,
                time: next.time + SAMPLES,
            };
        }
        (all, next)
    }

    /// Which frame the search finds, how often it looked, and how far it went from frame to
    /// frame.
    fn search(all: &[Point], end: Point, index: &[Point], goal: u64) -> (Point, usize, u64) {
        let frame = (end.at - all[0].at) / all.len() as u64;
        let mut hunt = Hunt::new(goal, all[0], end, frame);
        let mut next = hunt.start(index);
        let (mut at, mut looks, mut way) = (0, 0, 0);
        loop {
            match next {
                Move::Look(from) => {
                    assert!(from > all[0].at && from < end.at);
                    looks += 1;
                    at = all.partition_point(|point| point.at < from);
                }
                Move::Walk(from) => {
                    let start = all.iter().position(|point| point.at == from);
                    at = start.expect("the place of a frame");
                }
                Move::Stay => {
                    way += all.get(at + 1).unwrap_or(&end).at - all[at].at;
                    at += 1;
                }
                Move::Take => return (all[at], looks, way),
            }
            if next != Move::Take {
                next = hunt.go_on(all.get(at).copied(), SAMPLES as u32);
            }
        }
    }

    /// Search for many moments. The most looks that it took, and the longest way from frame
    /// to frame, as a multiple of what is near.
    fn check(size: impl Fn(u64) -> u64, index: impl Fn(&[Point]) -> Vec<Point>) -> (usize, u64) {
        let (all, end) = frames((0..5_000).map(size));
        let index = index(&all);
        let (mut most, mut longest) = (0, 0);
        for part in 0..=200 {
            let goal = (end.time - 1) * part / 200;
            let (found, looks, way) = search(&all, end, &index, goal);
            assert_eq!(found.time, goal / SAMPLES * SAMPLES, "{part}");
            (most, longest) = (most.max(looks), longest.max(way));
        }
        (most, longest.div_ceil(NEAR))
    }

    fn none(_: &[Point]) -> Vec<Point> {
        Vec::new()
    }

    /// An entry for every 100 frames.
    fn right(all: &[Point]) -> Vec<Point> {
        all.iter().step_by(100).copied().collect()
    }

    fn quiet_and_loud(number: u64) -> u64 {
        if (number / 300).is_multiple_of(2) {
            500
        } else {
            9_000
        }
    }

    fn loud_at_the_end(number: u64) -> u64 {
        if number < 4_000 { 30 } else { 9_000 }
    }

    #[test]
    fn a_search_takes_more_looks_if_the_sound_is_uneven() {
        assert_eq!(check(|number| 8_000 + number % 7 * 100, none), (2, 1));
        assert_eq!(check(quiet_and_loud, none), (9, 3));
        assert_eq!(check(loud_at_the_end, none), (7, 1));
        assert_eq!(check(|number| 15_000 - number.min(100) * 149, none), (5, 3));
        // All of this is near.
        assert_eq!(check(|_| 20, none), (0, 1));
    }

    #[test]
    fn a_way_that_is_longer_than_it_seemed_takes_more_looks_instead() {
        // Most of the time is near the end, so everything else seems to be near the start.
        let quiet_at_the_end = |number| if number < 2_500 { 9_000 } else { 16 };
        assert_eq!(check(quiet_at_the_end, none), (9, 2));
    }

    #[test]
    fn an_index_is_as_good_as_it_is_right() {
        assert_eq!(check(quiet_and_loud, right), (3, 1));
        assert_eq!(check(loud_at_the_end, right), (1, 1));
        let wrong = |all: &[Point]| {
            let mut index = right(all);
            index.iter_mut().for_each(|point| point.at += 7_000_000);
            index
        };
        assert_eq!(check(loud_at_the_end, wrong), (7, 1));
    }

    #[test]
    fn a_search_ends_whatever_it_finds() {
        let low = Point { at: 5, time: 9 };
        let high = Point {
            at: 1 << 50,
            time: 99,
        };
        let late = Point {
            at: 0,
            time: u64::MAX,
        };
        for found in [None, Some(low), Some(high), Some(late)] {
            for goal in [0, 50, u64::MAX] {
                // The entries of this index are in the wrong order.
                let mut hunt = Hunt::new(goal, low, high, 1000);
                let mut next = hunt.start(&[high, low]);
                let mut looks = 0;
                while let Move::Look(from) = next {
                    assert!((low.at..high.at).contains(&from));
                    looks += 1;
                    next = hunt.go_on(found, 1);
                }
                assert!(looks <= MAX_LOOKS);
            }
        }
    }
}
