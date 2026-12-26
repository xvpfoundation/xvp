//! At most one outstanding transfer per video timeline. Keep all demux state
//! on the decoder thread. Only owned URLs and resource descriptions cross over.
use super::{Client, INVALID, NETWORK, Resource, Result, Url};
use std::{
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread::{self, JoinHandle},
    time::Instant,
};

pub(super) struct Request {
    pub base: Url,
    pub init: Option<Resource>,
    pub media: Resource,
    pub chunked: bool,
}
pub(super) struct Transfer {
    pub init: Vec<u8>,
    pub media: Vec<u8>,
    pub stream: Option<super::chunks::Pending>,
    pub elapsed_ms: f64,
}

impl Request {
    pub fn fetch(self, client: &Client) -> Result<Transfer> {
        let init = if let Some(init) = self.init {
            let bytes = client.resource(&self.base, &init, 4 * 1024 * 1024)?;
            if bytes.is_empty() {
                return Err(NETWORK);
            }
            bytes
        } else {
            Vec::new()
        };
        let started = Instant::now();
        let mut stream = None;
        let media = if self.chunked && self.media.range.is_none() && client.mirror.is_none() {
            let body = super::chunks::Pending::start(client, self.base, self.media.path)?;
            let first = body.next(client)?.ok_or(NETWORK)?;
            stream = Some(body);
            first
        } else {
            client.resource(&self.base, &self.media, xvp_core::source::DOWNLOAD_LIMIT)?
        };
        if media.is_empty() {
            return Err(NETWORK);
        }
        Ok(Transfer {
            init,
            media,
            stream,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.,
        })
    }
}

pub(super) struct Prefetch {
    jobs: Option<SyncSender<Request>>,
    result: Receiver<Result<Transfer>>,
    worker: Option<JoinHandle<()>>,
    pending: bool,
}
impl Prefetch {
    pub fn start(client: Client) -> Option<Self> {
        let (jobs, inbox) = sync_channel::<Request>(1);
        let (sender, result) = sync_channel(1);
        let worker = thread::Builder::new()
            .name("xvp.fragment".into())
            .spawn(move || {
                while let Ok(job) = inbox.recv() {
                    if sender.send(job.fetch(&client)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            jobs: Some(jobs),
            result,
            worker: Some(worker),
            pending: false,
        })
    }
    pub fn submit(&mut self, job: Request) {
        debug_assert!(!self.pending);
        self.pending = self
            .jobs
            .as_ref()
            .is_some_and(|tx| tx.try_send(job).is_ok());
    }
    pub fn take(&mut self) -> Option<Result<Transfer>> {
        std::mem::take(&mut self.pending).then(|| self.result.recv().unwrap_or(Err(INVALID)))
    }
}
impl Drop for Prefetch {
    fn drop(&mut self) {
        self.jobs.take();
        // A single outstanding request always fits in the response channel.
        // Shutdown must include the in-flight HTTP operation in the worker slot.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
