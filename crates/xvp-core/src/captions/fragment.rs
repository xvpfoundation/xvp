//! Clear, single-track fragmented MP4 subtitles. A segment can contain
//! multiple movie fragments. Each addresses one contiguous media data box.

use super::{Cue, MAX_BYTES, MAX_CUE_BYTES, MAX_CUES, markup, placement, regions, ttml};
use crate::order::{rank, sort_by_key};

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Invalid fragmented subtitle data.";
const UNSUPPORTED: &str = "Unsupported fragmented subtitle layout.";
const LIMIT: &str = "Subtitle fragment exceeds its budget.";

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (value, rest) = input.split_at_checked(len).ok_or(INVALID)?;
    *input = rest;
    Ok(value)
}

fn word(input: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_be_bytes(
        take(input, 4)?.try_into().map_err(|_| INVALID)?,
    ))
}

fn wide(input: &mut &[u8]) -> Result<u64> {
    Ok((u64::from(word(input)?) << 32) | u64::from(word(input)?))
}

fn inherited(input: &mut &[u8], present: bool, fallback: u32) -> Result<u32> {
    if present { word(input) } else { Ok(fallback) }
}

// Only descend through known containers at fixed depths. An open-ended
// size would rely on bytes outside the supplied media range.
fn atom<'a>(input: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
    let size = word(input)?;
    let name = take(input, 4)?;
    let bytes = match size {
        1 => usize::try_from(wide(input)?)
            .map_err(|_| LIMIT)?
            .checked_sub(16),
        n => (n as usize).checked_sub(8),
    }
    .ok_or(INVALID)?;
    match name {
        b"senc" | b"saiz" | b"saio" | b"sinf" | b"pssh" | b"uuid" | b"sgpd" | b"sbgp" | b"edts" => {
            Err(UNSUPPORTED)
        }
        _ => Ok((name, take(input, bytes)?)),
    }
}

pub(super) fn unique<'a>(mut data: &'a [u8], name: &[u8; 4]) -> Result<&'a [u8]> {
    let mut found = None;
    while !data.is_empty() {
        let (tag, body) = atom(&mut data)?;
        if tag == name && found.replace(body).is_some() {
            return Err(UNSUPPORTED);
        }
    }
    found.ok_or(INVALID)
}

// tkhd track ID and mdhd timescale both follow the two versioned dates.
fn field(mut input: &[u8], minimum: usize) -> Result<u32> {
    let length = input.len();
    let dates = match word(&mut input)? >> 24 {
        0 if length >= minimum => 8,
        1 if length >= minimum + 12 => 16,
        _ => return Err(UNSUPPORTED),
    };
    take(&mut input, dates)?;
    let value = word(&mut input)?;
    if value == 0 {
        return Err(INVALID);
    }
    Ok(value)
}

fn string<'a>(input: &mut &'a [u8]) -> Result<&'a str> {
    let end = input.iter().position(|v| *v == 0).ok_or(INVALID)?;
    let value = std::str::from_utf8(take(input, end)?).map_err(|_| INVALID)?;
    take(input, 1)?;
    Ok(value)
}

struct Track {
    id: u32,
    scale: u32,
    duration: u32,
    size: u32,
    vtt: bool,
}

fn track(init: &[u8], codec: &str) -> Result<Track> {
    let moov = unique(init, b"moov")?;
    let trak = unique(moov, b"trak")?;
    let id = field(unique(trak, b"tkhd")?, 84)?;
    let media = unique(trak, b"mdia")?;
    let scale = field(unique(media, b"mdhd")?, 24)?;
    let handler = unique(media, b"hdlr")?;
    if handler.len() < 24 || !matches!(&handler[8..12], b"text" | b"subt" | b"sbtl") {
        return Err(UNSUPPORTED);
    }
    let table = unique(unique(media, b"minf")?, b"stbl")?;
    let mut stsd = unique(table, b"stsd")?;
    if word(&mut stsd)? != 0 || word(&mut stsd)? != 1 {
        return Err(UNSUPPORTED);
    }
    let (kind, mut entry) = atom(&mut stsd)?;
    if !stsd.is_empty() || kind != codec.as_bytes() || wide(&mut entry)? != 1 {
        return Err(UNSUPPORTED);
    }
    let vtt = match kind {
        b"wvtt" => true,
        b"stpp" => {
            // Namespace, schema location and optional PNG subsamples.
            if string(&mut entry)? != "http://www.w3.org/ns/ttml" {
                return Err(UNSUPPORTED);
            }
            string(&mut entry)?;
            if !matches!(string(&mut entry)?, "" | "image/png") {
                return Err(UNSUPPORTED);
            }
            false
        }
        _ => return Err(UNSUPPORTED),
    };
    while !entry.is_empty() {
        let (tag, data) = atom(&mut entry)?;
        match tag {
            b"vttC" | b"vlab" if vtt => {
                std::str::from_utf8(data).map_err(|_| INVALID)?;
            }
            b"btrt" | b"free" => {}
            _ => return Err(UNSUPPORTED),
        }
    }
    let mut trex = unique(unique(moov, b"mvex")?, b"trex")?;
    if trex.len() != 24 || word(&mut trex)? != 0 || word(&mut trex)? != id || word(&mut trex)? != 1
    {
        return Err(UNSUPPORTED);
    }
    Ok(Track {
        id,
        scale,
        duration: word(&mut trex)?,
        size: word(&mut trex)?,
        vtt,
    })
}

struct Output {
    offset: f64,
    samples: usize,
    bytes: usize,
    cues: Vec<Cue>,
}

impl Output {
    fn push(&mut self, mut cue: Cue) -> Result<()> {
        self.bytes += cue.text.len() + cue.picture.as_ref().map_or(0, |p| p.size());
        if self.bytes > MAX_BYTES || self.cues.len() >= MAX_CUES {
            return Err(LIMIT);
        }
        cue.start += self.offset;
        cue.end += self.offset;
        if !cue.start.is_finite() || !cue.end.is_finite() || cue.start >= cue.end {
            return Err(INVALID);
        }
        self.cues.push(cue);
        Ok(())
    }

    fn webvtt(&mut self, mut data: &[u8], start: f64, end: f64) -> Result<()> {
        let mut count = 0;
        while !data.is_empty() {
            let (kind, mut cue) = atom(&mut data)?;
            if kind == b"vtte" && count == 0 && data.is_empty() && cue.is_empty() {
                return Ok(());
            }
            if kind != b"vttc" {
                return Err(UNSUPPORTED);
            }
            let (mut text, mut settings) = (None, None);
            while !cue.is_empty() {
                let (tag, value) = atom(&mut cue)?;
                if value.len() > MAX_CUE_BYTES {
                    return Err(LIMIT);
                }
                if tag == b"vsid" && value.len() == 4 {
                    continue;
                }
                let value = std::str::from_utf8(value).map_err(|_| INVALID)?;
                if value.contains('\0') {
                    return Err(INVALID);
                }
                match tag {
                    b"payl" if text.is_none() => text = Some(value),
                    b"sttg" if settings.is_none() => settings = Some(value),
                    b"iden" | b"ctim" => {}
                    _ => return Err(UNSUPPORTED),
                }
            }
            count += 1;
            // Some packagers write a cue without text between two others.
            let Some((text, styles)) = markup::parse(text.ok_or(INVALID)?, false) else {
                continue;
            };
            let placement = settings
                .and_then(|s| placement(s.split_whitespace(), &regions::Regions::default()));
            self.push(Cue {
                start,
                end,
                text,
                styles,
                placement,
                appearance: None,
                picture: None,
            })?;
        }
        Ok(())
    }

    fn sample(
        &mut self,
        track: &Track,
        mut bytes: &[u8],
        sizes: &[usize],
        pts: i64,
        duration: u32,
    ) -> Result<()> {
        let finish = pts.checked_add(i64::from(duration)).ok_or(INVALID)?;
        if finish >= 1 << 53 {
            return Err(INVALID);
        }
        let start = pts as f64 / f64::from(track.scale);
        let end = finish as f64 / f64::from(track.scale);
        if end <= start || bytes.is_empty() {
            return Err(INVALID);
        }
        if track.vtt {
            return self.webvtt(bytes, start, end);
        }
        // DASH-IF TTML times already use the media timeline. The sample
        // gates their visibility. Adding its presentation time would shift
        // every cue a second time.
        let mut images = Vec::new();
        let xml = if let Some((&size, rest)) = sizes.split_first() {
            let text = take(&mut bytes, size)?;
            for &size in rest {
                images.push(take(&mut bytes, size)?);
            }
            if !bytes.is_empty() {
                return Err(INVALID);
            }
            text
        } else {
            bytes
        };
        let xml = std::str::from_utf8(xml).map_err(|_| INVALID)?;
        for mut cue in ttml::with_images(xml, end, &images).ok_or(INVALID)? {
            cue.start = cue.start.max(start);
            cue.end = cue.end.min(end);
            if cue.end > cue.start {
                self.push(cue)?;
            }
        }
        Ok(())
    }
}

// SubSampleInformationBox, ISO/IEC 14496-12 §8.7.7. The first part is
// the document. Numbered resources in it refer to the remaining parts.
fn subsamples(mut traf: &[u8], vtt: bool) -> Result<Vec<Vec<usize>>> {
    let mut samples = Vec::new();
    let mut found = false;
    while !traf.is_empty() {
        let (kind, mut table) = atom(&mut traf)?;
        if kind != b"subs" {
            continue;
        }
        if found || vtt {
            return Err(UNSUPPORTED);
        }
        found = true;
        let size = match word(&mut table)? {
            0 => 2,
            0x01000000 => 4,
            _ => return Err(UNSUPPORTED),
        };
        for _ in 0..word(&mut table)? {
            let delta = word(&mut table)? as usize;
            if delta == 0 || delta > MAX_CUES - samples.len() {
                return Err(INVALID);
            }
            let count = u16::from_be_bytes(take(&mut table, 2)?.try_into().map_err(|_| INVALID)?);
            let mut parts = Vec::new();
            for _ in 0..count {
                let mut n = [0; 4];
                n[4 - size..].copy_from_slice(take(&mut table, size)?);
                parts.push(u32::from_be_bytes(n) as usize);
                take(&mut table, 6)?;
            }
            samples.resize_with(samples.len() + delta - 1, Vec::new);
            samples.push(parts);
        }
        if !table.is_empty() {
            return Err(INVALID);
        }
    }
    Ok(samples)
}

fn fragment(
    track: &Track,
    moof: &[u8],
    mut payload: &[u8],
    mut data_offset: usize,
    output: &mut Output,
) -> Result<()> {
    let mut traf = unique(moof, b"traf")?;
    let mut tfhd = unique(traf, b"tfhd")?;
    let flags = word(&mut tfhd)?;
    // Single-track movie-relative addressing. Absolute file offsets and
    // external sample descriptions cannot be resolved from these slices.
    if flags & !0x02003a != 0
        || word(&mut tfhd)? != track.id
        || (flags & 2 != 0 && word(&mut tfhd)? != 1)
    {
        return Err(UNSUPPORTED);
    }
    let duration = inherited(&mut tfhd, flags & 8 != 0, track.duration)?;
    let size = inherited(&mut tfhd, flags & 16 != 0, track.size)?;
    if flags & 32 != 0 {
        word(&mut tfhd)?;
    }
    if !tfhd.is_empty() {
        return Err(INVALID);
    }
    let mut tfdt = unique(traf, b"tfdt")?;
    let mut dts = match word(&mut tfdt)? {
        0 => i64::from(word(&mut tfdt)?),
        0x01000000 => i64::try_from(wide(&mut tfdt)?).map_err(|_| INVALID)?,
        _ => return Err(UNSUPPORTED),
    };
    if !tfdt.is_empty() {
        return Err(INVALID);
    }

    let mut parts = subsamples(traf, track.vtt)?.into_iter();
    let mut first = true;
    while !traf.is_empty() {
        let (tag, mut run) = atom(&mut traf)?;
        if tag != b"trun" {
            continue;
        }
        let flags = word(&mut run)?;
        let count = word(&mut run)? as usize;
        // Versions 0 and 1 differ in the sign of composition offsets.
        // First-sample flags cannot coexist with per-sample flags.
        if flags & !0x01000f05 != 0 || flags & 0x404 == 0x404 || count == 0 {
            return Err(UNSUPPORTED);
        }
        if count > MAX_CUES - output.samples {
            return Err(LIMIT);
        }
        output.samples += count;
        if flags & 1 != 0 {
            if word(&mut run)? as usize != data_offset {
                return Err(INVALID);
            }
        } else if first {
            return Err(UNSUPPORTED);
        }
        first = false;
        if flags & 4 != 0 {
            word(&mut run)?;
        }
        for _ in 0..count {
            let duration = inherited(&mut run, flags & 0x100 != 0, duration)?;
            let size = inherited(&mut run, flags & 0x200 != 0, size)?;
            if flags & 0x400 != 0 {
                word(&mut run)?;
            }
            let mut pts = dts;
            if flags & 0x800 != 0 {
                let delta = word(&mut run)?;
                let delta = if flags >> 24 == 1 {
                    i64::from(delta as i32)
                } else {
                    i64::from(delta)
                };
                pts = pts.checked_add(delta).ok_or(INVALID)?;
            }
            dts = dts.checked_add(i64::from(duration)).ok_or(INVALID)?;
            let bytes = take(&mut payload, size as usize)?;
            data_offset += bytes.len();
            output.sample(
                track,
                bytes,
                &parts.next().unwrap_or_default(),
                pts,
                duration,
            )?;
        }
        if !run.is_empty() {
            return Err(INVALID);
        }
    }
    if first || !payload.is_empty() || parts.next().is_some() {
        return Err(INVALID);
    }
    Ok(())
}

/// Read clear DASH WebVTT or TTML samples. The offset is Period start
/// minus the presentation time offset in seconds. Return no partial cues
/// on error. An empty set of cues is valid for a silent segment.
pub fn parse(init: &[u8], media: &[u8], codec: &str, offset: f64) -> Result<Vec<Cue>> {
    if init.len() > MAX_BYTES || media.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    if !offset.is_finite() {
        return Err(INVALID);
    }
    let track = track(init, codec)?;
    let mut output = Output {
        offset,
        samples: 0,
        bytes: 0,
        cues: Vec::new(),
    };
    let mut pending = None;
    let mut rest = media;
    while !rest.is_empty() {
        let position = media.len() - rest.len();
        let (tag, data) = atom(&mut rest)?;
        match tag {
            b"moof" if pending.is_none() => pending = Some((position, data)),
            b"mdat" => {
                let (base, moof) = pending.take().ok_or(INVALID)?;
                let offset = media.len() - rest.len() - data.len() - base;
                fragment(&track, moof, data, offset, &mut output)?;
            }
            b"styp" | b"sidx" | b"free" | b"emsg" | b"prft" | b"mfra" => {}
            _ => return Err(UNSUPPORTED),
        }
    }
    if pending.is_some() || output.samples == 0 {
        return Err(INVALID);
    }
    sort_by_key(&mut output.cues, |cue| rank(cue.start));
    Ok(output.cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    fn bx(tag: &[u8; 4], bytes: impl AsRef<[u8]>) -> Vec<u8> {
        let body = bytes.as_ref();
        [
            ((body.len() + 8) as u32).to_be_bytes().as_slice(),
            tag,
            body,
        ]
        .concat()
    }

    fn init(codec: &[u8; 4]) -> Vec<u8> {
        let config = match codec {
            b"wvtt" => bx(b"vttC", b"WEBVTT\n\n"),
            _ => b"http://www.w3.org/ns/ttml\0\0\0".to_vec(),
        };
        let entry = bx(codec, [words(&[0, 1]), config].concat());
        let stsd = bx(b"stsd", [words(&[0, 1]), entry].concat());
        let minf = bx(b"minf", bx(b"stbl", stsd));
        let mdhd = bx(b"mdhd", words(&[0x01000000, 0, 0, 0, 0, 1000, 0, 0, 0]));
        let kind = if codec == b"wvtt" { b"text" } else { b"subt" };
        let hdlr = bx(b"hdlr", words(&[0, 0, u32::from_be_bytes(*kind), 0, 0, 0]));
        let mdia = bx(b"mdia", [mdhd, hdlr, minf].concat());
        let mut header = [0; 21];
        header[3] = 9;
        let trak = bx(b"trak", [bx(b"tkhd", words(&header)), mdia].concat());
        let mvex = bx(b"mvex", bx(b"trex", words(&[0, 9, 1, 500, 8, 0])));
        [
            bx(b"ftyp", b"iso6\0\0\0\0iso6"),
            bx(b"moov", [trak, mvex].concat()),
        ]
        .concat()
    }

    // The first trun addresses mdat from the beginning of moof. Subsequent
    // runs exercise data continuation, with no second explicit offset.
    fn segment(header: &[u32], time: &[u32], runs: Vec<u8>, payload: &[u8]) -> Vec<u8> {
        let traf = bx(
            b"traf",
            [bx(b"tfhd", words(header)), bx(b"tfdt", words(time)), runs].concat(),
        );
        let mut moof = bx(b"moof", [bx(b"mfhd", words(&[0, 1])), traf].concat());
        let index = locate(&moof, b"trun") + 12;
        let offset = (moof.len() + 8) as u32;
        moof[index..index + 4].copy_from_slice(&offset.to_be_bytes());
        [bx(b"styp", b"msdh\0\0\0\0msdh"), moof, bx(b"mdat", payload)].concat()
    }

    fn locate(bytes: &[u8], tag: &[u8; 4]) -> usize {
        bytes.windows(4).position(|v| v == tag).unwrap()
    }

    fn sample(time: u32, payload: &[u8]) -> Vec<u8> {
        let header = [0x02003a, 9, 1, 2000, payload.len() as u32, 0];
        segment(&header, &[0, time], bx(b"trun", words(&[1, 1, 0])), payload)
    }

    #[test]
    fn webvtt_default_and_explicit_runs_share_a_decode_clock() {
        let settings = bx(b"sttg", b"line:20% position:45% align:start");
        let text = bx(b"payl", "<b>海</b> &amp; sky");
        let a = bx(b"vttc", [settings, text].concat());
        let b = bx(b"vttc", bx(b"payl", b"Second"));
        let size = (a.len() + b.len()) as u32;
        let silent = bx(b"vtte", []);
        let runs = [
            bx(b"trun", words(&[1, 1, 0])),
            bx(
                b"trun",
                words(&[0x01000f00, 1, 1500, size, 0, (-250_i32) as u32]),
            ),
        ];
        let payload = [silent, a, b].concat();
        let bytes = segment(
            &[0x020000, 9],
            &[0x01000000, 0, 10_000],
            runs.concat(),
            &payload,
        );
        let cues = parse(&init(b"wvtt"), &bytes, "wvtt", -8.).unwrap();
        assert_eq!(cues.len(), 2);
        for cue in &cues {
            assert_eq!((cue.start, cue.end), (2.25, 3.75));
        }
        assert_eq!(cues[0].text, "海 & sky");
        assert_eq!(cues[0].styles[0].flags, 1);
        assert_eq!(cues[0].placement.unwrap().y, 0.2);
        assert_eq!(cues[1].text, "Second");
    }

    #[test]
    fn ttml_subsamples_skip_damaged_or_missing_images() {
        let xml =
            br#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling"
            xmlns:m="http://www.smpte-ra.org/schemas/2052-1/2010/smpte-tt" s:extent="2px 2px">
            <head><layout><region xml:id="r" s:origin="0px 1px" s:extent="1px 1px"/></layout></head>
            <body region="r"><div m:backgroundImage="urn:mpeg:14496-30:subs:1"/>
            <div m:backgroundImage="urn:mpeg:14496-30:subs:3"/>
            <div begin="2s" m:backgroundImage="urn:mpeg:14496-30:subs:2"/></body></tt>"#;
        let png = crate::base64::decode(ttml::RED.as_bytes()).unwrap();
        let data = [&xml[..], b"bad", &png].concat();
        for version in [0, 1] {
            let mut subs = words(&[version << 24, 1, 1]);
            subs.extend(3u16.to_be_bytes());
            for n in [xml.len(), 3, png.len()] {
                subs.extend(&(n as u32).to_be_bytes()[if version == 1 { 0 } else { 2 }..]);
                subs.extend([0; 6]);
            }
            let runs = [bx(b"trun", words(&[1, 1, 0])), bx(b"subs", subs)].concat();
            let header = [0x02003a, 9, 1, 2000, data.len() as u32, 0];
            let media = segment(&header, &[0, 1000], runs, &data);
            let cues = parse(&init(b"stpp"), &media, "stpp", 2.).unwrap();
            assert_eq!(cues.len(), 1);
            let cue = &cues[0];
            assert_eq!((cue.start, cue.end), (4., 5.));
            assert_eq!(cue.picture.as_ref().unwrap().png(), Some(png.as_slice()));
        }
    }

    #[test]
    fn malformed_subsample_tables_cannot_change_sample_boundaries() {
        let table = |values: &[u32]| bx(b"subs", words(values));
        let empty = table(&[0, 0]);
        assert_eq!(subsamples(&empty, true), Err(UNSUPPORTED));
        assert_eq!(subsamples(&empty.repeat(2), false), Err(UNSUPPORTED));
        assert_eq!(
            subsamples(&table(&[0x02000000, 0]), false),
            Err(UNSUPPORTED)
        );
        assert_eq!(subsamples(&table(&[0, 0, 1]), false), Err(INVALID));
        for delta in [0, u32::MAX] {
            assert_eq!(subsamples(&table(&[0, 1, delta]), false), Err(INVALID));
        }

        let xml = b"<tt><body/></tt>";
        // Version zero with one resource after the XML. Both sizes must add up.
        for size in [2_u16, 4] {
            let mut subs = words(&[0, 1, 1]);
            subs.extend(2_u16.to_be_bytes());
            for n in [xml.len() as u16, size] {
                subs.extend(n.to_be_bytes());
                subs.extend([0; 6]);
            }
            let runs = [bx(b"trun", words(&[1, 1, 0])), bx(b"subs", subs)].concat();
            let data = [&xml[..], b"bad"].concat();
            let header = [0x02003a, 9, 1, 2000, data.len() as u32, 0];
            let media = segment(&header, &[0, 0], runs, &data);
            assert_eq!(parse(&init(b"stpp"), &media, "stpp", 0.), Err(INVALID));
        }
    }

    #[test]
    fn ttml_uses_media_time_and_clips_to_each_sample() {
        let script = br#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div>
        <p begin="8s" end="10.5s">First</p><p begin="11s">Last</p>
        </div></body></tt>"#;
        let silent = sample(12_000, b"<tt><body/></tt>");
        let media = [sample(10_000, script), silent].concat();
        let cues = parse(&init(b"stpp"), &media, "stpp", 2.).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start, cues[0].end), (12., 12.5));
        assert_eq!((cues[1].start, cues[1].end), (13., 14.));
        assert!(super::super::parse(std::str::from_utf8(script).unwrap()).is_none());
        let image = sample(0, b"<tt><head><image/></head><body/></tt>");
        assert!(parse(&init(b"stpp"), &image, "stpp", 0.).is_err());
    }

    #[test]
    fn invalid_or_protected_fragments_never_return_partial_cues() {
        let init = init(b"wvtt");
        let valid = sample(0, &bx(b"vttc", bx(b"payl", "A")));
        assert_eq!(parse(&init, &valid, "wvtt", 0.).unwrap().len(), 1);
        let blank = bx(b"vttc", bx(b"payl", " "));
        let mixed = [blank, bx(b"vttc", bx(b"payl", "A"))].concat();
        let cues = parse(&init, &sample(0, &mixed), "wvtt", 0.).unwrap();
        assert_eq!(cues.len(), 1);
        for n in 0..valid.len() {
            assert!(parse(&init, &valid[..n], "wvtt", 0.).is_err());
        }
        for n in 0..init.len() {
            assert!(parse(&init[..n], &valid, "wvtt", 0.).is_err());
        }
        for (tag, offset, value) in [
            (b"tfhd", 8, 2),  // wrong track
            (b"tfhd", 4, 1),  // absolute data offset
            (b"tfhd", 16, 0), // zero duration
            (b"trun", 8, u32::MAX),
            (b"trun", 12, 0), // points into metadata
            (b"mdat", 4, u32::MAX),
            (b"payl", 0, u32::from_be_bytes(*b"senc")),
        ] {
            let mut bad = valid.clone();
            let at = locate(&bad, tag) + offset;
            bad[at..at + 4].copy_from_slice(&value.to_be_bytes());
            assert!(parse(&init, &[valid.clone(), bad].concat(), "wvtt", 0.).is_err());
        }
        assert!(parse(&init, &valid, "stpp", 0.).is_err());
        assert!(parse(&init, &valid, "wvtt", f64::NAN).is_err());
        let encrypted = [init, bx(b"pssh", [0; 24])].concat();
        assert!(parse(&encrypted, &valid, "wvtt", 0.).is_err());
    }
}
