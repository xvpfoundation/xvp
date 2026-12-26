//! Convert a single independent HLS segment without decoding or changing
//! either media clock. The general demuxer handles all other inputs. A host
//! without one asks for more than what is beyond doubt, and one that feeds its own
//! decoders for everything that they can play.

mod aac;
pub mod arrival;
pub(crate) use aac::{LOOK as ENOUGH_UNITS, hidden_layers};
mod av1;
pub use av1::colors as av1_colors;
mod avc;
pub(crate) use avc::Layout as AvcLayout;
pub use avc::{Signal as AvcSignal, signal as avc_signal};
mod bits;
mod dolby;
pub(crate) use dolby::channels as eac3_channels;
mod hevc;
pub(crate) use hevc::{held as hevc_held, size as hevc_size, transfer as hevc_transfer};
mod id3;
pub(crate) use id3::size as id3_size;
mod latm;
pub(crate) use latm::{Layout as LatmLayout, read as read_latm};
mod mp4;
pub(crate) use mp4::Writer;
mod mpeg;
mod packed;
pub use packed::{is_packed_audio, packed_audio};
mod pictures;
pub(crate) use pictures::{Number, Place, start as after_start_code, units as marked_units};
pub mod replay;
mod sound;
mod ts;
pub use ts::cut::{Cut, Cutter};
pub(crate) use ts::{Table, loose, timestamp};
mod units;
pub(crate) use units::{Seen, Shape, Units};

struct Sample {
    dts: u64,
    pts: u64,
    duration: u32,
    key: bool,
    bytes: Vec<u8>,
}

/// Width to height.
type Ratio = (u32, u32);

struct Video {
    /// Of the sample entry.
    name: [u8; 4],
    width: u16,
    height: u16,
    /// The shape of one sample, when stated.
    aspect: Option<Ratio>,
    /// What describes the decoder and the colors, by the names of the boxes.
    boxes: Vec<([u8; 4], Vec<u8>)>,
    samples: Vec<Sample>,
}

impl Sample {
    /// One of which only the bytes count.
    fn untimed(bytes: &[u8]) -> Self {
        Self {
            dts: 0,
            pts: 0,
            duration: 0,
            key: true,
            bytes: bytes.to_vec(),
        }
    }
}

/// What to add to the configuration of AAC for the layers that its units hold although
/// nothing in front of them says so. The first sixteen units are enough.
pub(crate) fn aac_layers(config: &[u8], units: &[&[u8]]) -> Vec<u8> {
    let units: Vec<_> = units.iter().map(|unit| Sample::untimed(unit)).collect();
    aac::layers(config, &units)
}

/// How sound is coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    Aac,
    Mp3,
    Ac3,
    Eac3,
}

struct Audio {
    codec: Codec,
    rate: u32,
    /// How many, not the number of their arrangement.
    channels: u16,
    /// Samples in a unit without a gap behind it.
    unit: u32,
    /// Empty if the decoder needs no more than the sound itself.
    config: Vec<u8>,
    samples: Vec<Sample>,
    /// When the next frame starts, in ticks of a transport stream, and what is here of it.
    rest: Option<(u64, Vec<u8>)>,
}

impl Audio {
    // Take away what starts at a time or later, in ticks of a transport stream.
    fn split_off(&mut self, time: u64) -> Self {
        let from = time * u64::from(self.rate);
        let at = self.samples.partition_point(|s| s.pts * 90_000 < from);
        Self {
            config: self.config.clone(),
            samples: self.samples.split_off(at),
            rest: None,
            ..*self
        }
    }
}

// A PES can hold many access units. Check the actual span after unpacking
// both tracks, including the last sample, before granting the fast path.
fn extent(samples: &[Sample], rate: u32) -> Option<(u64, u64)> {
    let scale = u64::from(rate);
    let ticks = |value: u64| (value * 90_000 + scale / 2) / scale;
    let start = samples.iter().map(|s| s.pts).min()?;
    let end = samples
        .iter()
        .map(|s| s.pts + u64::from(s.duration))
        .max()?;
    Some((ticks(start), ticks(end)))
}

/// What the decoders of a caller play besides H.264 and AAC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accepts {
    /// Pictures in H.265.
    pub hevc: bool,
    /// Sound in AC-3.
    pub ac3: bool,
    /// Sound in E-AC-3, also with Dolby Atmos.
    pub eac3: bool,
    /// Sound in MP3.
    pub mp3: bool,
}

impl Accepts {
    /// Everything that this module can convert.
    pub const ALL: Self = Self {
        hevc: true,
        ac3: true,
        eac3: true,
        mp3: true,
    };
}

/// Bound the worker's temporary copies independently of the download budget.
const MAX_SEGMENT: usize = 8 * 1024 * 1024;
/// The same if nobody else converts it: ten seconds with 50 megabits in each.
const MAX_ALONE: usize = 64 * 1024 * 1024;

/// A self-initializing fragmented MP4 and the first presentation timestamp
/// in seconds, in the same coordinate system as the original segment.
pub struct Fragment {
    /// MP4 initialization segment followed by one media fragment.
    pub bytes: Vec<u8>,
    /// Minimum presentation time before playlist alignment.
    pub origin: f64,
    /// Whether the segment states its times. If not, its clock starts at zero, and only the
    /// playlist knows where it belongs.
    pub timed: bool,
    /// Where another initialization segment with a media fragment starts in the bytes,
    /// because the headers of the pictures changed. Read each part on its own. Only a
    /// caller that feeds its own decoders gets more than one.
    pub changes: Vec<usize>,
}

/// What the segments before another one leave for it. Each segment can say again how its
/// pictures are coded, but not all of them do. And whoever cuts a broadcast into segments
/// also cuts through its sound.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Past {
    tables: Option<ts::Tables>,
    pictures: Option<Known>,
    sound: Option<Rest>,
    /// The configuration of AAC, with the layers that were found in it. A segment can be too
    /// short to find them, or begin where the encoder left one out.
    layers: Vec<u8>,
    /// The configuration in the framing of broadcasts, which only some frames state.
    latm: Option<latm::Layout>,
}

/// The headers of pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Known {
    Avc(pictures::Sets<avc::Sequence>),
    Hevc(pictures::Sets<hevc::Sequence>),
}

/// A packet of sound that goes on in the next segment.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rest {
    end: ts::End,
    /// What nobody could play so far, with its time.
    packet: ts::Pes,
}

impl Past {
    /// Read what some part of a transport stream says about all of it: the header that a
    /// playlist names, or another segment. None if it is no transport stream.
    pub fn read(data: &[u8], accepts: Accepts) -> Option<Self> {
        if data.len() > MAX_ALONE {
            return None;
        }
        let program = ts::demux::<true>(data, true, accepts, &Self::default())?;
        let hevc = program.tables.hevc();
        let pictures = program.video.map(|packets| {
            if hevc {
                Known::Hevc(pictures::learn(&packets, hevc::Hevc::new()))
            } else {
                Known::Avc(pictures::learn(&packets, avc::Avc::<true>::new()))
            }
        });
        Some(Self {
            tables: Some(program.tables),
            pictures,
            ..Self::default()
        })
    }

    /// Whether the stream says that it has pictures, and sound. Some of it can lack them.
    pub fn tracks(&self) -> [bool; 2] {
        self.tables.map_or([false; 2], |tables| tables.tracks())
    }

    /// The same for a segment that does not come right after.
    #[must_use]
    pub fn apart(&self) -> Self {
        Self {
            sound: None,
            ..self.clone()
        }
    }

    /// Give AAC the layers that it had before, and say which it has now. Its decoder can
    /// do without them again, but a new decoder for each change is heard.
    fn layers(&self, audio: Option<&mut Audio>) -> Vec<u8> {
        let Some(audio) = audio.filter(|audio| audio.codec == Codec::Aac) else {
            return self.layers.clone();
        };
        // They are behind the first two bytes, which say everything else.
        let (known, found) = (&self.layers, &mut audio.config);
        if known.len() > found.len() && known.get(..2) == found.get(..2) {
            found.clone_from(known);
        }
        audio.config.clone()
    }
}

/// Why a segment is not converted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Its pictures need headers that neither it nor the past has.
    Headless,
    /// It is damaged, or holds something that nobody reads here.
    Unknown,
}

/// Accept a transport stream with one AVC track, one AAC track or both, or decline
/// the entire conversion. The caller retains the original input for fallback, even
/// on a late error.
///
/// If it has no fallback, it is `alone`. Then extra tracks are left out, pictures and
/// sound may have gaps, and one of them may end before the other.
pub fn transport_stream(data: &[u8], alone: bool) -> Option<Fragment> {
    let made = convert::<false>(data, alone, Accepts::default(), &Past::default());
    made.ok().map(|(fragment, _)| fragment)
}

/// The same for a caller without a fallback that takes the samples out and feeds its own
/// decoders. It says what came before, and gets that for the next segment.
///
/// A browser ends the session at a segment that it dislikes, so only such a caller gets
/// these: other codecs, segments that start without a key picture or lack one of their
/// tracks, headers that change half way, pictures in two halves or without a time of their
/// own, sound in the framing of broadcasts (LATM), and segments that lost a few packets. A
/// key picture is then any that a decoder can start with, and AAC says if it hides an upper
/// band (HE-AAC) or makes two channels of one (its version 2).
///
/// A frame of sound that the segment before cut in two starts earlier than the fragment
/// says, because the origin is where the segment starts without it.
pub fn transport_stream_with(
    data: &[u8],
    accepts: Accepts,
    past: &Past,
) -> Result<(Fragment, Past), Refusal> {
    let made = convert::<true>(data, true, accepts, past);
    if made.is_err() && past.sound.is_some() {
        // Half a frame is not worth a segment.
        return convert::<true>(data, true, accepts, &past.apart());
    }
    made
}

// If it is `FREE`, the caller feeds its own decoders. A constant, so that a browser does
// not download what it never uses.
fn convert<const FREE: bool>(
    data: &[u8],
    alone: bool,
    accepts: Accepts,
    past: &Past,
) -> Result<(Fragment, Past), Refusal> {
    const NO: Refusal = Refusal::Unknown;
    let limit = if alone { MAX_ALONE } else { MAX_SEGMENT };
    if data.len() > limit {
        return Err(NO);
    }
    let mut program = ts::demux::<FREE>(data, alone, accepts, past).ok_or(NO)?;
    // Near the 33-bit wrap the general demuxer can interpret the original
    // timestamps as negative. Never change time domains between segments.
    const MINUTE: u64 = 60 * 90_000;
    const WRAP: u64 = 1 << 33;
    let near = |time: u64| time >= WRAP - MINUTE;
    if program.packets().any(|p| near(p.pts) || near(p.dts)) {
        if !alone {
            return Err(NO);
        }
        // The clock starts over within this segment.
        for packet in program.packets() {
            for time in [&mut packet.pts, &mut packet.dts] {
                *time += if *time < MINUTE { WRAP } else { 0 };
            }
        }
    }
    // A packet that began in the segment before does not tell where this one starts.
    let own = |track: &Option<Vec<ts::Pes>>, skip| {
        let packets = track.iter().flatten().skip(skip);
        packets.filter(|p| p.times > 0).map(|p| p.pts).min()
    };
    let heard = own(&program.audio, program.resumed.into());
    let first = heard.into_iter().chain(own(&program.video, 0)).min();
    let first = first.ok_or(NO)?;
    if program
        .packets()
        .any(|p| p.pts.abs_diff(first) > MINUTE || p.dts.abs_diff(first) > MINUTE)
    {
        return Err(NO);
    }
    let mut latm = latm::Latm::new(past.latm.clone());
    let audio = match program.audio {
        Some(audio) => Some(match program.tables.sound() {
            ts::Sound::Adts => sound::parse(audio, aac::Adts::<FREE>::new(alone), alone),
            _ if !FREE => return Err(NO),
            ts::Sound::Latm => sound::parse(audio, &mut latm, alone),
            ts::Sound::Mpeg => sound::parse(audio, mpeg::Mpeg::default(), alone),
            ts::Sound::Dolby => sound::parse(audio, dolby::Dolby::new(accepts), alone),
        }),
        None => None,
    };
    let mut audio = audio.map(|audio| audio.ok_or(NO)).transpose()?;
    let layers = past.layers(audio.as_mut());
    let mut known = past.pictures.clone().filter(|_| FREE);
    let pictured = program.video.is_some();
    let videos = match program.video {
        Some(video) if FREE && program.tables.hevc() => {
            let earlier = known.and_then(|known| match known {
                Known::Hevc(sets) => Some(sets),
                Known::Avc(_) => None,
            });
            let codec = hevc::Hevc::new();
            let read = pictures::parse(video, codec, earlier, alone).ok_or(NO)?;
            known = Some(Known::Hevc(read.sets));
            read.videos
        }
        Some(video) => {
            let earlier = known.and_then(|known| match known {
                Known::Avc(sets) => Some(sets),
                Known::Hevc(_) => None,
            });
            let codec = avc::Avc::<FREE>::new();
            let read = pictures::parse(video, codec, earlier, alone).ok_or(NO)?;
            known = Some(Known::Avc(read.sets));
            read.videos
        }
        None => Vec::new(),
    };
    if FREE && pictured && videos.is_empty() {
        return Err(Refusal::Headless);
    }
    let sound = audio.iter().map(|a| {
        let (start, end) = extent(&a.samples, a.rate)?;
        let after = heard.unwrap_or(u64::MAX);
        let resumed = FREE && program.resumed;
        Some((if resumed { start.max(after) } else { start }, end))
    });
    let pictures = videos.iter().map(|v| extent(&v.samples, 90_000));
    let spans = sound
        .chain(pictures)
        .collect::<Option<Vec<_>>>()
        .ok_or(NO)?;
    if spans.iter().any(|&(_, end)| end > first + MINUTE) {
        return Err(NO);
    }
    // A long offset might be intentional. Leave that decision to the full
    // demuxer rather than extending a track into the following segment.
    if let [(a, a_end), (v, v_end)] = spans[..]
        && !alone
        && (a.abs_diff(v) > 45_000 || a_end.abs_diff(v_end) > 45_000)
    {
        return Err(NO);
    }
    // What was lost at the start, or found without a time, moves it. Rounding does not.
    const ROUNDING: u64 = 9;
    let start = spans.iter().map(|&(start, _)| start).min().ok_or(NO)?;
    let moved = FREE && start.abs_diff(first) > ROUNDING;
    let rest = audio.as_ref().and_then(|audio| audio.rest.clone());
    let sound = program.end.zip(rest).and_then(|(end, (time, bytes))| {
        let pts = time % WRAP;
        let packet = ts::Pes {
            pts,
            dts: pts,
            times: 1,
            bytes,
        };
        let over = end.is_whole() && packet.bytes.is_empty();
        (!over).then_some(Rest { end, packet })
    });
    let past = Past {
        tables: Some(program.tables),
        pictures: known,
        sound,
        layers,
        latm: latm.layout(),
    };
    let (bytes, changes) = if FREE {
        join(videos, audio, limit).ok_or(NO)?
    } else {
        // A browser gets no pictures whose headers change.
        let bytes = mp4::mux(videos.into_iter().next(), audio, limit).ok_or(NO)?;
        (bytes, Vec::new())
    };
    let fragment = Fragment {
        bytes,
        origin: seconds(if moved { start } else { first }),
        timed: true,
        changes,
    };
    Ok((fragment, past))
}

/// Match AVFormatContext.start_time's microsecond resolution.
fn seconds(ticks: u64) -> f64 {
    ((ticks * 1_000_000 + 45_000) / 90_000) as f64 / 1_000_000.
}

// Write the pictures under each of their headers, together with the sound of that time.
// Says where the second and later ones start.
fn join(
    videos: Vec<Video>,
    mut audio: Option<Audio>,
    limit: usize,
) -> Option<(Vec<u8>, Vec<usize>)> {
    let mut bytes = Vec::new();
    let mut changes = Vec::new();
    let mut videos = videos.into_iter().peekable();
    loop {
        let video = videos.next();
        let shown = videos.peek().map(|next| next.samples.iter().map(|s| s.pts));
        let end = shown.and_then(Iterator::min);
        let later = audio.as_mut().zip(end).map(|(all, end)| all.split_off(end));
        // Pictures can change their headers before the next frame of sound.
        let sound = audio.filter(|sound| !sound.samples.is_empty());
        audio = later;
        let part = mp4::mux(video, sound, limit.checked_sub(bytes.len())?)?;
        if bytes.is_empty() {
            bytes = part;
        } else {
            changes.push(bytes.len());
            bytes.extend(part);
        }
        if end.is_none() {
            return Some((bytes, changes));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::Kind;
    use crate::fragment::{Header, Sample};
    use crate::time::Time;

    const FILM: &[u8] = include_bytes!("../../tests/damaged/samples/broadcast.ts");

    const PICTURES: u8 = 0xe0;
    const SOUND: u8 = 0xc0;

    /// Move the timestamps of tracks, which are at the start of their packets.
    fn moved(tracks: &[u8], by: impl Fn(u64) -> u64) -> Vec<u8> {
        let mut film = FILM.to_vec();
        for packet in film.as_chunks_mut::<188>().0 {
            let skip = if packet[3] & 0x20 > 0 {
                5 + usize::from(packet[4])
            } else {
                4
            };
            let payload = &mut packet[skip..];
            let [0, 0, 1, stream, _, _, _, mode, _, times @ ..] = payload else {
                continue;
            };
            if !tracks.contains(stream) {
                continue;
            }
            for time in times.chunks_mut(5).take(usize::from(*mode >> 6) - 1) {
                let old = (u64::from(time[0] & 14) << 29)
                    | (u64::from(time[1]) << 22)
                    | (u64::from(time[2] >> 1) << 15)
                    | (u64::from(time[3]) << 7)
                    | u64::from(time[4] >> 1);
                let new = by(old) % (1 << 33);
                time[0] = time[0] & 0xf1 | (new >> 29) as u8 & 14;
                time[1] = (new >> 22) as u8;
                time[2] = (new >> 14) as u8 | 1;
                time[3] = (new >> 7) as u8;
                time[4] = (new << 1) as u8 | 1;
            }
        }
        film
    }

    #[test]
    fn a_track_can_end_early_only_without_another_demuxer() {
        assert!(transport_stream(FILM, false).is_some());
        let late = moved(&[SOUND], |time| time + 90_000);
        assert!(transport_stream(&late, false).is_none());
        assert!(transport_stream(&late, true).is_some());
        let far = moved(&[SOUND], |time| time + 100 * 90_000);
        assert!(transport_stream(&far, true).is_none());
    }

    #[test]
    fn a_clock_starts_over_within_a_segment() {
        let origin = transport_stream(FILM, true).unwrap().origin;
        let ticks = (origin * 90_000.) as u64;
        // A moment after the first picture.
        let turn = (1 << 33) - ticks - 9_000;
        let film = moved(&[PICTURES, SOUND], |time| time + turn);
        assert!(transport_stream(&film, false).is_none());
        let start = transport_stream(&film, true).unwrap().origin;
        assert!((start - origin - turn as f64 / 90_000.).abs() < 1e-5);
    }

    /// What someone with decoders gets, read again.
    fn open(data: &[u8]) -> Option<(Fragment, Vec<Sample>)> {
        let made = transport_stream_with(data, Accepts::ALL, &Past::default());
        let (made, _) = made.ok()?;
        let header = Header::read(&made.bytes).unwrap();
        let samples = header.samples(&made.bytes).unwrap();
        assert!(made.timed && !samples.is_empty());
        let start = samples.iter().map(|sample| sample.present).min().unwrap();
        assert!((start.as_seconds() - made.origin).abs() < 1e-4);
        Some((made, samples))
    }

    #[test]
    fn a_tidy_segment_is_the_same_for_everybody() {
        let web = transport_stream(FILM, false).unwrap();
        for made in [transport_stream(FILM, true).unwrap(), open(FILM).unwrap().0] {
            assert_eq!(made.bytes, web.bytes);
            assert_eq!((made.origin, made.changes), (web.origin, Vec::new()));
        }
    }

    #[test]
    fn a_segment_can_start_and_end_anywhere() {
        let packets = FILM.as_chunks::<188>().0;
        // The tables stay in front.
        let tables = packets
            .iter()
            .position(|packet| packet[1] & 31 == 1)
            .unwrap();
        let (tables, media) = packets.split_at(tables);
        let whole = open(FILM).unwrap().1.len();
        let mut counts = Vec::new();
        for from in 0..media.len() {
            let film = [tables, &media[from..]].concat();
            if let Some((_, samples)) = open(film.as_flattened()) {
                counts.push(samples.len());
            }
            let film = [tables, &media[..from]].concat();
            let _ = open(film.as_flattened());
        }
        // Behind the last headers, nobody can read the pictures any more.
        assert!(counts.len() >= media.len() / 2, "{counts:?}");
        assert!(counts.is_sorted_by(|a, b| a >= b));
        assert!(counts.iter().all(|&count| count <= whole));
    }

    /// The tables of the film, and everything behind them.
    fn split() -> (&'static [[u8; 188]], &'static [[u8; 188]]) {
        let packets = FILM.as_chunks::<188>().0;
        let start = |packet: &[u8; 188]| packet[1] & 31 == 1;
        packets.split_at(packets.iter().position(start).unwrap())
    }

    /// What each sample holds with its time, for the pictures and for the sound.
    fn contents(made: &Fragment) -> [Vec<(Time, Vec<u8>)>; 2] {
        let header = Header::read(&made.bytes).unwrap();
        let samples = header.samples(&made.bytes).unwrap();
        [Kind::Video, Kind::Audio].map(|kind| {
            let samples = samples.iter();
            let samples = samples.filter(|s| header.tracks()[s.track].kind == kind);
            let bytes = |s: &Sample| made.bytes[s.offset..][..s.size].to_vec();
            samples.map(|s| (s.decode, bytes(s))).collect()
        })
    }

    #[test]
    fn sound_goes_on_over_the_border_of_two_segments() {
        let (tables, media) = split();
        let whole = contents(&open(FILM).unwrap().0);
        let start = Past::default();
        let mut mended = 0;
        for at in 0..media.len() {
            let [first, second] = [&media[..at], &media[at..]].map(|m| [tables, m].concat());
            let first = transport_stream_with(first.as_flattened(), Accepts::ALL, &start);
            let Ok((first, past)) = first else {
                continue;
            };
            let read = |past: &Past| {
                let made = transport_stream_with(second.as_flattened(), Accepts::ALL, past);
                Some(made.ok()?.0)
            };
            let (Some(second), Some(apart)) = (read(&past), read(&past.apart())) else {
                continue;
            };
            // It says nothing about where the segment starts.
            assert_eq!(second.origin, apart.origin, "{at}");
            let [heard, next, alone] = [&first, &second, &apart].map(|made| {
                let [_, sound] = contents(made);
                sound
            });
            let sound = [&heard[..], &next].concat();
            assert_eq!(sound, whole[1], "{at}");
            mended += usize::from(next.len() > alone.len());
        }
        assert!(mended > media.len() / 4, "{mended} of {}", media.len());
    }

    #[test]
    fn half_a_frame_counts_only_right_behind_its_beginning() {
        let (tables, media) = split();
        let start = Past::default();
        let is_sound = |packet: &[u8; 188]| packet[1] & 31 == 1 && packet[2] == 1;
        let sounds: Vec<_> = (0..media.len())
            .filter(|&at| is_sound(&media[at]))
            .collect();
        // Cut in the middle of a packet of sound that takes several here.
        let inner = |&&at: &&usize| media[at][1] & 0x40 == 0;
        let at = *sounds.iter().filter(inner).nth(2).unwrap();
        let first = [tables, &media[..at]].concat();
        let (_, past) = transport_stream_with(first.as_flattened(), Accepts::ALL, &start).unwrap();
        assert!(past.sound.is_some());
        let count = |media: &[[u8; 188]], past: &Past| {
            let next = [tables, media].concat();
            let made = transport_stream_with(next.as_flattened(), Accepts::ALL, past).unwrap();
            contents(&made.0)[1].len()
        };
        let alone = count(&media[at..], &start);
        assert!(count(&media[at..], &past) > alone);
        assert_eq!(count(&media[at..], &past.apart()), alone);
        // The next packet of sound is missing.
        let later = *sounds.iter().find(|&&next| next > at).unwrap();
        assert_eq!(
            count(&media[later..], &past),
            count(&media[later..], &start)
        );
    }

    #[test]
    fn a_header_of_its_own_says_how_to_read_segments() {
        let (tables, media) = split();
        let whole = contents(&open(FILM).unwrap().0);
        let known = Past::read(FILM, Accepts::ALL).unwrap();
        // Nothing but the tables, which the segment lacks.
        let header = Past::read(tables.as_flattened(), Accepts::ALL).unwrap();
        let bare = media.iter().copied();
        let bare: Vec<_> = bare.filter(|packet| packet[1] & 31 == 1).collect();
        let bare = bare.as_flattened();
        let none = transport_stream_with(bare, Accepts::ALL, &Past::default());
        assert_eq!(none.err(), Some(Refusal::Unknown));
        for past in [&header, &known] {
            let (made, next) = transport_stream_with(bare, Accepts::ALL, past).unwrap();
            assert_eq!(contents(&made), whole);
            // Only the units themselves say which layers they have.
            let next = Past {
                layers: Vec::new(),
                ..next.apart()
            };
            assert_eq!(next, known);
        }
        // Behind the last headers.
        let last = media.len() - 1;
        let tail = (0..last).rev().find_map(|at| {
            let late = [tables, &media[at..]].concat();
            let made = transport_stream_with(late.as_flattened(), Accepts::ALL, &Past::default());
            (made.err() == Some(Refusal::Headless)).then_some(late)
        });
        let tail = tail.unwrap();
        let (made, _) = transport_stream_with(tail.as_flattened(), Accepts::ALL, &known).unwrap();
        let shown = &contents(&made)[0];
        assert_eq!(shown[..], whole[0][whole[0].len() - shown.len()..]);
        // No transport stream, half a table and nothing.
        for data in [
            &b"ftyp"[..],
            &[],
            &tables.as_flattened()[..100],
            &[0x47; 188],
        ] {
            assert!(Past::read(data, Accepts::ALL).is_none());
        }
    }

    #[test]
    fn a_clock_starts_over_between_the_tracks() {
        let ticks = (transport_stream(FILM, true).unwrap().origin * 90_000.).round() as u64;
        let turn = (1 << 33) - ticks;
        // Everything is about the same time, but the numbers are far apart.
        for by in [-20_000_i64, -1, 0, 1, 20_000] {
            let film = moved(&[PICTURES, SOUND], |time| {
                time.wrapping_add(turn).wrapping_add_signed(by)
            });
            let (made, samples) = open(&film).unwrap();
            let steady = open(FILM).unwrap().1;
            let length = |all: &[Sample]| {
                let times = all.iter().map(|sample| sample.present.as_seconds());
                let ends = times.fold((f64::MAX, 0_f64), |(a, b), t| (a.min(t), b.max(t)));
                ends.1 - ends.0
            };
            assert!((length(&samples) - length(&steady)).abs() < 1e-3, "{by}");
            assert_eq!(samples.len(), steady.len());
            assert!(made.origin >= 0.);
        }
    }

    /// Pictures at 10 a second, each with a byte of its own.
    fn video(width: u16, times: std::ops::Range<u64>) -> Video {
        let samples = times.map(|n| super::Sample {
            dts: n * 9000,
            pts: n * 9000,
            duration: 9000,
            key: true,
            bytes: vec![n as u8],
        });
        Video {
            name: *b"avc1",
            width,
            height: 90,
            aspect: None,
            boxes: vec![(*b"avcC", vec![1, 100, 0, 30, 0xff, 0xe0, 0])],
            samples: samples.collect(),
        }
    }

    fn sound(times: impl Iterator<Item = u64>) -> Audio {
        let samples = times.map(|n| super::Sample {
            dts: n * 1536,
            pts: n * 1536,
            duration: 1536,
            key: true,
            bytes: vec![0x80 | n as u8],
        });
        Audio {
            codec: Codec::Ac3,
            rate: 48_000,
            channels: 2,
            unit: 1536,
            config: vec![0x10, 0x10, 0x40],
            samples: samples.collect(),
            rest: None,
        }
    }

    #[test]
    fn other_headers_make_another_part_with_the_sound_of_its_time() {
        let videos = vec![video(160, 0..5), video(320, 5..6), video(160, 6..10)];
        // The second part is over before another frame of sound starts.
        let audio = sound((0..31).filter(|n| !(15..19).contains(n)));
        let (bytes, changes) = join(videos, Some(audio), MAX_ALONE).unwrap();
        assert_eq!(changes.len(), 2);
        let mut parts = Vec::new();
        let ends = changes.iter().copied().chain([bytes.len()]);
        let mut start = 0;
        for end in ends {
            // Each part has a header of its own, and stands for itself.
            parts.push(&bytes[start..end]);
            start = end;
        }
        let read = |part: &[u8]| {
            let header = Header::read(part).unwrap();
            let samples = header.samples(part).unwrap();
            let bytes = samples.iter().map(|sample| part[sample.offset]);
            let (sound, pictures): (Vec<_>, Vec<_>) = bytes.partition(|byte| byte & 0x80 != 0);
            (header.tracks().len(), pictures, sound.len())
        };
        assert_eq!(read(parts[0]), (2, vec![0, 1, 2, 3, 4], 15));
        assert_eq!(read(parts[1]), (1, vec![5], 0));
        assert_eq!(read(parts[2]), (2, vec![6, 7, 8, 9], 12));
        // The limit counts for all of them.
        let videos = || vec![video(160, 0..5), video(320, 5..6)];
        assert!(join(videos(), None, 1000).is_none());
        assert!(join(videos(), None, 4000).is_some());
    }
}
