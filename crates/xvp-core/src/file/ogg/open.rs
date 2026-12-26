//! Find out what a file holds: its streams, where they begin and how long they are.
//!
//! The first pages have the headers, and the first packets tell when each stream begins.
//! The last page tells the length. So two reads are enough for most files.

use super::clock::Clock;
use super::codec::{Codec, Nature};
use super::comment::Notes;
use super::links::{Border, Ends, LOOK, Mark, Tail};
use super::packets::Joiner;
use super::page::{Page, Walk};
use super::{MAX_LOOK, Ogg, Stream, is};
use crate::file::labels::in_order;
use crate::file::window::{Need, READ, Window};
use crate::file::{About, File, Format, Host, Kind, Only, Step, Track};

/// The longest headers worth reading. A few pictures can be in them.
const MAX_HEADERS: u64 = 16 * 1024 * 1024;
/// So much of a single header is kept. That is more than a cover takes.
const MAX_HEADER: usize = 4 * 1024 * 1024;
/// More headers than any stream has.
const MAX_COUNT: usize = 1000;
/// How far behind the headers the first packets of all streams should be.
const MAX_SURVEY: u64 = 1024 * 1024;
/// More streams than any film has.
const MAX_STREAMS: usize = 64;
/// How many looks to spend on finding the links of a chain. Each can take a request to a
/// server, and the first sound waits for all.
const PATIENT: u32 = 256;
/// The same for a file on this device: what a radio station sends in a week.
const NEARBY: u32 = 6000;

/// Why a step did not end.
enum Stop {
    /// It has to see these bytes first.
    Need(Need),
    /// The file is not one that this reader can play right.
    Declined,
}

impl From<Need> for Stop {
    fn from(need: Need) -> Self {
        Self::Need(need)
    }
}

/// A stream on its way to be known.
struct Draft {
    serial: u32,
    nature: Nature,
    headers: Vec<Vec<u8>>,
    /// Whether the last of them goes on, and the number of the page with the rest.
    open: bool,
    next: u32,
    known: Option<(Codec, Track)>,
    joiner: Joiner,
    clock: Clock,
    /// The first page with something to play, and how many packets on it are headers.
    begin: Option<(u64, usize)>,
    /// The position where the sound or the pictures begin.
    start: Option<i64>,
    /// The last page that tells a position, and that.
    last: Option<(u64, i64)>,
    /// Whether another stream begins behind its headers. All streams of a film should begin
    /// before that. So this one may be a song of its own, without any sound.
    passed: bool,
}

impl Draft {
    fn new(page: &Page<'_>) -> Self {
        let first = page.pieces().next();
        Self {
            serial: page.serial,
            nature: Nature::of(first.map_or(&[], |first| first.bytes)),
            headers: Vec::new(),
            open: false,
            next: page.number,
            known: None,
            joiner: Joiner::default(),
            clock: Clock::default(),
            begin: None,
            start: None,
            last: None,
            passed: false,
        }
    }

    /// Whether this reader knows what the stream holds.
    fn is_ours(&self) -> bool {
        !matches!(
            self.nature,
            Nature::Sound | Nature::Pictures | Nature::Other
        )
    }

    /// Take in a page. None if the headers are damaged.
    fn take(&mut self, page: &Page<'_>) -> Option<()> {
        if !self.is_ours() || self.start.is_some() {
            return Some(());
        }
        if self.known.is_none() {
            // Without one of its pages, no header can be read.
            if page.number != self.next || page.continued != self.open {
                return None;
            }
            self.next = self.next.wrapping_add(1);
            let ended = self.header(page)?;
            // The media should begin on a new page, but not every writer cares.
            if self.known.is_none() || page.pieces().nth(ended).is_none() {
                return Some(());
            }
            self.begin = Some((page.at, ended));
            self.joiner = Joiner::after(ended);
        }
        if page.pieces().next().is_none() {
            // Some writers end a stream with a page that has nothing on it.
            return Some(());
        }
        let (codec, _) = self.known.as_ref()?;
        let (begin, _) = self.begin.get_or_insert((page.at, 0));
        if *begin == page.at {
            self.clock = Clock::begin(codec);
        }
        let packets = self.joiner.push(page);
        let packets = self.clock.place(codec, page, packets, None);
        self.start = packets.first().map(|first| {
            // What comes before the start is only for the decoder, and so is the first
            // packet of Vorbis.
            let skip = codec.skip();
            match codec {
                Codec::Vorbis(_) => first.end.max(skip),
                // Some writers count from zero, and the first picture ends there.
                Codec::Theora { .. } => first.start,
                _ => (first.start + skip).max(skip),
            }
        });
        Some(())
    }

    /// Take the headers from a page, and count those that end there. None if they make no
    /// sense.
    fn header(&mut self, page: &Page<'_>) -> Option<usize> {
        let mut ended = 0;
        for piece in page.pieces() {
            if !self.open {
                self.headers.push(Vec::new());
            }
            let header = self.headers.last_mut()?;
            let room = MAX_HEADER.saturating_sub(header.len());
            header.extend(piece.bytes.iter().take(room));
            self.open = !piece.ends;
            ended += usize::from(piece.ends);
            if piece.ends && self.nature.is_complete(&self.headers) {
                self.known = Some(self.nature.read(&self.headers)?);
                break;
            }
        }
        (self.headers.len() <= MAX_COUNT).then_some(ended)
    }

    /// When it begins, in seconds.
    fn begins(&self) -> Option<f64> {
        let ((codec, track), start) = self.known.as_ref().zip(self.start)?;
        let units = start.saturating_sub(codec.skip());
        Some(track.seconds(units.saturating_mul(codec.step())))
    }

    /// The stream as far as reading its samples takes. None if there is nothing to play.
    /// It ends in front of a place in the file, and begins `after` another link, at that
    /// time.
    fn stream(self, until: u64, after: Option<i64>) -> Option<Stream> {
        let ((codec, _), start) = self.known.zip(self.start)?;
        Some(Stream {
            serial: self.serial,
            begin: self.begin?,
            until,
            start,
            last: self.last,
            late: false,
            reach: self.last.map_or(start, |(_, position)| position),
            shift: after.map_or(-codec.skip(), |after| after.saturating_sub(start)),
            codec,
        })
    }
}

/// The streams that begin together. A chain has several of these.
struct Link {
    at: u64,
    until: u64,
    drafts: Vec<Draft>,
    walk: Walk,
    /// How much to read at once if the headers go on.
    amount: usize,
    /// Where the media begins.
    media: Option<u64>,
    /// The length of the longest page from there on.
    longest: u64,
}

impl Link {
    fn new(at: u64, until: u64, amount: usize) -> Self {
        let end = at.saturating_add(MAX_HEADERS + MAX_SURVEY).min(until);
        Self {
            at,
            until,
            drafts: Vec::new(),
            walk: Walk::new(at, end),
            amount,
            media: None,
            longest: 0,
        }
    }

    /// Read the headers and the first packets.
    fn read(&mut self, window: &Window) -> Result<(), Stop> {
        let ready = |draft: &Draft| !draft.is_ours() || draft.start.is_some();
        let mut end = None;
        while self.media.is_none() || !self.drafts.iter().all(ready) {
            let page = match self.walk.next(window, u64::MAX) {
                Ok(Some(page)) => page,
                Ok(None) => break,
                // The headers are as long as the first read. Then they hold a picture, and
                // much more is to come.
                Err(need) => {
                    let more = window.view(self.walk.at(), self.amount).err();
                    return Err(more.unwrap_or(need).into());
                }
            };
            let late = self.media.is_some_and(|media| page.at > media + MAX_SURVEY);
            if late || !self.take(&page).ok_or(Stop::Declined)? {
                end = Some(page.at);
                break;
            }
        }
        let read = |draft: &Draft| !draft.is_ours() || draft.known.is_some();
        let plays = self.drafts.iter().any(|draft| draft.start.is_some());
        // A radio station can announce a song and go on with the next one.
        let skips = self.at > 0 && self.media.is_none();
        if (plays || skips) && self.drafts.iter().all(read) {
            // What did not begin by now can still do so.
            let end = end.unwrap_or(self.walk.at());
            for draft in &mut self.drafts {
                draft.begin.get_or_insert((end, 0));
            }
            self.drafts
                .retain(|draft| draft.start.is_some() || !draft.passed);
            Ok(())
        } else {
            Err(Stop::Declined)
        }
    }

    // Take in a page. False if it belongs to another link, and None if this one cannot be
    // played.
    fn take(&mut self, page: &Page<'_>) -> Option<bool> {
        // All streams of a link begin before anything else in it does.
        if !page.first && !self.drafts.iter().any(Draft::is_ours) {
            return None;
        }
        let mut drafts = self.drafts.iter_mut();
        match drafts.find(|draft| draft.serial == page.serial) {
            Some(draft) if !page.first => draft.take(page)?,
            None if !page.first => {}
            _ if self.media.is_some() => return Some(false),
            None => {
                let mut draft = Draft::new(page);
                if draft.nature == Nature::Pictures || self.drafts.len() >= MAX_STREAMS {
                    return None;
                }
                draft.take(page)?;
                for before in &mut self.drafts {
                    before.passed = before.known.is_some();
                }
                self.drafts.push(draft);
            }
            // Two streams with one number.
            Some(_) => return None,
        }
        if self.drafts.iter().any(|draft| draft.begin.is_some()) {
            self.media.get_or_insert(page.at);
            self.longest = self.longest.max(page.end() - page.at);
        }
        Some(true)
    }

    /// The only stream of the link.
    fn single(&self) -> Option<&Draft> {
        match &self.drafts[..] {
            [draft] => Some(draft),
            _ => None,
        }
    }

    /// Whether it has several streams that take turns.
    fn is_mixed(&self) -> bool {
        self.drafts.iter().filter(|draft| draft.is_ours()).count() > 1
    }
}

/// What to look at next.
enum Phase {
    /// The start of a link.
    Link(Box<Link>),
    /// The last pages of the file, or those in front of a link.
    Tail(Tail),
    /// The place where the link of a page begins.
    Border(Border),
}

/// Reads what a file says about itself.
pub(in crate::file) struct Opening {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    first: Option<Link>,
    /// The others of a chain, beginning with the last one.
    links: Vec<Link>,
    /// Where the link ends that is looked for, and its last page.
    until: u64,
    last: Option<Mark>,
    /// The end of the one before it, if that was seen on the way.
    before: Option<Ends>,
    /// How many bytes there are for each unit of a position.
    pace: Option<f64>,
    /// How many looks it may still spend on finding links.
    left: u32,
}

impl Opening {
    /// Start with the length of the file.
    pub fn new(size: u64, host: Host) -> Self {
        let window = Window::new(size, 0);
        let need = window.view(0, READ).err();
        Self {
            window,
            need,
            phase: Phase::Link(Box::new(Link::new(0, size, READ))),
            first: None,
            links: Vec::new(),
            until: size,
            last: None,
            before: None,
            pace: None,
            left: if host.nearby { NEARBY } else { PATIENT },
        }
    }

    /// Whether the first bytes of a file are enough to go on. They are if the rest of the
    /// first read would not tell more.
    pub fn enough(bytes: &[u8], size: u64, host: Host) -> bool {
        is(bytes)
            && match Self::new(size, host).provide(bytes) {
                Step::Read { offset, .. } => offset >= READ as u64,
                Step::Done(file) => file.is_some(),
            }
    }

    /// Take in bytes and say what is next.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        loop {
            match self.step() {
                Ok(false) => {}
                Ok(true) => return Step::Done(self.finish()),
                Err(Stop::Declined) => return Step::Done(None),
                Err(Stop::Need(need)) => {
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // True once everything is known.
    fn step(&mut self) -> Result<bool, Stop> {
        match &mut self.phase {
            Phase::Link(link) => {
                match link.read(&self.window) {
                    // The others of a chain play without it.
                    Err(Stop::Declined) if self.first.is_some() => {}
                    read => read?,
                }
                let mixed = link.is_mixed();
                // The streams of a film take turns, so the last page of each can be further
                // from the end.
                let amount = if mixed { MAX_LOOK } else { LOOK };
                let next = Phase::Tail(Tail::new(link.at, self.until, amount));
                let Phase::Link(link) = std::mem::replace(&mut self.phase, next) else {
                    return Err(Stop::Declined);
                };
                if self.first.is_some() {
                    return self.join(*link);
                }
                self.first = Some(*link);
                Ok(false)
            }
            Phase::Tail(tail) => {
                tail.look(&self.window)?;
                self.end()
            }
            Phase::Border(border) => {
                let first = self.first.as_ref().and_then(|first| first.single());
                let codec = first.and_then(|draft| draft.known.as_ref());
                let (codec, _) = codec.ok_or(Stop::Declined)?;
                let at = border.run(&self.window, codec, &mut self.left)?;
                let link = Link::new(at.ok_or(Stop::Declined)?, self.until, LOOK as usize);
                (self.before, self.pace) = (border.before, border.pace);
                self.phase = Phase::Link(Box::new(link));
                Ok(false)
            }
        }
    }

    // Another link was read. A track has one configuration for its decoder. So that has to
    // understand this link as if it was a part of the first one. One that is different or
    // damaged is left out.
    fn join(&mut self, mut link: Link) -> Result<bool, Stop> {
        let first = self.first.as_ref().ok_or(Stop::Declined)?;
        self.until = link.at;
        if let Some((one, other)) = first.single().zip(link.single())
            && let Some((codec, _)) = &other.known
            && let Some(last) = self.last.filter(|last| last.serial == other.serial)
            && one.nature.goes_on(&one.headers, &other.headers)
        {
            let last = (last.at, codec.position(last.granule));
            for draft in &mut link.drafts {
                draft.last = Some(last);
                // A chain can be long.
                draft.headers = Vec::new();
            }
            self.links.push(link);
        }
        if let Some(before) = self.before.take() {
            return self.follow(before);
        }
        self.phase = Phase::Tail(Tail::new(first.at, self.until, LOOK));
        Ok(false)
    }

    // The last pages of the file or in front of a link are known, as far as this look goes.
    fn end(&mut self) -> Result<bool, Stop> {
        let (Phase::Tail(tail), Some(first)) = (&mut self.phase, &mut self.first) else {
            return Err(Stop::Declined);
        };
        first.longest = first.longest.max(tail.longest);
        let known = |serial| first.drafts.iter().any(|draft| draft.serial == serial);
        let serial = tail.serial();
        if self.links.is_empty() && serial.is_some_and(known) {
            first.until = self.until;
            let mut whole = true;
            first.drafts.retain_mut(|draft| {
                let (Some((codec, _)), Some((begin, _))) = (&draft.known, draft.begin) else {
                    return true;
                };
                // Headers tell a position as well.
                let last = tail.end(draft.serial).map(|(last, _)| last);
                let last = last.filter(|last| last.at >= begin);
                draft.last = last.map(|last| (last.at, codec.position(last.granule)));
                let all = tail.has_all_from(begin);
                whole &= all || last.is_some();
                // One with nothing on all these pages is empty.
                draft.start.is_some() || last.is_some() || !all
            });
            // A track that ends long before the others says so when it gets there.
            return Ok(whole || !tail.back());
        }
        let Some(ends) = serial.and_then(|serial| tail.end(serial)) else {
            return if tail.back() {
                Ok(false)
            } else {
                Err(Stop::Declined)
            };
        };
        self.follow(ends)
    }

    // The end of a link is known. Find where that begins, unless it is the first one.
    fn follow(&mut self, ends: Ends) -> Result<bool, Stop> {
        let first = self.first.as_mut().ok_or(Stop::Declined)?;
        // The streams of a film would have to end together.
        let [draft] = &mut first.drafts[..] else {
            return Err(Stop::Declined);
        };
        let (codec, _) = draft.known.as_ref().ok_or(Stop::Declined)?;
        let (begin, _) = draft.begin.ok_or(Stop::Declined)?;
        let (last, _) = ends;
        if last.serial == draft.serial {
            draft.last = Some((last.at, codec.position(last.granule)));
            first.until = self.until;
            return Ok(true);
        }
        self.last = Some(last);
        self.phase = Phase::Border(Border::new(begin, ends, codec, self.pace));
        Ok(false)
    }

    fn finish(&mut self) -> Option<File> {
        let first = self.first.take()?;
        let amount = if first.is_mixed() {
            MAX_LOOK
        } else {
            (4 * first.longest).clamp(LOOK, MAX_LOOK)
        };
        let mut about = About::default();
        let mut notes = Notes::default();
        let mut tracks = Vec::new();
        let begins = first.drafts.iter().filter_map(Draft::begins);
        let from = begins.fold(f64::INFINITY, f64::min);
        for mut draft in first.drafts {
            let late = draft.start.is_none();
            let mut track = match &draft.known {
                Some((codec, track)) => {
                    // One that begins much later counts from where the others begin.
                    let units = (from * f64::from(track.scale)) as i64 / codec.step();
                    let start = units.saturating_add(codec.skip());
                    draft.start.get_or_insert(start);
                    track.clone()
                }
                None if draft.nature == Nature::Sound => Track::new(Kind::Audio, 1000),
                None => continue,
            };
            track.language = notes.read(draft.nature.comments(&draft.headers));
            for block in draft.nature.pictures(&draft.headers) {
                notes.picture(block);
            }
            about.tracks.push(track);
            let stream = draft.stream(first.until, None);
            tracks.push(Vec::from_iter(
                stream.map(|stream| Stream { late, ..stream }),
            ));
        }
        // Each link begins when the one before it ends.
        for link in std::mem::take(&mut self.links).into_iter().rev() {
            let streams = tracks.first_mut()?;
            let after = streams.last().and_then(Stream::end)?;
            let draft = link.drafts.into_iter().next()?;
            let stream = draft.stream(link.until, Some(after));
            // One without any sound has nothing to add, and no place for its packets.
            streams.extend(stream.filter(|stream| stream.reach > stream.start));
        }
        let mut to = f64::NEG_INFINITY;
        for (track, streams) in about.tracks.iter().zip(&tracks) {
            if let Some((last, end)) = streams.last().and_then(|last| Some((last, last.end()?))) {
                to = to.max(track.seconds(end.saturating_mul(last.codec.step())));
            }
        }
        // A stream without a known end should go on as long as the others.
        for (track, streams) in about.tracks.iter().zip(&mut tracks) {
            for stream in streams.iter_mut().filter(|stream| stream.last.is_none()) {
                stream.reach = stream.position((to * f64::from(track.scale)) as i64);
            }
        }
        (about.origin, about.duration) = (from, to - from);
        let chapters = std::mem::take(&mut notes.chapters).into_iter();
        about.chapters = in_order(chapters.map(|(_, chapter)| chapter).collect(), to);
        about.tags = std::mem::take(&mut notes.tags);
        about.picture = notes.cover();
        (about.duration > 0.).then(|| File {
            about,
            format: Format::Ogg(Only::new(Ogg {
                size: self.window.size(),
                tracks,
                amount,
            })),
        })
    }
}
