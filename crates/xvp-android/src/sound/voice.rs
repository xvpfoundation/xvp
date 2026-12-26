//! A decoder for sound: one of the device, one that this library brings, none at all for sound
//! without compression, or one of FFmpeg.

use crate::{
    choice::Choice,
    ffmpeg::{Library, Part, Sounds},
    machine::{Machine, Output},
    ndk::{self, Flags},
    samples::{self, Coding},
    stage::Stage,
    track::{self, Setup, unpacked},
    worker::Tray,
};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use xvp_core::{file::Track, speakers::Speakers};
use xvp_native::{
    playback::{Format, Packet},
    render::{Decoder, Depth, Fault, Join, Made, Samples, Shape},
};
use xvp_sound::{Error, ac3, adpcm, alac, flac, mpeg};

/// Some decoded sound, in the form that a device takes.
#[derive(Debug)]
pub struct Block {
    shape: Shape,
    bytes: Vec<u8>,
}

impl Samples for Block {
    fn shape(&self) -> Shape {
        self.shape
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// See the [module](self).
pub struct Voice {
    /// None once it is closed.
    maker: Option<Maker>,
    /// What the last packet belongs to.
    format: Arc<Format>,
    /// Closes it.
    tray: Tray,
    /// Hears why it gave up. A decoder of the device tells that by itself.
    stage: Arc<Stage>,
}

/// Who does the work.
pub enum Maker {
    /// A decoder of the device.
    Device(Box<Speech>),
    /// This library.
    Own(Box<Own>),
    /// The add-on.
    Ffmpeg(Box<Foreign>),
}

/// A decoder of the device, and what its sound is like.
pub struct Speech {
    machine: Machine,
    /// How its samples are stored, and how that looks for a sound device.
    form: Option<(Coding, Shape)>,
    /// Where each channel comes from, if they are in another order.
    order: Option<&'static [usize]>,
    /// The version of Android, by the number of its API.
    level: i32,
}

/// What this library decodes by itself. That is done at once, so the blocks wait here.
pub struct Own {
    hand: Hand,
    made: VecDeque<Made<Block>>,
}

/// Our own decoders.
enum Hand {
    /// Nobody has made this sound smaller.
    Plain(Coding),
    Adpcm(adpcm::Decoder),
    Alac(alac::Decoder),
    Dolby(Box<ac3::Decoder>),
    Flac(flac::Decoder),
    Layers(Box<mpeg::Decoder>),
}

/// What FFmpeg decodes. That is done at once as well.
pub struct Foreign {
    sounds: Sounds,
    made: VecDeque<Made<Block>>,
}

impl Speech {
    /// Use an open decoder.
    pub fn new(machine: Machine, level: i32) -> Self {
        Self {
            machine,
            form: None,
            order: None,
            level,
        }
    }

    /// What follows looks like this.
    fn shape(&mut self, shape: ndk::Shape, track: &Track) -> Option<()> {
        let count = |number: i32| u32::try_from(number).ok().filter(|number| *number > 0);
        // Some leave out what the track says already.
        let rate = count(shape.rate).unwrap_or(track.sample_rate);
        let channels = count(shape.channels).unwrap_or(track.channels);
        let coding = Coding::of_decoder(shape.encoding)?;
        let stated = shape.mask.cast_unsigned();
        let speakers = samples::speakers(track.codec, channels, stated);
        let whole = samples::shape(rate, channels, speakers, coding.depth())?;
        self.form = Some((coding, whole));
        // The ones of Android itself leave the channels where Vorbis and Opus have them.
        const RAW: [&str; 4] = [
            "c2.android.opus.decoder",
            "c2.android.vorbis.decoder",
            "OMX.google.opus.decoder",
            "OMX.google.vorbis.decoder",
        ];
        let is_raw = RAW.contains(&self.machine.name());
        self.order = samples::vorbis_order(channels).filter(|_| is_raw);
        Some(())
    }

    fn next(&mut self, track: &Track) -> Result<Option<Made<Block>>, Fault> {
        loop {
            let (index, info) = match self.machine.next()? {
                Some(Output::Buffer(index, info)) => (index, info),
                Some(Output::End) => return Ok(Some(Made::End)),
                Some(Output::Shape(shape)) => {
                    self.shape(shape, track).ok_or(Fault::Broken)?;
                    continue;
                }
                None => return Ok(None),
            };
            if self.form.is_none() {
                // It never said anything, so it means what is usual.
                self.shape(ndk::Shape::default(), track);
            }
            let (coding, shape) = self.form.ok_or(Fault::Broken)?;
            // The device gets its buffer back at once. It has only a few of them.
            let bytes = self.machine.bytes(index, info);
            let mut bytes = bytes.map(|bytes| coding.convert(bytes)).unwrap_or_default();
            self.machine.release(index)?;
            if bytes.is_empty() {
                continue;
            }
            if let Some(order) = self.order {
                samples::reorder(&mut bytes, shape.frame() / order.len(), order);
            }
            return Ok(Some(Made::Output(info.time, Block { shape, bytes })));
        }
    }
}

impl Hand {
    /// None if the track lacks something, or has more than any decoder here knows.
    fn new(track: &Track) -> Option<Self> {
        let (channels, rate) = (track.channels as usize, track.sample_rate);
        Some(match track.codec {
            "ac3" | "eac3" => Self::Dolby(Box::default()),
            "adpcm_ima_qt" => Self::Adpcm(adpcm::Decoder::quicktime(channels, rate)?),
            "adpcm_ima_wav" => {
                let decoder = adpcm::Decoder::ima(channels, rate)?;
                Self::Adpcm(decoder.with_blocks(&track.config))
            }
            "adpcm_ms" => {
                let decoder = adpcm::Decoder::microsoft(channels, rate, &track.config)?;
                Self::Adpcm(decoder.with_blocks(&track.config))
            }
            "alac" => Self::Alac(alac::Decoder::new(&track::alac(track)?)?),
            "flac" => {
                let decoder = flac::Decoder::new(&track.config)?;
                Self::Flac(match track::speakers(track) {
                    Some(speakers) => decoder.with_mask(speakers),
                    None => decoder,
                })
            }
            // Files of old cameras call the second layer MP3. The third one is not for this.
            "mp1" | "mp2" | "mp3" => Self::Layers(Box::default()),
            codec => Self::Plain(Coding::of_track(codec)?),
        })
    }

    fn decode(&mut self, track: &Track, bytes: &[u8]) -> Result<Block, Error> {
        let sound = match self {
            Self::Plain(coding) => return plain(*coding, track, bytes).ok_or(Error::Unsupported),
            Self::Adpcm(decoder) => decoder.decode(bytes)?,
            Self::Alac(decoder) => decoder.decode(bytes)?,
            Self::Dolby(decoder) => decoder.decode(bytes)?,
            Self::Flac(decoder) => decoder.decode(bytes)?,
            Self::Layers(decoder) => decoder.decode(bytes)?,
        };
        let speakers = samples::places(sound.places());
        let channels = u32::try_from(sound.channels.len()).unwrap_or(0);
        let shape = samples::shape(sound.rate, channels, speakers, Depth::Float);
        let parts = sound.channels.iter().map(|(_, samples)| &samples[..]);
        Ok(Block {
            shape: shape.ok_or(Error::Unsupported)?,
            bytes: samples::weave(parts, sound.len()),
        })
    }

    /// The next packet does not follow the last one.
    fn forget(&mut self) {
        match self {
            Self::Adpcm(decoder) => decoder.reset(),
            Self::Dolby(decoder) => decoder.reset(),
            Self::Layers(decoder) => decoder.reset(),
            // None of their packets needs another one.
            Self::Alac(_) | Self::Flac(_) | Self::Plain(_) => {}
        }
    }
}

impl Own {
    /// Begin with a track.
    pub fn open(track: &Track) -> Result<Self, Fault> {
        Ok(Self {
            hand: Hand::new(track).ok_or(Fault::Broken)?,
            made: VecDeque::new(),
        })
    }

    /// The next packet belongs to another track with the same codec.
    fn follow(&mut self, track: &Track) -> Result<(), Fault> {
        // Every packet of the others says what it needs.
        if !matches!(self.hand, Hand::Dolby(_) | Hand::Layers(_)) {
            self.hand = Hand::new(track).ok_or(Fault::Broken)?;
        }
        Ok(())
    }

    fn feed(&mut self, track: &Track, bytes: &[u8], key: i64) -> Result<(), Fault> {
        match self.hand.decode(track, bytes) {
            Ok(block) if block.bytes.is_empty() => {}
            Ok(block) => self.made.push_back(Made::Output(key, block)),
            // The next packet can be fine again, and until then it is quiet.
            Err(Error::Damaged) => {}
            Err(Error::Unsupported) => return Err(Fault::Broken),
        }
        Ok(())
    }
}

impl Foreign {
    /// Open a decoder for a track.
    pub fn open(library: Library, track: &Track) -> Result<Self, Fault> {
        Ok(Self {
            sounds: Sounds::open(library, track).map_err(|_| Fault::Broken)?,
            made: VecDeque::new(),
        })
    }

    fn feed(&mut self, bytes: &[u8], key: i64) -> Result<(), Fault> {
        let parts = self.sounds.decode(bytes, key);
        self.put(parts.map_err(|_| Fault::Broken)?);
        Ok(())
    }

    fn put(&mut self, parts: Vec<Part>) {
        self.made.extend(parts.into_iter().map(|part| {
            let (shape, bytes) = (part.shape, part.bytes);
            Made::Output(part.time, Block { shape, bytes })
        }));
    }

    fn drain(&mut self) {
        let rest = self.sounds.finish();
        self.put(rest);
        self.made.push_back(Made::End);
    }

    fn flush(&mut self) {
        self.sounds.forget();
        self.made.clear();
    }
}

/// Sound that was never compressed.
fn plain(coding: Coding, track: &Track, bytes: &[u8]) -> Option<Block> {
    let speakers = Speakers::usual(track.codec, track.channels as usize);
    let speakers = speakers.map_or(0, |speakers| samples::places(speakers.places()));
    let shape = samples::shape(track.sample_rate, track.channels, speakers, coding.depth())?;
    // Half a frame at the end would shift the channels of everything behind it.
    let frame = coding.size() * track.channels as usize;
    let whole = &bytes[..bytes.len() / frame * frame];
    Some(Block {
        shape,
        bytes: coding.convert(whole),
    })
}

/// Whether a decoder that knows one track knows the other one as well.
fn is_alike(last: &Track, next: &Track) -> bool {
    let shape = |track: &Track| (track.codec, track.sample_rate, track.channels);
    shape(last) == shape(next)
        && last.config == next.config
        && last.records == next.records
        && last.packing == next.packing
}

impl Voice {
    /// Use a decoder on this thread.
    pub fn new(maker: Maker, format: Arc<Format>, tray: Tray, stage: Arc<Stage>) -> Self {
        Self {
            maker: Some(maker),
            format,
            tray,
            stage,
        }
    }
}

impl Decoder for Voice {
    type Output = Block;

    fn join(&self, last: &Format, next: &Packet) -> Join {
        let (last, next) = (&last.track, &next.format.track);
        let is_same = match self.maker {
            // They learned all of this before the first packet.
            Some(Maker::Device(_) | Maker::Ffmpeg(_)) => is_alike(last, next),
            Some(Maker::Own(_)) => last.codec == next.codec,
            None => false,
        };
        if is_same { Join::On } else { Join::Other }
    }

    fn has_room(&mut self) -> Result<bool, Fault> {
        /// More would only wait in memory.
        const ENOUGH: usize = 4;
        match self.maker.as_mut().ok_or(Fault::Broken)? {
            Maker::Device(speech) => speech.machine.has_room(),
            Maker::Own(own) => Ok(own.made.len() < ENOUGH),
            Maker::Ffmpeg(foreign) => Ok(foreign.made.len() < ENOUGH),
        }
    }

    fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault> {
        let track = &packet.format.track;
        let bytes = packet.data.bytes().ok_or(Fault::Broken)?;
        let bytes = unpacked(track, bytes).ok_or(Fault::Broken)?;
        let is_new = self.format.track != *track;
        let fed = match self.maker.as_mut().ok_or(Fault::Broken)? {
            Maker::Device(speech) => {
                if is_new {
                    let setup = Setup::new(track, &bytes, speech.level);
                    speech.machine.follow(setup.ok_or(Fault::Broken)?);
                }
                // Every packet of sound can be the first one.
                speech.machine.feed(&bytes, key, Flags::KEY)
            }
            Maker::Own(own) => {
                let is_other = is_new && !is_alike(&self.format.track, track);
                let ready = if is_other { own.follow(track) } else { Ok(()) };
                let fed = ready.and_then(|()| own.feed(track, &bytes, key));
                fed.inspect_err(|_| self.stage.cannot_decode(Choice::Own.name(), track))
            }
            Maker::Ffmpeg(foreign) => {
                let fed = foreign.feed(&bytes, key);
                fed.inspect_err(|_| self.stage.cannot_decode(Choice::Ffmpeg.name(), track))
            }
        };
        self.format = packet.format.clone();
        fed
    }

    fn drain(&mut self) -> Result<(), Fault> {
        match self.maker.as_mut().ok_or(Fault::Broken)? {
            Maker::Device(speech) => speech.machine.drain(),
            Maker::Own(own) => {
                own.made.push_back(Made::End);
                Ok(())
            }
            Maker::Ffmpeg(foreign) => {
                foreign.drain();
                Ok(())
            }
        }
    }

    fn flush(&mut self) -> Result<(), Fault> {
        match self.maker.as_mut().ok_or(Fault::Broken)? {
            Maker::Device(speech) => speech.machine.flush(),
            Maker::Own(own) => {
                own.hand.forget();
                own.made.clear();
                Ok(())
            }
            Maker::Ffmpeg(foreign) => {
                foreign.flush();
                Ok(())
            }
        }
    }

    fn next(&mut self) -> Result<Option<Made<Block>>, Fault> {
        match self.maker.as_mut().ok_or(Fault::Broken)? {
            Maker::Device(speech) => speech.next(&self.format.track),
            Maker::Own(own) => Ok(own.made.pop_front()),
            Maker::Ffmpeg(foreign) => Ok(foreign.made.pop_front()),
        }
    }

    fn interval(&self) -> Option<Duration> {
        match self.maker.as_ref()? {
            Maker::Device(speech) => speech.machine.interval(),
            Maker::Own(_) | Maker::Ffmpeg(_) => None,
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        // That can take a while, and nobody should wait for it.
        if let Some(Maker::Device(speech)) = self.maker.take() {
            self.tray.put(move || drop(speech));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::tests::song;

    /// The descriptions of two codecs with 44.1 kHz, two channels and 16 bits.
    const FLAC: &[u8; 34] = b"\x10\0\x10\0\0\0\0\0\0\0\x0a\xc4\x42\xf0\0\0\0\0\
        \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
    const ALAC: &[u8; 24] = b"\0\0\x10\0\0\x10\x28\x0a\x0e\x02\0\xff\0\0\0\0\0\0\0\0\0\0\xac\x44";

    #[test]
    fn each_codec_has_its_decoder() {
        let opens = |codec, config: &[u8]| Own::open(&song(codec, config)).is_ok();
        for codec in ["ac3", "eac3", "mp1", "mp2", "mp3", "pcm_s16le", "pcm_f64be"] {
            assert!(opens(codec, &[]), "{codec}");
        }
        for codec in ["adpcm_ima_qt", "adpcm_ima_wav", "adpcm_ms"] {
            assert!(opens(codec, &[]), "{codec}");
        }
        assert!(opens("flac", FLAC));
        assert!(opens("alac", ALAC));
        // Its description is cut off.
        assert!(!opens("flac", &FLAC[..20]));
        assert!(!opens("alac", &[]));
        assert!(!opens("aac", &[]));
    }

    #[test]
    fn a_decoder_follows_its_track() {
        let mut track = song("adpcm_ima_wav", &[]);
        let mut own = Own::open(&track).unwrap();
        let shape = |own: &mut Own, track: &Track| {
            own.feed(track, &[0; 16], 7).unwrap();
            let Some(Made::Output(7, block)) = own.made.pop_front() else {
                panic!("nothing came out");
            };
            (
                block.shape.rate.get(),
                block.shape.channels,
                block.bytes.len(),
            )
        };
        // The head of a channel has four bytes and one sample, and each byte behind it has two.
        // They come out with four bytes each.
        assert_eq!(shape(&mut own, &track), (48_000, 2, (1 + 8) * 2 * 4));
        track.channels = 1;
        track.sample_rate = 22_050;
        own.follow(&track).unwrap();
        assert_eq!(shape(&mut own, &track), (22_050, 1, (1 + 24) * 4));
    }

    #[test]
    fn the_third_layer_is_for_somebody_else() {
        let track = song("mp3", &[]);
        let mut own = Own::open(&track).unwrap();
        // The first bytes say which layer it is.
        let mut frame = [0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
        assert!(own.feed(&track, &frame, 0).is_err());
    }

    #[test]
    fn a_file_says_where_the_channels_of_flac_play() {
        let mut track = song("flac", FLAC);
        // Behind the listener, in the way of QuickTime with the bits of a WAV file.
        let layout = [0, 1 << 16, 0x30, 0].map(u32::to_be_bytes).concat();
        track.records.push((*b"chan", layout));
        assert_eq!(track::speakers(&track), Some(0x30));
        assert!(Own::open(&track).is_ok());
        track.records[0].1[6] = 9;
        assert_eq!(track::speakers(&track), None);
    }

    #[test]
    fn a_damaged_packet_is_quiet() {
        let track = song("mp2", &[]);
        let mut own = Own::open(&track).unwrap();
        own.feed(&track, &[0xff, 0xfd, 0xff], 0).unwrap();
        assert!(own.made.is_empty());
    }
}
