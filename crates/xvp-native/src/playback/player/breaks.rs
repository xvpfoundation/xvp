//! The breaks of a stream, such as ads: they play in a second player of the platform, and
//! this one waits.
//!
//! [`xvp_core::breaks`] knows the rules. This holds the clock, downloads the lists of ads
//! and passes the rest on.

use super::Player;
use crate::playback::{Fetch, News, Reason, Response, Second, Status, source::Act};
use std::time::Duration;
use xvp_core::{
    breaks::{Breaks, Event, Look, Order},
    client_data::Note,
    engine::DateRange,
    time::Time,
};

/// Stop the clock this long before a break, or the first picture after it could already
/// be on the screen.
const EARLY: f64 = 0.015;
/// The stream is where it belongs if it is this close.
const CLOSE: Time = Time::from_millis(250);
/// Where a film goes on whose rest a break has replaced. It has to get to its end by itself,
/// because whoever plays at the end begins again.
const LAST: Time = Time::from_millis(50);
/// No list of ads is larger.
const LIST: usize = 1024 * 1024;
/// A break is not worth waiting longer for its list, or for an ad that starts or goes on.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(super) struct Intermission {
    breaks: Breaks,
    list: Option<List>,
    /// Whether the second player has something, and whether it can go once this one shows
    /// its own picture again.
    open: bool,
    closing: bool,
    /// Whether the viewer sees it.
    shown: bool,
    /// What the viewer waits for, see [`Breaks::awaited`], and for how long at most.
    awaited: Option<(u32, bool, Time)>,
    limit: Option<Duration>,
}

/// A list of ads that is on its way.
struct List {
    /// The download.
    id: u32,
    /// The number of the order.
    number: u32,
    /// Where it came from, once a server answered well.
    address: Option<String>,
    bytes: Vec<u8>,
}

impl Intermission {
    /// Whether a break comes before the stream goes on from here.
    pub fn is_due(&self, at: Time) -> bool {
        self.breaks.is_due(at)
    }

    /// Whether a break comes after this position.
    pub fn is_left(&self, after: Time) -> bool {
        self.breaks.is_left(after)
    }

    /// The clock has to stand still.
    pub fn holds(&self) -> bool {
        self.breaks.holds()
    }

    /// The stream is over, and would begin again if it had to play.
    pub fn is_last(&self) -> bool {
        self.breaks.is_last()
    }

    /// What the controls show in place of the status of the stream.
    pub fn status(&self, wanted: bool) -> Option<Status> {
        let status = match (wanted, self.shown) {
            (false, _) => Status::Paused,
            (true, true) => Status::Playing,
            (true, false) => Status::Buffering,
        };
        (self.shown || self.holds() || self.is_last()).then_some(status)
    }

    /// Whether the viewer sees it, so that nobody has to know how the stream is.
    pub const fn is_shown(&self) -> bool {
        self.shown
    }

    /// When the viewer has waited for too long.
    pub const fn deadline(&self) -> Option<Duration> {
        self.limit
    }

    /// The download of the list, which has nothing to do with the connection.
    pub fn download(&self) -> Option<u32> {
        self.list.as_ref().map(|list| list.id)
    }
}

impl Player {
    /// Whether an ad comes before the stream, or right where it begins.
    pub fn begins_with_ad(&self) -> bool {
        let start = self.source.start.unwrap_or_default();
        self.source.breaks && self.intermission.is_due(start)
    }

    /// Whether an ad plays, or comes before the stream is over.
    pub fn has_ad_left(&self) -> bool {
        self.source.breaks && self.intermission.is_left(self.position)
    }

    pub(super) fn announce(&mut self, start: Time, range: &DateRange) {
        if self.source.breaks {
            self.intermission.breaks.announce(start, range);
            self.obey_breaks();
        }
    }

    /// Where the clock has to stop next.
    pub(super) fn next_break(&self) -> Option<Time> {
        let early = self.early();
        let next = self.intermission.breaks.next(self.position + early);
        next.map(|at| at - early)
    }

    fn early(&self) -> Time {
        Time::from_seconds(EARLY * self.rate).unwrap_or_default()
    }

    /// Find out whether a break is due, before the clock runs on.
    pub(super) fn look_for_breaks(&mut self) {
        let settled = self.loaded && self.seeking.is_none() && !self.intermission.closing;
        if !self.source.breaks || !settled || self.over {
            return;
        }
        let finite = self.timeline.filter(|timeline| !timeline.live);
        self.intermission.breaks.look(Look {
            position: self.position + self.early(),
            end: finite.map(|timeline| timeline.end),
            live: self.timeline.is_some_and(|timeline| timeline.live),
            wanted: self.wanted,
        });
        self.obey_breaks();
    }

    /// The viewer goes somewhere else.
    pub(super) fn leave_break(&mut self, to: Time) {
        self.intermission.breaks.seek(to);
        self.obey_breaks();
    }

    /// The stream is over. True if that has to wait for a break.
    pub(super) fn ends_with_break(&mut self) -> bool {
        let waits = self.source.breaks && self.intermission.breaks.end();
        if waits {
            // Standing still is right for now.
            self.watch = None;
            self.obey_breaks();
        }
        waits
    }

    pub(super) fn hear_second(&mut self, number: u32, event: Event) {
        self.intermission.breaks.hear(number, event);
        self.obey_breaks();
    }

    /// Go on without the break if none of its ads starts or gets further. Time counts only
    /// while the viewer wants to play. An ad that fails gives the next one no more of it, or
    /// a long list from a server that is down would hold the stream for minutes.
    pub(super) fn watch_second(&mut self) {
        let awaited = self.intermission.breaks.awaited();
        let awaited = awaited.filter(|_| self.wanted);
        let moves = awaited.is_some_and(|(_, is_ready, _)| is_ready);
        let is_new = self.intermission.awaited != awaited;
        self.intermission.awaited = awaited;
        let limit = self.intermission.limit.filter(|_| !(is_new && moves));
        let limit = limit.unwrap_or(self.now + PATIENCE);
        self.intermission.limit = awaited.map(|_| limit);
        if awaited.is_some() && limit <= self.now {
            self.intermission.limit = None;
            self.intermission.breaks.give_up();
            self.obey_breaks();
        }
    }

    pub(super) fn skip_break(&mut self) {
        self.intermission.breaks.skip();
        self.obey_breaks();
    }

    /// The viewer wants to play or to pause.
    pub(super) fn follow_second(&mut self) {
        if self.intermission.shown {
            self.inform(News::Second(Second::Play(self.wanted)));
        }
    }

    /// Carry out what the breaks need.
    fn obey_breaks(&mut self) {
        while let Some(order) = self.intermission.breaks.poll() {
            match order {
                Order::List { number, address } => self.load_list(number, address),
                Order::Open { number, address } => {
                    if self.intermission.closing {
                        self.close_second();
                    }
                    self.intermission.open = true;
                    self.inform(News::Second(Second::Open { number, address }));
                }
                Order::Show(ad) => {
                    self.intermission.shown = true;
                    self.inform(News::Second(Second::Show(Some(ad))));
                    self.follow_second();
                }
                Order::Return(to) => {
                    self.hide_second();
                    self.go_on(to);
                }
                Order::End => {
                    self.hide_second();
                    self.end();
                }
                Order::Close => {
                    self.drop_list();
                    self.hide_second();
                    self.intermission.closing = self.intermission.open;
                }
            }
        }
        if self.intermission.holds() {
            // The viewer knows why the stream stands still.
            self.excused = true;
        }
        if self.session.ready() && !self.over {
            self.follow_wish();
        }
    }

    /// The stream goes on after a break.
    fn go_on(&mut self, to: Option<Time>) {
        let latest = self.timeline.map(|timeline| {
            let distance = if timeline.live {
                timeline.distance
            } else {
                LAST
            };
            timeline.end - distance
        });
        let to = to.map(|to| latest.map_or(to, |latest| to.min(latest)));
        if let Some(to) = to.filter(|to| !to.is_near(self.position, CLOSE)) {
            self.want(to);
        }
    }

    /// The break is over, but its last picture stays.
    fn hide_second(&mut self) {
        if std::mem::take(&mut self.intermission.shown) {
            self.inform(News::Second(Second::Show(None)));
        }
    }

    /// Take the second player away once this one has a picture of its own.
    pub(super) fn settle_second(&mut self) {
        let moves = self.seeking.is_some() || self.moved.is_some();
        let has_picture = self.running > 0.0 || !self.wanted && !moves;
        if self.intermission.closing && has_picture {
            self.close_second();
        }
    }

    fn close_second(&mut self) {
        self.intermission.closing = false;
        if std::mem::take(&mut self.intermission.open) {
            self.inform(News::Second(Second::Close));
        }
    }

    /// Nothing plays any more.
    pub(super) fn end_breaks(&mut self) {
        self.drop_list();
        self.hide_second();
        self.close_second();
    }

    // The list of ads.

    fn load_list(&mut self, number: u32, address: String) {
        self.drop_list();
        let id = self.out.number();
        self.intermission.list = Some(List {
            id,
            number,
            address: None,
            bytes: Vec::new(),
        });
        self.obey(Act::Fetch(Fetch {
            id,
            address,
            range: None,
            header: false,
            reason: Reason::Service,
            fresh: false,
            anonymous: false,
            patience: Some(PATIENCE),
            headers: Vec::new(),
            note: Note::default(),
        }));
    }

    fn drop_list(&mut self) {
        if let Some(list) = self.intermission.list.take()
            && self.flights.remove(&list.id)
        {
            self.cancel(list.id);
        }
    }

    fn list_of(&mut self, id: u32) -> Option<&mut List> {
        self.intermission.list.as_mut().filter(|list| list.id == id)
    }

    /// Whether this download is the list of ads. The source does not know of it.
    pub(super) fn is_list(&self, id: u32) -> bool {
        self.intermission.download() == Some(id)
    }

    pub(super) fn list_responded(&mut self, id: u32, response: &Response<'_>) {
        if let Some(list) = self.list_of(id) {
            let good = (200..300).contains(&response.status);
            list.address = good.then(|| response.address.to_owned());
        }
    }

    pub(super) fn list_received(&mut self, id: u32, bytes: &[u8]) {
        if let Some(list) = self.list_of(id) {
            if list.bytes.len() + bytes.len() > LIST {
                list.address = None;
            } else {
                list.bytes.extend_from_slice(bytes);
            }
        }
    }

    /// It is complete, or it will not come.
    pub(super) fn list_ended(&mut self, complete: bool) {
        let Some(list) = self.intermission.list.take() else {
            return;
        };
        let text = std::str::from_utf8(&list.bytes).ok().filter(|_| complete);
        let answer = text.zip(list.address.as_deref());
        self.intermission.breaks.listed(list.number, answer);
        self.obey_breaks();
    }
}
