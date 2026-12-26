//! Make samples of the frames of sound in a transport stream or in a file of nothing but
//! sound. Each packet states the time of the first frame that starts in it.
//!
//! A browser gets only what is beyond doubt, which is whole frames without a hole.
//! Without another demuxer, frames may also run on into the next packet.

use super::ts::Pes;
use super::{Audio, Codec, Sample, id3};
use std::borrow::Cow;

/// A millisecond, which is what a source clock can round.
const ROUNDING: u64 = 90;
/// Frames in a segment, and in one that nobody else converts: more than an hour.
const MAX_FRAMES: usize = 4096;
const MAX_ALONE: usize = 1 << 18;

/// What a frame says at its start.
#[derive(Clone, Copy)]
pub(super) struct Header {
    /// Whatever a decoder cannot change on its way.
    pub format: u32,
    /// Bytes, with the header.
    pub size: usize,
}

/// A frame for the decoder.
pub(super) struct Frame<'a> {
    pub bytes: Cow<'a, [u8]>,
    /// Samples per second.
    pub rate: u32,
    /// How many of them each channel gets.
    pub samples: u32,
    /// Whether it belongs to the sample before it.
    pub joins: bool,
}

/// What a track says about its sound.
pub(super) struct About {
    pub codec: Codec,
    pub channels: u16,
    /// Samples in a unit.
    pub unit: u32,
    pub config: Vec<u8>,
}

/// How one kind of sound marks its frames.
pub(super) trait Framing {
    /// Whether the caller feeds its own decoders. A constant, so that a browser does not
    /// download what it never uses.
    const FREE: bool;
    /// Bytes that a header needs.
    const HEADER: usize;
    fn header(&self, data: &[u8]) -> Option<Header>;
    /// Open a whole frame. None if the caller cannot use it.
    fn open<'a>(&mut self, frame: &'a [u8]) -> Option<Frame<'a>>;
    fn describe(self, samples: &[Sample]) -> Option<About>;
}

// Where the first frame starts, if the last one of the segment before runs on into this
// one. What is behind it proves that it is one.
pub(super) fn resume<F: Framing>(
    framing: &F,
    data: &[u8],
    format: Option<u32>,
    free: bool,
) -> Option<usize> {
    (0..data.len()).find(|&at| {
        framing.header(&data[at..]).is_some_and(|header| {
            let next = data[at..].get(header.size..).unwrap_or_default();
            let known = format.is_none_or(|format| format == header.format);
            known && proves(framing, next, header.format, free)
        })
    })
}

// Whether what lies behind a frame proves that it is one: another header does. If the
// caller feeds its own decoders, so does the end of the data.
fn proves<F: Framing>(framing: &F, next: &[u8], format: u32, free: bool) -> bool {
    let follows = framing.header(next).map(|next| next.format) == Some(format);
    follows || (free && next.len() < F::HEADER)
}

/// Counts samples from a time that the stream states. Adding up rounded durations would
/// add up their errors, especially at 44.1 kHz.
struct Clock {
    rate: u32,
    /// In 90,000ths of a sample.
    start: u64,
    count: u64,
}

fn ticks(time: u64) -> u64 {
    (time + 45_000) / 90_000
}

/// Read the sound of a track.
pub(super) fn parse<F: Framing>(packets: Vec<Pes>, mut framing: F, alone: bool) -> Option<Audio> {
    let most = if alone { MAX_ALONE } else { MAX_FRAMES };
    let mut format = None;
    let mut clock = None::<Clock>;
    let mut samples = Vec::<Sample>::new();
    // Whether the last frame was left out, and with it what joins it.
    let mut lost = true;
    let mut rest = Vec::new();
    // The time of the frame at its start, if its packet states that.
    let mut early = None;
    for (index, packet) in packets.into_iter().enumerate() {
        if !F::FREE && (packet.pts != packet.dts || packet.bytes.is_empty()) {
            return None;
        }
        let begun = rest.len();
        let data = if begun == 0 {
            packet.bytes
        } else {
            rest.extend_from_slice(&packet.bytes);
            std::mem::take(&mut rest)
        };
        let mut told = packet.times == 0;
        let mut pos = 0;
        if index == 0 && alone && !F::FREE && framing.header(&data).is_none() {
            pos = resume(&framing, &data, None, false)?;
        }
        while pos < data.len() {
            let left = &data[pos..];
            if F::FREE
                && let Some(tag) = id3::size(left)
            {
                pos = pos.saturating_add(tag);
                continue;
            }
            let header = framing.header(left);
            let Some(whole) = header.filter(|header| header.size <= left.len()) else {
                // Its end comes with the next packet, or not at all.
                if alone && (left.len() < F::HEADER || header.is_some()) {
                    if F::FREE && pos >= begun {
                        early = (!told).then_some(packet.pts);
                    }
                    rest = left.to_vec();
                    break;
                }
                // Damage costs a decoder no more than what is damaged.
                let skip = F::FREE.then(|| resume(&framing, &left[1..], format, true))?;
                pos = skip.map_or(data.len(), |skip| pos + 1 + skip);
                continue;
            };
            if *format.get_or_insert(whole.format) != whole.format || samples.len() >= most {
                return None;
            }
            let at = pos;
            pos += whole.size;
            let Some(frame) = framing.open(&left[..whole.size]) else {
                if F::FREE {
                    continue;
                }
                return None;
            };
            // The timestamp belongs to the first frame that starts in the packet. Damage and
            // other sound can look like half a frame.
            let stated = if at >= begun {
                (!told).then_some(packet.pts)
            } else {
                let proven = proves(&framing, &data[pos..], whole.format, true);
                early.take().filter(|_| proven)
            };
            if let Some(stated) = stated.filter(|_| !frame.joins) {
                told |= at >= begun;
                let found = stated * u64::from(frame.rate);
                let clock = clock.get_or_insert(Clock {
                    rate: frame.rate,
                    start: found,
                    count: 0,
                });
                // Compare every PES to the original anchor. A millisecond source
                // clock can round packet boundaries.
                let off = found.abs_diff(clock.start + clock.count * 90_000);
                if off > ROUNDING * u64::from(frame.rate) && !alone {
                    return None;
                }
                // Half a frame is still an unsteady clock. More is a gap.
                if off > u64::from(frame.samples / 2) * 90_000 {
                    (clock.start, clock.count) = (found, 0);
                }
            }
            // Without any time so far, nobody knows when to play it.
            let Some(clock) = &mut clock else { continue };
            if clock.rate != frame.rate {
                return None;
            }
            let time = ticks(clock.start) + clock.count;
            clock.count += u64::from(frame.samples);
            let last = samples.last_mut();
            if frame.joins {
                if let Some(last) = last.filter(|_| !lost) {
                    last.bytes.extend_from_slice(&frame.bytes);
                    last.duration += frame.samples;
                }
                continue;
            }
            lost = false;
            // The one before ends where this one starts, also at a gap.
            if let Some(last) = last
                && last.dts + u64::from(last.duration) != time
            {
                if time > last.dts {
                    last.duration = u32::try_from(time - last.dts).ok()?;
                } else if F::FREE {
                    lost = true; // It was heard already.
                    continue;
                } else {
                    return None;
                }
            }
            samples.push(Sample {
                dts: time,
                pts: time,
                duration: frame.samples,
                key: true,
                bytes: frame.bytes.into_owned(),
            });
        }
    }
    let clock = clock?;
    let rate = clock.rate;
    let next = (clock.start + clock.count * 90_000) / u64::from(rate);
    let about = framing.describe(&samples)?;
    (!samples.is_empty()).then_some(Audio {
        codec: about.codec,
        rate,
        channels: about.channels,
        unit: about.unit,
        config: about.config,
        samples,
        rest: F::FREE.then_some((next, rest)),
    })
}
