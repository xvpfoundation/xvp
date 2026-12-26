//! Find where the streams of a file end, and where others begin after them.
//!
//! Only the last page of a stream tells how long it is, and that page is near the end of
//! the file. If it belongs to a stream that the file does not begin with, then the file is
//! a chain: one recording after the other, as a radio station sends its songs. Nothing
//! says where the links of a chain begin. So it is taken apart from the end. The position
//! of a page tells how much of its link comes before it, and so about where that begins.

use super::codec::Codec;
use super::page::Walk;
use crate::file::window::{Need, Window};
use std::collections::BTreeMap;

/// How much to read at once.
pub(super) const LOOK: u64 = 64 * 1024;
/// How far back to look for the end of a stream. Behind the last page there can be notes of
/// other programs, or pages of the other streams.
const MAX_TAIL: u64 = 1024 * 1024;
/// So many bytes without a page are a hole. Nobody knows what was there.
const MAX_HOLE: u64 = 1024 * 1024;

/// How much may be left to search after the first look for a border that went too far back,
/// as a multiple of what is left then. The limit halves with each look, so the first ones
/// can go where the pace says, and the search still ends soon if that is wrong.
const SPARE: u64 = 4;

/// A page and the position that it tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub serial: u32,
    pub at: u64,
    pub granule: i64,
}

/// The last page of a stream that tells a position, and the first one that a look at the
/// end saw.
pub(super) type Ends = (Mark, Mark);

/// What a look found out about the end of one stream.
struct End {
    /// The number of the look.
    round: u32,
    /// The first page that tells a position, and the last one.
    first: Mark,
    last: Mark,
}

/// A look at the last pages in front of a place. It goes back until its owner has seen
/// enough.
pub(super) struct Tail {
    /// Nothing of interest lies in front of this place.
    least: u64,
    from: u64,
    until: u64,
    /// Where the first look ended, and the number of this one.
    end: u64,
    round: u32,
    walk: Walk,
    /// Where the first page of this look begins.
    first: Option<u64>,
    /// The stream of the very last page, and the look that found it.
    last: Option<(u32, u32)>,
    /// By the number of the stream. Each page can name another one.
    ends: BTreeMap<u32, End>,
    /// The length of the longest page.
    pub longest: u64,
}

impl Tail {
    pub fn new(least: u64, end: u64, amount: u64) -> Self {
        let from = end.saturating_sub(amount).max(least);
        Self {
            least,
            from,
            until: end,
            end,
            round: 0,
            walk: Walk::new(from, end),
            first: None,
            last: None,
            ends: BTreeMap::new(),
            longest: 0,
        }
    }

    /// See all pages of this look.
    pub fn look(&mut self, window: &Window) -> Result<(), Need> {
        let round = self.round;
        window.view(self.from, (self.until - self.from) as usize)?;
        while let Some(page) = self.walk.next(window, self.until)? {
            self.first.get_or_insert(page.at);
            self.longest = self.longest.max(page.end() - page.at);
            // What an earlier look found lies closer to the end.
            if self.last.is_none_or(|(_, seen)| seen == round) {
                self.last = Some((page.serial, round));
            }
            let Some(granule) = page.granule else {
                continue;
            };
            let mark = Mark {
                serial: page.serial,
                at: page.at,
                granule,
            };
            let end = self.ends.entry(page.serial).or_insert(End {
                round,
                first: mark,
                last: mark,
            });
            if end.round == round {
                end.last = mark;
            }
        }
        Ok(())
    }

    /// Go further back. False if that is not worth it.
    pub fn back(&mut self) -> bool {
        if self.from <= self.least || self.end - self.from >= MAX_TAIL {
            return false;
        }
        // The page before the first one ends where that begins.
        self.until = self.first.take().unwrap_or(self.until);
        self.from = self.from.saturating_sub(3 * LOOK).max(self.least);
        self.walk = Walk::new(self.from, self.until);
        self.round += 1;
        true
    }

    /// Whether all pages behind a place were seen.
    pub fn has_all_from(&self, at: u64) -> bool {
        self.from <= at
    }

    /// The stream that the last page belongs to.
    pub fn serial(&self) -> Option<u32> {
        self.last.map(|(serial, _)| serial)
    }

    /// The end of a stream.
    pub fn end(&self, serial: u32) -> Option<Ends> {
        let end = self.ends.get(&serial)?;
        Some((end.last, end.first))
    }
}

/// How many bytes there are for each unit of the position between two pages.
fn pace(codec: &Codec, last: &Mark, first: &Mark) -> Option<f64> {
    let units = codec.position(last.granule) - codec.position(first.granule);
    (units > 0).then(|| last.at.abs_diff(first.at) as f64 / units as f64)
}

/// A search for the first page of a link, of which the last page is known.
///
/// The bytes for each unit of the position tell about where that lies. The links of a chain
/// are alike in this, so each helps to find the next one.
pub(super) struct Border {
    /// A link before this one goes at least as far as this.
    low: u64,
    /// The last page of the link, and the first one that is known.
    last: Mark,
    high: Mark,
    /// How many bytes there are for each unit of the position, if anything told.
    pub pace: Option<f64>,
    /// The same for the end of the link.
    late: Option<f64>,
    /// How many looks in a row did not even get half of the way out of the link.
    short: u32,
    /// How many looks in a row saw only the link before.
    over: u32,
    /// No more than this may be left to search after the next look.
    limit: u64,
    look: Option<Peek>,
    /// The end of the link before, if it was seen and tells a position.
    pub before: Option<Ends>,
}

/// One look of that search.
struct Peek {
    from: u64,
    until: u64,
    walk: Walk,
    /// Whether it saw another link.
    other: bool,
}

impl Border {
    /// Search between a place and the end of the link. The one behind it needed so many
    /// bytes for each unit of the position.
    pub fn new(low: u64, (last, early): Ends, codec: &Codec, usual: Option<f64>) -> Self {
        let late = pace(codec, &last, &early);
        Self {
            low,
            last,
            high: last,
            pace: usual.or(late),
            late,
            short: 0,
            over: 0,
            limit: u64::MAX,
            look: None,
            before: None,
        }
    }

    /// Where the link begins, or what is left of it. None if a hole is in the way, or if it
    /// takes more looks than are `left`.
    pub fn run(
        &mut self,
        window: &Window,
        codec: &Codec,
        left: &mut u32,
    ) -> Result<Option<u64>, Need> {
        loop {
            let look = match &mut self.look {
                Some(look) => look,
                // All that is left of the link lies behind the one before it.
                None if self.low >= self.high.at => return Ok(Some(self.low)),
                None if *left == 0 => return Ok(None),
                None => {
                    *left -= 1;
                    let from = self.guess(codec);
                    if from > self.low {
                        // Others can follow on it that this look does not see.
                        self.before = None;
                    }
                    self.look.insert(Peek {
                        from,
                        until: from + LOOK,
                        walk: Walk::new(from, self.high.at),
                        other: false,
                    })
                }
            };
            // The headers follow the first page, so have them as well.
            let at = look.walk.at();
            window.view(at, look.until.saturating_sub(at) as usize)?;
            let Some(page) = look.walk.next(window, look.until)? else {
                if look.other {
                    // It went too far back.
                    self.over += 1;
                    let span = self.high.at.saturating_sub(self.low);
                    self.limit = self.limit.min(span.saturating_mul(SPARE));
                    self.look = None;
                } else if look.until >= self.high.at {
                    // No page begins between there and the one that is known.
                    self.high.at = look.from;
                    self.short += 1;
                    self.look = None;
                } else if look.until - look.from < MAX_HOLE {
                    look.until += LOOK;
                } else {
                    return Ok(None);
                }
                continue;
            };
            let mark = Mark {
                serial: page.serial,
                at: page.at,
                granule: page.granule.unwrap_or(self.high.granule),
            };
            if page.serial != self.last.serial {
                look.other = true;
                self.low = page.end();
                let known = self.before.filter(|(last, _)| last.serial == mark.serial);
                let early = known.map_or(mark, |(_, early)| early);
                self.before = page.granule.map(|_| (mark, early));
            } else if page.first {
                let first = Mark { granule: 0, ..mark };
                self.pace = pace(codec, &self.last, &first).or(self.pace);
                return Ok(Some(page.at));
            } else if look.other {
                // The first page is damaged, and nobody can play the link without it. But
                // the one before it ends here.
                return Ok(Some(page.at));
            } else {
                let half = codec.position(self.high.granule) / 2;
                self.short = if codec.position(mark.granule) > half {
                    self.short + 1
                } else {
                    0
                };
                self.pace = pace(codec, &self.last, &mark).or(self.pace);
                (self.high, self.over, self.late) = (mark, 0, None);
                self.look = None;
            }
        }
    }

    // Where to look next. The first page should lie in the middle of the look. Those before
    // it tell where the other link ends, and those behind it are its headers.
    fn guess(&mut self, codec: &Codec) -> u64 {
        let span = self.high.at.saturating_sub(self.low);
        let position = codec.position(self.high.granule) as f64;
        // If the last look went too far, this link is not like the one behind it.
        let late = self.late.filter(|_| self.over > 0);
        let pace = self
            .pace
            .map(|pace| late.map_or(pace, |late| late.min(pace)));
        let back = pace.map_or(span as f64 / 2., |pace| position * pace);
        // Reach further each time that this was not enough.
        let back = back * f64::from(1 << self.short.min(16));
        let from = self.high.at.saturating_sub(back as u64);
        let from = from.saturating_sub(LOOK / 2);
        // If it was too much, go on right behind that look, and then faster.
        let leap = LOOK * ((1 << self.over.saturating_sub(1).min(16)) - 1);
        let from = from.max(self.low.saturating_add(leap));
        self.limit /= 2;
        from.min(self.low.saturating_add(self.limit))
            .max(self.high.at.saturating_sub(self.limit))
            .clamp(self.low, self.high.at - 1)
    }
}
