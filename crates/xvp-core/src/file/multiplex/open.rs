//! Find out what a file holds: from its first packets what there is, and from its last ones
//! how long it is.

use super::cursor::Multiplex;
use super::gate::Gate;
use super::hunt::Probe;
use super::pictures::Pictures;
use super::timeline::{Clocks, HOLE, LONGEST, SECOND, Timeline};
use super::{Form, Found, Lane, Piece, Stream, Walk, sound};
use crate::file::track::ratio;
use crate::file::window::{Need, READ, Window};
use crate::file::{About, File, Format, Host, Kind, Only, Step, Track, program, transport};
use crate::transmux::avc_signal;

/// The streams of a broadcast are all known after this many bytes, or the ones that are
/// known have to do. A disc says less about them, so it takes more to meet each.
const PATIENCE: (u64, u64) = (READ as u64, 4 << 20);
/// Whoever needs more than this to begin is declined.
const MOST: u64 = 8 << 20;
/// Streams that are not here after so many ticks do not come soon.
const SOON: i64 = SECOND;
/// The same if the film itself is not here either.
const LATE: i64 = 5 * SECOND;
/// How far in front of the end to look for the last picture, and for anything at all.
const TAIL: (u64, u64) = (1 << 20, 8 << 20);
/// The last pictures and the last sound lie within so many ticks, and hardly ever within
/// fewer bytes.
const LAST: (i64, u64) = (SECOND / 2, 64 * 1024);
/// What to read in the middle of a file to see what the clock shows there, or whether there is
/// anything.
const GLANCE: usize = 64 * 1024;
/// So close to each other, two places are as good as one.
const CLOSE: u64 = 128 * 1024;
/// No file is larger, whatever a server says.
const LARGEST: u64 = 1 << 50;
/// More films than this in one file are too many to look for the start of each.
const MAX_JOINS: u32 = 4;
/// A second in the middle of a film can have this many times fewer bytes than at both ends.
const UNEVEN: f64 = 8.;

enum Stop {
    Need(Need),
    Declined,
}

impl From<Need> for Stop {
    fn from(need: Need) -> Self {
        Self::Need(need)
    }
}

/// What is known about a stream so far.
struct Draft {
    stream: Stream,
    lane: Option<Lane>,
    gate: Gate,
    /// Whether it has any packet.
    is_here: bool,
    /// When it is first seen or heard, and whether nothing earlier can follow.
    first: Option<i64>,
    settled: bool,
    /// When the first packet and the last one are decoded, and how many there were.
    pace: Option<(i64, i64, u32)>,
    /// When it ends.
    end: Option<i64>,
}

impl Draft {
    fn new(stream: Stream) -> Self {
        Self {
            lane: stream.form.map(Lane::new),
            stream,
            gate: Gate::default(),
            is_here: false,
            first: None,
            settled: false,
            pace: None,
            end: None,
        }
    }

    fn is(&self, kind: Kind) -> bool {
        self.stream.track.kind == kind
    }

    /// Whether more packets would tell nothing new.
    fn is_known(&self) -> bool {
        match &self.lane {
            Some(Lane::Sound(_, sound)) => sound.is_known(),
            Some(Lane::Pictures(..)) => self.settled,
            // The first one can be an hour away.
            Some(Lane::Signs(_)) => true,
            None => self.is_here,
        }
    }

    // Take in what came of the last piece. `late` says that only the end counts.
    fn follow(&mut self, late: bool) {
        let Some(lane) = &mut self.lane else {
            return;
        };
        let pictures = matches!(lane, Lane::Pictures(..));
        while let Some(packet) = lane.pop() {
            let until = packet.time.saturating_add_unsigned(packet.duration);
            self.end = self.end.max(Some(until));
            if late || pictures && !self.gate.admits(&packet) {
                continue;
            }
            let (from, _, count) = self.pace.unwrap_or((packet.decode, 0, 0));
            self.pace = Some((from, packet.decode, count + 1));
            // Pictures that come later can still be shown before the first one.
            let start = self.gate.first().unwrap_or(packet.time);
            self.settled |= packet.time > start || !pictures;
            self.first = Some(
                self.first
                    .map_or(packet.time, |first| first.min(packet.time)),
            );
        }
    }
}

enum Phase {
    /// Which streams there are.
    Streams,
    /// What they hold.
    Contents,
    /// When they end. Look from one place up to another, behind which nothing says so.
    End(u64, u64),
    /// Where the packets end, between a place with some and one behind which there are none.
    Edge(u64, u64),
    /// Where the clock starts again, between two places and what it shows there.
    Seam {
        low: (u64, u64),
        high: (u64, u64),
        probe: Option<Probe>,
    },
    /// The packets around that place, up to another one.
    Join(u64),
    Done,
}

/// See the [module](self).
pub struct Opening {
    host: Host,
    window: Window,
    need: Option<Need>,
    walk: Walk,
    phase: Phase,
    /// Where the first packet lies.
    start: u64,
    clocks: Option<Clocks>,
    drafts: Vec<Draft>,
    /// The first time that any packet states, and the last one.
    span: Option<(u64, u64)>,
    /// The first and the last time close to the end of the file, and their places.
    tail: Option<[(u64, u64); 2]>,
    /// Whether the end of the file is empty. Then it only counts up to the last packets.
    short: bool,
    /// Whether nobody looked at the end.
    guessed: bool,
    /// Bytes in a tick, where the file has the fewest of them: at its start or at its end.
    pace: f64,
    joins: u32,
}

impl Opening {
    /// Start with the first bytes of a file. None if it is of another kind.
    pub fn new(size: u64, host: Host, bytes: &[u8]) -> Option<Self> {
        if size > LARGEST {
            return None;
        }
        let walk = if let Some(walk) = transport::Walk::new(bytes, size) {
            Walk::Transport(walk)
        } else {
            Walk::Program(program::Walk::new(bytes)?)
        };
        let mut window = Window::new(size, READ);
        let need = window.view(0, READ).err();
        let start = walk.at();
        window.pin(0);
        Some(Self {
            host,
            window,
            need,
            walk,
            phase: Phase::Streams,
            start,
            clocks: None,
            drafts: Vec::new(),
            span: None,
            tail: None,
            short: false,
            guessed: false,
            pace: 0.,
            joins: 0,
        })
    }

    /// Take in bytes and say what is next.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        loop {
            if let Phase::Done = self.phase {
                return Step::Done(self.finish());
            }
            match self.step() {
                Ok(()) => {}
                Err(Stop::Declined) => return Step::Done(None),
                Err(Stop::Need(need)) => {
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    fn step(&mut self) -> Result<(), Stop> {
        match &mut self.phase {
            Phase::Streams => self.streams(),
            Phase::Contents => self.contents(),
            &mut Phase::End(from, to) => self.end(from, to),
            &mut Phase::Edge(low, high) => self.edge(low, high),
            Phase::Seam { .. } => self.seam(),
            &mut Phase::Join(to) => self.join(to),
            Phase::Done => Ok(()),
        }
    }

    fn passed(&self) -> u64 {
        self.walk.at().saturating_sub(self.start)
    }

    /// Ticks from the first time to the last one.
    fn ticks(&self) -> Option<i64> {
        let (first, last) = self.span?;
        Some(Timeline::distance(first, last))
    }

    fn streams(&mut self) -> Result<(), Stop> {
        let ended = matches!(self.walk.next(&self.window)?, Found::End);
        let patience = match self.walk {
            Walk::Transport(_) => PATIENCE.0,
            Walk::Program(_) => PATIENCE.1,
        };
        if self.walk.settle(ended || self.passed() >= patience) {
            self.drafts = self.walk.streams().into_iter().map(Draft::new).collect();
            // What came before the tables counts as well.
            self.walk.jump(self.start);
            self.window.pin(u64::MAX);
            self.phase = Phase::Contents;
        } else if ended || self.passed() > MOST {
            return Err(Stop::Declined);
        }
        Ok(())
    }

    /// The stream whose times say how far a place is.
    fn guide(&self) -> Option<usize> {
        let readable = |draft: &Draft, kind| draft.lane.is_some() && draft.is(kind);
        let find = |kind| self.drafts.iter().position(|draft| readable(draft, kind));
        find(Kind::Video).or_else(|| find(Kind::Audio))
    }

    fn contents(&mut self) -> Result<(), Stop> {
        let enough = self.passed() > MOST || self.is_enough();
        let ended = match self.walk.next(&self.window) {
            Ok(Found::Nothing) => return Ok(()),
            Ok(Found::Piece(piece)) => {
                let raw = piece.stamp.and_then(|stamp| stamp.decode.or(stamp.present));
                if let Some(raw) = raw {
                    self.span = Some((self.span.map_or(raw, |(first, _)| first), raw));
                    if self.clocks.is_none() {
                        let guide = self.guide().unwrap_or(0);
                        self.clocks = Some(Clocks::new(Timeline::new(raw), guide));
                    }
                }
                follow(&mut self.drafts, &mut self.clocks, &piece, false);
                return Ok(());
            }
            Ok(Found::End) => {
                finish(&mut self.drafts, false);
                true
            }
            // The rest of what is here told more about how many bytes a second takes.
            Err(_) if enough => false,
            Err(need) => return Err(need.into()),
        };
        self.pace = self.passed() as f64 / self.ticks().unwrap_or(0).max(1) as f64;
        self.describe()?;
        if self.host.in_order && !ended {
            self.guess();
            self.phase = Phase::Done;
            return Ok(());
        }
        let last = (self.pace * LAST.0 as f64) as u64;
        self.look_back(last.clamp(LAST.1, READ as u64), self.window.size());
        Ok(())
    }

    /// Take the film to be as long as its bytes need in the pace so far. The packets at its end
    /// are the last to arrive, or they are of something else.
    fn guess(&mut self) {
        let Some(((first, _), clocks)) = self.span.zip(self.clocks.as_ref()) else {
            return;
        };
        let bytes = self.window.size() - self.start;
        let start = clocks.timeline.ticks(self.start, first);
        let end = start + (bytes as f64 / self.pace).min(LONGEST) as i64;
        for draft in &mut self.drafts {
            draft.end = draft.first.and(Some(end));
        }
        self.guessed = true;
    }

    /// Whether the streams are known, or those that matter and the others do not come soon.
    fn is_enough(&self) -> bool {
        let passed = self.ticks();
        // One picture alone says little about how long the film is.
        if self.host.in_order && passed.is_none_or(|passed| passed < SOON) {
            return false;
        }
        let mut lanes = self.drafts.iter().filter(|draft| draft.lane.is_some());
        if lanes.all(Draft::is_known) {
            return true;
        }
        let known = |kind| {
            let mut all = self.drafts.iter().filter(|draft| draft.is(kind)).peekable();
            all.peek().is_none() || all.any(Draft::is_known)
        };
        passed.is_some_and(|passed| {
            passed >= LATE || (passed >= SOON && known(Kind::Video) && known(Kind::Audio))
        })
    }

    // Make tracks of the streams, and keep what it takes to read each of them from anywhere.
    fn describe(&mut self) -> Result<(), Stop> {
        if self.walk.is_scrambled() {
            return Err(Stop::Declined);
        }
        for draft in &mut self.drafts {
            let track = &mut draft.stream.track;
            track.packing = self.walk.packing(draft.stream.form);
            let is_there = |lane: &Lane| draft.first.is_some() || matches!(lane, Lane::Signs(_));
            draft.lane = match draft.lane.take().filter(is_there) {
                Some(signs @ Lane::Signs(_)) => Some(signs),
                Some(Lane::Sound(kind, sound)) => sound.describe(track).map(|()| {
                    let mut lane = sound::Sound::new(kind);
                    lane.learn(&sound);
                    Lane::Sound(kind, Box::new(lane))
                }),
                Some(Lane::Pictures(coding, pictures)) => {
                    // Nobody can tell when to show such a picture.
                    let guessed = pictures.guessed();
                    picture(track, *pictures, draft.pace).ok_or(Stop::Declined)?;
                    if guessed && track.held() != Some(0) {
                        return Err(Stop::Declined);
                    }
                    Some(Lane::new(Form::Pictures(coding)))
                }
                None => None,
            };
            draft.end = None;
        }
        if self.drafts.iter().all(|draft| draft.lane.is_none()) {
            return Err(Stop::Declined);
        }
        let clocks = self.clocks.take().ok_or(Stop::Declined)?;
        let guide = self.guide().ok_or(Stop::Declined)?;
        self.clocks = Some(Clocks::new(clocks.timeline, guide));
        Ok(())
    }

    // Look at the end of the file, from so many bytes in front of it up to a place.
    fn look_back(&mut self, reach: u64, to: u64) {
        let from = self.window.size().saturating_sub(reach).max(self.start);
        self.walk.jump(from);
        if let Some(clocks) = &mut self.clocks {
            clocks.jump();
        }
        for draft in &mut self.drafts {
            draft.lane = draft
                .lane
                .take()
                .map(|lane| lane.again(&draft.stream.track));
        }
        self.phase = Phase::End(from, to);
    }

    fn end(&mut self, from: u64, to: u64) -> Result<(), Stop> {
        let found = match self.walk.next(&self.window) {
            Err(need) if need.offset >= to => Found::End,
            found => found?,
        };
        match found {
            Found::Nothing => return Ok(()),
            Found::Piece(piece) => {
                let raw = piece.stamp.and_then(|stamp| stamp.decode.or(stamp.present));
                if let Some(raw) = raw.filter(|_| self.guide() == Some(piece.stream)) {
                    let place = (piece.at, raw);
                    self.tail = Some([self.tail.map_or(place, |[first, _]| first), place]);
                }
                follow(&mut self.drafts, &mut self.clocks, &piece, true);
                return Ok(());
            }
            Found::End => {}
        }
        finish(&mut self.drafts, true);
        // The last picture can be longer than what was read, and there can be nothing at all
        // behind the film.
        let reach = self.window.size() - from;
        let ended = self.drafts.iter().any(|draft| draft.end.is_some());
        let most = if ended { TAIL.0 } else { TAIL.1 };
        if self.tail.is_none() && from > self.start && reach < most {
            if let Some(high) = self.walk.hole().filter(|_| !self.short) {
                self.short = true;
                self.window.stride(GLANCE);
                self.phase = Phase::Edge(self.start, high);
            } else {
                self.look_back(2 * reach, from);
            }
            return Ok(());
        }
        if !ended {
            self.guess();
        }
        if let Some([(from, first), (to, last)]) = self.tail
            && let passed @ 1.. = Timeline::distance(first, last)
        {
            self.pace = self.pace.min((to - from) as f64 / passed as f64);
        }
        self.phase = self.judge();
        Ok(())
    }

    // Find the last packets. Some recorders take more room than they need, and a download can
    // stop halfway, so the rest of the file has nothing.
    fn edge(&mut self, low: u64, high: u64) -> Result<(), Stop> {
        if high - low <= CLOSE {
            // A few packets can lie behind that place, too few to know them.
            let end = self.window.size().min(high + GLANCE as u64);
            self.window = Window::new(end, READ);
            self.look_back(READ as u64, end);
            return Ok(());
        }
        // Most of the file is film, and that can have holes. So look only twice as far from the
        // end each time.
        let passed = self.window.size() - high;
        let next = low.midpoint(high).max(high.saturating_sub(passed));
        self.walk.jump(next);
        self.walk.next(&self.window)?;
        self.phase = if self.walk.hole().is_some() {
            Phase::Edge(low, next)
        } else {
            Phase::Edge(next, high)
        };
        Ok(())
    }

    // Whether the clock that counts at the end can be the one at the start.
    fn judge(&self) -> Phase {
        let first = self.span.map(|(first, _)| (self.start, first));
        let clocks = self.clocks.as_ref();
        let joined = clocks.and_then(|clocks| clocks.timeline.last_start());
        match (joined.or(first), self.tail) {
            (Some(low), Some([_, high]))
                if self.joins < MAX_JOINS && is_apart(low, high, self.pace) =>
            {
                Phase::Seam {
                    low,
                    high,
                    probe: None,
                }
            }
            _ => Phase::Done,
        }
    }

    // Find the place where another clock begins.
    fn seam(&mut self) -> Result<(), Stop> {
        let guide = self.guide().unwrap_or(0);
        let Phase::Seam { low, high, probe } = &mut self.phase else {
            return Ok(());
        };
        if let Some(looking) = probe {
            let from = looking.from();
            let found = looking.run(&mut self.walk, &self.window, guide)?;
            *probe = None;
            match found {
                Some((_, raw)) if !is_apart(*low, (from, raw), self.pace) => *low = (from, raw),
                found => *high = (from, found.map_or(high.1, |(_, raw)| raw)),
            }
            return Ok(());
        }
        if high.0.saturating_sub(low.0) > CLOSE {
            let middle = low.0 + (high.0 - low.0) / 2;
            *probe = Some(Probe::new(&mut self.walk, middle));
            self.window.stride(GLANCE);
            return Ok(());
        }
        let (from, to) = (low.0, high.0);
        self.window.stride(READ);
        self.walk.jump(from);
        if let Some(clocks) = &mut self.clocks {
            clocks.jump();
        }
        self.phase = Phase::Join(to);
        Ok(())
    }

    // Go through the packets around that place. The clocks see by themselves what is wrong.
    fn join(&mut self, to: u64) -> Result<(), Stop> {
        let found = self.walk.next(&self.window)?;
        let clocks = self.clocks.as_mut().ok_or(Stop::Declined)?;
        if let Found::Piece(piece) = &found
            && let (Some(stamp), Some([_, (at, raw)])) = (piece.stamp, self.tail)
        {
            let before = (clocks.timeline.last_start(), clocks.timeline.ticks(at, raw));
            clocks.read(piece.stream, piece.at, stamp);
            if clocks.timeline.last_start() != before.0 {
                let later = clocks.timeline.ticks(at, raw) - before.1;
                for draft in &mut self.drafts {
                    draft.end = draft.end.map(|end| end + later);
                }
                self.joins += 1;
                self.phase = self.judge();
                return Ok(());
            }
        }
        if matches!(found, Found::End) || self.walk.at() > to + 16 * CLOSE {
            // There is none after all, so the end is what it is.
            self.phase = Phase::Done;
        }
        Ok(())
    }

    fn finish(&mut self) -> Option<File> {
        let clocks = self.clocks.take()?;
        let guide = self.guide()?;
        let mut about = About::default();
        let mut lanes = Vec::new();
        let (mut start, mut end) = (None::<i64>, None::<i64>);
        for (index, draft) in self.drafts.iter_mut().enumerate() {
            let kind = draft.stream.track.kind;
            // Captions come so rarely that it says nothing if there was none.
            if !draft.is_here && matches!(kind, Kind::Video | Kind::Audio) {
                continue;
            }
            // Subtitles say nothing about where the film begins and ends.
            if let Some(Lane::Pictures(..) | Lane::Sound(..)) = draft.lane {
                let first = draft.first?;
                start = Some(start.map_or(first, |start| start.min(first)));
                end = end.max(draft.end);
            }
            about.tracks.push(draft.stream.track.clone());
            lanes.push((index, draft.lane.take()));
        }
        let (start, end) = (start?, end?);
        let second = SECOND as f64;
        about.origin = start as f64 / second;
        about.duration = end.checked_sub(start)? as f64 / second;
        self.walk.jump(self.start);
        (about.duration > 0.).then(|| File {
            about,
            format: Format::Multiplex(Only::new(Multiplex {
                size: self.window.size(),
                walk: self.walk.clone(),
                timeline: clocks.timeline,
                guide,
                lanes,
                start: (self.start, start),
                end: (self.window.size(), end),
                guessed: self.guessed,
            })),
        })
    }
}

// Whether the clock jumped between two places, with so many bytes in a tick at least. It goes
// back by itself after a day, but then there is enough in between for that.
fn is_apart((from, first): (u64, u64), (to, last): (u64, u64), pace: f64) -> bool {
    let bytes = to.saturating_sub(from) as f64;
    let fits = |ticks: i64| bytes * UNEVEN > ticks as f64 * pace;
    match Timeline::distance(first, last) {
        // Another stream can be a bit behind.
        passed if passed < -SECOND => !fits(passed + Timeline::LAP),
        passed => passed > HOLE && !fits(passed),
    }
}

// Say what the headers of the pictures tell about their track. When the first picture and
// the last one are decoded, and how many there were, tells the rest.
fn picture(track: &mut Track, pictures: Pictures, pace: Option<(i64, i64, u32)>) -> Option<()> {
    let steady = pace.and_then(|(first, last, count)| {
        let steps = f64::from(count.checked_sub(1).filter(|&steps| steps > 0)?);
        Some((last - first) as f64 / steps)
    });
    if let Some(mpeg) = pictures.mpeg() {
        let (sequence, config) = mpeg.describe()?;
        track.codec = if sequence.newer {
            "mpeg2video"
        } else {
            "mpeg1video"
        };
        (track.width, track.height) = (sequence.width, sequence.height);
        track.aspect = sequence.aspect;
        track.color = sequence.color.map(|[a, b, c]| [a, b, c, 0]);
        track.config = config.to_vec();
        track.rate = f64::from(sequence.rate.0) / f64::from(sequence.rate.1);
        return Some(());
    }
    let shape = pictures.shape()?;
    (track.width, track.height) = (shape.width, shape.height);
    track.aspect = shape
        .aspect
        .map_or((1, 1), |(width, height)| ratio(width, height));
    track.config = shape.config;
    track.rate = rate(shape.duration.map(f64::from).or(steady).unwrap_or(0.));
    for (name, body) in &shape.boxes {
        match name {
            b"avcC" => {
                track.describe_avc(body)?;
                if let Some(signal) = avc_signal(body) {
                    let color = [signal.primaries, signal.transfer, signal.matrix];
                    let [a, b, c] = color.map(|code| code as u16);
                    track.color = Some([a, b, c, signal.full.into()]);
                }
            }
            b"hvcC" => track.describe_hevc(body)?,
            b"colr" => {
                if let &[_, _, _, _, _, a, _, b, _, c, full] = &body[..] {
                    track.color = Some([a, b, c, full >> 7].map(u16::from));
                }
            }
            _ => track.record(*name, body),
        }
    }
    // Two stands for what nobody stated.
    track.color = track.color.filter(|&color| color != [2, 2, 2, 0]);
    Some(())
}

// How many pictures make a second if each lasts so many ticks. The ticks are too coarse for
// some of the usual rates.
fn rate(ticks: f64) -> f64 {
    const USUAL: [f64; 6] = [
        24_000. / 1001.,
        30_000. / 1001.,
        48_000. / 1001.,
        60_000. / 1001.,
        120_000. / 1001.,
        15_000. / 1001.,
    ];
    if ticks < 1. {
        return 0.;
    }
    let second = SECOND as f64;
    let close = |rate: &&f64| (second / **rate - ticks).abs() < 1.;
    let whole = (second / ticks).round();
    if (second / whole - ticks).abs() < 0.01 {
        return whole;
    }
    USUAL.iter().find(close).copied().unwrap_or(second / ticks)
}

// Hand a piece to its stream.
fn follow(drafts: &mut [Draft], clocks: &mut Option<Clocks>, piece: &Piece<'_>, late: bool) {
    let Some(draft) = drafts.get_mut(piece.stream) else {
        return;
    };
    draft.is_here = true;
    if let Some(Lane::Signs(_)) = draft.lane {
        return;
    }
    let stated = match (piece.stamp, clocks) {
        (Some(stamp), Some(clocks)) => Some(clocks.read(piece.stream, piece.at, stamp)),
        _ => None,
    };
    if let Some(lane) = &mut draft.lane {
        lane.push(piece, stated);
        draft.follow(late);
    }
}

// Nothing follows in any stream.
fn finish(drafts: &mut [Draft], late: bool) {
    for draft in drafts {
        if let Some(lane) = &mut draft.lane {
            lane.finish();
        }
        draft.follow(late);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_a_usual_one_if_the_ticks_allow_it() {
        let film = 24_000. / 1001.;
        let video = 60_000. / 1001.;
        // Files count whole ticks, so one of 3753.75 lasts 3754 of them.
        for (ticks, expected) in [
            (3600., 25.),
            (3754., film),
            (3753.75, film),
            (3750., 24.),
            (1501.5, video),
            (1500., 60.),
            (0.5, 0.),
        ] {
            assert_eq!(rate(ticks), expected, "{ticks}");
        }
        assert!((rate(4321.) - 90_000. / 4321.).abs() < 1e-9);
    }

    #[test]
    fn a_clock_jumped_if_there_are_too_few_bytes_for_the_time() {
        // A radio station with 16 KB in every second.
        let pace = 16_000. / SECOND as f64;
        let after = |hours: i64| (hours * 3600 * SECOND).rem_euclid(Timeline::LAP) as u64;
        let bytes = |hours: u64| hours * 3600 * 16_000;
        // After half a day, the clock seems to be behind where it began.
        for hours in [0, 1, 5, 13, 14, 26] {
            let end = (bytes(hours), after(hours as i64));
            assert!(!is_apart((0, 0), end, pace), "{hours}");
        }
        for hours in [2, 13, 14, 26] {
            let end = (bytes(1) / 10, after(hours));
            assert!(is_apart((0, 0), end, pace), "{hours}");
        }
        // Sound can be a bit behind the pictures, and there can be a hole of some minutes.
        assert!(!is_apart((0, 90_000), (100, 10_000), pace));
        assert!(!is_apart((0, 0), (100, 600 * SECOND as u64), pace));
    }
}
