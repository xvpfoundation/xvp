//! Step from tag to tag, and find the next one where nothing tells its place.

use super::Flv;
use super::clock::{Clock, LEAD};
use super::seek::Cue;
use super::tag::{HEAD, LOOK, TAIL, Tag};
use crate::file::window::{Need, Window};

/// How far one read looks for a tag. Most pictures are shorter.
const SEARCH: usize = 64 * 1024;
/// Damage that is longer ends the film.
const DAMAGE: u64 = 8 * 1024 * 1024;
/// How often a search takes something long for a tag before it only believes short ones.
/// Each time costs two reads.
const WRONG: u32 = 4;

/// A search for the next tag from any place on.
///
/// Many bytes can look like a tag by chance. So one only counts if it fits to the others
/// of the file and one more follows it.
#[derive(Clone, Copy, Debug)]
struct Search {
    /// Nothing before this place is one.
    from: u64,
    to: u64,
    /// One that ends beyond what was read.
    long: Option<Tag>,
    /// How many of those were none.
    wrong: u32,
}

impl Search {
    /// The first tag between the two places.
    fn run(&mut self, window: &Window, file: &Flv) -> Result<Option<Tag>, Need> {
        loop {
            if let Some(tag) = self.long {
                let end = tag.next - TAIL;
                let behind = window.view(end, TAIL as usize + LOOK)?;
                if follows(file, end, behind) == Some(true) {
                    return Ok(Some(tag));
                }
                (self.from, self.long, self.wrong) = (tag.at + 1, None, self.wrong + 1);
            }
            if self.from >= self.to {
                return Ok(None);
            }
            let bytes = window.view(self.from, SEARCH)?;
            let most = usize::try_from(self.to - self.from).unwrap_or(SEARCH);
            for (within, rest) in tails(bytes).take(most) {
                // Few bytes come this far.
                if !matches!(rest.first(), Some(8 | 9 | 18)) {
                    continue;
                }
                let at = self.from + within as u64;
                let Some(tag) = Tag::read(at, rest).filter(|tag| file.knows(tag, rest)) else {
                    continue;
                };
                let end = tag.next - TAIL;
                let behind = usize::try_from(end - at).ok();
                let behind = behind.and_then(|size| rest.get(size..)).unwrap_or(&[]);
                match follows(file, end, behind) {
                    Some(true) => return Ok(Some(tag)),
                    Some(false) => {}
                    None => self.long = self.long.or(Some(tag)),
                }
            }
            if self.long.is_some() && self.wrong < WRONG {
                continue;
            }
            self.long = None;
            if bytes.len() < SEARCH {
                return Ok(None);
            }
            // One can lie across two reads.
            self.from += (bytes.len() - LOOK) as u64;
        }
    }
}

// Every place in some bytes with what follows from there on.
fn tails(bytes: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    (0..bytes.len()).filter_map(|at| Some((at, bytes.get(at..)?)))
}

// Whether a tag that ends at a place has another one or the end of the file behind it.
// None if there are too few bytes to tell.
fn follows(file: &Flv, end: u64, behind: &[u8]) -> Option<bool> {
    if end + TAIL >= file.size {
        return Some(true);
    }
    let next = behind.get(TAIL as usize..).unwrap_or_default();
    if next.len() < LOOK && end + (behind.len() as u64) < file.size {
        return None;
    }
    // One that is cut off at the end of the file is one too.
    let next = Tag::read(end + TAIL, next);
    Some(next.is_some_and(|next| file.stream.is_none_or(|stream| stream == next.stream)))
}

/// Goes from one tag to the next.
#[derive(Clone, Copy, Debug)]
pub struct Tags {
    at: u64,
    /// Something is damaged here.
    search: Option<Search>,
}

impl Tags {
    /// Start at the place of a tag.
    pub fn new(at: u64) -> Self {
        Self { at, search: None }
    }

    /// Start with the first tag that begins between two places.
    pub fn between(from: u64, to: u64) -> Self {
        let search = Search {
            from,
            to,
            long: None,
            wrong: 0,
        };
        Self {
            at: from,
            search: Some(search),
        }
    }

    /// Where the next tag should be.
    pub fn reached(&self) -> u64 {
        self.at
    }

    /// The next tag, or nothing at the end of the file. One that is cut off there is none.
    pub fn next(&mut self, window: &Window, file: &Flv) -> Result<Option<Tag>, Need> {
        if self.search.is_none() {
            let bytes = window.view(self.at, LOOK)?;
            if bytes.len() <= HEAD {
                return Ok(None);
            }
            let tag = Tag::read(self.at, bytes);
            if let Some(tag) = tag.filter(|tag| tag.next - TAIL <= file.size) {
                self.at = tag.next;
                return Ok(Some(tag));
            }
            let end = file.size.min(self.at.saturating_add(DAMAGE));
            *self = Self::between(self.at + 1, end);
        }
        let found = match &mut self.search {
            Some(search) => search.run(window, file)?,
            None => None,
        };
        (self.at, self.search) = (found.map_or(file.size, |tag| tag.next), None);
        Ok(found)
    }
}

/// Goes from tag to tag and tells when each comes.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    tags: Tags,
    clock: Clock,
    /// A tag that comes at a strange time. The next one tells whether that is right.
    odd: Option<Tag>,
    /// The one that did.
    next: Option<Tag>,
}

impl Walk {
    /// Start at the first tag of a file of which nothing is known yet.
    pub fn first(at: u64) -> Self {
        Self::with(at, Clock::default())
    }

    /// Start at the place of any tag.
    pub fn new(at: u64, file: &Flv) -> Self {
        Self::with(at, Clock::new(file.part(at)))
    }

    fn with(at: u64, clock: Clock) -> Self {
        Self {
            tags: Tags::new(at),
            clock,
            odd: None,
            next: None,
        }
    }

    /// How far into the file it is.
    pub fn reached(&self) -> u64 {
        self.tags.reached()
    }

    /// What tells the clock of the last tag from others in the file.
    pub fn shift(&self) -> i64 {
        self.clock.shift()
    }

    /// The next tag, and its time in milliseconds.
    pub fn next(&mut self, window: &Window, file: &Flv) -> Result<Option<(Tag, i64)>, Need> {
        loop {
            if let Some(odd) = self.odd {
                let next = self.tags.next(window, file)?;
                (self.odd, self.next) = (None, next);
                // If that goes on at the old time, the stamp is damaged.
                let next = next.filter(Tag::is_media);
                let time = if next.is_some_and(|next| self.clock.continues(&next)) {
                    self.clock.repair(&odd)
                } else {
                    let (time, part) = self.clock.jump(&odd);
                    if let Some(part) = part {
                        file.learn(part);
                    }
                    time
                };
                return Ok(Some((odd, time)));
            }
            let tag = match self.next.take() {
                Some(tag) => tag,
                None => match self.tags.next(window, file)? {
                    Some(tag) => tag,
                    None => return Ok(None),
                },
            };
            if !tag.is_media() {
                return Ok(Some((tag, self.clock.last())));
            }
            // One that is long past was learned by someone who began in the middle.
            let start = file.starts(tag.at);
            if let Some(part) = start.filter(|part| part.time > self.clock.last() - LEAD) {
                return Ok(Some((tag, self.clock.restart(&tag, part))));
            }
            if self.clock.fits(&tag) {
                return Ok(Some((tag, self.clock.accept(&tag))));
            }
            self.odd = Some(tag);
        }
    }
}

/// The place and the time of the first tag with sound or a picture from another one on, by
/// the clock that counts there.
pub fn moment(
    tags: &mut Tags,
    window: &Window,
    file: &Flv,
    until: u64,
) -> Result<Option<Cue>, Need> {
    while tags.reached() < until
        && let Some(tag) = tags.next(window, file)?
    {
        if tag.is_media() {
            let time = Clock::new(file.part(tag.at)).read(tag.stamp);
            return Ok(Some(Cue { time, at: tag.at }));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::Kind;

    /// A tag of a kind with a stamp, some data and its size behind it.
    pub fn tag(kind: u8, stamp: u32, data: &[u8]) -> Vec<u8> {
        let [_, x, y, z] = (data.len() as u32 + 1).to_be_bytes();
        let [high, a, b, c] = stamp.to_be_bytes();
        let form = if kind == 8 { 0x2f } else { 0x12 };
        let head = [kind, x, y, z, a, b, c, high, 0, 0, 0, form];
        [&head[..], data, &(data.len() as u32 + 12).to_be_bytes()].concat()
    }

    fn file(bytes: &[u8]) -> Flv {
        Flv {
            size: bytes.len() as u64,
            stream: Some([0; 3]),
            ..Flv::default()
        }
    }

    /// Run a step with whatever it needs, and count the reads.
    fn run<T>(bytes: &[u8], mut step: impl FnMut(&Window, &Flv) -> Result<T, Need>) -> (T, usize) {
        let file = file(bytes);
        let mut window = Window::new(file.size, 1);
        let mut reads = 0;
        loop {
            match step(&window, &file) {
                Ok(result) => return (result, reads),
                Err(need) => {
                    reads += 1;
                    assert!(reads < 1000);
                    window.fill(need, &bytes[need.offset as usize..][..need.count]);
                }
            }
        }
    }

    fn find(bytes: &[u8], from: u64) -> (Option<u64>, usize) {
        let mut tags = Tags::between(from, bytes.len() as u64);
        let (tag, reads) = run(bytes, |window, file| tags.next(window, file));
        (tag.map(|tag| tag.at), reads)
    }

    /// The times of all tags with sound or a picture.
    fn walk(bytes: &[u8]) -> Vec<(Kind, i64)> {
        let mut walk = Walk::first(0);
        let step = |window: &Window, file: &Flv| walk.next(window, file);
        let mut all = Vec::new();
        let mut step = step;
        while let Some((tag, time)) = run(bytes, &mut step).0 {
            all.push((tag.kind, time));
        }
        all
    }

    #[test]
    fn a_search_finds_a_tag_that_another_one_or_the_end_follows() {
        let one = tag(9, 0, &[7; 300]);
        let two = [&[3; 50][..], &one, &one].concat();
        assert_eq!(find(&two, 0).0, Some(50));
        assert_eq!(find(&two, 51).0, Some(50 + one.len() as u64));
        assert_eq!(find(&two, 51 + one.len() as u64).0, None);
        // Without the size behind the last one, and with a part of another.
        let end = two.len();
        assert_eq!(find(&two[..end - 4], 51).0, Some(50 + one.len() as u64));
        assert_eq!(find(&two[..end - 50], 0).0, Some(50));
        assert_eq!(find(&two[..end - 50], 51).0, None);
        // Something else follows.
        let alone = [&one[..], &[0x55; 400]].concat();
        assert_eq!(find(&alone, 0).0, None);
        // Another stream.
        let mut other = two.clone();
        other[50 + 10] = 1;
        assert_eq!(find(&other, 0).0, Some(50 + one.len() as u64));
    }

    #[test]
    fn a_search_reads_little_for_long_tags() {
        // Half a megabyte each, so that the next one is not in the same read.
        let one = tag(9, 0, &[7; 500_000]);
        let bytes = [&[3; 70_000][..], &one, &one].concat();
        assert_eq!(find(&bytes, 0), (Some(70_000), 3));
    }

    #[test]
    fn bytes_that_look_like_tags_do_not_keep_a_search() {
        // Each of them seems to end somewhere further on.
        let fake = [9, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x12];
        let bytes = [fake.repeat(20_000), tag(8, 0, &[1; 20]).repeat(3)].concat();
        let (found, reads) = find(&bytes, 0);
        assert_eq!(found, Some(240_000));
        assert!(reads < 15, "{reads}");
    }

    #[test]
    fn the_next_tag_tells_whether_a_strange_time_is_right() {
        let tags = |stamps: &[(u8, u32)]| -> Vec<u8> {
            stamps
                .iter()
                .flat_map(|&(kind, stamp)| tag(kind, stamp, &[5; 9]))
                .collect()
        };
        let times = |stamps: &[(u8, u32)]| -> Vec<i64> {
            walk(&tags(stamps)).iter().map(|&(_, time)| time).collect()
        };
        // Damage.
        let stamps = [(9, 0), (8, 5), (9, 7_000_000), (8, 28), (9, 80)];
        assert_eq!(times(&stamps), [0, 5, 20, 28, 80]);
        // Another clock.
        let stamps = [(9, 50_000), (8, 50_005), (9, 0), (8, 5), (9, 40)];
        assert_eq!(times(&stamps), [50_000, 50_005, 50_045, 50_050, 50_085]);
        // Slides, each of them far from the others.
        let stamps = [(9, 0), (9, 10_000), (9, 25_000), (9, 31_000)];
        assert_eq!(times(&stamps), [0, 10_000, 25_000, 31_000]);
    }

    #[test]
    fn damage_ends_with_the_next_tag() {
        let good = tag(9, 0, &[5; 90]);
        let bytes = [&good[..], &good, &[0xee; 700], &good, &good].concat();
        assert_eq!(walk(&bytes).len(), 4);
        // One that says it ends behind the file.
        let mut long = bytes.clone();
        long[good.len() + 1] = 0xff;
        assert_eq!(walk(&long).len(), 3);
    }
}
