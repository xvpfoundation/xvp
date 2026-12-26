//! Put the pictures of a stream together. Each begins with the first unit that can only
//! belong to it, wherever the packets begin.

use super::{
    Packet, Piece,
    mpeg::{Mpeg, Turn},
    scan::{Scanner, Unit},
    spans::{self, Span, Spans},
    timeline::{Moment, Stamps, Stated},
    times::Times,
};
use crate::transmux::{Place, Seen, Shape, Units};
use std::collections::VecDeque;

/// The longest header or message to look at.
const MAX_HEAD: usize = 4096;
/// A slice of H.264 or H.265 says all that matters here in this many bytes.
const SLICE: usize = 64;
/// No picture is this large, in bytes of its stream and of the file around them. What looks
/// like one is damage.
const MAX_PICTURE: u64 = 64 * 1024 * 1024;
/// Neither does a picture have more parts in the file.
const MAX_PARTS: usize = 4000;

/// How pictures are coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    Avc,
    Hevc,
    /// MPEG-1 or MPEG-2.
    Mpeg,
}

/// Follows the units of a stream.
enum Codec {
    Newer(Box<Units>),
    Mpeg(Box<Mpeg>),
}

/// A picture as the stream has it.
#[derive(Debug, Default)]
pub struct Shot {
    pub spans: Vec<Span>,
    /// Where it goes on behind the mark that a picture begins, in the stream.
    pub body: u64,
    /// The times that a packet states for it.
    pub moment: Moment,
    pub seen: Seen,
    pub turn: Turn,
}

/// See the [module](self).
pub struct Pictures {
    scanner: Scanner,
    cutter: Cutter,
    /// A picture with half of the lines. The next one can have the others.
    half: Option<Shot>,
    times: Times,
}

impl Pictures {
    pub fn new(coding: Coding) -> Self {
        let codec = match coding {
            Coding::Avc => Codec::Newer(Box::new(Units::avc())),
            Coding::Hevc => Codec::Newer(Box::new(Units::hevc())),
            Coding::Mpeg => Codec::Mpeg(Box::default()),
        };
        let wanted: fn(u8) -> usize = match coding {
            Coding::Avc => |first| match first & 31 {
                1..=5 => SLICE,
                6..=8 => MAX_HEAD,
                _ => 2,
            },
            Coding::Hevc => |first| match first >> 1 & 63 {
                0..=31 => SLICE,
                32..=34 | 39 => MAX_HEAD,
                _ => 2,
            },
            Coding::Mpeg => Mpeg::wanted,
        };
        Self {
            scanner: Scanner::new(wanted),
            cutter: Cutter {
                codec,
                spans: Spans::default(),
                stamps: Stamps::default(),
                coming: Coming::default(),
                ready: VecDeque::new(),
            },
            half: None,
            times: Times::new(coding),
        }
    }

    /// Remember the headers that another part of the stream has. They need not come again.
    pub fn learn(&mut self, config: &[u8]) {
        let codec = &mut self.cutter.codec;
        let mut scanner = Scanner::new(|_| MAX_HEAD);
        let mut learn = |unit: Unit<'_>| match codec {
            Codec::Newer(units) => units.learn(tidy(&unit)),
            Codec::Mpeg(mpeg) => mpeg.learn(unit.head),
        };
        scanner.feed(config, &mut learn);
        scanner.finish(&mut learn);
    }

    /// Take in the next piece of the stream with the times that it states.
    pub fn push(&mut self, piece: &Piece<'_>, stated: Option<Stated>) {
        let Self {
            scanner, cutter, ..
        } = self;
        if piece.torn {
            scanner.tear(|unit| cutter.unit(&unit));
        }
        let from = scanner.count();
        if let Some(stated) = stated {
            cutter.stamps.push(from, stated);
        }
        cutter.spans.push(Span {
            from,
            at: piece.at,
            size: piece.data.len(),
            packet: piece.packet,
            run: piece.run,
        });
        scanner.feed(piece.data, |unit| cutter.unit(&unit));
        cutter.tidy_up(piece.at, scanner);
        self.hand_on();
    }

    /// Nothing follows.
    pub fn finish(&mut self) {
        let Self {
            scanner, cutter, ..
        } = self;
        scanner.finish(|unit| cutter.unit(&unit));
        cutter.close(scanner.count());
        self.hand_on();
        if let Some(shot) = self.half.take() {
            self.times.push(shot);
        }
        self.times.finish();
    }

    /// The next picture in decoding order, once its times are known.
    pub fn pop(&mut self) -> Option<Packet> {
        loop {
            let packet = self.times.pop()?;
            if (1..=MAX_PARTS).contains(&packet.parts.len()) {
                return Some(packet);
            }
        }
    }

    /// The place in the file where the next picture begins, or can begin.
    pub fn since(&self) -> Option<u64> {
        let shot = self.times.first().or(self.half.as_ref());
        let start = shot.and_then(|shot| shot.spans.first()).map(Span::start);
        start.or(self.cutter.spans.first())
    }

    /// Whether nothing says when some picture is shown, neither the file nor the codec.
    pub fn guessed(&self) -> bool {
        self.times.guessed
    }

    // Two halves with every other line become one picture, as in other files.
    fn hand_on(&mut self) {
        while let Some(shot) = self.cutter.ready.pop_front() {
            let Some(mut first) = self.half.take() else {
                if shot.seen.half.is_some() {
                    self.half = Some(shot);
                } else {
                    self.times.push(shot);
                }
                continue;
            };
            let completes = match (first.seen.half, shot.seen.half) {
                (Some(first), Some(half)) => half.completes(first),
                _ => false,
            };
            if completes {
                first.spans.extend(spans::behind(shot.spans, shot.body));
                self.times.push(first);
            } else {
                self.times.push(first);
                self.cutter.ready.push_front(shot);
            }
        }
    }

    /// What the headers of the last picture say about H.264 and H.265. The pictures that
    /// follow need them to come again.
    pub fn shape(self) -> Option<Shape> {
        match self.cutter.codec {
            Codec::Newer(units) => units.describe(),
            Codec::Mpeg(_) => None,
        }
    }

    /// The same for MPEG-1 and MPEG-2.
    pub fn mpeg(&self) -> Option<&Mpeg> {
        match &self.cutter.codec {
            Codec::Mpeg(mpeg) => Some(mpeg),
            Codec::Newer(_) => None,
        }
    }
}

/// A picture that is on its way. All places are in the stream.
#[derive(Debug, Default)]
struct Coming {
    begin: Option<u64>,
    /// Where it goes on behind the mark that a picture begins.
    body: Option<u64>,
    /// Whether a part of the picture itself came, and not only what comes before it.
    pictured: bool,
    /// The packet with its times is the one in which this place lies. Nobody looks at them
    /// before the picture is over, because the next packet can tell whether to believe them.
    stamp: Option<u64>,
    /// The times of its first half, if it has two.
    moment: Option<Moment>,
}

/// Finds out where one picture ends and the next one begins.
struct Cutter {
    codec: Codec,
    spans: Spans,
    stamps: Stamps,
    coming: Coming,
    ready: VecDeque<Shot>,
}

/// A unit without the zeros that only fill up the room to the next one.
fn tidy<'a>(unit: &Unit<'a>) -> &'a [u8] {
    let zeros = unit.head.iter().rev().take_while(|&&byte| byte == 0);
    let zeros = if unit.whole { zeros.count() } else { 0 };
    let kept = unit.head.len() - zeros;
    unit.head.get(..kept).unwrap_or_default()
}

impl Cutter {
    fn unit(&mut self, unit: &Unit<'_>) {
        let (place, border) = match &self.codec {
            // One zero in front of it belongs to it as well.
            Codec::Newer(units) => (units.place(tidy(unit)), unit.at - u64::from(unit.zero)),
            Codec::Mpeg(mpeg) => (mpeg.place(unit.head), unit.at),
        };
        let starts = matches!(place, Place::Front | Place::First);
        if starts && self.coming.pictured {
            self.close(border);
        }
        let coming = &mut self.coming;
        if starts && coming.begin.is_none() {
            coming.begin = Some(border);
            self.spans.split(border);
        }
        // Behind a mark, the first unit is the one that counts.
        if coming.begin.is_some() && coming.body.is_none() {
            let mark = matches!(&self.codec, Codec::Newer(units) if units.is_mark(unit.head));
            coming.body = (!mark).then_some(border);
        }
        // A header that is not all here would say something wrong about all pictures.
        let counts = !(unit.cut && place == Place::Front);
        match &mut self.codec {
            Codec::Newer(units) => {
                if starts {
                    coming.stamp.get_or_insert(unit.at);
                }
                if counts {
                    units.add(tidy(unit));
                }
            }
            Codec::Mpeg(mpeg) => {
                // The second half of a picture can have times of its own.
                if Mpeg::is_picture(unit.head)
                    && let Some(first) = coming.stamp.replace(unit.at)
                {
                    let moment = self.stamps.take(first).moment;
                    coming.moment.get_or_insert(moment);
                }
                if counts {
                    mpeg.add(unit.head);
                }
            }
        }
        coming.pictured |= matches!(place, Place::First | Place::Further);
        if matches!(self.codec, Codec::Mpeg(_)) && Mpeg::is_end(unit.head) {
            self.close(unit.at + 4);
        }
    }

    // The picture on its way ends at a place in the stream.
    fn close(&mut self, end: u64) {
        let spans = self.spans.split(end);
        let coming = std::mem::take(&mut self.coming);
        let stated = coming.stamp.map(|at| self.stamps.take(at).moment);
        let (seen, turn) = match &mut self.codec {
            Codec::Newer(units) => (units.picture(), Turn::default()),
            Codec::Mpeg(mpeg) => mpeg.picture(),
        };
        if coming.pictured
            && let Some(begin) = coming.begin
        {
            self.ready.push_back(Shot {
                spans,
                body: coming.body.unwrap_or(begin),
                moment: coming.moment.or(stated).unwrap_or_default(),
                seen,
                turn,
            });
        }
    }

    // Let go of what is no picture. `at` is where the last piece lies in the file.
    fn tidy_up(&mut self, at: u64, scanner: &Scanner) {
        let count = scanner.count();
        let first = self.spans.first().unwrap_or(at);
        let begin = self.coming.begin.unwrap_or(count);
        if at.saturating_sub(first) > MAX_PICTURE || count.saturating_sub(begin) > MAX_PICTURE {
            // What the codec knows about it must not count for the next one.
            self.coming.pictured = false;
            self.close(count);
        } else if self.coming.begin.is_none() {
            self.spans.split(scanner.next_place());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::multiplex::tests::{FRAME, PPS, SPS, Shown, avc, bits, golomb, mpeg2, times};

    /// Bytes, the time of their packet, and whether something is missing in front of them.
    type Pieces = Vec<(Vec<u8>, Option<Stated>, bool)>;

    fn at(present: i64) -> Option<Stated> {
        stated(present, None)
    }

    fn stated(present: i64, decode: Option<i64>) -> Option<Stated> {
        let moment = Moment {
            present: Some(present),
            decode,
        };
        Some(Stated {
            moment,
            ..Stated::default()
        })
    }

    fn piece(at: u64, data: &[u8], torn: bool) -> Piece<'_> {
        Piece {
            stream: 0,
            at,
            data,
            stamp: None,
            rest: None,
            packet: None,
            run: None,
            torn,
        }
    }

    /// Feed pieces that lie apart in a file. What a decoder gets.
    fn play(pictures: &mut Pictures, pieces: &Pieces) -> Vec<Shown> {
        let mut file = Vec::new();
        for (data, stated, torn) in pieces {
            file.push(b'|');
            let from = file.len() as u64;
            file.extend(data);
            pictures.push(&piece(from, data, *torn), *stated);
        }
        pictures.finish();
        let packets = std::iter::from_fn(|| pictures.pop());
        let shown = packets.map(|packet| Shown {
            time: packet.time,
            duration: packet.duration,
            key: packet.key,
            bytes: {
                let parts = packet.parts.iter();
                let bytes = parts.map(|part| &file[part.offset as usize..][..part.size]);
                bytes.flatten().copied().collect()
            },
        });
        shown.collect()
    }

    /// One packet for each of these pictures with their times.
    fn packets(pictures: &[(Vec<u8>, i64)]) -> Pieces {
        let packet = |(bytes, time): &(Vec<u8>, i64)| (bytes.clone(), at(*time), false);
        pictures.iter().map(packet).collect()
    }

    /// Headers of H.264 for 25 pictures a second that can come in two halves. The numbers of
    /// pictures have four bits.
    fn headers() -> Vec<u8> {
        let mut fields = vec![(77, 8), (0, 8), (30, 8)];
        fields.extend([0, 0, 0, 0, 2].map(golomb));
        fields.push((0, 1));
        fields.extend([golomb(3), golomb(1), (0b00101, 5)]);
        fields.extend([
            (1, 5),
            (20_000_000, 32),
            (1_000_000_000, 32),
            (1, 1),
            (0, 4),
        ]);
        let sequence = [&[0, 0, 0, 1, 0x67], &bits(&fields)[..]].concat();
        [&sequence[..], b"\0\0\0\x01\x68\xce\x38\x80"].concat()
    }

    /// A slice of these pictures, by its kind, the number of the picture and its place among
    /// the ones that are shown. `half` says which one of two it is.
    fn slice(kind: u8, frame: u32, place: u32, half: Option<bool>) -> Vec<u8> {
        let mut fields = vec![golomb(0), golomb(2), golomb(0), (frame, 4)];
        match half {
            Some(bottom) => fields.extend([(1, 1), (bottom.into(), 1)]),
            None => fields.push((0, 1)),
        }
        if kind & 31 == 5 {
            fields.push(golomb(0));
        }
        fields.push((place, 4));
        [&[0, 0, 0, 1, kind], &bits(&fields)[..], &[0xab; 40]].concat()
    }

    #[test]
    fn a_picture_is_whole_wherever_the_pieces_are_cut() {
        for coding in [Coding::Avc, Coding::Mpeg] {
            let make = |number: u8| {
                let (turn, size) = (number % 5, 200 + 10 * usize::from(number));
                match coding {
                    Coding::Avc => avc(number, turn == 0, size),
                    _ => mpeg2(if turn == 0 { 1 } else { 2 }, turn.into(), size),
                }
            };
            let all = (0..12).map(|number| (make(number), FRAME * i64::from(number)));
            let all: Vec<_> = all.collect();
            let expected = all.iter().zip(0..).map(|((bytes, time), number)| Shown {
                time: *time,
                duration: FRAME as u64,
                key: number % 5 == 0,
                bytes: bytes.clone(),
            });
            let expected: Vec<_> = expected.collect();
            for size in [1, 2, 3, 64, 184] {
                // Each in packets of its own.
                let mut pieces = Pieces::new();
                for (bytes, time) in &all {
                    let mut stated = at(*time);
                    for part in bytes.chunks(size) {
                        pieces.push((part.to_vec(), stated.take(), false));
                    }
                }
                let found = play(&mut Pictures::new(coding), &pieces);
                assert_eq!(found, expected, "{coding:?} in pieces of {size}");
                // And without regard to where they begin. The time belongs to the packet with
                // the first unit, or with the header of the picture if it is MPEG-2.
                let stream: Vec<u8> = all.iter().flat_map(|(bytes, _)| bytes).copied().collect();
                let start = if coding == Coding::Avc {
                    [0, 0, 1, 9]
                } else {
                    [0, 0, 1, 0]
                };
                let starts = all.iter().scan(0, |from, (bytes, time)| {
                    let place = bytes.windows(4).position(|four| four == start).unwrap();
                    let found = (*from + place, *time);
                    *from += bytes.len();
                    Some(found)
                });
                let starts: Vec<_> = starts.collect();
                let pieces = stream.chunks(size).enumerate().map(|(index, part)| {
                    let own = index * size..index * size + part.len();
                    let first = starts.iter().find(|(from, _)| own.contains(from));
                    let stated = first.map_or(Some(Stated::default()), |&(_, time)| at(time));
                    (part.to_vec(), stated, false)
                });
                let found = play(&mut Pictures::new(coding), &pieces.collect());
                assert_eq!(found, expected, "{coding:?} in packets of {size}");
            }
        }
    }

    #[test]
    fn pictures_that_share_a_packet_follow_from_their_numbers() {
        // Two groups, in the order in which they are decoded.
        let group = |first: &[u8], frame, places: [u32; 4]| {
            let [last, middle, one, two] = places;
            let others = [(1, middle, 0x41), (2, one, 1), (2, two, 1)];
            let others = others.map(|(later, place, kind)| slice(kind, frame + later, place, None));
            [first, &slice(0x41, frame, last, None), &others.concat()].concat()
        };
        let start = [headers(), slice(0x65, 0, 0, None)].concat();
        let begin = 36_000;
        // Two pictures wait before the first one is shown.
        let first = stated(begin, Some(begin - 2 * FRAME));
        let second = stated(begin + 8 * FRAME, Some(begin + 3 * FRAME));
        let pieces = vec![
            (group(&start, 1, [8, 4, 2, 6]), first, false),
            (group(&[], 3, [0, 12, 10, 14]), second, false),
        ];
        let found = play(&mut Pictures::new(Coding::Avc), &pieces);
        let places = [0, 4, 2, 1, 3, 8, 6, 5, 7];
        assert_eq!(times(&found), places.map(|place| begin + place * FRAME));
        assert!(found.iter().all(|picture| picture.duration == FRAME as u64));
    }

    #[test]
    fn two_halves_become_one_picture() {
        let mark = [0, 0, 0, 1, 9, 0xf0];
        let first = [&mark[..], &headers(), &slice(0x65, 0, 0, Some(false))].concat();
        let second = [&mark[..], &slice(0x41, 0, 1, Some(true))].concat();
        let whole = [&mark[..], &slice(0x41, 1, 4, None)].concat();
        let pieces = packets(&[
            (first.clone(), 7200),
            (second.clone(), 7200 + FRAME / 2),
            (whole.clone(), 7200 + FRAME),
            // These two are the same half of two pictures.
            (
                [&mark[..], &slice(0x41, 2, 6, Some(false))].concat(),
                7200 + 2 * FRAME,
            ),
            (
                [&mark[..], &slice(0x41, 3, 8, Some(false))].concat(),
                7200 + 3 * FRAME,
            ),
        ]);
        let found = play(&mut Pictures::new(Coding::Avc), &pieces);
        assert_eq!(
            times(&found),
            [0, 1, 2, 3].map(|index| 7200 + index * FRAME)
        );
        // The mark of the second half would begin another picture.
        assert_eq!(found[0].bytes, [&first[..], &second[mark.len()..]].concat());
        assert!(found[0].key && !found[1].key);
        assert_eq!(found[1].bytes, whole);
    }

    #[test]
    fn halves_of_mpeg_can_have_times_of_their_own() {
        // The top or the bottom lines, and the turn of the picture.
        let half = |structure: u8, turn: u8| {
            let mut half = mpeg2(2, turn.into(), 100);
            half[14] = 0xf0 | structure;
            half
        };
        let start = mpeg2(1, 0, 100);
        let pieces = packets(&[
            (start.clone(), 0),
            (half(1, 1), FRAME),
            (half(2, 1), FRAME + FRAME / 2),
            (half(1, 2), 2 * FRAME),
            (half(2, 2), 2 * FRAME + FRAME / 2),
        ]);
        let found = play(&mut Pictures::new(Coding::Mpeg), &pieces);
        assert_eq!(times(&found), [0, FRAME, 2 * FRAME]);
        assert_eq!(found[1].bytes, [half(1, 1), half(2, 1)].concat());
        assert!(found.iter().all(|picture| picture.duration == FRAME as u64));
    }

    #[test]
    fn a_hole_costs_no_more_than_the_picture_around_it() {
        let all: Vec<_> = (0..4).map(|number| avc(number, number == 0, 500)).collect();
        let mut pieces = Pieces::new();
        for (bytes, index) in all.iter().zip(0..) {
            pieces.push((bytes[..200].to_vec(), at(index * FRAME), false));
            pieces.push((bytes[200..].to_vec(), None, false));
        }
        // Lost in the middle of the second one, and with the start of the fourth one.
        pieces[3].0.drain(..60);
        pieces[3].2 = true;
        pieces.remove(6);
        pieces[6].2 = true;
        let found = play(&mut Pictures::new(Coding::Avc), &pieces);
        assert_eq!(times(&found), [0, FRAME, 2 * FRAME]);
        assert_eq!(found[0].bytes, all[0]);
        assert_eq!(found[1].bytes.len(), 440);
        // Nobody knows that the rest of the last one is not a part of the third one.
        assert!(found[2].bytes.starts_with(&all[2]));
    }

    #[test]
    fn a_header_with_a_hole_does_not_count() {
        let config = [&[0, 0, 0, 1], SPS, &[0, 0, 0, 1], PPS].concat();
        let mut pictures = Pictures::new(Coding::Avc);
        pictures.learn(&config);
        let picture = avc(1, true, 300);
        let pieces = vec![
            // The rest of the first header is lost.
            (picture[..20].to_vec(), at(0), false),
            (picture[36..].to_vec(), None, true),
            (avc(2, false, 300), at(FRAME), false),
        ];
        assert_eq!(play(&mut pictures, &pieces).len(), 2);
        assert_eq!(pictures.shape().unwrap().config, config);
    }

    #[test]
    fn something_too_large_is_no_picture() {
        let mut pictures = Pictures::new(Coding::Avc);
        pictures.push(&piece(0, &avc(0, true, 300), false), at(0));
        assert_eq!(pictures.since(), Some(0));
        pictures.push(&piece(MAX_PICTURE + 1, &[7; 100], false), None);
        assert_eq!(pictures.since(), None);
        // Whether a decoder could start with it does not say anything about the next one.
        let next = avc(1, false, 300);
        pictures.push(&piece(MAX_PICTURE + 200, &next, false), at(FRAME));
        pictures.push(
            &piece(MAX_PICTURE + 600, &avc(2, true, 300), false),
            at(2 * FRAME),
        );
        pictures.finish();
        let found: Vec<_> = std::iter::from_fn(|| pictures.pop()).collect();
        let found = found.iter().map(|picture| (picture.time, picture.key));
        assert!(found.eq([(FRAME, false), (2 * FRAME, true)]));
    }

    #[test]
    fn a_picture_in_too_many_parts_is_left_out() {
        let mut pieces = packets(&[(avc(0, true, 300), 0)]);
        let scattered = avc(1, false, MAX_PARTS + 1);
        let parts = scattered.chunks(1).map(|byte| (byte.to_vec(), None, false));
        pieces.extend(parts);
        pieces[1].1 = at(FRAME);
        pieces.extend(packets(&[(avc(2, false, 300), 2 * FRAME)]));
        let found = play(&mut Pictures::new(Coding::Avc), &pieces);
        assert_eq!(times(&found), [0, 2 * FRAME]);
    }

    #[test]
    fn whatever_is_no_picture_is_let_go() {
        let mut pictures = Pictures::new(Coding::Mpeg);
        for index in 0..100 {
            pictures.push(&piece(1000 * index, &[7; 500], false), at(0));
            let since = pictures.since().unwrap();
            assert!(since >= 1000 * index + 496, "{index}: {since}");
        }
        pictures.finish();
        assert!(pictures.pop().is_none());
        // Headers alone are none either.
        let pieces = vec![(headers(), at(0), false), (headers(), at(FRAME), false)];
        assert!(play(&mut Pictures::new(Coding::Avc), &pieces).is_empty());
    }

    #[test]
    fn a_picture_ends_with_its_sequence() {
        let mut pictures = Pictures::new(Coding::Mpeg);
        let bytes = [&mpeg2(1, 0, 300)[..], &[0, 0, 1, 0xb7]].concat();
        pictures.push(&piece(0, &bytes, false), at(0));
        // It does not wait for the next one.
        pictures.push(&piece(500, &[0xff; 20], false), None);
        assert_eq!(pictures.cutter.coming.begin, None);
        pictures.finish();
        assert_eq!(pictures.pop().unwrap().parts[0].size, 304);
    }

    #[test]
    fn a_picture_that_nobody_can_place_is_lost() {
        let none = Some(Stated::default());
        let first = [headers(), slice(0x65, 0, 0, None)].concat();
        let pieces = vec![
            (first, none, false),
            (slice(0x41, 1, 2, None), at(9000), false),
            (slice(0x41, 2, 4, None), none, false),
        ];
        let mut pictures = Pictures::new(Coding::Avc);
        assert_eq!(times(&play(&mut pictures, &pieces)), [9000, 9000 + FRAME]);
        assert!(!pictures.guessed());
        // Without headers their numbers mean nothing.
        let mut pictures = Pictures::new(Coding::Avc);
        assert_eq!(play(&mut pictures, &pieces[1..].to_vec()).len(), 2);
        assert!(pictures.guessed());
    }

    #[test]
    fn the_first_unit_of_a_picture_can_be_long() {
        // A message in front of everything else, in small packets.
        let message = [&[0, 0, 0, 1, 6, 5, 0xff, 0xff, 90], &[7; 600][..], &[0x80]].concat();
        let picture = [&message[..], &avc(0, true, 300)[6..]].concat();
        let packets = picture.chunks(184).map(|part| (part.to_vec(), None, false));
        let mut pieces: Pieces = packets.collect();
        pieces[0].1 = at(0);
        let found = play(&mut Pictures::new(Coding::Avc), &pieces);
        assert_eq!(found[0].bytes, picture);
    }
}
