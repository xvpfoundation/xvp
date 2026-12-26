//! Compare the decoders whose samples have to be exact with FFmpeg and Apple's `afconvert`.
//!
//! Files that somebody has recorded, which also measures how long we need:
//!
//!     cargo run -r -p xvp-sound --features lab --example exact -- song.flac film.m4a
//!
//! Made-up streams, by their kind, the first number and how many. The kinds are `flac`,
//! `alac`, `ima`, `ms` and `qt`. Those of `alac-odd` also have what no encoder writes and only
//! one of the two others reads:
//!
//!     cargo run -r -p xvp-sound --features lab --example exact -- flac 1 1000
//!
//! `XVP_KEEP` names a folder for the streams that differ, and `XVP_APPLE=1` asks Apple's
//! decoder instead of FFmpeg.

#[path = "../tests/others/mod.rs"]
mod others;

use std::{
    env, fs, process,
    sync::{Mutex, atomic},
    thread,
};
use xvp_sound::{
    Error, Sound,
    adpcm::{self, random::Kind},
    alac::{self, random::Reader},
    flac,
};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(|arg| &**arg).collect();
    let is_fine = match words[..] {
        [
            kind @ ("flac" | "alac" | "alac-odd" | "ima" | "ms" | "qt"),
            first,
            count,
        ] => {
            let number = |text: &str| text.parse().expect("a number");
            made_up(kind, number(first), number(count))
        }
        _ => words.iter().filter(|path| !recorded(path)).count() == 0,
    };
    process::exit((!is_fine).into());
}

type Decode = Box<dyn FnMut(&[u8]) -> Result<Sound, Error>>;

/// The names are ours, or those that FFmpeg has.
fn decoder(kind: &str, config: &[u8], channels: u32, rate: u32) -> Option<Decode> {
    let channels = channels as usize;
    Some(match kind {
        "flac" => {
            let mut decoder = flac::Decoder::new(config)?;
            Box::new(move |packet| decoder.decode(packet))
        }
        "alac" | "alac-odd" => {
            let mut decoder = alac::Decoder::new(config)?;
            Box::new(move |packet| decoder.decode(packet))
        }
        _ => {
            let mut decoder = match kind {
                "ima" | "adpcm_ima_wav" => adpcm::Decoder::ima(channels, rate),
                "ms" | "adpcm_ms" => adpcm::Decoder::microsoft(channels, rate, config),
                "qt" | "adpcm_ima_qt" => adpcm::Decoder::quicktime(channels, rate),
                _ => None,
            }?;
            Box::new(move |packet| decoder.decode(packet))
        }
    })
}

/// All samples of some packets, one channel after the other, and how many packets failed.
fn play<'a>(decode: &mut Decode, packets: impl Iterator<Item = &'a [u8]>) -> (Vec<f32>, usize) {
    let (mut samples, mut failed) = (Vec::new(), 0);
    for packet in packets {
        match decode(packet) {
            Ok(sound) => {
                for at in 0..sound.len() {
                    samples.extend(sound.channels.iter().map(|(_, channel)| channel[at]));
                }
            }
            Err(_) => failed += 1,
        }
    }
    (samples, failed)
}

/// Say what is different, if anything is.
fn compare(ours: &[f32], theirs: &[i32]) -> Result<(), String> {
    let same = |(ours, theirs): (&f32, &i32)| *ours == *theirs as f32 / (1_u32 << 31) as f32;
    let wrong = ours.iter().zip(theirs).filter(|pair| !same(*pair)).count();
    if wrong == 0 && ours.len() == theirs.len() {
        return Ok(());
    }
    let first = ours.iter().zip(theirs).position(|pair| !same(pair));
    Err(format!(
        "{wrong} of {} differ, first {first:?}, and there are {}",
        ours.len(),
        theirs.len()
    ))
}

/// Apple leaves channels in the order of a packet, while we sort them by their places.
fn sorted(samples: &[i32], channels: u32) -> Vec<i32> {
    let order: &[usize] = match channels {
        3 => &[1, 2, 0],
        4 => &[1, 2, 0, 3],
        5 => &[1, 2, 0, 3, 4],
        6 => &[1, 2, 0, 5, 3, 4],
        7 => &[1, 2, 0, 6, 3, 4, 5],
        8 => &[3, 4, 0, 7, 5, 6, 1, 2],
        _ => return samples.to_vec(),
    };
    let all = samples.chunks_exact(order.len());
    all.flat_map(|all| order.iter().map(|at| all[*at]))
        .collect()
}

fn made_up(kind: &str, first: u64, count: u64) -> bool {
    let folder = env::temp_dir().join(format!("exact-{}", process::id()));
    fs::create_dir_all(&folder).unwrap();
    let next = atomic::AtomicU64::new(first);
    let wrong = Mutex::new(0);
    let is_apple = env::var("XVP_APPLE").is_ok();
    let one = |seed: u64| {
        let stream = match kind {
            "flac" => flac::random::stream(seed),
            "alac" => alac::random::stream(seed, Reader::Everybody),
            "alac-odd" if is_apple => alac::random::stream(seed, Reader::Apple),
            "alac-odd" => alac::random::stream(seed, Reader::Ffmpeg),
            "ima" => adpcm::random::stream(seed, Kind::Ima),
            "ms" => adpcm::random::stream(seed, Kind::Microsoft { is_apple }),
            _ => adpcm::random::stream(seed, Kind::QuickTime),
        };
        let (file, end) = match kind {
            "flac" => (others::caf(b"flac", &stream), "caf"),
            "alac" | "alac-odd" => (others::caf(b"alac", &stream), "caf"),
            "ima" => (others::wav(0x11, &stream), "wav"),
            "ms" => (others::wav(2, &stream), "wav"),
            _ => (others::aifc(&stream), "aifc"),
        };
        let path = others::save(&folder, &format!("{seed}.{end}"), &file);
        let theirs = if is_apple {
            others::apple(&path)
        } else {
            others::ffmpeg(&path)
        };
        fs::remove_file(&path).unwrap();
        let mut decode = decoder(kind, &stream.config, stream.channels, stream.rate)
            .expect("a stream that we know");
        let (ours, failed) = play(
            &mut decode,
            stream.packets.iter().map(|(packet, _)| &packet[..]),
        );
        let theirs = if is_apple && kind.starts_with("alac") {
            sorted(&theirs, stream.channels)
        } else {
            theirs
        };
        let result = compare(&ours, &theirs);
        if failed > 0 || result.is_err() {
            *wrong.lock().unwrap() += 1;
            let (rate, channels, depth) = (stream.rate, stream.channels, stream.depth);
            println!(
                "{seed}: {rate} Hz, {channels} channels, {depth} bits, {failed} failed, {result:?}"
            );
            if let Ok(folder) = env::var("XVP_KEEP") {
                others::save(folder.as_ref(), &format!("{seed}.{end}"), &file);
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let seeds = std::iter::repeat_with(|| next.fetch_add(1, atomic::Ordering::Relaxed));
                seeds.take_while(|seed| *seed < first + count).for_each(one);
            });
        }
    });
    fs::remove_dir_all(&folder).unwrap();
    let wrong = wrong.into_inner().unwrap();
    println!("{} of {count} are the same", count - wrong);
    wrong == 0
}

fn recorded(path: &str) -> bool {
    let about = probe(
        path,
        "stream=codec_name,extradata,channels,sample_rate,bits_per_raw_sample",
    );
    let list = probe(path, "packet=pos,size");
    let field = |name: &str| {
        about
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or("?")
    };
    let data = fs::read(path).unwrap();
    let numbers = |name: &str| -> Vec<usize> {
        let lines = list
            .lines()
            .filter_map(|line| line.strip_prefix(name)?.parse().ok());
        lines.collect()
    };
    let places = numbers("pos=").into_iter().zip(numbers("size="));
    let packets: Vec<&[u8]> = places.map(|(at, size)| &data[at..at + size]).collect();
    let kind = field("codec_name=");
    let number = |name: &str| field(name).parse().unwrap_or(0);
    let (channels, rate) = (number("channels="), number("sample_rate="));
    let config = dump(&about);
    // FFmpeg takes several blocks of a WAV file at once, and our reader takes one. The file
    // says how many samples one has.
    let samples = config
        .first_chunk()
        .map_or(0, |two| u16::from_le_bytes(*two).into());
    let block = match kind {
        "adpcm_ima_wav" => channels * (4 + (samples - 1) / 2),
        "adpcm_ms" => channels * (7 + (samples - 2) / 2),
        _ => u32::MAX,
    };
    let blocks = packets
        .iter()
        .flat_map(|packet| packet.chunks(block as usize));
    let packets: Vec<&[u8]> = blocks.collect();
    let Some(mut decode) = decoder(kind, &config, channels, rate) else {
        println!("{path}: no decoder for {kind}");
        return false;
    };
    let (ours, failed) = play(&mut decode, packets.iter().copied());
    // Other programs do not count, however busy they keep the computer.
    const ROUNDS: usize = 10;
    let start = busy();
    for packet in packets.iter().cycle().take(ROUNDS * packets.len()) {
        std::hint::black_box(decode(packet).ok());
    }
    let took = (busy() - start) / ROUNDS as f64;
    let depth = field("bits_per_raw_sample=");
    println!(
        "{path}: {kind}, {channels} channels, {depth} bits, {} packets, {failed} failed, {} samples, {:.1} ms, {:.2} ns each",
        packets.len(),
        ours.len(),
        took * 1e3,
        took * 1e9 / ours.len().max(1) as f64
    );
    let ffmpeg = compare(&ours, &others::ffmpeg(path));
    let apple = env::var("XVP_APPLE").map_or(Ok(()), |_| compare(&ours, &others::apple(path)));
    for (name, result) in [("FFmpeg", &ffmpeg), ("Apple", &apple)] {
        if let Err(text) = result {
            println!("  {name}: {text}");
        }
    }
    failed == 0 && ffmpeg.is_ok() && apple.is_ok()
}

/// How many seconds this program has kept a processor busy so far.
fn busy() -> f64 {
    let id = process::id().to_string();
    let text = String::from_utf8(others::run("ps", &["-o", "cputime=", "-p", &id])).unwrap();
    let parts = text
        .trim()
        .split(':')
        .map(|part| part.parse::<f64>().unwrap());
    parts.fold(0., |sum, part| 60. * sum + part)
}

fn probe(path: &str, entries: &str) -> String {
    let args = [
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_data",
        "-show_entries",
        entries,
    ];
    let end = ["-of", "default=nw=1", path];
    String::from_utf8(others::run("ffprobe", &[&args[..], &end].concat())).unwrap()
}

/// The bytes of lines like "00000000: 1000 1000 0000 0e00  ........".
fn dump(about: &str) -> Vec<u8> {
    let lines = about.lines().filter_map(|line| line.split_once(": "));
    let words = lines
        .filter(|(at, _)| at.len() == 8)
        .filter_map(|(_, rest)| rest.split("  ").next());
    let digits: Vec<u32> = words
        .flat_map(|words| words.chars().filter_map(|c| c.to_digit(16)))
        .collect();
    digits
        .chunks(2)
        .map(|two| (two[0] << 4 | two[1]) as u8)
        .collect()
}
