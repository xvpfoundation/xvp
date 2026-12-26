//! Make samples of the pictures in a transport stream: one for each picture, with its
//! times, and with the length in front of every unit instead of a start code. The headers
//! move into the description of the track.
//!
//! A browser gets only what is beyond doubt, which is one whole picture in each packet.
//! Whoever feeds its own decoders gets everything that can be told apart.

use super::ts::Pes;
use super::{Sample, Video};
use crate::order::sort_by_key;

/// How long a lone picture is shown if its sequence does not say so.
const USUAL: u32 = 3600;
/// More than one slice for each row of blocks in the largest picture.
const MAX_UNITS: usize = 512;
/// Pictures in a segment.
const MAX_PICTURES: usize = 8192;
/// How often the headers can change within a segment.
const MAX_PARTS: usize = 16;
/// The description of a track has no room for more headers of pictures.
pub(super) const ROOM: usize = 255;

/// Where a unit can lie in the data of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// In front of the slices. Behind one, it belongs to the next picture.
    Front,
    /// It starts a picture.
    First,
    /// It is a further part of a picture.
    Further,
    /// It says nothing about where a picture ends.
    Anywhere,
}

/// A picture, or half of one.
pub(super) struct Picture {
    /// Whether a decoder can start here.
    pub key: bool,
    /// The description that it needs, by number.
    pub part: usize,
    /// Set if it has only every other line.
    pub half: Option<Half>,
}

/// Half of a picture, with every other line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Half {
    /// Whether it has the second line and every other one from there.
    pub bottom: bool,
    /// The number of the picture.
    pub frame: u32,
    /// Whether other pictures need it.
    pub needed: bool,
}

/// What puts a picture in its place among those that are shown before and after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Number {
    /// The lower bits of its number.
    pub low: u32,
    /// How many those are.
    pub bits: u32,
    /// Whether everything before it is over, and the numbers begin again.
    pub fresh: bool,
    /// Whether the upper bits of the next one follow from it.
    pub needed: bool,
}

impl Half {
    /// Whether both make up one picture.
    pub fn completes(self, first: Self) -> bool {
        self.bottom != first.bottom && (self.frame, self.needed) == (first.frame, first.needed)
    }
}

/// How one kind of video is coded.
pub(super) trait Codec {
    /// Whether the caller feeds its own decoders. A constant, so that a browser does not
    /// download what it never uses.
    const FREE: bool;
    /// What the header of a sequence says.
    type Sequence: Copy;
    fn place(unit: &[u8]) -> Place;
    /// Remember a unit if it is a header. Says whether there are enough to read a picture.
    fn learn(&mut self, unit: &[u8]) -> bool;
    /// Look at the next unit of a picture. Says whether the sample holds it.
    fn unit(&mut self, unit: &[u8], first: bool) -> Option<bool>;
    /// The picture that the units since the last call make up.
    fn picture(&mut self) -> Option<Picture>;
    /// How long a picture lasts by the last header.
    fn duration(&self) -> Option<u32>;
    fn headers(&mut self) -> &mut Headers<Self::Sequence>;
    /// A track without samples for each description.
    fn describe(self) -> Option<Vec<Video>>;
}

/// The pictures of a segment.
pub(super) struct Pictures<S> {
    /// One track for each description. None if every picture needs headers that nobody
    /// knows.
    pub videos: Vec<Video>,
    /// What the next segment can build on.
    pub sets: Sets<S>,
}

/// A header by its number, and the number of the one that it builds on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Set {
    id: u32,
    of: u32,
    bytes: Vec<u8>,
}

/// The headers that a run of pictures needs.
pub(super) struct Part<S> {
    /// The header above all others, which only H.265 has.
    pub video: Vec<u8>,
    pub sequence: Vec<u8>,
    /// What the header of the sequence says.
    pub about: S,
    /// Headers of pictures with their numbers.
    pub pictures: Vec<(u32, Vec<u8>)>,
}

/// Headers by their numbers. A later one replaces the one with the same number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sets<S> {
    videos: Vec<Set>,
    sequences: Vec<(Set, S)>,
    pictures: Vec<Set>,
    /// What else is said about all pictures, by the names of the boxes for it.
    remarks: Vec<([u8; 4], Vec<u8>)>,
}

/// The headers so far, and which of them were in use together.
pub(super) struct Headers<S> {
    sets: Sets<S>,
    /// Those from before this segment, until a picture needs one of them.
    earlier: Option<Sets<S>>,
    /// The number of the header that the last slice used, unless a header came since.
    active: Option<u32>,
    /// Whether a picture needed a header that nobody knows.
    lacking: bool,
    pub parts: Vec<Part<S>>,
}

// A header replaces the one with the same number. Says whether it is new.
fn replace(sets: &mut Vec<Set>, set: Set) -> bool {
    match sets.iter_mut().find(|old| old.id == set.id) {
        Some(old) if (old.of, &old.bytes) == (set.of, &set.bytes) => false,
        Some(old) => {
            *old = set;
            true
        }
        None => {
            sets.push(set);
            true
        }
    }
}

/// The headers that a slice needs: those of its picture, its sequence and all of it.
type Chain<'a, S> = (&'a Set, &'a (Set, S), &'a Set);

impl<S> Sets<S> {
    fn new() -> Self {
        Self {
            videos: Vec::new(),
            sequences: Vec::new(),
            pictures: Vec::new(),
            remarks: Vec::new(),
        }
    }

    /// What a slice needs, by the number of the header of its picture.
    fn chain(&self, id: u32) -> Option<Chain<'_, S>> {
        let picture = self.pictures.iter().find(|set| set.id == id)?;
        let sequence = self.sequences.iter().find(|(s, _)| s.id == picture.of)?;
        let video = self.videos.iter().find(|set| set.id == sequence.0.of)?;
        Some((picture, sequence, video))
    }

    /// Whether there are enough to read a picture.
    fn is_complete(&self) -> bool {
        !self.videos.is_empty() && !self.sequences.is_empty() && !self.pictures.is_empty()
    }

    /// Add the headers whose numbers are not in use here.
    fn add(&mut self, earlier: Self) {
        for set in earlier.videos {
            if self.videos.iter().all(|known| known.id != set.id) {
                self.videos.push(set);
            }
        }
        for (set, about) in earlier.sequences {
            if self.sequences.iter().all(|(known, _)| known.id != set.id) {
                self.sequences.push((set, about));
            }
        }
        for set in earlier.pictures {
            let new = self.pictures.iter().all(|known| known.id != set.id);
            if new && self.pictures.len() < ROOM {
                self.pictures.push(set);
            }
        }
        for (name, body) in earlier.remarks {
            if self.remarks.iter().all(|(known, _)| *known != name) {
                self.remarks.push((name, body));
            }
        }
    }
}

impl<S: Copy> Headers<S> {
    pub fn new() -> Self {
        Self {
            sets: Sets::new(),
            earlier: None,
            active: None,
            lacking: false,
            parts: Vec::new(),
        }
    }

    /// All of them, also those from before this segment.
    fn all(&mut self) -> Sets<S> {
        if let Some(earlier) = self.earlier.take() {
            self.sets.add(earlier);
        }
        self.sets.clone()
    }

    pub fn is_complete(&self) -> bool {
        self.sets.is_complete()
    }

    pub fn video(&mut self, id: u32, bytes: &[u8]) {
        let bytes = bytes.to_vec();
        if replace(&mut self.sets.videos, Set { id, of: 0, bytes }) {
            self.active = None;
        }
    }

    pub fn sequence(&mut self, id: u32, of: u32, bytes: &[u8], about: S) {
        self.active = None;
        self.sets.sequences.retain(|(set, _)| set.id != id);
        let bytes = bytes.to_vec();
        self.sets.sequences.push((Set { id, of, bytes }, about));
    }

    /// Keep what is said about all pictures. The first time counts.
    pub fn remark(&mut self, name: [u8; 4], body: &[u8]) {
        if self.sets.remarks.iter().all(|(known, _)| *known != name) {
            self.sets.remarks.push((name, body.to_vec()));
        }
    }

    pub fn remarks(&self) -> &[([u8; 4], Vec<u8>)] {
        &self.sets.remarks
    }

    /// Whether this very header of a sequence is here.
    pub fn knows(&self, bytes: &[u8]) -> bool {
        let mut sequences = self.sets.sequences.iter();
        sequences.any(|(set, _)| set.bytes == bytes)
    }

    /// What the only header of a sequence says.
    pub fn first(&self) -> Option<&S> {
        self.sets.sequences.first().map(|(_, about)| about)
    }

    /// The header of a picture with this number.
    pub fn of_picture(&self, id: u32) -> Option<&[u8]> {
        let set = self.sets.pictures.iter().find(|set| set.id == id)?;
        Some(&set.bytes)
    }

    pub fn count(&self) -> usize {
        self.sets.pictures.len()
    }

    /// Forget which headers earlier pictures needed. A film can change them as often as it
    /// likes.
    pub fn settle(&mut self) {
        let old = self.parts.len().saturating_sub(1);
        self.parts.drain(..old);
    }

    /// Bring in the headers from before this segment, if a picture needs one that did not
    /// come again.
    pub fn need(&mut self, id: u32) {
        if self.sets.chain(id).is_some() {
            return;
        }
        if let Some(earlier) = self.earlier.take() {
            self.sets.add(earlier);
            self.extend(id);
        }
        self.lacking |= self.sets.chain(id).is_none();
    }

    pub fn picture(&mut self, id: u32, of: u32, bytes: &[u8]) {
        let set = Set {
            id,
            of,
            bytes: bytes.to_vec(),
        };
        if !replace(&mut self.sets.pictures, set) {
            return;
        }
        self.active = None;
        self.extend(id);
    }

    // One more header of pictures fits into the description so far. Another one with the
    // same number does not.
    fn extend(&mut self, id: u32) {
        if let (Some(part), Some((set, (base, _), _))) =
            (self.parts.last_mut(), self.sets.chain(id))
            && part.sequence == base.bytes
            && part.pictures.iter().all(|(known, _)| *known != id)
        {
            part.pictures.push((id, set.bytes.clone()));
        }
    }

    /// The sequence of a slice, by the number of its header. If the description so far
    /// does not hold these headers, this starts another one.
    pub fn activate(&mut self, id: u32) -> Option<&S> {
        if self.active != Some(id) {
            let (picture, (sequence, about), video) = self.sets.chain(id)?;
            let holds = |part: &Part<S>| {
                let mut pictures = part.pictures.iter();
                (&part.video, &part.sequence) == (&video.bytes, &sequence.bytes)
                    && pictures.any(|(known, bytes)| (*known, bytes) == (id, &picture.bytes))
            };
            if !self.parts.last().is_some_and(holds) {
                if self.parts.len() == MAX_PARTS {
                    return None;
                }
                let pictures = self.sets.pictures.iter();
                let pictures = pictures.filter(|set| set.of == sequence.id);
                self.parts.push(Part {
                    video: video.bytes.clone(),
                    sequence: sequence.bytes.clone(),
                    about: *about,
                    pictures: pictures.map(|set| (set.id, set.bytes.clone())).collect(),
                });
            }
            self.active = Some(id);
        }
        self.parts.last().map(|part| &part.about)
    }
}

/// Offset immediately after 00 00 01.
// A nonzero byte cannot be either zero of the next prefix, so skip three positions
// in the common case.
pub(crate) fn start(bytes: &[u8]) -> Option<usize> {
    let mut i = 2;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 1 && bytes[i - 1] == 0 && bytes[i - 2] == 0 {
            return Some(i + 1);
        }
        i += if b == 0 { 1 } else { 3 };
    }
    None
}

/// The units with the places of their start codes.
pub(crate) fn units(data: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let mut next = start(data);
    std::iter::from_fn(move || {
        let pos = next?;
        next = start(&data[pos..]).map(|offset| pos + offset);
        let mut end = next.map_or(data.len(), |n| n - 3);
        while end > pos && data[end - 1] == 0 {
            end -= 1;
        }
        Some((pos - 3, &data[pos..end]))
    })
}

// Where each picture starts. Leaves out what comes before the first one, and headers
// behind the last.
fn starts<C: Codec>(data: &[u8]) -> Option<Vec<usize>> {
    let mut starts = Vec::new();
    // Whether a slice came since the last start.
    let mut pictured = true;
    for (at, unit) in units(data) {
        let place = C::place(unit);
        if pictured && matches!(place, Place::Front | Place::First) {
            if starts.len() == MAX_PICTURES {
                return None;
            }
            starts.push(at);
            pictured = false;
        }
        pictured |= matches!(place, Place::First | Place::Further);
    }
    if !pictured {
        starts.pop();
    }
    Some(starts)
}

// Put every picture into a packet of its own, with the time of the packet in which it is
// the first one to start.
fn cut<C: Codec>(packets: Vec<Pes>) -> Option<Vec<Pes>> {
    let whole = |packet: &Pes| {
        starts::<C>(&packet.bytes).is_some_and(|starts| {
            starts.len() == 1 && packet.bytes[..starts[0]].iter().all(|&b| b == 0)
        })
    };
    if packets.iter().all(whole) {
        return Some(packets);
    }
    let mut data = Vec::with_capacity(packets.iter().map(|p| p.bytes.len()).sum());
    let mut marks = Vec::with_capacity(packets.len());
    for packet in packets {
        marks.push((data.len(), packet.times, packet.pts, packet.dts));
        data.extend(packet.bytes);
    }
    let starts = starts::<C>(&data)?;
    let mut cut = Vec::with_capacity(starts.len());
    let mut marks = marks.into_iter().peekable();
    let ends = starts.iter().skip(1).copied().chain([data.len()]);
    for (&at, end) in starts.iter().zip(ends) {
        let mut time = (0, 0, 0);
        while let Some((_, times, pts, dts)) = marks.next_if(|&(mark, ..)| mark <= at) {
            time = (times, pts, dts);
        }
        let (times, pts, dts) = time;
        cut.push(Pes {
            pts,
            dts,
            times,
            bytes: data[at..end].to_vec(),
        });
    }
    Some(cut)
}

// Replace the start codes of a picture by lengths, and leave out what its sample does
// not hold.
fn convert(mut data: Vec<u8>, codec: &mut impl Codec) -> Option<Vec<u8>> {
    let first = start(&data)?;
    let mut pos = first;
    if data[..pos - 3].iter().any(|&b| b != 0) {
        return None;
    }
    let mut written = 0;
    let mut converted = Vec::new();
    let mut units = 0;
    loop {
        units += 1;
        if units > MAX_UNITS {
            return None;
        }
        let next = start(&data[pos..]).map(|offset| pos + offset);
        let mut end = next.map_or(data.len(), |n| n - 3);
        while end > pos && data[end - 1] == 0 {
            end -= 1;
        }
        let nal = &data[pos..end];
        if codec.unit(nal, pos == first)? {
            let size = u32::try_from(nal.len()).ok()?.to_be_bytes();
            // The common AUD + slice packet already has four-byte prefixes.
            // Rewrite them in place. Copy only if the layout actually changes.
            if pos == written + 4 && converted.is_empty() {
                data[written..pos].copy_from_slice(&size);
            } else {
                if converted.is_empty() {
                    converted.reserve(data.len() + 64);
                    converted.extend_from_slice(&data[..written]);
                }
                converted.extend_from_slice(&size);
                converted.extend_from_slice(nal);
            }
            written += 4 + end - pos;
        }
        let Some(n) = next else { break };
        pos = n;
    }
    if converted.is_empty() {
        data.truncate(written);
        converted = data;
    }
    Some(converted)
}

struct Time {
    pts: u64,
    dts: u64,
    /// How many times the stream states for this picture.
    stated: u8,
}

// Give a time to the pictures that came without one, and an order of decoding if the
// stream says only when to show them.
fn complete(times: &mut [Time], stated: Option<u32>) -> Option<()> {
    let known = |time: &Time| time.stated > 0;
    let (first, last) = (
        times.iter().position(known)?,
        times.iter().rposition(known)?,
    );
    if !times.iter().all(known) {
        // Nothing says in which order they are shown, unless that is the order here.
        let delay = times[first].pts.checked_sub(times[first].dts)?;
        let regular = |time: &Time| time.pts.checked_sub(time.dts) == Some(delay);
        if !times.iter().filter(|time| known(time)).all(regular) {
            return None;
        }
        let elapsed = times[last].dts.checked_sub(times[first].dts)?;
        let step = elapsed.checked_div((last - first) as u64);
        let step = step.unwrap_or(stated.unwrap_or(USUAL).into());
        let mut before = first;
        for at in (0..first).rev() {
            times[at].dts = times[at + 1].dts.checked_sub(step)?;
        }
        for at in first + 1..times.len() {
            if known(&times[at]) {
                let (count, start) = ((at - before) as u64, times[before].dts);
                let elapsed = times[at].dts.checked_sub(start)?;
                for (n, time) in (1..count).zip(&mut times[before + 1..at]) {
                    time.dts = start + elapsed * n / count;
                }
                before = at;
            }
        }
        for at in last + 1..times.len() {
            times[at].dts = times[at - 1].dts + step;
        }
        for time in times.iter_mut() {
            time.pts = time.dts + delay;
        }
    }
    if times.is_sorted_by(|a, b| a.dts < b.dts) {
        return Some(());
    }
    // Decode in the order of showing, and so much earlier that every picture is there
    // in time.
    let mut shown: Vec<_> = times.iter().map(|time| time.pts).collect();
    sort_by_key(&mut shown, |time| *time);
    let late = times.iter().zip(&shown);
    let late = late
        .map(|(time, shown)| shown.saturating_sub(time.pts))
        .max()?;
    let late = late.min(*shown.first()?);
    let mut next = 0;
    for (time, shown) in times.iter_mut().zip(shown) {
        time.dts = next.max(shown - late);
        next = time.dts + 1;
    }
    Some(())
}

// How long each picture lasts, by when the next one is decoded.
fn durations<C: Codec>(times: &[Time], stated: Option<u32>, alone: bool) -> Option<Vec<u32>> {
    let count = times.len().checked_sub(1)? as u64;
    let first = times.first()?;
    let elapsed = times.last()?.dts.checked_sub(first.dts)?;
    let mut steps = Vec::new();
    if C::FREE {
        // A few pictures that were lost say nothing about the rest.
        steps.extend(times.windows(2).map(|pair| pair[1].dts - pair[0].dts));
        sort_by_key(&mut steps, |step| *step);
    }
    let average = elapsed.checked_add(count / 2)?.checked_div(count);
    let cadence = match steps
        .get(steps.len().saturating_sub(1) / 2)
        .copied()
        .or(average)
    {
        Some(cadence) => u32::try_from(cadence).ok()?,
        None if alone => USUAL,
        None => return None,
    };
    if !alone && !(90..=90_000).contains(&cadence) {
        return None;
    }
    // Decode timestamps alone cannot reveal duplicate pictures or holes in
    // presentation order. Check that clock separately without moving payloads
    // or treating B-frame reordering as a discontinuity.
    let interval = |ticks: u64| {
        let regular = ticks.abs_diff(u64::from(cadence)) <= u64::from((cadence / 8).max(90));
        // A screen or a phone records as many pictures as it likes.
        ticks != 0 && (regular || alone)
    };
    if !C::FREE {
        let mut shown: Vec<_> = times.iter().map(|time| time.pts).collect();
        sort_by_key(&mut shown, |time| *time);
        if shown.first()? != &first.pts || shown.windows(2).any(|pair| !interval(pair[1] - pair[0]))
        {
            return None;
        }
    }
    let mut durations = Vec::with_capacity(times.len());
    for (at, time) in times.iter().enumerate() {
        let duration = if let Some(next) = times.get(at + 1) {
            u32::try_from(next.dts.checked_sub(time.dts)?).ok()?
        } else {
            // No next DTS. Prefer the SPS cadence when it agrees with the
            // stream, including remuxes with millisecond timestamp rounding.
            let close = |d: &u32| d.abs_diff(cadence) <= (cadence / 100).max(1);
            let stated = stated.filter(|d| if count == 0 { *d > 0 } else { close(d) });
            stated.unwrap_or(cadence)
        };
        let held = time.pts.abs_diff(time.dts) > 17 * u64::from(cadence);
        if !(interval(duration.into()) || count == 0) || (held && !alone) {
            return None;
        }
        durations.push(duration);
    }
    Some(durations)
}

/// All headers in some packets, whether or not there are pictures.
pub(super) fn learn<C: Codec>(packets: &[Pes], mut codec: C) -> Sets<C::Sequence> {
    for (_, unit) in packets.iter().flat_map(|packet| units(&packet.bytes)) {
        codec.learn(unit);
    }
    codec.headers().all()
}

/// Read the pictures of a track. More tracks follow if their headers change. What a segment
/// does not say again can be known from an earlier one.
pub(super) fn parse<C: Codec>(
    mut packets: Vec<Pes>,
    mut codec: C,
    earlier: Option<Sets<C::Sequence>>,
    alone: bool,
) -> Option<Pictures<C::Sequence>> {
    if C::FREE {
        packets = cut::<C>(packets)?;
        // Pictures in front of the first headers need them too, unless those from before
        // this segment are known.
        if !earlier.as_ref().is_some_and(Sets::is_complete) {
            let mut units = packets.iter().flat_map(|packet| units(&packet.bytes));
            units.any(|(_, unit)| codec.learn(unit));
        }
        codec.headers().earlier = earlier;
    }
    let mut times = Vec::with_capacity(packets.len());
    let mut shots = Vec::<(Picture, Vec<u8>)>::with_capacity(packets.len());
    for packet in packets {
        let bytes = convert(packet.bytes, &mut codec)?;
        let picture = match codec.picture() {
            Some(picture) => picture,
            None if C::FREE => continue,
            None => return None,
        };
        // Two halves are one sample with the time of the first.
        if let Some((last, first)) = shots.last_mut()
            && last.part == picture.part
            && let (Some(half), Some(other)) = (last.half, picture.half)
            && other.completes(half)
        {
            last.half = None;
            // Without the delimiter, which would end the sample in the middle.
            first.extend(match bytes[..] {
                [0, 0, 0, 2, 9, ..] => &bytes[6..],
                _ => &bytes,
            });
            continue;
        }
        times.push(Time {
            pts: packet.pts,
            dts: packet.dts,
            stated: packet.times,
        });
        shots.push((picture, bytes));
    }
    if C::FREE && shots.is_empty() && codec.headers().lacking {
        let (videos, sets) = (Vec::new(), codec.headers().all());
        return Some(Pictures { videos, sets });
    }
    if C::FREE {
        complete(&mut times, codec.duration())?;
    } else if !shots.first()?.0.key {
        return None;
    }
    let durations = durations::<C>(&times, codec.duration(), alone)?;
    let sets = if C::FREE {
        codec.headers().all()
    } else {
        Sets::new()
    };
    let mut tracks = codec.describe()?;
    for (((picture, bytes), time), duration) in shots.into_iter().zip(times).zip(durations) {
        tracks.get_mut(picture.part)?.samples.push(Sample {
            dts: time.dts,
            pts: time.pts,
            duration,
            key: picture.key,
            bytes,
        });
    }
    tracks.retain(|track| !track.samples.is_empty());
    Some(Pictures {
        videos: tracks,
        sets,
    })
}

#[cfg(test)]
mod tests {
    use super::super::avc::Avc;
    use super::super::bits::pack;
    use super::super::bits::tests::ue;
    use super::*;

    /// The header of a sequence with four bits for the number of a picture. The width
    /// counts in blocks of sixteen.
    fn sps(id: u32, width: u32, fields: bool) -> Vec<u8> {
        let mut bits = vec![(0x67, 8), (100, 8), (0, 8), (30, 8), ue(id)];
        // Colors, eight bits each, no tables. Then the numbers of pictures, and their order.
        bits.extend([ue(1), ue(0), ue(0), (0, 2), ue(0), ue(2), ue(1), (0, 1)]);
        bits.extend([ue(width - 1), ue(8), (u32::from(!fields), 1)]);
        if fields {
            bits.push((0, 1));
        }
        bits.extend([(1, 1), (0, 1), (0, 1), (1, 1)]);
        pack(&bits)
    }

    fn pps(id: u32, of: u32) -> Vec<u8> {
        pack(&[(0x68, 8), ue(id), ue(of), (0x2d, 7), (1, 1)])
    }

    /// The start of a slice, and some bytes of it.
    fn slice(header: u32, first: u32, kind: u32, pps: u32, number: (u32, u32)) -> Vec<u8> {
        let start = [(header, 8), ue(first), ue(kind), ue(pps), number];
        [pack(&start), vec![0x99, 0x77]].concat()
    }

    const TOP: u32 = 0b10;
    const BOTTOM: u32 = 0b11;
    const P: u32 = 5;
    const I: u32 = 7;
    const AUD: &[u8] = b"\x09\xf0";

    fn idr(pps: u32) -> Vec<u8> {
        slice(0x65, 0, I, pps, (0, 4))
    }

    fn other(frame: u32) -> Vec<u8> {
        slice(0x41, 0, P, 0, (frame, 4))
    }

    /// The bytes of units, each behind a start code.
    fn stream(units: &[&[u8]]) -> Vec<u8> {
        let units = units.iter().map(|unit| [&[0, 0, 0, 1], *unit].concat());
        units.collect::<Vec<_>>().concat()
    }

    /// The bytes of units, each behind its length.
    fn sample(units: &[&[u8]]) -> Vec<u8> {
        let units = units
            .iter()
            .map(|unit| [&[0, 0, 0, unit.len() as u8], *unit].concat());
        units.collect::<Vec<_>>().concat()
    }

    fn packet(times: &[u64], bytes: Vec<u8>) -> Pes {
        let pts = times.first().copied().unwrap_or_default();
        Pes {
            pts,
            dts: times.last().copied().unwrap_or_default(),
            times: times.len() as u8,
            bytes,
        }
    }

    /// What someone with decoders gets.
    fn open(packets: Vec<Pes>) -> Option<Vec<Video>> {
        let read = parse(packets, Avc::<true>::new(), None, true)?;
        (!read.videos.is_empty()).then_some(read.videos)
    }

    fn one(packets: Vec<Pes>) -> Video {
        let mut tracks = open(packets).unwrap();
        assert_eq!(tracks.len(), 1);
        tracks.pop().unwrap()
    }

    fn times(video: &Video) -> Vec<(u64, u64, u32)> {
        let samples = video.samples.iter();
        samples.map(|s| (s.dts, s.pts, s.duration)).collect()
    }

    fn keys(video: &Video) -> Vec<bool> {
        video.samples.iter().map(|sample| sample.key).collect()
    }

    #[test]
    fn a_decoder_can_start_with_a_recovery_point() {
        let (sps, pps) = (sps(0, 20, false), pps(0, 0));
        // It says that everything is right after no more pictures.
        let recovery = b"\x06\x06\x01\xc4\x80";
        let still = slice(0x41, 0, I, 0, (0, 4));
        let packets = |units: &[&[u8]]| {
            let next = packet(&[3600], stream(&[AUD, &other(1)]));
            vec![packet(&[0], stream(units)), next]
        };
        let marked: &[&[u8]] = &[AUD, &sps, &pps, recovery, &still];
        let video = one(packets(marked));
        assert_eq!(keys(&video), [true, false]);
        assert_eq!(video.samples[0].bytes, sample(&[AUD, recovery, &still]));
        assert_eq!((video.width, video.height), (320, 144));
        // Some recorders mark them only with headers in front.
        assert_eq!(keys(&one(packets(&[&sps, &pps, &still]))), [true, false]);
        assert_eq!(
            keys(&one(packets(&[&sps, &pps, &other(0)]))),
            [false, false]
        );
        // A browser wants a key picture.
        for alone in [false, true] {
            let web = parse(packets(marked), Avc::<false>::new(), None, alone);
            assert!(web.is_none());
        }
    }

    #[test]
    fn pictures_before_the_first_headers_are_kept() {
        let (sps, pps) = (sps(0, 20, false), pps(0, 0));
        let video = one(vec![
            packet(&[0], stream(&[&other(3)])),
            packet(&[3600], stream(&[&other(4)])),
            packet(&[7200], stream(&[&sps, &pps, &idr(0)])),
        ]);
        assert_eq!(keys(&video), [false, false, true]);
        assert!(open(vec![packet(&[0], stream(&[&idr(0)]))]).is_none());
        assert!(open(vec![packet(&[0], stream(&[&sps, &idr(0)]))]).is_none());
        assert!(open(Vec::new()).is_none());
        assert!(open(vec![packet(&[0], stream(&[&sps, &pps]))]).is_none());
    }

    #[test]
    fn other_headers_start_another_track() {
        let (small, large) = (sps(0, 20, false), sps(0, 40, false));
        let (pps_0, pps_1) = (pps(0, 0), pps(1, 0));
        let mut changed = pps(1, 0);
        *changed.last_mut().unwrap() ^= 0x10;
        let packets = vec![
            packet(&[0], stream(&[&small, &pps_0, &idr(0)])),
            // One more header fits into the first description.
            packet(&[3600], stream(&[&pps_1, &idr(1)])),
            packet(&[7200], stream(&[&small, &pps_0, &idr(0)])),
            packet(&[10_800], stream(&[&small, &changed, &idr(1)])),
            packet(&[14_400], stream(&[&large, &pps_0, &idr(0)])),
            packet(&[18_000], stream(&[&large, &pps_0, &idr(0)])),
        ];
        let tracks = open(packets).unwrap();
        let about = |track: &Video| (track.width, track.samples.len(), track.boxes[0].1.clone());
        let record = |sps: &[u8], all: &[&[u8]]| {
            let mut bytes = vec![1, 100, 0, 30, 0xff, 0xe1, 0, sps.len() as u8];
            bytes.extend(sps);
            bytes.push(all.len() as u8);
            for pps in all {
                bytes.extend([0, pps.len() as u8]);
                bytes.extend(*pps);
            }
            [bytes, vec![0xfd, 0xf8, 0xf8, 0]].concat()
        };
        assert_eq!(
            tracks.iter().map(about).collect::<Vec<_>>(),
            [
                (320, 3, record(&small, &[&pps_0, &pps_1])),
                (320, 1, record(&small, &[&pps_0, &changed])),
                (640, 2, record(&large, &[&pps_0, &changed])),
            ]
        );
        let all = tracks.iter().flat_map(times).collect::<Vec<_>>();
        assert!(all.iter().all(|time| time.2 == 3600));
        // It cannot go on like that forever.
        let turns = (0..40_u64).map(|n| {
            let sps = if n % 2 == 0 { &small } else { &large };
            packet(&[n * 3600], stream(&[sps, &pps_0, &idr(0)]))
        });
        assert!(open(turns.clone().take(16).collect()).is_some_and(|all| all.len() == 16));
        assert!(open(turns.collect()).is_some_and(|all| all.len() <= 16));
    }

    /// A segment, and what the one before left for it.
    fn build(units: &[&[u8]], earlier: &Sets<super::super::avc::Sequence>) -> Reading {
        let packets = units.iter().enumerate();
        let packets = packets.map(|(at, unit)| packet(&[at as u64 * 3600], stream(&[unit])));
        let earlier = Some(earlier.clone());
        parse(packets.collect(), Avc::<true>::new(), earlier, true).unwrap()
    }

    type Reading = Pictures<super::super::avc::Sequence>;

    /// The size and the description of each track, and how many pictures it has.
    fn about(read: &Reading) -> Vec<(u16, &[u8], usize)> {
        let tracks = read.videos.iter();
        let about = |track: &Video| (track.width, track.samples.len());
        let all = tracks.map(|track| (about(track), &track.boxes[0].1[..]));
        all.map(|((width, count), record)| (width, record, count))
            .collect()
    }

    #[test]
    fn a_segment_builds_on_the_headers_of_earlier_ones() {
        let (small, large) = (sps(0, 20, false), sps(0, 40, false));
        let (pps_0, pps_1) = (pps(0, 0), pps(1, 0));
        let with = |id, frame| slice(0x41, 0, P, id, (frame, 4));
        let start = [&stream(&[&small, &pps_0, &pps_1, &idr(0)])[4..]];
        let first = build(&start, &Sets::new());
        let record = first.videos[0].boxes[0].1.clone();
        // It uses both, and says none of them again.
        let second = build(&[&with(0, 1), &with(1, 2)], &first.sets);
        assert_eq!(about(&second), [(320, &record[..], 2)]);
        assert_eq!(second.sets, first.sets);
        // One comes again, and the other one still counts.
        let half = stream(&[&small, &pps_0, &with(0, 1)]);
        let third = build(&[&half[4..], &with(1, 2)], &second.sets);
        assert_eq!(about(&third), [(320, &record[..], 2)]);
        // Pictures in front of new headers belong to the old ones.
        let change = stream(&[&large, &pps_0, &idr(0)]);
        let fourth = build(&[&with(0, 1), &change[4..], &with(0, 1)], &third.sets);
        let [(320, old, 1), (640, new, 2)] = about(&fourth)[..] else {
            panic!("{:?}", about(&fourth));
        };
        assert!(old == record && new != record);
        // From then on only the new ones count.
        let fifth = build(&[&with(0, 3)], &fourth.sets);
        assert_eq!(about(&fifth)[0].0, 640);
    }

    #[test]
    fn a_segment_says_that_it_lacks_headers() {
        let nothing = Sets::new();
        let (sps, pps_0) = (sps(0, 20, false), pps(0, 0));
        let lacking = build(&[&other(1), &other(2)], &nothing);
        assert!(lacking.videos.is_empty() && !lacking.sets.is_complete());
        // One kind alone is not enough, and nor is another number.
        let half = build(&[&stream(&[&sps, &other(1)])[4..]], &nothing);
        assert!(half.videos.is_empty());
        let rest = build(&[&stream(&[&pps_0, &other(2)])[4..]], &half.sets);
        assert_eq!(about(&rest)[0].2, 1);
        let elsewhere = slice(0x41, 0, P, 1, (1, 4));
        assert!(build(&[&elsewhere], &rest.sets).videos.is_empty());
        // Headers that come later are still better than none.
        let late = stream(&[&sps, &pps_0, &idr(0)]);
        assert_eq!(about(&build(&[&other(1), &late[4..]], &half.sets))[0].2, 2);
    }

    #[test]
    fn a_flood_of_headers_ends() {
        let mut sets = Sets::new();
        for turn in 0..3 {
            let all = (0..256).map(|id| pack(&[(0x68, 8), ue(id), ue(0), (turn, 7), (1, 1)]));
            let all: Vec<_> = all.collect();
            let mut units: Vec<&[u8]> = all.iter().map(|unit| &unit[..]).collect();
            let (sps, idr) = (sps(0, 20, false), idr(0));
            units.splice(0..0, [&sps[..]]);
            units.push(&idr);
            let read = build(&[&stream(&units)[4..]], &sets);
            assert!(read.sets.pictures.len() <= ROOM);
            assert_eq!(about(&read)[0].2, 1);
            sets = read.sets;
        }
        assert_eq!(sets.pictures.len(), ROOM);
    }

    #[test]
    fn two_halves_are_one_sample() {
        let (sps, pps) = (sps(0, 20, true), pps(0, 0));
        let half =
            |header, kind, frame: u32, side| slice(header, 0, kind, 0, (frame << 2 | side, 6));
        let (top, bottom) = (half(0x65, I, 0, TOP), half(0x41, P, 0, BOTTOM));
        let (second, third) = (half(0x41, P, 1, TOP), half(0x41, P, 1, BOTTOM));
        let expected = [
            sample(&[AUD, &top, &bottom]),
            sample(&[AUD, &second, &third]),
        ];
        // In a packet for each half, or for both.
        let halves = vec![
            packet(&[0], stream(&[AUD, &sps, &pps, &top])),
            packet(&[1800], stream(&[AUD, &bottom])),
            packet(&[3600], stream(&[AUD, &second])),
            packet(&[5400], stream(&[AUD, &third])),
        ];
        let wholes = vec![
            packet(&[0], stream(&[AUD, &sps, &pps, &top, AUD, &bottom])),
            packet(&[3600], stream(&[AUD, &second, &third])),
        ];
        for packets in [halves, wholes] {
            let video = one(packets);
            assert_eq!(video.height, 288);
            assert_eq!(times(&video), [(0, 0, 3600), (3600, 3600, 3600)]);
            assert_eq!(keys(&video), [true, false]);
            assert!(video.samples.iter().map(|s| &s.bytes).eq(&expected));
        }
        // Halves of the same side or of different pictures stay apart.
        for next in [
            half(0x41, P, 0, TOP),
            half(0x41, P, 1, BOTTOM),
            half(1, P, 0, BOTTOM),
        ] {
            let first = packet(&[0], stream(&[&sps, &pps, &top]));
            let video = one(vec![first, packet(&[1800], stream(&[&next]))]);
            assert_eq!(video.samples.len(), 2);
        }
    }

    #[test]
    fn pictures_are_found_wherever_packets_start() {
        let (sps, pps) = (sps(0, 20, false), pps(0, 0));
        let all = [idr(0), other(1), other(2), other(3), other(4), other(5)];
        let further = slice(0x41, 7, P, 0, (1, 4));
        let mut bytes = stream(&[&sps, &pps, &all[0], &all[1], &further]);
        let cut = bytes.len() - 5;
        // A delimiter is there twice, and then not at all.
        bytes.extend(stream(&[AUD, AUD, &all[2], &all[3], AUD, &all[4], &all[5]]));
        let late = bytes.len() - 3;
        let packets = vec![
            packet(&[9000], bytes[..cut].to_vec()),
            // The first picture that starts here is the third.
            packet(&[16_200], bytes[cut..late].to_vec()),
            packet(&[], bytes[late..].to_vec()),
        ];
        let video = one(packets);
        let expected: Vec<_> = (0..6).map(|n| 9000 + n * 3600).collect();
        let shown: Vec<_> = times(&video).iter().map(|time| time.1).collect();
        assert_eq!(shown, expected);
        assert_eq!(video.samples[1].bytes, sample(&[&all[1], &further]));
        assert_eq!(video.samples[2].bytes, sample(&[AUD, &all[2]]));
        assert_eq!(video.samples[5].bytes, sample(&[&all[5]]));
        // Without another demuxer alone, a browser still gets one picture for each packet.
        let whole = || vec![packet(&[0], bytes.clone())];
        assert!(parse(whole(), Avc::<false>::new(), None, true).is_none());
        // Without any time, nobody knows when to show them.
        assert!(open(vec![packet(&[], bytes.clone())]).is_none());
        assert_eq!(one(whole()).samples.len(), 6);
    }

    #[test]
    fn times_to_show_pictures_are_enough() {
        let (sps, pps) = (sps(0, 20, false), pps(0, 0));
        let shown = [7200, 21_600, 14_400, 10_800, 18_000];
        let packets = shown.iter().enumerate().map(|(at, &pts)| {
            let unit = if at == 0 { idr(0) } else { other(at as u32) };
            packet(&[pts], stream(&[&sps, &pps, &unit]))
        });
        let video = one(packets.collect());
        // Every picture is decoded before it is shown, in this order.
        assert_eq!(
            times(&video),
            [
                (0, 7200, 3600),
                (3600, 21_600, 3600),
                (7200, 14_400, 3600),
                (10_800, 10_800, 3600),
                (14_400, 18_000, 3600)
            ]
        );
        // The clock does not go below zero, and never stands still.
        let early = [0, 7200, 3600].iter().enumerate().map(|(at, &pts)| {
            let unit = if at == 0 { idr(0) } else { other(at as u32) };
            packet(&[pts], stream(&[&sps, &pps, &unit]))
        });
        let video = one(early.collect());
        assert!(video.samples.is_sorted_by(|a, b| a.dts < b.dts));
        assert!(video.samples.iter().map(|s| s.pts).eq([0, 7200, 3600]));
    }

    #[test]
    fn lost_bytes_cost_only_what_they_were_part_of() {
        let (sps, pps) = (sps(0, 20, false), pps(0, 0));
        let cut_header = &sps[..3];
        let video = one(vec![
            packet(&[0], stream(&[&sps, &pps, &idr(0)])),
            packet(&[3600], stream(&[AUD, &other(1)[..1]])),
            packet(&[7200], stream(&[cut_header, &other(2), &[]])),
            packet(&[10_800], stream(&[&other(3), &[0x41]])),
        ]);
        assert_eq!(
            times(&video),
            [(0, 0, 7200), (7200, 7200, 3600), (10_800, 10_800, 3600)]
        );
        // The number of a header that is not there.
        let lost = slice(0x41, 0, P, 9, (1, 4));
        let video = one(vec![
            packet(&[0], stream(&[&sps, &pps, &idr(0)])),
            packet(&[3600], stream(&[&lost])),
        ]);
        assert_eq!(video.samples.len(), 1);
    }

    #[test]
    fn a_flood_of_units_or_pictures_ends() {
        let (sps, pps) = (sps(0, 20, false), pps(0, 0));
        let start = stream(&[&sps, &pps, &idr(0)]);
        let units = [&start[..], &b"\0\0\x01\x0c".repeat(2 * MAX_UNITS)].concat();
        assert!(open(vec![packet(&[0], units)]).is_none());
        let pictures = [&start[..], &stream(&[&other(1)]).repeat(MAX_PICTURES)].concat();
        assert!(open(vec![packet(&[0], pictures)]).is_none());
    }
}
