//! Frames of sound from a sender that never stops, such as a radio station.
//!
//! Nobody can go back in what it sends, and the first bytes can lie in the middle of a
//! frame. So this takes the bytes as they come and gives the frames that are complete. It
//! believes in frames once several of them follow each other, and finds them again behind
//! whatever is damaged. A station can go over to another format at any time.

use super::head::{HEAD, Role, Sound};
use crate::file::{Kind, Track};
use crate::transmux::{aac_layers, eac3_channels, id3_size};

/// So many frames in a row are no accident.
const PROOF: usize = 4;
/// How many units of AAC show what its layers are.
const UNITS: usize = 16;

/// One frame among the bytes of a [`Run`], without its head if the decoder wants none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Where it starts.
    pub offset: usize,
    /// How many bytes it has.
    pub size: usize,
    /// How many samples each channel has.
    pub samples: u32,
}

/// Frames that follow each other in one format.
#[derive(Clone, Debug)]
pub struct Run {
    /// What decodes them, if that is not the same as before.
    pub track: Option<Track>,
    /// How many of the samples of a unit take a second.
    pub rate: u32,
    /// The bytes as they came.
    pub bytes: Vec<u8>,
    /// The frames, in order.
    pub units: Vec<Unit>,
}

/// Finds the frames of sound in bytes that never end. It takes them as they come, and gives
/// the frames that are complete.
#[derive(Default)]
pub struct Passing {
    bytes: Vec<u8>,
    /// How much of what comes next is a tag.
    skip: usize,
    /// The format of the last frames, and whether the next bytes go on with it.
    sound: Option<Sound>,
    found: bool,
    /// The format that nobody was told of yet.
    track: Option<Track>,
    strange: usize,
}

/// What is at a place.
enum Next {
    Unit(Unit, usize),
    /// Something that nobody hears.
    Other(usize),
    /// More bytes have to tell.
    Wait,
    /// No frame of this kind.
    Lost,
}

impl Passing {
    /// Take in the next bytes.
    pub fn push(&mut self, bytes: &[u8]) {
        let skipped = self.skip.min(bytes.len());
        self.skip -= skipped;
        self.bytes.extend_from_slice(&bytes[skipped..]);
    }

    /// The next frames that are complete, up to a change of the format. Ask again until
    /// there are none.
    pub fn take(&mut self) -> Option<Run> {
        loop {
            if !self.found && !self.find() {
                return None;
            }
            let sound = self.sound?;
            let (units, end) = self.walk(&sound);
            let rest = self.bytes.split_off(end);
            let bytes = std::mem::replace(&mut self.bytes, rest);
            if !units.is_empty() {
                self.strange = 0;
                return Some(Run {
                    track: self.track.take(),
                    rate: sound.rate,
                    bytes,
                    units,
                });
            }
            if self.found {
                return None;
            }
        }
    }

    /// How many bytes came since the last frame that belong to none.
    pub fn strange(&self) -> usize {
        self.strange
    }

    /// Whatever comes next does not go on where the last bytes ended.
    pub fn cut(&mut self) {
        self.bytes.clear();
        (self.skip, self.found) = (0, false);
    }

    /// Go through the frames that are here. The number says where the last one ends.
    fn walk(&mut self, sound: &Sound) -> (Vec<Unit>, usize) {
        let (mut units, mut at) = (Vec::new(), 0);
        loop {
            match next(sound, &self.bytes[at..]) {
                Next::Unit(unit, size) => {
                    units.push(Unit {
                        offset: at + unit.offset,
                        ..unit
                    });
                    at += size;
                }
                Next::Other(size) => at += size,
                Next::Wait => break,
                Next::Lost => {
                    self.found = false;
                    break;
                }
            }
        }
        (units, at)
    }

    /// Drop everything before the next place where several frames follow each other. False
    /// if there is none yet.
    fn find(&mut self) -> bool {
        let mut at = 0;
        let found = loop {
            let data = &self.bytes[at..];
            if data.len() <= HEAD + 1 {
                break None;
            }
            if let Some(size) = id3_size(data) {
                // A picture can be in there, which is no reason to give up.
                self.skip = size.saturating_sub(data.len());
                self.bytes.drain(..at + size.min(data.len()));
                at = 0;
                continue;
            }
            match self.begins(data) {
                Some(Some(found)) => break Some(found),
                Some(None) => at += 1,
                None => break None,
            }
        };
        self.strange += at;
        self.bytes.drain(..at);
        let Some((sound, track)) = found else {
            return false;
        };
        (self.sound, self.found) = (Some(sound), true);
        self.track = track.or(self.track.take());
        true
    }

    /// Whether frames begin here, and their format if it is another one. None if more bytes
    /// have to tell.
    fn begins(&self, data: &[u8]) -> Option<Option<(Sound, Option<Track>)>> {
        let Some(sound) = Sound::new(data) else {
            return Some(None);
        };
        let is_known = self.sound == Some(sound);
        let wanted = if sound.config.is_some() && !is_known {
            UNITS
        } else {
            PROOF
        };
        let (mut at, mut count) = (0, 0);
        while count < wanted {
            let head = data.get(at..).filter(|data| data.len() >= HEAD)?;
            let Some(frame) = sound.read(head) else {
                return Some(None);
            };
            at += frame.size as usize;
            count += usize::from(frame.role == Role::Main);
        }
        if is_known {
            return Some(Some((sound, None)));
        }
        let track = describe(&sound, data.get(..at)?);
        Some(track.map(|track| (sound, Some(track))))
    }
}

/// What the start of these bytes is.
fn next(sound: &Sound, data: &[u8]) -> Next {
    if data.len() < HEAD {
        return Next::Wait;
    }
    let Some(frame) = sound.read(data) else {
        return Next::Lost;
    };
    let mut end = frame.size as usize;
    if sound.codec == "eac3" {
        // More channels can follow.
        loop {
            let Some(data) = data.get(end..).filter(|data| data.len() >= HEAD) else {
                return Next::Wait;
            };
            let role = Role::More;
            match sound.read(data).filter(|frame| frame.role == role) {
                Some(frame) => end += frame.size as usize,
                None => break,
            }
        }
    }
    if data.len() < end {
        return Next::Wait;
    }
    let after = &data[end..];
    let is_end = after.len() > HEAD + 1
        && sound.read(after).is_none()
        && Sound::new(after).is_none()
        && id3_size(after).is_none();
    if is_end {
        // Its head lies about its length, or it is damaged.
        return Next::Lost;
    }
    if frame.role != Role::Main {
        return Next::Other(end);
    }
    let offset = frame.head as usize;
    let unit = Unit {
        offset,
        size: end - offset,
        samples: frame.samples,
    };
    Next::Unit(unit, end)
}

/// What the decoder has to know, from the first frames.
fn describe(sound: &Sound, data: &[u8]) -> Option<Track> {
    let mut track = Track::new(Kind::Audio, sound.rate);
    (track.codec, track.sample_rate) = (sound.codec, sound.rate);
    let frame = sound.read(data)?;
    track.channels = frame.channels;
    if let Some(config) = sound.config {
        let (mut units, mut at) = (Vec::new(), 0);
        while let Some(rest) = data.get(at..)
            && let Some(frame) = sound.read(rest)
            && let Some(unit) = rest.get(frame.head as usize..frame.size as usize)
        {
            units.push(unit);
            at += frame.size as usize;
        }
        let layers = aac_layers(&config, &units);
        track.config = [&config[..], &layers].concat();
        let config = track.config.clone();
        track.describe_aac(&config)?;
    }
    if let Next::Unit(_, size) = next(sound, data)
        && sound.codec == "eac3"
    {
        track.channels = eac3_channels(&data[..size]).unwrap_or(track.channels);
    }
    Some(track)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of MP3 with 128 kbit/s that has a number in it.
    fn song(number: u32, rate: u8) -> Vec<u8> {
        let size = if rate == 0 { 417 } else { 384 };
        let mut frame = vec![0xff, 0xfb, 0x90 | rate << 2, 0xc0];
        frame.extend(number.to_be_bytes());
        frame.resize(size, 7);
        frame
    }

    fn songs(numbers: std::ops::Range<u32>, rate: u8) -> Vec<u8> {
        numbers.flat_map(|number| song(number, rate)).collect()
    }

    /// The numbers of the frames, and how often the format changed.
    fn hear(parts: impl Iterator<Item = Vec<u8>>) -> (Vec<u32>, Vec<u32>) {
        let mut passing = Passing::default();
        let (mut numbers, mut rates) = (Vec::new(), Vec::new());
        for part in parts {
            passing.push(&part);
            while let Some(run) = passing.take() {
                rates.extend(run.track.map(|track| track.sample_rate));
                for unit in run.units {
                    assert_eq!(unit.samples, 1152);
                    let data = &run.bytes[unit.offset..][..unit.size];
                    numbers.push(u32::from_be_bytes(data[4..8].try_into().unwrap()));
                }
            }
        }
        (numbers, rates)
    }

    #[test]
    fn frames_come_out_whole_however_the_bytes_arrive() {
        let bytes = songs(0..200, 0);
        for size in [1, 7, 416, 417, 418, 5_000, bytes.len()] {
            let parts = bytes.chunks(size).map(<[u8]>::to_vec);
            let (numbers, rates) = hear(parts);
            assert_eq!(numbers, (0..200).collect::<Vec<_>>(), "{size}");
            assert_eq!(rates, [44_100]);
        }
    }

    #[test]
    fn a_station_can_begin_anywhere_and_change_its_format() {
        let bytes = [&songs(0..50, 0)[100..], &songs(50..90, 1)].concat();
        let (numbers, rates) = hear([bytes].into_iter());
        assert_eq!(numbers, (1..90).collect::<Vec<_>>());
        assert_eq!(rates, [44_100, 48_000]);
    }

    #[test]
    fn it_goes_on_behind_what_is_damaged_in_the_same_format() {
        let mut bytes = songs(0..100, 0);
        bytes[417 * 40..417 * 41].fill(0xff);
        // A tag with a picture is in the middle.
        let tag = [&b"ID3\x04\0\0\0\x05\0\0"[..], &[0xff; 5 << 14]].concat();
        bytes.splice(417 * 70..417 * 70, tag);
        for size in [100, 100_000] {
            let parts = bytes.chunks(size).map(<[u8]>::to_vec);
            let (numbers, rates) = hear(parts);
            assert!(numbers.len() >= 98, "{numbers:?}");
            assert!(numbers.is_sorted() && numbers.ends_with(&[99]));
            assert_eq!(rates, [44_100]);
        }
    }

    #[test]
    fn what_is_no_sound_counts() {
        let mut passing = Passing::default();
        passing.push(&[0x47; 70_000]);
        assert!(passing.take().is_none());
        assert!(passing.strange() > 65_536);
    }
}
