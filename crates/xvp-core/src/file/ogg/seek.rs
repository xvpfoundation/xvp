//! Find the page where reading should begin.

use super::Stream;
use super::clock::Clock;
use super::packets::Joiner;
use super::page::{Page, Walk};
use crate::file::window::{Need, READ, Window};

/// How far to read on for a page of the stream. The pages of others can fill a look, but a
/// stream that is over has none until the end of the file, and one can also be silent for
/// a while.
const GAP: u64 = 1024 * 1024;
/// How much of that a film with large pictures may take.
const MAX_GAP: u64 = 4 * GAP;
/// How many looks more a search may take than if each one left out half of what there is.
const SPARE: u32 = 2;

/// A search for the last page of a stream that ends at or before a position.
///
/// Files spread their bytes roughly evenly over time. So each step looks where that page
/// should be. A look sees many pages, and the search is over once the position lies between
/// two of them. If it was far off, the bytes are spread in another way, and the pages that
/// it saw tell more about where to go from there. That can be wrong as well. So the looks
/// also move to the middle, as far as it takes to end soon.
///
/// In a film a page of sound can be a second and many pictures away from the next one. So
/// the page behind the position will do as well, if it holds all of the sound around that.
///
/// Where the stream has nothing for long, nobody can tell from its pages where the position
/// would be. The search gives up there if its owner has another way.
pub(super) struct Hunt {
    goal: i64,
    /// A page that ends early enough, and the position there. At first that is where the
    /// stream begins.
    low: (u64, i64),
    /// No page from here on ends early enough, and there the stream is about this far.
    high: (u64, i64),
    /// The first page behind that, as far as anybody knows.
    next: u64,
    /// Whether to give up in a long silence.
    pub yields: bool,
    /// How many bytes a look has.
    amount: u64,
    /// How far one goes on that sees nothing of the stream.
    gap: u64,
    look: Option<Look>,
    /// Where the page should be, by what the last look saw.
    hint: Option<u64>,
    /// No more than this may be left to search after the next look.
    limit: u64,
}

/// One look at a place in the file.
struct Look {
    from: u64,
    until: u64,
    walk: Walk,
    joiner: Joiner,
    /// How much was left to search before it.
    span: u64,
    /// The first page of the stream that it saw, the last one, and their positions.
    seen: Option<[(u64, i64); 2]>,
}

impl Hunt {
    /// The page lies between two places.
    pub fn new(goal: i64, low: (u64, i64), high: (u64, i64), amount: u64) -> Self {
        let span = high.0.saturating_sub(low.0);
        Self {
            goal,
            low,
            high,
            next: high.0,
            yields: false,
            amount: amount.max(1),
            gap: GAP,
            look: None,
            hint: None,
            limit: span.saturating_mul(1 << (SPARE - 1)),
        }
    }

    /// Say how many bytes there can be from one page of the stream to the next.
    pub fn patient(mut self, bytes: u64) -> Self {
        self.gap = bytes.clamp(GAP, MAX_GAP);
        self
    }

    /// Where the page begins. None if it gives up.
    pub fn run(&mut self, window: &Window, stream: &Stream) -> Result<Option<u64>, Need> {
        loop {
            let span = self.high.0.saturating_sub(self.low.0);
            let look = match &mut self.look {
                Some(look) => look,
                None if span <= self.amount => {
                    // It takes no longer to read all of the rest, with the page behind it.
                    let count = (span + self.amount).min(READ as u64);
                    window.view(self.low.0, count as usize)?;
                    return Ok(Some(self.low.0));
                }
                None => {
                    let from = self.guess(span);
                    self.look.insert(Look {
                        from,
                        until: from.saturating_add(self.amount),
                        walk: Walk::new(from, stream.until),
                        joiner: Joiner::default(),
                        span,
                        seen: None,
                    })
                }
            };
            // All of it in one read, and not a bit for each page.
            let at = look.walk.at();
            window.view(at, look.until.saturating_sub(at) as usize)?;
            let Some(page) = look.walk.next(window, look.until)? else {
                let far = look.from.saturating_add(self.gap);
                let empty = look.seen.is_none();
                if empty && look.until < self.high.0.min(far) {
                    look.until += self.amount;
                    continue;
                }
                let next = if look.until < self.high.0 {
                    look.until
                } else {
                    self.next
                };
                if self.yields && empty && next >= far {
                    return Ok(None);
                }
                self.settle();
                continue;
            };
            if page.serial != stream.serial {
                continue;
            }
            let packets = look.joiner.push(&page);
            let Some(granule) = page.granule else {
                continue;
            };
            let position = stream.codec.position(granule);
            let here = (page.at, position);
            let [_, last] = look.seen.get_or_insert([here; 2]);
            *last = here;
            if position <= self.goal {
                if let Some(at) = stream.codec.entry(&page, &packets) {
                    self.low = (at, position);
                }
            } else if self.low.0 >= look.from {
                // They follow each other.
                return Ok(Some(self.low.0));
            } else if self.high.0 > look.from {
                if holds(stream, &page, self.goal) {
                    return Ok(Some(page.at));
                }
                (self.high, self.next) = ((look.from, position), page.at);
            }
        }
    }

    // The place lies in front of a look or behind it.
    fn settle(&mut self) {
        let Some(look) = self.look.take() else {
            return;
        };
        if self.low.0 < look.from {
            // Reading cannot start with anything in the look, or it has nothing at all.
            self.high.0 = self.high.0.min(look.from);
        }
        let Some([first, last]) = look.seen else {
            return;
        };
        let units = last.1.saturating_sub(first.1);
        let span = self.high.0.saturating_sub(self.low.0);
        if units > 0 && span > look.span / 2 {
            let pace = last.0.abs_diff(first.0) as f64 / units as f64;
            let (at, position) = if first.1 > self.goal { first } else { last };
            let way = self.goal.saturating_sub(position) as f64 * pace;
            self.hint = Some((at as f64 + way) as u64);
        }
    }

    // Where to look next.
    fn guess(&mut self, span: u64) -> u64 {
        let ((low, begin), (high, end)) = (self.low, self.high);
        let all = end.saturating_sub(begin);
        let share = if all > 0 {
            self.goal.saturating_sub(begin) as f64 / all as f64
        } else {
            0.5
        };
        let place = low + (span as f64 * share.clamp(0., 1.)) as u64;
        // The page before that place matters as well as those behind it.
        let from = self.hint.take().unwrap_or(place);
        let from = from.saturating_sub(self.amount / 4);
        let from = from.min(low.saturating_add(self.limit));
        let from = from.max(high.saturating_sub(self.limit));
        self.limit /= 2;
        // Another track that looks for the same moment should end up at the same bytes.
        let step = (self.amount / 4).max(1);
        (from / step * step).min(high - 1).max(low)
    }
}

/// Whether a page has all of the sound from a position to its own.
fn holds(stream: &Stream, page: &Page<'_>, goal: i64) -> bool {
    // The last packet can be cut short, and only the page before it tells by how much.
    let ends = stream.last.is_none_or(|(last, _)| page.at >= last);
    if ends || page.last || !stream.codec.is_sound() {
        return false;
    }
    let packets = Joiner::default().push(page);
    let packets = Clock::default().place(&stream.codec, page, packets, None);
    packets.first().is_some_and(|first| first.start <= goal)
}
