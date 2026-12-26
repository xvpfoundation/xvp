//! Where the bytes of a stream lie in the file.

use crate::file::Part;
use std::collections::VecDeque;

/// Bytes of a stream that lie next to each other in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// Position in the stream.
    pub from: u64,
    /// Position in the file.
    pub at: u64,
    pub size: usize,
    /// Where the packet starts that has them. None if it has others of the stream in front
    /// of them, or if a stretch of packets cannot start with it for another reason.
    pub packet: Option<u64>,
    /// Packets with the same number are in step with each other. None if there are none to
    /// open.
    pub run: Option<u32>,
}

impl Span {
    /// The position in the stream behind it.
    fn end(&self) -> u64 {
        self.from + self.size as u64
    }

    /// The place in the file where a part begins that has it.
    pub fn start(&self) -> u64 {
        self.packet.unwrap_or(self.at)
    }

    /// The place in the file behind it.
    fn stop(&self) -> u64 {
        self.at + self.size as u64
    }
}

/// The bytes of a stream that nobody has taken yet.
#[derive(Debug, Default)]
pub struct Spans(VecDeque<Span>);

impl Spans {
    pub fn push(&mut self, span: Span) {
        if span.size > 0 {
            self.0.push_back(span);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The place in the file with the first of them.
    pub fn first(&self) -> Option<u64> {
        self.0.front().map(Span::start)
    }

    /// Take everything in front of a position in the stream.
    pub fn split(&mut self, at: u64) -> Vec<Span> {
        let count = self.0.partition_point(|span| span.end() <= at);
        let mut taken: Vec<_> = self.0.drain(..count).collect();
        if let Some(span) = self.0.front_mut()
            && span.from < at
        {
            let size = (at - span.from) as usize;
            taken.push(Span { size, ..*span });
            *span = Span {
                from: at,
                at: span.at + size as u64,
                size: span.size - size,
                packet: None,
                run: span.run,
            };
        }
        taken
    }
}

/// What is left behind a position in the stream.
pub fn behind(spans: Vec<Span>, at: u64) -> Vec<Span> {
    let mut rest = Spans(spans.into());
    rest.split(at);
    rest.0.into()
}

/// The fewest parts of the file that have these bytes. Two and more packets that are in step
/// become one stretch, with whatever lies between them.
pub fn parts(spans: &[Span]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = spans;
    while let Some((first, more)) = rest.split_first() {
        let along = |span: &&Span| first.packet.is_some() && span.run == first.run;
        let count = more.iter().take_while(along).count();
        let (stretch, others) = more.split_at(count);
        let (from, end) = match (first.packet, stretch.last()) {
            (Some(packet), Some(last)) => (packet, last.stop()),
            _ => (first.at, first.stop()),
        };
        parts.push(Part {
            offset: from,
            size: usize::try_from(end.saturating_sub(from)).unwrap_or(0),
        });
        rest = others;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spans of one byte for each of these places in the file.
    fn spans(places: &[(u64, Option<u64>, Option<u32>)]) -> Spans {
        let mut spans = Spans::default();
        for (index, &(at, packet, run)) in places.iter().enumerate() {
            spans.push(Span {
                from: 10 * index as u64,
                at,
                size: 10,
                packet,
                run,
            });
        }
        spans
    }

    fn places(spans: &[Span]) -> Vec<(u64, usize)> {
        let parts = parts(spans);
        parts.iter().map(|part| (part.offset, part.size)).collect()
    }

    #[test]
    fn packets_in_step_become_one_stretch() {
        let run = Some(0);
        let mut all = spans(&[
            (104, Some(100), run),
            (304, Some(300), run),
            (504, Some(500), run),
            // Out of step from here on.
            (709, Some(705), Some(1)),
            (909, Some(905), Some(1)),
        ]);
        let first = all.split(25);
        assert_eq!(places(&first), [(100, 409)]);
        // The next one starts within a packet.
        let next = all.split(50);
        assert_eq!(places(&next), [(509, 5), (705, 214)]);
        assert_eq!(all.first(), None);
        assert!(all.split(1_000).is_empty());
    }

    #[test]
    fn a_stretch_never_begins_with_the_end_of_another_picture() {
        let run = Some(0);
        let mut all = spans(&[
            (104, Some(100), run),
            (304, Some(300), run),
            (504, Some(500), run),
        ]);
        assert_eq!(places(&all.split(4)), [(104, 4)]);
        assert_eq!(places(&all.split(30)), [(108, 6), (300, 214)]);
    }

    #[test]
    fn a_single_packet_is_no_stretch() {
        let mut all = spans(&[(104, Some(100), Some(0)), (304, Some(300), Some(0))]);
        assert_eq!(places(&all.split(10)), [(104, 10)]);
        assert_eq!(places(&all.split(20)), [(304, 10)]);
    }

    #[test]
    fn bytes_without_packets_stay_apart() {
        let mut all = spans(&[(20, None, None), (50, None, None)]);
        assert_eq!(places(&all.split(20)), [(20, 10), (50, 10)]);
    }
}
