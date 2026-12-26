//! An incomplete live SegmentTemplate can contain several CMAF movie
//! fragments. Read exactly to each validated mdat boundary, leaving even
//! a partial header of the following fragment in the HTTP response.
use super::{Client, INVALID, NETWORK, Result, Url, header};
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use xvp_core::{adaptive::cmaf::Chunks, source};

// One active response per track. A rendezvous holds at most one future
// fragment on the producer. Socket shutdown is scoped to this request,
// including when the decoder drops a blocked response on a seek or close.
pub(super) struct Pending {
    retired: Arc<AtomicBool>,
    agent: ureq::Agent,
    result: Option<std::sync::mpsc::Receiver<Result<Option<Vec<u8>>>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Pending {
    pub fn start(client: &Client, base: Url, path: String) -> Result<Self> {
        let agent: ureq::Agent = client.agent.config().clone().into();
        let retired = Arc::new(AtomicBool::new(false));
        let stop = retired.clone();
        let mut job = client.clone();
        job.agent = agent.clone();
        let (sender, result) = std::sync::mpsc::sync_channel(0);
        let thread = std::thread::Builder::new()
            .name("xvp.cmaf".into())
            .spawn(move || {
                let mut body = match Stream::open(&job, &base, &path) {
                    Ok(reader) => reader,
                    Err(code) => {
                        let _ = sender.send(Err(code));
                        return;
                    }
                };
                let mut sent = false;
                loop {
                    let item = body.next(&job.cancelled);
                    // Before the first fragment, selection can still switch to
                    // another level. Later failures must interrupt the sibling.
                    if sent
                        && !stop.load(Ordering::Acquire)
                        && let Err(code) = item
                    {
                        job.chunk_failure.store(code, Ordering::Release);
                    }
                    let more = matches!(item, Ok(Some(_)));
                    if sender.send(item).is_err() || !more {
                        return;
                    }
                    sent = true;
                }
            })
            .map_err(|_| NETWORK)?;
        Ok(Self {
            retired,
            agent,
            result: Some(result),
            thread: Some(thread),
        })
    }

    pub fn next(&self, client: &Client) -> Result<Option<Vec<u8>>> {
        let result = self.result.as_ref().ok_or(INVALID)?;
        loop {
            if client.cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            let failure = client.chunk_failure.load(Ordering::Acquire);
            if failure != 0 {
                return Err(failure);
            }
            match result.recv_timeout(std::time::Duration::from_millis(50)) {
                Ok(item) => return item,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(NETWORK),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.retired.store(true, Ordering::Release);
        self.result.take();
        self.agent.clone().shutdown();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Stream {
    reader: Box<dyn Read + Send>,
    layout: Chunks,
    budget: source::Body,
}

impl Stream {
    pub fn open(client: &Client, base: &Url, path: &str) -> Result<Self> {
        let link = base.join(path).map_err(|_| INVALID)?;
        if base.scheme() == "https" && link.scheme() != "https" {
            return Err(INVALID);
        }
        let response = client.get(&link, None)?;
        if response.status() != 200 || response.headers().contains_key("content-range") {
            return Err(INVALID);
        }
        let budget =
            source::Body::bounded(source::DOWNLOAD_LIMIT, header(&response, "content-length"))
                .map_err(|_| INVALID)?;
        Ok(Self {
            reader: Box::new(response.into_body().into_reader()),
            layout: Chunks::default(),
            budget,
        })
    }

    fn fill(&mut self, mut dst: &mut [u8], cancelled: &AtomicBool) -> Result<bool> {
        let mut started = false;
        while !dst.is_empty() {
            if cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            let n = self.reader.read(dst).map_err(|_| NETWORK)?;
            if n == 0 {
                return if started { Err(NETWORK) } else { Ok(false) };
            }
            dst = &mut dst[n..];
            started = true;
        }
        Ok(true)
    }

    pub fn next(&mut self, cancelled: &AtomicBool) -> Result<Option<Vec<u8>>> {
        let mut fragment = Vec::new();
        loop {
            let mut header = [0; 16];
            if !self.fill(&mut header[..8], cancelled)? {
                return if fragment.is_empty() && self.layout.boundary() {
                    self.budget.finish().map_err(|_| NETWORK)?;
                    Ok(None)
                } else {
                    Err(NETWORK)
                };
            }
            let len = if header[..4] == 1u32.to_be_bytes() {
                if !self.fill(&mut header[8..], cancelled)? {
                    return Err(NETWORK);
                }
                16
            } else {
                8
            };
            let size = self.layout.header(&header[..len]).map_err(|_| INVALID)?;
            self.budget.accept(u64::from(size)).map_err(|_| INVALID)?;
            let end = fragment.len() + size as usize;
            fragment.extend_from_slice(&header[..len]);
            let payload = fragment.len();
            fragment.resize(end, 0);
            if !self.fill(&mut fragment[payload..], cancelled)? {
                return Err(NETWORK);
            }
            if self.layout.boundary() {
                return Ok(Some(fragment));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const PAIR: &[u8] = b"\0\0\0\x09moofX\0\0\0\x0amdatYZ";
    // Exercise partial network reads on every field. The next header must
    // never be consumed while returning the previous pair.
    struct Short(Cursor<Vec<u8>>);
    impl Read for Short {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            let count = bytes.len().min(2);
            self.0.read(&mut bytes[..count])
        }
    }

    fn input(bytes: &[u8]) -> Stream {
        Stream {
            reader: Box::new(Short(Cursor::new(bytes.to_vec()))),
            layout: Chunks::default(),
            budget: source::Body::bounded(1024, None).unwrap(),
        }
    }

    #[test]
    fn only_a_complete_fragment_is_published_before_a_short_next_header() {
        let cancelled = AtomicBool::new(false);
        for size in 0..=PAIR.len() {
            let mut reader = input(&[PAIR, &PAIR[..size]].concat());
            assert_eq!(reader.next(&cancelled).unwrap().as_deref(), Some(PAIR));
            if size == PAIR.len() {
                assert_eq!(reader.next(&cancelled).unwrap().as_deref(), Some(PAIR));
            } else if size > 0 {
                assert_eq!(reader.next(&cancelled), Err(NETWORK));
                continue;
            }
            assert_eq!(reader.next(&cancelled), Ok(None));
        }
    }

    #[test]
    fn stop_before_reading_a_cancelled_invalid_or_oversize_payload() {
        let cancelled = AtomicBool::new(true);
        assert_eq!(input(PAIR).next(&cancelled), Err(-5));
        cancelled.store(false, Ordering::Release);
        assert_eq!(input(&[]).next(&cancelled), Err(NETWORK));
        assert_eq!(input(b"\0\0\0\x09mdatX").next(&cancelled), Err(INVALID));
        assert_eq!(input(b"\0\0\0\x01moof\0").next(&cancelled), Err(NETWORK));
        let mut reader = input(&[PAIR, PAIR].concat());
        reader.budget = source::Body::bounded(PAIR.len() as u64, None).unwrap();
        assert_eq!(reader.next(&cancelled).unwrap().as_deref(), Some(PAIR));
        assert_eq!(reader.next(&cancelled), Err(INVALID));
    }
}
