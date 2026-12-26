//! What the headers of a stream say, and what its packets tell without a decoder.

use super::packets::Packet;
use super::page::Page;
use super::vorbis::Blocks;
use crate::file::track::{Kind, Track, ratio};

/// A comment header with more than this holds pictures. No decoder has a use for them, so
/// an empty one takes its place in the configuration.
const MAX_COMMENT: usize = 64 * 1024;
/// The size of the first metadata block of FLAC, which describes the stream.
const FLAC_INFO: usize = 34;

/// What a stream holds, by its first packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nature {
    Vorbis,
    Opus,
    Flac,
    Speex,
    Theora,
    /// Sound that this reader does not know.
    Sound,
    /// Pictures that it does not know.
    Pictures,
    /// Nothing to see or to hear, such as a list of the other streams or captions.
    Other,
}

impl Nature {
    pub fn of(packet: &[u8]) -> Self {
        const NAMES: [(&[u8], Nature); 13] = [
            (b"\x01vorbis", Nature::Vorbis),
            (b"OpusHead", Nature::Opus),
            (b"\x7fFLAC", Nature::Flac),
            (b"Speex   ", Nature::Speex),
            (b"\x80theora", Nature::Theora),
            // CELT, plain samples, the sound of OGM files and FLAC from before 2005.
            (b"CELT    ", Nature::Sound),
            (b"PCM     ", Nature::Sound),
            (b"\x01audio\0\0\0", Nature::Sound),
            (b"fLaC", Nature::Sound),
            // Dirac, VP8 and the pictures of OGM files.
            (b"BBCD\0", Nature::Pictures),
            (b"OVP80", Nature::Pictures),
            (b"\x01video\0\0\0", Nature::Pictures),
            (b"\x01Direct Show Samples", Nature::Pictures),
        ];
        let known = NAMES.iter().find(|(name, _)| packet.starts_with(name));
        known.map_or(Self::Other, |(_, nature)| *nature)
    }

    /// Whether these are all the packets that come before the media.
    pub fn is_complete(self, headers: &[Vec<u8>]) -> bool {
        let Some((first, rest)) = headers.split_first() else {
            return false;
        };
        let wanted = match self {
            Self::Vorbis | Self::Theora => 3,
            Self::Opus => 2,
            Self::Speex => word(first, 68).map_or(2, |extra| (extra as usize).saturating_add(2)),
            Self::Flac => {
                // Each metadata block says whether it is the last one. The count in front
                // can be missing.
                let is_last = |block: Option<&u8>| block.is_some_and(|kind| kind & 0x80 != 0);
                let last = rest.last().map_or(first.get(13), |block| block.first());
                let count = first.get(7..9).and_then(|count| count.first_chunk());
                let count = count.map_or(0, |count| u16::from_be_bytes(*count).into());
                return is_last(last) || count > 0 && rest.len() == count;
            }
            Self::Sound | Self::Pictures | Self::Other => 0,
        };
        headers.len() >= wanted
    }

    /// Read the headers. None if they make no sense.
    pub fn read(self, headers: &[Vec<u8>]) -> Option<(Codec, Track)> {
        let first = headers.first()?;
        match self {
            Self::Vorbis => vorbis(first, headers),
            Self::Opus => opus(first),
            Self::Flac => flac(first),
            Self::Speex => speex(first),
            Self::Theora => theora(first, headers),
            Self::Sound | Self::Pictures | Self::Other => None,
        }
    }

    /// The comments, as a list that all codecs share.
    pub fn comments(self, headers: &[Vec<u8>]) -> &[u8] {
        let at = match self {
            Self::Vorbis | Self::Theora => 7,
            Self::Opus => 8,
            _ => 0,
        };
        let comments = match self {
            Self::Flac => self.blocks(headers, 4).next(),
            _ => headers.get(1).and_then(|header| header.get(at..)),
        };
        comments.unwrap_or_default()
    }

    /// The pictures that lie in blocks of their own.
    pub fn pictures(self, headers: &[Vec<u8>]) -> impl Iterator<Item = &[u8]> {
        self.blocks(headers, 6)
    }

    // The metadata blocks of FLAC with this number, without their heads.
    fn blocks(self, headers: &[Vec<u8>], kind: u8) -> impl Iterator<Item = &[u8]> {
        let blocks = headers.iter().skip(1).filter(move |_| self == Self::Flac);
        let blocks = blocks.filter(move |block| block.first().is_some_and(|k| k & 127 == kind));
        blocks.filter_map(|block| block.get(4..))
    }

    /// Whether a decoder that began with the first headers can go on with a stream that has
    /// the others. Comments may differ, and so may what only the times depend on.
    pub fn goes_on(self, headers: &[Vec<u8>], others: &[Vec<u8>]) -> bool {
        let both = |at: usize| Some((&headers.get(at)?[..], &others.get(at)?[..]));
        let same = |parts: fn(&[u8]) -> Option<[&[u8]; 2]>| {
            let both = both(0).and_then(|(one, other)| Some((parts(one)?, parts(other)?)));
            both.is_some_and(|(one, other)| one == other)
        };
        match self {
            Self::Vorbis | Self::Theora => {
                let equal = |at| both(at).is_some_and(|(one, other)| one == other);
                equal(0) && equal(2)
            }
            // The gain and the places of the channels. How much comes before the sound, and
            // what rate it had once, are for the reader.
            Self::Opus => same(|header| Some([header.get(..10)?, header.get(16..)?])),
            // The rate, the channels and the depth. The frames may not get larger.
            Self::Flac => {
                let info = |header: &[u8]| {
                    let info = header.get(17..17 + FLAC_INFO)?;
                    let shape = word_be(info, 10)? >> 4;
                    Some((half_be(info, 2)?, shape))
                };
                let both = both(0).and_then(|(one, other)| Some((info(one)?, info(other)?)));
                both.is_some_and(|(one, other)| one.1 == other.1 && other.0 <= one.0)
            }
            // Everything but the version and the bitrate.
            Self::Speex => same(|header| Some([header.get(36..52)?, header.get(56..68)?])),
            Self::Sound | Self::Pictures | Self::Other => false,
        }
    }
}

/// What it takes to tell the times of a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Codec {
    Vorbis(Blocks),
    /// So many samples in front of the sound only settle the decoder.
    Opus {
        skip: u16,
    },
    Flac,
    Speex {
        /// The samples of a packet.
        samples: u32,
    },
    Theora {
        /// How many ticks a picture lasts.
        step: u32,
        /// How many bits of a position count from the last independent picture.
        shift: u32,
        /// Whether the count of the pictures begins at zero, as it did in old files.
        early: bool,
    },
}

impl Codec {
    /// How many ticks a unit of the position lasts.
    pub fn step(&self) -> i64 {
        match *self {
            Self::Theora { step, .. } => step.into(),
            _ => 1,
        }
    }

    /// The position where the sound itself begins.
    pub fn skip(&self) -> i64 {
        match *self {
            Self::Opus { skip } => skip.into(),
            _ => 0,
        }
    }

    /// The position that a page tells. Theora counts pictures, and tells the number of the
    /// last independent one and how many follow it.
    pub fn position(&self, granule: i64) -> i64 {
        match *self {
            Self::Theora { shift, early, .. } => {
                (granule >> shift) + (granule & ((1 << shift) - 1)) + i64::from(early)
            }
            _ => granule,
        }
    }

    /// The number of the independent picture that the last one on a page refers to.
    pub fn key(&self, granule: i64) -> i64 {
        match *self {
            Self::Theora { shift, early, .. } => (granule >> shift) - i64::from(!early),
            _ => granule,
        }
    }

    /// Where reading has to start to get everything behind a page, on which these packets
    /// end. None if there is no way to tell. How long a packet of Vorbis lasts depends on
    /// the one before it, so that has to be there as a whole, from the page where it begins.
    pub fn entry(&self, page: &Page<'_>, packets: &[Packet]) -> Option<u64> {
        let Self::Vorbis(blocks) = self else {
            return Some(page.at);
        };
        let mut packets = packets.iter().rev();
        let last = packets.find(|packet| blocks.size(packet.start()).is_some())?;
        Some(last.page)
    }

    /// How long a packet lasts. None if there is nothing to play in it. In Vorbis that
    /// depends on more than one packet.
    pub fn length(&self, packet: &Packet) -> Option<u32> {
        let start = packet.start();
        match self {
            Self::Vorbis(_) => None,
            Self::Opus { .. } => opus_length(start),
            Self::Flac => flac_length(start),
            Self::Speex { samples } => (!start.is_empty()).then_some(*samples),
            // One without any bytes repeats the picture before it. The others are headers.
            Self::Theora { .. } => start
                .first()
                .is_none_or(|first| first >> 7 == 0)
                .then_some(1),
        }
    }

    /// How much sound the first packet after a jump lacks, because it takes the one before
    /// that as well.
    pub fn settle(&self) -> i64 {
        match self {
            Self::Vorbis(blocks) => i64::from(blocks.sizes[1] / 2),
            _ => 0,
        }
    }

    /// Whether it is not one for pictures.
    pub fn is_sound(&self) -> bool {
        !matches!(self, Self::Theora { .. })
    }

    /// Whether decoding can start with a packet.
    pub fn starts(&self, packet: &Packet) -> bool {
        match self {
            Self::Theora { .. } => packet
                .start()
                .first()
                .is_some_and(|first| first & 0x40 == 0),
            _ => true,
        }
    }
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn word_be(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

fn half_be(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

fn sound(codec: &'static str, rate: u32, channels: u32, config: Vec<u8>) -> Option<Track> {
    if !(1..=1_000_000).contains(&rate) || !(1..=64).contains(&channels) {
        return None;
    }
    let mut track = Track::new(Kind::Audio, rate);
    track.codec = codec;
    (track.sample_rate, track.channels) = (rate, channels);
    track.config = config;
    Some(track)
}

/// Three headers as Matroska stores them: how many follow the first byte, the sizes of all
/// but the last one, and then the headers.
fn laced(headers: &[Vec<u8>], end: &[u8]) -> Option<Vec<u8>> {
    let [first, comment, last] = headers else {
        return None;
    };
    // An empty list of comments by nobody.
    let empty = [comment.get(..7)?, &[0; 8], end].concat();
    let comment = if comment.len() > MAX_COMMENT {
        &empty
    } else {
        comment
    };
    let mut config = vec![2];
    for header in [first, comment] {
        config.resize(config.len() + header.len() / 255, 255);
        config.push((header.len() % 255) as u8);
    }
    for header in [first, comment, last] {
        config.extend_from_slice(header);
    }
    Some(config)
}

fn vorbis(first: &[u8], headers: &[Vec<u8>]) -> Option<(Codec, Track)> {
    if word(first, 7)? != 0 {
        return None;
    }
    let blocks = Blocks::read(first, headers.get(2)?)?;
    let config = laced(headers, &[1])?;
    let track = sound("vorbis", word(first, 12)?, (*first.get(11)?).into(), config)?;
    Some((Codec::Vorbis(blocks), track))
}

fn opus(first: &[u8]) -> Option<(Codec, Track)> {
    // The major version is in the upper half. With more than two channels, a table tells
    // where each of them belongs.
    let &[version, channels, low, high] = first.get(8..)?.first_chunk()?;
    let least = match first.get(18)? {
        0 => 19,
        _ => 21 + usize::from(channels),
    };
    if version >> 4 != 0 || first.len() < least {
        return None;
    }
    let skip = u16::from_le_bytes([low, high]);
    let track = sound("opus", 48_000, channels.into(), first.to_vec())?;
    Some((Codec::Opus { skip }, track))
}

fn flac(first: &[u8]) -> Option<(Codec, Track)> {
    // The version of the mapping, the count of headers, the name of the native format and
    // the head of the first block.
    let rest = first.strip_prefix(b"\x7fFLAC\x01")?.get(3..)?;
    let block = rest.strip_prefix(b"fLaC")?;
    if block.first()? & 127 != 0 || block.get(1..4)? != [0, 0, FLAC_INFO as u8] {
        return None;
    }
    let info = block.get(4..4 + FLAC_INFO)?;
    let packed = word_be(info, 10)?;
    let track = sound("flac", packed >> 12, (packed >> 9 & 7) + 1, info.to_vec())?;
    Some((Codec::Flac, track))
}

fn speex(first: &[u8]) -> Option<(Codec, Track)> {
    let (rate, channels) = (word(first, 36)?, word(first, 48)?);
    // Some writers leave out how many frames a packet has if that is one.
    let (size, frames) = (word(first, 56)?, word(first, 64)?.max(1));
    let samples = size.checked_mul(frames);
    let samples = samples.filter(|samples| (1..=1 << 20).contains(samples))?;
    let track = sound("speex", rate, channels, first.to_vec());
    Some((Codec::Speex { samples }, track.filter(|_| channels <= 2)?))
}

fn theora(first: &[u8], headers: &[Vec<u8>]) -> Option<(Codec, Track)> {
    let version = word_be(first, 6)? & 0xff_ffff;
    if version >> 8 != 0x03_02 {
        return None;
    }
    // The size without the edges that only fill the last blocks.
    let (width, height) = (
        word_be(first, 13)? & 0xff_ffff,
        word_be(first, 16)? & 0xff_ffff,
    );
    let (rate, step) = (word_be(first, 22)?, word_be(first, 26)?);
    if width == 0 || height == 0 || rate == 0 || step == 0 {
        return None;
    }
    let mut track = Track::new(Kind::Video, rate);
    track.codec = "theora";
    (track.width, track.height) = (width, height);
    track.rate = f64::from(rate) / f64::from(step);
    track.aspect = ratio(
        word_be(first, 29)? & 0xff_ffff,
        word_be(first, 32)? & 0xff_ffff,
    );
    // One color space for each of the two old norms of television.
    track.color = match first.get(36)? {
        1 => Some([4, 1, 5, 0]),
        2 => Some([5, 1, 5, 0]),
        _ => None,
    };
    track.config = laced(headers, &[])?;
    let codec = Codec::Theora {
        step,
        shift: u32::from(half_be(first, 40)? >> 5 & 31),
        early: version < 0x03_0201,
    };
    Some((codec, track))
}

/// The samples in a packet of Opus, at 48 kHz.
fn opus_length(start: &[u8]) -> Option<u32> {
    let &first = start.first()?;
    let config = u32::from(first >> 3);
    let frame = match config {
        0..12 => [480, 960, 1920, 2880][config as usize & 3],
        12..16 => 480 << (config & 1),
        _ => 120 << (config & 3),
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(start.get(1)? & 63),
    };
    Some(frame * count).filter(|length| (1..=5760).contains(length))
}

/// The samples in a frame of FLAC.
fn flac_length(start: &[u8]) -> Option<u32> {
    let &[0xff, second, sizes, _, number] = start.first_chunk()? else {
        return None;
    };
    if second >> 1 != 0b111_1100 {
        return None;
    }
    // The number of the frame takes as many bytes as its first one has leading ones.
    let rest = start.get(4 + (number.leading_ones() as usize).max(1)..);
    Some(match sizes >> 4 {
        0 => return None,
        1 => 192,
        size @ 2..6 => 576 << (size - 2),
        6 => u32::from(*rest?.first()?) + 1,
        7 => u32::from(half_be(rest?, 0)?) + 1,
        size => 256 << (size - 8),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{comment::tests::list, vorbis};
    use super::*;

    /// The header of Opus with so many samples in front of the sound.
    pub fn opus_head(channels: u8, skip: u16) -> Vec<u8> {
        let mut head = b"OpusHead\x01".to_vec();
        head.push(channels);
        head.extend(skip.to_le_bytes());
        head.extend(48_000_u32.to_le_bytes());
        head.extend([0; 3]);
        head
    }

    /// The header of FLAC: the largest block, the rate, two channels and 16 bits. More
    /// metadata blocks follow it.
    pub fn flac_head(block: u16, rate: u32, more: u16) -> Vec<u8> {
        let mut head = b"\x7fFLAC\x01\0".to_vec();
        head.extend(more.to_be_bytes());
        head.extend(b"fLaC\0\0\0\x22");
        head.extend([block.to_be_bytes(), block.to_be_bytes()].concat());
        head.extend([0; 6]);
        head.extend((rate << 12 | 1 << 9 | 15 << 4).to_be_bytes());
        head.extend([0; 20]);
        head
    }

    /// The header of Speex with so many samples in a frame, frames in a packet and headers
    /// that follow the comments.
    pub fn speex_head(rate: u32, size: u32, frames: u32, extra: u32) -> Vec<u8> {
        let mut head = b"Speex   1.2".to_vec();
        head.resize(28, 0);
        for value in [1, 80, rate, 1, 4, 1, u32::MAX, size, 0, frames, extra, 0, 0] {
            head.extend(value.to_le_bytes());
        }
        head
    }

    /// The header of Theora at 320x180: the last digit of its version, how often a picture
    /// comes as a fraction, and the bits that count from an independent one.
    pub fn theora_head(revision: u8, rate: (u32, u32), shift: u8) -> Vec<u8> {
        let mut head = b"\x80theora\x03\x02".to_vec();
        head.push(revision);
        head.extend([0, 20, 0, 12, 0, 1, 64, 0, 0, 180, 0, 0]);
        head.extend([rate.0.to_be_bytes(), rate.1.to_be_bytes()].concat());
        head.extend([0, 0, 4, 0, 0, 3, 2, 0, 0, 0]);
        head.extend((u16::from(shift) << 5).to_be_bytes());
        head
    }

    /// All headers of a stream, with these comments.
    pub fn headers(nature: Nature, comments: &[(&str, &[u8])]) -> Vec<Vec<u8>> {
        let list = list(comments);
        let named = |name: &[u8]| [name, &list].concat();
        match nature {
            Nature::Vorbis => vec![
                vorbis::tests::head(2, 48_000, (8, 11)),
                [named(b"\x03vorbis"), vec![1]].concat(),
                vorbis::tests::setup(2, &[false, true]),
            ],
            Nature::Opus => vec![opus_head(2, 312), named(b"OpusTags")],
            Nature::Flac => {
                let size = (list.len() as u32 | 0x8400_0000).to_be_bytes();
                vec![flac_head(4096, 48_000, 1), named(&size)]
            }
            Nature::Speex => vec![speex_head(16_000, 320, 1, 0), list],
            Nature::Theora => vec![
                theora_head(1, (25, 1), 6),
                named(b"\x81theora"),
                b"\x82theora tables".to_vec(),
            ],
            _ => Vec::new(),
        }
    }

    /// Everything that this reader knows.
    pub const ALL: [Nature; 5] = [
        Nature::Vorbis,
        Nature::Opus,
        Nature::Flac,
        Nature::Speex,
        Nature::Theora,
    ];

    #[test]
    fn a_packet_of_opus_tells_how_long_it_is() {
        // In steps of 2.5 ms, for each of the 32 ways to encode.
        let frames = [4, 8, 16, 24].repeat(3).into_iter();
        let frames = frames.chain([4, 8].repeat(2)).chain([1, 2, 4, 8].repeat(4));
        for (config, frame) in (0_u8..32).zip(frames) {
            let length = |count: u32| Some(frame * 120 * count);
            let first = config << 3;
            // The third bit is for stereo.
            assert_eq!(opus_length(&[first]), length(1));
            assert_eq!(opus_length(&[first | 4]), length(1));
            assert_eq!(opus_length(&[first | 1]), length(2));
            assert_eq!(opus_length(&[first | 2, 9]), length(2));
            for count in 0..64 {
                // The upper bits say something else. No packet has more than 120 ms.
                let found = opus_length(&[first | 3, 0x80 | count]);
                let count = u32::from(count);
                let fits = count > 0 && frame * count <= 48;
                assert_eq!(found, length(count).filter(|_| fits));
            }
        }
        assert_eq!((opus_length(&[]), opus_length(&[3])), (None, None));
    }

    #[test]
    fn a_frame_of_flac_tells_how_long_it_is() {
        let known = [192, 576, 1152, 2304, 4608, 0, 0, 256, 512, 1024, 2048, 4096];
        for (code, size) in (1_u8..).zip(known).filter(|(_, size)| *size > 0) {
            assert_eq!(flac_length(&[0xff, 0xf8, code << 4, 0, 0]), Some(size));
        }
        assert_eq!(flac_length(&[0xff, 0xf9, 0xf0, 0, 0]), Some(32_768));
        // The size can follow the number of the frame, which has up to seven bytes.
        for bytes in 1..=7 {
            let mut frame = vec![0xff, 0xf8, 0x69, 0x18];
            let first = if bytes == 1 { 5 } else { !(0xff_u8 >> bytes) };
            frame.push(first);
            frame.resize(4 + bytes, 0x80);
            frame.extend([0x12, 0x34]);
            assert_eq!(flac_length(&frame), Some(0x13), "{bytes}");
            frame[2] = 0x79;
            assert_eq!(flac_length(&frame), Some(0x1235), "{bytes}");
            assert_eq!(flac_length(&frame[..frame.len() - 1]), None);
        }
        for other in [
            &[0xff, 0xf8, 0, 0, 0][..],
            &[0xff, 0xf8, 0x10, 0],
            b"\x84\0\0\x04",
        ] {
            assert_eq!(flac_length(other), None);
        }
        assert_eq!(flac_length(&[0xff, 0xf0, 0x10, 0, 0]), None);
    }

    #[test]
    fn a_stream_begins_when_all_headers_are_there() {
        for nature in ALL {
            let headers = headers(nature, &[("TITLE", b"One")]);
            assert_eq!(Nature::of(&headers[0]), nature);
            for count in 0..headers.len() {
                assert!(!nature.is_complete(&headers[..count]), "{nature:?}");
            }
            assert!(nature.is_complete(&headers), "{nature:?}");
            assert!(nature.read(&headers).is_some(), "{nature:?}");
        }
        // Speex says how many others there are, and FLAC can say it or mark the last one.
        let comments = list(&[]);
        let speex = |count: usize| {
            let mut all = vec![speex_head(8_000, 160, 1, 2), comments.clone()];
            all.resize(count, vec![0]);
            all
        };
        assert!(!Nature::Speex.is_complete(&speex(3)));
        assert!(Nature::Speex.is_complete(&speex(4)));
        let flac = |more, blocks: &[&[u8]]| {
            let blocks = blocks.iter().map(|block| block.to_vec());
            [vec![flac_head(4096, 44_100, more)], blocks.collect()].concat()
        };
        let (open, last) = (&b"\x04\0\0\0"[..], &b"\x81\0\0\0"[..]);
        assert!(!Nature::Flac.is_complete(&flac(0, &[open])));
        assert!(Nature::Flac.is_complete(&flac(0, &[open, last])));
        assert!(Nature::Flac.is_complete(&flac(2, &[open, open])));
        assert!(!Nature::Flac.is_complete(&flac(2, &[open])));
        // Nothing but the description.
        let mut alone = flac(0, &[]);
        assert!(!Nature::Flac.is_complete(&alone));
        alone[0][13] |= 0x80;
        assert!(Nature::Flac.is_complete(&alone) && Nature::Flac.read(&alone).is_some());
    }

    #[test]
    fn a_track_has_what_its_decoder_needs() {
        let track = |nature: Nature| {
            let headers = headers(nature, &[("TITLE", b"One")]);
            let (codec, track) = nature.read(&headers).unwrap();
            assert!(codec.is_sound() == (track.kind == Kind::Audio));
            (headers, track)
        };
        let (headers, vorbis) = track(Nature::Vorbis);
        // How many follow the first one, the lengths of all but the last one, and then the
        // headers.
        let [first, second, third] = &headers[..] else {
            panic!("three headers");
        };
        let sizes = [2, first.len() as u8, second.len() as u8];
        assert_eq!(vorbis.config, [&sizes[..], first, second, third].concat());
        assert_eq!((vorbis.codec, vorbis.scale), ("vorbis", 48_000));
        assert_eq!((vorbis.sample_rate, vorbis.channels), (48_000, 2));
        let (headers, opus) = track(Nature::Opus);
        assert_eq!((opus.codec, &opus.config), ("opus", &headers[0]));
        let (headers, flac) = track(Nature::Flac);
        assert_eq!((flac.codec, &flac.config[..]), ("flac", &headers[0][17..]));
        assert_eq!((flac.config.len(), flac.channels), (34, 2));
        let (headers, speex) = track(Nature::Speex);
        assert_eq!((speex.codec, &speex.config), ("speex", &headers[0]));
        assert_eq!((speex.sample_rate, speex.channels), (16_000, 1));
        let (_, theora) = track(Nature::Theora);
        assert_eq!((theora.codec, theora.config[0]), ("theora", 2));
        assert_eq!((theora.width, theora.height), (320, 180));
        assert_eq!((theora.scale, theora.rate), (25, 25.));
        assert_eq!((theora.aspect, theora.color), ((4, 3), Some([5, 1, 5, 0])));
    }

    #[test]
    fn a_long_comment_is_no_part_of_the_configuration() {
        for (nature, end) in [(Nature::Vorbis, &[1][..]), (Nature::Theora, &[])] {
            let cover = vec![b'A'; MAX_COMMENT];
            let headers = headers(nature, &[("METADATA_BLOCK_PICTURE", &cover)]);
            let (_, track) = nature.read(&headers).unwrap();
            let size = 7 + 8 + end.len();
            assert_eq!(track.config[..3], [2, headers[0].len() as u8, size as u8]);
            let comment = &track.config[3 + headers[0].len()..][..size];
            assert_eq!(comment, [&headers[1][..7], &[0; 8], end].concat());
            assert!(track.config.ends_with(&headers[2]));
            assert!(track.config.len() < 1_000);
        }
    }

    #[test]
    fn headers_that_make_no_sense_are_refused() {
        let refused = |nature: Nature, first: Vec<u8>| {
            let mut headers = headers(nature, &[]);
            headers[0] = first;
            nature.read(&headers).is_none()
        };
        let changed = |mut head: Vec<u8>, at: usize, value: u8| {
            head[at] = value;
            head
        };
        // Whatever is cut off.
        for nature in ALL {
            let first = &headers(nature, &[])[0];
            let least = if nature == Nature::Speex {
                68
            } else {
                first.len()
            };
            for size in 0..least {
                // The byte at the end of Vorbis has only one bit, and nothing depends on it.
                let whole = nature == Nature::Vorbis && size == first.len() - 1;
                assert!(
                    whole || refused(nature, first[..size].to_vec()),
                    "{nature:?} {size}"
                );
            }
        }
        let vorbis = vorbis::tests::head(2, 48_000, (8, 11));
        assert!(refused(Nature::Vorbis, changed(vorbis.clone(), 7, 1)));
        assert!(refused(Nature::Vorbis, changed(vorbis, 11, 0)));
        assert!(refused(Nature::Vorbis, vorbis::tests::head(2, 0, (8, 11))));
        assert!(refused(Nature::Opus, opus_head(0, 312)));
        assert!(refused(Nature::Opus, changed(opus_head(2, 312), 8, 0x10)));
        // The minor version changes nothing.
        assert!(!refused(Nature::Opus, changed(opus_head(2, 312), 8, 0x0f)));
        // The places of six channels are missing.
        let around = changed(opus_head(6, 312), 18, 1);
        assert!(refused(Nature::Opus, around.clone()));
        assert!(!refused(
            Nature::Opus,
            [&around[..], &[4, 2, 0, 1, 2, 3, 4, 5]].concat()
        ));
        assert!(refused(Nature::Flac, flac_head(4096, 0, 1)));
        assert!(refused(
            Nature::Flac,
            changed(flac_head(4096, 48_000, 1), 5, 2)
        ));
        assert!(refused(
            Nature::Flac,
            changed(flac_head(4096, 48_000, 1), 13, 4)
        ));
        assert!(refused(Nature::Speex, speex_head(8_000, 0, 1, 0)));
        assert!(refused(Nature::Speex, speex_head(8_000, u32::MAX, 3, 0)));
        assert!(refused(
            Nature::Speex,
            changed(speex_head(8_000, 160, 1, 0), 48, 3)
        ));
        assert!(refused(Nature::Theora, theora_head(1, (0, 1), 6)));
        assert!(refused(Nature::Theora, theora_head(1, (25, 0), 6)));
        // The versions before 3.2 had other packets.
        assert!(refused(
            Nature::Theora,
            changed(theora_head(1, (25, 1), 6), 8, 1)
        ));
        assert!(refused(
            Nature::Theora,
            changed(theora_head(1, (25, 1), 6), 19, 0)
        ));
    }

    #[test]
    fn a_decoder_goes_on_with_a_link_that_looks_the_same_to_it() {
        for nature in ALL {
            let one = headers(nature, &[("TITLE", b"One")]);
            let two = headers(nature, &[("TITLE", b"Two"), ("ARTIST", b"Ada")]);
            assert!(nature.goes_on(&one, &two), "{nature:?}");
            assert!(!nature.goes_on(&one, &[]) && !nature.goes_on(&[], &two));
        }
        let goes_on = |nature: Nature, one: Vec<u8>, other: Vec<u8>| {
            let mut both = [headers(nature, &[]), headers(nature, &[])];
            (both[0][0], both[1][0]) = (one, other);
            nature.goes_on(&both[0], &both[1])
        };
        // Only the reader needs to know how much of Opus comes before the sound.
        assert!(goes_on(Nature::Opus, opus_head(2, 312), opus_head(2, 3840)));
        assert!(!goes_on(Nature::Opus, opus_head(2, 312), opus_head(1, 312)));
        let mut loud = opus_head(2, 312);
        loud[16] = 9;
        assert!(!goes_on(Nature::Opus, opus_head(2, 312), loud));
        let flac = flac_head;
        assert!(goes_on(
            Nature::Flac,
            flac(4096, 48_000, 1),
            flac(1152, 48_000, 0)
        ));
        assert!(!goes_on(
            Nature::Flac,
            flac(1152, 48_000, 1),
            flac(4096, 48_000, 1)
        ));
        assert!(!goes_on(
            Nature::Flac,
            flac(4096, 48_000, 1),
            flac(4096, 44_100, 1)
        ));
        let speex = |rate, frames| speex_head(rate, 160, frames, 0);
        assert!(!goes_on(Nature::Speex, speex(8_000, 1), speex(8_000, 2)));
        assert!(!goes_on(Nature::Speex, speex(8_000, 1), speex(16_000, 1)));
        // Another set of tables.
        for nature in [Nature::Vorbis, Nature::Theora] {
            let one = headers(nature, &[]);
            let mut other = one.clone();
            other[2].push(0);
            assert!(!nature.goes_on(&one, &other));
        }
    }

    #[test]
    fn a_position_of_theora_counts_from_an_independent_picture() {
        let codec = |revision| {
            let mut headers = headers(Nature::Theora, &[]);
            headers[0] = theora_head(revision, (30_000, 1_001), 5);
            Nature::Theora.read(&headers).unwrap().0
        };
        let (new, old) = (codec(1), codec(0));
        assert_eq!((new.step(), new.skip()), (1_001, 0));
        // The number of pictures so far, and the number of the independent one, which
        // begins at zero.
        let granule = 40 << 5 | 7;
        assert_eq!((new.position(granule), new.key(granule)), (47, 39));
        // The first version began to count at zero.
        assert_eq!((old.position(granule), old.key(granule)), (48, 40));
    }
}
