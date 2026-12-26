//! The bytes that a reader looks at, and how it asks for others.

/// The longest single read. A host may refuse a longer one.
pub(super) const READ: usize = 256 * 1024;

/// Bytes that a reader cannot go on without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Need {
    /// Where to read.
    pub offset: u64,
    /// How much. Never zero, and all of it lies within the file.
    pub count: usize,
    // Everything from here on is still of use.
    keep: u64,
}

/// One stretch of a file.
///
/// A reader never waits. It calls [`view`](Self::view) for whatever it wants to
/// look at, and returns the [`Need`] to its host if that is not here. The host
/// reads it, hands it to [`fill`](Self::fill) and lets the reader try again. So
/// a reader may only change its own state after it saw everything it needs for
/// that change.
pub(super) struct Window {
    size: u64,
    at: u64,
    bytes: Vec<u8>,
    ahead: usize,
    pin: u64,
}

impl Window {
    /// Look into a file of this size. Every read is at least `ahead` bytes long, as
    /// far as the file goes.
    pub fn new(size: u64, ahead: usize) -> Self {
        Self {
            size,
            at: 0,
            bytes: Vec::new(),
            ahead: ahead.min(READ),
            pin: u64::MAX,
        }
    }

    /// The same with the bytes from a place on that are here already.
    pub fn with(size: u64, ahead: usize, at: u64, bytes: Vec<u8>) -> Self {
        Self {
            at,
            bytes,
            ..Self::new(size, ahead)
        }
    }

    /// The length of the file.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Keep what is here from this place on. A reader that looks at one place first
    /// and then at another behind it says so, or it would lose one for the other.
    pub fn pin(&mut self, at: u64) {
        self.pin = at;
    }

    /// From now on, every read is at least so many bytes long.
    pub fn stride(&mut self, ahead: usize) {
        self.ahead = ahead.min(READ);
    }

    /// All that is here from a place on. Looking at it never takes a read.
    pub fn here(&self, at: u64) -> &[u8] {
        let from = at.checked_sub(self.at);
        let from = from.and_then(|from| usize::try_from(from).ok());
        from.and_then(|from| self.bytes.get(from..)).unwrap_or(&[])
    }

    /// Bytes from a place on. There are fewer than `count` only at the end of the
    /// file.
    pub fn view(&self, at: u64, count: usize) -> Result<&[u8], Need> {
        let left = usize::try_from(self.size.saturating_sub(at)).unwrap_or(usize::MAX);
        let count = count.min(left);
        if count == 0 {
            return Ok(&[]);
        }
        let here = self.here(at);
        if let Some(view) = here.get(..count) {
            return Ok(view);
        }
        // Only what is next to the new bytes can stay with them.
        let pinned = !here.is_empty() && (self.at..at).contains(&self.pin);
        let more = (count - here.len()).max(self.ahead).min(READ);
        Err(Need {
            offset: at + here.len() as u64,
            count: more.min(left - here.len()),
            keep: if pinned { self.pin } else { at },
        })
    }

    /// Take in what a [`Need`] asked for.
    pub fn fill(&mut self, need: Need, bytes: &[u8]) {
        let kept = usize::try_from(need.offset - need.keep).unwrap_or(0);
        self.bytes
            .drain(..self.bytes.len() - kept.min(self.bytes.len()));
        self.bytes.extend_from_slice(bytes);
        self.at = need.keep;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(window: &mut Window, file: &[u8], need: Need) {
        let from = need.offset as usize;
        window.fill(need, &file[from..from + need.count]);
    }

    #[test]
    fn a_view_shows_the_file_wherever_it_looks() {
        let file: Vec<u8> = (0..60_000_u32).map(|i| (i * 7 / 3) as u8).collect();
        let mut window = Window::new(file.len() as u64, 1_000);
        // Forward, backward, across the end of what is here and past the file.
        let places = [
            (0, 12),
            (500, 499),
            (900, 300),
            (1_100, 5_000),
            (300, 4),
            (59_990, 100),
            (60_000, 10),
            (70_000, 10),
        ];
        for (at, count) in places {
            let mut reads = 0;
            while let Err(need) = window.view(at, count) {
                supply(&mut window, &file, need);
                reads += 1;
                assert!(reads < 3);
            }
            let end = (at as usize + count).min(file.len());
            let expected = file.get(at as usize..end).unwrap_or(&[]);
            assert_eq!(window.view(at, count), Ok(expected));
            // There can be more than that.
            assert!(window.here(at).starts_with(expected));
        }
        assert_eq!(window.here(0), []);
    }

    #[test]
    fn a_long_view_arrives_in_several_reads() {
        let file = vec![7; 3 * READ + 5];
        let mut window = Window::new(file.len() as u64, 16);
        let mut reads = Vec::new();
        while let Err(need) = window.view(5, 3 * READ) {
            supply(&mut window, &file, need);
            reads.push(need.count);
        }
        assert_eq!(reads, [READ, READ, READ]);
    }

    #[test]
    fn a_reader_can_change_how_much_it_reads_at_once() {
        let mut window = Window::new(9_000, 4_000);
        assert_eq!(window.view(5, 8).unwrap_err().count, 4_000);
        window.stride(100);
        assert_eq!(window.view(5, 8).unwrap_err().count, 100);
        assert_eq!(window.view(5, 800).unwrap_err().count, 800);
    }
}
