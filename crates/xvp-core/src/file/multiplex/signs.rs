//! Take the subtitles that are pictures out of a stream.
//!
//! In a broadcast and on a Blu-ray disc, a packet of the stream is one for the reader of the
//! subtitles as well. On a DVD it goes on in the next ones, and its first two bytes say how
//! long it is. The one that follows can be minutes away, so each is given out as soon as all
//! of it is here.

use super::spans::{self, Span, Spans};
use super::timeline::Stated;
use super::{Packet, Piece};
use std::collections::VecDeque;

/// No packet is longer. If one seems to be, nobody knows where it ends.
const LARGEST: u64 = 1 << 20;

/// How to find the end of a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Its header tells, as in broadcasts and on Blu-ray discs.
    Single,
    /// Its first two bytes tell, as on a DVD.
    Dvd,
}

/// A packet whose end is not here yet.
struct Coming {
    time: i64,
    /// Where it begins in the stream.
    from: u64,
    /// How many bytes it has, if that is known.
    size: Option<u64>,
    /// Its first two bytes, on a DVD.
    head: Vec<u8>,
}

/// See the [module](self).
pub struct Signs {
    kind: Kind,
    /// How many bytes came.
    count: u64,
    /// Where those of the coming packet lie.
    spans: Spans,
    coming: Option<Coming>,
    ready: VecDeque<Packet>,
}

impl Signs {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            count: 0,
            spans: Spans::default(),
            coming: None,
            ready: VecDeque::new(),
        }
    }

    /// Another one for the same stream.
    pub fn again(&self) -> Self {
        Self::new(self.kind)
    }

    /// Take in the next piece of the stream with the times that it states.
    pub fn push(&mut self, piece: &Piece<'_>, stated: Option<Stated>) {
        if piece.torn {
            // What came before the hole still counts, and what is behind it has no start.
            self.finish();
        }
        if let Some(Stated { moment, doubt, .. }) = stated {
            let goes_on = self.kind == Kind::Dvd && moment.present.is_none() && !doubt;
            if !goes_on {
                self.finish();
                let size = piece.rest.filter(|_| self.kind == Kind::Single);
                self.coming = moment.present.map(|time| Coming {
                    time,
                    from: self.count,
                    size: size.map(|size| size as u64),
                    head: Vec::new(),
                });
            }
        }
        let Some(coming) = &mut self.coming else {
            return;
        };
        self.spans.push(Span {
            from: self.count,
            at: piece.at,
            size: piece.data.len(),
            packet: None,
            run: None,
        });
        self.count += piece.data.len() as u64;
        if self.kind == Kind::Dvd && coming.size.is_none() {
            let missing = 2 - coming.head.len();
            coming.head.extend(piece.data.iter().take(missing));
            let size = coming.head.first_chunk().copied();
            coming.size = size.map(|size| u16::from_be_bytes(size).into());
        }
        let here = self.count - coming.from;
        if coming.size.is_some_and(|size| here >= size) {
            self.finish();
        } else if here > LARGEST {
            self.coming = None;
            self.spans.clear();
        }
    }

    /// Nothing follows. A reader of subtitles takes what it can from the start of a packet.
    pub fn finish(&mut self) {
        let Some(Coming {
            time, from, size, ..
        }) = self.coming.take()
        else {
            return;
        };
        let end = size.map_or(self.count, |size| from + size);
        let parts = spans::parts(&self.spans.split(end));
        self.spans.clear();
        if !parts.is_empty() {
            self.ready.push_back(Packet {
                parts,
                time,
                duration: 0,
                decode: time,
                ready: time,
                key: true,
                open: false,
                needs: false,
                shape: None,
            });
        }
    }

    /// The next packet.
    pub fn pop(&mut self) -> Option<Packet> {
        self.ready.pop_front()
    }

    /// The place in the file where the next packet begins, if it is known.
    pub fn since(&self) -> Option<u64> {
        let first = self.ready.front().and_then(|packet| packet.parts.first());
        first.map(|part| part.offset).or(self.spans.first())
    }
}

#[cfg(test)]
mod tests {
    use super::super::timeline::Moment;
    use super::*;

    /// A stream whose pieces lie 1000 bytes apart in the file.
    struct Stream {
        signs: Signs,
        at: u64,
    }

    impl Stream {
        fn new(kind: Kind) -> Self {
            let signs = Signs::new(kind);
            Self { signs, at: 0 }
        }

        fn send(&mut self, data: &[u8], rest: Option<usize>, torn: bool, stated: Option<Stated>) {
            self.at += 1000;
            let piece = Piece {
                stream: 0,
                at: self.at,
                data,
                stamp: None,
                rest,
                packet: Some(self.at - 14),
                run: Some(0),
                torn,
            };
            self.signs.push(&piece, stated);
        }

        /// A piece with a header in front of it.
        fn begin(&mut self, time: Option<i64>, size: Option<usize>, data: &[u8]) {
            let moment = Moment {
                present: time,
                decode: None,
            };
            let stated = Stated {
                moment,
                ..Stated::default()
            };
            self.send(data, size, false, Some(stated));
        }

        fn go_on(&mut self, data: &[u8]) {
            self.send(data, None, false, None);
        }

        /// The packets so far: their times, and the place and size of each part.
        fn take(&mut self) -> Vec<(i64, Vec<(u64, usize)>)> {
            let packets = std::iter::from_fn(|| self.signs.pop());
            let part = |part: &crate::file::Part| (part.offset, part.size);
            packets
                .map(|packet| (packet.time, packet.parts.iter().map(part).collect()))
                .collect()
        }
    }

    #[test]
    fn a_packet_is_there_with_its_last_byte() {
        let mut stream = Stream::new(Kind::Single);
        stream.go_on(b"the end of one that began before");
        assert_eq!((stream.take(), stream.signs.since()), (vec![], None));
        stream.begin(Some(90), Some(9), b"four");
        stream.go_on(b"more");
        assert_eq!((stream.take(), stream.signs.since()), (vec![], Some(2000)));
        stream.go_on(b"1 and something else");
        let parts = vec![(2000, 4), (3000, 4), (4000, 1)];
        assert_eq!(stream.signs.since(), Some(2000));
        assert_eq!(stream.take(), [(90, parts)]);
        assert_eq!(stream.signs.since(), None);
        stream.go_on(b"nobody knows what this is");
        stream.begin(Some(95), Some(3), b"one");
        assert_eq!(stream.take(), [(95, vec![(6000, 3)])]);
    }

    #[test]
    fn a_packet_that_does_not_say_its_length_ends_with_the_next_one() {
        let mut stream = Stream::new(Kind::Single);
        stream.begin(Some(1), None, b"one");
        stream.go_on(b"more");
        assert_eq!(stream.take(), []);
        stream.begin(Some(2), None, b"two");
        assert_eq!(stream.take(), [(1, vec![(1000, 3), (2000, 4)])]);
        stream.signs.finish();
        assert_eq!(stream.take(), [(2, vec![(3000, 3)])]);
        // Or never.
        stream.begin(Some(3), None, b"three");
        for _ in 0..200 {
            stream.go_on(&[0; 10_000]);
        }
        assert_eq!((stream.take(), stream.signs.since()), (vec![], None));
    }

    #[test]
    fn a_packet_of_a_dvd_goes_on_in_those_without_a_time() {
        let mut stream = Stream::new(Kind::Dvd);
        // Even its length can be in two pieces.
        stream.begin(Some(7), Some(1), b"\0");
        stream.begin(None, Some(4), b"\x09abc");
        assert_eq!(stream.take(), []);
        stream.begin(None, Some(9), b"defg and garbage");
        assert_eq!(stream.take(), [(7, vec![(1000, 1), (2000, 4), (3000, 4)])]);
        stream.begin(None, Some(9), b"not a start");
        stream.begin(Some(8), Some(4), b"\0\x04ab");
        assert_eq!(stream.take(), [(8, vec![(5000, 4)])]);
        // Nothing has no length.
        stream.begin(Some(9), Some(4), b"\0\0ab");
        assert_eq!((stream.take(), stream.signs.since()), (vec![], None));
    }

    #[test]
    fn what_came_before_a_hole_counts() {
        for kind in [Kind::Single, Kind::Dvd] {
            let mut stream = Stream::new(kind);
            stream.begin(Some(1), Some(20), b"\0\x14one");
            stream.send(b"torn", None, true, None);
            stream.go_on(b"more");
            assert_eq!(stream.take(), [(1, vec![(1000, 5)])], "{kind:?}");
            assert_eq!(stream.signs.since(), None);
        }
    }

    #[test]
    fn a_time_in_doubt_is_none() {
        for kind in [Kind::Single, Kind::Dvd] {
            let mut stream = Stream::new(kind);
            stream.begin(Some(1), Some(20), b"\0\x14one");
            let stated = Stated {
                doubt: true,
                ..Stated::default()
            };
            stream.send(b"\0\x05two", Some(5), false, Some(stated));
            assert_eq!(stream.take(), [(1, vec![(1000, 5)])], "{kind:?}");
        }
    }
}
