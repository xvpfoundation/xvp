//! Smooth Streaming, read as DASH. Its manifest lists the same renditions and
//! fragments, so it becomes an MPD that the DASH reader already understands.
//! The server sends no initialization segments and its fragments carry no
//! decode time, so both are added here. Protected streams are refused.

use super::shape::CHANNEL_COUNT;
use super::{MAX_MANIFEST_BYTES, Result};
use crate::{base64, transmux::Writer};
use roxmltree::{Document, Node, ParsingOptions};
use std::fmt::Write as _;

/// Marks a fragment that needs [`fragment`], and gives its time in ticks. It
/// follows the address as a URL fragment, which is never sent to a server.
const MARK: &str = "#smooth=";
/// Why a manifest is refused whose media only a key system opens.
pub(crate) const PROTECTED: &str = "Protected Smooth Streaming is not supported.";
/// An address that holds its own bytes.
const DATA: &str = "data:video/mp4;base64,";
const TICKS: u64 = 10_000_000;
const MATRIX: [u32; 9] = [1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30];

/// Decode a manifest that may be UTF-16, and turn a Smooth Streaming one into
/// an MPD. Any other text is returned as it is.
pub fn manifest(bytes: Vec<u8>) -> Result<String> {
    let units = |swap: fn([u8; 2]) -> u16| {
        String::from_utf16(
            &bytes[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| swap([pair[0], pair[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| "Invalid UTF-16 manifest.")
    };
    let text = match bytes.get(..2) {
        Some([0xff, 0xfe]) => units(u16::from_le_bytes)?,
        Some([0xfe, 0xff]) => units(u16::from_be_bytes)?,
        _ => String::from_utf8(bytes).map_err(|_| "Invalid UTF-8 manifest.")?,
    };
    // Only the start decides, so that a long HLS playlist is not searched.
    let head = text.get(..text.len().min(4096)).unwrap_or(&text);
    if head.contains("<SmoothStreamingMedia") {
        translate(&text)
    } else {
        Ok(text)
    }
}

/// The bytes that an address carries itself.
pub fn embedded(path: &str) -> Option<Vec<u8>> {
    base64::decode(path.strip_prefix(DATA)?.as_bytes())
}

fn field<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name().eq_ignore_ascii_case(name))
        .map(|a| a.value().trim())
}

fn number(node: Node<'_, '_>, name: &str) -> Result<Option<u64>> {
    field(node, name)
        .map(|value| {
            value
                .parse()
                .map_err(|_| "Invalid Smooth Streaming number.")
        })
        .transpose()
}

fn elements<'a, 'b>(node: Node<'a, 'b>, name: &'static str) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(name))
}

/// An XML duration, down to the nanosecond.
fn duration(ticks: u64, scale: u64) -> String {
    let rest = u128::from(ticks % scale) * 1_000_000_000 / u128::from(scale);
    format!("PT{}.{rest:09}S", ticks / scale)
}

/// Add an XML attribute with its value escaped.
fn set(out: &mut String, name: &str, value: &str) {
    let value = value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;");
    let _ = write!(out, " {name}=\"{value}\"");
}

/// A codec string and the sample entry that describes it to a decoder.
struct Codec {
    name: String,
    entry: Vec<u8>,
}

fn translate(text: &str) -> Result<String> {
    let options = ParsingOptions {
        nodes_limit: 100_000,
        ..Default::default()
    };
    let doc = Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)
        .map_err(|_| "Malformed Smooth Streaming manifest.")?;
    let root = doc.root_element();
    if elements(root, "Protection").next().is_some() {
        return Err(PROTECTED);
    }
    let live = field(root, "IsLive").is_some_and(|value| value.eq_ignore_ascii_case("true"));
    let scale = number(root, "TimeScale")?
        .filter(|n| *n > 0)
        .unwrap_or(TICKS);
    let mut out = String::from("<MPD");
    if live {
        set(&mut out, "type", "dynamic");
        set(&mut out, "minimumUpdatePeriod", "PT2S");
        // Zero means that everything since the start stays available, and so does no
        // depth in DASH.
        if let Some(depth) = number(root, "DVRWindowLength")?.filter(|n| *n > 0) {
            set(&mut out, "timeShiftBufferDepth", &duration(depth, scale));
        }
    } else {
        let total = number(root, "Duration")?.ok_or("Missing Smooth Streaming duration.")?;
        let total = duration(total, scale);
        set(&mut out, "mediaPresentationDuration", &total);
    }
    out += "><Period start=\"PT0S\">";
    for stream in elements(root, "StreamIndex") {
        let scale = number(stream, "TimeScale")?
            .filter(|n| *n > 0)
            .unwrap_or(scale);
        adaptation(&mut out, stream, u32::try_from(scale).unwrap_or(1))?;
    }
    out += "</Period></MPD>";
    if out.len() > MAX_MANIFEST_BYTES {
        return Err("Smooth Streaming manifest too large.");
    }
    Ok(out)
}

fn adaptation(out: &mut String, stream: Node<'_, '_>, scale: u32) -> Result<()> {
    let kind = field(stream, "Type").unwrap_or("").to_ascii_lowercase();
    let Some(address) = field(stream, "Url").filter(|url| !url.contains('$')) else {
        return Ok(());
    };
    let mut levels = String::new();
    for level in elements(stream, "QualityLevel") {
        let Some(codec) = codec(&kind, stream, level)? else {
            continue;
        };
        let init = initialization(&kind, scale, stream, level, &codec.entry)?;
        let init = format!("{DATA}{}", base64::encode(&init));
        let bitrate = number(level, "Bitrate")?.unwrap_or(0);
        levels += "<Representation";
        set(&mut levels, "id", &custom(level));
        set(&mut levels, "bandwidth", &bitrate.to_string());
        set(&mut levels, "codecs", &codec.name);
        if kind == "video" {
            for (name, value) in ["width", "height"].iter().zip(size(stream, level)?) {
                set(&mut levels, name, &value.to_string());
            }
        }
        levels += ">";
        if let Some(channels) = number(level, "Channels")? {
            levels += "<AudioChannelConfiguration";
            set(&mut levels, "schemeIdUri", CHANNEL_COUNT);
            set(&mut levels, "value", &channels.to_string());
            levels += "/>";
        }
        levels += "<SegmentTemplate";
        set(&mut levels, "initialization", &init);
        levels += "/></Representation>";
    }
    if levels.is_empty() {
        return Ok(());
    }
    let mime = if kind == "text" { "application" } else { &kind };
    *out += "<AdaptationSet";
    set(out, "mimeType", &format!("{mime}/mp4"));
    set(out, "contentType", &kind);
    if let Some(language) = field(stream, "Language") {
        set(out, "lang", language);
    }
    *out += "><SegmentTemplate";
    let media = address
        .replace("{bitrate}", "$Bandwidth$")
        .replace("{Bitrate}", "$Bandwidth$")
        .replace("{start time}", "$Time$")
        .replace("{start_time}", "$Time$")
        .replace("{CustomAttributes}", "$RepresentationID$");
    set(out, "media", &format!("{media}{MARK}$Time$"));
    set(out, "timescale", &scale.to_string());
    *out += "><SegmentTimeline>";
    let mut chunks = elements(stream, "c").peekable();
    let mut time = 0;
    while let Some(chunk) = chunks.next() {
        time = number(chunk, "t")?.unwrap_or(time);
        // A chunk may leave its duration to the start of the next one.
        let next = chunks
            .peek()
            .map(|c| number(*c, "t"))
            .transpose()?
            .flatten();
        let duration = number(chunk, "d")?
            .or_else(|| next.and_then(|next| next.checked_sub(time)))
            .filter(|d| *d > 0)
            .ok_or("Missing Smooth Streaming chunk duration.")?;
        // Unlike in DASH, the count includes the first chunk.
        let count = number(chunk, "r")?.unwrap_or(1).max(1);
        *out += "<S";
        set(out, "t", &time.to_string());
        set(out, "d", &duration.to_string());
        if count > 1 {
            set(out, "r", &(count - 1).to_string());
        }
        *out += "/>";
        time = duration
            .checked_mul(count)
            .and_then(|span| time.checked_add(span))
            .ok_or("Invalid Smooth Streaming timeline.")?;
        if out.len() > MAX_MANIFEST_BYTES {
            return Err("Smooth Streaming manifest too large.");
        }
    }
    *out += "</SegmentTimeline></SegmentTemplate>";
    *out += &levels;
    *out += "</AdaptationSet>";
    Ok(())
}

/// Name and value pairs that a server uses to tell equal bitrates apart.
fn custom(level: Node<'_, '_>) -> String {
    elements(level, "CustomAttributes")
        .flat_map(|node| elements(node, "Attribute").collect::<Vec<_>>())
        .filter_map(|node| {
            Some(format!(
                "{}={}",
                field(node, "Name")?,
                field(node, "Value")?
            ))
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn size(stream: Node<'_, '_>, level: Node<'_, '_>) -> Result<[u16; 2]> {
    let pick = |names: [&str; 2]| -> Result<u16> {
        for (node, name) in [(level, names[0]), (level, names[1]), (stream, names[0])] {
            if let Some(value) = number(node, name)? {
                return u16::try_from(value).map_err(|_| "Invalid Smooth Streaming picture size.");
            }
        }
        Ok(0)
    };
    Ok([pick(["MaxWidth", "Width"])?, pick(["MaxHeight", "Height"])?])
}

fn hex(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if !text.len().is_multiple_of(2) || text.len() > 4096 {
        return None;
    }
    text.as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

/// Split parameter sets that follow start codes.
fn units(data: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let mut start = None;
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i..i + 3] == [0, 0, 1] {
            if let Some(start) = start {
                units.push(&data[start..i]);
            }
            start = Some(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    units.extend(start.map(|start| &data[start..]));
    for unit in &mut units {
        while let [rest @ .., 0] = unit {
            *unit = rest;
        }
    }
    units.retain(|unit| !unit.is_empty() && unit.len() <= usize::from(u16::MAX));
    units
}

fn codec(kind: &str, stream: Node<'_, '_>, level: Node<'_, '_>) -> Result<Option<Codec>> {
    let name = field(level, "FourCC")
        .or_else(|| field(stream, "FourCC"))
        .unwrap_or("")
        .to_ascii_uppercase();
    let private = hex(field(level, "CodecPrivateData").unwrap_or(""))
        .ok_or("Invalid Smooth Streaming codec data.")?;
    let tag = number(level, "AudioTag")?;
    Ok(match (kind, name.as_str()) {
        ("video", "H264" | "AVC1" | "X264" | "DAVC") => avc(stream, level, &private)?,
        ("video", "HVC1" | "HEV1" | "HEVC" | "H265") => hevc(stream, level, &private)?,
        ("audio", "AACL" | "AACH" | "AACP" | "MP4A") => aac(level, name == "AACH", private)?,
        ("audio", "") if tag == Some(255) => aac(level, false, private)?,
        ("text", "TTML" | "DFXP") => Some(ttml()),
        // Windows Media codecs have no decoder in Media Source.
        _ => None,
    })
}

fn visual(tag: &[u8; 4], size: [u16; 2], config: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Writer::default();
    let entry = out.begin(tag);
    out.words(&[0, 1, 0, 0, 0, 0]);
    out.words(&[u32::from(size[0]) << 16 | u32::from(size[1])]);
    out.words(&[72 << 16, 72 << 16, 0]);
    out.bytes(&1_u16.to_be_bytes());
    out.bytes(&[0; 32]);
    out.words(&[0x0018_ffff]);
    let start = out.begin(config);
    out.bytes(data);
    out.end(start);
    out.end(entry);
    out.finish()
}

fn avc(stream: Node<'_, '_>, level: Node<'_, '_>, private: &[u8]) -> Result<Option<Codec>> {
    let units = units(private);
    let of = |kind: u8| units.iter().filter(move |unit| unit[0] & 31 == kind);
    let (Some(first), true) = (of(7).next().filter(|sps| sps.len() > 3), of(8).count() > 0) else {
        return Ok(None);
    };
    let length = number(level, "NALUnitLengthField")?.unwrap_or(4);
    if !matches!(length, 1 | 2 | 4) || of(7).count() > 31 || of(8).count() > 255 {
        return Err("Invalid Smooth Streaming codec data.");
    }
    let mut config = vec![1, first[1], first[2], first[3], 0xfc | (length as u8 - 1)];
    for (kind, mask) in [(7, 0xe0), (8, 0)] {
        config.push(mask | of(kind).count() as u8);
        for unit in of(kind) {
            config.extend((unit.len() as u16).to_be_bytes());
            config.extend_from_slice(unit);
        }
    }
    Ok(Some(Codec {
        name: format!("avc1.{:02X}{:02X}{:02X}", first[1], first[2], first[3]),
        entry: visual(b"avc1", size(stream, level)?, b"avcC", &config),
    }))
}

fn hevc(stream: Node<'_, '_>, level: Node<'_, '_>, private: &[u8]) -> Result<Option<Codec>> {
    let units = units(private);
    let kind = |unit: &&[u8]| unit[0] >> 1 & 63;
    // The profile fields follow the two header bytes and one more.
    let Some(profile) = units
        .iter()
        .find(|unit| kind(unit) == 33)
        .map(|unit| unescape(unit))
        .and_then(|sps| <[u8; 12]>::try_from(sps.get(3..15)?).ok())
    else {
        return Ok(None);
    };
    let number_of = profile[0] & 31;
    let depth = u8::from(number_of == 2) * 2;
    let mut config = vec![1];
    config.extend_from_slice(&profile);
    config.extend_from_slice(&[0xf0, 0, 0xfc, 0xfd, 0xf8 | depth, 0xf8 | depth, 0, 0, 0x0f]);
    let sets = [32, 33, 34].map(|wanted| (wanted, units.iter().filter(move |u| kind(u) == wanted)));
    config.push(sets.len() as u8);
    for (wanted, units) in sets {
        config.push(0x80 | wanted);
        config.extend((units.clone().count() as u16).to_be_bytes());
        for unit in units {
            config.extend((unit.len() as u16).to_be_bytes());
            config.extend_from_slice(unit);
        }
    }
    let flags = u32::from_be_bytes([profile[1], profile[2], profile[3], profile[4]]);
    let mut name = format!(
        "hvc1.{number_of}.{:X}.{}{}",
        flags.reverse_bits(),
        if profile[0] & 32 == 0 { 'L' } else { 'H' },
        profile[11]
    );
    let last = profile[5..11].iter().rposition(|byte| *byte != 0);
    for byte in &profile[5..last.map_or(5, |last| last + 6)] {
        let _ = write!(name, ".{byte:X}");
    }
    Ok(Some(Codec {
        name,
        entry: visual(b"hvc1", size(stream, level)?, b"hvcC", &config),
    }))
}

/// Drop the byte that keeps a start code from appearing inside a unit.
fn unescape(unit: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(unit.len());
    let mut zeros = 0;
    for &byte in unit {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

fn aac(level: Node<'_, '_>, high_efficiency: bool, private: Vec<u8>) -> Result<Option<Codec>> {
    const RATES: [u64; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let rate = number(level, "SamplingRate")?.unwrap_or(44_100);
    let channels = number(level, "Channels")?.unwrap_or(2);
    let index = |rate| RATES.iter().position(|r| *r == rate);
    let mut config = private;
    if config.len() < 2 {
        let Some(index) = index(rate).filter(|_| (1..=7).contains(&channels)) else {
            return Ok(None);
        };
        let bits = 2 << 11 | (index as u16) << 7 | (channels as u16) << 3;
        config = bits.to_be_bytes().to_vec();
    }
    if config.len() > 64 {
        return Err("Invalid Smooth Streaming codec data.");
    }
    let object = if high_efficiency { 5 } else { config[0] >> 3 };
    let mut out = Writer::default();
    let entry = out.begin(b"mp4a");
    out.words(&[0, 1, 0, 0, (channels as u32 & 0xff) << 16 | 16, 0]);
    out.words(&[(rate.min(65_535) as u32) << 16]);
    let esds = out.begin(b"esds");
    let size = config.len() as u8;
    out.words(&[0]);
    out.bytes(&[3, 23 + size, 0, 1, 0, 4, 15 + size, 0x40, 0x15]);
    out.bytes(&[0; 11]);
    out.bytes(&[5, size]);
    out.bytes(&config);
    out.bytes(&[6, 1, 2]);
    out.end(esds);
    out.end(entry);
    Ok(Some(Codec {
        name: format!("mp4a.40.{}", object.max(1)),
        entry: out.finish(),
    }))
}

fn ttml() -> Codec {
    let mut out = Writer::default();
    let entry = out.begin(b"stpp");
    out.words(&[0, 1]);
    out.bytes(b"http://www.w3.org/ns/ttml\0\0\0");
    out.end(entry);
    Codec {
        name: "stpp".into(),
        entry: out.finish(),
    }
}

fn initialization(
    kind: &str,
    scale: u32,
    stream: Node<'_, '_>,
    level: Node<'_, '_>,
    entry: &[u8],
) -> Result<Vec<u8>> {
    let mut out = Writer::default();
    let ftyp = out.begin(b"ftyp");
    out.bytes(b"iso6\0\0\0\x01isommp41");
    out.end(ftyp);
    let moov = out.begin(b"moov");
    let mvhd = out.begin(b"mvhd");
    out.words(&[0, 0, 0, scale, 0, 1 << 16, 1 << 24, 0, 0]);
    out.words(&MATRIX);
    out.words(&[0, 0, 0, 0, 0, 0, 2]);
    out.end(mvhd);
    let trak = out.begin(b"trak");
    let tkhd = out.begin(b"tkhd");
    let volume = if kind == "audio" { 1 << 24 } else { 0 };
    out.words(&[7, 0, 0, 1, 0, 0, 0, 0, 0, volume]);
    out.words(&MATRIX);
    let [width, height] = if kind == "video" {
        size(stream, level)?
    } else {
        [0, 0]
    };
    out.words(&[u32::from(width) << 16, u32::from(height) << 16]);
    out.end(tkhd);
    let mdia = out.begin(b"mdia");
    out.atom(b"mdhd", &[0, 0, 0, scale, 0, 0x55c4_0000]);
    let hdlr = out.begin(b"hdlr");
    out.words(&[0, 0]);
    out.bytes(match kind {
        "video" => b"vide",
        "audio" => b"soun",
        _ => b"subt",
    });
    out.words(&[0; 3]);
    out.bytes(&[0]);
    out.end(hdlr);
    let minf = out.begin(b"minf");
    match kind {
        "video" => out.atom(b"vmhd", &[1, 0, 0]),
        "audio" => out.atom(b"smhd", &[0, 0]),
        _ => out.atom(b"sthd", &[0]),
    }
    let dinf = out.begin(b"dinf");
    let dref = out.begin(b"dref");
    out.words(&[0, 1]);
    out.atom(b"url ", &[1]);
    out.end(dref);
    out.end(dinf);
    let stbl = out.begin(b"stbl");
    let stsd = out.begin(b"stsd");
    out.words(&[0, 1]);
    out.bytes(entry);
    out.end(stsd);
    out.atom(b"stts", &[0, 0]);
    out.atom(b"stsc", &[0, 0]);
    out.atom(b"stsz", &[0, 0, 0]);
    out.atom(b"stco", &[0, 0]);
    out.end(stbl);
    out.end(minf);
    out.end(mdia);
    out.end(trak);
    let mvex = out.begin(b"mvex");
    out.atom(b"trex", &[0, 1, 1, 0, 0, 0]);
    out.end(mvex);
    out.end(moov);
    Ok(out.finish())
}

/// What [`fragment`] has to know about a reference. An address that is resolved
/// from it loses this.
pub(crate) fn mark(path: &str) -> &str {
    path.find(MARK).map_or("", |at| &path[at..])
}

/// Whether [`fragment`] applies to what this address returns.
pub fn is_fragment(path: &str) -> bool {
    path.contains(MARK)
}

type Boxes<'a> = Vec<([u8; 4], &'a [u8])>;

fn boxes(mut data: &[u8]) -> Option<Boxes<'_>> {
    let mut list = Vec::new();
    while !data.is_empty() {
        let (head, _) = data.split_at_checked(8)?;
        let size = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
        // The last box may leave its size to the end of the file.
        let size = if size == 0 { data.len() } else { size };
        if size < 8 || list.len() >= 1024 {
            return None;
        }
        let (item, rest) = data.split_at_checked(size)?;
        list.push((head[4..8].try_into().ok()?, &item[8..]));
        data = rest;
    }
    Some(list)
}

/// Give a fragment the decode time from its address and offsets that Media
/// Source accepts. Its track number becomes the one in the initialization.
pub fn fragment(path: &str, data: &[u8]) -> Result<Vec<u8>> {
    let time = path
        .rsplit_once(MARK)
        .and_then(|(_, time)| time.parse().ok())
        .ok_or("Invalid Smooth Streaming address.")?;
    rebuild(data, time).ok_or("Invalid Smooth Streaming fragment.")
}

fn rebuild(data: &[u8], time: u64) -> Option<Vec<u8>> {
    let mut out = Writer::with_capacity(data.len() + 64);
    let mut offset = None;
    for (name, body) in boxes(data)? {
        if name != *b"moof" {
            let start = out.begin(&name);
            if name == *b"mdat"
                && let Some((position, moof)) = offset.take()
            {
                // Samples start right after this header.
                out.patch(position, out.len() - moof);
            }
            out.bytes(body);
            out.end(start);
            continue;
        }
        let moof = out.begin(b"moof");
        for (name, body) in boxes(body)? {
            let start = out.begin(&name);
            if name == *b"traf" {
                offset = Some((track_run(&mut out, body, time)?, moof));
            } else {
                out.bytes(body);
            }
            out.end(start);
        }
        out.end(moof);
    }
    Some(out.finish())
}

/// Write one track fragment. Returns where its first data offset belongs.
fn track_run(out: &mut Writer, body: &[u8], time: u64) -> Option<usize> {
    const BASE: u32 = 1;
    const RELATIVE: u32 = 0x02_0000;
    const OFFSET: u32 = 1;
    let mut position = None;
    for (name, body) in boxes(body)? {
        let word = |at: usize| Some(u32::from_be_bytes(body.get(at..at + 4)?.try_into().ok()?));
        match &name {
            b"tfhd" => {
                let start = out.begin(&name);
                let flags = word(0)?;
                let rest = if flags & BASE == 0 { 8 } else { 16 };
                out.words(&[flags & !BASE | RELATIVE, 1]);
                out.bytes(body.get(rest..)?);
                out.end(start);
                out.atom(b"tfdt", &[1 << 24, (time >> 32) as u32, time as u32]);
            }
            b"tfdt" => {}
            b"trun" => {
                // A fragment holds one run, which starts with its data.
                if position.is_some() {
                    return None;
                }
                let start = out.begin(&name);
                let flags = word(0)?;
                let rest = if flags & OFFSET == 0 { 8 } else { 12 };
                out.words(&[flags | OFFSET, word(4)?]);
                position = Some(out.len());
                out.words(&[0]);
                out.bytes(body.get(rest..)?);
                out.end(start);
            }
            _ => {
                let start = out.begin(&name);
                out.bytes(body);
                out.end(start);
            }
        }
    }
    position
}

#[cfg(test)]
mod tests;
