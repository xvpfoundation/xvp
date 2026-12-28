//! Describe a track of sound to the system.

use super::system::{Block, Moment, Sample, audio::Converter};
use super::{
    ac3,
    bits::{Bits, Writer},
    descriptor, speakers,
    system::{Basic, Description, Owned, best, code},
    unpacked,
};
use crate::equalizer::{Equalizer, Gains, Settings};
use std::sync::Arc;
use xvp_core::{
    file::{Track, ogg::VorbisBlocks},
    time::{Time, Timescale},
};
use xvp_native::playback::Packet;

/// A track of sound, as the system knows it.
pub struct Sound {
    /// What the decoder needs to know.
    pub description: Owned<Description>,
    /// Counts the samples of one channel.
    pub clock: Timescale,
    basic: Basic,
    vorbis: Option<VorbisBlocks>,
    pub previous: Option<u32>,
    effect: Option<Effect>,
    tail: Vec<u8>,
}

impl Sound {
    /// Describe a track. The first packet has what the track leaves out. None if the
    /// system has no name for the codec, or if something is missing.
    pub fn new(track: &Track, packet: &[u8]) -> Option<Self> {
        let vorbis = if track.codec == "vorbis" {
            Some(VorbisBlocks::from_config(&track.config)?)
        } else {
            None
        };
        let cookie = match setup(track, packet) {
            Some((_, cookie)) if cookie.is_empty() => return None,
            Some((id, cookie)) => Some((code(id), cookie)),
            None => None,
        };
        let (basic, layout, cookie) = match cookie {
            // The configuration knows better than the container.
            Some((id, cookie)) => {
                let mut basic = Basic::new(id).complete(&cookie)?;
                let layout = basic.speakers(&cookie);
                if id == code(b"flac") || vorbis.is_some() {
                    // Every packet says how long it is, and the last one is shorter.
                    basic.frames_per_packet = 0;
                } else if id == code(b"ec-3") {
                    // The system assumes the usual number, but packets can be shorter.
                    basic.frames_per_packet =
                        ac3::samples(packet).unwrap_or(basic.frames_per_packet);
                }
                (basic, vec![layout, 0, 0], cookie)
            }
            None => {
                let basic = match track.codec {
                    "mp1" | "mp2" | "mp3" => Basic::of_frame(packet)?,
                    _ => plain(track)?,
                };
                (basic, speakers::layout(track, basic.channels), Vec::new())
            }
        };
        if !(1. ..=1e6).contains(&basic.rate) || basic.channels == 0 {
            return None;
        }
        // All rates are whole numbers.
        let clock = Timescale::new(basic.rate as u32)?;
        Some(Self {
            description: Owned::<Description>::sound(&basic, &layout, &cookie)?,
            clock,
            basic,
            vorbis,
            previous: None,
            effect: None,
            tail: Vec::new(),
        })
    }

    /// Keep a packet of overlap so the decoder starts warm when the effect is switched on.
    /// The last changed buffer fades to neutral before compressed playback resumes.
    pub fn changed(
        &mut self,
        packets: &[Packet],
        gains: Gains,
        start: Moment,
    ) -> Option<Owned<Sample>> {
        if self.basic.id != code(b"aac ")
            || self.basic.frames_per_packet != 1024
            || !matches!(self.basic.channels, 1 | 2)
        {
            return None;
        }
        if packets.first()?.fresh {
            self.tail.clear();
            self.effect = None;
        }
        let active = gains != [0; 10];
        let sample = if active || self.effect.is_some() {
            let effect = self
                .effect
                .take()
                .or_else(|| Effect::new(&self.basic, &self.description, &self.tail));
            effect.and_then(|mut effect| {
                let sample = effect.change(packets, gains, start)?;
                if active {
                    self.effect = Some(effect);
                }
                Some(sample)
            })
        } else {
            None
        };
        self.tail.clear();
        if self.effect.is_none() {
            let last = unpacked(packets.last()?)?;
            if last.len() <= 8192 {
                self.tail.extend_from_slice(&last);
            }
        }
        sample
    }

    /// The sample that is nearest to a time.
    pub fn nearest(&self, time: Time) -> i64 {
        self.clock.floor(time + self.clock.time(1).half())
    }

    /// How long a packet is.
    pub fn length(&self, packet: &Packet, previous: &mut Option<u32>) -> Option<Time> {
        let frames = self.frames(&unpacked(packet)?, previous)?;
        Some(self.clock.time(frames))
    }

    /// Whether every sample is on its own, without packets.
    pub fn is_plain(&self) -> bool {
        self.basic.bytes_per_frame > 0
    }

    /// Whether all packets have the same number of samples.
    pub fn is_steady(&self) -> bool {
        self.basic.frames_per_packet > 0
    }

    /// How many samples of each channel a packet has. None if nobody can tell.
    pub fn frames(&self, packet: &[u8], previous: &mut Option<u32>) -> Option<u32> {
        let basic = &self.basic;
        let frames = if self.is_plain() {
            let size = basic.bytes_per_frame as usize;
            let whole = packet.len().is_multiple_of(size);
            whole.then(|| u32::try_from(packet.len() / size).ok())??
        } else if self.is_steady() {
            basic.frames_per_packet
        } else if basic.id == code(b"opus") {
            opus(packet)?
        } else if let Some(blocks) = self.vorbis {
            blocks.frames(packet, previous)?
        } else {
            flac(packet)?
        };
        (frames > 0).then_some(frames)
    }
}

/// The name that the system has for a compressed codec, and the configuration in the form
/// that it wants. The latter is empty if it is missing.
fn setup(track: &Track, packet: &[u8]) -> Option<(&'static [u8; 4], Vec<u8>)> {
    let config = &track.config[..];
    let record = |name: &[u8; 4]| {
        let mut all = track.records.iter();
        all.find(|(found, _)| found == name)
            .map(|(_, body)| body.clone())
    };
    let boxed = |name, body: Option<Vec<u8>>| body.map(|body| atom(name, &body));
    let (id, cookie) = match track.codec {
        "aac" => {
            let cookie = (!config.is_empty()).then(|| {
                let layered = layered(config, packet);
                descriptor::stream(0x40, 5, layered.as_deref().unwrap_or(config))
            });
            (b"aac ", cookie)
        }
        "ac3" => {
            let body = record(b"dac3").or_else(|| ac3::dac3(packet));
            (b"ac-3", boxed(b"dac3", body))
        }
        "eac3" => {
            // Some writers mix up which channels a further frame adds, and then the system
            // decodes noise or nothing. The frame itself knows.
            let own = ac3::dec3(packet);
            let is_right = |body: &Vec<u8>| match &own {
                Some(own) if own[4] > 1 => body.get(4..6) == own.get(4..6),
                _ => true,
            };
            let body = record(b"dec3").filter(is_right).or(own);
            (b"ec-3", boxed(b"dec3", body))
        }
        "alac" => {
            let body = if config.is_empty() {
                // A full box, with a version in front.
                record(b"alac").and_then(|body| Some(body.get(4..)?.to_vec()))
            } else {
                Some(config.to_vec())
            };
            (b"alac", body)
        }
        "flac" => {
            // The only block that a decoder needs, and it is also the last one.
            let body =
                (config.len() == 34).then(|| [&[0, 0, 0, 0, 128, 0, 0, 34], config].concat());
            (b"flac", boxed(b"dfLa", body))
        }
        "opus" => (b"opus", Some(config.to_vec())),
        "vorbis" => (b"vorb", Some(config.to_vec())),
        _ => return None,
    };
    Some((id, cookie.unwrap_or_default()))
}

/// The configuration of AAC with the layers that it does not mention. Broadcasts and many
/// streams only have them in the packets, where old decoders do not look.
fn layered(config: &[u8], packet: &[u8]) -> Option<Vec<u8>> {
    const LOW: u32 = 2;
    // The layers double the rate, which gives one from 16 to 48 kHz.
    const RATES: std::ops::Range<u32> = 6..12;
    // A longer one says more, for example that there are no layers.
    let &[first, second] = config else {
        return None;
    };
    let mut bits = Bits::new(config);
    let (kind, rate, channels) = (bits.take(5)?, bits.take(4)?, bits.take(4)?);
    if kind != LOW || !RATES.contains(&rate) || !(1..8).contains(&channels) {
        return None;
    }
    let size = u32::try_from(packet.len()).ok()?.checked_add(7)?;
    if size >= 1 << 13 {
        return None;
    }
    let mut frame = Writer::default();
    for (value, count) in [
        (0xfff1, 16),
        (LOW - 1, 2),
        (rate, 4),
        (0, 1),
        (channels, 3),
        (0, 4),
        (size, 13),
        (0x7ff, 11),
        (0, 2),
    ] {
        frame.put(value, count);
    }
    // The system wants to see more than one small packet before it says anything.
    const ENOUGH: usize = 256;
    let frame = [&frame.bytes, packet].concat();
    let best = best(&frame.repeat(ENOUGH / frame.len() + 1))?;
    let (more, stereo) = (best == code(b"aach"), best == code(b"aacp"));
    if !more && !stereo {
        return None;
    }
    // The way to say it that old decoders pass over.
    let mut out = Writer::default();
    for (value, count) in [
        (first.into(), 8),
        (second.into(), 8),
        (0x2b7, 11),
        (5, 5),
        (1, 1),
        (rate - 3, 4),
    ] {
        out.put(value, count);
    }
    if stereo {
        out.put(0x548, 11);
        out.put(1, 1);
    }
    Some(out.bytes)
}

/// A box of MP4.
fn atom(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = (body.len() + 8) as u32;
    [&size.to_be_bytes(), name, body].concat()
}

/// The name, the size and the flags of sound that needs no decoder, or only a table.
pub fn samples(codec: &str) -> Option<(&'static [u8; 4], u32, u32)> {
    const FLOAT: u32 = 1;
    const BIG: u32 = 2;
    const SIGNED: u32 = 4;
    const PACKED: u32 = 8;
    Some(match codec {
        "pcm_u8" => (b"lpcm", 8, PACKED),
        "pcm_s8" => (b"lpcm", 8, SIGNED | PACKED),
        "pcm_s16le" => (b"lpcm", 16, SIGNED | PACKED),
        "pcm_s24le" => (b"lpcm", 24, SIGNED | PACKED),
        "pcm_s32le" => (b"lpcm", 32, SIGNED | PACKED),
        "pcm_f32le" => (b"lpcm", 32, FLOAT | PACKED),
        "pcm_f64le" => (b"lpcm", 64, FLOAT | PACKED),
        "pcm_s16be" => (b"lpcm", 16, SIGNED | PACKED | BIG),
        "pcm_s24be" => (b"lpcm", 24, SIGNED | PACKED | BIG),
        "pcm_s32be" => (b"lpcm", 32, SIGNED | PACKED | BIG),
        "pcm_f32be" => (b"lpcm", 32, FLOAT | PACKED | BIG),
        "pcm_f64be" => (b"lpcm", 64, FLOAT | PACKED | BIG),
        "pcm_alaw" => (b"alaw", 8, 0),
        "pcm_mulaw" => (b"ulaw", 8, 0),
        _ => return None,
    })
}

fn plain(track: &Track) -> Option<Basic> {
    let (id, bits, flags) = samples(track.codec)?;
    let channels = track.channels;
    let size = channels.checked_mul(bits / 8)?;
    Some(Basic {
        rate: track.sample_rate.into(),
        flags,
        bytes_per_packet: size,
        frames_per_packet: 1,
        bytes_per_frame: size,
        channels,
        bits,
        ..Basic::new(code(id))
    })
}

/// How long a packet of Opus is, at 48 kHz.
fn opus(packet: &[u8]) -> Option<u32> {
    let &first = packet.first()?;
    let step = u32::from(first >> 3 & 3);
    let frame = match first >> 3 {
        0..12 => [480, 960, 1920, 2880][step as usize],
        12..16 => 480 << (step & 1),
        _ => 120 << step,
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(packet.get(1)? & 63),
    };
    // No packet is longer than 120 ms.
    Some(frame * count).filter(|&frames| frames <= 5760)
}

/// How long a packet of FLAC is.
fn flac(packet: &[u8]) -> Option<u32> {
    let &[0xff, 0xf8 | 0xf9, sizes, _, number, ..] = packet else {
        return None;
    };
    // The number of the packet has a length of its own, as letters of UTF-8 do.
    let after = 4 + number.leading_ones().max(1) as usize;
    Some(match sizes >> 4 {
        0 => return None,
        1 => 192,
        n @ 2..6 => 576 << (n - 2),
        6 => u32::from(*packet.get(after)?) + 1,
        7 => u32::from(u16::from_be_bytes(*packet.get(after..)?.first_chunk()?)) + 1,
        n => 256 << (n - 8),
    })
}

struct Effect {
    decoder: Converter,
    settings: Arc<Settings>,
    equalizer: Equalizer,
}

impl Effect {
    fn new(basic: &Basic, source: &Owned<Description>, tail: &[u8]) -> Option<Self> {
        let mut decoder = Converter::new(basic, source)?;
        let settings = Arc::new(Settings::default());
        let mut equalizer = Equalizer::new(settings.clone());
        if !tail.is_empty() {
            let mut samples = vec![0; 1024 * decoder.channels];
            decoder.decode(tail, &mut samples)?;
            equalizer.process(&mut samples, decoder.rate, decoder.channels);
        }
        Some(Self {
            decoder,
            settings,
            equalizer,
        })
    }

    fn change(&mut self, packets: &[Packet], gains: Gains, start: Moment) -> Option<Owned<Sample>> {
        if !self.settings.set(gains) {
            return None;
        }
        let frames = 1024 * packets.len();
        let channels = self.decoder.channels;
        let mut samples = vec![0; frames * channels];
        for (packet, out) in packets
            .iter()
            .zip(samples.chunks_exact_mut(1024 * channels))
        {
            self.decoder.decode(&unpacked(packet)?, out)?;
        }
        self.equalizer
            .process(&mut samples, self.decoder.rate, channels);
        let mut block = Owned::<Block>::empty(1)?;
        block.give(samples.into_iter().flat_map(i16::to_ne_bytes).collect())?;
        Owned::<Sample>::plain(&block, &self.decoder.description, start, frames)
    }
}
