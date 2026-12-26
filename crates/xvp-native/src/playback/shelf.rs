//! The compressed media of one output, from a little behind the position to the end of
//! what is loaded.
//!
//! An output takes one packet after the other. When it lost them, or when the viewer goes
//! to another place that is here, the shelf gives the same ones again and nothing has to
//! be loaded. It never gives an output anything that the decoder cannot use, and never
//! has it show the same moment twice.
//!
//! Everything is found by its time. Each change is followed by [`Shelf::measure`], which
//! computes anew what there is to see: where downloads overlap, the newest one counts.
//! The output gets the first of that which it still needs, and before it whatever the
//! decoder needs to get there.

use super::{Lane, Packet, index};
use xvp_core::{
    order::{moment, sort_by_key},
    time::Time,
};

/// An output plays on across less than this. The engine calls it a hole from there on.
const HOLE: Time = Time::from_millis(100);
/// Media follows other media if no more than this is between them.
const GAP: Time = Time::from_millis(50);
/// The times of two packets that touch can be apart by this much, because files round.
const ROUNDING: Time = Time::from_millis(2);
/// How much sound from before a place a decoder needs to settle.
const SETTLE: Time = Time::from_millis(100);
/// Playback has to be this far from a hole to wait for a download that can fill it. That is
/// enough to look at the clock twice, and for a decoder.
const PATIENCE: Time = Time::from_millis(1_500);
/// A picture without a length lasts until the next one, but not longer than this.
const LASTING: Time = Time::from_millis(1_000);
/// Earlier than any media.
const NEVER: Time = Time::from_millis(i64::MIN);
/// So many stretches that were shown apart are worth remembering, and not many more.
const STRETCHES: usize = 256;
/// The key picture of a group does not stay for what is over if that takes more bytes.
const MOST: u64 = 64 * 1024 * 1024;

/// The number of a part, and of an item in it.
type Place = (usize, usize);

/// What tells a packet from all others: when it is presented, its size and its format. The
/// same one can come with several downloads.
type Mark = (Time, usize, u32);

struct Item {
    /// It has [`Packet::shown`] set as long as the viewer needs it.
    packet: Packet,
    /// The download that it came with.
    media: u32,
    /// Where it ends, or where the next one takes its place.
    until: Time,
    /// The stretch in which nothing else can be shown. More pictures can still come between
    /// two of them, so hardly any time is a picture's own.
    own: (Time, Time),
    /// Where its group begins in the part. That is the key picture, unless the part has
    /// lost it.
    key: usize,
    /// Whether the group has lost all that was in front of it. The output can go on with
    /// it, but not go back to it.
    cut: bool,
}

/// Packets that a decoder can take one after the other, at least one. Nothing is missing
/// between them. They are of one download, or of several if those go on in the middle of a
/// group.
struct Part {
    /// No other one has the same, unless they were one.
    number: u32,
    items: Vec<Item>,
    /// The items in the order of presentation, as far as they are measured.
    order: Vec<usize>,
    /// When the decoder can get the next one, if nothing is missing.
    over: Time,
    /// How far apart two of them were at least, also of those that are gone and of the part
    /// before. That is how long one lasts that does not say it.
    step: Option<Time>,
    /// The first moment that it is there to show. The decoder needs what is before that.
    from: Time,
    /// Where the recording in front of it in the same download ends. That plays until then,
    /// while the first sound of this one settles the decoder.
    border: Time,
    /// Where the source was when it gave this. It fills no hole between there and here. None
    /// if it went somewhere else since then, and can come here again.
    after: Option<Time>,
    /// The part in front of it, if a decoder can go on from the one to the other.
    follows: Option<usize>,
}

/// What the output has since it was last emptied.
struct Flow {
    /// The last packet. The decoder goes on behind it.
    last: Option<Mark>,
    /// The number of the part with it. None if it is gone, and then the same packet in
    /// another one is as good.
    part: Option<u32>,
    /// Pictures before this one refer to some that the decoder never had.
    lead: Time,
    /// Nothing is missing in front of this.
    until: Time,
    /// What is presented before this comes too late, unless the decoder has begun to show
    /// something and is still on its way there.
    floor: Time,
    /// The viewer does not need what ends until then.
    passed: Time,
    /// Where the viewer went. The source fills nothing in front of that.
    goal: Time,
    /// Whether anything was shown since the decoder began.
    begun: bool,
    /// The stretches that were shown.
    shown: Vec<(Time, Time)>,
}

/// See the [module](self).
pub(super) struct Shelf {
    lane: Lane,
    /// In the order in which they came.
    parts: Vec<Part>,
    /// How many there were.
    count: u32,
    /// The items to be seen, in the order of presentation.
    seen: Vec<Place>,
    /// The first of them that the output needs.
    front: usize,
    /// The stretches that can be shown.
    spans: Vec<(Time, Time)>,
    bytes: u64,
    flow: Flow,
    /// The download that brings more.
    grows: Option<u32>,
    /// Where playback is.
    position: Time,
}

impl Item {
    fn new(media: u32, packet: Packet) -> Self {
        Self {
            media,
            until: packet.present,
            own: (packet.present, packet.present),
            key: 0,
            cut: false,
            packet,
        }
    }

    /// The moment that tells whether something else is shown in its place.
    fn moment(&self) -> Time {
        let (from, until) = self.own;
        from + (until - from).half()
    }

    fn length(&self) -> Time {
        self.until - self.packet.present
    }

    fn format(&self) -> u32 {
        self.packet.format.number
    }

    fn mark(&self) -> Mark {
        (self.packet.present, self.packet.data.size, self.format())
    }
}

impl Part {
    /// The end of what this download has here.
    fn ends(&mut self, media: u32, lane: Lane) -> Option<Time> {
        self.items.last().filter(|last| last.media == media)?;
        self.measure(lane);
        self.order.last().map(|last| self.items[*last].own.1)
    }

    /// Find where each packet ends, and where its group begins.
    fn measure(&mut self, lane: Lane) {
        let present = |at: usize| self.items[at].packet.present;
        self.order.extend(self.order.len()..self.items.len());
        sort_by_key(&mut self.order, |at| moment(present(*at)));
        let most = [LASTING, HOLE][index(lane)];
        let steps = self.order.windows(2);
        let steps = steps.map(|pair| present(pair[1]) - present(pair[0]));
        let steps = steps.filter(|step| *step > Time::ZERO && *step <= most);
        self.step = steps.chain(self.step).min();
        for (place, at) in self.order.iter().enumerate() {
            let next = self.order.get(place + 1);
            let next = next.map(|at| self.items[*at].packet.present);
            let item = &mut self.items[*at];
            let from = item.packet.present;
            let step = next.map(|next| next - from);
            // The next one takes its place, whatever it says. Without a length, a picture
            // lasts until then, and sound as long as other sound.
            let lasts = step.filter(|step| lane == Lane::Picture && *step <= most);
            let length = Some(item.packet.duration).filter(|length| *length > Time::ZERO);
            let length = length.or(lasts).or(self.step);
            let length = length.map(|length| step.map_or(length, |step| length.min(step)));
            item.until = from + length.unwrap_or(GAP);
            let own = length.filter(|_| lane == Lane::Sound);
            let own = from + own.unwrap_or(ROUNDING + ROUNDING).min(HOLE);
            let goes_beyond = from < self.border && self.border + ROUNDING < own;
            item.own = (if goes_beyond { self.border } else { from }, own);
        }
        self.over = NEVER;
        let mut key = 0;
        for (at, item) in self.items.iter_mut().enumerate() {
            key = if item.packet.key { at } else { key };
            item.key = key;
            self.over = self.over.max(item.packet.decode + item.length());
        }
    }
}

impl Flow {
    fn new() -> Self {
        Self {
            last: None,
            part: None,
            lead: NEVER,
            until: NEVER,
            floor: NEVER,
            passed: NEVER,
            goal: NEVER,
            begun: false,
            shown: Vec::new(),
        }
    }

    /// Whether the decoder is right behind an item of a part.
    fn is_behind(&self, part: &Part, item: &Item) -> bool {
        let same = self.part.is_none_or(|number| number == part.number);
        same && self.last == Some(item.mark())
    }

    fn has_shown(&self, at: Time) -> bool {
        let after = self.shown.partition_point(|span| span.0 <= at);
        after > 0 && at < self.shown[after - 1].1
    }

    fn show(&mut self, mut from: Time, mut until: Time) {
        let first = self.shown.partition_point(|span| span.1 < from);
        let mut last = first;
        while let Some(span) = self.shown.get(last)
            && span.0 <= until
        {
            (from, until) = (from.min(span.0), until.max(span.1));
            last += 1;
        }
        self.shown.splice(first..last, [(from, until)]);
        if self.shown.len() > 2 * STRETCHES {
            self.shown.drain(..STRETCHES);
        }
    }
}

impl Shelf {
    /// An empty shelf for this output.
    pub fn new(lane: Lane) -> Self {
        Self {
            lane,
            parts: Vec::new(),
            count: 0,
            seen: Vec::new(),
            front: 0,
            spans: Vec::new(),
            bytes: 0,
            flow: Flow::new(),
            grows: None,
            position: NEVER,
        }
    }

    /// Add packets in decoding order. Those of one `media` go on where its last ones
    /// ended. Others find their place by their time.
    ///
    /// Where new media overlaps what is here, the new one counts from its first picture
    /// that is shown.
    pub fn append(&mut self, media: u32, packets: Vec<Packet>) {
        // The decoder can have to begin anew within a download, as with another recording.
        let goes_on =
            |last: &Packet, next: &Packet| !next.fresh && next.format.number == last.format.number;
        for packets in packets.chunk_by(goes_on) {
            self.put(media, packets);
        }
        self.measure();
    }

    /// Put packets on the shelf that belong into one part, at least one.
    fn put(&mut self, media: u32, packets: &[Packet]) {
        let head = &packets[0];
        let shown = packets.iter().filter(|packet| packet.shown);
        let from = shown.map(|packet| packet.present).min();
        if self.flow.until == NEVER {
            // Nobody said where the viewer is, but the first one to show is there.
            self.flow.until = from.unwrap_or(NEVER);
        }
        // A download that does not begin with a key picture goes on in the group that the
        // one before it began, unless the decoder has to begin anew.
        let goes_on = |part: &Part| {
            let last = &part.items[part.items.len() - 1];
            let is_near = head.decode.is_near(part.over, HOLE) && !head.key;
            let same = last.format() == head.format.number && !head.fresh;
            same && (last.media == media || is_near)
        };
        let at = self.parts.iter().rposition(goes_on).unwrap_or_else(|| {
            let step = self.parts.iter().rev().find_map(|part| part.step);
            let last = self.parts.last_mut();
            let border = last.and_then(|part| part.ends(media, self.lane));
            let border = border.unwrap_or(NEVER);
            // The source goes on where the viewer went, or behind what is here from there.
            let first = from.unwrap_or(head.present);
            let before = self.spans.iter().rev().find(|span| span.0 < first);
            let after = before.map_or(NEVER, |span| span.1).max(self.flow.goal);
            self.count = self.count.wrapping_add(1);
            self.parts.push(Part {
                number: self.count,
                items: Vec::new(),
                order: Vec::new(),
                over: NEVER,
                step,
                from: Time::MAX,
                border,
                after: Some(if after > NEVER { after } else { first }),
                follows: None,
            });
            self.parts.len() - 1
        });
        let part = &mut self.parts[at];
        part.from = part.from.min(from.unwrap_or(Time::MAX)).max(part.border);
        self.bytes += packets.iter().map(size).sum::<u64>();
        // From the place of the viewer on, all counts that nothing else is over. If nobody
        // said where that is, the output has all in front of it.
        let Flow { goal, until, .. } = self.flow;
        let place = if goal > NEVER { goal } else { until };
        part.items.extend(packets.iter().map(|packet| {
            let shown = packet.shown || place > NEVER && packet.present >= place;
            let packet = packet.clone();
            Item::new(media, Packet { shown, ..packet })
        }));
    }

    /// Drop what was given of a download. What the output has of it cannot be taken back,
    /// so the same moments are not shown again when they come a second time.
    pub fn forget(&mut self, media: u32) {
        self.grows(media, false);
        self.retain(|_, item| item.media != media);
        self.measure();
    }

    /// Say whether more of a download is on its way.
    pub fn grows(&mut self, media: u32, more: bool) {
        if more {
            self.grows = Some(media);
        } else if self.grows == Some(media) {
            self.grows = None;
        }
    }

    /// Say where playback is.
    pub fn follow(&mut self, position: Time) {
        self.position = position;
    }

    /// The next packet for the output, or none if it has all that it can get now.
    pub fn next(&mut self) -> Option<Packet> {
        let (place, fresh) = self.find()?;
        let left = &self.seen[self.front..];
        let first = left.first().map(|first| self.item(*first).packet.present);
        // The decoder can need a picture before others that are shown in front of it.
        let to = self.item(place).packet.present;
        let mut later = left
            .iter()
            .take_while(|seen| self.item(**seen).packet.present <= to);
        let shown = later.any(|seen| *seen == place) && self.is_wanted(place);
        let is_whole = !fresh && self.touches(place);
        let part = &mut self.parts[place.0];
        let item = &mut part.items[place.1];
        let mut packet = item.packet.clone();
        let flow = &mut self.flow;
        (flow.last, flow.part) = (Some(item.mark()), Some(part.number));
        if packet.key && !is_whole {
            // The pictures in front of it need what the decoder does not have.
            flow.lead = packet.present;
        }
        flow.begun &= !fresh;
        (packet.shown, packet.fresh, packet.at_once) = (shown, fresh, false);
        if shown {
            // Nothing comes before a key picture with which the decoder begins, so that is
            // the first one even if it is a moment late.
            let late = if fresh { HOLE } else { Time::ZERO };
            let there = packet.present <= flow.goal + late;
            packet.at_once = there && flow.shown.is_empty() && self.lane == Lane::Picture;
            item.packet.shown = false;
            flow.begun = true;
            flow.floor = flow.floor.max(first.unwrap_or(NEVER));
            flow.until = flow.until.max(item.until);
            flow.show(item.own.0, item.own.1);
        }
        self.advance();
        Some(packet)
    }

    /// Whether [`Self::next`] would give something.
    pub fn has_more(&self) -> bool {
        self.find().is_some()
    }

    /// Begin again, so that `to` can be shown: with the key picture at or before it, or
    /// with the few packets of sound that settle a decoder. All that is over by then is
    /// there for the decoder only.
    ///
    /// The picture at `to` is the last one that begins until then. So it is shown even if
    /// it ends a moment before, as the last one of a film does.
    ///
    /// False if `to` is not here. The shelf then gives nothing until media for it comes.
    pub fn rewind(&mut self, to: Time) -> bool {
        self.flow = Flow {
            until: to,
            goal: to,
            ..Flow::new()
        };
        for item in self.parts.iter_mut().flat_map(|part| &mut part.items) {
            // Nobody can go back to a group without its beginning.
            (item.cut, item.packet.shown) = (false, true);
        }
        self.measure();
        let near = |span: &(Time, Time)| span.0 <= to + HOLE && to <= span.1 + ROUNDING;
        let here = self.spans.iter().any(near);
        if here {
            let mut before = self.seen.iter().rev().map(|place| self.item(*place));
            let last = before.find(|item| item.packet.present <= to);
            let last = last.filter(|item| to < item.until + HOLE);
            let last = last.filter(|_| self.lane == Lane::Picture);
            self.flow.passed = last.map_or(to, |item| item.packet.present);
        } else {
            // The source knows what to show of the media that it gives for this.
            for item in self.parts.iter_mut().flat_map(|part| &mut part.items) {
                item.packet.shown = item.packet.present >= to;
            }
        }
        self.advance();
        here
    }

    /// Go on behind a hole. The clock skips what is before `to`.
    pub fn skip(&mut self, to: Time) {
        let flow = &mut self.flow;
        flow.passed = flow.passed.max(to);
        flow.until = flow.until.max(to);
        flow.goal = flow.goal.max(to);
        self.advance();
    }

    /// Keep the groups of pictures that touch this stretch, and nothing else. Call
    /// [`Self::rewind`] next.
    pub fn keep(&mut self, from: Time, until: Time) {
        self.grows = None;
        // What is only there for the decoder counts as well. Its download can go on.
        let (mut begins, mut ends) = (self.marks(), self.marks());
        for (at, part) in self.parts.iter().enumerate() {
            for item in &part.items {
                begins[at][item.key] |= item.packet.present < until;
                ends[at][item.key] |= from < item.until;
            }
        }
        self.retain(|(part, _), item| begins[part][item.key] && ends[part][item.key]);
        for part in &mut self.parts {
            // The source can now fill the holes that it left out before.
            part.after = None;
        }
        self.measure();
    }

    /// Drop everything.
    pub fn clear(&mut self) {
        *self = Self::new(self.lane);
    }

    /// Let go of what is over before a time that the viewer has passed. The key picture
    /// from which decoding gets there stays, unless that takes too much.
    pub fn release(&mut self, until: Time) {
        // Nobody goes back there without a rewind. This does not say where the viewer is.
        let flow = &mut self.flow;
        flow.passed = flow.passed.max(until);
        for known in [&mut flow.until, &mut flow.goal] {
            let least = if *known > NEVER { until } else { NEVER };
            *known = (*known).max(least);
        }
        self.advance();
        self.cut(until);
        if self.tidy(self.flow.passed) {
            self.measure();
        }
    }

    /// The stretches that can be shown from a key picture on, in order.
    pub fn held(&self) -> Vec<(Time, Time)> {
        let whole = |place: &&Place| {
            let start = self.begins(**place);
            start.is_some_and(|start| self.item(start).packet.key)
        };
        let Some(first) = self.seen.iter().find(whole) else {
            return Vec::new();
        };
        let from = self.item(*first).packet.present;
        let spans = self.spans.iter().filter(|span| span.1 > from);
        spans.map(|span| (span.0.max(from), span.1)).collect()
    }

    /// The end of what follows a time without a hole. The time itself if it is not here.
    /// The media can begin a moment later, as in [`Self::rewind`].
    pub fn reaches(&self, from: Time) -> Time {
        let near = |span: &&(Time, Time)| span.0 <= from + HOLE && from <= span.1;
        self.spans.iter().find(near).map_or(from, |span| span.1)
    }

    /// Where the last stretch ends.
    pub fn end(&self) -> Option<Time> {
        self.spans.last().map(|span| span.1)
    }

    /// Where the next stretch begins after a time.
    pub fn next_start(&self, after: Time) -> Option<Time> {
        let mut starts = self.spans.iter().map(|span| span.0);
        starts.find(|start| *start > after)
    }

    /// The size of all that is here.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// What the packets are parts of.
    #[cfg(test)]
    pub fn wholes(&self) -> impl Iterator<Item = &std::sync::Arc<Vec<u8>>> {
        let items = self.parts.iter().flat_map(|part| &part.items);
        items.map(|item| &item.packet.data.whole)
    }

    #[inline]
    fn item(&self, place: Place) -> &Item {
        &self.parts[place.0].items[place.1]
    }

    /// The last item that came.
    fn newest(&self) -> Option<Place> {
        let last = self.parts.last()?;
        Some((self.parts.len() - 1, last.items.len() - 1))
    }

    /// Whether the decoder is right behind an item.
    fn is_behind(&self, place: Place) -> bool {
        self.flow.is_behind(&self.parts[place.0], self.item(place))
    }

    /// Whether the viewer still has to get an item that is to be seen.
    fn is_wanted(&self, place: Place) -> bool {
        let (item, flow) = (self.item(place), &self.flow);
        let moment = item.moment();
        let is_needed = item.packet.shown && item.until > flow.passed;
        let is_new = || !flow.has_shown(moment) && Some(item.mark()) != flow.last;
        // The decoder can still be in front of it.
        let start = || self.begins(place);
        let in_time = || start().and_then(|start| self.goes_on(start, place));
        is_needed && is_new() && (moment >= flow.floor || flow.begun && in_time().is_some())
    }

    /// Go to the first item that the output still needs.
    fn advance(&mut self) {
        let left = self.seen[self.front..].iter();
        let over = left.take_while(|place| !self.is_wanted(**place));
        self.front += over.count();
    }

    /// The next item for the output, and whether the decoder begins anew with it.
    fn find(&self) -> Option<(Place, bool)> {
        // The source fills a hole, unless it went on itself behind what the output has.
        let until = self.reaches(self.flow.until);
        let is_next = |place: &&Place| {
            let near = self.item(**place).packet.present <= until + HOLE;
            near || self
                .after(**place)
                .is_some_and(|after| after <= until + GAP)
        };
        let wanted = self.seen.get(self.front).filter(is_next).copied();
        let wanted = wanted.filter(|place| !self.can_wait(*place));
        let wanted = wanted.or_else(|| self.on_the_way())?;
        let start = self.start(wanted)?;
        if let Some(next) = self.goes_on(start, wanted) {
            return Some((next, false));
        }
        self.item(start).packet.key.then_some((start, true))
    }

    /// Whether something can still come in front of an item, and there is time for it.
    fn can_wait(&self, place: Place) -> bool {
        let (item, newest) = (self.item(place), self.newest());
        let from = item.packet.present;
        let is_on_its_way = newest
            .map(|newest| self.item(newest))
            .is_some_and(|newest| {
                self.grows == Some(newest.media)
                    && newest.media != item.media
                    && newest.packet.present < from
            });
        is_on_its_way && from > self.flow.until + ROUNDING && from > self.position + PATIENCE
    }

    /// Where the media in front of an item ends, if nothing else comes in between.
    fn after(&self, (at, item): Place) -> Option<Time> {
        let part = &self.parts[at];
        let present = part.items[item].packet.present;
        let before = |other: &usize| part.items[*other].packet.present < present;
        let before = part.order[..part.order.partition_point(before)].iter();
        // Nobody sees those that need something from before the hole.
        let last = before.rev().find(|other| self.can_decode((at, **other)));
        last.map_or(part.after, |last| Some(part.items[*last].until))
    }

    /// The last picture that came of those in front of a place that is still to come. A
    /// decoder that takes them meanwhile is there sooner.
    fn on_the_way(&self) -> Option<Place> {
        let (last, goal) = (self.newest()?, self.flow.goal);
        let waits = self.flow.shown.is_empty();
        let is_for_it = self.parts[last.0].after.is_some_and(|after| goal <= after);
        let is_in_front = self.item(last).packet.present < goal;
        (waits && is_for_it && is_in_front && !self.is_behind(last)).then_some(last)
    }

    /// The next item for a decoder that is on its way from one item to a later one.
    fn goes_on(&self, start: Place, to: Place) -> Option<Place> {
        let (mut next, mut at) = (None, to);
        loop {
            let packet = &self.item(at).packet;
            if packet.key || packet.present >= self.flow.lead {
                next = Some(at);
            }
            let before = self.front(at)?;
            if self.is_behind(before) {
                return next;
            }
            if at == start {
                return None;
            }
            at = before;
        }
    }

    /// The item with which the decoder begins if it has to get to another one.
    fn start(&self, to: Place) -> Option<Place> {
        let mut start = self.begins(to)?;
        let present = self.item(to).packet.present;
        match self.lane {
            Lane::Sound => {
                while self.item(start).packet.present > present - SETTLE
                    && let Some(before) = self.before(start)
                    && self.leads_to(before, start)
                {
                    start = before;
                }
            }
            Lane::Picture if start == to => start = self.leads(to).unwrap_or(to),
            Lane::Picture => {}
        }
        Some(start)
    }

    /// The key picture that a decoder needs for an item.
    fn begins(&self, place: Place) -> Option<Place> {
        let key = (place.0, self.item(place).key);
        let first = self.item(key);
        if (first.packet.key || first.cut) && self.leads_to(key, place) {
            return Some(key);
        }
        // One in front of its key picture needs the group before that as well. If that comes
        // later too, the times make no sense, and no decoder ever gets there.
        self.before(key).filter(|key| self.leads_to(*key, place))
    }

    /// Whether something is shown no later than another one that needs it.
    fn leads_to(&self, key: Place, place: Place) -> bool {
        let (first, item) = (self.item(key), self.item(place));
        first.cut || first.packet.present <= item.packet.present
    }

    /// The key picture of the group in front of another one, if pictures can still come
    /// that need both. Those in front of a key picture come right behind it.
    fn leads(&self, key: Place) -> Option<Place> {
        let (part, present) = (&self.parts[key.0], self.item(key).packet.present);
        let mut behind = part.items[key.1 + 1..].iter();
        let more = behind.all(|item| item.packet.present < present);
        self.before(key).filter(|_| more)
    }

    /// The key picture of the group in front of another one, if the decoder can go on from
    /// there.
    fn before(&self, key: Place) -> Option<Place> {
        let front = self.front(key)?;
        let before = (front.0, self.item(front).key);
        let first = self.item(before);
        let is_whole = (first.packet.key || first.cut) && self.touches(key);
        is_whole.then_some(before)
    }

    /// Whether nothing is missing in front of an item, not even one packet.
    fn touches(&self, place: Place) -> bool {
        self.front(place).is_some_and(|front| {
            let most = self.parts[front.0].over + self.item(front).length().half();
            front.0 == place.0 || self.item(place).packet.decode <= most
        })
    }

    /// The item in front of another one in decoding order.
    fn front(&self, (part, at): Place) -> Option<Place> {
        if at > 0 {
            return Some((part, at - 1));
        }
        let before = self.parts[part].follows?;
        Some((before, self.parts[before].items.len() - 1))
    }

    /// Compute what there is to see, and let go of what nobody needs for that.
    fn measure(&mut self) {
        loop {
            self.link();
            self.look();
            // If all is seen, nobody can do without any of it.
            let count = self.parts.iter().map(|part| part.items.len()).sum();
            if self.seen.len() == count || !self.tidy(NEVER) {
                break;
            }
        }
        self.spans.clear();
        for (part, at) in &self.seen {
            let item = &self.parts[*part].items[*at];
            match self.spans.last_mut() {
                Some(span) if item.packet.present <= span.1 + GAP => {
                    span.1 = span.1.max(item.until);
                }
                _ => self.spans.push((item.packet.present, item.until)),
            }
        }
        self.front = 0;
        self.advance();
    }

    /// Find behind which part the decoder can go on with each.
    fn link(&mut self) {
        let mut ends = Vec::with_capacity(self.parts.len());
        for (at, part) in self.parts.iter_mut().enumerate() {
            if part.order.len() < part.items.len() {
                part.measure(self.lane);
            }
            ends.extend(part.items.last().map(|last| (last.packet.decode, at)));
        }
        ends.sort_unstable();
        for at in 0..self.parts.len() {
            let part = &self.parts[at];
            let (first, start) = (&part.items[0], &part.items[part.order[0]]);
            let decode = first.packet.decode;
            // Each part ends later than the one in front of it, even if its times make no
            // sense. So nobody who goes from one to the next comes back to the first.
            let least = decode.min(part.items[part.items.len() - 1].packet.decode);
            let goes_on = |before: &usize| {
                let (is_next, before) = (*before + 1 == at, &self.parts[*before]);
                let last = &before.items[before.items.len() - 1];
                let end = &before.items[before.order[before.order.len() - 1]];
                // The source knows whether the decoder can go on with what it gives next.
                // Older media can lack what is in front of it, until the two touch.
                let is_near = match is_next {
                    true => decode <= before.over + HOLE,
                    false => start.packet.present <= end.until + ROUNDING,
                };
                let is_later = last.packet.decode < least;
                is_later && is_near && last.format() == first.format()
            };
            let before = &ends[..ends.partition_point(|end| end.0 < decode)];
            let before = before.iter().rev().map(|end| end.1);
            // Recordings can overlap, so the one that came right before is asked first.
            let before = at.checked_sub(1).into_iter().chain(before);
            let mut before = before.filter(|_| !first.packet.fresh);
            self.parts[at].follows = before.find(goes_on);
        }
    }

    /// Find the items to be seen.
    fn look(&mut self) {
        let stretch = |(at, part): (usize, &Part)| {
            let mut order = part
                .order
                .iter()
                .filter(|item| self.can_decode((at, **item)));
            let first = order.next()?;
            let last = order.next_back().unwrap_or(first);
            let [first, last] = [first, last].map(|item| &part.items[*item]);
            Some((at, first.packet.present, part.from, last.own.1))
        };
        let stretches: Vec<_> = self.parts.iter().enumerate().filter_map(stretch).collect();
        // Which part counts when. What is only there for the decoder counts where nothing
        // else is. Of all other media, the newest does.
        let mut reigns = Vec::new();
        for (at, first, from, until) in stretches.iter().rev() {
            lay(&mut reigns, *first, *until.min(from), *at);
        }
        for (at, first, from, until) in &stretches {
            lay(&mut reigns, *first.max(from), *until, *at);
        }
        let mut seen = Vec::new();
        for (from, until, at) in reigns {
            let part = &self.parts[at];
            let moment = |item: &usize| part.items[*item].moment();
            let first = part.order.partition_point(|item| moment(item) < from);
            let items = part.order[first..].iter();
            let items = items.take_while(|item| moment(item) < until);
            let places = items.map(|item| (at, *item));
            seen.extend(places.filter(|place| self.can_decode(*place)));
        }
        self.seen = seen;
    }

    fn can_decode(&self, place: Place) -> bool {
        self.begins(place).is_some_and(|start| {
            // The output has the beginning that is gone, and what it was given since then.
            let item = self.item(place);
            let given = || !item.packet.shown || self.flow.has_shown(item.moment());
            self.item(start).packet.key || given() || self.goes_on(start, place).is_some()
        })
    }

    /// Drop the groups that nobody needs to get to what is seen and not over at a time.
    /// Whether there were any.
    fn tidy(&mut self, passed: Time) -> bool {
        let mut needed = self.marks();
        let group = |place: Place| (place.0, self.item(place).key);
        let left = |place: &&Place| self.item(**place).until > passed;
        // More can come for the end of the newest download.
        let newest = self.newest();
        for place in self.seen.iter().filter(left).chain(&newest) {
            let start = self.start(*place).unwrap_or(group(*place));
            let mut next = Some(group(*place));
            while let Some(place) = next {
                needed[place.0][place.1] = true;
                next = self.front(place).filter(|_| place != start).map(group);
            }
        }
        self.retain(|(part, _), item| needed[part][item.key])
    }

    /// A mark for each item, none of them set.
    fn marks(&self) -> Vec<Vec<bool>> {
        let parts = self.parts.iter();
        parts.map(|part| vec![false; part.items.len()]).collect()
    }

    /// Drop what is over of a group of which that takes too much. The output has it, but
    /// nobody can go back to the rest.
    fn cut(&mut self, until: Time) {
        let mut left = self.seen.iter();
        let left = left.find(|place| self.item(**place).until > until);
        let Some((part, start)) = left.and_then(|place| self.begins(*place)) else {
            return;
        };
        // The decoder goes on behind its last packet, so that one stays.
        let items = &self.parts[part].items[start..];
        let last = (0..items.len()).find(|at| self.is_behind((part, start + at)));
        let over = items[..last.unwrap_or(0)].iter();
        let over = over.take_while(|item| item.until <= until);
        let count = over.clone().count();
        let bytes: u64 = over.map(|item| size(&item.packet)).sum();
        if bytes > MOST {
            let gone = start..start + count;
            self.parts[part].items[gone.end].cut = true;
            self.retain(|place, _| place.0 != part || !gone.contains(&place.1));
            self.measure();
        }
    }

    /// Drop all items but some. Whether there were others. A part that loses some in the
    /// middle becomes two.
    fn retain(&mut self, stays: impl Fn(Place, &Item) -> bool) -> bool {
        let mut others = false;
        for (at, mut part) in std::mem::take(&mut self.parts).into_iter().enumerate() {
            let mut items = part.items.iter().enumerate();
            if items.all(|(place, item)| stays((at, place), item)) {
                self.parts.push(part);
                continue;
            }
            others = true;
            // What is left has to be measured again.
            part.order.clear();
            let items = std::mem::take(&mut part.items);
            for (place, item) in items.into_iter().enumerate() {
                if stays((at, place), &item) {
                    part.items.push(item);
                    continue;
                }
                self.bytes -= size(&item.packet);
                if self.flow.is_behind(&part, &item) {
                    self.flow.part = None;
                }
                let rest = Part {
                    items: Vec::new(),
                    order: Vec::new(),
                    // What comes behind it waits until this moment is here again.
                    after: part.after.map(|after| after.max(item.until)),
                    ..part
                };
                let front = std::mem::replace(&mut part, rest);
                if !front.items.is_empty() {
                    self.parts.push(front);
                }
            }
            if !part.items.is_empty() {
                self.parts.push(part);
            }
        }
        others
    }
}

/// Lay the reign of a part over others.
fn lay(reigns: &mut Vec<(Time, Time, usize)>, from: Time, until: Time, part: usize) {
    if from >= until {
        return;
    }
    let first = reigns.partition_point(|reign| reign.1 <= from);
    let end = reigns.partition_point(|reign| reign.0 < until);
    let covered = &reigns[first..end];
    let before = covered.first().filter(|reign| reign.0 < from);
    let before = before.map(|reign| (reign.0, from, reign.2));
    let behind = covered.last().filter(|reign| reign.1 > until);
    let behind = behind.map(|reign| (until, reign.1, reign.2));
    let new = [before, Some((from, until, part)), behind];
    reigns.splice(first..end, new.into_iter().flatten());
}

fn size(packet: &Packet) -> u64 {
    packet.data.size as u64
}

#[cfg(test)]
mod tests;
