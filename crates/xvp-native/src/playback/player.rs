//! One source from its opening to its end.

mod breaks;
mod relay;

use super::{
    Event, Health, Kind, Lane, News, Order, Packet, Response, Source, Status, Step,
    broadcast::Broadcast,
    choices::Choices,
    cues::Cues,
    film::{Film, guest::Guest},
    index,
    readers::Readers,
    shelf::Shelf,
    source::{Act, Feed, Held, Input, Outbox},
    steps::{Found, Steps},
    stream::Stream,
};
use breaks::Intermission;
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};
use xvp_core::{
    adaptive::{Resource, Throughput},
    captions::Picture,
    client_data::{Moment, without},
    engine::{Error, Missing, Preferences},
    live_rate::LiveRate,
    order::sort_by_key,
    playlist::Protocol,
    start,
    stream::{Command, Session, State},
    time::Time,
};

/// Keep the parts of a bitmap subtitle together when both languages share a row.
pub fn separate_pictures(first: &mut [Arc<Picture>], second: &mut [Arc<Picture>]) {
    let (mut top, mut bottom) = (1.0_f64, 0.0_f64);
    let mut overlap = false;
    for picture in first.iter() {
        let p = picture.place;
        top = top.min(p.top);
        bottom = bottom.max(p.top + p.height);
        overlap |= second.iter().any(|other| {
            let q = other.place;
            p.left < q.left + q.width
                && q.left < p.left + p.width
                && p.top < q.top + q.height
                && q.top < p.top + p.height
        });
    }
    if !overlap {
        return;
    }
    let y = second.iter().map(|p| p.place.top).fold(1., f64::min);
    let end = second
        .iter()
        .map(|p| p.place.top + p.place.height)
        .fold(0., f64::max);
    let above = top - end - 0.01;
    let below = bottom - y + 0.01;
    let offset = if y + above >= 0. {
        above
    } else if end + below <= 1. {
        below
    } else {
        // Two tall signs may need the whole picture. Keep the aspect ratio
        // and the spacing between parts of each sign.
        let scale = (0.99 / (bottom - top + end - y)).min(1.);
        for (pictures, from, to) in [(first, top, 1. - scale * (bottom - top)), (second, y, 0.)] {
            for picture in pictures {
                let p = &mut Arc::make_mut(picture).place;
                p.top = to + (p.top - from) * scale;
                p.left = 0.5 + (p.left - 0.5) * scale;
                p.width *= scale;
                p.height *= scale;
            }
        }
        return;
    };
    for picture in second {
        Arc::make_mut(picture).place.top += offset;
    }
}

/// How often to look at the clock while it runs.
const LOOK: Duration = Duration::from_millis(250);
/// The source hears of the position this often.
const REPORT: Duration = Duration::from_millis(200);
/// How often to check that playback makes progress.
const WATCH: Duration = Duration::from_millis(500);
/// Hold the clock when less than this remains, and more can come. The outputs can need
/// more, see [`Player::set_reserve`].
const EMPTY: Time = Time::from_millis(50);
/// Let it run once this much is ready, or half of the distance to the live edge.
const START: Time = start::RESERVE;
/// Outputs play on across a shorter hole.
const HOLE: Time = Time::from_millis(100);
/// The clock of an output can round this much when it is set.
const SLIP: Time = Time::from_millis(20);
/// Media rounds its times.
const ROUNDING: Time = Time::from_millis(2);
/// The least time between two seeks, to a place that is here and to another one. The
/// last one counts of those in between.
const NEAR: Duration = Duration::from_millis(100);
const FAR: Duration = Duration::from_millis(250);
/// The same as the first where the platform tells when a picture is there. This is for one
/// that never comes, so it is longer than any decoder needs.
const LANDING: Duration = Duration::from_millis(700);
/// A clock that was set can be this far from its new place when the platform tells.
const SET: Time = Time::from_millis(300);
/// After this long it is where it is, whatever it was told.
const SETTLED: Duration = Duration::from_secs(1);
/// A stream that keeps no more distance than this from the live edge wants its viewers
/// to stay there.
const CLOSE: Time = Time::from_millis(4_000);
/// A list that is older than this says nothing about how far a show is.
const STALE: Duration = Duration::from_millis(2_500);
/// How many backups count.
const BACKUPS: usize = 2;

/// Whatever supplies the media.
enum Show {
    Stream(Box<Stream>),
    Film(Box<Film>),
    /// What was opened as a film and has no end.
    Broadcast(Box<Broadcast>),
    /// A film that only the reader of somebody else understands.
    Guest(Box<Guest>),
}

impl Show {
    fn feed(&mut self) -> &mut dyn Feed {
        match self {
            Self::Stream(stream) => stream.as_mut(),
            Self::Film(film) => film.as_mut(),
            Self::Broadcast(broadcast) => broadcast.as_mut(),
            Self::Guest(guest) => guest.as_mut(),
        }
    }

    fn handle(&mut self, input: Input<'_>, now: Duration, out: &mut Outbox) {
        self.feed().handle(input, now, out);
        if let Self::Film(film) = self
            && let Some(mut found) = film.endless()
        {
            // Its download goes on, so nobody outside hears of this.
            let bytes = std::mem::take(&mut found.bytes);
            let mut broadcast = Broadcast::new(found, now);
            broadcast.begin(&bytes, out);
            *self = Self::Broadcast(Box::new(broadcast));
        }
    }

    fn deadline(&self) -> Option<Duration> {
        match self {
            Self::Stream(stream) => stream.deadline(),
            Self::Film(film) => film.deadline(),
            Self::Broadcast(broadcast) => broadcast.deadline(),
            Self::Guest(guest) => guest.deadline(),
        }
    }

    fn speed(&self) -> f64 {
        match self {
            Self::Stream(stream) => stream.speed(),
            Self::Film(film) => film.speed(),
            Self::Broadcast(broadcast) => broadcast.speed(),
            Self::Guest(guest) => guest.speed(),
        }
    }
}

/// One output and the media for it.
struct Output {
    lane: Lane,
    shelf: Shelf,
    /// Whether it got media since the source was opened.
    used: bool,
    /// Whether no more media comes.
    ended: bool,
    /// Whether it has something that a flush would drop.
    taken: bool,
    /// Whether it asked for more and there was nothing.
    idle: bool,
    /// The last thing that it got.
    last: Option<Time>,
    /// The pictures that it has.
    steps: Steps,
}

impl Output {
    fn new(lane: Lane) -> Self {
        Self {
            lane,
            shelf: Shelf::new(lane),
            used: false,
            ended: false,
            taken: false,
            idle: true,
            last: None,
            steps: Steps::default(),
        }
    }

    /// How much there is from a position on.
    fn ahead(&self, position: Time) -> Time {
        self.shelf.reaches(position) - position
    }

    /// Whether it needs nothing any more at a position.
    fn is_over(&self, position: Time) -> bool {
        self.ended && self.ahead(position) <= ROUNDING && self.shelf.next_start(position).is_none()
    }
}

/// The timeline that the source told last.
#[derive(Clone, Copy)]
struct Timeline {
    end: Time,
    live: bool,
    distance: Time,
    /// When it said so. A live show went on since then.
    told: Duration,
}

/// Plays one source. It has no clock, no threads and no connections of its own: tell it
/// what happens with [`Player::handle`], and then carry out its [`Order`]s.
pub struct Player {
    source: Source,
    kind: Kind,
    preferences: Preferences,
    session: Session,
    show: Option<Show>,
    /// A broadcast whose connection was lost. The next one goes on with it.
    parked: Option<Box<Broadcast>>,
    out: Outbox,
    orders: VecDeque<Order>,
    outputs: [Output; 2],
    choices: Choices,
    cues: [Cues; 2],
    timeline: Option<Timeline>,
    /// What a player before this one knew about the connection.
    expected: Throughput,
    /// How much has to remain while the clock runs.
    reserve: Time,
    /// Downloads that the platform works on.
    flights: HashSet<u32>,
    /// Bytes that arrived.
    received: u64,
    /// The time of the first and of the last event.
    born: Option<Duration>,
    now: Duration,
    /// The position that counts, and when the source heard of it.
    position: Time,
    reported: Duration,
    /// The next position that matters, while the clock runs.
    moment: Option<Time>,
    /// Where the clock was sent, and when, until the platform says that it is there.
    moved: Option<(Time, Duration)>,
    /// Another source follows, so this one never hears of a position after this.
    brim: Option<Time>,
    is_ending: bool,
    /// Where to set the clock with the next order, and whether the outputs need media
    /// before it runs.
    target: Option<Time>,
    emptied: bool,
    /// How fast the viewer wants to play, and the little more that brings a viewer back
    /// to the live edge.
    rate: f64,
    haste: f64,
    catching: LiveRate,
    /// Whether the viewer is where the live edge takes them.
    following: bool,
    /// How fast the platform was told to run the clock. Zero while it is held.
    running: f64,
    /// Whether the viewer wants to play.
    wanted: bool,
    /// Whether it has played to its end, and nobody has paused since. Whoever goes back from
    /// there wants to go on watching.
    watched: bool,
    /// Whether the source wants the clock to run, and whether it has enough for that.
    go: bool,
    primed: bool,
    /// Whether it runs although the source does not want that yet, and whether it ran at
    /// all since the viewer went somewhere.
    early: bool,
    begun: bool,
    /// Whether this connection has said where it begins.
    placed: bool,
    /// Whether it had something to show.
    loaded: bool,
    /// Where the source heard that there is nothing to show, and where it could go on.
    starved: Option<(Time, Option<Time>)>,
    /// Where the viewer wants to be, if that has to wait.
    seeking: Option<Time>,
    /// When the next seek may follow the last one.
    sought: Duration,
    /// Whether the last seek asked nothing of a network.
    is_quick: bool,
    /// When this connection has to have something to show.
    limit: Option<Duration>,
    /// When to open the source again.
    retry: Option<Duration>,
    /// When to check that playback makes progress.
    watch: Option<Duration>,
    /// Media that an output refused twice.
    avoided: Vec<Resource>,
    /// Whether this connection takes nothing from a cache, and whether the next one
    /// does.
    distrusted: bool,
    distrust: bool,
    /// Whether nobody else plays what this one declines.
    alone: bool,
    music: bool,
    /// Whether the platform tells when the picture of a seek is there.
    lands: bool,
    /// Whether it did so.
    landed: bool,
    /// Who reads files that the readers of the core do not understand.
    readers: Option<Readers>,
    status: Status,
    /// Whether the viewer expects to wait, because of a seek or a choice.
    excused: bool,
    intermission: Intermission,
    /// When playback began to wait for media.
    stalled: Option<Duration>,
    stalls: u32,
    /// How many of them the delivery network has heard of.
    admitted: u32,
    waited: Duration,
    over: bool,
}

fn duration(time: Time) -> Duration {
    Duration::try_from_secs_f64(time.as_seconds()).unwrap_or_default()
}

/// What an address names, as far as it says.
fn kind(address: &str) -> Kind {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    match Protocol::from_path(path) {
        Protocol::Hls | Protocol::Dash => Kind::Stream,
        Protocol::File | Protocol::Broadcast | Protocol::Playlist => Kind::Film,
    }
}

impl Player {
    /// A player for this source. It opens the source with the first event, which can be
    /// any.
    pub fn new(source: Source, preferences: Preferences) -> Self {
        let kind = source.kind.unwrap_or_else(|| kind(&source.address));
        Self {
            position: source.start.unwrap_or_default(),
            source,
            kind,
            preferences,
            session: Session::default(),
            show: None,
            parked: None,
            out: Outbox::default(),
            orders: VecDeque::new(),
            outputs: Lane::ALL.map(Output::new),
            choices: Choices::default(),
            cues: Default::default(),
            timeline: None,
            expected: Throughput::default(),
            reserve: Time::ZERO,
            flights: HashSet::new(),
            received: 0,
            born: None,
            now: Duration::ZERO,
            reported: Duration::ZERO,
            moment: None,
            moved: None,
            brim: None,
            is_ending: false,
            target: None,
            emptied: false,
            rate: 1.0,
            haste: 1.0,
            catching: LiveRate::default(),
            following: true,
            running: 0.0,
            wanted: false,
            watched: false,
            go: false,
            primed: false,
            early: false,
            begun: false,
            placed: false,
            loaded: false,
            starved: None,
            seeking: None,
            sought: Duration::ZERO,
            is_quick: false,
            limit: None,
            retry: None,
            watch: None,
            avoided: Vec::new(),
            distrusted: false,
            distrust: false,
            alone: false,
            music: false,
            lands: false,
            landed: false,
            readers: None,
            status: Status::default(),
            excused: false,
            intermission: Intermission::default(),
            stalled: None,
            stalls: 0,
            admitted: 0,
            waited: Duration::ZERO,
            over: false,
        }
    }

    /// There is no other player for what this one declines.
    ///
    /// Call this right after [`Self::new`]. Then it also plays files that a more general
    /// player would do better with, and formats that every such player knows.
    pub fn alone(&mut self) {
        self.alone = true;
    }

    /// Try sound files too, but leave a film with undecodable sound to the other player.
    pub fn music(&mut self) {
        self.music = true;
    }

    /// The platform sends [`Event::Landed`] for every seek whose place was here already.
    ///
    /// Call this right after [`Self::new`]. Then the next seek waits for that and not for a
    /// fixed time, so whoever drags along the timeline sees pictures even if they take long.
    pub fn lands(&mut self) {
        self.lands = true;
    }

    /// There is another reader for files that those of the core do not understand.
    ///
    /// Call this right after [`Self::new`]. Then there is no need for [`Self::alone`]:
    /// what the other one does not understand either, this player plays as far as it can.
    pub fn invite(&mut self, readers: Readers) {
        self.readers = Some(readers);
    }

    /// Whether one of those readers has something for this player, or waits for it. Then the
    /// [`Self::deadline`] has come.
    pub fn is_called(&self) -> bool {
        matches!(&self.show, Some(Show::Guest(guest)) if guest.is_called())
    }

    /// Account for one event. `now` is any clock that never goes backwards. `position`
    /// is where the clock of the outputs is. Afterwards carry out what [`Self::poll`]
    /// gives until there is nothing left, and ask for the [`Self::deadline`].
    pub fn handle(&mut self, event: Event<'_>, now: Duration, position: Time) {
        if self.over {
            return;
        }
        self.now = now;
        let first = self.born.is_none();
        self.born.get_or_insert(now);
        self.locate(position);
        let arrives = matches!(
            event,
            Event::Responded { .. } | Event::Received { .. } | Event::Finished(_)
        );
        let matters = self.moment.is_some_and(|at| self.position >= at);
        let report = !arrives || matters || now >= self.reported + REPORT;
        // Bytes received at the film's deadline count before it decides to stop the clock.
        let fills = self.running > 0.
            && matches!(event, Event::Received { .. })
            && matches!(self.show, Some(Show::Film(_)));
        if report && !fills {
            self.report();
            // What goes now is no longer there for a seek.
            self.carry_out();
            if let Event::Finished(over) | Event::Broke { id: over, .. } = event {
                // The source does not know yet that there is nothing left to cancel.
                let is_over = |order: &Order| matches!(order, Order::Cancel(id) if *id == over);
                self.orders.retain(|order| !is_over(order));
            }
        }
        self.apply(event);
        if report && fills {
            self.report();
        }
        if first {
            self.open();
        }
        self.carry_out();
        self.keep_time();
        self.carry_out();
        self.settle();
        self.look_ahead();
        self.moment = self.moment();
    }

    /// Hold the clock when less than this remains and more can come, instead of 50 ms. An
    /// output that takes its media long before it is heard has nothing left otherwise, and
    /// plays silence that belongs nowhere.
    pub fn set_reserve(&mut self, reserve: Time) {
        self.reserve = reserve;
        self.tell(Input::Reserve(reserve));
        self.moment = self.moment();
    }

    /// The next order, in the order in which to carry them out.
    pub fn poll(&mut self) -> Option<Order> {
        self.orders.pop_front()
    }

    /// When to send [`Event::Tick`] if nothing else happens before. Ask again after
    /// every event. None if there is nothing to wait for.
    pub fn deadline(&self) -> Option<Duration> {
        if self.over {
            return None;
        }
        if self.born.is_none() {
            return Some(Duration::ZERO);
        }
        let show = self.show.as_ref().and_then(Show::deadline);
        let seeking = self.seeking.map(|_| self.sought);
        let clock = self.next_look();
        let moved = self.moved.map(|_| self.now + LOOK);
        let retry = self.retry;
        let second = self.intermission.deadline();
        let all = [show, seeking, clock, moved, retry, second];
        let limits = [self.limit, self.watch];
        all.into_iter().chain(limits).flatten().min()
    }

    /// Whether the viewer chose subtitles that are pictures. A platform that draws them into
    /// the film asks [`Self::drawing`] for each of its pictures.
    pub fn draws(&self) -> bool {
        self.choices.draws() || self.cues.iter().any(Cues::has_pictures)
    }

    /// The subtitles that belong on the picture of a moment, as far as they are here.
    pub fn drawing(&self, at: Time) -> Vec<Arc<Picture>> {
        if !self.draws() {
            return Vec::new();
        }
        let pictures = |slot: usize| {
            self.cues[slot]
                .list(at - self.choices.delay[slot])
                .into_iter()
                .filter_map(|cue| cue.picture)
        };
        let mut all: Vec<_> = pictures(0).collect();
        let mut second: Vec<_> = pictures(1).collect();
        separate_pictures(&mut all, &mut second);
        all.extend(second);
        all
    }

    /// Text for a picture that the system shows without a view for subtitles.
    pub fn text_at(&self, at: Time) -> String {
        self.text_tracks_at(at)
            .into_iter()
            .flatten()
            .map(|cue| cue.text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Keep a line break in a cue distinct from a change of language.
    pub fn text_tracks_at(&self, at: Time) -> [Vec<xvp_core::captions::Cue>; 2] {
        std::array::from_fn(|i| {
            let mut cues = self.cues[i].list(at - self.choices.delay[i]);
            cues.retain(|cue| cue.picture.is_none());
            cues
        })
    }

    /// The next packet for an output. None until there is an [`Order::Supply`] for it.
    /// Carry out the orders first, or this waits for them.
    pub fn next(&mut self, lane: Lane) -> Option<Packet> {
        let flush = |order: &Order| matches!(order, Order::Flush(other) if *other == lane);
        if self.over || self.orders.iter().any(flush) {
            return None;
        }
        let output = &mut self.outputs[index(lane)];
        let packet = output.shelf.next();
        output.idle = packet.is_none();
        if let Some(packet) = &packet {
            output.taken = true;
            output.last = Some(packet.present);
            if lane == Lane::Picture {
                output.steps.add(packet);
            }
        }
        packet
    }

    /// Whether an output has all that there is, so that nothing follows its last packet
    /// unless the viewer goes somewhere else.
    pub fn is_through(&self, lane: Lane) -> bool {
        let output = &self.outputs[index(lane)];
        self.over || (output.ended && !output.shelf.has_more())
    }

    /// Whether the source had nothing for an output so far.
    pub const fn is_unused(&self, lane: Lane) -> bool {
        !self.outputs[index(lane)].used
    }

    /// Where the media ends. None as long as some of it is still missing.
    pub fn ends(&self) -> Option<Time> {
        let mut used = self.outputs.iter().filter(|output| output.used);
        let ends = used
            .clone()
            .filter_map(|output| Some(output.shelf.held().last()?.1));
        let is_whole = !self.over && used.all(|output| output.ended);
        ends.max().filter(|_| is_whole)
    }

    /// Go to the next picture, or to the one before. This is for a viewer who paused.
    ///
    /// None if there is no such picture. Afterwards carry out what [`Self::poll`] gives,
    /// as after [`Self::handle`].
    pub fn step(&mut self, forward: bool, now: Duration, position: Time) -> Option<Step> {
        self.handle(Event::Tick, now, position);
        let found = self.neighbor(forward)?;
        if self
            .timeline
            .is_some_and(|timeline| found.at >= timeline.end)
        {
            return None;
        }
        // The output shows a picture that it has when the clock says so. It dropped the
        // ones before.
        let ready = found.here && forward && self.placed && self.seeking.is_none();
        if ready {
            self.session.relocate(duration(found.at));
            self.move_to(found.at);
            self.settle();
        } else {
            // Whoever steps back from the end wants one picture, not the film.
            self.watched = false;
            self.handle(Event::Seek(found.at), now, position);
        }
        Some(Step {
            to: found.at,
            ready,
        })
    }

    /// The picture after or before the one on the screen.
    fn neighbor(&self, forward: bool) -> Option<Found> {
        // Somebody who steps faster than the pictures come counts from the last step.
        let here = self.seeking.or(self.moved.map(|moved| moved.0));
        let here = here.unwrap_or(self.position);
        let steps = &self.outputs[index(Lane::Picture)].steps;
        let ended = self.is_through(Lane::Picture);
        if forward {
            steps.after(here, ended)
        } else {
            steps.before(here, ended)
        }
    }

    /// Whether the output has the next picture already, so that a step to it takes no time.
    pub fn has_next_picture(&self) -> bool {
        self.neighbor(true).is_none_or(|found| found.here)
    }

    /// Whether the output has the picture for the screen, and with a time ahead, all of those
    /// that are due until then. A platform whose output takes more need not give it more.
    pub fn has_pictures(&self, ahead: Option<Time>) -> bool {
        let steps = &self.outputs[index(Lane::Picture)].steps;
        let ended = self.is_through(Lane::Picture);
        match ahead {
            Some(ahead) => steps.reach(self.position + ahead, ended),
            None => steps.has(self.position, ended),
        }
    }

    /// How things are going. [`Health::buffered`] counts from the position.
    pub fn health(&self) -> Health {
        let stalled = self.stalled.map(|since| self.now.saturating_sub(since));
        let mut buffered = self.ahead();
        // A shelf can hold a later picture while the film still needs the ones before it.
        if let Some(Show::Film(film)) = &self.show
            && let Some(edge) = film.edge()
        {
            buffered = buffered.min((edge - self.position).max(Time::ZERO));
        }
        Health {
            buffered,
            speed: self.show.as_ref().map_or(0.0, Show::speed),
            received: self.received,
            kept: self.outputs.iter().map(|output| output.shelf.bytes()).sum(),
            stalls: self.stalls,
            waited: self.waited + stalled.unwrap_or_default(),
        }
    }

    /// Whether it could begin at once and go on for a moment, if the viewer wanted that.
    pub const fn is_primed(&self) -> bool {
        self.loaded && self.primed
    }

    /// The stretches of the timeline that can be shown without another download.
    pub fn buffered(&self) -> Vec<(Time, Time)> {
        let used = self.outputs.iter().filter(|output| output.used);
        let mut lists = used.map(|output| output.shelf.held());
        let first = lists.next().unwrap_or_default();
        lists.fold(first, |all, other| {
            let meet = |&(a, b): &(Time, Time)| {
                let parts = other.iter().map(move |&(c, d)| (a.max(c), b.min(d)));
                parts.filter(|(from, until)| from < until)
            };
            all.iter().flat_map(meet).collect()
        })
    }

    // Time.

    /// Take in where the platform says that the clock is.
    fn locate(&mut self, position: Time) {
        let position = self.brim.map_or(position, |brim| position.min(brim));
        let Some((to, since)) = self.moved else {
            self.position = position;
            return;
        };
        // An order that the platform has not seen yet moves nothing.
        let ordered = |order: &Order| matches!(order, Order::Clock { at: Some(_), .. });
        if self.orders.iter().any(ordered) {
            return;
        }
        let elapsed = self.now.saturating_sub(since).as_secs_f64() * self.rate.max(1.0);
        let latest = to + Time::from_seconds(elapsed).unwrap_or_default() + SET;
        let there = position >= to - SLIP && position <= latest;
        if there || self.now >= since + SETTLED {
            self.moved = None;
            self.position = position;
        }
    }

    /// Tell the source where the clock is, unless it is still on its way.
    fn report(&mut self) {
        if self.moved.is_none() && self.placed {
            self.reported = self.now;
            self.tell(Input::Position(self.position));
        }
    }

    /// Set the clock to a position.
    fn move_to(&mut self, to: Time) {
        self.position = to;
        self.target = Some(to);
        self.moved = Some((to, self.now));
        self.starved = None;
    }

    /// The outputs that still need media at the position.
    fn hungry(&self) -> impl Iterator<Item = &Output> {
        let used = self.outputs.iter().filter(|output| output.used);
        used.filter(|output| !output.is_over(self.position))
    }

    /// How much there is of everything.
    fn ahead(&self) -> Time {
        let ahead = self.hungry().map(|output| output.ahead(self.position));
        ahead.min().unwrap_or_default()
    }

    /// Where something begins or ends that somebody has to hear of.
    fn moment(&self) -> Option<Time> {
        if self.running == 0.0 {
            return None;
        }
        let (position, least) = (self.position, self.cushion());
        let run_out = self.outputs.iter().filter(|output| output.used);
        let run_out = run_out.map(|output| {
            let end = output.shelf.reaches(position);
            if end - position > least && !output.ended {
                end - least
            } else {
                end
            }
        });
        let end = self.timeline.filter(|timeline| !timeline.live);
        let end = end.map(|timeline| timeline.end);
        let text = self
            .cues
            .iter()
            .zip(self.choices.delay)
            .filter_map(|(cues, delay)| cues.next(position - delay).map(|at| at + delay));
        let all = run_out.chain(end).chain(text).chain(self.next_break());
        all.filter(|at| *at > position).min()
    }

    /// When to look at the clock.
    fn next_look(&self) -> Option<Duration> {
        if self.running == 0.0 {
            return None;
        }
        let wait = self.moment.map_or(LOOK, |at| {
            let seconds = (at - self.position).as_seconds() / self.running;
            Duration::try_from_secs_f64(seconds).unwrap_or(LOOK)
        });
        // Rounded up, because a moment too early is another round.
        Some(self.now + wait.min(LOOK) + Duration::from_micros(500))
    }

    // Events.

    fn apply(&mut self, event: Event<'_>) {
        match event {
            Event::Play => {
                self.wanted = true;
                self.follow_wish();
                self.follow_second();
            }
            Event::Pause => {
                (self.wanted, self.watched) = (false, false);
                self.follow_wish();
                self.follow_second();
            }
            Event::Seek(to) => {
                let to = to.max(Time::ZERO);
                let returns = self.session.state() == State::Ended && !self.is_end(to);
                self.want(to);
                self.leave_break(to);
                if returns && std::mem::take(&mut self.watched) {
                    self.apply(Event::Play);
                }
            }
            Event::Second { number, event } => self.hear_second(number, event),
            Event::Skip => self.skip_break(),
            Event::Rate(rate) => {
                if rate.is_finite() {
                    self.rate = rate.clamp(0.25, 4.0);
                    self.tell(Input::Rate(self.rate));
                }
            }
            Event::Select { lane, choice } => {
                if self.choices.choose(lane, choice) {
                    self.tell(Input::Select { lane, choice });
                }
            }
            Event::Subtitle { choice, delay } | Event::SecondSubtitle { choice, delay } => {
                let slot = usize::from(matches!(event, Event::SecondSubtitle { .. }));
                if choice.is_some() && self.choices.text(1 - slot) == choice {
                    if slot == 1 {
                        return;
                    }
                    self.choose_text(1, None, self.choices.delay[1]);
                }
                self.choose_text(slot, choice, delay);
            }
            Event::Preview(at) => {
                if self.show.is_some() {
                    self.tell(Input::Preview(at));
                } else if at.is_some() {
                    self.inform(News::Preview(None));
                }
            }
            Event::Thumbnail(at) => {
                if self.show.is_some() {
                    self.tell(Input::Thumbnail(at));
                } else {
                    self.inform(News::Preview(None));
                }
            }
            Event::Prefer(preferences) => {
                self.preferences = preferences;
                self.prefer();
            }
            Event::Inspected(answers) => self.tell(Input::Inspected(&answers)),
            Event::Responded { id, response } => {
                if self.flights.contains(&id) {
                    let address = &without(response.address);
                    let response = Response {
                        address,
                        ..response
                    };
                    if self.is_list(id) {
                        return self.list_responded(id, &response);
                    }
                    self.tell(Input::Responded { id, response });
                }
            }
            Event::Received { id, bytes } => {
                if self.flights.contains(&id) {
                    self.received += bytes.len() as u64;
                    if self.is_list(id) {
                        return self.list_received(id, bytes);
                    }
                    self.tell(Input::Received { id, bytes });
                }
            }
            Event::Finished(id) => {
                if self.flights.remove(&id) {
                    if self.is_list(id) {
                        return self.list_ended(true);
                    }
                    self.tell(Input::Finished(id));
                }
            }
            Event::Broke { id, cause } => {
                if self.flights.remove(&id) {
                    if self.is_list(id) {
                        return self.list_ended(false);
                    }
                    self.tell(Input::Broke { id, cause });
                }
            }
            Event::Lost(lane) => self.lost(lane),
            Event::Refused(lane) => self.refused(lane),
            Event::Landed => {
                self.landed = true;
                if self.is_quick {
                    self.sought = self.now;
                }
            }
            Event::Network { away } => {
                let command = self.session.network(self.now, away);
                self.commit(command, Error::Network);
            }
            Event::Tick => self.tick(),
        }
    }

    fn tick(&mut self) {
        if self.retry.is_some_and(|at| at <= self.now) {
            self.retry = None;
            let command = self.session.retry(self.now);
            self.commit(command, Error::Network);
        }
        if self.limit.is_some_and(|at| at <= self.now) {
            self.interrupted(Error::Timeout);
        }
        if self.watch.is_some_and(|at| at <= self.now) {
            self.watch = Some(self.now + WATCH);
            if self.session.stalled(self.now, duration(self.position)) {
                self.interrupted(Error::Timeout);
            }
        }
        if self.show.as_ref().and_then(Show::deadline) <= Some(self.now) {
            self.tell(Input::Tick);
        }
    }

    /// Whether the stream should play.
    fn wish(&self) -> bool {
        self.wanted && !self.intermission.holds() && !self.intermission.is_last()
    }

    /// Bring the session to what the viewer wants.
    fn follow_wish(&mut self) {
        if !self.session.ready() {
            let wish = if self.wish() {
                Input::Play
            } else {
                Input::Pause
            };
            return self.tell(wish);
        }
        if self.session.requested() != self.wish() {
            // A source that plays at its end begins again, so go first where that is not.
            if self.wish() && self.is_end(self.position) {
                self.seek();
            }
            let command = self.session.toggle(self.now);
            self.commit(command, Error::Network);
        }
    }

    /// The viewer wants to be at a position.
    fn want(&mut self, to: Time) {
        let near = |timeline: Timeline| to >= timeline.end - timeline.distance - HOLE;
        self.following = self.timeline.is_some_and(near);
        self.session.relocate(duration(to));
        // Whoever stays at the end of a film begins again with the next play.
        let back = self.session.state() == State::Ended && !self.is_end(to);
        if back {
            self.session.repositioned();
        }
        if self.show.is_none() || !self.placed {
            // This is where the source begins.
            self.source.start = Some(to);
            if self.session.ready() {
                self.move_to(to);
            } else {
                self.position = to;
            }
            if self.show.is_none() {
                // This opens the source at that position, if nothing else will.
                let command = self.session.revisit(duration(to));
                return self.commit(command, Error::Network);
            }
            return self.tell(Input::Seek { to, held: &[] });
        }
        self.seeking = Some(to);
        if back || self.now >= self.sought {
            self.seek();
        }
    }

    /// Whether a film is over at a position.
    fn is_end(&self, at: Time) -> bool {
        let end = self.timeline.filter(|timeline| !timeline.live);
        end.is_some_and(|timeline| at >= timeline.end)
    }

    /// Go where the viewer wants to be.
    fn seek(&mut self) {
        let Some(to) = self.seeking.take() else {
            return;
        };
        let mut held = Vec::new();
        for Output { lane, shelf, .. } in &self.outputs {
            let stretches = shelf.held().into_iter();
            held.extend(stretches.map(|(from, until)| Held {
                lane: *lane,
                from,
                until,
            }));
        }
        let here = self.buffered().iter().any(|s| s.0 <= to && to < s.1);
        // Only a network needs to be spared.
        self.is_quick = here || self.source.nearby;
        self.sought = self.now
            + match (self.is_quick, self.lands) {
                (true, true) => LANDING,
                (true, false) => NEAR,
                (false, _) => FAR,
            };
        self.tell(Input::Seek { to, held: &held });
    }

    /// An output dropped what it had.
    fn lost(&mut self, lane: Lane) {
        let position = self.position;
        let output = &mut self.outputs[index(lane)];
        output.taken = false;
        output.idle = true;
        output.steps.clear();
        let needed = output.used && !output.is_over(position);
        // The last picture stays for longer than it lasts.
        let last = output.shelf.held().last().map(|span| span.1);
        let last = last.filter(|_| !needed && lane == Lane::Picture);
        let to = last.map_or(position, |last| last.min(position));
        if !output.shelf.rewind(to) && needed && self.placed {
            self.seeking.get_or_insert(position);
            self.seek();
        }
    }

    /// An output refused media. Load it again, and if it was not a bad copy in a cache,
    /// do without it.
    fn refused(&mut self, lane: Lane) {
        let Some(show) = &self.show else {
            return;
        };
        // Nobody saw a picture of this film, so the device cannot decode it at all. In a stream,
        // another quality may play.
        let is_new = self.lands && !self.landed && lane == Lane::Picture;
        if is_new && matches!(show, Show::Film(_)) {
            return self.close(News::Declined("a codec that this device lacks"));
        }
        let last = self.outputs[index(lane)].last.unwrap_or(self.position);
        let culprit = match show {
            Show::Stream(stream) => stream.source(lane, last).cloned(),
            Show::Film(_) | Show::Broadcast(_) | Show::Guest(_) => None,
        };
        self.distrust = true;
        self.stay();
        let error = Error::Media("The device cannot decode the media.");
        let command = if let Some(culprit) = culprit {
            if self.distrusted {
                self.avoided.push(culprit);
            }
            self.session.refused(duration(self.position))
        } else {
            let end = self.timeline.filter(|timeline| !timeline.live);
            let end = end.map(|timeline| duration(timeline.end));
            self.session
                .rejected(self.now, duration(self.position), end)
        };
        if command == Command::Open {
            self.disconnect();
        }
        self.commit(command, error);
    }

    // The connection.

    fn tell(&mut self, input: Input<'_>) {
        if let Some(show) = &mut self.show {
            show.handle(input, self.now, &mut self.out);
        }
    }

    fn backups(&self) -> usize {
        self.source.backups.len().min(BACKUPS)
    }

    fn prefer(&mut self) {
        let mut preferences = self.preferences.clone();
        preferences.alternatives |= usize::from(self.session.endpoint()) < self.backups();
        self.tell(Input::Prefer(preferences));
    }

    /// Open the source where the viewer is.
    fn open(&mut self) {
        let endpoint = usize::from(self.session.endpoint());
        let backup = endpoint.checked_sub(1);
        let backup = backup.and_then(|at| self.source.backups.get(at));
        let address = backup.unwrap_or(&self.source.address);
        let age = self.now.saturating_sub(self.born.unwrap_or(self.now));
        let date = self.source.date + Time::from(age);
        self.distrusted = std::mem::take(&mut self.distrust);
        let parked = self.parked.take();
        self.show = Some(match self.kind {
            Kind::Film if let Some(mut broadcast) = parked => {
                broadcast.go_on(address, self.position);
                Show::Broadcast(broadcast)
            }
            Kind::Stream => {
                let mut stream = Stream::new(address, date, &self.avoided, self.distrusted);
                stream.expect(std::mem::take(&mut self.expected));
                Show::Stream(Box::new(stream))
            }
            Kind::Film => {
                let mut film = Film::new(address, self.source.nearby, self.distrusted);
                if self.readers.is_some() {
                    film.yields();
                } else if self.alone {
                    film.alone();
                } else if self.music {
                    film.music();
                }
                Show::Film(Box::new(film))
            }
        });
        for output in &mut self.outputs {
            (output.used, output.ended) = (false, false);
        }
        (self.placed, self.loaded) = (false, false);
        (self.go, self.primed, self.begun) = (false, false, false);
        self.starved = None;
        self.timeline = None;
        self.cues.iter_mut().for_each(Cues::clear);
        self.limit = Some(self.now + self.session.open_timeout());
        self.prefer();
        self.tell(Input::Rate(self.rate));
        self.tell(Input::Reserve(self.reserve));
        if self.wish() {
            self.tell(Input::Play);
        }
        let resume = self.session.resume().map(Time::from);
        let start = self.source.start.filter(|_| !self.session.ready());
        if let Some(to) = resume.or(start) {
            self.tell(Input::Seek { to, held: &[] });
        }
        self.tell(Input::Tick);
    }

    /// The source does not understand the file. Another reader goes on with it where it is,
    /// and if that one cannot, the film plays what there is.
    fn pass(&mut self) {
        let next = match self.show.take() {
            Some(Show::Film(film)) => {
                let readers = self.readers.as_ref();
                match readers.and_then(|readers| Some((readers.make()?, readers))) {
                    Some((reader, readers)) => {
                        Show::Guest(Box::new(Guest::new(*film, reader, readers)))
                    }
                    None => Show::Film(Box::new(film.resume())),
                }
            }
            Some(Show::Guest(guest)) => Show::Film(Box::new(guest.leave())),
            show => {
                self.show = show;
                return;
            }
        };
        self.show = Some(next);
        self.limit = Some(self.now + self.session.open_timeout());
        self.tell(Input::Tick);
    }

    /// Drop the connection. What the outputs show stays.
    fn disconnect(&mut self) {
        if let Some(Show::Broadcast(mut broadcast)) = self.show.take()
            && !self.distrust
        {
            broadcast.park();
            self.parked = Some(broadcast);
        }
        while self.out.next().is_some() {}
        let list = self.intermission.download();
        let list = list.filter(|id| self.flights.remove(id));
        let mut flights: Vec<_> = self.flights.drain().collect();
        sort_by_key(&mut flights, |id| u64::from(*id));
        flights.into_iter().for_each(|id| self.cancel(id));
        self.flights.extend(list);
        self.go = false;
        (self.limit, self.watch, self.seeking) = (None, None, None);
        self.catch_up(false);
    }

    /// The connection is over. A seek that has to wait is for the next one.
    fn stay(&mut self) {
        if let Some(to) = self.seeking.take() {
            self.move_to(to);
        }
    }

    fn interrupted(&mut self, error: Error) {
        let status = match error {
            Error::Http(status) | Error::Busy { status, .. } => Some(status),
            _ => None,
        };
        self.stay();
        let position = duration(self.position);
        let command = if matches!(error, Error::Unsupported(_)) {
            // A new connection would bring the same media.
            Command::Fail
        } else if self.backups() == 0 {
            self.session.interrupted(self.now, status, position)
        } else if matches!(error, Error::Busy { .. }) {
            Command::Fail
        } else {
            let silent = matches!(error, Error::Timeout);
            let backups = u8::try_from(self.backups()).unwrap_or_default();
            self.session
                .interrupted_with_backup(self.now, status, position, silent, backups)
        };
        self.commit(command, error);
    }

    /// Carry out what the session decided.
    fn commit(&mut self, command: Command, error: Error) {
        match command {
            Command::None => (),
            Command::Play => {
                if self.session.live() || self.session.attempts() > 0 {
                    self.watch = Some(self.now + WATCH);
                }
                self.tell(Input::Play);
            }
            Command::Pause => {
                self.watch = None;
                self.tell(Input::Pause);
            }
            Command::Disconnect => {
                self.retry = None;
                self.disconnect();
                if self.session.state() == State::Ended {
                    self.watched |= std::mem::take(&mut self.wanted);
                    let end = self.session.resume().map_or(self.position, Time::from);
                    self.move_to(end);
                } else {
                    self.inform(News::Lost(error));
                }
            }
            Command::Open => {
                self.retry = None;
                self.open();
            }
            Command::Wait(delay) => {
                self.disconnect();
                self.retry = Some(self.now + delay);
            }
            Command::Fail | Command::Exhausted => self.fail(error),
        }
    }

    fn fail(&mut self, error: Error) {
        let feature = match &error {
            Error::Unsupported(Missing::Feature(name)) => Some(*name),
            Error::Unsupported(Missing::Decoder(_)) => Some("a codec that this device lacks"),
            _ => None,
        };
        match feature.filter(|_| !self.session.ready()) {
            Some(feature) => self.close(News::Declined(feature)),
            None => self.close(News::Failed(error)),
        }
    }

    /// Nothing follows after this.
    fn close(&mut self, last: News) {
        self.disconnect();
        self.parked = None;
        self.retry = None;
        self.over = true;
        self.set_clock(0.0);
        self.end_breaks();
        if matches!(last, News::Failed(_)) {
            self.tell_status(Status::Failed);
        }
        self.inform(last);
        for output in &mut self.outputs {
            output.shelf.clear();
        }
    }

    // Acts of the source.

    fn carry_out(&mut self) {
        while let Some(act) = self.out.next() {
            if self.over {
                return;
            }
            self.obey(act);
        }
    }

    fn obey(&mut self, act: Act) {
        match act {
            Act::Fetch(mut fetch) => {
                self.flights.insert(fetch.id);
                let remote = fetch.address.starts_with("http");
                if let Some(data) = self.source.client_data.as_ref().filter(|_| remote) {
                    let moment = Moment {
                        live: self.timeline.map(|timeline| timeline.live),
                        rate: self.rate,
                        ahead: self.loaded.then(|| self.ahead()),
                        starting: matches!(self.status, Status::Loading | Status::Buffering),
                        starved: self.stalls > self.admitted,
                        speed: self.show.as_ref().map_or(0.0, Show::speed),
                    };
                    self.admitted = self.stalls;
                    let (address, headers) = data.apply(&fetch.address, fetch.note, moment);
                    fetch.address = address;
                    fetch.headers.extend(headers);
                }
                self.orders.push_back(Order::Fetch(fetch));
            }
            Act::Cancel(id) => {
                if self.flights.remove(&id) {
                    self.cancel(id);
                }
            }
            Act::Inspect(formats) => self.orders.push_back(Order::Inspect(formats)),
            Act::Append {
                lane,
                media,
                packets,
            } => {
                let output = &mut self.outputs[index(lane)];
                output.used = true;
                output.shelf.append(media, packets);
                self.starved = None;
            }
            Act::Grows { lane, media, more } => {
                self.outputs[index(lane)].shelf.grows(media, more);
            }
            Act::Forget { lane, media } => self.outputs[index(lane)].shelf.forget(media),
            Act::Flush { to, keep } => {
                for output in &mut self.outputs {
                    match keep {
                        Some((from, until)) => output.shelf.keep(from, until),
                        None => output.shelf.clear(),
                    }
                    output.shelf.rewind(to);
                    output.ended = false;
                }
                for lane in Lane::ALL {
                    self.flush(lane);
                }
                (self.placed, self.emptied, self.excused) = (true, true, true);
                (self.go, self.begun) = (false, false);
                self.move_to(to);
            }
            Act::Replace { lane, .. } => {
                let output = &mut self.outputs[index(lane)];
                output.shelf.clear();
                output.ended = false;
                (self.starved, self.excused) = (None, true);
                self.flush(lane);
            }
            Act::Skip(to) => {
                for output in &mut self.outputs {
                    output.shelf.skip(to);
                }
                self.move_to(to);
            }
            Act::Release(until) => {
                for output in &mut self.outputs {
                    output.shelf.release(until);
                }
            }
            Act::Run => self.go = true,
            Act::Hold => self.go = false,
            Act::End(lane) => self.outputs[index(lane)].ended = true,
            Act::Cues {
                second,
                from,
                until,
                cues,
            } => {
                self.cues[usize::from(second)].add(from..until, cues.unwrap_or_default());
            }
            Act::Tell(news) => self.hear(news),
            Act::Is(kind) => {
                self.disconnect();
                self.kind = kind;
                self.open();
            }
            Act::Pass => self.pass(),
            Act::Fail(error) => self.interrupted(error),
        }
    }

    /// Give a download up, or do not begin it.
    fn cancel(&mut self, id: u32) {
        let fetch = |order: &Order| matches!(order, Order::Fetch(fetch) if fetch.id == id);
        if let Some(at) = self.orders.iter().position(fetch) {
            self.orders.remove(at);
        } else {
            self.orders.push_back(Order::Cancel(id));
        }
    }

    /// Drop what an output has, unless it has nothing.
    fn flush(&mut self, lane: Lane) {
        let output = &mut self.outputs[index(lane)];
        output.idle = true;
        output.last = None;
        output.steps.clear();
        if std::mem::take(&mut output.taken) {
            self.orders.push_back(Order::Flush(lane));
        }
    }

    /// The source has nothing more.
    fn end(&mut self) {
        let command = self.session.ended(self.now);
        if command == Command::None && self.session.state() == State::Ended {
            // A source can end again after a seek to its end, and nobody has paused since.
            self.watched |= std::mem::take(&mut self.wanted);
            self.watch = None;
            self.tell(Input::Pause);
        }
        self.commit(command, Error::Network);
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Status(status) => {
                self.primed = status != Status::Loading;
                if status == Status::Ended {
                    // The viewer left in the last moment.
                    if self.seeking.is_some_and(|to| !self.is_end(to)) {
                        return self.seek();
                    }
                    if !self.ends_with_break() {
                        self.end();
                    }
                }
                return;
            }
            News::Declined(_) => return self.close(news),
            News::Timeline {
                end,
                live,
                distance,
                ..
            } => {
                self.timeline = Some(Timeline {
                    end,
                    live,
                    distance,
                    told: self.now,
                });
                if self.loaded {
                    self.session.set_live(live);
                }
            }
            News::Range { start, ref range } => self.announce(start, range),
            News::Offer(ref offer) => {
                self.choices.offer(offer.clone());
                for lane in Lane::ALL {
                    if let choice @ Some(_) = self.choices.find(lane) {
                        self.tell(Input::Select { lane, choice });
                    }
                }
                for slot in 0..2 {
                    if let choice @ Some(_) = self.choices.text(slot) {
                        self.choose_text(slot, choice, self.choices.delay[slot]);
                    }
                }
            }
            _ => (),
        }
        self.inform(news);
    }

    // What follows from all of it.

    fn inform(&mut self, news: News) {
        self.orders.push_back(Order::Tell(news));
    }

    /// Decide whether the clock runs, now that everything is where it belongs.
    fn keep_time(&mut self) {
        if self.over {
            return;
        }
        if self.seeking.is_some() && self.now >= self.sought {
            self.seek();
            self.carry_out();
        }
        self.look();
        self.carry_out();
        if !self.loaded && self.placed && self.can_show() {
            self.loaded = true;
            self.limit = None;
            let live = self.timeline.is_some_and(|timeline| timeline.live);
            let command = self.session.loaded_as(self.now, live);
            self.commit(command, Error::Network);
            self.look_for_breaks();
            self.follow_wish();
        }
        self.look_for_breaks();
        self.watch_second();
    }

    /// Whether there is something to show at the position.
    fn can_show(&self) -> bool {
        // Somebody watches from then on that a live show moves, and that needs a segment.
        if let Some(Show::Stream(stream)) = &self.show
            && self.timeline.is_some_and(|timeline| timeline.live)
            && !stream.is_settled()
        {
            return false;
        }
        let lane = if self.choices.has(Lane::Picture) {
            Lane::Picture
        } else {
            Lane::Sound
        };
        let output = &self.outputs[index(lane)];
        let shelf = &output.shelf;
        let later = shelf.next_start(self.position).is_some();
        output.used && (later || output.ahead(self.position) > Time::ZERO || output.ended)
    }

    /// Tell the source if the outputs have nothing at the position. While one of them
    /// goes on, the other one can wait for its next media.
    fn look(&mut self) {
        let position = self.position;
        let mut used = self.outputs.iter().filter(|output| output.used).peekable();
        // Before the clock is where it was sent, the source does not listen.
        if !self.placed || self.moved.is_some() || used.peek().is_none() {
            return;
        }
        let shelves = used.clone().map(|output| &output.shelf);
        let next = shelves.filter_map(|shelf| shelf.next_start(position)).min();
        let dry = used.all(|output| output.ahead(position) <= ROUNDING);
        let soon = next.is_some_and(|next| next <= position + HOLE);
        let told = self.starved == Some((position, next));
        if dry && !soon && !told && (next.is_some() || self.go) {
            self.starved = Some((position, next));
            self.tell(Input::Position(position));
            self.tell(Input::Starved { next });
        }
    }

    /// How much has to be ready for the clock to run, as the source sees it.
    fn cushion(&self) -> Time {
        let mut start = START.max(self.reserve + self.reserve);
        if let Some(live) = self.timeline.filter(|timeline| timeline.live) {
            start = start.min(live.distance.half());
        }
        if self.running > 0.0 {
            self.reserve.min(start.half()).max(EMPTY)
        } else {
            start
        }
    }

    /// Whether the clock may run.
    fn may_run(&self) -> bool {
        if !self.loaded || !self.session.requested() || self.session.state() == State::Ended {
            return false;
        }
        let position = self.position;
        if self.go {
            let next = |output: &Output| output.shelf.next_start(position);
            let near = |next: Time| next <= position + HOLE;
            return self
                .outputs
                .iter()
                .any(|output| output.ahead(position) > ROUNDING || next(output).is_some_and(near));
        }
        // The source counts a segment once all of it is here. Its beginning can be
        // enough, if the rest arrives as fast as it plays.
        let Some(Show::Stream(stream)) = &self.show else {
            return false;
        };
        let least = self.cushion();
        let expected = |o: &&Output| self.choices.has(o.lane) || stream.brings(o.lane);
        let mut expected = self.outputs.iter().filter(expected);
        let all = expected.all(|output| output.used || output.ended);
        if !all || self.hungry().count() == 0 {
            return false;
        }
        if self.running > 0.0 {
            // The segment that it runs with can be here by now, and the next one not yet.
            return self.ahead() > least && (self.early || stream.is_arriving());
        }
        // As in the engine, only a film that begins gets credit. Whoever had to stop, or is
        // close to live, waits for all of a segment, unless even the service lacks the rest.
        let begins = !self.begun && !self.timeline.is_some_and(|timeline| timeline.live);
        let next = stream.takes(least, self.rate, self.now);
        let next = next.filter(|_| begins);
        let ahead = self.ahead();
        (begins && stream.is_arriving() || stream.is_recording())
            && ahead >= least.min(self.reserve + self.reserve)
            && start::can_begin(ahead, least, self.rate, next)
    }

    /// Bring a live viewer back to the distance that the service wants, or not.
    fn catch_up(&mut self, playing: bool) {
        if let Some(Show::Broadcast(broadcast)) = &self.show {
            self.haste = if playing { broadcast.haste() } else { 1.0 };
            return;
        }
        let distance = self.preferences.distance;
        let timeline = self.timeline.filter(|timeline| timeline.live);
        let wanted = timeline.filter(|t| distance.is_some() || t.distance <= CLOSE);
        let wanted = wanted.filter(|_| playing && self.following && self.rate == 1.0);
        let [target, behind, ahead] = wanted.map_or([Time::ZERO; 3], |timeline| {
            let since = self.now.saturating_sub(timeline.told).min(STALE);
            let behind = timeline.end + Time::from(since) - self.position;
            [timeline.distance, behind, self.ahead()]
        });
        let [target, behind, ahead] = [target, behind, ahead].map(duration);
        self.haste = self.catching.sample(self.now, target, behind, ahead);
    }

    fn set_clock(&mut self, rate: f64) {
        if self.running != rate {
            self.running = rate;
            let at = self.target.take();
            self.orders.push_back(Order::Clock { rate, at });
        }
    }

    /// Give the orders that follow from where everything is.
    fn settle(&mut self) {
        if self.over {
            return;
        }
        let run = self.may_run();
        self.early = run && !self.go;
        if self.early
            && let Some(Show::Stream(stream)) = &mut self.show
        {
            stream.runs();
        }
        self.begun |= run;
        self.catch_up(run);
        let rate = if run { self.rate * self.haste } else { 0.0 };
        if let at @ Some(_) = self.target.take() {
            // Empty outputs get their media before the clock runs.
            let emptied = std::mem::take(&mut self.emptied);
            self.running = if emptied { 0.0 } else { rate };
            let rate = self.running;
            self.orders.push_back(Order::Clock { rate, at });
        }
        for output in &mut self.outputs {
            output.shelf.follow(self.position);
            if output.idle && output.shelf.has_more() {
                output.idle = false;
                self.orders.push_back(Order::Supply(output.lane));
            }
        }
        self.set_clock(rate);
        let position = duration(self.position);
        if run {
            if self.session.playing(self.now, position) {
                self.watch.get_or_insert(self.now + WATCH);
            }
        } else {
            self.session.waiting();
        }
        self.tell_status(self.current());
        self.settle_second();
        if self.placed {
            for (slot, delay) in self.choices.delay.into_iter().enumerate() {
                if let Some(cues) = self.cues[slot].show(self.position - delay) {
                    self.inform(if slot == 0 {
                        News::Cues(cues)
                    } else {
                        News::SecondCues(cues)
                    });
                }
            }
        }
    }

    fn choose_text(&mut self, slot: usize, choice: Option<usize>, delay: Time) {
        let before = self.choices.text(slot);
        if self.choices.read(slot, choice) {
            self.choices.delay[slot] = delay;
            if before != choice {
                self.cues[slot].clear();
            }
            self.tell(if slot == 0 {
                Input::Subtitle { choice, delay }
            } else {
                Input::SecondSubtitle { choice, delay }
            });
        }
    }

    fn current(&self) -> Status {
        let attempts = self.session.attempts();
        match self.session.state() {
            State::Error => Status::Failed,
            State::Ended => Status::Ended,
            // Whoever sees an ad does not wait for the stream.
            State::Reconnecting if !self.intermission.is_shown() => Status::Reconnecting {
                attempt: attempts + u32::from(self.show.is_none()),
            },
            _ if !self.session.ready() => Status::Loading,
            _ if let Some(status) = self.intermission.status(self.wanted) => status,
            _ if !self.session.requested() => Status::Paused,
            _ if self.running > 0.0 => Status::Playing,
            _ => Status::Buffering,
        }
    }

    fn tell_status(&mut self, status: Status) {
        let before = std::mem::replace(&mut self.status, status);
        if before == status {
            return;
        }
        let lost = matches!(status, Status::Reconnecting { .. });
        if lost || status == Status::Buffering {
            if before == Status::Playing && (lost || !self.excused) {
                self.stalls += 1;
                self.stalled = Some(self.now);
            }
        } else {
            let since = self.stalled.take();
            self.waited += since.map_or(Duration::ZERO, |since| self.now.saturating_sub(since));
        }
        if status == Status::Playing {
            self.excused = false;
        }
        self.inform(News::Status(status));
    }
}
