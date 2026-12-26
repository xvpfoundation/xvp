//! A network that exists only in tests.

use crate::playback::{Cause, Fetch, tests::world::Reply};
use std::time::Duration;

/// Bytes arrive in pieces of this size.
const PIECE: usize = 16 * 1024;

/// What a download has to say.
#[derive(Debug)]
pub enum Happening {
    Responded(Box<(Reply, Fetch)>),
    Received(Vec<u8>),
    Finished,
    Broke(Cause),
}

struct Transfer {
    fetch: Fetch,
    since: Duration,
    /// When something happens next.
    next: Duration,
    reply: Option<Reply>,
    sent: usize,
}

type Site = Box<dyn FnMut(&Fetch, Duration) -> Reply>;

pub struct Network {
    site: Site,
    transfers: Vec<Transfer>,
    /// The time until a server answers, and bytes per second.
    pub delay: Duration,
    pub speed: f64,
    /// When the line is free again.
    free: Duration,
    /// Every request so far.
    pub requests: Vec<(Duration, Fetch)>,
}

impl Network {
    pub fn new(site: impl FnMut(&Fetch, Duration) -> Reply + 'static) -> Self {
        Self {
            site: Box::new(site),
            transfers: Vec::new(),
            delay: Duration::from_millis(40),
            speed: 2_000_000.,
            free: Duration::ZERO,
            requests: Vec::new(),
        }
    }

    pub fn fetch(&mut self, fetch: Fetch, now: Duration) {
        self.requests.push((now, fetch.clone()));
        if self.transfers.is_empty() {
            // Whoever had the line has gone away.
            self.free = now;
        }
        self.transfers.push(Transfer {
            fetch,
            since: now,
            next: now + self.delay,
            reply: None,
            sent: 0,
        });
    }

    pub fn cancel(&mut self, id: u32) {
        let before = self.transfers.len();
        self.transfers.retain(|transfer| transfer.fetch.id != id);
        assert_eq!(self.transfers.len() + 1, before, "{id} is not on its way");
    }

    /// When something happens next.
    pub fn next(&self) -> Option<Duration> {
        self.transfers.iter().map(|transfer| transfer.next).min()
    }

    /// What has happened by now, if there is something more.
    pub fn advance(&mut self, now: Duration) -> Option<(u32, Happening)> {
        let due = self.transfers.iter().enumerate();
        let due = due.filter(|(_, transfer)| transfer.next <= now);
        let at = due.min_by_key(|(_, transfer)| transfer.next)?.0;
        let transfer = &mut self.transfers[at];
        let id = transfer.fetch.id;
        let patience = transfer.fetch.patience.unwrap_or(Duration::from_secs(60));
        let end = transfer.since + patience;
        let Some(reply) = &transfer.reply else {
            let reply = (self.site)(&transfer.fetch, now);
            transfer.reply = Some(reply.clone());
            if reply.silent {
                transfer.next = end;
                return self.advance(now);
            }
            if reply.status == 0 {
                return Some(self.end(at, Happening::Broke(Cause::Lost)));
            }
            let answer = Box::new((reply, transfer.fetch.clone()));
            return Some((id, Happening::Responded(answer)));
        };
        if reply.silent {
            return Some(self.end(at, Happening::Broke(Cause::Timeout)));
        }
        // Who asks for the header only gets nothing else.
        let whole = if transfer.fetch.header {
            0
        } else {
            reply.body.len()
        };
        let sent = transfer.sent;
        if reply.breaks == Some(sent) {
            return Some(self.end(at, Happening::Broke(Cause::Lost)));
        }
        if sent == whole {
            return Some(self.end(at, Happening::Finished));
        }
        let limit = whole.min(reply.breaks.unwrap_or(usize::MAX));
        let mut ready = limit;
        if !reply.grows.is_empty() {
            let grown = reply.grows.iter().take_while(|(at, _)| *at <= now).last();
            ready = grown.map_or(0, |(_, size)| (*size).min(limit));
            if ready <= sent {
                let more = reply.grows.iter().find(|(_, size)| *size > sent);
                transfer.next = more.map_or(end, |(at, _)| (*at).max(now));
                return self.advance(now);
            }
        }
        let piece = reply.body[sent..ready.min(sent + PIECE)].to_vec();
        transfer.sent += piece.len();
        let time = Duration::from_secs_f64(piece.len() as f64 / self.speed);
        self.free = self.free.max(now) + time;
        transfer.next = self.free;
        Some((id, Happening::Received(piece)))
    }

    fn end(&mut self, at: usize, last: Happening) -> (u32, Happening) {
        (self.transfers.remove(at).fetch.id, last)
    }

    /// Whoever holds the cable pulls it. What is on its way is lost.
    pub fn cut(&mut self) {
        for transfer in &mut self.transfers {
            let reply = transfer.reply.get_or_insert_default();
            reply.breaks = Some(transfer.sent);
            transfer.next = Duration::ZERO;
        }
    }
}
