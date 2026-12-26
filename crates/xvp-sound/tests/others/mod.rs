//! Ask FFmpeg and Apple's `afconvert` what they hear in a file.

#![allow(dead_code, reason = "not everybody who includes this needs all of it")]

use std::{fs, path::Path, process::Command};
use xvp_sound::flac::random::Stream;

/// What a program writes to its output.
pub fn run(program: &str, args: &[&str]) -> Vec<u8> {
    let output = Command::new(program).args(args).output();
    output
        .unwrap_or_else(|error| panic!("{program}: {error}"))
        .stdout
}

/// All samples with 32 bits, one channel after the other, as FFmpeg decodes them.
pub fn ffmpeg(path: &str) -> Vec<i32> {
    let start = ["-v", "error", "-threads", "1", "-i", path];
    let end = ["-map", "a:0", "-f", "s32le", "-c:a", "pcm_s32le", "-"];
    numbers(&run("ffmpeg", &[&start[..], &end].concat()))
}

/// The same as Apple's decoder has them.
pub fn apple(path: &str) -> Vec<i32> {
    let out = format!("{path}.apple.caf");
    run("afconvert", &["-f", "caff", "-d", "LEI32", path, &out]);
    let data = fs::read(&out).unwrap_or_default();
    _ = fs::remove_file(&out);
    // The number of edits comes in front of the samples.
    let samples = chunk(&data, b"data").and_then(|data| data.get(4..));
    numbers(samples.unwrap_or_default())
}

/// The body of a chunk of a Core Audio Format file.
fn chunk<'a>(file: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    let mut rest = file.get(8..)?;
    loop {
        let (name, more) = rest.split_first_chunk::<4>()?;
        let (size, more) = more.split_first_chunk::<8>()?;
        let size = usize::try_from(i64::from_be_bytes(*size)).unwrap_or(more.len());
        if name == wanted {
            return more.get(..size.min(more.len()));
        }
        rest = more.get(size..)?;
    }
}

fn numbers(bytes: &[u8]) -> Vec<i32> {
    let samples = bytes.as_chunks::<4>().0.iter();
    samples.map(|&sample| i32::from_le_bytes(sample)).collect()
}

/// Write a file for somebody who reads it by its name.
pub fn save(folder: &Path, name: &str, data: &[u8]) -> String {
    let path = folder.join(name);
    fs::write(&path, data).unwrap();
    path.to_str().unwrap().to_owned()
}

/// A Core Audio Format file. It says where packets begin, so nobody has to look for that.
pub fn caf(codec: &[u8; 4], stream: &Stream) -> Vec<u8> {
    let mut file = b"caff\0\x01\0\0".to_vec();
    let mut chunk = |name: &[u8; 4], body: &[u8]| {
        file.extend(name);
        file.extend((body.len() as u64).to_be_bytes());
        file.extend(body);
    };
    let mut about = f64::from(stream.rate).to_be_bytes().to_vec();
    about.extend(codec);
    // Apple has a number for each of the usual depths.
    let depths = [16, 20, 24, 32]
        .iter()
        .position(|depth| *depth == stream.depth);
    let depth = depths.map_or(0, |at| at as u32 + 1);
    // Neither the bytes nor the samples of a packet are always the same.
    for number in [depth, 0, 0, stream.channels, 0] {
        about.extend(number.to_be_bytes());
    }
    chunk(b"desc", &about);
    // That of FLAC is wrapped as it is in MP4.
    let wrap: &[u8] = match codec {
        b"flac" => b"\0\0\0\x32dfLa\0\0\0\0\x80\0\0\x22",
        _ => &[],
    };
    chunk(b"kuki", &[wrap, &stream.config].concat());
    let samples: u64 = stream
        .packets
        .iter()
        .map(|(_, samples)| u64::from(*samples))
        .sum();
    let mut table = [stream.packets.len() as u64, samples, 0]
        .map(u64::to_be_bytes)
        .concat();
    for (packet, samples) in &stream.packets {
        for number in [packet.len() as u32, *samples] {
            // Seven bits in a byte, and the highest one says that more follow.
            let bytes = (0..5).rev().filter(|at| *at == 0 || number >> (7 * at) > 0);
            table.extend(bytes.map(|at| (number >> (7 * at) & 127) as u8 | u8::from(at > 0) << 7));
        }
    }
    chunk(b"pakt", &table);
    let packets = stream.packets.iter().flat_map(|(packet, _)| packet);
    chunk(
        b"data",
        &[0; 4].iter().chain(packets).copied().collect::<Vec<_>>(),
    );
    file
}

/// A WAV file with one of the packed kinds, by its number there.
pub fn wav(tag: u16, stream: &Stream) -> Vec<u8> {
    let block = stream.packets[0].0.len() as u32;
    let mut format = tag.to_le_bytes().to_vec();
    format.extend((stream.channels as u16).to_le_bytes());
    format.extend(stream.rate.to_le_bytes());
    format.extend((stream.rate * block / stream.most).to_le_bytes());
    let halves = [block as u16, 4, stream.config.len() as u16];
    format.extend(halves.map(u16::to_le_bytes).concat());
    format.extend(&stream.config);
    let samples: u32 = stream.packets.iter().map(|(_, samples)| samples).sum();
    let data: Vec<u8> = stream
        .packets
        .iter()
        .flat_map(|(packet, _)| packet)
        .copied()
        .collect();
    let chunks = [
        (b"fmt ", &format[..]),
        (b"fact", &samples.to_le_bytes()),
        (b"data", &data),
    ];
    let mut body = b"WAVE".to_vec();
    for (name, chunk) in chunks {
        body.extend(name);
        body.extend((chunk.len() as u32).to_le_bytes());
        body.extend(chunk);
        body.resize(body.len().next_multiple_of(2), 0);
    }
    [b"RIFF", &(body.len() as u32).to_le_bytes()[..], &body].concat()
}

/// An AIFC file with the ADPCM of QuickTime.
pub fn aifc(stream: &Stream) -> Vec<u8> {
    let mut common = (stream.channels as u16).to_be_bytes().to_vec();
    common.extend((stream.packets.len() as u32).to_be_bytes());
    // The rate has an exponent, and a number with its highest bit set.
    let up = stream.rate.leading_zeros();
    common.extend([16, 0x400e + 16 - up as u16].map(u16::to_be_bytes).concat());
    common.extend((stream.rate << up).to_be_bytes());
    common.extend(b"\0\0\0\0ima4\x05IMA4\0");
    let data = stream
        .packets
        .iter()
        .flat_map(|(packet, _)| packet)
        .copied();
    let data: Vec<u8> = [0; 8].into_iter().chain(data).collect();
    let version = 0xa280_5140_u32.to_be_bytes();
    let mut body = b"AIFC".to_vec();
    for (name, chunk) in [
        (b"FVER", &version[..]),
        (b"COMM", &common),
        (b"SSND", &data),
    ] {
        body.extend(name);
        body.extend((chunk.len() as u32).to_be_bytes());
        body.extend(chunk);
        body.resize(body.len().next_multiple_of(2), 0);
    }
    [b"FORM", &(body.len() as u32).to_be_bytes()[..], &body].concat()
}
