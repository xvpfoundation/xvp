//! The thread of a reader, and the desk between it and the player.
//!
//! A reader calls for bytes and wants them when the call returns, so it has a thread that
//! may wait. The player never waits: it puts bytes and orders on the desk, takes what the
//! reader found, and hears a bell when there is something new. Nobody holds the lock while
//! somebody else's code runs.

use super::trail::Place;
use crate::{
    contain,
    playback::{
        Contents, Reader, Sample,
        readers::{Readers, Ring},
    },
};
use std::{
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};
use xvp_core::time::Time;

/// The reader rests when the player has not taken so many samples, or so many bytes.
const MANY: usize = 64;
const LARGE: usize = 1024 * 1024;
/// What it found waits no longer than this, however slowly more of it comes.
const LATE: Duration = Duration::from_millis(10);
/// So many calls in a row that only find damage are the end of the file.
const DAMAGE: u32 = 500;
/// A block of the file and where it starts.
pub type Block = (u64, Arc<Vec<u8>>);

/// Why the reader is of no use any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// It does not understand the file.
    Unread,
    /// It could not go where it was sent.
    Lost,
    /// It broke down.
    Broken,
}

/// Where the reader should go, and what it should give from there.
struct Order {
    tracks: Vec<usize>,
    /// None if it is there already.
    to: Option<Time>,
}

/// What the player finds on the desk.
#[derive(Default)]
pub struct Report {
    /// What is in the file. It comes once.
    pub contents: Option<Contents>,
    /// What the reader found since the last time, in the order of the file.
    pub samples: Vec<Sample>,
    /// Whether there is no more.
    pub ended: bool,
    pub failure: Option<Failure>,
    /// Whether it computes, and how often it got ahead.
    pub busy: bool,
    pub steps: u64,
}

#[derive(Default)]
struct Board {
    // What the player says.
    over: bool,
    /// Grows with every order. What the reader found for an older one does not count.
    turn: u32,
    order: Option<Order>,
    /// Whether to read on.
    fill: bool,
    blocks: Vec<Block>,
    size: Option<u64>,
    /// Whether everything else has to come before the end of the file.
    in_order: bool,
    /// Behind this place, the player should load more.
    mark: u64,

    // What the reader says.
    /// The turn that it works on.
    working: u32,
    /// Whether it went where it was sent.
    placed: bool,
    contents: Option<Contents>,
    samples: Vec<Sample>,
    /// How many bytes they have.
    bytes: usize,
    ended: bool,
    failure: Option<Failure>,
    damage: u32,
    /// Where in the file it reads, and how many bytes it waits for there. None between an
    /// order and the first byte that it asks for then.
    place: Option<u64>,
    lacks: Option<usize>,
    steps: u64,

    /// Whether there is something that the player does not know, and whether it heard so.
    news: bool,
    rung: bool,
    /// When the oldest sample came.
    since: Option<Instant>,
    /// Whether the thread has something to do.
    awake: bool,
    /// Whether the reader of a test hangs, see [`hang`].
    #[cfg(test)]
    hangs: bool,
}

impl Board {
    /// Whether the player does not want what the reader does.
    fn is_stale(&self) -> bool {
        self.over || self.turn != self.working
    }

    fn has_room(&self) -> bool {
        self.samples.len() < MANY && self.bytes < LARGE
    }

    /// The block with a byte.
    fn find(&self, at: u64) -> Option<&Block> {
        // None of them lies within another one, so none before the last one goes further.
        let after = self.blocks.partition_point(|(start, _)| *start <= at);
        let last = self.blocks[..after].last();
        last.filter(|(start, block)| at - start < block.len() as u64)
    }

    /// Whether the thread can go on.
    fn is_wanted(&self) -> bool {
        if self.is_stale() || self.order.is_some() {
            return true;
        }
        if let Some(at) = self.place.filter(|_| self.lacks.is_some()) {
            return self.size.is_some_and(|size| at >= size) || self.find(at).is_some();
        }
        let reads = self.placed && !self.ended && self.failure.is_none();
        self.fill && reads && self.has_room()
    }
}

struct Shared {
    board: Mutex<Board>,
    wake: Condvar,
    ring: Ring,
    /// Tells a test that the thread rests.
    #[cfg(test)]
    rests: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wake the thread if there is something to do for it.
    fn nudge(&self, board: &mut Board) {
        if !board.awake && board.is_wanted() {
            board.awake = true;
            self.wake.notify_all();
        }
    }

    /// Ring the bell if the player has to hear something. Without the lock, because nobody
    /// knows what the bell does.
    fn call<'a>(&'a self, mut board: MutexGuard<'a, Board>) -> (MutexGuard<'a, Board>, bool) {
        if !board.news || std::mem::replace(&mut board.rung, true) {
            return (board, false);
        }
        drop(board);
        (self.ring)();
        (self.lock(), true)
    }

    /// Rest until somebody wakes the thread.
    fn rest<'a>(&'a self, mut board: MutexGuard<'a, Board>) -> MutexGuard<'a, Board> {
        board.awake = false;
        #[cfg(test)]
        self.rests.notify_all();
        while !board.awake {
            board = self
                .wake
                .wait(board)
                .unwrap_or_else(PoisonError::into_inner);
        }
        board
    }

    // The side of the reader.

    /// What to do next. None to leave.
    fn next(&self) -> Option<Task> {
        let mut board = self.lock();
        loop {
            if board.over
                || board
                    .failure
                    .is_some_and(|failure| failure != Failure::Lost)
            {
                return None;
            }
            if let Some(order) = board.order.take() {
                board.working = board.turn;
                return Some(Task::Go(order));
            }
            if board.is_wanted() {
                return Some(Task::Read);
            }
            let (now, rang) = self.call(board);
            board = now;
            if !rang {
                board = self.rest(board);
            }
        }
    }

    /// Account for what a call of the reader brought. Nothing if it broke down.
    fn found(&self, result: Option<io::Result<Found>>) {
        let mut board = self.lock();
        board.steps += 1;
        let Some(result) = result else {
            board.failure = Some(Failure::Broken);
            board.news = true;
            return;
        };
        if board.is_stale() {
            return;
        }
        let damaged = |error: &io::Error| error.kind() == ErrorKind::InvalidData;
        match result {
            Ok(Found::Place) => board.placed = true,
            Ok(Found::Sample(Some(sample))) => {
                board.damage = 0;
                board.bytes += sample.bytes.len();
                board.samples.push(sample);
                board.news = true;
                let since = *board.since.get_or_insert_with(Instant::now);
                if since.elapsed() >= LATE {
                    drop(self.call(board));
                }
            }
            Err(error) if damaged(&error) && board.placed && board.damage < DAMAGE => {
                board.damage += 1;
            }
            Err(_) if !board.placed => {
                board.failure = Some(Failure::Lost);
                board.news = true;
            }
            // No error comes from the bytes while somebody wants them. So whatever else the
            // reader says, there is nothing more to get.
            Ok(Found::Sample(None)) | Err(_) => {
                board.ended = true;
                board.news = true;
            }
        }
    }

    /// The block with a byte of the file, and the position in it. None behind the end.
    fn bytes(&self, at: u64, count: usize) -> io::Result<Option<(Arc<Vec<u8>>, usize)>> {
        let mut board = self.lock();
        loop {
            if board.is_stale() {
                board.lacks = None;
                // Not the kind that readers take as a reason to try again.
                return Err(ErrorKind::ConnectionAborted.into());
            }
            board.place = Some(at);
            if board.size.is_some_and(|size| at >= size) {
                board.lacks = None;
                return Ok(None);
            }
            if let Some((start, block)) = board.find(at) {
                let found = (Arc::clone(block), (at - start) as usize);
                board.lacks = None;
                board.steps += 1;
                if at >= board.mark {
                    board.mark = u64::MAX;
                    board.news = true;
                    drop(self.call(board));
                }
                return Ok(Some(found));
            }
            if board.lacks.replace(count).is_none() {
                board.news = true;
            }
            let (now, rang) = self.call(board);
            board = now;
            if !rang {
                board = self.rest(board);
            }
        }
    }
}

enum Task {
    Go(Order),
    Read,
}

enum Found {
    /// The reader is where it was sent.
    Place,
    Sample(Option<Sample>),
}

/// The file as the reader sees it.
struct Wire {
    shared: Arc<Shared>,
    at: u64,
}

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let Some((block, from)) = self.shared.bytes(self.at, buffer.len())? else {
            return Ok(0);
        };
        let count = buffer.len().min(block.len() - from);
        buffer[..count].copy_from_slice(&block[from..from + count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Wire {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => {
                let board = self.shared.lock();
                // Whoever looks there first would wait for the whole file.
                let size = board.size.filter(|_| !board.in_order);
                size.ok_or(ErrorKind::Unsupported)?.checked_add_signed(by)
            }
        };
        self.at = at.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// What the thread does until nobody needs it.
fn work(shared: &Arc<Shared>, mut reader: Box<dyn Reader>) {
    #[cfg(test)]
    HERE.set(Some(Arc::clone(shared)));
    let wire = Wire {
        shared: Arc::clone(shared),
        at: 0,
    };
    let opened = contain(|| reader.open(Box::new(wire)));
    let mut board = shared.lock();
    match opened.and_then(Result::ok) {
        Some(contents) => board.contents = Some(contents),
        None => board.failure = Some(Failure::Unread),
    }
    board.news = true;
    drop(board);
    while let Some(task) = shared.next() {
        let result = match task {
            Task::Go(order) => contain(|| {
                reader.select(&order.tracks);
                order.to.map_or(Ok(()), |to| reader.seek(to))?;
                Ok(Found::Place)
            }),
            Task::Read => contain(|| reader.next().map(Found::Sample)),
        };
        shared.found(result);
    }
    // The player hears the last news before the reader tidies up, which can take a while.
    drop(shared.call(shared.lock()));
    // That can break down as well.
    contain(move || drop(reader));
    shared.lock().awake = false;
    #[cfg(test)]
    shared.rests.notify_all();
}

#[cfg(test)]
thread_local! {
    /// The desk where the thread of a reader works.
    static HERE: std::cell::RefCell<Option<Arc<Shared>>> = const { std::cell::RefCell::new(None) };
}

/// The reader of a test does something for as long as it likes, and nobody waits for it.
#[cfg(test)]
pub fn hang(work: impl FnOnce()) {
    let shared = HERE.with_borrow(Clone::clone);
    let shared = shared.expect("only a reader does this");
    shared.lock().hangs = true;
    shared.rests.notify_all();
    work();
    shared.lock().hangs = false;
}

/// See the [module](self).
pub struct Desk {
    shared: Arc<Shared>,
}

impl Desk {
    /// Give a reader its thread. `in_order` tells whether everything else has to come before
    /// the end of the file. None if the device has no thread left.
    pub fn new(
        reader: Box<dyn Reader>,
        readers: &Readers,
        size: Option<u64>,
        in_order: bool,
    ) -> Option<Self> {
        let board = Board {
            size,
            in_order,
            mark: u64::MAX,
            awake: true,
            ..Board::default()
        };
        let shared = Arc::new(Shared {
            board: Mutex::new(board),
            wake: Condvar::new(),
            ring: readers.ring(),
            #[cfg(test)]
            rests: Condvar::new(),
        });
        let (theirs, lives) = (Arc::clone(&shared), readers.thread());
        let run = move || {
            work(&theirs, reader);
            drop(lives);
        };
        let thread = thread::Builder::new().name("xvp-reader".to_owned());
        thread.spawn(run).ok()?;
        Some(Self { shared })
    }

    /// Whether there is something new.
    pub fn has_news(&self) -> bool {
        #[cfg(test)]
        self.settle();
        self.shared.lock().news
    }

    /// Give only the samples of these tracks from now on, from a time on if there is one.
    /// Whatever the reader is doing does not count.
    pub fn go(&self, tracks: Vec<usize>, to: Option<Time>) {
        let mut board = self.shared.lock();
        board.turn = board.turn.wrapping_add(1);
        let order_moves = to.is_some();
        board.order = Some(Order { tracks, to });
        board.samples.clear();
        (board.bytes, board.since, board.damage) = (0, None, 0);
        (board.placed, board.ended) = (false, false);
        if order_moves {
            board.place = None;
        }
        if board.failure == Some(Failure::Lost) {
            board.failure = None;
        }
        self.shared.nudge(&mut board);
    }

    /// Take what is new.
    pub fn collect(&self) -> Report {
        let mut board = self.shared.lock();
        (board.news, board.rung) = (false, false);
        (board.bytes, board.since) = (0, None);
        Report {
            contents: board.contents.take(),
            samples: std::mem::take(&mut board.samples),
            ended: board.ended,
            failure: board.failure,
            busy: board.awake,
            steps: board.steps,
        }
    }

    /// Where the reader is in the file, if it is clear what it needs next.
    pub fn place(&self) -> Option<Place> {
        let board = self.shared.lock();
        Some(Place {
            at: board.place?,
            lacks: board.lacks,
        })
    }

    /// Lay out what is here of the file. `fill` tells whether to read on, and `mark` from
    /// which place on the player should hear that more has to come.
    pub fn lend(&self, blocks: Vec<Block>, size: Option<u64>, fill: bool, mark: u64) {
        let mut board = self.shared.lock();
        board.size = size;
        (board.fill, board.mark) = (fill, mark);
        let before = std::mem::replace(&mut board.blocks, blocks);
        self.shared.nudge(&mut board);
        drop(board);
        // This can free some megabytes.
        drop(before);
    }

    /// Wait until the thread has nothing to do. The clock of a test does not go on by
    /// itself, and what a thread does would come at any moment of it.
    #[cfg(test)]
    fn settle(&self) {
        const LONG: Duration = Duration::from_secs(20);
        let board = self.shared.lock();
        let works = |board: &mut Board| board.awake && !board.hangs;
        let rests = self.shared.rests.wait_timeout_while(board, LONG, works);
        let late = rests.unwrap_or_else(PoisonError::into_inner).1;
        assert!(!late.timed_out(), "the thread does not rest");
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let mut board = self.shared.lock();
        board.over = true;
        // What it holds is of no use for a reader that has yet to notice.
        (board.blocks, board.samples) = (Vec::new(), Vec::new());
        board.awake = true;
        self.shared.wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::film::tests::{
        studio::{Kind, Shot, Strip},
        tape::{Count, Deck, Faults, GOOD, Gate, tape},
    };
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A second of pictures.
    fn file() -> Vec<u8> {
        let shot = |number: i64| Shot {
            at: number * 2_000,
            lasts: 2_000,
            key: true,
            bytes: vec![7; 5_000],
        };
        let film = Strip {
            kind: Kind::Picture,
            language: "und",
            shots: (0..24).map(shot).collect(),
        };
        tape(&[film], GOOD)
    }

    fn desk(faults: Faults, count: &Count, size: usize) -> (Desk, impl Fn() -> u32) {
        let rings = Arc::new(AtomicU32::new(0));
        let theirs = Arc::clone(&rings);
        let ring = move || {
            theirs.fetch_add(1, Ordering::SeqCst);
        };
        let readers = Readers::new(|| None, ring);
        let reader = Deck::boxed(faults, count);
        let desk = Desk::new(reader, &readers, Some(size as u64), false).unwrap();
        (desk, move || rings.swap(0, Ordering::SeqCst))
    }

    #[test]
    fn the_bell_rings_once_for_all_that_is_new() {
        let count = Count::default();
        let file = Arc::new(file());
        let size = file.len();
        let (desk, rings) = desk(Faults::default(), &count, size);
        let part = |from: usize, end: usize| (from as u64, Arc::new(file[from..end].to_vec()));
        let mut blocks = vec![part(0, 100)];
        // The reader waits for its first bytes, and nobody looks at once.
        assert!(desk.has_news() && desk.has_news());
        assert_eq!(rings(), 1);
        let place = desk.place().unwrap();
        assert_eq!((place.at, place.lacks), (0, Some(4)));
        // It gets some, and lacks the index.
        assert!(desk.collect().contents.is_none() && !desk.has_news());
        desk.lend(blocks.clone(), Some(size as u64), true, u64::MAX);
        assert!(desk.has_news());
        assert_eq!(rings(), 1);
        let index = desk.place().unwrap();
        assert!(index.at > size as u64 - 1_000 && index.lacks.is_some());
        desk.collect();
        // Others change nothing.
        desk.lend(blocks.clone(), Some(size as u64), true, u64::MAX);
        assert!(!desk.has_news());
        blocks.push(part(index.at as usize, size));
        desk.lend(blocks, Some(size as u64), true, u64::MAX);
        assert!(desk.has_news());
        assert_eq!(rings(), 1);
        assert!(desk.collect().contents.is_some());
        // Nothing comes before somebody says what is wanted, and it stops when there is
        // enough.
        desk.lend(vec![part(0, size)], Some(size as u64), false, 60_000);
        assert!(!desk.has_news());
        desk.go(vec![0], None);
        assert!(!desk.has_news());
        desk.lend(vec![part(0, size)], Some(size as u64), true, 60_000);
        assert!(desk.has_news());
        let report = desk.collect();
        assert_eq!((report.samples.len(), report.ended), (24, true));
        assert_eq!(desk.collect().samples.len(), 0);
        drop(desk);
        count.assert_gone();
    }

    #[test]
    fn whoever_fails_rings_the_bell_and_leaves() {
        let refuses = Faults {
            refuses: true,
            ..Faults::default()
        };
        let broken = Faults {
            opens_broken: true,
            leaves_broken: true,
            ..Faults::default()
        };
        for faults in [refuses, broken] {
            let count = Count::default();
            let (desk, rings) = desk(faults, &count, 100);
            assert!(desk.has_news());
            assert_eq!(rings(), 1);
            assert_eq!(desk.collect().failure, Some(Failure::Unread));
            count.assert_gone();
        }
    }

    #[test]
    fn what_was_on_its_way_does_not_count_for_another_place() {
        let gate = Gate::default();
        let faults = Faults {
            hangs: Some((3, gate.clone())),
            ..Faults::default()
        };
        let count = Count::default();
        let file = Arc::new(file());
        let size = file.len() as u64;
        let (desk, _) = desk(faults, &count, file.len());
        desk.lend(vec![(0, file)], Some(size), true, u64::MAX);
        assert!(desk.has_news() && desk.collect().contents.is_some());
        desk.go(vec![0], Some(Time::ZERO));
        // It has two, and computes the third one.
        desk.has_news();
        assert!(desk.collect().busy);
        desk.go(vec![0], Some(Time::from_millis(500)));
        gate.open();
        for _ in 0..2_000 {
            if desk.has_news() {
                break;
            }
            thread::sleep(Duration::from_micros(500));
        }
        let report = desk.collect();
        let first = report.samples.first().and_then(|sample| sample.present);
        assert_eq!(first, Some(Time::from_millis(500)));
        assert!(report.ended && !report.busy);
    }
}
