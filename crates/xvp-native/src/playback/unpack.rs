//! Turns downloaded media into packets for the outputs.

use super::{Format, Lane, Packet, Piece, index, source::Outbox};
use std::{collections::VecDeque, sync::Arc};
use xvp_core::{
    adaptive::smooth,
    file::{Kind, Track},
    fragment::{Header, Sample, is_whole},
    time::Time,
    transmux::{Accepts, Fragment, Refusal, is_packed_audio, packed_audio, transport_stream_with},
};

pub(super) use xvp_core::transmux::Past;

/// How many formats to remember. A stream with more of them repeats some that are new
/// to the output anyway.
const FORMATS: usize = 64;
/// Clocks and lists round.
const ROUNDING: Time = Time::from_millis(2);
/// More than the longest packet of sound. A segment starts with a whole one.
const SEAM: Time = Time::from_millis(100);
/// Transport streams consist of packets with this size, which begin with this byte.
const PACKET: usize = 188;
const SYNC: u8 = 0x47;

/// Why media cannot be unpacked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    /// It is not what was asked for, or not all of it.
    Damaged,
    /// Its pictures need headers from an earlier segment. These bytes can be tried again
    /// with them.
    Headless(Vec<u8>),
    /// All of it seems to be here, but nothing in this player reads it.
    Unknown,
}

/// Media as streamed MP4.
#[derive(Debug)]
pub(super) struct Unpacked {
    pub bytes: Vec<u8>,
    /// What follows it with a setup of its own, because the pictures changed.
    pub more: Vec<Vec<u8>>,
    /// Where it starts, if it was converted. Its own clock then says something else.
    pub origin: Option<Time>,
    /// Whether it says when it starts. If not, its clock counts from there.
    pub timed: bool,
    /// What it leaves for the next, if it was something else. Then it has a setup of its
    /// own.
    pub past: Option<Past>,
}

impl From<(Fragment, Past)> for Unpacked {
    fn from((converted, past): (Fragment, Past)) -> Self {
        let mut bytes = converted.bytes;
        let changes = converted.changes.into_iter().rev();
        let mut more: Vec<_> = changes.map(|at| bytes.split_off(at)).collect();
        more.reverse();
        Self {
            bytes,
            more,
            origin: Time::from_seconds(converted.origin).filter(|_| converted.timed),
            timed: converted.timed,
            past: Some(past),
        }
    }
}

/// Whether this can only be a transport stream.
pub(super) fn is_transport_stream(bytes: &[u8]) -> bool {
    bytes.first() == Some(&SYNC)
}

/// What a header of its own, or some segment, says about a transport stream.
pub(super) fn read_past(bytes: &[u8]) -> Option<Past> {
    Past::read(bytes, Accepts::ALL)
}

/// Bring a segment into the form of streamed MP4. Smooth Streaming leaves things out
/// that only the address says, and others what earlier segments said.
///
/// Everything that can be converted is accepted. An output that has no decoder for it
/// says so, which tells the viewer more than silence.
pub(super) fn unpack(
    bytes: Vec<u8>,
    smooth: Option<&str>,
    past: &Past,
) -> Result<Unpacked, Trouble> {
    if is_transport_stream(&bytes) {
        // Half a packet at the end means that more of them are missing.
        let rest = bytes.len() % PACKET;
        if rest > 0 && bytes[bytes.len() - rest] == SYNC {
            return Err(Trouble::Damaged);
        }
        return match transport_stream_with(&bytes, Accepts::ALL, past) {
            Ok(converted) => Ok(converted.into()),
            Err(Refusal::Headless) => Err(Trouble::Headless(bytes)),
            Err(Refusal::Unknown) => Err(Trouble::Unknown),
        };
    }
    if is_packed_audio(&bytes) {
        let converted = packed_audio(&bytes, Accepts::ALL, past);
        return converted.map(Unpacked::from).ok_or(Trouble::Unknown);
    }
    // It looks like sound without a container, but not like any that has a decoder here.
    let frame = matches!(bytes[..], [0xff, 0xe0..=0xff, ..] | [0x0b, 0x77, ..]);
    if frame || bytes.starts_with(b"ID3") {
        return Err(Trouble::Unknown);
    }
    if !is_whole(&bytes) {
        return Err(Trouble::Damaged);
    }
    let bytes = match smooth {
        Some(path) => smooth::fragment(path, &bytes).map_err(|_| Trouble::Damaged)?,
        None => bytes,
    };
    Ok(Unpacked {
        bytes,
        more: Vec::new(),
        origin: None,
        timed: true,
        past: None,
    })
}

/// What decodes the media of one setup.
#[derive(Clone)]
pub(super) struct Setup {
    pub header: Arc<Header>,
    /// One for each track of the header.
    formats: Arc<[Arc<Format>]>,
}

impl Setup {
    /// Whether it decodes something for an output.
    pub fn has(&self, lane: Lane) -> bool {
        self.header.tracks().iter().any(|track| fits(track, lane))
    }

    /// When media with these samples starts, on its own clock. The picture tells, or the
    /// sound of a segment that lacks its picture.
    pub fn start(&self, media: &[u8], samples: &[Sample]) -> Option<Time> {
        let tracks = self.header.tracks();
        let picture = |sample: &Sample| fits(&tracks[sample.track], Lane::Picture);
        if self.has(Lane::Picture) && !samples.iter().any(picture) {
            return samples.iter().map(|sample| sample.decode).min();
        }
        self.header.clock().start(media)
    }
}

fn fits(track: &Track, lane: Lane) -> bool {
    track.kind
        == match lane {
            Lane::Picture => Kind::Video,
            Lane::Sound => Kind::Audio,
        }
}

/// The formats that the outputs know. Every converted segment brings its own setup, and
/// an output that gets a new number begins anew.
#[derive(Default)]
pub(super) struct Formats {
    known: Vec<Arc<Format>>,
}

impl Formats {
    /// The formats of a header.
    pub fn setup(&mut self, header: Header, out: &mut Outbox) -> Setup {
        let tracks = header.tracks().iter();
        let formats = tracks.map(|track| self.format(track, out)).collect();
        Setup {
            header: Arc::new(header),
            formats,
        }
    }

    fn format(&mut self, track: &Track, out: &mut Outbox) -> Arc<Format> {
        let known = self.known.iter().position(|format| format.track == *track);
        let format = match known {
            Some(at) => self.known.remove(at),
            None => out.format(track.clone()),
        };
        self.known.push(Arc::clone(&format));
        let old = self.known.len().saturating_sub(FORMATS);
        self.known.drain(..old);
        format
    }
}

/// Where some media goes on the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placement {
    /// Position in the qualities of its track.
    pub quality: usize,
    /// Media with another number was recorded apart.
    pub recording: u64,
    /// Add this to every time.
    pub shift: Time,
    /// The output has what comes before this.
    pub from: Time,
    /// Whether nothing at all follows, so that the last picture stays.
    pub last: bool,
}

/// Where the media of one output ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tail {
    quality: usize,
    recording: u64,
    shift: Time,
    format: u32,
    /// Everything from here on is to be shown, as far as it goes on without a break.
    from: Time,
    /// When to decode the last packet, and what comes next.
    last: Time,
    decode: Time,
}

impl Tail {
    /// Where to put media whose clock starts at zero, if a list says `at`. Lists round,
    /// and a small gap would be heard, so it goes on right behind what came before.
    pub fn follow(tail: Option<&mut Self>, recording: u64, at: Time) -> Time {
        let near = |tail: &&mut Self| tail.recording == recording && tail.decode.is_near(at, SEAM);
        let Some(tail) = tail.filter(near) else {
            return at;
        };
        tail.shift = tail.decode;
        tail.decode
    }

    /// The samples behind the last packet, out of media that repeats what the output has.
    /// They go on right there. The end of a part does not tell how long its last one lasts.
    pub fn rest(
        &mut self,
        lane: Lane,
        setup: &Setup,
        samples: &[Sample],
        shift: Time,
    ) -> Vec<Sample> {
        let is_new = |sample: &&Sample| sample.decode + shift > self.last + ROUNDING;
        let rest: Vec<_> = samples.iter().filter(is_new).cloned().collect();
        let tracks = setup.header.tracks();
        let next = rest.iter().find(|s| fits(&tracks[s.track], lane));
        self.decode = next.map_or(self.decode, |next| next.decode + shift);
        rest
    }
}

/// The packets of one output in some media. `tail` is where the output is, and is moved
/// on.
pub(super) fn packets(
    lane: Lane,
    setup: &Setup,
    media: &Arc<Vec<u8>>,
    samples: &[Sample],
    place: Placement,
    tail: &mut Option<Tail>,
) -> Vec<Packet> {
    // Other tracks with the same kind of media are for a choice that streams do not offer.
    let tracks = setup.header.tracks();
    let fitting = samples.iter().filter(|s| fits(&tracks[s.track], lane));
    let Some(track) = fitting.map(|sample| sample.track).min() else {
        return Vec::new();
    };
    // One that changes how it is encoded is in the header more than once.
    let same = setup.header.descriptions(track);
    let samples = samples.iter().filter(|s| same.contains(&s.track));
    let format = |sample: &Sample| &setup.formats[sample.track];
    let shift = place.shift;
    let related = |tail: &&mut Tail| tail.recording == place.recording && tail.shift == shift;
    let related = tail.as_mut().filter(related).map(|tail| *tail);
    // Pictures of another quality refer to others.
    let same = |tail: &Tail| lane == Lane::Sound || tail.quality == place.quality;
    // The output can have the beginning, because it came in pieces.
    let next = related.filter(same).and_then(|tail| {
        let near = |sample: &Sample| {
            let half = sample.duration.half().max(ROUNDING);
            let near = (sample.decode + shift).is_near(tail.decode, half);
            near && format(sample).number == tail.format
        };
        Some((samples.clone().position(near)?, tail.from))
    });
    let from = match (next, lane, related) {
        // Pictures in front of a key picture can belong before the segment.
        (Some((_, from)), ..) => from,
        // In a muxed segment the sound can end before the picture, and go on in the next.
        (None, Lane::Sound, Some(tail)) => place.from.min(tail.decode),
        _ => place.from,
    };
    let start = next.map_or(0, |(start, _)| start);
    let mut packets: Vec<_> = samples
        .skip(start)
        .map(|sample| Packet {
            format: Arc::clone(format(sample)),
            data: Piece {
                whole: Arc::clone(media),
                offset: sample.offset,
                size: sample.size,
            },
            decode: sample.decode + shift,
            present: sample.present + shift,
            duration: sample.duration,
            key: sample.key,
            shown: sample.present + sample.duration + shift > from,
            fresh: false,
            at_once: false,
        })
        .collect();
    // Another decoder can only begin with a key picture.
    let mut last = packets.first().map(|packet| packet.format.number);
    packets.retain(|packet| {
        let number = Some(packet.format.number);
        last = if packet.key { number } else { last };
        last == number
    });
    if next.is_none() {
        match lane {
            Lane::Picture => {
                let before = |p: &Packet| p.key && p.present <= from + ROUNDING;
                let key = packets.iter().rposition(before);
                packets.drain(..key.unwrap_or(0));
            }
            // What is in front of a place that the viewer went to stays, for whoever goes back.
            Lane::Sound if related.is_none() => {}
            Lane::Sound => packets.retain(|packet| packet.shown),
        }
        if let Some(first) = packets.first_mut() {
            let same = |tail: &Tail| tail.format == first.format.number;
            let back = |tail: Tail| same(&tail) && first.decode < tail.decode;
            first.fresh = related.is_none_or(back);
        }
    }
    if place.last && lane == Lane::Picture && !packets.iter().any(|packet| packet.shown) {
        let last = packets.iter_mut().max_by_key(|packet| packet.present);
        last.into_iter().for_each(|packet| packet.shown = true);
    }
    if let Some(last) = packets.last() {
        *tail = Some(Tail {
            quality: place.quality,
            recording: place.recording,
            shift,
            format: last.format.number,
            from,
            last: last.decode,
            decode: last.decode + last.duration,
        });
    }
    packets
}

/// The samples that are here. A list of single pictures names the beginning of a segment
/// up to the end of its first picture.
fn pictures(header: &Header, media: &[u8]) -> Option<Vec<Sample>> {
    let mut samples = header.listed(media)?;
    samples.retain(|sample| sample.offset + sample.size <= media.len());
    Some(samples)
}

/// What the outputs get of a movie fragment that still arrives. Its list tells all of it, so
/// each packet is what it would be if the bytes were here, and only has to wait for them.
pub(super) struct Coming {
    /// Where the fragment ends in the segment.
    pub end: usize,
    /// In decoding order, with places that count from the beginning of the fragment.
    packets: Vec<(Lane, VecDeque<Packet>)>,
}

impl Coming {
    /// None if its list makes no sense. Then somebody has to look at all of it.
    pub fn read(
        setup: &Setup,
        (begun, end): (&[u8], usize),
        place: Placement,
        lanes: &[Lane],
        tails: &mut [Option<Tail>; 2],
    ) -> Option<Self> {
        let samples = setup.header.listed(begun)?;
        let nothing = Arc::default();
        let packets = lanes.iter().map(|&lane| {
            let tail = &mut tails[index(lane)];
            let packets = packets(lane, setup, &nothing, &samples, place, tail);
            (lane, packets.into())
        });
        Some(Self {
            end,
            packets: packets.collect(),
        })
    }

    /// The packets whose bytes are here by now, and those of others before them.
    pub fn take(&mut self, here: &[u8]) -> Vec<(Lane, Vec<Packet>)> {
        let end = |packet: &Packet| packet.data.offset + packet.data.size;
        let ready = self.packets.iter_mut().map(|(lane, packets)| {
            let ready = packets
                .iter()
                .take_while(|packet| end(packet) <= here.len());
            let count = ready.count();
            (*lane, packets.drain(..count).collect::<Vec<_>>())
        });
        let mut ready: Vec<_> = ready.filter(|(_, packets)| !packets.is_empty()).collect();
        let all = ready.iter().flat_map(|(_, packets)| packets);
        let Some(first) = all.clone().map(|packet| packet.data.offset).min() else {
            return ready;
        };
        // The rest of the download still grows, so they get bytes of their own.
        let last = all.map(end).max().unwrap_or(first);
        let whole = Arc::new(here[first..last].to_vec());
        for packet in ready.iter_mut().flat_map(|(_, packets)| packets) {
            packet.data.whole = Arc::clone(&whole);
            packet.data.offset -= first;
        }
        ready
    }

    /// Whether the outputs have all of it.
    pub fn is_over(&self) -> bool {
        self.packets.iter().all(|(_, packets)| packets.is_empty())
    }
}

/// The pictures to decode for a view of the timeline. `at` counts from the first picture,
/// and the last one of these is the one to show.
pub(super) fn view(setup: &Setup, media: &Arc<Vec<u8>>, at: Time) -> Option<Vec<Packet>> {
    let samples = pictures(&setup.header, media)?;
    let place = Placement {
        quality: 0,
        recording: 0,
        shift: Time::ZERO,
        from: -Time::MAX,
        last: false,
    };
    let lane = Lane::Picture;
    let mut packets = packets(lane, setup, media, &samples, place, &mut None);
    let first = packets.iter().map(|packet| packet.present).min()?;
    let begun = |packet: &&Packet| packet.present <= first + at + ROUNDING;
    let shown = packets.iter().filter(begun).map(|p| p.present).max()?;
    let last = packets.iter().position(|packet| packet.present == shown)?;
    packets.truncate(last + 1);
    let key = packets.iter().rposition(|packet| packet.key)?;
    packets.drain(..key);
    for packet in &mut packets {
        packet.shown = packet.present == shown;
    }
    Some(packets)
}

#[cfg(test)]
mod tests;
