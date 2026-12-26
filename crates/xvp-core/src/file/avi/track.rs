//! What the header of a stream says, in the terms that every format shares.

use super::Clock;
use super::frames::Kind as Frames;
use super::riff::{Chunks, half, id, word};
use crate::file::track::{Kind, Track, ratio};
use crate::file::wave;

/// How much plain sound makes a packet, in samples of each channel. Other codecs have
/// packets of about this length.
const SAMPLES: u32 = 1024;

/// How the chunks of a stream become packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Each one is a packet.
    Whole,
    /// Together they are one row of samples. So many bytes make a packet, and it holds so many
    /// samples of each channel.
    Samples { size: u32, count: u32 },
    /// They hold frames of sound. If the header counts bytes, they are one row of
    /// frames that is cut at any place.
    Frames(Frames),
    /// Each one is a picture of H.264.
    Avc,
    /// Each one is a packet of MPEG-4 video.
    Mpeg4,
}

/// A stream as its header describes it.
pub struct Header {
    pub track: Track,
    pub clock: Clock,
    pub form: Form,
}

/// Read the list `strl`. None declines the file, since a player that knows more may use
/// the stream. A host that is `equipped` gets what only the decoders of a device play.
pub fn read(list: &[u8], equipped: bool) -> Option<Header> {
    let find = |name: &[u8; 4]| Chunks(list).find(|(found, _)| found == name);
    let (_, head) = find(b"strh")?;
    let (_, format) = find(b"strf")?;
    let kind = match &id(head, 0)? {
        b"vids" => Kind::Video,
        b"auds" => Kind::Audio,
        _ => return None,
    };
    let (step, scale) = (word(head, 20)?, word(head, 24)?);
    if step == 0 || scale == 0 {
        return None;
    }
    let mut track = Track::new(kind, scale);
    track.enabled = word(head, 8)? & 1 == 0;
    if let Some((_, name)) = find(b"strn") {
        track.title = text(name);
    }
    let mut clock = Clock {
        step,
        start: word(head, 28)?,
        bytes: false,
    };
    let form = if kind == Kind::Video {
        let form = picture(&mut track, format, equipped)?;
        if let Some((_, properties)) = find(b"vprp") {
            track.aspect = shape(properties).unwrap_or_default();
        }
        form
    } else {
        let mut unit = word(head, 44)?;
        let form = sound(&mut track, &clock, &mut unit, format, equipped)?;
        if unit > 0 {
            // Count bytes, so that every place within a unit has a time of its own.
            let (scale, step) = ratio(scale.checked_mul(unit)?, step);
            let start = clock.start.checked_mul(unit)?;
            track.scale = scale;
            clock = Clock {
                step,
                start,
                bytes: true,
            };
        }
        if let Form::Samples { size, count } = form {
            let samples = f64::from(count) / f64::from(size);
            clock
                .lasts(&track, samples, track.sample_rate)
                .then_some(())?;
            track.grain = track.scale.div_ceil(track.sample_rate);
        }
        form
    };
    Some(Header { track, clock, form })
}

/// Text up to its end mark. Old files do not say in which letters it is.
pub fn text(data: &[u8]) -> String {
    let data = data.split(|&byte| byte == 0).next().unwrap_or_default();
    let data = data.get(..256).unwrap_or(data);
    String::from_utf8_lossy(data).trim_end().to_owned()
}

// A BITMAPINFOHEADER. What follows it belongs to the codec.
fn picture(track: &mut Track, format: &[u8], equipped: bool) -> Option<Form> {
    track.width = word(format, 4)?;
    // Negative if the first line is the top one, which only matters to plain pictures.
    track.height = word(format, 8)?.cast_signed().unsigned_abs();
    if track.width.cast_signed() <= 0 || track.height == 0 {
        return None;
    }
    let (codec, form) = match &id(format, 16)?.map(|letter| letter.to_ascii_uppercase()) {
        b"XVID" | b"DIVX" | b"DX50" | b"MP4V" | b"FMP4" | b"MP4S" | b"M4S2" | b"RMP4" | b"3IV2"
        | b"3IVX" | b"BLZ0" | b"SEDG" | b"SMP4" | b"UMP4" | b"WV1F" => ("mpeg4", Form::Mpeg4),
        b"H264" | b"X264" | b"AVC1" | b"DAVC" | b"VSSH" => ("h264", Form::Avc),
        b"VP80" => ("vp8", Form::Whole),
        b"VP90" => ("vp9", Form::Whole),
        b"MJPG" if equipped => ("mjpeg", Form::Whole),
        _ => return None,
    };
    track.codec = codec;
    track.config = format.get(40..).unwrap_or_default().to_vec();
    Some(form)
}

// The shape of one sample from the video properties of OpenDML, which state the shape
// of the whole picture.
fn shape(properties: &[u8]) -> Option<(u32, u32)> {
    let whole = word(properties, 20)?;
    let (width, height) = (word(properties, 24)?, word(properties, 28)?);
    let across = (whole >> 16).checked_mul(height)?;
    let down = (whole & 0xffff).checked_mul(width)?;
    (across > 0 && down > 0).then(|| ratio(across, down))
}

// A WAVEFORMATEX, and then what belongs to the codec. A unit is what the clock counts, in
// bytes, or zero if it counts chunks.
fn sound(
    track: &mut Track,
    clock: &Clock,
    unit: &mut u32,
    format: &[u8],
    equipped: bool,
) -> Option<Form> {
    // The end of the names that stand for an old tag.
    const TAG: [u8; 14] = [0, 0, 0, 0, 16, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
    const EAC3: [u8; 14] = [
        0xfb, 0xa7, 2, 0x2d, 0xfb, 0x42, 0xa4, 0xd4, 5, 0xcd, 0x93, 0x84, 0x3b, 0xdd,
    ];
    let mut tag = half(format, 0)?;
    track.channels = half(format, 2)?.into();
    track.sample_rate = word(format, 4)?;
    if track.channels == 0 || !(1..=768_000).contains(&track.sample_rate) {
        return None;
    }
    let block = u32::from(half(format, 12)?);
    let bits = half(format, 14)?;
    let extra = format.get(18..).unwrap_or_default();
    if tag == 0xfffe {
        let name = extra.get(6..22)?;
        tag = match *name[2..].first_chunk()? {
            TAG => half(name, 0)?,
            EAC3 => 0x2000,
            _ => return None,
        };
    }
    track.codec = match (tag, bits) {
        (1, 8) => "pcm_u8",
        (1, 16) => "pcm_s16le",
        (1, 24) => "pcm_s24le",
        (1, 32) => "pcm_s32le",
        (3, 32) => "pcm_f32le",
        (3, 64) => "pcm_f64le",
        (6, 8) => "pcm_alaw",
        (7, 8) => "pcm_mulaw",
        (wave::IMA | wave::MICROSOFT, 4) if equipped => {
            let count = wave::packed(tag, block, track.channels)?;
            let length = half(format, 16).unwrap_or_default();
            track.codec = wave::adpcm(tag);
            track.config = extra.get(..length.into()).unwrap_or(extra).to_vec();
            if *unit == 0 {
                *unit = block;
            }
            return Some(Form::Samples { size: block, count });
        }
        // The frames say which layer of it, and which version.
        (0x50 | 0x55, _) => return Some(Form::Frames(Frames::Mpeg)),
        (0x2000, _) => return Some(Form::Frames(Frames::Dolby)),
        (0x1600, _) => return Some(Form::Frames(Frames::Aac)),
        // Bare frames, which need a configuration.
        (0xff, _) if *unit == 0 => {
            track.codec = "aac";
            track.describe_aac(extra)?;
            track.config = extra.to_vec();
            return clock
                .lasts(track, 1024., track.core_rate())
                .then_some(Form::Whole);
        }
        _ => return None,
    };
    if block != track.channels * u32::from(bits / 8) {
        return None;
    }
    // Some writers forget how long a sample is.
    if *unit == 0 {
        *unit = block;
    }
    let whole = block > 0 && unit.is_multiple_of(block);
    whole.then_some(Form::Samples {
        size: SAMPLES * block,
        count: SAMPLES,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_picture_has_wide_samples() {
        let mut properties = [0; 36];
        properties[20..24].copy_from_slice(&[9, 0, 16, 0]);
        properties[24..28].copy_from_slice(&720_u32.to_le_bytes());
        properties[28..32].copy_from_slice(&576_u32.to_le_bytes());
        assert_eq!(shape(&properties), Some((64, 45)));
        properties[20..24].fill(0);
        assert_eq!(shape(&properties), None);
        assert_eq!(shape(&properties[..30]), None);
    }

    #[test]
    fn text_ends_at_its_mark() {
        assert_eq!(text(b"Name\0rest"), "Name");
        assert_eq!(text(b"Bj\xf6rk "), "Bj\u{fffd}rk");
        assert_eq!(text(&[b'a'; 300]).len(), 256);
    }
}
