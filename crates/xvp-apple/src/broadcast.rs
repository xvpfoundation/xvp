//! Read live HTTP independently of decode and renderer backpressure. Keep the
//! jitter reserve in compressed bytes, before allocating any video surfaces.
//!
//! Playback begins as soon as the bytes hold enough media, which the clock in the stream
//! tells. Many servers send some seconds at once, and nothing gets better by waiting then.
//! After the outputs ran dry, the same happens again with more.
use std::{
    io::{self, Cursor, Read},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, TryRecvError, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use xvp_core::{
    transmux::arrival,
    underrun::{RESERVE as STARTUP, Refill},
};

const BLOCK: usize = 16 * 1024;
const RESERVE: usize = 4 * 1024 * 1024;
/// No station sends this much sound at the beginning. A download does.
const SOUND: usize = 1024 * 1024;
/// How often a wait looks whether anybody still wants the media.
const LOOK: Duration = Duration::from_millis(100);

/// Since when the clock of the outputs stands still, because they have nothing left.
pub(crate) type Dry = Arc<Mutex<Option<Instant>>>;

pub(crate) type ReplayWindow = Arc<std::sync::Mutex<xvp_core::transmux::replay::Replay>>;

pub(crate) struct Broadcast {
    incoming: Option<Receiver<io::Result<Vec<u8>>>>,
    task: Option<JoinHandle<()>>,
    current: Cursor<Vec<u8>>,
    failure: Option<io::Error>,
    cancelled: Arc<AtomicBool>,
    /// Whether all of it came during the first wait.
    ended: bool,
    dry: Dry,
    /// The last time that they ran dry and got more.
    served: Option<Instant>,
    refill: Refill,
    born: Instant,
}

impl Broadcast {
    pub(crate) fn open(
        mut body: impl Read + Send + 'static,
        cancelled: Arc<AtomicBool>,
        replay: Option<ReplayWindow>,
        dry: Dry,
        is_certain: bool,
    ) -> io::Result<Self> {
        let (sender, incoming) = sync_channel(32);
        let stop = cancelled.clone();
        let task = thread::Builder::new()
            .name("xvp.broadcast".into())
            .spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    let mut block = vec![0; BLOCK];
                    match body.read(&mut block) {
                        Ok(0) => break,
                        Ok(n) => block.truncate(n),
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) => {
                            let _ = sender.send(Err(error));
                            break;
                        }
                    }
                    // Capture on receipt, before renderer backpressure can
                    // hold these bytes in the compressed jitter reserve.
                    if let Some(window) = &replay {
                        let _ = xvp_native::contain(|| {
                            if let Ok(mut replay) = window.lock() {
                                replay.push(&block);
                            }
                        });
                    }
                    if sender.send(Ok(block)).is_err() {
                        break;
                    }
                }
            })?;

        // Measure from the first bytes. A burst followed by silence must not
        // wait for another read, and a short response must drain immediately.
        let bytes = match incoming.recv() {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(error)) => {
                let _ = task.join();
                return Err(error);
            }
            Err(_) => Vec::new(),
        };
        let born = Instant::now();
        let mut stream = Self {
            incoming: Some(incoming),
            task: Some(task),
            current: Cursor::default(),
            failure: None,
            cancelled,
            ended: false,
            dry,
            served: None,
            refill: Refill::default(),
            born,
        };
        // Whether it is a station shows in how much comes in the whole time.
        stream.collect(bytes, is_certain.then_some(STARTUP), born + STARTUP);
        Ok(stream)
    }

    /// Whether this came as a file does: all of it, or much faster than it plays.
    pub(crate) fn is_file(&self) -> bool {
        self.ended || self.current.get_ref().len() > SOUND
    }

    /// Take what comes until this much media is here, or until the deadline.
    fn collect(&mut self, mut bytes: Vec<u8>, amount: Option<Duration>, until: Instant) {
        // To look at all of it for every packet of the network would take longer than that.
        let mut looked = 0;
        let mut enough = |bytes: &[u8]| {
            let Some(amount) = amount.filter(|_| bytes.len() >= looked + looked / 16) else {
                return false;
            };
            looked = bytes.len();
            arrival::length(bytes) >= amount
        };
        while let Some(incoming) = &self.incoming
            && bytes.len() <= RESERVE - BLOCK
            && !self.cancelled.load(Ordering::Acquire)
            && !enough(&bytes)
        {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match incoming.recv_timeout(left.min(LOOK)) {
                Ok(Ok(block)) => bytes.extend_from_slice(&block),
                Ok(Err(error)) => {
                    self.failure = Some(error);
                    break;
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => {
                    self.ended = true;
                    break;
                }
            }
        }
        self.current = Cursor::new(bytes);
    }

    /// The next block, and whether it was not here yet. None at the end.
    fn receive(&self) -> Option<(io::Result<Vec<u8>>, bool)> {
        let incoming = self.incoming.as_ref()?;
        match incoming.try_recv() {
            Ok(block) => Some((block, false)),
            Err(TryRecvError::Empty) => incoming.recv().ok().map(|block| (block, true)),
            Err(TryRecvError::Disconnected) => None,
        }
    }

    /// Go on with this block. One that came late is normal, because a server sends no faster
    /// than it plays. Only if the outputs ran dry meanwhile, wait once for more behind it.
    fn go_on(&mut self, block: Vec<u8>, was_late: bool) {
        let dry = *self.dry.lock().unwrap_or_else(|e| e.into_inner());
        let Some(since) = dry.filter(|_| was_late && dry != self.served) else {
            self.current = Cursor::new(block);
            return;
        };
        self.served = dry;
        let since = since.saturating_duration_since(self.born);
        let (amount, until) = self.refill.next(self.born.elapsed(), since);
        self.collect(block, Some(amount), self.born + until);
    }
}

impl Read for Broadcast {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.current.position() as usize == self.current.get_ref().len() {
            if let Some(error) = self.failure.take() {
                return Err(error);
            }
            let Some((block, was_late)) = self.receive() else {
                return Ok(0);
            };
            self.go_on(block?, was_late);
        }
        self.current.read(buf)
    }
}

impl Drop for Broadcast {
    fn drop(&mut self) {
        // Wake a blocked sender before joining. The decoder's worker slot
        // remains in use until any in-flight, timeout-bounded read returns.
        self.incoming.take();
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(body: impl Read + Send + 'static) -> io::Result<Broadcast> {
        Broadcast::open(body, Arc::default(), None, Dry::default(), true)
    }

    /// Sends a block for each length of time, and then nothing for a while.
    struct Paced(std::vec::IntoIter<(u64, Vec<u8>)>);
    impl Read for Paced {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some((wait, block)) = self.0.next() else {
                thread::sleep(Duration::from_millis(1500));
                return Ok(0);
            };
            thread::sleep(Duration::from_millis(wait));
            buf[..block.len()].copy_from_slice(&block);
            Ok(block.len())
        }
    }

    /// A tenth of a second of MP3, more or less.
    fn sound() -> Vec<u8> {
        let mut frame = vec![0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
        frame.repeat(4)
    }

    #[test]
    fn enough_media_starts_at_once_and_a_little_waits() {
        let burst = vec![(0, sound()); 20];
        let begin = Instant::now();
        let stream = open(Paced(burst.into_iter())).unwrap();
        assert!(begin.elapsed() < STARTUP / 2);
        assert!(!stream.is_file());
        // Nothing comes behind the first half of a second.
        let begin = Instant::now();
        let stream = open(Paced(vec![(0, sound()); 5].into_iter())).unwrap();
        assert!(begin.elapsed() >= STARTUP);
        assert_eq!(stream.current.get_ref().len(), 5 * sound().len());
    }

    #[test]
    fn only_outputs_that_ran_dry_wait_for_more_and_only_once() {
        // The first ones start it, 17 finds it dry, and it has enough again with 28. What comes
        // between those is far ahead of the deadline, also on a computer that is busy.
        let blocks: Vec<_> = (0..40)
            .map(|n| match n {
                0..15 => (0, sound()),
                18..29 => (5, sound()),
                17 | 29 => (200, sound()),
                _ => (50, sound()),
            })
            .collect();
        let dry = Dry::default();
        let body = Paced(blocks.into_iter());
        let mut stream = Broadcast::open(body, Arc::default(), None, dry.clone(), true).unwrap();
        let block = sound().len();
        let mut buf = vec![0; BLOCK];
        // Read what is here, and then the first bytes behind it.
        let mut go_on = |stream: &mut Broadcast| {
            while stream.current.position() < stream.current.get_ref().len() as u64 {
                assert_ne!(stream.read(&mut buf).unwrap(), 0);
            }
            stream.read(&mut buf).unwrap()
        };
        // A block that is late is handed over as it is.
        for _ in 0..5 {
            assert!(go_on(&mut stream) <= block);
        }
        *dry.lock().unwrap() = Some(Instant::now());
        assert_ne!(go_on(&mut stream), 0);
        assert!(arrival::length(stream.current.get_ref()) >= STARTUP);
        // The clock runs again a moment after this, so the same wait does not count twice.
        assert_eq!(go_on(&mut stream), block);
        assert_eq!(stream.current.get_ref().len(), block);
    }

    #[test]
    fn sound_that_comes_as_a_file_does_is_one() {
        let open = |body: Box<dyn Read + Send>| {
            Broadcast::open(body, Arc::default(), None, Dry::default(), false).unwrap()
        };
        assert!(open(Box::new(Cursor::new(sound().repeat(30)))).is_file());
        assert!(open(Box::new(io::repeat(0))).is_file());
        let station = Paced(vec![(0, sound()); 30].into_iter());
        assert!(!open(Box::new(station)).is_file());
    }

    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::ConnectionReset.into())
        }
    }

    #[test]
    fn drains_bytes_before_failure_and_preserves_eof() {
        assert!(matches!(open(Broken), Err(e) if e.kind() == io::ErrorKind::ConnectionReset));
        let mut stream = open(b"12345".chain(Broken)).unwrap();
        assert_eq!(stream.read(&mut []).unwrap(), 0);
        let mut data = Vec::new();
        assert_eq!(
            stream.read_to_end(&mut data).unwrap_err().kind(),
            io::ErrorKind::ConnectionReset
        );
        assert_eq!(data, b"12345");
        let payload: Vec<_> = (0..=255).cycle().take(RESERVE + 2 * BLOCK + 31).collect();
        let mut stream = open(Cursor::new(payload.clone())).unwrap();
        data.clear();
        stream.read_to_end(&mut data).unwrap();
        assert_eq!(data, payload);
    }

    #[test]
    fn bounded_even_if_decoder_never_reads() {
        let stream = open(io::repeat(42)).unwrap();
        assert_eq!(stream.current.get_ref().len(), RESERVE);
        drop(stream);
    }
}
