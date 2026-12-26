//! The made-up streams of this folder, and what FFmpeg hears in them.
//!
//! Each line of the list has the name of a file, whose beginning is the kind, then the rate,
//! the channels and the size of the configuration. After that it has the size of each packet
//! and a number in which all of its samples take part. The file has nothing but the
//! configuration and the packets.

#![allow(dead_code, reason = "not everybody who includes this needs all of it")]

use std::{fs, path::Path};
use xvp_sound::{Error, Sound, adpcm, alac, flac};

pub const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/streams");

pub struct Stream {
    pub name: String,
    pub rate: u32,
    pub channels: usize,
    pub config: Vec<u8>,
    /// The packets, and the number that belongs to the sound of each.
    pub packets: Vec<(Vec<u8>, u64)>,
}

impl Stream {
    /// What kind of sound it is.
    pub fn kind(&self) -> &str {
        self.name.split('-').next().unwrap()
    }
}

/// One of the decoders.
pub enum Decoder {
    Flac(flac::Decoder),
    Alac(alac::Decoder),
    Adpcm(adpcm::Decoder),
}

impl Decoder {
    pub fn new(kind: &str, config: &[u8], channels: usize, rate: u32) -> Option<Self> {
        Some(match kind {
            "flac" => Self::Flac(flac::Decoder::new(config)?),
            "alac" => Self::Alac(alac::Decoder::new(config)?),
            "ima" => Self::Adpcm(adpcm::Decoder::ima(channels, rate)?),
            "ms" => Self::Adpcm(adpcm::Decoder::microsoft(channels, rate, config)?),
            _ => Self::Adpcm(adpcm::Decoder::quicktime(channels, rate)?),
        })
    }

    pub fn decode(&mut self, packet: &[u8]) -> Result<Sound, Error> {
        match self {
            Self::Flac(decoder) => decoder.decode(packet),
            Self::Alac(decoder) => decoder.decode(packet),
            Self::Adpcm(decoder) => decoder.decode(packet),
        }
    }

    /// Forget what came before, for those that remember any of it.
    pub fn reset(&mut self) {
        if let Self::Adpcm(decoder) = self {
            decoder.reset();
        }
    }
}

/// A number in which every sample and its place take part.
pub fn print(samples: impl Iterator<Item = f32>) -> u64 {
    samples.fold(0xcbf2_9ce4_8422_2325, |sum, sample| {
        (sum ^ u64::from(sample.to_bits())).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The samples of a packet, one channel after the other.
pub fn mixed(sound: &Sound) -> impl Iterator<Item = f32> {
    let all = |at| sound.channels.iter().map(move |(_, channel)| channel[at]);
    (0..sound.len()).flat_map(all)
}

/// All streams of the list.
pub fn all() -> Vec<Stream> {
    let folder = Path::new(FOLDER);
    let list = fs::read_to_string(folder.join("list.txt")).unwrap();
    let stream = |line: &str| {
        let mut words = line.split(' ');
        let name = words.next().unwrap().to_owned();
        let mut number = || words.next().unwrap().parse::<usize>().unwrap();
        let (rate, channels, size) = (number() as u32, number(), number());
        let mut data = fs::read(folder.join(&name)).unwrap();
        let mut rest = data.split_off(size);
        let packets = words.map(|word| {
            let (size, print) = word.split_once(':').unwrap();
            let more = rest.split_off(size.parse().unwrap());
            let packet = std::mem::replace(&mut rest, more);
            (packet, u64::from_str_radix(print, 16).unwrap())
        });
        Stream {
            name,
            rate,
            channels,
            packets: packets.collect(),
            config: data,
        }
    };
    list.lines().map(stream).collect()
}
