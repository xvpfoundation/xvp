//! When pictures of H.264 and H.265 are shown that do not say so.
//!
//! A packet states the time of the first picture in it, and some writers put several in one.
//! But every picture has a number that tells its place among the others. Two with a time
//! show how long it takes from one number to the next.

use super::timeline::SECOND;
use crate::file::avi::order::Count;
use crate::transmux::Number;

/// No picture is shown so much later than it is decoded.
const WAIT: i64 = 10 * SECOND;

/// Follows the pictures in decoding order. All times are in parts of a tick.
#[derive(Debug)]
pub struct Order {
    count: Count,
    /// The numbers from one picture to the next, unless their times say otherwise.
    usual: i64,
    /// The last picture with a time: its place, and that time.
    anchor: Option<((u32, i64), i64)>,
    /// How long a number of numbers takes.
    pace: Option<(i64, i64)>,
    /// When the last of all pictures so far is shown.
    last: i64,
    /// How much later than it was decoded the last picture was shown.
    delay: i64,
}

impl Order {
    /// H.264 counts the halves of pictures, and H.265 whole ones.
    pub fn new(usual: i64) -> Self {
        Self {
            count: Count::default(),
            usual,
            anchor: None,
            pace: None,
            last: i64::MIN,
            delay: 0,
        }
    }

    /// When a picture is shown, and whether that is certain. `lasts` is how long a picture
    /// lasts by the headers.
    pub fn time(
        &mut self,
        number: Option<Number>,
        stated: Option<i64>,
        decode: i64,
        lasts: Option<i64>,
        parts: i64,
    ) -> (i64, bool) {
        let place = number.map(|number| self.count.next(number));
        let near = |time: &i64| time.abs_diff(decode) <= (WAIT * parts).unsigned_abs();
        let found = stated.or_else(|| self.find(place?, lasts, number?.fresh).filter(near));
        // Without numbers, pictures are shown in the order in which they come.
        let time = found.unwrap_or(decode + self.delay);
        if let (Some(place), Some(stated)) = (place, stated) {
            if let Some((before, time)) = self.anchor
                && before.0 == place.0
                && let (numbers, passed) = (place.1 - before.1, stated - time)
                && numbers != 0
                && (1..=SECOND * parts).contains(&(passed / numbers))
            {
                self.pace = Some((passed, numbers));
            }
            self.anchor = Some((place, stated));
        } else if let (Some(place), Some(found)) = (place, found)
            && self.anchor.is_none_or(|(before, _)| before.0 != place.0)
        {
            self.anchor = Some((place, found));
        }
        if stated.is_some() {
            self.delay = time - decode;
        }
        self.last = self.last.max(time);
        (time, found.is_some())
    }

    // The time that follows from the number of a picture.
    fn find(&self, place: (u32, i64), lasts: Option<i64>, fresh: bool) -> Option<i64> {
        let (before, time) = self.anchor?;
        if before.0 != place.0 {
            // Everything before it was shown by then.
            return lasts.filter(|_| fresh).map(|lasts| self.last + lasts);
        }
        let (passed, numbers) = self.pace.or(lasts.map(|lasts| (lasts, self.usual)))?;
        let numbers = i128::from(numbers);
        let passed = i128::from(place.1 - before.1) * i128::from(passed);
        let passed = (passed + numbers / 2).div_euclid(numbers);
        time.checked_add(i64::try_from(passed).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: i64 = 8;

    /// The times of pictures in ticks, from their numbers and the times that some of them
    /// state. `-1` stands for none.
    fn times(usual: i64, lasts: Option<i64>, pictures: &[(u32, i64)]) -> Vec<Option<i64>> {
        let mut order = Order::new(usual);
        let rows = pictures.iter().zip(0..);
        rows.map(|(&(low, stated), index)| {
            let number = Number {
                low,
                bits: 4,
                fresh: low == 0,
                needed: low % 4 == 0,
            };
            let stated = Some(stated * PARTS).filter(|&stated| stated >= 0);
            let lasts = lasts.map(|lasts| lasts * PARTS);
            let decode = index * 3600 * PARTS;
            let (time, sure) = order.time(Some(number), stated, decode, lasts, PARTS);
            sure.then_some(time / PARTS)
        })
        .collect()
    }

    #[test]
    fn the_number_of_a_picture_tells_when_it_is_shown() {
        // Two pictures that nobody needs lie between those that others need, and the
        // numbers go up by two.
        let pictures = [
            (0, 7200),
            (4, 14400),
            (2, -1),
            (8, -1),
            (6, -1),
            (12, -1),
            (10, -1),
        ];
        let expected = [7200, 14400, 10800, 21600, 18000, 28800, 25200].map(Some);
        assert_eq!(times(2, None, &pictures), expected);
        // After 15 the lower bits begin again, but not the numbers.
        let pictures = [(0, 7200), (4, 14400), (8, -1), (12, -1), (1, -1), (4, -1)];
        let expected = [7200, 14400, 21600, 28800, 37800, 43200].map(Some);
        assert_eq!(times(2, None, &pictures), expected);
    }

    #[test]
    fn the_headers_tell_the_pace_until_two_pictures_do() {
        let pictures = [(0, 7200), (4, -1), (2, -1), (8, 14400), (12, -1)];
        let expected = [7200, 14400, 10800, 14400, 18000].map(Some);
        assert_eq!(times(2, Some(3600), &pictures), expected);
        // Otherwise nobody knows it.
        assert_eq!(times(2, None, &pictures)[1], None);
    }

    #[test]
    fn times_that_cannot_be_right_do_not_set_the_pace() {
        // The second one would be shown before the first one, or long after it.
        for wrong in [3600, 367_600] {
            let pictures = [(0, 7200), (4, wrong), (8, -1)];
            let expected = [7200, wrong, wrong + 7200].map(Some);
            assert_eq!(times(2, Some(3600), &pictures), expected);
        }
    }

    #[test]
    fn no_picture_waits_for_ever() {
        // Each number is as far from the last one as can be, and takes seconds.
        let mut order = Order::new(1);
        let lasts = Some(10 * SECOND * PARTS);
        for picture in 0..100_000_u32 {
            let number = Number {
                low: (picture & 1) << 15 | picture << 14 & 0x7fff,
                bits: 16,
                fresh: false,
                needed: true,
            };
            let decode = i64::from(picture) * 3600 * PARTS;
            let stated = (picture == 0).then_some(0);
            let (time, _) = order.time(Some(number), stated, decode, lasts, PARTS);
            assert!(time.abs_diff(decode) <= 10 * SECOND as u64 * PARTS as u64);
        }
    }

    #[test]
    fn a_new_start_follows_on_the_last_picture() {
        let pictures = [
            (0, 7200),
            (4, 14400),
            (2, -1),
            (0, -1),
            (4, -1),
            (0, 90_000),
            (2, -1),
        ];
        let expected = [7200, 14400, 10800, 18000, 25200, 90_000, 93_600].map(Some);
        assert_eq!(times(2, Some(3600), &pictures), expected);
    }
}
