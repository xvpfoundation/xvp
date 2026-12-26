//! Find the units of a stream of pictures in pieces that are cut at any place. Each begins
//! with 00 00 01.

use crate::transmux::after_start_code;

/// A unit, as far as somebody wants to see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit<'a> {
    /// Where its 00 00 01 lies in the stream.
    pub at: u64,
    /// Whether one more zero lies in front of that.
    pub zero: bool,
    /// Its first bytes, as many as somebody wants to see.
    pub head: &'a [u8],
    /// Whether that is all of it.
    pub whole: bool,
    /// Whether some of what somebody wants to see is missing.
    pub cut: bool,
}

/// See the [module](self).
pub struct Scanner {
    /// How many bytes of a unit to show, by the first one.
    wanted: fn(u8) -> usize,
    /// How many bytes came so far, and the last three of them.
    count: u64,
    last: [u8; 3],
    /// The unit that nobody has seen yet: its place, whether a zero lies in front, and its
    /// bytes so far.
    open: Option<(u64, bool)>,
    head: Vec<u8>,
}

impl Scanner {
    pub fn new(wanted: fn(u8) -> usize) -> Self {
        Self {
            wanted,
            count: 0,
            last: [0xff; 3],
            open: None,
            head: Vec::new(),
        }
    }

    /// How many bytes came so far. The next one has this position in the stream.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// The place in the stream where the next unit to show begins, or can begin.
    pub fn next_place(&self) -> u64 {
        // The zeros of one that nobody can see yet can be here.
        let hidden = self.count.saturating_sub(3);
        self.open.map_or(hidden, |(at, zero)| at - u64::from(zero))
    }

    /// Something is missing here. No unit goes on behind that, so show what there is.
    pub fn tear(&mut self, mut show: impl FnMut(Unit<'_>)) {
        self.last = [0xff; 3];
        if let Some((at, zero)) = self.open {
            self.show(at, zero, None, &mut show);
        }
    }

    /// Go through the next bytes, and show each unit as soon as there is enough of it.
    pub fn feed(&mut self, data: &[u8], mut show: impl FnMut(Unit<'_>)) {
        let mut from = 0;
        loop {
            let next = self.next(data, from);
            let end = next.map_or(data.len(), |next| next.saturating_sub(3));
            if let Some((at, zero)) = self.open {
                self.fill(data.get(from..end).unwrap_or_default());
                let stop = next.map(|next| self.count + next as u64 - 3);
                if stop.is_some() || self.is_full() {
                    self.show(at, zero, stop, &mut show);
                }
            }
            let Some(next) = next else {
                break;
            };
            let before = match next.checked_sub(4) {
                Some(before) => data.get(before),
                None => self.last.get(next.saturating_sub(1)),
            };
            let zero = before == Some(&0);
            self.open = Some((self.count + next as u64 - 3, zero));
            self.head.clear();
            from = next;
        }
        self.count += data.len() as u64;
        for &byte in data.iter().skip(data.len().saturating_sub(3)) {
            self.last = [self.last[1], self.last[2], byte];
        }
    }

    /// Show what is left at the end of the stream.
    pub fn finish(&mut self, mut show: impl FnMut(Unit<'_>)) {
        if let Some((at, zero)) = self.open {
            self.show(at, zero, Some(self.count), &mut show);
        }
    }

    // Show the open unit, which stops at a place in the stream if that is known.
    fn show(&mut self, at: u64, zero: bool, stop: Option<u64>, show: &mut impl FnMut(Unit<'_>)) {
        self.open = None;
        let size = stop.map(|stop| stop.saturating_sub(at + 3));
        let known = size.and_then(|size| usize::try_from(size).ok());
        self.head.truncate(known.unwrap_or(usize::MAX));
        if let Some(&first) = self.head.first() {
            let wanted = self.wanted(first);
            self.head.truncate(wanted);
            show(Unit {
                at,
                zero,
                head: &self.head,
                whole: size == Some(self.head.len() as u64),
                cut: size.is_none() && self.head.len() < wanted,
            });
        }
    }

    fn wanted(&self, first: u8) -> usize {
        (self.wanted)(first).max(1)
    }

    // Keep as much of the unit as somebody wants to see. The zeros of the next one can come
    // right behind that, so it takes three more to know which bytes are its own.
    fn fill(&mut self, data: &[u8]) {
        if let Some(&first) = self.head.first().or(data.first()) {
            let room = (self.wanted(first) + 3).saturating_sub(self.head.len());
            self.head.extend(data.iter().take(room));
        }
    }

    fn is_full(&self) -> bool {
        let first = self.head.first();
        first.is_some_and(|&first| self.head.len() >= self.wanted(first) + 3)
    }

    // Where the first unit behind a place begins. Its zeros can lie in the bytes before.
    fn next(&self, data: &[u8], from: usize) -> Option<usize> {
        if from == 0 {
            match (self.last, data) {
                ([_, 0, 0], [1, ..]) => return Some(1),
                ([_, _, 0], [0, 1, ..]) => return Some(2),
                _ => {}
            }
        }
        Some(from + after_start_code(data.get(from..)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The units of a stream that comes in pieces of one size.
    fn units(stream: &[u8], size: usize) -> Vec<(u64, bool, Vec<u8>)> {
        let mut scanner = Scanner::new(|first| if first == 9 { 100 } else { 3 });
        let mut units = Vec::new();
        let mut show = |unit: Unit<'_>| units.push((unit.at, unit.zero, unit.head.to_vec()));
        for piece in stream.chunks(size) {
            scanner.feed(piece, &mut show);
        }
        assert_eq!(scanner.count(), stream.len() as u64);
        scanner.finish(&mut show);
        units
    }

    #[test]
    fn units_are_found_wherever_the_pieces_end() {
        let stream = b"xyz\0\0\x01\x05abcdef\0\0\0\x01\x09\0\0\x03rest of it\0\0\0\0\0\x01\x07\0\0\x01\0\0\x01\x08z\0\0";
        let expected = [
            (3, false, b"\x05ab".to_vec()),
            // Zeros in front of the next one can be a part of it. The last one is its own.
            (14, true, b"\x09\0\0\x03rest of it\0\0\0".to_vec()),
            (34, true, b"\x07".to_vec()),
            // One without a byte is none.
            (41, false, b"\x08z\0".to_vec()),
        ];
        for size in 1..=stream.len() {
            assert_eq!(units(stream, size), expected, "{size}");
        }
    }

    #[test]
    fn a_unit_comes_as_soon_as_enough_of_it_is_here() {
        let mut scanner = Scanner::new(|_| 2);
        let mut seen = 0;
        scanner.feed(b"\0\0\x01\x05abc", |_| seen += 1);
        assert_eq!(seen, 0);
        scanner.feed(b"d", |unit| {
            assert_eq!(unit.head, b"\x05a");
            seen += 1;
        });
        scanner.feed(b"efg", |_| seen += 1);
        scanner.finish(|_| seen += 1);
        assert_eq!(seen, 1);
    }

    #[test]
    fn nothing_goes_on_behind_a_hole() {
        let mut scanner = Scanner::new(|_| 100);
        scanner.feed(b"\0\0\x01\x05abc\0\0", |_| panic!("not yet"));
        let mut seen = 0;
        scanner.tear(|unit| {
            assert_eq!(unit.head, b"\x05abc\0\0");
            assert!(unit.cut && !unit.whole);
            seen += 1;
        });
        assert_eq!(seen, 1);
        scanner.tear(|_| panic!("it was shown"));
        scanner.feed(b"\x01def", |_| panic!("no unit"));
        scanner.finish(|_| panic!("no unit"));
    }
}
