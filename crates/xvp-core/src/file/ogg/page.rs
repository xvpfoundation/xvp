//! The pages of an Ogg file, and the way from one to the next.
//!
//! Every page has a checksum. So damage never gets through, and the walk goes on with the
//! next page that is whole, wherever that begins.

use crate::file::window::{Need, Window};

/// The name of a page, and the only version there is.
const NAME: &[u8; 5] = b"OggS\0";
/// What a page has in front of the lengths of its segments.
const HEAD: usize = 27;
/// Where the checksum lies in it. It counts as zero for itself.
const SUM: usize = 22;
/// How far one look for the next page behind damage goes.
const SEARCH: usize = 4 * 1024;
/// So many bytes may turn out to be no page before the walk loses its patience.
const PATIENCE: u64 = 1024 * 1024;
/// No stream is as long as this, whatever it counts.
const ENDLESS: i64 = 1 << 56;

/// A page that is whole.
#[derive(Clone, Copy, Debug)]
pub struct Page<'a> {
    /// Where it begins in the file.
    pub at: u64,
    /// Whether its first packet began on an earlier page.
    pub continued: bool,
    /// Whether it is the first page of its stream.
    pub first: bool,
    /// Whether it is the last one.
    pub last: bool,
    /// The position that its stream reaches with the last packet that ends here, in the
    /// terms of the codec. Nothing if no packet ends here, or if the page does not say.
    pub granule: Option<i64>,
    /// The number of its stream.
    pub serial: u32,
    /// Its own number in the stream.
    pub number: u32,
    laces: &'a [u8],
    body: &'a [u8],
}

/// A packet on a page, or the part of it that lies there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece<'a> {
    /// Where it lies in the file.
    pub at: u64,
    pub bytes: &'a [u8],
    /// Whether the packet ends with it.
    pub ends: bool,
}

impl<'a> Page<'a> {
    /// Look at the bytes of a page. None if they are none, or not as they were written.
    fn read(at: u64, bytes: &'a [u8]) -> Option<Self> {
        let (head, rest) = bytes.split_first_chunk::<HEAD>()?;
        let (laces, body) = rest.split_at_checked(head[HEAD - 1].into())?;
        let word = |at: usize| Some(u32::from_le_bytes(*head.get(at..)?.first_chunk()?));
        if checksum(bytes)? != word(SUM)? {
            return None;
        }
        let flags = head[5];
        let granule = i64::from_le_bytes(*head.get(6..)?.first_chunk()?);
        let told = laces.iter().any(|&lace| lace < 255) && (0..ENDLESS).contains(&granule);
        Some(Self {
            at,
            continued: flags & 1 != 0,
            first: flags & 2 != 0,
            last: flags & 4 != 0,
            granule: told.then_some(granule),
            serial: word(14)?,
            number: word(18)?,
            laces,
            body,
        })
    }

    /// Where the next page begins if nothing is wrong.
    pub fn end(&self) -> u64 {
        self.at + (HEAD + self.laces.len() + self.body.len()) as u64
    }

    /// The packets on the page. A segment of less than 255 bytes ends one, so a packet can
    /// end with nothing.
    pub fn pieces(&self) -> impl Iterator<Item = Piece<'a>> + use<'a> {
        let (mut laces, mut body) = (self.laces, self.body);
        let mut at = self.at + (HEAD + laces.len()) as u64;
        std::iter::from_fn(move || {
            let last = laces.iter().position(|&lace| lace < 255);
            let count = last.map_or(laces.len(), |last| last + 1);
            let mine = laces.split_off(..count).filter(|mine| !mine.is_empty())?;
            let size = mine.iter().map(|&lace| usize::from(lace)).sum();
            let piece = Piece {
                at,
                bytes: body.split_off(..size)?,
                ends: last.is_some(),
            };
            at += size as u64;
            Some(piece)
        })
    }
}

/// What each byte does to the checksum, with the polynomial `0x04c11db7`.
const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut sum = (byte as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            sum = sum << 1 ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 };
            bit += 1;
        }
        table[byte] = sum;
        byte += 1;
    }
    table
};

fn add(sum: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(sum, |sum, &byte| {
        let [high, ..] = sum.to_be_bytes();
        sum << 8 ^ TABLE[usize::from(high ^ byte)]
    })
}

/// The checksum that a page should have.
fn checksum(page: &[u8]) -> Option<u32> {
    let sum = add(add(0, page.get(..SUM)?), &[0; 4]);
    Some(add(sum, page.get(SUM + 4..)?))
}

/// A way through the pages of a file.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    at: u64,
    /// Where the pages end.
    end: u64,
    /// Where it began.
    from: u64,
    /// How many bytes it read that turned out to be no page.
    wasted: u64,
}

impl Walk {
    /// Start anywhere. The first page is the next one from there on.
    pub fn new(at: u64, end: u64) -> Self {
        Self {
            at,
            end,
            from: at,
            wasted: 0,
        }
    }

    /// How far it is.
    pub fn at(&self) -> u64 {
        self.at
    }

    /// The next page that is whole, or nothing at the end. It also stops in front of a page
    /// that ends behind `until`, and can go on from there. It never looks any further.
    pub fn next<'a>(&mut self, window: &'a Window, until: u64) -> Result<Option<Page<'a>>, Need> {
        loop {
            let left = self.end.min(until).saturating_sub(self.at);
            if left < HEAD as u64 {
                return Ok(None);
            }
            let head = window.view(self.at, HEAD)?;
            let count = head.get(HEAD - 1).filter(|_| head.starts_with(NAME));
            let Some(&count) = count else {
                self.search(window, left)?;
                continue;
            };
            let table = HEAD + usize::from(count);
            // The lengths can lie behind the end as well.
            let laces = if left < table as u64 {
                &[]
            } else {
                window.view(self.at, table)?.get(HEAD..).unwrap_or_default()
            };
            let body: usize = laces.iter().map(|&lace| usize::from(lace)).sum();
            let size = table + body;
            let end = self.at.saturating_add(size as u64);
            if end > self.end {
                // It was cut off, or this is not the head of a page.
                self.at += 1;
                continue;
            }
            if end > until {
                return Ok(None);
            }
            if let Some(page) = Page::read(self.at, window.view(self.at, size)?) {
                self.at = end;
                return Ok(Some(page));
            }
            // Something else has the name of a page, or a page is damaged. The next one can
            // begin anywhere. But looking at so many bytes for each step of one must not go
            // on forever, however often the name comes.
            let patient = self.wasted <= PATIENCE + 4 * (self.at - self.from);
            self.wasted += size as u64;
            self.at = if patient { self.at + 1 } else { end };
        }
    }

    // Go on to the next name behind this place. What it may look at is longer than a name.
    fn search(&mut self, window: &Window, left: u64) -> Result<(), Need> {
        let name = &NAME[..4];
        let most = usize::try_from(left).unwrap_or(SEARCH).min(SEARCH);
        let data = window.view(self.at, most)?.get(1..).unwrap_or_default();
        let found = data.windows(name.len()).position(|part| part == name);
        // The name can lie across two looks.
        let step = found.unwrap_or(data.len().saturating_sub(name.len() - 1));
        self.at += 1 + step as u64;
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The bytes of a page with these packets. The last one goes on if `open`.
    pub fn page(
        flags: u8,
        granule: i64,
        place: (u32, u32),
        packets: &[&[u8]],
        open: bool,
    ) -> Vec<u8> {
        let mut laces = Vec::new();
        for (at, packet) in packets.iter().enumerate() {
            laces.extend(std::iter::repeat_n(255, packet.len() / 255));
            if open && at + 1 == packets.len() {
                assert_eq!(packet.len() % 255, 0, "this cannot go on");
            } else {
                laces.push((packet.len() % 255) as u8);
            }
        }
        let mut page = [&NAME[..], &[flags], &granule.to_le_bytes()].concat();
        page.extend(place.0.to_le_bytes());
        page.extend(place.1.to_le_bytes());
        page.extend([0; 4]);
        page.push(
            laces
                .len()
                .try_into()
                .expect("a page has 255 segments at most"),
        );
        page.extend(laces);
        page.extend(packets.concat());
        seal(&mut page);
        page
    }

    /// Give a page the checksum that it should have.
    pub fn seal(page: &mut [u8]) {
        let sum = checksum(page).unwrap();
        page[SUM..SUM + 4].copy_from_slice(&sum.to_le_bytes());
    }

    /// Look at every page of a file. The walk is at its end then.
    pub fn each(file: &[u8], mut look: impl FnMut(&Page<'_>)) -> Walk {
        let size = file.len() as u64;
        let (mut window, mut walk) = (Window::new(size, 100), Walk::new(0, size));
        for _ in 0..100_000 {
            let need = match walk.next(&window, size) {
                Ok(None) => return walk,
                Ok(Some(page)) => {
                    look(&page);
                    continue;
                }
                Err(need) => need,
            };
            let from = need.offset as usize;
            window.fill(need, &file[from..from + need.count]);
        }
        panic!("the walk never ends");
    }

    // Every page of a file: where it begins, its number and the lengths of its packets.
    fn walk(file: &[u8]) -> Vec<(u64, u32, Vec<usize>)> {
        let mut pages = Vec::new();
        each(file, |page| {
            let sizes = page.pieces().map(|piece| piece.bytes.len()).collect();
            pages.push((page.at, page.number, sizes));
        });
        pages
    }

    #[test]
    fn a_page_tells_what_it_holds() {
        // Written by FFmpeg, which works out checksums in a way of its own.
        const REAL: &[u8] = b"OggS\0\x02\0\0\0\0\0\0\0\0\xd8\xb9\xbd\xb8\0\0\0\0\x50\xe0\x30\x61\x01\x13OpusHead\x01\x01\x38\x01\x80\xbb\0\0\0\0\0";
        assert_eq!(page(2, 0, (0xb8bd_b9d8, 0), &[&REAL[28..]], false), REAL);
        let long = [7; 700];
        let bytes = page(5, 960, (9, 3), &[&long, b"", b"abc"], false);
        let page = Page::read(1000, &bytes).unwrap();
        assert!(page.continued && !page.first && page.last);
        assert_eq!((page.granule, page.serial, page.number), (Some(960), 9, 3));
        assert_eq!(page.end(), 1000 + bytes.len() as u64);
        let pieces: Vec<_> = page.pieces().collect();
        let start = 1000 + 27 + 5;
        let place = |piece: &Piece| (piece.at, piece.bytes.len(), piece.ends);
        assert_eq!(
            pieces.iter().map(place).collect::<Vec<_>>(),
            [
                (start, 700, true),
                (start + 700, 0, true),
                (start + 700, 3, true)
            ]
        );
    }

    #[test]
    fn a_page_on_which_nothing_ends_has_no_position() {
        let long = [7; 510];
        let bytes = page(0, 960, (9, 3), &[&long], true);
        let page_of = |bytes: &[u8]| Page::read(0, bytes).unwrap().granule;
        assert_eq!(page_of(&bytes), None);
        let pieces: Vec<_> = Page::read(0, &bytes).unwrap().pieces().collect();
        assert_eq!((pieces.len(), pieces[0].ends), (1, false));
        // It can also say so, and an absurd one does not count either.
        for granule in [-1, -2, i64::MIN, i64::MAX] {
            assert_eq!(page_of(&page(0, granule, (9, 3), &[b"abc"], false)), None);
        }
        assert_eq!(page_of(&page(0, 0, (9, 3), &[], false)), None);
        assert_eq!(page_of(&page(0, 0, (9, 3), &[b""], false)), Some(0));
    }

    #[test]
    fn the_walk_goes_on_behind_damage() {
        let pages: Vec<_> = (0..6)
            .map(|number| page(0, 0, (1, number), &[&[number as u8; 600]], false))
            .collect();
        let whole = pages.concat();
        let size = pages[0].len() as u64;
        let all: Vec<_> = (0..6)
            .map(|n| (u64::from(n) * size, n, vec![600]))
            .collect();
        assert_eq!(walk(&whole), all);
        // A bit that is wrong costs its page, whether that is in the name, the lengths or
        // the packet.
        for at in [0, 3, 4, 26, 27, 28, 40, size as usize - 1] {
            let mut file = whole.clone();
            file[2 * size as usize + at] ^= 1;
            let left: Vec<_> = all.iter().filter(|page| page.1 != 2).cloned().collect();
            assert_eq!(walk(&file), left, "byte {at}");
        }
        // Lost bytes cost the page that lacks them, and others in between nothing.
        let mut file = whole.clone();
        file.drain(2 * size as usize + 50..2 * size as usize + 60);
        file.splice(..0, b"garbage OggS\0 and OggOggS more".iter().copied());
        let numbers = |file: &[u8]| walk(file).iter().map(|page| page.1).collect::<Vec<_>>();
        assert_eq!(numbers(&file), [0, 1, 3, 4, 5]);
        file.truncate(file.len() - 1);
        assert_eq!(numbers(&file), [0, 1, 3, 4]);
        // The name of a page lies across the end of a look.
        for gap in SEARCH - 8..SEARCH + 8 {
            let file = [&whole[..], &vec![b'O'; gap], &whole].concat();
            assert_eq!(walk(&file).len(), 12, "{gap}");
        }
    }

    #[test]
    fn many_false_names_do_not_keep_the_walk_busy() {
        // Each of them promises the longest page.
        let mut file = page(0, 0, (1, 0), &[b"abc"], false);
        let mut head = page(0, 0, (1, 1), &[&[0; 255]], true);
        head.truncate(26);
        head.push(255);
        while file.len() < 600_000 {
            file.extend(&head);
        }
        let mut count = 0;
        let walk = each(&file, |_| count += 1);
        assert_eq!(count, 1);
        assert!(walk.wasted > PATIENCE, "this is no test");
        assert!(walk.wasted < PATIENCE + 6 * 600_000, "{}", walk.wasted);
    }
}
