//! Clear AVC/HEVC access units in movie-relative fragmented MP4. Skip coded
//! pictures by length and inspect only registered user data in SEI messages.

use crate::order::{rank, sort_by_key};

type Packet = (f64, [u8; 3]);
const MAX_SAMPLES: usize = 16_384;
const MAX_NALS: usize = 65_536;
const MAX_SEI_BYTES: usize = 2 * 1024 * 1024;
const MAX_PACKETS: usize = 32_768;

fn take<'a>(input: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = input.split_at_checked(n)?;
    *input = rest;
    Some(head)
}

fn word(input: &mut &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(take(input, 4)?.try_into().ok()?))
}

fn wide(input: &mut &[u8]) -> Option<u64> {
    Some(u64::from_be_bytes(take(input, 8)?.try_into().ok()?))
}

fn atom<'a>(input: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    let size = word(input)?;
    let name = take(input, 4)?;
    let size = match size {
        1 => usize::try_from(wide(input)?).ok()?.checked_sub(16)?,
        n => (n as usize).checked_sub(8)?,
    };
    let body = take(input, size)?;
    match name {
        b"encv" | b"enca" | b"sinf" | b"tenc" | b"senc" | b"saio" | b"saiz" | b"pssh" | b"uuid" => {
            None
        }
        b"sgpd" | b"sbgp" if body.get(4..8)? == b"seig" => None,
        _ => Some((name, body)),
    }
}

fn unique<'a>(mut data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut found = None;
    let mut boxes = 0;
    while !data.is_empty() {
        boxes += 1;
        if boxes > 4096 {
            return None;
        }
        let (tag, body) = atom(&mut data)?;
        if tag == name && found.replace(body).is_some() {
            return None;
        }
    }
    found
}

// Track ID in tkhd, or timescale in mdhd/mvhd, following the two dates.
fn field(mut data: &[u8]) -> Option<u32> {
    let dates = match word(&mut data)? >> 24 {
        0 => 8,
        1 => 16,
        _ => return None,
    };
    take(&mut data, dates)?;
    let value = word(&mut data)?;
    (value > 0).then_some(value)
}

// One rate-one edit, optionally preceded by an empty edit. The empty
// duration is in movie ticks, while media_time is in the track's ticks.
fn edit(mut trak: &[u8], moov: &[u8], scale: u32) -> Option<f64> {
    let mut offset = None;
    while !trak.is_empty() {
        let (tag, body) = atom(&mut trak)?;
        if tag != b"edts" {
            continue;
        }
        let mut list = unique(body, b"elst")?;
        let version = word(&mut list)?;
        let count = word(&mut list)?;
        if offset.is_some() || !matches!(count, 1 | 2) {
            return None;
        }
        let mut delay = 0.;
        for i in 0..count {
            let (duration, start) = match version {
                0 => (
                    u64::from(word(&mut list)?),
                    i64::from(word(&mut list)? as i32),
                ),
                0x01000000 => (wide(&mut list)?, wide(&mut list)? as i64),
                _ => return None,
            };
            if word(&mut list)? != 0x10000 || duration >= 1 << 53 {
                return None;
            }
            if i + 1 == count && (0..1 << 53).contains(&start) {
                offset = Some(delay - start as f64 / f64::from(scale));
            } else if i + 1 < count && start == -1 {
                delay = duration as f64 / f64::from(field(unique(moov, b"mvhd")?)?);
            } else {
                return None;
            }
        }
        if !list.is_empty() {
            return None;
        }
    }
    Some(offset.unwrap_or_default())
}

#[derive(PartialEq)]
struct Track {
    id: u32,
    scale: u32,
    shift: f64,
    hevc: bool,
    length: usize,
    defaults: Vec<(u32, u32, u32)>,
}

fn video(moov: &[u8]) -> Option<Track> {
    if moov.len() > 2 * 1024 * 1024 {
        return None;
    }
    let mut video = None;
    let mut input = moov;
    let mut ids = Vec::new();
    while !input.is_empty() {
        let (tag, trak) = atom(&mut input)?;
        if tag != b"trak" {
            continue;
        }
        let id = field(unique(trak, b"tkhd")?)?;
        if ids.len() >= 16 || ids.contains(&id) {
            return None;
        }
        ids.push(id);
        let media = unique(trak, b"mdia")?;
        let table = unique(unique(media, b"minf")?, b"stbl")?;
        let mut descriptions = unique(table, b"stsd")?;
        if word(&mut descriptions)? != 0 || word(&mut descriptions)? != 1 {
            return None;
        }
        let (kind, entry) = atom(&mut descriptions)?;
        if !descriptions.is_empty() || entry.get(..8)? != 1u64.to_be_bytes() {
            return None;
        }
        if unique(media, b"hdlr")?.get(8..12)? != b"vide" {
            continue;
        }
        if video.is_some() {
            return None;
        }
        let scale = field(unique(media, b"mdhd")?)?;
        let children = entry.get(78..)?;
        let (hevc, config, index) = match kind {
            b"avc1" | b"avc3" => (false, unique(children, b"avcC")?, 4),
            b"hvc1" | b"hev1" => (true, unique(children, b"hvcC")?, 21),
            _ => return None,
        };
        let length = usize::from(config.get(index)? & 3) + 1;
        if config.first()? != &1 || length == 3 {
            return None;
        }
        video = Some(Track {
            id,
            scale,
            shift: edit(trak, moov, scale)?,
            hevc,
            length,
            defaults: Vec::new(),
        });
    }
    let mut video = video?;
    let mut defaults = unique(moov, b"mvex")?;
    while !defaults.is_empty() {
        let (tag, mut body) = atom(&mut defaults)?;
        if tag != b"trex" {
            continue;
        }
        if body.len() != 24 || word(&mut body)? != 0 {
            return None;
        }
        let id = word(&mut body)?;
        if !ids.contains(&id) || video.defaults.iter().any(|d| d.0 == id) || word(&mut body)? != 1 {
            return None;
        }
        video
            .defaults
            .push((id, word(&mut body)?, word(&mut body)?));
    }
    (video.defaults.len() == ids.len()).then_some(video)
}

#[derive(Default)]
struct Scan {
    packets: Vec<Packet>,
    samples: usize,
    nals: usize,
    sei_bytes: usize,
    rbsp: Vec<u8>,
}

fn extended(data: &mut &[u8]) -> Option<usize> {
    let mut value = 0;
    loop {
        let (&n, rest) = data.split_first()?;
        *data = rest;
        value += usize::from(n);
        if n != 255 {
            return Some(value);
        }
    }
}

// ATSC A/53 Part 4. The same cc_data() follows an MPEG-2 user data
// header and the registered user data in an AVC or HEVC SEI message.
fn triplets(packets: &mut Vec<Packet>, cc: &mut &[u8], time: f64) -> Option<()> {
    let flags = take(cc, 2)?[0];
    let units = take(cc, usize::from(flags & 31) * 3)?;
    if flags & 0x40 == 0 || cc.first()? != &0xff {
        return Some(());
    }
    for &[header, a, b] in units.as_chunks::<3>().0 {
        if header & 0xfc == 0xfc {
            if packets.len() >= MAX_PACKETS {
                return None;
            }
            packets.push((time, [header & 3, a, b]));
        }
    }

    Some(())
}

pub(super) fn picture(codec: &str, config: &[u8], bytes: &[u8], time: f64) -> Vec<Packet> {
    let mut scan = Scan::default();
    let hevc = match codec {
        "h264" | "avc1" | "avc3" => false,
        "hevc" | "hvc1" | "hev1" => true,
        "a53_608" => {
            // Some readers have already unpacked cdat into A/53 triplets.
            let (units, rest) = bytes.as_chunks::<3>();
            if !rest.is_empty() || units.len() > MAX_PACKETS {
                return Vec::new();
            }
            return units
                .iter()
                .enumerate()
                .filter(|(_, unit)| unit[0] == 0xfc)
                .map(|(i, &[_, a, b])| (time + i as f64 * 1001. / 30_000., [0, a, b]))
                .collect();
        }
        "eia_608" | "c608" => {
            // QuickTime stores one pair per NTSC frame. The sample can last
            // longer than its pairs, with silence at the end.
            let Some(data) = unique(bytes, b"cdat") else {
                return Vec::new();
            };
            let (pairs, rest) = data.as_chunks::<2>();
            if !rest.is_empty() || pairs.len() > MAX_PACKETS {
                return Vec::new();
            }
            return pairs
                .iter()
                .enumerate()
                .map(|(i, &[a, b])| (time + i as f64 * 1001. / 30_000., [0, a, b]))
                .collect();
        }
        "mpeg2video" => {
            const TAG: &[u8] = b"\0\0\x01\xb2GA94\x03";
            if let Some(at) = bytes.windows(TAG.len()).position(|w| w == TAG) {
                let mut cc = &bytes[at + TAG.len()..];
                triplets(&mut scan.packets, &mut cc, time);
            }
            return scan.packets;
        }
        _ => return Vec::new(),
    };
    let length = if config.first() == Some(&1) {
        let Some(n) = config.get(if hevc { 21 } else { 4 }) else {
            return Vec::new();
        };
        usize::from(n & 3) + 1
    } else {
        0
    };
    if scan.sample(bytes, time, hevc, length).is_none() {
        scan.packets.clear();
    }
    scan.packets
}

impl Scan {
    fn sei(&mut self, bytes: &[u8], time: f64) -> Option<()> {
        self.sei_bytes = self.sei_bytes.checked_add(bytes.len())?;
        if self.sei_bytes > MAX_SEI_BYTES {
            return None;
        }
        self.rbsp.clear();
        let mut zeros = 0;
        for (i, &b) in bytes.iter().enumerate() {
            if zeros == 2 && b == 3 {
                if *bytes.get(i + 1)? > 3 {
                    return None;
                }
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            self.rbsp.push(b);
        }
        let mut data = self.rbsp.strip_suffix(&[0x80])?;
        while !data.is_empty() {
            let kind = extended(&mut data)?;
            let n = extended(&mut data)?;
            let payload = take(&mut data, n)?;
            // ITU-T T.35 registered user data, ATSC provider, cc_data().
            if kind != 4 {
                continue;
            }
            let Some(mut cc) = payload.strip_prefix(b"\xb5\x00\x31GA94\x03") else {
                continue;
            };
            triplets(&mut self.packets, &mut cc, time)?;
        }
        Some(())
    }

    // A zero length width denotes an Annex B access unit. MP4 always uses
    // the length width declared by avcC/hvcC, never a payload heuristic.
    fn sample(&mut self, mut bytes: &[u8], time: f64, hevc: bool, length: usize) -> Option<()> {
        if length == 0 {
            let first = bytes.iter().position(|&b| b != 0)?;
            if first < 2 || bytes[first] != 1 {
                return None;
            }
            bytes = &bytes[first + 1..];
        }
        while !bytes.is_empty() {
            self.nals += 1;
            if self.nals > MAX_NALS {
                return None;
            }
            let nal = if length == 0 {
                let end = bytes.windows(3).position(|w| w == [0, 0, 1]);
                let n = end.unwrap_or(bytes.len());
                let mut nal = take(&mut bytes, n)?;
                if end.is_some() {
                    take(&mut bytes, 3)?;
                }
                while let Some(rest) = nal.strip_suffix(&[0]) {
                    nal = rest;
                }
                nal
            } else {
                let mut size = [0; 4];
                size.get_mut(4usize.checked_sub(length)?..)?
                    .copy_from_slice(take(&mut bytes, length)?);
                take(&mut bytes, u32::from_be_bytes(size) as usize)?
            };
            let header = *nal.first()?;
            if header & 0x80 != 0 {
                return None;
            }
            if hevc {
                if nal.get(1)? & 7 == 0 {
                    return None;
                }
                if matches!(header >> 1, 39 | 40) {
                    self.sei(&nal[2..], time)?;
                }
            } else if header & 31 == 6 {
                self.sei(&nal[1..], time)?;
            }
        }
        Some(())
    }
}

fn inherited(input: &mut &[u8], present: bool, fallback: u32) -> Option<u32> {
    if present { word(input) } else { Some(fallback) }
}

impl Track {
    // Validate all sample extents, including audio, so a forged offset cannot
    // reinterpret a sibling track as video. Only video payloads are inspected.
    fn fragment(&self, mut moof: &[u8], data: &[u8], offset: usize, scan: &mut Scan) -> Option<()> {
        let mut tracks = Vec::new();
        let mut ranges = Vec::new();
        let mut relative = true;
        while !moof.is_empty() {
            let (tag, mut traf) = atom(&mut moof)?;
            if tag != b"traf" {
                continue;
            }
            let mut tfhd = unique(traf, b"tfhd")?;
            let flags = word(&mut tfhd)?;
            let id = word(&mut tfhd)?;
            let &(_, duration, size) = self.defaults.iter().find(|d| d.0 == id)?;
            if tracks.contains(&id)
                || flags & !0x02003a != 0
                || (flags & 2 != 0 && word(&mut tfhd)? != 1)
            {
                return None;
            }
            tracks.push(id);
            relative &= flags & 0x020000 != 0;
            let duration = inherited(&mut tfhd, flags & 8 != 0, duration)?;
            let size = inherited(&mut tfhd, flags & 16 != 0, size)?;
            if flags & 32 != 0 {
                word(&mut tfhd)?;
            }
            let mut tfdt = unique(traf, b"tfdt")?;
            let mut dts = match word(&mut tfdt)? {
                0 => i64::from(word(&mut tfdt)?),
                0x01000000 => i64::try_from(wide(&mut tfdt)?).ok()?,
                _ => return None,
            };
            if !tfhd.is_empty() || !tfdt.is_empty() {
                return None;
            }
            let mut next = None;
            while !traf.is_empty() {
                let (tag, mut run) = atom(&mut traf)?;
                if tag != b"trun" {
                    continue;
                }
                let flags = word(&mut run)?;
                let count = word(&mut run)? as usize;
                if flags & !0x01000f05 != 0
                    || flags & 0x404 == 0x404
                    || count == 0
                    || count > MAX_SAMPLES - scan.samples
                {
                    return None;
                }
                scan.samples += count;
                let start = if flags & 1 != 0 {
                    usize::try_from(word(&mut run)? as i32)
                        .ok()?
                        .checked_sub(offset)?
                } else {
                    next?
                };
                let mut position = start;
                if flags & 4 != 0 {
                    word(&mut run)?;
                }
                for _ in 0..count {
                    let duration = inherited(&mut run, flags & 0x100 != 0, duration)?;
                    let size = inherited(&mut run, flags & 0x200 != 0, size)? as usize;
                    if duration == 0 || size == 0 {
                        return None;
                    }
                    if flags & 0x400 != 0 {
                        word(&mut run)?;
                    }
                    let delta = inherited(&mut run, flags & 0x800 != 0, 0)?;
                    let delta = if flags >> 24 == 1 {
                        i64::from(delta as i32)
                    } else {
                        i64::from(delta)
                    };
                    let pts = dts.checked_add(delta)?;
                    dts = dts.checked_add(i64::from(duration))?;
                    let end = position.checked_add(size)?;
                    if pts >= 1 << 53 || dts >= 1 << 53 || end > data.len() {
                        return None;
                    }
                    if id == self.id {
                        let time = pts as f64 / f64::from(self.scale) + self.shift;
                        scan.sample(&data[position..end], time, self.hevc, self.length)?;
                    }
                    position = end;
                }
                if !run.is_empty() {
                    return None;
                }
                ranges.push((start, position));
                next = Some(position);
            }
            next?;
        }
        if !tracks.contains(&self.id) || (!relative && tracks.len() != 1) {
            return None;
        }
        // An empty run may share its start with the one that follows.
        sort_by_key(&mut ranges, |&(start, end)| {
            (start as u64) << 1 | u64::from(end > start)
        });
        ranges
            .windows(2)
            .all(|pair| pair[0].1 <= pair[1].0)
            .then_some(())
    }
}

/// One initialization record. A failed replacement always clears the old one.
#[derive(Default)]
pub(super) struct Reader(Option<Track>);

impl Reader {
    pub(super) fn init(&mut self, data: &[u8]) -> bool {
        self.0 = unique(data, b"moov").and_then(video);
        self.0.is_some()
    }

    pub(super) fn read(&self, data: &[u8]) -> Option<Vec<Packet>> {
        let track = self.0.as_ref()?;
        let mut rest = data;
        let mut pending = None;
        let mut scan = Scan::default();
        let mut init = false;
        let mut boxes = 0;
        while !rest.is_empty() {
            boxes += 1;
            if boxes > 4096 {
                return None;
            }
            let start = data.len() - rest.len();
            let (tag, body) = atom(&mut rest)?;
            match tag {
                b"moov" => {
                    if init || pending.is_some() || scan.samples != 0 || &video(body)? != track {
                        return None;
                    }
                    init = true;
                }
                b"moof" => {
                    if body.len() > 2 * 1024 * 1024 || pending.replace((start, body)).is_some() {
                        return None;
                    }
                }
                b"mdat" => {
                    let (base, moof) = pending.take()?;
                    let offset = data.len() - rest.len() - body.len() - base;
                    track.fragment(moof, body, offset, &mut scan)?;
                }
                _ => {}
            }
        }
        if pending.is_some() || scan.samples == 0 {
            return None;
        }
        sort_by_key(&mut scan.packets, |packet| rank(packet.0));
        Some(scan.packets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cc(units: &[[u8; 3]]) -> Vec<u8> {
        let mut bytes = vec![4, (11 + units.len() * 3) as u8];
        bytes.extend(b"\xb5\x00\x31GA94\x03");
        bytes.extend([0x40 | units.len() as u8, 0xff]);
        bytes.extend(units.as_flattened());
        bytes.extend([0xff, 0x80]);
        bytes
    }

    #[test]
    fn a_bad_picture_or_full_queue_does_not_replace_previous_captions() {
        let mut full = vec![(3., [0, 0x94, 0x29]); MAX_PACKETS];
        let mut next = &b"\x41\xff\xfc\x94\x2c\xff"[..];
        assert!(triplets(&mut full, &mut next, 4.).is_none());
        assert_eq!(full.len(), MAX_PACKETS);
        for codec in ["hvc1", "avc1", "vp9"] {
            assert!(picture(codec, &[1], b"\0\0\x01\x06", 1.).is_empty());
        }
    }

    #[test]
    fn mpeg2_uses_the_same_closed_caption_units_as_avc() {
        let data = b"\0\0\x01\xb2GA94\x03\x41\xff\xfc\x94\x29\xff";
        assert_eq!(
            picture("mpeg2video", &[], data, 3.),
            [(3., [0, 0x94, 0x29])]
        );
        assert!(picture("mpeg2video", &[], &data[..data.len() - 1], 3.).is_empty());
    }

    #[test]
    fn annex_b_removes_prevention_bytes_and_filters_invalid_units_without_stripping_parity() {
        let mut sample = vec![0, 0, 0, 1, 6];
        // An unrelated, extended type precedes the ATSC message. Its size
        // counts the three RBSP bytes, excluding the escape byte.
        sample.extend([255, 7, 3, 0, 0, 3, 1]);
        sample.extend(cc(&[
            [0xfc, 0x94, 0x2f],
            [0xfa, 1, 2],
            [0x04, 3, 4],
            [0xfd, 5, 6],
            [0xff, 0x83, 0x21],
            [0xfe, 0xc1, 0x42],
        ]));
        sample.extend([0, 0, 1, 0x65]);
        sample.extend(cc(&[[0xfc, 100, 101]])); // picture data is opaque
        let mut scan = Scan::default();
        scan.sample(&sample, 1.5, false, 0).unwrap();
        assert_eq!(
            scan.packets,
            [
                (1.5, [0, 0x94, 0x2f]),
                (1.5, [1, 5, 6]),
                (1.5, [3, 0x83, 0x21]),
                (1.5, [2, 0xc1, 0x42]),
            ]
        );
    }

    #[test]
    fn requires_registered_provider_process_flag_and_end_marker() {
        for i in [2, 4, 5, 9, 10, 15] {
            let mut nal = cc(&[[0xfc, 0x94, 0x2f]]);
            nal[i] = 0;
            let mut scan = Scan::default();
            scan.sei(&nal, 0.).unwrap();
            assert!(scan.packets.is_empty());
        }
        let mut scan = Scan::default();
        assert!(scan.sei(&[4, 255, 0x80], 0.).is_none());
        assert!(scan.sei(&[4, 3, 0, 0, 3, 7, 0x80], 0.).is_none());
        assert!(scan.sample(&[8, 6, 1], 0., false, 1).is_none());
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    fn bx(tag: &[u8; 4], data: Vec<u8>) -> Vec<u8> {
        [words(&[data.len() as u32 + 8]), tag.to_vec(), data].concat()
    }

    fn fixture(hevc: bool) -> (Vec<u8>, Vec<u8>) {
        let mut payload = Vec::new();
        for n in 1..=3 {
            let mut nal = if hevc {
                vec![if n == 1 { 78 } else { 80 }, 1]
            } else {
                vec![6]
            };
            nal.extend(cc(&[[0xfc, n, 0xab]]));
            let size = (nal.len() as u32).to_be_bytes();
            payload.extend(&size[if hevc { 2 } else { 0 }..]);
            payload.extend(nal);
        }
        let mut entry = vec![0; 78];
        entry[7] = 1;
        if hevc {
            let mut config = vec![0; 23];
            config[0] = 1;
            config[21] = 1;
            entry.extend(bx(b"hvcC", config));
        } else {
            entry.extend(bx(b"avcC", vec![1, 100, 0, 31, 255, 0xe0, 0]));
        }
        let mut stsd = words(&[0, 1]);
        stsd.extend(bx(if hevc { b"hev1" } else { b"avc1" }, entry));
        let mut mdia = bx(b"mdhd", words(&[0, 0, 0, 100, 0, 0]));
        mdia.extend(bx(
            b"hdlr",
            words(&[0, 0, u32::from_be_bytes(*b"vide"), 0, 0, 0]),
        ));
        mdia.extend(bx(b"minf", bx(b"stbl", bx(b"stsd", stsd))));
        let mut trak = bx(b"tkhd", words(&[0, 0, 0, 7]));
        let edits = words(&[0, 2, 250, u32::MAX, 65536, 0, 50, 65536]);
        trak.extend(bx(b"edts", bx(b"elst", edits)));
        trak.extend(bx(b"mdia", mdia));
        let mut moov = bx(b"mvhd", words(&[0, 0, 0, 1000]));
        moov.extend(bx(b"trak", trak));
        moov.extend(bx(b"mvex", bx(b"trex", words(&[0, 7, 1, 100, 0, 0]))));

        let mut traf = bx(b"tfhd", words(&[0x20010, 7, payload.len() as u32 / 3]));
        traf.extend(bx(b"tfdt", words(&[0x01000000, 0, 200])));
        let early = (-100i32) as u32;
        traf.extend(bx(b"trun", words(&[0x01000801, 3, 0, 100, early, early])));
        let mut media = bx(b"moof", bx(b"traf", traf));
        let offset = (media.len() as u32 + 8).to_be_bytes();
        set(&mut media, b"trun", 12, &offset);
        media.extend(bx(b"mdat", payload));
        (bx(b"moov", moov), media)
    }

    fn set(data: &mut [u8], tag: &[u8; 4], delta: usize, bytes: &[u8]) {
        let at = data.windows(4).position(|w| w == tag).unwrap() + delta;
        data[at..at + bytes.len()].copy_from_slice(bytes);
    }

    #[test]
    fn edited_avc_and_hevc_prefix_and_suffix_sei_follow_stable_presentation_order() {
        for hevc in [false, true] {
            let (init, media) = fixture(hevc);
            let mut reader = Reader::default();
            let expected = [
                (1.75, [0, 2, 0xab]),
                (2.75, [0, 1, 0xab]),
                (2.75, [0, 3, 0xab]),
            ];
            assert!(reader.init(&init));
            assert_eq!(reader.read(&media).unwrap(), expected);
            let combined = [init, media].concat();
            assert!(reader.init(&combined));
            assert_eq!(reader.read(&combined).unwrap(), expected);
        }
    }

    #[test]
    fn rejects_bad_offsets_encryption_overflow_and_partial_results() {
        let (mut init, media) = fixture(false);
        let mut reader = Reader::default();
        assert!(reader.init(&init));
        for (tag, delta, value) in [
            (b"tfhd", 4, 1),
            (b"tfhd", 12, 0),
            (b"tfdt", 8, u32::MAX),
            (b"trun", 8, u32::MAX),
            (b"trun", 12, 1),
            (b"trun", 12, u32::MAX),
            (b"mdat", 4, u32::MAX),
            (b"tfdt", 0, u32::from_be_bytes(*b"senc")),
        ] {
            let mut bad = media.clone();
            set(&mut bad, tag, delta, &value.to_be_bytes());
            assert!(reader.read(&[media.as_slice(), &bad].concat()).is_none());
        }
        for n in 0..media.len() {
            assert!(reader.read(&media[..n]).is_none());
        }
        set(&mut init, b"avc1", 0, b"encv");
        assert!(!reader.init(&init));
        assert!(reader.read(&media).is_none());
    }
}
