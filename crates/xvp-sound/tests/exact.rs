//! Other decoders hear exactly the same in FLAC, ALAC and ADPCM. The streams are made up and
//! use every part of the formats, and FFmpeg said what is in them.
//!
//! The example `exact` compares many more streams, and asks Apple's decoder too. To make
//! these again, with FFmpeg:
//!
//! `XVP_WRITE=1 cargo test -p xvp-sound --features lab --test exact`

#[cfg(feature = "lab")]
mod others;
mod streams;

use streams::{Decoder, mixed, print};

#[test]
fn ffmpeg_hears_exactly_the_same() {
    #[cfg(feature = "lab")]
    if std::env::var("XVP_WRITE").is_ok() {
        write();
    }
    let streams = streams::all();
    assert_eq!(streams.len(), 36);
    for stream in &streams {
        let name = &stream.name;
        let decoder = Decoder::new(stream.kind(), &stream.config, stream.channels, stream.rate);
        let mut decoder = decoder.unwrap();
        for (at, (packet, expected)) in stream.packets.iter().enumerate() {
            let sound = decoder.decode(packet).unwrap();
            assert_eq!(
                (sound.rate, sound.channels.len()),
                (stream.rate, stream.channels)
            );
            assert_eq!(print(mixed(&sound)), *expected, "{name}: packet {at}");
        }
    }
}

#[cfg(feature = "lab")]
fn write() {
    use std::{fmt::Write, fs, path::Path};
    use xvp_sound::{
        adpcm::{self, random::Kind},
        alac::{self, random::Reader},
        flac,
    };

    let folder = Path::new(streams::FOLDER);
    let mut lines = String::new();
    type Make = fn(u64) -> flac::random::Stream;
    let kinds: [(&str, usize, Make); 5] = [
        ("flac", 12, flac::random::stream),
        ("alac", 12, |seed| {
            alac::random::stream(seed, Reader::Everybody)
        }),
        ("ima", 4, |seed| adpcm::random::stream(seed, Kind::Ima)),
        ("ms", 4, |seed| {
            adpcm::random::stream(seed, Kind::Microsoft { is_apple: false })
        }),
        ("qt", 4, |seed| adpcm::random::stream(seed, Kind::QuickTime)),
    ];
    for (kind, count, stream) in kinds {
        let size = |stream: &flac::random::Stream| {
            stream
                .packets
                .iter()
                .map(|(packet, _)| packet.len())
                .sum::<usize>()
        };
        let mut all: Vec<_> = (0..200).map(stream).collect();
        all.retain(|stream| stream.packets.len() > 1 && size(stream) > 100 * count);
        all.sort_by_key(size);
        // One, two and more channels, and samples that a float holds exactly or not.
        for (number, group) in (0..count).zip((0..6).cycle()) {
            let is_one = |stream: &flac::random::Stream| {
                let channels = stream.channels.min(3) as usize;
                let usual = group % (count / 2).min(3) + 1;
                channels == usual && (count < 6 || (stream.depth > 24) == (group > 2))
            };
            let stream = all.remove(all.iter().position(is_one).unwrap());
            let (file, end) = match kind {
                "flac" => (others::caf(b"flac", &stream), "caf"),
                "alac" => (others::caf(b"alac", &stream), "caf"),
                "ima" => (others::wav(0x11, &stream), "wav"),
                "ms" => (others::wav(2, &stream), "wav"),
                _ => (others::aifc(&stream), "aifc"),
            };
            let path = others::save(&std::env::temp_dir(), &format!("streams.{end}"), &file);
            let mut samples = others::ffmpeg(&path).into_iter();
            fs::remove_file(path).unwrap();
            let name = format!("{kind}-{number}");
            let mut data = stream.config.clone();
            let (rate, channels) = (stream.rate, stream.channels);
            write!(lines, "{name} {rate} {channels} {}", data.len()).unwrap();
            for (packet, samples_each) in &stream.packets {
                data.extend(packet);
                let own = samples.by_ref().take((samples_each * channels) as usize);
                let print = print(own.map(|sample| sample as f32 / (1_u32 << 31) as f32));
                write!(lines, " {}:{print:x}", packet.len()).unwrap();
            }
            lines.push('\n');
            fs::write(folder.join(name), data).unwrap();
        }
    }
    fs::write(folder.join("list.txt"), lines).unwrap();
}
