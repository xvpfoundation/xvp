//! What the header says about the sound, in the terms that every format shares.

use crate::file::avi::riff;
use crate::file::movie;
use crate::file::track::{Kind, Track};

/// More channels than any recording has.
const MAX_CHANNELS: u32 = 64;
/// The name of ADPCM without a table, and of the one that brings its own.
pub const IMA: u16 = 0x11;
pub const MICROSOFT: u16 = 2;

/// How the bytes of the sound become packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// One sample of each channel after the other. So many bytes have one of each.
    Plain(u32),
    /// Blocks of so many bytes, with so many samples of each channel.
    Blocks { size: u32, samples: u32 },
    /// Frames of MPEG audio, which take so many bytes a second.
    Frames { speed: u32 },
}

fn track(channels: u16, rate: u32) -> Option<Track> {
    let mut track = Track::new(Kind::Audio, rate);
    (track.channels, track.sample_rate) = (channels.into(), rate);
    let known = (1..=MAX_CHANNELS).contains(&track.channels) && (1..=768_000).contains(&rate);
    known.then_some(track)
}

/// Read a WAVEFORMATEX, and then what belongs to the codec. None if that is one which this
/// reader does not know, or if the numbers contradict each other.
pub fn wav(format: &[u8]) -> Option<(Track, Form)> {
    // The end of the names that stand for an old tag.
    const TAG: [u8; 14] = [0, 0, 0, 0, 16, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
    let mut tag = riff::half(format, 0)?;
    let mut track = track(riff::half(format, 2)?, riff::word(format, 4)?)?;
    let speed = riff::word(format, 8)?;
    let block = u32::from(riff::half(format, 12)?);
    let bits = riff::half(format, 14)?;
    let extra = format.get(18..).unwrap_or_default();
    let mut speakers = 0;
    if tag == 0xfffe {
        speakers = riff::word(extra, 2)?;
        let name = extra.get(6..22)?;
        tag = riff::half(name, 0).filter(|_| name.ends_with(&TAG))?;
    }
    // Samples that do not fill their bytes have zeros at the end.
    let (codec, size) = match (tag, bits) {
        (1, 1..=8) => ("pcm_u8", 1),
        (1, 9..=16) => ("pcm_s16le", 2),
        (1, 17..=24) => ("pcm_s24le", 3),
        // Floating point as only Cool Edit wrote it.
        (1, 32) if extra == [1, 0] => return None,
        (1, 25..=32) => ("pcm_s32le", 4),
        (3, 32) => ("pcm_f32le", 4),
        (3, 64) => ("pcm_f64le", 8),
        (6, _) => ("pcm_alaw", 1),
        (7, _) => ("pcm_mulaw", 1),
        (IMA | MICROSOFT, 4) => {
            let length = riff::half(format, 16).unwrap_or_default();
            track.codec = adpcm(tag);
            track.config = extra.get(..length.into()).unwrap_or(extra).to_vec();
            let samples = packed(tag, block, track.channels)?;
            let size = block;
            return Some((track, Form::Blocks { size, samples }));
        }
        // The frames say which layer of it, and which version.
        (0x50 | 0x55, _) => return Some((track, Form::Frames { speed })),
        _ => return None,
    };
    if block != track.channels * size {
        return None;
    }
    place(&mut track, speakers);
    track.codec = codec;
    Some((track, Form::Plain(block)))
}

/// Whether samples of 16 bits are something packed, which would be nothing but loud noise:
/// DTS as on a CD, or the bursts of IEC 61937 that are meant for a receiver.
pub fn disguised(codec: &str, samples: &[u8]) -> bool {
    let read = match codec {
        "pcm_s16le" => u16::from_le_bytes,
        "pcm_s16be" => u16::from_be_bytes,
        _ => return false,
    };
    let (pairs, _) = samples.as_chunks();
    let words: Vec<_> = pairs.iter().map(|&pair| read(pair)).collect();
    let begins = |words: &&[u16]| match words {
        [0x7ffe, 0x8001, next] => *next >= 0xfc00,
        [0x1fff, 0xe800, next] => next & 0xfff0 == 0x07f0,
        _ => words.starts_with(&[0xf872, 0x4e1f]),
    };
    // One of them can be there by chance.
    words.windows(3).filter(begins).count() > 1
}

/// The codec with one of these two tags.
pub fn adpcm(tag: u16) -> &'static str {
    if tag == IMA {
        "adpcm_ima_wav"
    } else {
        "adpcm_ms"
    }
}

/// How many samples of each channel a block of ADPCM has. It begins with a header for each
/// channel, which holds the first one or two of them. The others take four bits.
pub fn packed(tag: u16, block: u32, channels: u32) -> Option<u32> {
    // Neither one says how further channels take turns.
    if channels > 2 {
        return None;
    }
    let (head, first, turn) = if tag == IMA { (4, 1, 4) } else { (7, 2, 1) };
    let rest = block.checked_sub(head * channels)?;
    let whole = rest > 0 && rest.is_multiple_of(turn * channels);
    whole.then(|| first + 2 * rest / channels)
}

/// Say which speaker each channel is for, in the way of QuickTime. A WAV file has one bit
/// for each speaker, and the first ones mean the same there. Nothing is said if there are
/// more or fewer channels than bits.
pub fn place(track: &mut Track, speakers: u32) {
    const BITS: u32 = 1 << 16;
    if speakers >> 18 == 0 && speakers.count_ones() == track.channels {
        let layout = [0, BITS, speakers, 0].map(u32::to_be_bytes).concat();
        track.record(*b"chan", &layout);
    }
}

/// Read the chunk `COMM` of AIFF. It also says how many samples each channel has. Only a
/// `named` one has a codec.
pub fn aiff(format: &[u8], named: bool) -> Option<(Track, Form, u32)> {
    let mut track = track(movie::half(format, 0)?, rate(format.get(8..)?)?)?;
    let count = movie::word(format, 2)?;
    let name = if named {
        riff::id(format, 18)?
    } else {
        *b"NONE"
    };
    let (codec, size) = match (&name, movie::half(format, 6)?) {
        (b"NONE" | b"twos" | b"sowt", 1..=8) => ("pcm_s8", 1),
        (b"NONE" | b"twos", 9..=16) => ("pcm_s16be", 2),
        (b"NONE" | b"twos", 17..=24) | (b"in24", _) => ("pcm_s24be", 3),
        (b"NONE" | b"twos", 25..=32) | (b"in32", _) => ("pcm_s32be", 4),
        (b"sowt", 9..=16) => ("pcm_s16le", 2),
        (b"sowt", 17..=24) => ("pcm_s24le", 3),
        (b"sowt", 25..=32) => ("pcm_s32le", 4),
        (b"raw ", 1..=8) => ("pcm_u8", 1),
        (b"fl32" | b"FL32", _) => ("pcm_f32be", 4),
        (b"fl64" | b"FL64", _) => ("pcm_f64be", 8),
        (b"alaw" | b"ALAW", _) => ("pcm_alaw", 1),
        (b"ulaw" | b"ULAW", _) => ("pcm_mulaw", 1),
        _ => return None,
    };
    track.codec = codec;
    let block = track.channels * size;
    Some((track, Form::Plain(block), count))
}

/// A rate as a number of 80 bits, to the next whole one: an exponent, and 64 bits of which
/// the first one is before the point.
fn rate(data: &[u8]) -> Option<u32> {
    let exponent = u32::from(movie::half(data, 0)?);
    let value = u64::from_be_bytes(*data.get(2..)?.first_chunk()?);
    // Nothing above that is a rate. A sign makes the exponent large.
    let shift = (16_383 + 63_u32).checked_sub(exponent)?;
    let halves = value.checked_shr(shift.checked_sub(1)?)?;
    u32::try_from(halves.div_ceil(2)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_has_80_bits() {
        let known = |exponent: u16, value: u32| {
            let number = [&exponent.to_be_bytes()[..], &value.to_be_bytes(), &[0; 4]];
            rate(&number.concat())
        };
        assert_eq!(known(0x400e, 0xac44_0000), Some(44_100));
        assert_eq!(known(0x400e, 0xbb80_0000), Some(48_000));
        assert_eq!(known(0x400b, 0xfa00_0000), Some(8_000));
        // The first Macintosh had a little more than half of a sample on top.
        assert_eq!(known(0x400d, 0xaddd_1745), Some(22_255));
        assert_eq!(known(0x3fff, 0x8000_0000), Some(1));
        assert_eq!(known(0x3ffe, 0x8000_0000), Some(1));
        // Too large, below zero, and nothing at all.
        for exponent in [0x401f, 0x403e, 0x403f, 0x7fff, 0xc00e] {
            assert_eq!(known(exponent, 0xac44_0000), None, "{exponent:x}");
        }
        assert_eq!(known(0, 0xac44_0000), None);
        assert_eq!(known(0x400e, 0), Some(0));
        assert_eq!(rate(&[0x40, 0x0e, 0xac]), None);
    }

    #[test]
    fn a_block_has_a_header_for_each_channel() {
        // As FFmpeg and Windows write them.
        assert_eq!(packed(IMA, 1024, 2), Some(1017));
        assert_eq!(packed(IMA, 256, 1), Some(505));
        assert_eq!(packed(MICROSOFT, 1024, 2), Some(1012));
        assert_eq!(packed(MICROSOFT, 256, 1), Some(500));
        for (tag, block, channels) in [
            (IMA, 0, 1),
            (IMA, 4, 1),
            (IMA, 10, 1),
            (IMA, 1020, 2),
            (IMA, 1536, 3),
            (MICROSOFT, 7, 1),
            (MICROSOFT, 15, 2),
        ] {
            assert_eq!(packed(tag, block, channels), None, "{tag} {block}");
        }
    }
}
