//! Reads files that our own readers do not understand.
//!
//! FFmpeg says what is in a file and gives out one packet after the other. What is left is to
//! find the right place after a seek: many formats have no index, and then FFmpeg lands
//! somewhere in the middle of pictures that need others.

use super::{
    adts::Head,
    file::{About, File, Packet},
    library::Library,
    table, track,
};
use std::{
    collections::VecDeque,
    io::{self, ErrorKind},
};
use xvp_core::{
    file::{Chapter, Kind},
    order::{rank, sort_by_key},
    time::Time,
};
use xvp_native::playback::{Bytes, Contents, Reader, Sample};

/// So much is kept in memory while it looks for a picture that needs no others.
const MAX_AHEAD: usize = 32 << 20;
/// So often in a row something can be damaged without a new byte.
const MAX_STUCK: u32 = 32;
/// A decoder of sound is right after this much of it.
const SETTLE: Time = Time::from_millis(100);
/// So many packets have to be enough to see one of every track.
const FIRST: usize = 100;

/// See the [module](self).
pub struct Scout {
    library: Library,
    file: Option<File>,
    /// The bytes of a file that was not opened again, because somebody wanted to go elsewhere.
    bytes: Option<Box<dyn Bytes>>,
    /// What there is of [`Contents::tracks`].
    strands: Vec<Strand>,
    /// The time in the file at which the presentation starts.
    origin: i64,
    /// The track that says where decoding can begin.
    guide: Option<usize>,
    /// Whether it is still where the file was opened.
    is_new: bool,
    /// What was read already.
    ahead: VecDeque<Sample>,
    /// How many bytes had come when something was damaged, and how often since then.
    stuck: (u64, u32),
}

/// One track.
struct Strand {
    /// Its number in the file.
    index: usize,
    kind: Kind,
    is_wanted: bool,
    /// Whether its frames have headers that nobody wants.
    has_heads: bool,
    /// When its first sample is due.
    start: Option<Time>,
    /// When the last sample was decoded, and when it is over.
    decoded: Option<Time>,
    end: Option<Time>,
}

impl Scout {
    /// Nothing is open yet.
    pub fn new(library: Library) -> Self {
        Self {
            library,
            file: None,
            bytes: None,
            strands: Vec::new(),
            origin: 0,
            guide: None,
            is_new: true,
            ahead: VecDeque::new(),
            stuck: (0, 0),
        }
    }

    fn file(&mut self) -> io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("The file is not open"))
    }

    /// When something happens in the presentation.
    fn time(&self, units: i64) -> Time {
        Time::from_units(units.saturating_sub(self.origin))
    }

    /// The next sample of a track that somebody knows, whether it is wanted or not.
    fn read(&mut self) -> io::Result<Option<Sample>> {
        self.is_new = false;
        loop {
            let file = self.file()?;
            let packet = match file.next() {
                Err(error) if error.kind() == ErrorKind::InvalidData => {
                    // Some formats never get any further from here.
                    let count = file.count();
                    if self.stuck.0 != count {
                        self.stuck = (count, 0);
                    }
                    self.stuck.1 += 1;
                    if self.stuck.1 > MAX_STUCK {
                        return Ok(None);
                    }
                    return Err(error);
                }
                packet => packet?,
            };
            let Some(packet) = packet else {
                return Ok(None);
            };
            self.stuck = (0, 0);
            let mut strands = self.strands.iter();
            // Some formats find another track on the way, and nobody knows of it.
            if let Some(track) = strands.position(|strand| strand.index == packet.track) {
                return Ok(Some(self.sample(track, packet)));
            }
        }
    }

    fn sample(&mut self, track: usize, packet: Packet) -> Sample {
        let time = |units: Option<i64>| units.map(|units| self.time(units));
        let (mut present, mut decode) = (time(packet.present), time(packet.decode));
        let duration = Time::from_units(packet.length);
        let strand = &mut self.strands[track];
        if strand.kind == Kind::Audio {
            // Sound goes on where the last one ended.
            present = present.or(strand.end);
            strand.end = present.map(|start| start + duration);
        }
        if let Some(time) = &mut decode {
            *time = strand.decoded.map_or(*time, |last| last.max(*time));
            strand.decoded = Some(*time);
        }
        let mut bytes = packet.bytes;
        if strand.has_heads
            && let Some(head) = Head::read(&bytes)
        {
            head.strip(&mut bytes);
        }
        Sample {
            track,
            bytes,
            present,
            decode,
            duration,
            key: packet.is_key,
        }
    }

    /// Leave everything behind that belongs to another place in the file.
    fn clear(&mut self) {
        self.ahead.clear();
        self.stuck = (0, 0);
        for strand in &mut self.strands {
            (strand.decoded, strand.end) = (None, None);
        }
    }

    /// Go to a time of a track. False if the format cannot do that.
    fn go(&mut self, track: usize, to: Time) -> io::Result<bool> {
        self.clear();
        // Even one that is interrupted can leave the beginning.
        self.is_new = false;
        let time = to.units().saturating_add(self.origin);
        let index = self.strands[track].index;
        match self.file()?.seek(index, time) {
            Ok(()) => Ok(true),
            Err(error) if is_of_file(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Read on until the track can be decoded for a time, and forget what comes before that.
    /// False if there is no such place from here.
    ///
    /// Few formats have an index that knows the last such place, so it reads on until the
    /// time is over. Whoever wants to go there needs these samples anyway.
    fn approach(&mut self, track: usize, to: Time) -> io::Result<bool> {
        let mut is_found = false;
        let mut size = 0;
        while size < MAX_AHEAD {
            let sample = match self.read() {
                Ok(Some(sample)) => sample,
                Ok(None) => break,
                Err(error) if is_of_file(&error) => continue,
                Err(error) => return Err(error),
            };
            size += sample.bytes.len();
            if sample.track != track {
                self.ahead.push_back(sample);
                continue;
            }
            let start = self.strands[track].start;
            let at = sample.present.or(sample.decode);
            // Nothing is in front of the first one.
            let is_early = at.is_none_or(|at| at <= to || start.is_some_and(|start| at <= start));
            // Pictures come in the order in which they are decoded.
            let is_over = !is_early || sample.decode.is_some_and(|decode| decode > to);
            if sample.key && is_early {
                self.ahead.retain(|other| {
                    let end = other.present.map(|start| start + other.duration + SETTLE);
                    other.track != track && end.is_none_or(|end| at.is_none_or(|at| end >= at))
                });
                self.ahead.push_back(sample);
                (is_found, size) = (true, 0);
                // Without times, nobody can tell when it would be over.
                if at.is_none() {
                    break;
                }
                continue;
            }
            if is_found {
                self.ahead.push_back(sample);
            }
            if is_over {
                break;
            }
        }
        Ok(is_found)
    }

    /// Open the file once more, because the format knows no other way to its start.
    fn again(&mut self) -> io::Result<()> {
        self.clear();
        let bytes = self.file.take().map(File::close).or(self.bytes.take());
        let bytes = bytes.ok_or_else(|| io::Error::other("The file is not open"))?;
        match File::open(self.library, bytes) {
            Ok((file, _)) => {
                self.file = Some(file);
                self.choose();
                Ok(())
            }
            Err((error, bytes)) => {
                self.bytes = Some(bytes);
                Err(error)
            }
        }
    }

    /// Tell FFmpeg what it can leave out.
    fn choose(&mut self) {
        let count = self.strands.iter().map(|strand| strand.index + 1).max();
        let mut wanted = vec![false; count.unwrap_or(0)];
        for strand in &self.strands {
            wanted[strand.index] = strand.is_wanted;
        }
        if let Some(file) = &mut self.file {
            file.select(&wanted);
        }
    }

    fn is_wanted(&self, sample: &Sample) -> bool {
        self.strands[sample.track].is_wanted
    }

    /// The configuration of AAC that only the packets have.
    fn look_at_heads(&mut self, contents: &mut Contents) -> io::Result<()> {
        let tracks = &contents.tracks;
        let mut open: Vec<_> = (0..tracks.len())
            .filter(|&at| tracks[at].codec == "aac" && tracks[at].config.is_empty())
            .collect();
        for _ in 0..FIRST {
            if open.is_empty() {
                break;
            }
            let mut sample = match self.read() {
                Ok(Some(sample)) => sample,
                Ok(None) => break,
                Err(error) if is_of_file(&error) => continue,
                Err(error) => return Err(error),
            };
            if let Some(at) = open.iter().position(|track| *track == sample.track) {
                let track = open.swap_remove(at);
                if let Some(head) = Head::read(&sample.bytes) {
                    head.strip(&mut sample.bytes);
                    contents.tracks[track].config = head.config.to_vec();
                    self.strands[track].has_heads = true;
                }
            }
            self.ahead.push_back(sample);
        }
        Ok(())
    }

    fn contents(&mut self, about: &About) -> io::Result<Contents> {
        let mut contents = Contents::default();
        let mut starts = Vec::new();
        let mut covers = Vec::new();
        for index in 0..about.tracks {
            let Some(found) = self.file()?.track(index) else {
                continue;
            };
            if found.about.flags & table::COVER != 0 {
                covers.push(index);
                continue;
            }
            let start = found.about.start;
            let start = (start != table::NO_TIME).then_some(start);
            starts.push(start);
            let track = track::track(found);
            self.strands.push(Strand {
                index,
                kind: track.kind,
                is_wanted: false,
                has_heads: false,
                start: None,
                decoded: None,
                end: None,
            });
            contents.tracks.push(track);
        }
        // Many formats never say which tracks an author prefers, and then all are the same.
        for kind in [Kind::Video, Kind::Audio] {
            let mut tracks = contents.tracks.iter();
            if !tracks.any(|track| track.kind == kind && track.enabled) {
                let tracks = contents.tracks.iter_mut();
                tracks
                    .filter(|track| track.kind == kind)
                    .for_each(|track| track.enabled = true);
            }
        }
        // The one of the whole file is rounded.
        let first = starts.iter().flatten().min().copied().or(about.start);
        self.origin = first.map_or(0, origin);
        for (strand, start) in self.strands.iter_mut().zip(starts) {
            let start = start.map(|start| start.saturating_sub(self.origin));
            strand.start = start.map(Time::from_units);
        }
        contents.end = about.length.filter(|length| *length > 0).map(|length| {
            // Matroska counts from zero, and everybody else from the first sample.
            let is_whole = about.format.starts_with("matroska");
            let start = if is_whole { 0 } else { first.unwrap_or(0) };
            self.time(start.saturating_add(length))
        });
        for index in 0..about.chapters {
            if let Some((start, end, title)) = self.file()?.chapter(index) {
                let [start, end] = [start, end].map(|at| self.time(at).as_seconds());
                contents.chapters.push(Chapter { start, end, title });
            }
        }
        sort_by_key(&mut contents.chapters, |chapter| rank(chapter.start));
        contents.tags = self.tags()?;
        for cover in covers {
            let cover = self.file()?.cover(cover);
            let cover = cover.filter(|bytes| {
                bytes.starts_with(b"\xff\xd8\xff") || bytes.starts_with(b"\x89PNG")
            });
            contents.cover = contents.cover.or(cover);
        }
        Ok(contents)
    }

    /// What the file says about itself. In some formats, a track says it.
    fn tags(&mut self) -> io::Result<Vec<(&'static str, String)>> {
        let mut places = vec![None];
        let mut strands = self.strands.iter();
        places.extend(
            strands
                .find(|strand| strand.kind == Kind::Audio)
                .map(|strand| Some(strand.index)),
        );
        let mut tags: Vec<(&'static str, String)> = Vec::new();
        for place in places {
            for (key, value) in self.file()?.tags(place) {
                let Some(name) = tag(&key).filter(|_| !value.is_empty()) else {
                    continue;
                };
                // A track also has a title, and that is only its own.
                let is_new = !tags.iter().any(|(known, _)| *known == name);
                if is_new && (place.is_none() || name != "title" || self.strands.len() == 1) {
                    tags.push((name, value));
                }
            }
        }
        Ok(tags)
    }
}

impl Reader for Scout {
    fn open(&mut self, bytes: Box<dyn Bytes>) -> io::Result<Contents> {
        let (file, about) = File::open(self.library, bytes).map_err(|(error, _)| error)?;
        *self = Self::new(self.library);
        self.file = Some(file);
        let mut contents = self.contents(&about)?;
        self.look_at_heads(&mut contents)?;
        Ok(contents)
    }

    fn select(&mut self, tracks: &[usize]) {
        for (at, strand) in self.strands.iter_mut().enumerate() {
            strand.is_wanted = tracks.contains(&at);
        }
        let first = |kind| {
            let mut strands = self.strands.iter();
            strands.position(|strand| strand.is_wanted && strand.kind == kind)
        };
        self.guide = [Kind::Video, Kind::Audio, Kind::Text]
            .into_iter()
            .find_map(first);
        self.choose();
    }

    fn seek(&mut self, to: Time) -> io::Result<()> {
        /// The first step back, and how much longer each one is than the last.
        const STEP: Time = Time::from_millis(2000);
        const GROWTH: i64 = 4;
        let Some(track) = self.guide else {
            self.clear();
            return Ok(());
        };
        if self.file.is_none() {
            self.again()?;
        }
        let start = self.strands[track].start.unwrap_or(Time::ZERO);
        let start = start.min(Time::ZERO);
        let to = to.max(start);
        let is_there = self.is_new && to == start;
        if (is_there || self.go(track, to)?) && self.approach(track, to)? {
            return Ok(());
        }
        // The place was in the middle of something, or too late.
        let mut back = STEP;
        while to - back > start {
            if self.go(track, to - back)? && self.approach(track, to)? {
                return Ok(());
            }
            back = Time::from_units(back.units().saturating_mul(GROWTH));
        }
        for is_last in [false, true] {
            if !self.go(track, start)? {
                self.again()?;
            }
            // If nobody knows where to begin, the start is as good as any other place.
            if is_last || self.approach(track, to)? {
                break;
            }
        }
        Ok(())
    }

    fn next(&mut self) -> io::Result<Option<Sample>> {
        if !self.strands.iter().any(|strand| strand.is_wanted) {
            return Ok(None);
        }
        loop {
            let sample = match self.ahead.pop_front() {
                Some(sample) => Some(sample),
                None => self.read()?,
            };
            if sample.as_ref().is_none_or(|sample| self.is_wanted(sample)) {
                return Ok(sample);
            }
        }
    }
}

/// Whether something in the file is wrong, and not the way that its bytes come here.
fn is_of_file(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::InvalidData | ErrorKind::Unsupported
    )
}

/// Where a presentation begins whose first sample has this time. Sound often begins a bit
/// before zero with samples that nobody should hear, and then zero is the right place.
fn origin(first: i64) -> i64 {
    if (-Time::PER_SECOND..0).contains(&first) {
        0
    } else {
        first
    }
}

/// The name that our own readers have for a tag.
fn tag(key: &str) -> Option<&'static str> {
    const NAMES: [(&str, &str); 14] = [
        ("title", "title"),
        ("artist", "artist"),
        ("author", "artist"),
        ("album", "album"),
        ("album_artist", "album_artist"),
        ("albumartist", "album_artist"),
        ("composer", "composer"),
        ("genre", "genre"),
        ("date", "date"),
        ("year", "date"),
        ("track", "track"),
        ("disc", "disc"),
        ("copyright", "copyright"),
        ("tracknumber", "track"),
    ];
    let mut names = NAMES.into_iter();
    names
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, name)| name)
}
