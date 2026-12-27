//! Puts downloads together from what the platform hands over, and checks them.

use super::{Cause, Response};
use std::{collections::HashMap, time::Duration};
use xvp_core::{
    adaptive::{Resource, cmaf::Chunks},
    engine::{Failure, Took},
    order::sort_by_key,
    source::{Body, strong_etag},
};

/// How often to judge a running download.
const JUDGE: Duration = Duration::from_millis(250);
/// The most memory to set aside for what a server only promises.
const PROMISE: u64 = 8 * 1024 * 1024;
/// Less than this is loaded again as fast as the rest of it would be.
const WORTH: usize = 64 * 1024;
/// How many unfinished downloads to keep, one for each track, how large they can be together,
/// and for how long.
const RESTS: usize = 2;
const ROOM: usize = 8 * 1024 * 1024;
const FRESH: Duration = Duration::from_secs(60);

/// What a download should be.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Plan {
    /// The first and the last byte that were asked for. None for all of it.
    pub range: Option<(u64, u64)>,
    /// More bytes than this are a mistake or an attack.
    pub limit: u64,
    /// Only the headers were asked for.
    pub header: bool,
    /// Whether it can consist of nothing.
    pub empty: bool,
    /// The key and the initialization vector that open it.
    pub lock: Option<([u8; 16], [u8; 16])>,
    /// Whether somebody wants to see its movie fragments while it arrives.
    pub pieces: bool,
    /// Whether the service can still be recording it. The wait between two pieces then
    /// says nothing about the network.
    pub growing: bool,
}

/// A complete download.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Done {
    /// The body, decrypted.
    pub bytes: Vec<u8>,
    /// From the request to the last byte, or how long the pieces took.
    pub took: Took,
    /// Where it finally came from.
    pub address: String,
    /// The `Date` header.
    pub date: Option<String>,
}

/// How far a download has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub id: u32,
    pub bytes: u32,
    pub total: Option<u32>,
    pub took: Took,
}

/// The beginning of a download that ended early. A server that has the rest of the very same
/// file need not send this once more.
struct Rest {
    from: Resource,
    version: String,
    bytes: Vec<u8>,
    total: u64,
    /// How long it took.
    spent: Duration,
    /// When it ended.
    since: Duration,
}

impl Rest {
    /// The first and the last byte of what is missing.
    fn missing(&self) -> (u64, u64) {
        let first = self.from.range.map_or(0, |(first, _)| first);
        (first + self.bytes.len() as u64, first + self.total - 1)
    }
}

struct Download {
    plan: Plan,
    /// What it is, if it is worth going on with after it ended early.
    from: Option<Resource>,
    /// What was here before, until the server says that it has the rest.
    rest: Option<Rest>,
    /// How many of its bytes were here before, and how long they took.
    old: usize,
    spent: Duration,
    /// The `ETag`, if it names these very bytes.
    version: Option<String>,
    began: Duration,
    /// How long the server took to answer.
    wait: Duration,
    /// Counts the bytes, once the headers are here.
    body: Option<Body>,
    total: Option<u64>,
    address: String,
    date: Option<String>,
    bytes: Vec<u8>,
    pieces: Pieces,
    /// When it was last judged.
    judged: Duration,
    /// How long bytes were on their way.
    busy: Duration,
    /// When the last ones came.
    seen: Duration,
}

/// Follows the boxes of a segment while it arrives, to find its movie fragments.
#[derive(Default)]
struct Pieces {
    chunks: Chunks,
    /// Where the next box starts.
    next: u64,
    /// Every fragment before this is complete.
    whole: usize,
    /// Its boxes make no sense, or none of this matters.
    unclear: bool,
}

impl Pieces {
    fn follow(&mut self, bytes: &[u8]) {
        while !self.unclear {
            let start = usize::try_from(self.next).ok();
            let Some((start, rest)) = start.and_then(|at| Some((at, bytes.get(at..)?))) else {
                return;
            };
            if self.chunks.boundary() {
                self.whole = start;
            }
            let long = rest.starts_with(&[0, 0, 0, 1]);
            let Some(header) = rest.get(..if long { 16 } else { 8 }) else {
                return;
            };
            match self.chunks.header(header) {
                Ok(size) => self.next += u64::from(size),
                Err(_) => self.unclear = true,
            }
        }
    }

    /// Whether the last fragment ends where the bytes do. Then the next one may not
    /// exist yet.
    fn rests(&self, bytes: &[u8]) -> bool {
        !self.unclear && self.whole > 0 && self.whole == bytes.len()
    }
}

/// Every download of one source that is on its way.
#[derive(Default)]
pub(super) struct Downloads {
    running: HashMap<u32, Download>,
    /// What is here of others that ended early, the oldest first.
    rests: Vec<Rest>,
}

impl Downloads {
    /// Expect a download from now on.
    pub fn begin(&mut self, id: u32, plan: Plan, now: Duration) {
        let pieces = Pieces {
            unclear: !plan.pieces && !plan.growing,
            ..Pieces::default()
        };
        let download = Download {
            plan,
            from: None,
            rest: None,
            old: 0,
            spent: Duration::ZERO,
            version: None,
            began: now,
            wait: Duration::ZERO,
            body: None,
            total: None,
            address: String::new(),
            date: None,
            bytes: Vec::new(),
            pieces,
            judged: now,
            busy: Duration::ZERO,
            seen: now,
        };
        self.running.insert(id, download);
    }

    /// Go on with a download where an earlier one of the same media ended. Returns the bytes to
    /// ask for, unless it is all of them.
    pub fn resume(&mut self, id: u32, from: &Resource, now: Duration) -> Option<(u64, u64)> {
        let download = self.running.get_mut(&id)?;
        download.from = Some(from.clone());
        self.rests
            .retain(|rest| now.saturating_sub(rest.since) < FRESH);
        let at = self.rests.iter().position(|rest| rest.from == *from)?;
        let rest = self.rests.remove(at);
        let missing = rest.missing();
        download.rest = Some(rest);
        Some(missing)
    }

    /// Keep what is here of a download that ended early.
    fn keep(&mut self, download: Download, now: Duration) {
        self.rests.extend(download.rest(now));
        let size = |rests: &[Rest]| rests.iter().map(|rest| rest.bytes.len()).sum::<usize>();
        while self.rests.len() > RESTS || size(&self.rests) > ROOM {
            self.rests.remove(0);
        }
    }

    /// The headers arrived. After an error nothing else of this download counts, and
    /// the platform can give it up.
    pub fn responded(
        &mut self,
        id: u32,
        response: &Response<'_>,
        now: Duration,
    ) -> Result<(), Failure> {
        let Some(download) = self.running.get_mut(&id) else {
            return Ok(());
        };
        download.wait = now.saturating_sub(download.began);
        let result = download.open(response);
        if result.is_err()
            && let Some(download) = self.running.remove(&id)
        {
            // A server that is busy can have the rest later.
            self.keep(download, now);
        }
        result
    }

    /// Some bytes arrived. An error is as final as in [`Downloads::responded`].
    pub fn received(&mut self, id: u32, bytes: &[u8], now: Duration) -> Result<(), Failure> {
        let Some(download) = self.running.get_mut(&id) else {
            return Ok(());
        };
        let result = download.take(bytes, now);
        if result.is_err() {
            self.running.remove(&id);
        }
        result
    }

    /// The last byte arrived. None if nobody waits for it.
    pub fn finished(&mut self, id: u32, now: Duration) -> Option<Result<Done, Failure>> {
        Some(self.running.remove(&id)?.finish(now))
    }

    /// A download ended early. None if nobody waits for it.
    pub fn broke(&mut self, id: u32, cause: Cause, now: Duration) -> Option<Failure> {
        let download = self.running.remove(&id)?;
        self.keep(download, now);
        Some(match cause {
            Cause::Lost => Failure::Lost,
            Cause::Timeout => Failure::Timeout,
            Cause::Refused => Failure::Refused,
        })
    }

    /// Forget a download and all that is here of it.
    pub fn forget(&mut self, id: u32) {
        self.running.remove(&id);
    }

    /// Nobody waits for a download any longer. True if it was on its way.
    pub fn cancel(&mut self, id: u32, now: Duration) -> bool {
        let download = self.running.remove(&id);
        let found = download.is_some();
        if let Some(download) = download {
            self.keep(download, now);
        }
        found
    }

    /// When somebody asked for a download.
    pub fn asked(&self, id: u32) -> Option<Duration> {
        self.running.get(&id).map(|download| download.began)
    }

    /// How large it is, if the server says so.
    pub fn total(&self, id: u32) -> Option<u64> {
        self.running.get(&id)?.total
    }

    /// How many bytes are arriving, as far as the servers tell. None if none are.
    pub fn coming(&self) -> Option<u64> {
        let answered = self.running.values().filter(|one| one.body.is_some());
        let rest = |one: &Download| {
            let total = one.total.unwrap_or_default();
            total.saturating_sub(one.bytes.len() as u64)
        };
        answered
            .map(rest)
            .reduce(|all, one| all.saturating_add(one))
    }

    /// Everything that is on its way.
    pub fn running(&self) -> impl Iterator<Item = u32> {
        self.running.keys().copied()
    }

    /// The complete movie fragments at the beginning of a segment that still arrives.
    pub fn pieces(&self, id: u32) -> &[u8] {
        let download = self.running.get(&id);
        download.map_or(&[], |download| &download.bytes[..download.pieces.whole])
    }

    /// The movie fragment that is arriving, behind the complete ones, and where it ends. None
    /// before its list of samples is here, and once all of it is.
    pub fn open(&self, id: u32) -> Option<(&[u8], usize)> {
        let Download { bytes, pieces, .. } = self.running.get(&id)?;
        let end = usize::try_from(pieces.next).ok()?;
        let open = !pieces.unclear && pieces.chunks.boundary() && end > bytes.len();
        open.then(|| (&bytes[pieces.whole..], end))
    }

    /// All that is here of a download.
    pub fn bytes(&self, id: u32) -> &[u8] {
        let download = self.running.get(&id);
        download.map_or(&[], |download| &download.bytes)
    }

    /// How far each download has come that was not judged for a while.
    pub fn reports(&mut self, now: Duration) -> Vec<Report> {
        let mut reports = Vec::new();
        for (&id, download) in &mut self.running {
            if download.due().is_some_and(|at| at <= now) {
                download.judged = now;
                reports.push(Report {
                    id,
                    bytes: size(download.bytes.len() as u64),
                    total: download.total.map(size),
                    took: Took {
                        all: download.spent + now.saturating_sub(download.began),
                        wait: download.wait,
                    },
                });
            }
        }
        sort_by_key(&mut reports, |report| report.id.into());
        reports
    }

    /// When to ask for reports again. A server that falls silent in the middle sends
    /// nothing that could remind of it.
    pub fn due(&self) -> Option<Duration> {
        self.running.values().filter_map(Download::due).min()
    }
}

fn size(bytes: u64) -> u32 {
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

impl Download {
    fn open(&mut self, response: &Response<'_>) -> Result<(), Failure> {
        let status = response.status;
        let version = response.version.and_then(strong_etag);
        // One that sends all of it again is right as well.
        if let Some(rest) = self.rest.take_if(|_| matches!(status, 200 | 206 | 416))
            && (status != 200 || self.plan.range.is_some())
        {
            return self.go_on(rest, version, response);
        }
        let good = if self.plan.range.is_some() { 206 } else { 200 };
        if status != good {
            return Err(match response.wait {
                Some(wait) => Failure::Busy { status, wait },
                None => Failure::Status(status),
            });
        }
        response.address.clone_into(&mut self.address);
        self.date = response.date.map(str::to_owned);
        self.version = version.map(str::to_owned);
        if self.plan.header {
            return Ok(());
        }
        let (first, limit) = match self.plan.range {
            Some((first, last)) => (Some(first), last.saturating_sub(first).saturating_add(1)),
            None => (None, self.plan.limit),
        };
        if limit > self.plan.limit {
            return Err(Failure::Damaged);
        }
        let length = response.length.map(|length| length.to_string());
        let body = Body::resource(limit, first, response.range, length.as_deref());
        self.body = Some(body.map_err(|_| Failure::Damaged)?);
        self.total = response.length.or(first.map(|_| limit));
        let promise = self.total.unwrap_or_default().min(PROMISE);
        self.bytes.reserve_exact(promise as usize);
        Ok(())
    }

    /// The server has the rest of what was here before, if it is still the same file.
    fn go_on(
        &mut self,
        rest: Rest,
        version: Option<&str>,
        response: &Response<'_>,
    ) -> Result<(), Failure> {
        let (first, last) = rest.missing();
        let same = response.status == 206 && version == Some(&rest.version[..]);
        if !same || response.range.is_none() {
            return Err(Failure::Lost);
        }
        let length = response.length.map(|length| length.to_string());
        let missing = last - first + 1;
        let body = Body::resource(missing, Some(first), response.range, length.as_deref());
        self.body = Some(body.map_err(|_| Failure::Lost)?);
        response.address.clone_into(&mut self.address);
        self.date = response.date.map(str::to_owned);
        self.total = Some(rest.total);
        self.version = Some(rest.version);
        (self.old, self.spent) = (rest.bytes.len(), rest.spent);
        self.bytes = rest.bytes;
        self.bytes.reserve_exact(missing.min(PROMISE) as usize);
        self.pieces.follow(&self.bytes);
        Ok(())
    }

    /// What is worth keeping of it when it ends early.
    fn rest(self, now: Duration) -> Option<Rest> {
        if self.rest.is_some() {
            return self.rest;
        }
        let total = self.total?;
        let here = self.bytes.len();
        // The time until the last byte, because after that it may have waited in vain.
        let spent = self.spent + self.seen.saturating_sub(self.began);
        // If nothing came of the rest, its server may not have it.
        (here >= WORTH && here > self.old && (here as u64) < total).then_some(Rest {
            from: self.from?,
            version: self.version?,
            bytes: self.bytes,
            total,
            spent,
            since: now,
        })
    }

    fn take(&mut self, bytes: &[u8], now: Duration) -> Result<(), Failure> {
        if self.plan.header || bytes.is_empty() {
            return Ok(());
        }
        let body = self.body.as_mut().ok_or(Failure::Damaged)?;
        body.accept(bytes.len() as u64)
            .map_err(|_| Failure::Damaged)?;
        // Before the first piece, and after one that is complete, the server waits for
        // the encoder.
        let waited = self.bytes.is_empty() || self.pieces.rests(&self.bytes);
        if !waited {
            self.busy += now.saturating_sub(self.seen);
        }
        self.seen = now;
        self.bytes.extend_from_slice(bytes);
        self.pieces.follow(&self.bytes);
        Ok(())
    }

    fn finish(mut self, now: Duration) -> Result<Done, Failure> {
        if !self.plan.header {
            let body = self.body.ok_or(Failure::Lost)?;
            body.finish().map_err(|_| Failure::Lost)?;
            let short = self
                .total
                .is_some_and(|total| total > self.bytes.len() as u64);
            if short || (self.bytes.is_empty() && !self.plan.empty) {
                return Err(Failure::Lost);
            }
        }
        let mut took = Took {
            all: self.spent + now.saturating_sub(self.began),
            wait: self.wait,
        };
        if self.plan.growing && !self.pieces.unclear {
            // A server that gives up in the middle of a piece ends its answer like any
            // other.
            if !self.pieces.rests(&self.bytes) {
                return Err(Failure::Lost);
            }
            took = Took {
                all: self.busy.max(Duration::from_millis(1)),
                wait: Duration::ZERO,
            };
        }
        if let Some((key, iv)) = self.plan.lock {
            xvp_cipher::open(&mut self.bytes, key, iv).ok_or(Failure::Damaged)?;
        }
        self.bytes.shrink_to_fit();
        Ok(Done {
            bytes: self.bytes,
            took,
            address: self.address,
            date: self.date,
        })
    }

    /// When to judge it.
    fn due(&self) -> Option<Duration> {
        let here = self.bytes.len() as u64;
        let part = self.total.is_none_or(|total| here < total);
        (part && here > 0).then_some(self.judged + JUDGE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::Aes128;
    use cbc::{
        Encryptor,
        cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7},
    };

    const ID: u32 = 7;

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    fn plan() -> Plan {
        Plan {
            limit: 1000,
            ..Plan::default()
        }
    }

    fn answer(status: u16) -> Response<'static> {
        Response {
            status,
            address: "https://example.com/final",
            ..Response::default()
        }
    }

    /// Everything that happens to one download, with a chunk every 100 milliseconds.
    fn load(plan: Plan, response: &Response<'_>, chunks: &[&[u8]]) -> Result<Done, Failure> {
        let mut downloads = Downloads::default();
        downloads.begin(ID, plan, ms(1000));
        downloads.responded(ID, response, ms(1050))?;
        let mut now = ms(1000);
        for chunk in chunks {
            now += ms(100);
            downloads.received(ID, chunk, now)?;
        }
        let done = downloads.finished(ID, now).unwrap();
        assert_eq!(downloads.running().count(), 0);
        done
    }

    fn part(name: &[u8; 4], size: u32) -> Vec<u8> {
        let mut bytes = size.to_be_bytes().to_vec();
        bytes.extend(name);
        bytes.resize(size as usize, 0);
        bytes
    }

    fn piece() -> Vec<u8> {
        [part(b"moof", 40), part(b"mdat", 60)].concat()
    }

    #[test]
    fn a_body_is_put_together_from_its_chunks() {
        let done = load(plan(), &answer(200), &[b"abc", b"", b"def"]).unwrap();
        assert_eq!(done.bytes, b"abcdef");
        let (all, wait) = (ms(300), ms(50));
        assert_eq!(done.took, Took { all, wait });
        assert_eq!(done.address, "https://example.com/final");
    }

    #[test]
    fn a_body_can_be_longer_than_the_server_said() {
        // It said how long the packed one is.
        let mut downloads = Downloads::default();
        downloads.begin(ID, plan(), ms(0));
        let length = Response {
            length: Some(4),
            ..answer(200)
        };
        downloads.responded(ID, &length, ms(0)).unwrap();
        assert_eq!(downloads.coming(), Some(4));
        downloads.received(ID, b"abcdef", ms(10)).unwrap();
        assert_eq!(downloads.coming(), Some(0));
    }

    #[test]
    fn a_part_has_to_be_the_one_that_was_asked_for() {
        let plan = Plan {
            range: Some((10, 13)),
            ..plan()
        };
        let answer = |status, range, length| Response {
            range,
            length,
            ..answer(status)
        };
        let good = answer(206, Some("bytes 10-13/50"), Some(4));
        assert_eq!(load(plan, &good, &[b"ab", b"cd"]).unwrap().bytes, b"abcd");
        assert!(load(plan, &answer(206, None, None), &[b"abcd"]).is_ok());
        for bad in [
            answer(206, Some("bytes 0-3/50"), Some(4)),
            answer(206, Some("nonsense"), None),
            answer(206, None, Some(5)),
        ] {
            assert_eq!(load(plan, &bad, &[b"abcd"]), Err(Failure::Damaged));
        }
        let whole = answer(200, None, Some(50));
        assert_eq!(load(plan, &whole, &[]), Err(Failure::Status(200)));
        assert_eq!(load(plan, &good, &[b"abc"]), Err(Failure::Lost));
        assert_eq!(load(plan, &good, &[b"abcde"]), Err(Failure::Damaged));
        let endless = Plan {
            range: Some((0, u64::MAX)),
            ..plan
        };
        assert_eq!(load(endless, &good, &[]), Err(Failure::Damaged));
        let backwards = Plan {
            range: Some((9, 3)),
            ..plan
        };
        assert!(load(backwards, &good, &[b"abcd"]).is_err());
    }

    #[test]
    fn more_than_the_limit_is_never_kept() {
        let long = Response {
            length: Some(1001),
            ..answer(200)
        };
        assert_eq!(load(plan(), &long, &[]), Err(Failure::Damaged));
        let half = [0; 600];
        assert_eq!(
            load(plan(), &answer(200), &[&half, &half]),
            Err(Failure::Damaged)
        );
        // A list can ask for a part of any size.
        let part = Plan {
            range: Some((0, 1000)),
            ..plan()
        };
        assert_eq!(load(part, &answer(206), &[]), Err(Failure::Damaged));
        // Nothing is set aside for a size that nobody can have.
        let vast = Response {
            length: Some(u64::MAX),
            ..answer(200)
        };
        assert_eq!(load(plan(), &vast, &[]), Err(Failure::Damaged));
    }

    #[test]
    fn a_server_that_asks_for_a_pause_gets_it() {
        let wait = Some(Duration::from_secs(3));
        let busy = Response {
            wait,
            ..answer(503)
        };
        let failure = Failure::Busy {
            status: 503,
            wait: Duration::from_secs(3),
        };
        assert_eq!(load(plan(), &busy, &[]), Err(failure));
        assert_eq!(load(plan(), &answer(503), &[]), Err(Failure::Status(503)));
        // A good answer can carry the header as well.
        let good = Response {
            wait,
            ..answer(200)
        };
        assert!(load(plan(), &good, &[b"a"]).is_ok());
    }

    #[test]
    fn nothing_is_an_answer_only_for_text() {
        assert_eq!(load(plan(), &answer(200), &[]), Err(Failure::Lost));
        let text = Plan {
            empty: true,
            ..plan()
        };
        assert_eq!(load(text, &answer(200), &[]).unwrap().bytes, b"");
        let short = Response {
            length: Some(5),
            ..answer(200)
        };
        assert_eq!(load(text, &short, &[b"abc"]), Err(Failure::Lost));
    }

    #[test]
    fn a_clock_can_be_in_the_headers() {
        let header = Plan {
            header: true,
            ..plan()
        };
        let dated = Response {
            date: Some("Thu, 24 Dec 2026 04:00:00 GMT"),
            length: Some(1 << 40),
            ..answer(200)
        };
        let done = load(header, &dated, &[]).unwrap();
        assert_eq!(done.date.as_deref(), dated.date);
    }

    #[test]
    fn an_encrypted_body_opens_with_its_key_only() {
        let (key, iv) = ([7; 16], [9; 16]);
        for size in [0, 1, 15, 16, 17, 300] {
            let plain: Vec<u8> = (0..size).map(|n| n as u8).collect();
            let mut locked = plain.clone();
            locked.resize(size + 16, 0);
            let closer = Encryptor::<Aes128>::new(&key.into(), &iv.into());
            let count = closer.encrypt_padded::<Pkcs7>(&mut locked, size);
            let count = count.unwrap().len();
            locked.truncate(count);
            let with = |lock| Plan {
                lock: Some(lock),
                ..plan()
            };
            let open = |lock, body: &[u8]| load(with(lock), &answer(200), &[body]);
            assert_eq!(open((key, iv), &locked).unwrap().bytes, plain);
            // Half a block is missing.
            let cut = &locked[..locked.len() - 8];
            assert_eq!(open((key, iv), cut), Err(Failure::Damaged));
            // Padding is all that a wrong key can violate, and here it does.
            assert_eq!(open(([8; 16], iv), &locked), Err(Failure::Damaged));
        }
    }

    #[test]
    fn a_download_is_judged_even_if_its_server_falls_silent() {
        let mut downloads = Downloads::default();
        downloads.begin(ID, plan(), ms(0));
        let response = Response {
            length: Some(100),
            ..answer(200)
        };
        downloads.responded(ID, &response, ms(20)).unwrap();
        assert_eq!(downloads.due(), None);
        downloads.received(ID, &[0; 40], ms(100)).unwrap();
        assert_eq!(downloads.due(), Some(ms(250)));
        assert_eq!(downloads.reports(ms(249)), []);
        let report = |all| Report {
            id: ID,
            bytes: 40,
            total: Some(100),
            took: Took { all, wait: ms(20) },
        };
        assert_eq!(downloads.reports(ms(260)), [report(ms(260))]);
        assert_eq!(downloads.reports(ms(400)), []);
        assert_eq!(downloads.reports(ms(900)), [report(ms(900))]);
        downloads.received(ID, &[0; 60], ms(1000)).unwrap();
        assert_eq!(downloads.due(), None);
    }

    #[test]
    fn a_growing_segment_counts_only_the_time_of_its_pieces() {
        let growing = Plan {
            pieces: true,
            growing: true,
            ..plan()
        };
        let mut downloads = Downloads::default();
        downloads.begin(ID, growing, ms(0));
        downloads.responded(ID, &answer(200), ms(0)).unwrap();
        let piece = piece();
        for (now, end) in [(1000, 1010), (2000, 2030)] {
            downloads.received(ID, &piece[..50], ms(now)).unwrap();
            let before = downloads.pieces(ID).len();
            assert_eq!(before % piece.len(), 0);
            downloads.received(ID, &piece[50..], ms(end)).unwrap();
            assert_eq!(downloads.pieces(ID).len(), before + piece.len());
        }
        let done = downloads.finished(ID, ms(3000)).unwrap().unwrap();
        assert_eq!((done.took.all, done.bytes.len()), (ms(40), 200));
    }

    #[test]
    fn the_piece_that_arrives_is_open_from_its_list_to_its_end() {
        let pieces = Plan {
            pieces: true,
            ..plan()
        };
        let mut downloads = Downloads::default();
        downloads.begin(ID, pieces, ms(0));
        downloads.responded(ID, &answer(200), ms(0)).unwrap();
        let two = [piece(), piece()].concat();
        let mut open = Vec::new();
        for (at, byte) in two.iter().enumerate() {
            downloads.received(ID, &[*byte], ms(at as u64)).unwrap();
            assert_eq!(downloads.bytes(ID), &two[..=at]);
            open.push(downloads.open(ID).map(|(begun, end)| (begun.len(), end)));
        }
        // Its media begins behind the 40 bytes of the list and the 8 of its own header.
        for (at, open) in open.iter().enumerate() {
            let (whole, here) = ((at + 1) / 100 * 100, (at + 1) % 100);
            let expected = (here >= 48).then_some((here, whole + 100));
            assert_eq!(*open, expected, "{at}");
        }
        // Nobody asks for pieces of this one.
        let mut downloads = Downloads::default();
        downloads.begin(ID, plan(), ms(0));
        downloads.responded(ID, &answer(200), ms(0)).unwrap();
        downloads.received(ID, &two[..70], ms(1)).unwrap();
        assert_eq!(downloads.open(ID), None);
        assert_eq!(downloads.open(ID + 1), None);
    }

    #[test]
    fn a_growing_segment_that_ends_inside_a_piece_is_lost() {
        let growing = Plan {
            pieces: true,
            growing: true,
            ..plan()
        };
        let piece = piece();
        let cut = load(growing, &answer(200), &[&piece, &piece[..70]]);
        assert_eq!(cut, Err(Failure::Lost));
        // Without pieces it is timed like any other.
        let whole = load(growing, &answer(200), &[b"<!doctype html>", b"abc"]);
        assert_eq!(whole.unwrap().took.all, ms(200));
    }

    #[test]
    fn boxes_that_lie_about_their_size_are_no_pieces() {
        let pieces = Plan {
            pieces: true,
            ..plan()
        };
        for size in [0_u32, 1, 7, u32::MAX] {
            let mut downloads = Downloads::default();
            downloads.begin(ID, pieces, ms(0));
            downloads.responded(ID, &answer(200), ms(0)).unwrap();
            let mut bytes = piece();
            bytes[..4].copy_from_slice(&size.to_be_bytes());
            downloads.received(ID, &bytes, ms(1)).unwrap();
            assert_eq!(downloads.pieces(ID), []);
        }
    }

    fn file(name: &str) -> Resource {
        Resource {
            path: name.into(),
            range: None,
        }
    }

    /// Ask for a file, and lose the connection after the first bytes of it.
    fn lose(downloads: &mut Downloads, name: &str, here: usize, total: u64) {
        let large = Plan {
            limit: total,
            ..Plan::default()
        };
        let whole = Response {
            length: Some(total),
            version: Some("\"1\""),
            ..answer(200)
        };
        downloads.begin(ID, large, ms(0));
        assert_eq!(downloads.resume(ID, &file(name), ms(0)), None);
        downloads.responded(ID, &whole, ms(0)).unwrap();
        downloads.received(ID, &vec![1; here], ms(10)).unwrap();
        let lost = downloads.broke(ID, Cause::Lost, ms(10));
        assert_eq!(lost, Some(Failure::Lost));
    }

    #[test]
    fn only_a_few_beginnings_are_kept() {
        let kept = |here: usize, names: &[&str]| {
            let total = here as u64 + 100;
            let mut downloads = Downloads::default();
            for name in names {
                lose(&mut downloads, name, here, total);
            }
            downloads.begin(ID, plan(), ms(20));
            let mut found = Vec::new();
            for name in names {
                let missing = downloads.resume(ID, &file(name), ms(20));
                assert!(missing.is_none_or(|part| part == (here as u64, total - 1)));
                found.push(missing.is_some());
            }
            found
        };
        assert_eq!(kept(WORTH, &["a", "b", "c"]), [false, true, true]);
        // Two of these are too large together.
        assert_eq!(kept(ROOM / 2 + 1, &["a", "b"]), [false, true]);
    }

    #[test]
    fn a_busy_server_can_send_the_rest_later() {
        let mut downloads = Downloads::default();
        let total = WORTH as u64 + 3;
        lose(&mut downloads, "a", WORTH, total);
        let missing = Some((WORTH as u64, total - 1));
        let large = Plan {
            limit: total,
            ..Plan::default()
        };
        downloads.begin(ID, large, ms(20));
        assert_eq!(downloads.resume(ID, &file("a"), ms(20)), missing);
        let busy = downloads.responded(ID, &answer(503), ms(30));
        assert_eq!(busy, Err(Failure::Status(503)));

        downloads.begin(ID, large, ms(40));
        assert_eq!(downloads.resume(ID, &file("a"), ms(40)), missing);
        let range = format!("bytes {WORTH}-{}/{total}", total - 1);
        let rest = Response {
            range: Some(&range),
            length: Some(3),
            version: Some("\"1\""),
            ..answer(206)
        };
        downloads.responded(ID, &rest, ms(50)).unwrap();
        downloads.received(ID, &[2; 3], ms(60)).unwrap();
        let done = downloads.finished(ID, ms(60)).unwrap().unwrap();
        assert_eq!(done.bytes, [vec![1; WORTH], vec![2; 3]].concat());
    }

    #[test]
    fn what_nobody_waits_for_is_ignored() {
        let mut downloads = Downloads::default();
        assert_eq!(downloads.responded(1, &answer(500), ms(0)), Ok(()));
        assert_eq!(downloads.received(1, b"abc", ms(0)), Ok(()));
        assert_eq!(downloads.finished(1, ms(0)), None);
        assert_eq!(downloads.broke(1, Cause::Lost, ms(0)), None);
        downloads.begin(2, plan(), ms(0));
        // A platform that forgets the headers gets no memory for it.
        assert_eq!(downloads.received(2, b"abc", ms(0)), Err(Failure::Damaged));
        downloads.begin(3, plan(), ms(0));
        assert_eq!(
            downloads.broke(3, Cause::Timeout, ms(0)),
            Some(Failure::Timeout)
        );
        downloads.begin(4, plan(), ms(0));
        assert!(downloads.cancel(4, ms(0)) && !downloads.cancel(4, ms(0)));
    }
}
