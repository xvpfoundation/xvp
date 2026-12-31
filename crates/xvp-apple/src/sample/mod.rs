//! Turns the packets of a player into the sample buffers of Core Media, and tells what
//! this device decodes.
//!
//! The system decodes and shows. It gets the media as it came from the network: a buffer
//! refers to the download, which stays in memory until the last buffer of it is gone.

mod ac3;
mod bits;
mod decodes;
mod descriptor;
mod drawn;
mod picture;
mod sound;
mod speakers;
mod system;
#[cfg(test)]
pub(crate) mod tests;
mod turn;

use crate::equalizer::Gains;
pub use decodes::{ask_ahead, decodes};
use picture::{Form, Picture};
use sound::Sound;
use std::{borrow::Cow, ffi::c_void};
use system::*;
pub use turn::{Frames, Next, Trouble, Upright};
use xvp_core::{
    file::{Kind, Packing},
    time::Time,
};
use xvp_native::playback::{Packet, Piece};

/// How much sound makes one buffer at the most.
const LONGEST: Time = Time::from_millis(500);
/// Packets in a row can state times that are this far apart. No ear hears it, but a gap
/// of that size it does.
const NEAR: Time = Time::from_millis(2);
/// More parts than any picture has.
const MOST_UNITS: usize = 1024;
/// Packets are no shorter than a millisecond, unless a file means harm.
const MOST_PACKETS: usize = 500;

/// One reference to a `CMSampleBuffer`.
pub struct SampleBuffer(Owned<Sample>);

impl SampleBuffer {
    /// The object with its reference, which the caller releases.
    pub fn into_raw(self) -> *mut c_void {
        self.0.into_raw()
    }
}

/// Makes the buffers for the outputs of one player.
#[derive(Default)]
pub struct Buffers {
    // The last format of each output, by its number.
    picture: Option<(u32, Picture)>,
    sound: Option<(u32, Sound)>,
    gains: Gains,
    // Where the last sound ended.
    end: Option<Time>,
    /// Another source plays until then, so nobody hears what comes before.
    pub floor: Option<Time>,
}

impl Buffers {
    /// Set the equalizer gains for subsequent audio buffers.
    pub fn equalize(&mut self, gains: Gains) {
        self.gains = gains;
    }

    /// Whether `next` can go into one buffer with the packets that precede it. Pictures
    /// each have their own, and sound is easier on the device by the half second.
    pub fn joins(&mut self, held: &[Packet], next: &Packet) -> bool {
        let (Some(first), Some(last)) = (held.first(), held.last()) else {
            return true;
        };
        if next.format.track.kind != Kind::Audio || next.format.number != first.format.number {
            return false;
        }
        let Some(sound) = self.know(first) else {
            return false;
        };
        // Look ahead without advancing the Vorbis decoder's block history.
        let mut previous = if first.fresh { None } else { sound.previous };
        let (mut all, mut length) = (Time::ZERO, Time::ZERO);
        for packet in held {
            let Some(duration) = sound.length(packet, &mut previous) else {
                return false;
            };
            length = duration;
            all += duration;
        }
        !next.fresh
            && held.len() < MOST_PACKETS
            // What only the decoder needs is cut off at the start.
            && (next.shown || !last.shown)
            // A short packet is the end of a recording, and it is cut off there.
            && spare(last, length) == Time::ZERO
            // From the start, or small differences would add up.
            && (first.present + all).is_near(next.present, tolerance(next))
            && all + length <= LONGEST
    }

    /// Whether nobody needs a picture: no viewer, and no picture after it. A decoder does not
    /// leave it out by itself.
    pub fn is_spare(&self, packet: &Packet) -> bool {
        let known = self.picture.as_ref();
        let known = known.filter(|(number, _)| !packet.shown && *number == packet.format.number);
        let data = known.and_then(|_| unpacked(packet));
        known
            .zip(data)
            .is_some_and(|((_, picture), data)| picture.is_spare(&data))
    }

    /// Make a buffer from one picture, or from sound for which [`Self::joins`] holds.
    /// None if the system has no way to describe the format, or if a packet is damaged.
    pub fn wrap(&mut self, packets: &[Packet]) -> Option<SampleBuffer> {
        let (first, rest) = packets.split_first()?;
        let mut sample = match first.format.track.kind {
            Kind::Video if rest.is_empty() => self.picture(first)?,
            Kind::Audio => self.sound(first, packets)?,
            _ => return None,
        };
        if first.fresh {
            sample.attach(
                kCMSampleBufferAttachmentKey_ResetDecoderBeforeDecoding,
                &kCFBooleanTrue,
            );
        }
        Some(SampleBuffer(sample))
    }

    fn picture(&mut self, packet: &Packet) -> Option<Owned<Sample>> {
        let number = packet.format.number;
        let known = self.picture.as_ref();
        let known = known.filter(|(known, _)| *known == number);
        if known.is_none() || packet.key {
            let data = unpacked(packet)?;
            if known.is_none_or(|(_, picture)| picture.is_outdated(&data, packet.fresh)) {
                self.picture = Some((number, Picture::new(&packet.format.track, &data)?));
            }
        }
        let (_, picture) = self.picture.as_ref()?;
        let mut block = Owned::<Block>::empty(2)?;
        match picture.form {
            Form::Plain => add(&mut block, packet)?,
            Form::Bare => {
                let size = u32::try_from(packet.data.size).ok()?.checked_add(8)?;
                block.give([size.to_be_bytes(), *b"icpf"].concat())?;
                add(&mut block, packet)?;
            }
            Form::Marked if packet.format.track.packing == Packing::Plain => {
                let data = &packet.data;
                for (count, unit) in picture::marks(data.bytes()?).enumerate() {
                    if count == MOST_UNITS {
                        return None;
                    }
                    block.give(u32::try_from(unit.len()).ok()?.to_be_bytes().to_vec())?;
                    block.share(&Piece {
                        whole: data.whole.clone(),
                        offset: data.offset + unit.start,
                        size: unit.len(),
                    })?;
                }
            }
            Form::Marked => return None,
        }
        let timing = Timing {
            decode: Moment::new(packet.decode),
            ..Timing::new(packet.present, packet.duration)
        };
        let mut sample = Owned::<Sample>::picture(&block, &picture.description, &timing)?;
        if packet.key {
            sample.mark(kCMSampleAttachmentKey_DependsOnOthers, kCFBooleanFalse);
        } else {
            sample.mark(kCMSampleAttachmentKey_NotSync, kCFBooleanTrue);
            sample.mark(kCMSampleAttachmentKey_DependsOnOthers, kCFBooleanTrue);
        }
        if !packet.shown {
            sample.mark(kCMSampleAttachmentKey_DoNotDisplay, kCFBooleanTrue);
        } else if packet.at_once {
            // It replaces all pictures that the renderer has, so there must be none.
            sample.mark(kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue);
        }
        Some(sample)
    }

    /// Core Audio can accept FLAC but reject the block size in its stream info.
    /// That configuration applies to every packet on the track.
    pub fn rejects_flac(&mut self, packet: &Packet) -> bool {
        packet.format.track.codec == "flac" && self.know(packet).is_none()
    }

    // Describe a track of sound, unless it is the last one.
    fn know(&mut self, packet: &Packet) -> Option<&mut Sound> {
        let number = packet.format.number;
        if self
            .sound
            .as_ref()
            .is_none_or(|(known, _)| *known != number)
        {
            let sound = Sound::new(&packet.format.track, &unpacked(packet)?)?;
            self.sound = Some((number, sound));
        }
        self.sound.as_mut().map(|(_, sound)| sound)
    }

    fn sound(&mut self, first: &Packet, packets: &[Packet]) -> Option<Owned<Sample>> {
        let (end, floor) = (self.end.take(), self.floor);
        let gains = self.gains;
        let sound = self.know(first)?;
        let mut previous = if first.fresh { None } else { sound.previous };
        let mut block = Owned::<Block>::empty(packets.len())?;
        let mut parts = Vec::with_capacity(packets.len());
        // How far it is, in bytes and in samples.
        let (mut at, mut frames, mut hidden, mut last) = (0, 0, 0, 0);
        for packet in packets {
            if packet.format.number != first.format.number {
                return None;
            }
            let data = unpacked(packet)?;
            last = sound.frames(&data, &mut previous)?;
            parts.push(Packed {
                offset: at,
                frames: if sound.is_steady() { 0 } else { last },
                size: data.len().try_into().ok()?,
            });
            at += i64::try_from(data.len()).ok()?;
            frames += i64::from(last);
            if !packet.shown {
                hidden = frames;
            }
            add(&mut block, packet)?;
        }
        // Containers round their times. Buffers that follow each other do so exactly, or
        // each border would be a small click.
        let near = |end: &Time| !first.fresh && end.is_near(first.present, tolerance(first));
        let clock = sound.clock;
        let start = sound.nearest(end.filter(near).unwrap_or(first.present));
        if let Some(floor) = floor {
            hidden = hidden.max((sound.nearest(floor) - start).min(frames));
        }
        let moment = |frames| Moment::tick(frames, clock);
        let changed = sound.changed(packets, gains, moment(start));
        let description = &sound.description;
        let mut sample = if let Some(changed) = changed {
            changed
        } else if sound.is_plain() {
            let count = frames.try_into().ok()?;
            Owned::<Sample>::plain(&block, description, moment(start), count)?
        } else {
            Owned::<Sample>::packets(&block, description, moment(start), &parts)?
        };
        sound.previous = previous;
        self.end = Some(clock.time(start + frames));
        if hidden > 0 {
            sample.trim(
                kCMSampleBufferAttachmentKey_TrimDurationAtStart,
                moment(hidden),
            )?;
        }
        let spare = clock.floor(spare(packets.last()?, clock.time(last)));
        if spare > 0 {
            sample.trim(
                kCMSampleBufferAttachmentKey_TrimDurationAtEnd,
                moment(spare),
            )?;
        }
        Some(sample)
    }
}

/// How much of a packet comes after the end of the recording, if it lasts this long.
fn spare(packet: &Packet, length: Time) -> Time {
    let spare = length - packet.duration;
    if packet.shown && packet.duration > Time::ZERO && spare > tolerance(packet) {
        spare
    } else {
        Time::ZERO
    }
}

/// By how much the stated times of sound can be off without a gap in it.
fn tolerance(packet: &Packet) -> Time {
    const MOST: Time = Time::from_millis(20);
    let rounding = packet.format.track.rounding();
    Time::from_micros((2. * rounding) as i64).clamp(NEAR, MOST)
}

/// The bytes that a decoder gets. Only a file that shortens its packets needs a copy.
fn unpacked(packet: &Packet) -> Option<Cow<'_, [u8]>> {
    let data = packet.data.bytes()?;
    match &packet.format.track.packing {
        Packing::Plain => Some(data.into()),
        Packing::Prefix(prefix) => Some([prefix, data].concat().into()),
        Packing::Zlib | Packing::Lines(_) | Packing::Transport(_) | Packing::Latm => None,
    }
}

/// Add what the file leaves out in front of a packet.
fn lead(block: &mut Owned<Block>, packet: &Packet) -> Option<()> {
    match &packet.format.track.packing {
        Packing::Prefix(prefix) if !prefix.is_empty() => block.give(prefix.clone()),
        _ => Some(()),
    }
}

fn add(block: &mut Owned<Block>, packet: &Packet) -> Option<()> {
    lead(block, packet)?;
    block.share(&packet.data)
}
