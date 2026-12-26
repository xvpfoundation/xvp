//! Put the packets of a stream together that its pages have cut.

use super::page::{Page, Piece};
use crate::file::Part;

/// So many bytes at the start of a packet are enough to tell how long it lasts.
const START: usize = 16;
/// No packet lies on more pages than this. What the longest page holds, a thousand times,
/// is more than any picture has.
const MAX_PARTS: usize = 1024;

/// A packet whose end is known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Packet {
    /// Where the page lies on which it begins.
    pub page: u64,
    /// Where its bytes lie. A packet without any has no parts.
    pub parts: Vec<Part>,
    start: [u8; START],
    known: usize,
}

impl Packet {
    /// Its first bytes, as many as it takes to know what it is.
    pub fn start(&self) -> &[u8] {
        self.start.get(..self.known).unwrap_or_default()
    }

    fn add(&mut self, piece: &Piece<'_>) {
        if piece.bytes.is_empty() {
            return;
        }
        let room = self.start.iter_mut().skip(self.known);
        for (room, byte) in room.zip(piece.bytes) {
            *room = *byte;
            self.known += 1;
        }
        self.parts.push(Part {
            offset: piece.at,
            size: piece.bytes.len(),
        });
    }
}

/// Takes the pages of one stream and gives its packets.
#[derive(Clone, Debug, Default)]
pub struct Joiner {
    /// The number of the page that comes next.
    next: Option<u32>,
    /// The packet that goes on there.
    open: Option<Packet>,
    /// How many packets to leave out.
    skip: usize,
}

impl Joiner {
    /// Leave out as many packets as this at the beginning.
    pub fn after(skip: usize) -> Self {
        Self {
            skip,
            ..Self::default()
        }
    }

    /// The packets that end on this page.
    ///
    /// If a page in between is lost, so is every packet with a part on it. Nothing says
    /// that the parts around it belong together.
    pub fn push(&mut self, page: &Page<'_>) -> Vec<Packet> {
        let follows = self.next == Some(page.number);
        self.next = Some(page.number.wrapping_add(1));
        let mut open = self.open.take().filter(|_| follows && page.continued);
        // The rest of a packet whose beginning is not here is of no use.
        let mut lost = page.continued && open.is_none();
        let mut whole = Vec::new();
        for piece in page.pieces() {
            let mut packet = open.take().unwrap_or_else(|| Packet {
                page: page.at,
                ..Packet::default()
            });
            packet.add(&piece);
            if !piece.ends {
                self.open = Some(packet).filter(|packet| !lost && packet.parts.len() < MAX_PARTS);
            } else if self.skip > 0 {
                self.skip -= 1;
            } else if !lost {
                whole.push(packet);
            }
            lost = false;
        }
        whole
    }
}

#[cfg(test)]
mod tests {
    use super::super::page::tests::{each, page};
    use super::*;

    // What a joiner makes of these pages: for each packet its first byte and the lengths of
    // its parts.
    fn join(mut joiner: Joiner, pages: &[Vec<u8>]) -> Vec<(Option<u8>, Vec<usize>)> {
        let file = pages.concat();
        let mut found = Vec::new();
        each(&file, |page| {
            for packet in joiner.push(page) {
                for part in &packet.parts {
                    assert!(part.offset as usize + part.size <= file.len());
                }
                let sizes = packet.parts.iter().map(|part| part.size).collect();
                found.push((packet.start().first().copied(), sizes));
            }
        });
        found
    }

    #[test]
    fn a_packet_can_lie_on_many_pages() {
        let pages = [
            page(0, 0, (1, 0), &[b"a", &[b'b'; 510]], true),
            page(1, -1, (1, 1), &[&[b'b'; 255]], true),
            page(1, 0, (1, 2), &[&[b'b'; 7], b"c"], false),
        ];
        let whole = [
            (Some(b'a'), vec![1]),
            (Some(b'b'), vec![510, 255, 7]),
            (Some(b'c'), vec![1]),
        ];
        assert_eq!(join(Joiner::default(), &pages), whole);
        assert_eq!(join(Joiner::after(1), &pages), whole[1..]);
        assert_eq!(join(Joiner::after(2), &pages), whole[2..]);
    }

    #[test]
    fn a_packet_can_end_on_a_page_that_has_none_of_it() {
        let pages = [
            page(0, 0, (1, 0), &[&[b'a'; 255]], true),
            page(1, 0, (1, 1), &[b"", b"", b"b"], false),
        ];
        let whole = [
            (Some(b'a'), vec![255]),
            (None, vec![]),
            (Some(b'b'), vec![1]),
        ];
        assert_eq!(join(Joiner::default(), &pages), whole);
    }

    #[test]
    fn a_lost_page_costs_the_packets_on_it() {
        let pages = [
            page(0, 0, (1, 7), &[b"a", &[b'b'; 255]], true),
            page(1, 0, (1, 8), &[b"b", &[b'c'; 255]], true),
            page(1, 0, (1, 9), &[b"c", b"d"], false),
        ];
        let first = |pages: &[Vec<u8>]| {
            let found = join(Joiner::default(), pages);
            let first = found.iter().filter_map(|packet| packet.0);
            String::from_utf8(first.collect()).unwrap()
        };
        assert_eq!(first(&pages), "abcd");
        // One that is lost at the start, in the middle or at the end.
        assert_eq!(first(&pages[1..]), "cd");
        assert_eq!(first(&[pages[0].clone(), pages[2].clone()]), "ad");
        assert_eq!(first(&pages[..2]), "ab");
        // A packet that goes on although the next page knows nothing of it.
        let other = page(0, 0, (1, 8), &[b"e"], false);
        assert_eq!(first(&[pages[0].clone(), other]), "ae");
        // The number of a page starts again at zero after the highest one.
        let pages = [
            page(0, 0, (1, u32::MAX), &[&[b'a'; 255]], true),
            page(1, 0, (1, 0), &[b"a"], false),
        ];
        assert_eq!(first(&pages), "a");
    }

    #[test]
    fn a_packet_without_an_end_does_not_pile_up() {
        let part = [b'a'; 255];
        let count = 2 * MAX_PARTS as u32;
        let mut pages: Vec<_> = (0..count)
            .map(|number| page((number > 0).into(), -1, (1, number), &[&part], true))
            .collect();
        pages.push(page(1, 0, (1, count), &[b"a", b"b"], false));
        assert_eq!(join(Joiner::default(), &pages), [(Some(b'b'), vec![1])]);
    }
}
