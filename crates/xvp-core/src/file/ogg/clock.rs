//! Work out when each packet of a stream is heard or seen.
//!
//! A page only tells the position that its stream reaches with the last packet that ends
//! there. The packets know how long they last. So those of a page count back from its
//! position. That holds after lost pages too, and wherever a cursor begins.
//!
//! The end of a stream is the exception. Its last page can tell a position within the last
//! packets, and what lies behind that is not meant to be heard. So these count from the
//! page before.

use super::codec::Codec;
use super::packets::Packet;
use super::page::Page;

/// A packet and its place in the stream, in the units that the positions count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timed {
    pub packet: Packet,
    pub start: i64,
    pub end: i64,
}

/// Follows one stream from page to page.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    /// The position after the last packet.
    position: Option<i64>,
    /// The size of the last block of Vorbis. A packet gives half of the one before it and
    /// half of its own.
    block: Option<u32>,
    /// Whether the stream begins with the next packet.
    begins: bool,
}

impl Clock {
    /// Start with the first packet of a stream.
    pub fn begin(codec: &Codec) -> Self {
        Self {
            begins: true,
            ..Self::within(codec)
        }
    }

    /// Start somewhere within a stream. There can have been a silence before, and then its
    /// first packet matters as much as that of the stream.
    pub fn within(codec: &Codec) -> Self {
        // The first packet of Vorbis gives nothing yet. It counts as if a short block came
        // before it, as in FFmpeg, and so lies in front of the sound.
        let block = match codec {
            Codec::Vorbis(blocks) => Some(blocks.sizes[0]),
            _ => None,
        };
        Self {
            block,
            ..Self::default()
        }
    }

    /// Find the places of the packets that end on a page. `end` is the position of the last
    /// page of the stream, if that is known. Those that cannot have a place are left out.
    pub fn place(
        &mut self,
        codec: &Codec,
        page: &Page<'_>,
        packets: Vec<Packet>,
        end: Option<i64>,
    ) -> Vec<Timed> {
        let packets: Vec<_> = packets
            .into_iter()
            .filter_map(|packet| self.length(codec, &packet).map(|length| (packet, length)))
            .collect();
        let sum: i64 = packets.iter().map(|(_, length)| length).sum();
        let silent = match (codec, packets.first()) {
            (Codec::Vorbis(_), Some(&(_, length))) if self.begins => length,
            _ => 0,
        };
        let to = page.granule.map(|granule| codec.position(granule));
        // Some writers leave out the position of the first page.
        let to = to.filter(|&to| !self.begins || to > 0 || sum <= silent);
        if packets.is_empty() {
            // Headers have a position too, but nothing begins with them.
            if !self.begins {
                self.position = to.or(self.position);
            }
            return Vec::new();
        }
        let begins = std::mem::take(&mut self.begins);
        let is_last = page.last || to.is_some() && to == end;
        let before = if begins && (is_last || to.is_none()) {
            Some(-silent)
        } else {
            self.position
        };
        let start = match (to, before) {
            // It is cut off within these packets.
            (Some(to), Some(before)) if is_last && before + sum > to => before,
            (Some(to), _) => to - sum,
            (None, Some(before)) => before,
            (None, None) => return Vec::new(),
        };
        let until = to.unwrap_or(i64::MAX);
        let mut at = start;
        let mut placed = Vec::with_capacity(packets.len());
        for (packet, length) in packets {
            let start = at;
            at = (at + length).min(until);
            if at > start {
                placed.push(Timed {
                    packet,
                    start,
                    end: at,
                });
            }
        }
        self.position = Some(at);
        placed
    }

    /// How long a packet lasts. None if there is nothing to play in it, or if that depends
    /// on one that is not here.
    fn length(&mut self, codec: &Codec, packet: &Packet) -> Option<i64> {
        let Codec::Vorbis(blocks) = codec else {
            return codec.length(packet).map(i64::from);
        };
        let block = blocks.size(packet.start())?;
        let before = self.block.replace(block)?;
        Some(i64::from((before + block) / 4))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        codec::{Nature, tests::headers},
        packets::Joiner,
        page::tests::{each, page},
    };
    use super::*;

    /// The flag of the last page.
    const LAST: u8 = 4;
    /// A packet of Opus with 20 ms.
    const TWENTY: &[u8] = &[0xfc, 1];
    /// Packets of Vorbis with a short block and with a long one, of 256 and 2048 samples.
    const SHORT: &[u8] = &[0, 1];
    const LONG: &[u8] = &[2, 1];

    fn codec(nature: Nature) -> Codec {
        nature.read(&headers(nature, &[])).unwrap().0
    }

    /// The flags, the position and the packets of a page.
    type Sheet<'a> = (u8, i64, &'a [&'a [u8]]);

    /// Where each packet begins and ends. The position of the last page may be known.
    fn place(codec: &Codec, mut clock: Clock, sheets: &[Sheet], end: Option<i64>) -> Vec<[i64; 2]> {
        let pages = (0..)
            .zip(sheets)
            .map(|(number, (flags, granule, packets))| {
                page(*flags, *granule, (1, number), packets, false)
            });
        let file = pages.collect::<Vec<_>>().concat();
        let (mut joiner, mut found) = (Joiner::default(), Vec::new());
        each(&file, |page| {
            let packets = joiner.push(page);
            let placed = clock.place(codec, page, packets, end);
            found.extend(placed.iter().map(|timed| [timed.start, timed.end]));
        });
        found
    }

    fn begin(nature: Nature, sheets: &[Sheet], end: Option<i64>) -> Vec<[i64; 2]> {
        let codec = codec(nature);
        place(&codec, Clock::begin(&codec), sheets, end)
    }

    #[test]
    fn packets_count_back_from_the_position_of_their_page() {
        let sheets: [Sheet; 2] = [(0, 1920, &[TWENTY; 2]), (0, 2880, &[TWENTY])];
        let all = [[0, 960], [960, 1920], [1920, 2880]];
        assert_eq!(begin(Nature::Opus, &sheets, None), all);
        // So nothing that is lost before them moves them, and a stream can begin anywhere.
        let opus = codec(Nature::Opus);
        assert_eq!(place(&opus, Clock::default(), &sheets[1..], None), all[2..]);
        let late: [Sheet; 1] = [(0, 50_000, &[TWENTY; 2])];
        let from = [[48_080, 49_040], [49_040, 50_000]];
        assert_eq!(begin(Nature::Opus, &late, None), from);
        // Or a little before zero.
        let early: [Sheet; 1] = [(0, 1000, &[TWENTY; 2])];
        assert_eq!(begin(Nature::Opus, &early, None), [[-920, 40], [40, 1000]]);
    }

    #[test]
    fn a_packet_of_vorbis_lasts_half_of_two_blocks() {
        // A quarter of both sizes together.
        let sheets: [Sheet; 2] = [
            (0, 576 + 1024, &[SHORT, LONG, LONG]),
            (0, 576 + 1024 + 576 + 128, &[SHORT, SHORT]),
        ];
        let all = [[-128, 0], [0, 576], [576, 1600], [1600, 2176], [2176, 2304]];
        assert_eq!(begin(Nature::Vorbis, &sheets, None), all);
        // Without the one before it, nobody knows how long the first one is.
        let vorbis = codec(Nature::Vorbis);
        let cold = place(&vorbis, Clock::default(), &sheets, None);
        assert_eq!(cold, all[1..]);
        // What is no sound does not count.
        let strange: [Sheet; 1] = [(0, 576, &[SHORT, b"\x01", b"", LONG])];
        assert_eq!(begin(Nature::Vorbis, &strange, None), all[..2]);
    }

    #[test]
    fn the_end_of_a_stream_cuts_its_last_packets() {
        let whole: Sheet = (0, 1920, &[TWENTY; 2]);
        let all = [[0, 960], [960, 1920], [1920, 2880], [2880, 3000]];
        let last: [Sheet; 2] = [whole, (LAST, 3000, &[TWENTY; 3])];
        // The third packet of the last page lies behind the end.
        assert_eq!(begin(Nature::Opus, &last, None), all);
        // The flag can be missing if the position is known to be the last one.
        let plain: [Sheet; 2] = [whole, (0, 3000, &[TWENTY; 3])];
        assert_eq!(begin(Nature::Opus, &plain, Some(3000)), all);
        // Otherwise it is a page whose packets come after a hole or overlap with others.
        let back = [[120, 1080], [1080, 2040], [2040, 3000]];
        assert_eq!(begin(Nature::Opus, &plain, None)[2..], back);
        // A stream with a single page starts at zero, before the first sound of Vorbis.
        let short: [Sheet; 1] = [(LAST, 100, &[TWENTY])];
        assert_eq!(begin(Nature::Opus, &short, Some(100)), [[0, 100]]);
        let short: [Sheet; 1] = [(LAST, 100, &[SHORT, SHORT, SHORT])];
        assert_eq!(begin(Nature::Vorbis, &short, None), [[-128, 0], [0, 100]]);
        // But an end that lies behind all packets says that something is lost.
        let holed: [Sheet; 2] = [whole, (LAST, 9600, &[TWENTY])];
        assert_eq!(begin(Nature::Opus, &holed, None)[2..], [[8640, 9600]]);
    }

    #[test]
    fn a_page_without_a_position_goes_on_from_the_one_before() {
        let sheets: [Sheet; 3] = [
            (0, 960, &[TWENTY]),
            (0, -1, &[TWENTY; 2]),
            (0, 3840, &[TWENTY]),
        ];
        let all = [[0, 960], [960, 1920], [1920, 2880], [2880, 3840]];
        assert_eq!(begin(Nature::Opus, &sheets, None), all);
        // Without that one there is no way to know.
        let opus = codec(Nature::Opus);
        let cold = place(&opus, Clock::default(), &sheets[1..], None);
        assert_eq!(cold, all[3..]);
    }

    #[test]
    fn a_stream_begins_at_zero_if_its_first_page_does_not_say_where() {
        for granule in [-1, 0] {
            let sheets: [Sheet; 2] = [(0, granule, &[TWENTY; 2]), (0, 2880, &[TWENTY])];
            let all = [[0, 960], [960, 1920], [1920, 2880]];
            assert_eq!(begin(Nature::Opus, &sheets, None), all, "{granule}");
            let sheets: [Sheet; 2] = [(0, granule, &[SHORT, LONG]), (0, 1600, &[LONG])];
            let all = [[-128, 0], [0, 576], [576, 1600]];
            assert_eq!(begin(Nature::Vorbis, &sheets, None), all, "{granule}");
        }
        // Zero is right for a page with only the first packet of Vorbis.
        let sheets: [Sheet; 2] = [(0, 0, &[SHORT]), (0, 576, &[LONG])];
        assert_eq!(begin(Nature::Vorbis, &sheets, None), [[-128, 0], [0, 576]]);
    }

    #[test]
    fn pages_with_headers_only_do_not_begin_a_stream() {
        let sheets: [Sheet; 3] = [(0, 0, &[]), (0, 0, &[b""]), (0, 48_000, &[TWENTY])];
        assert_eq!(begin(Nature::Opus, &sheets, None), [[47_040, 48_000]]);
    }
}
