//! Rust owns every file descriptor and HTTP request. No URL or path reaches FFmpeg.
mod chunks;
mod mirror;
#[cfg(test)]
mod renewal_tests;
mod schedule;
mod segments;
mod transfer;
use super::preparation::{Preparation, Purpose};
pub(super) use schedule::Dash;
use segments::Segments;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Cursor, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use ureq::{Agent, Body, ResponseExt, http::Response};
use url::Url;
use xvp_core::{
    adaptive::Resource,
    playlist::{Flow, MAX_BYTES, Playlist, Protocol},
    recovery::request_delay,
    source,
    time::Time,
    transmux::arrival,
};

pub(super) type Result<T> = std::result::Result<T, i32>;
const INVALID: i32 = -1;
use crate::NETWORK;

pub(super) enum Media {
    Native(Url),
    Playlist(std::ffi::CString),
    Dash(Box<Dash>),
    Single(Box<Input>),
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AudioMix {
    left: Vec<f64>,
    right: Vec<f64>,
    level: Option<[f64; 2]>,
    dialogue_db: f64,
    compression: Option<[f64; 3]>,
}

impl AudioMix {
    pub fn processor(&self) -> Option<xvp_core::mix::StereoProcessor> {
        xvp_core::mix::StereoProcessor::new(
            &self.left,
            &self.right,
            self.level,
            self.dialogue_db,
            self.compression,
        )
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum FieldMode {
    InterpolateTop,
    InterpolateBottom,
    FilmTop,
    FilmBottom,
}

impl FieldMode {
    pub fn is_film(self) -> bool {
        matches!(self, Self::FilmTop | Self::FilmBottom)
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Options {
    pub headers: BTreeMap<String, String>,
    pub renew_bearer: bool,
    #[serde(skip)]
    pub renewal: Option<Arc<super::renewal::Renewal>>,
    #[serde(skip)]
    pub preparation: Option<Arc<Preparation>>,
    pub mode: Mode,
    pub replay_bytes: usize,
    #[serde(skip)]
    pub replay: Option<super::ReplayWindow>,
    pub icy_metadata: bool,
    pub alternate_sources: bool,
    pub adaptive_mirror_origin: Option<String>,
    pub request_timeout_ms: Option<u32>,
    pub video_bitrate: u64,
    pub dash_seek: bool,
    pub dash_events: bool,
    #[serde(rename = "toneMapToSDR")]
    pub tone_map_to_sdr: bool,
    pub field_processing: Option<FieldMode>,
    pub dash_join_delay: Option<f64>,
    pub audio_language: String,
    pub maximum_bitrate: u64,
    pub video_track: Option<i32>,
    pub audio_track: Option<i32>,
    pub external_audio: Option<String>,
    pub picture: Option<crate::picture::Adjustments>,
    pub audio_delay: f64,
    pub allows_extended_audio_delay: bool,
    pub pitch_semitones: f64,
    pub equalizer: Option<crate::equalizer::Gains>,
    pub audio_mix: Option<AudioMix>,
    pub silent_lead: Option<[f64; 2]>,
    pub direct_file: bool,
    #[serde(skip)]
    pub bands: Arc<crate::equalizer::Settings>,
    #[serde(skip)]
    pub sync: Arc<crate::timing::AudioDelay>,
    pub subtitle_track: Option<i32>,
    pub second_subtitle: Option<i32>,
    pub second_delay: f64,
    pub broadcast_captions: bool,
    pub hardware: bool,
    pub surround: bool,
    pub inspect: bool,
    pub playlist_only: bool,
    #[serde(skip)]
    pub document: Option<Arc<str>>,
    #[serde(skip)]
    pub delay: Arc<std::sync::atomic::AtomicI64>,
    #[serde(skip)]
    pub dry: crate::broadcast::Dry,
}

impl Options {
    // Keep in sync with XVPOptions.requiresReader. A channel can resolve to
    // HLS after the initial URL check, including during metadata inspection.
    // AVPlayer can apply maximum_bitrate, but not a specific DASH rendition.
    pub(super) fn requires_reader(&self) -> bool {
        self.mode != Mode::Automatic
            || self.replay_bytes != 0
            || self.icy_metadata
            || self.adaptive_mirror_origin.is_some()
            || self.dash_join_delay.is_some()
            || self.dash_events
            || self.tone_map_to_sdr
            || self.field_processing.is_some()
            || self.pitch_semitones != 0.
            || self.audio_delay != 0.
            || self.equalizer.is_some()
            || self.audio_mix.is_some()
            || self.picture.is_some()
            || self.renew_bearer
            || self.preparation.is_some()
            || !self.headers.is_empty()
            || self.video_track.is_some()
            || self.audio_track.is_some()
            || self.external_audio.is_some()
            || self.subtitle_track.is_some()
            || self.second_subtitle.is_some()
            || self.broadcast_captions
            || self.surround
            || self.request_timeout_ms.is_some()
            || self.video_bitrate != 0
            || !self.audio_language.is_empty()
    }
}

#[derive(Default, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    #[default]
    Automatic,
    Finite,
    Live,
    Progressive,
}

#[derive(Clone)]
struct Client {
    mirror: Option<Arc<mirror::Mirror>>,
    // A streaming failure after publication ends the whole DASH batch.
    // The sibling may be waiting indefinitely for its own next fragment.
    chunk_failure: Arc<std::sync::atomic::AtomicI32>,
    agent: Agent,
    origin: url::Origin,
    options: Arc<Options>,
    cancelled: Arc<AtomicBool>,
}

fn remote(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
}

pub(super) fn supports_renewal(url: &Url) -> bool {
    remote(url)
        && (url.scheme() == "https"
            || matches!(url.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback())
            || matches!(url.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback()))
}

impl Client {
    fn new(url: &Url, options: Arc<Options>, cancelled: Arc<AtomicBool>) -> Self {
        let timeout = Some(Duration::from_millis(
            options
                .request_timeout_ms
                .unwrap_or(6000)
                .clamp(100, 15000)
                .into(),
        ));
        Self {
            mirror: None,
            chunk_failure: Arc::default(),
            origin: url.origin(),
            options,
            cancelled,

            agent: Agent::config_builder()
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_connect(timeout)
                .timeout_resolve(timeout)
                .timeout_recv_response(timeout)
                .timeout_per_read(timeout)
                .build()
                .into(),
        }
    }

    fn get(&self, url: &Url, range: Option<String>) -> Result<Response<Body>> {
        self.send(url, range, Purpose::Media)
    }

    fn send(&self, url: &Url, range: Option<String>, purpose: Purpose) -> Result<Response<Body>> {
        let mut link = url.clone();
        // What the application made of the request, for the server that it chose.
        let mut prepared = None;
        for hop in 0..6 {
            if self.cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            if !remote(&link) || (url.scheme() == "https" && link.scheme() != "https") {
                return Err(INVALID);
            }
            let mut headers = BTreeMap::new();
            headers.insert("Accept-Encoding".into(), "identity".into());
            if self.options.icy_metadata {
                headers.insert("Icy-MetaData".into(), "1".into());
            }
            if link.origin() == self.origin {
                let fresh = self.options.renewal.as_ref().and_then(|r| r.header());
                if let Some(value) = fresh {
                    headers.insert("Authorization".into(), value.into());
                }
                for (key, value) in &self.options.headers {
                    if fresh.is_some() && key.eq_ignore_ascii_case("authorization") {
                        continue;
                    }
                    if !matches!(
                        key.to_ascii_lowercase().as_str(),
                        "authorization"
                            | "cookie"
                            | "referer"
                            | "user-agent"
                            | "accept"
                            | "accept-language"
                    ) && !key.to_ascii_lowercase().starts_with("x-")
                    {
                        return Err(INVALID);
                    }
                    headers.insert(key.clone(), value.clone());
                }
            }
            if let Some(ref value) = range {
                headers.insert("Range".into(), value.clone());
            }
            if hop == 0
                && let Some(preparation) = &self.options.preparation
            {
                let answer = preparation.ask(&link, &headers, purpose)?;
                link = Url::parse(&answer.url).map_err(|_| INVALID)?;
                if !remote(&link) {
                    return Err(INVALID);
                }
                prepared = Some((link.origin(), answer.headers));
            }
            // They can hold a secret, so a redirect to another server leaves them out.
            if let Some((origin, changed)) = &prepared
                && link.origin() == *origin
            {
                headers.clone_from(changed);
            }
            let mut request = self.agent.get(link.as_str());
            for (key, value) in &headers {
                request = request.header(key, value);
            }
            let res = request.call().map_err(|_| NETWORK)?;
            let status = res.status().as_u16();
            // The host approved exact broadcast URLs. Do not follow a
            // redirect or interpret Retry-After as permission to switch.
            if self.options.alternate_sources
                && ((300..400).contains(&status)
                    || (status >= 400 && res.headers().contains_key("Retry-After")))
            {
                return Err(INVALID);
            }
            if hop == 0
                && source::may_renew_bearer(
                    status,
                    link.origin() == self.origin,
                    res.headers().contains_key("Retry-After"),
                )
                && let Some(renewal) = &self.options.renewal
            {
                drop(res);
                let timeout = self
                    .options
                    .request_timeout_ms
                    .unwrap_or(6000)
                    .clamp(100, 15000);
                if renewal.request(&self.cancelled, Duration::from_millis(timeout.into())) {
                    continue;
                }
                return Err(status.into());
            }
            match status {
                200 | 206 => return Ok(res),
                301 | 302 | 303 | 307 | 308 => {
                    let location = header(&res, "location").ok_or(INVALID)?;
                    link = link.join(location).map_err(|_| INVALID)?;
                }
                status => return Err(status.into()),
            }
        }
        Err(NETWORK)
    }

    fn manifest(&self, url: &Url, limit: usize) -> Result<(String, Url)> {
        if url.scheme() == "file" {
            let file = File::open(url.to_file_path().map_err(|_| INVALID)?).map_err(|_| INVALID)?;
            if !file
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= limit as u64)
            {
                return Err(INVALID);
            }
            let data = bounded(file, limit as u64, &self.cancelled)?;
            return Ok((String::from_utf8(data).map_err(|_| INVALID)?, url.clone()));
        }
        let res = self.send(url, None, Purpose::Manifest)?;
        let base = Url::parse(&res.get_uri().to_string()).map_err(|_| INVALID)?;
        let data = bounded(res.into_body().into_reader(), limit as u64, &self.cancelled)?;
        Ok((String::from_utf8(data).map_err(|_| INVALID)?, base))
    }

    /// Wait between attempts in short steps, so a seek or a close is not held up.
    fn pause(&self, delay: Duration) -> Result<()> {
        let end = Instant::now() + delay;
        while !self.cancelled.load(Ordering::Acquire) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
        Err(-5)
    }

    /// Fill the cache on the shared request schedule: up to five more
    /// attempts over six seconds. Only splice a partial body when a strong
    /// entity tag binds the old and new response to the same file.
    fn read_range(
        &self,
        url: &Url,
        validator: Option<&str>,
        size: u64,
        offset: u64,
        count: u64,
    ) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(count as usize);
        for retries in 0.. {
            let read = bytes.len() as u64;
            let request =
                source::Read::new(size, offset + read, count - read).map_err(|_| INVALID)?;
            let res = match self.get(url, Some(request.header())) {
                Ok(res) => res,
                Err(code) => {
                    let status = u16::try_from(code).ok();
                    if code != NETWORK && status.is_none() {
                        return Err(code);
                    }
                    self.pause(request_delay(status, retries).ok_or(code)?)?;
                    continue;
                }
            };
            source::check_version(validator, header(&res, "etag")).map_err(|_| INVALID)?;
            let range = header(&res, "content-range").ok_or(INVALID)?;
            request
                .validate(
                    res.status().as_u16(),
                    Some(range),
                    header(&res, "content-length"),
                )
                .map_err(|_| INVALID)?;
            let mut reader = res.into_body().into_reader();
            let mut chunk = [0; 16384];
            loop {
                if self.cancelled.load(Ordering::Acquire) {
                    return Err(-5);
                }
                match reader.read(&mut chunk) {
                    Ok(0) if bytes.len() as u64 == count => return Ok(bytes),
                    Ok(0) | Err(_) => break,
                    Ok(n) if (bytes.len() + n) as u64 <= count => {
                        bytes.extend_from_slice(&chunk[..n])
                    }
                    Ok(_) => return Err(INVALID),
                }
            }
            // The transfer broke off. Without a validator, start the range again.
            if validator.is_none() {
                bytes.clear();
            }
            self.pause(request_delay(None, retries).ok_or(NETWORK)?)?;
        }
        Err(NETWORK)
    }

    fn resource(&self, base: &Url, object: &Resource, limit: u64) -> Result<Vec<u8>> {
        let link = base.join(&object.path).map_err(|_| INVALID)?;
        if base.scheme() == "https" && link.scheme() != "https" {
            return Err(INVALID);
        }
        if object.range.is_some_and(|(a, b)| b - a >= limit) {
            return Err(INVALID);
        }
        let range = object.range.map(|(a, b)| format!("bytes={a}-{b}"));
        let (res, mirrored) = if let Some(mirror) = &self.mirror {
            mirror.fetch(self, &link, range)?
        } else {
            (self.get(&link, range)?, false)
        };
        let bytes = if let Some((first, last)) = object.range {
            if res.status() != 206 {
                return Err(INVALID);
            }
            // Unlike a cross-origin browser request, the native transport
            // can always see Content-Range. Require it and validate the total.
            let length = last - first + 1;
            let body = source::Body::resource(
                length,
                Some(first),
                Some(header(&res, "content-range").ok_or(INVALID)?),
                header(&res, "content-length"),
            )
            .map_err(|_| INVALID)?;
            collect_body(res.into_body().into_reader(), body, &self.cancelled)
        } else if res.status() == 200 {
            bounded(res.into_body().into_reader(), limit, &self.cancelled)
        } else {
            Err(INVALID)
        }?;
        if mirrored
            && !bytes.is_empty()
            && let Some(mirror) = &self.mirror
        {
            mirror.record();
        }
        Ok(bytes)
    }
}

fn header<'a>(res: &'a Response<Body>, key: &str) -> Option<&'a str> {
    res.headers().get(key)?.to_str().ok()
}

/// What a body without a length is. A server can send its viewers on to another address.
fn flow(url: &Url, res: &Response<Body>) -> Flow {
    let moved = res.get_uri().path();
    let path = if Protocol::from_path(moved) == Protocol::Broadcast {
        moved
    } else {
        url.path()
    };
    let headers = res.headers().iter();
    Flow::new(
        path,
        headers.map(|(name, value)| (name.as_str(), value.to_str().unwrap_or_default())),
    )
}

fn bounded(reader: impl Read, limit: u64, cancelled: &AtomicBool) -> Result<Vec<u8>> {
    let body = source::Body::bounded(limit, None).map_err(|_| INVALID)?;
    collect_body(reader, body, cancelled)
}

fn collect_body(
    mut reader: impl Read,
    mut body: source::Body,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16384];
    while !cancelled.load(Ordering::Acquire) {
        let n = reader.read(&mut chunk).map_err(|_| NETWORK)?;
        if n == 0 {
            body.finish().map_err(|_| INVALID)?;
            return Ok(bytes);
        }
        body.accept(n as u64).map_err(|_| INVALID)?;
        bytes.extend_from_slice(&chunk[..n]);
    }
    Err(-5)
}

pub(super) struct Input {
    pub length: Option<u64>,
    source: Source,
}
enum Source {
    Local(File),
    Custom(super::Custom),
    Memory(Cursor<Vec<u8>>),
    Http {
        client: Box<Client>,
        validator: Option<String>,
        url: Url,
        cache: Vec<u8>,
        start: u64,
    },
    Stream(Box<dyn Read>, Option<Box<xvp_core::icy::Station>>),
    Segments(Box<Segments>),
}

impl Input {
    pub fn is_file(&self) -> bool {
        matches!(self.source, Source::Local(_))
    }

    /// Both demuxers run on one worker. Each read seeks to its own absolute offset.
    pub fn duplicate_file(&self) -> Result<Self> {
        let Source::Local(file) = &self.source else {
            return Err(INVALID);
        };
        Ok(Self {
            source: Source::Local(file.try_clone().map_err(|_| INVALID)?),
            length: self.length,
        })
    }

    pub fn is_live(&self, mode: &Mode) -> bool {
        matches!(self.source, Source::Stream(..)) && *mode != Mode::Progressive
    }

    pub fn radio_title(&mut self, time: f64) -> Option<(f64, String)> {
        let Source::Stream(_, Some(station)) = &mut self.source else {
            return None;
        };
        station.due(time)
    }

    pub fn custom(source: super::Custom) -> Self {
        Self {
            length: Some(source.length),
            source: Source::Custom(source),
        }
    }
    pub fn dash_info(&self) -> Option<serde_json::Value> {
        match &self.source {
            Source::Segments(s) => s.info(),
            _ => None,
        }
    }
    pub fn recovered(&mut self) -> bool {
        if let Source::Segments(track) = &mut self.source {
            let switched = std::mem::take(&mut track.recovered);
            track.client.mirror.as_ref().is_some_and(|m| m.changed()) || switched
        } else {
            false
        }
    }
    pub fn continuation(&mut self) -> Option<(Self, Arc<Options>)> {
        let Source::Segments(track) = &mut self.source else {
            return None;
        };
        if !track.advance() {
            return None;
        }
        let options = track.client.options.clone();
        let input = std::mem::replace(
            self,
            Self {
                length: Some(0),
                source: Source::Memory(Cursor::default()),
            },
        );
        Some((input, options))
    }
    pub fn dash_audio(&self) -> Option<(f64, Option<f64>)> {
        let Source::Segments(s) = &self.source else {
            return None;
        };
        let end = s.audio_end.map(Time::as_seconds);
        Some((s.audio_origin()?.as_seconds(), end))
    }

    pub fn start(&self) -> f64 {
        match &self.source {
            Source::Segments(s) => s.start.as_seconds(),
            _ => 0.0,
        }
    }

    pub fn local_media(url: &Url) -> Result<Self> {
        if url.scheme() != "file"
            || url.host().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || Protocol::from_path(url.path()) != Protocol::File
        {
            return Err(INVALID);
        }
        Self::local(url)
    }

    fn local(url: &Url) -> Result<Self> {
        let path = url.to_file_path().map_err(|_| INVALID)?;
        if !path.is_file() {
            return Err(INVALID);
        }
        let file = File::open(path).map_err(|_| INVALID)?;
        let meta = file.metadata().map_err(|_| INVALID)?;
        if !meta.is_file() {
            return Err(INVALID);
        }
        Ok(Self {
            length: Some(meta.len()),
            source: Source::Local(file),
        })
    }

    fn open(client: Client, url: Url) -> Result<Self> {
        if url.scheme() == "file" {
            return Self::local(&url);
        }
        let sequential = matches!(client.options.mode, Mode::Live | Mode::Progressive);
        let response = client.get(&url, (!sequential).then(|| "bytes=0-1".into()))?;
        let station = if client.options.icy_metadata {
            if response.status() != 200
                || response.headers().get_all("icy-metaint").iter().count() != 1
                || response.headers().get_all("content-type").iter().count() != 1
            {
                return Err(INVALID);
            }
            let mime = header(&response, "content-type").ok_or(INVALID)?;
            let interval = header(&response, "icy-metaint").ok_or(INVALID)?;
            Some(Box::new(
                xvp_core::icy::Station::new(mime, interval).ok_or(INVALID)?,
            ))
        } else {
            None
        };
        if response.status() == 200
            && (sequential
                || (client.options.mode == Mode::Automatic
                    && header(&response, "content-length").is_none()))
        {
            let flow = if sequential {
                Flow::Live
            } else {
                flow(&url, &response)
            };
            return Self::unmeasured(client, response, flow, station);
        }
        let mode = source::probe(
            response.status().as_u16(),
            header(&response, "content-range"),
            header(&response, "content-length"),
        )
        .map_err(|_| INVALID)?;
        match mode {
            source::Access::Ranges(length) => Ok(Self {
                length: Some(length),
                source: Source::Http {
                    client: Box::new(client),
                    validator: header(&response, "etag")
                        .and_then(source::strong_etag)
                        .map(str::to_owned),
                    url,
                    cache: Vec::new(),
                    start: 0,
                },
            }),
            source::Access::Download => {
                let bytes = bounded(
                    response.into_body().into_reader(),
                    source::DOWNLOAD_LIMIT,
                    &client.cancelled,
                )?;
                Ok(Self {
                    length: Some(bytes.len() as u64),
                    source: Source::Memory(Cursor::new(bytes)),
                })
            }
            source::Access::NeedLength => Err(INVALID),
        }
    }

    /// A body whose length nobody knows.
    fn unmeasured(
        client: Client,
        response: Response<Body>,
        mut flow: Flow,
        station: Option<Box<xvp_core::icy::Station>>,
    ) -> Result<Self> {
        let mut body = response.into_body().into_reader();
        let mut head = Vec::new();
        if flow == Flow::File {
            // Many servers give a broadcast no name and no type of its own.
            let start = body.by_ref().take(189).read_to_end(&mut head);
            start.map_err(|_| NETWORK)?;
            if arrival::is_transport(&head) {
                flow = Flow::Live;
            }
        }
        let body = Cursor::new(head).chain(body);
        let file = |body: &mut dyn Read| {
            let bytes = bounded(body, source::DOWNLOAD_LIMIT, &client.cancelled)?;
            Ok(Self {
                length: Some(bytes.len() as u64),
                source: Source::Memory(Cursor::new(bytes)),
            })
        };
        let options = &client.options;
        let stream: Box<dyn Read> = if flow == Flow::File {
            return file(&mut { body });
        } else if options.mode == Mode::Progressive || options.inspect && flow == Flow::Live {
            Box::new(body)
        } else {
            let mut stream = crate::broadcast::Broadcast::open(
                body,
                client.cancelled.clone(),
                options.replay.clone(),
                options.dry.clone(),
                flow == Flow::Live,
            )
            .map_err(|_| NETWORK)?;
            if flow == Flow::Unclear && stream.is_file() {
                return file(&mut stream);
            }
            Box::new(stream)
        };
        Ok(Self {
            length: None,
            source: Source::Stream(stream, station),
        })
    }

    pub fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if self.length.is_some_and(|n| offset >= n) {
            return Ok(0);
        }
        match &mut self.source {
            Source::Custom(source) => return source.read(offset, buf),
            Source::Local(file) => {
                file.seek(SeekFrom::Start(offset)).map_err(|_| INVALID)?;
                file.read(buf)
            }
            Source::Memory(cursor) => {
                cursor.set_position(offset);
                cursor.read(buf)
            }
            Source::Stream(reader, None) => reader.read(buf),
            Source::Stream(reader, Some(station)) => loop {
                // A network read may consist entirely of metadata. Only an
                // actual EOF may end the demuxer's sequential audio stream.
                let n = reader.read(buf).map_err(|_| NETWORK)?;
                if n == 0 {
                    return Ok(0);
                }
                let audio = station.filter(&mut buf[..n]).ok_or(INVALID)?;
                if audio > 0 {
                    return Ok(audio);
                }
            },
            Source::Segments(track) => return track.read(buf),
            Source::Http {
                client,
                validator,
                url,
                cache,
                start,
            } => {
                if offset < *start || offset - *start >= cache.len() as u64 {
                    let size = self.length.ok_or(INVALID)?;
                    let count = (size - offset).min(source::READ_LIMIT);
                    *cache = client.read_range(url, validator.as_deref(), size, offset, count)?;
                    *start = offset;
                }
                (&cache[(offset - *start) as usize..]).read(buf)
            }
        }
        .map_err(|_| NETWORK)
    }
}

pub(super) fn open(
    mut url: Url,
    options: Arc<Options>,
    cancelled: Arc<AtomicBool>,
) -> Result<Media> {
    if options.dash_join_delay.is_some_and(|delay| {
        !delay.is_finite()
            || delay < 0.001
            || Protocol::from_path(url.path()) != Protocol::Dash
            || options.playlist_only
            || options.direct_file
    }) {
        return Err(INVALID);
    }
    if options.alternate_sources
        && (options.mode != Mode::Live
            || !supports_renewal(&url)
            || url.query().is_some()
            || url.fragment().is_some()
            || !options.headers.is_empty()
            || options.renew_bearer
            || options.playlist_only
            || options.direct_file
            || options.adaptive_mirror_origin.is_some()
            || !matches!(
                Protocol::from_path(url.path()),
                Protocol::Broadcast | Protocol::File
            ))
    {
        return Err(INVALID);
    }
    if options.icy_metadata
        && (options.mode != Mode::Live
            || !remote(&url)
            || Protocol::from_path(url.path()) != Protocol::File
            || options.playlist_only
            || options.direct_file
            || options.silent_lead.is_some())
    {
        return Err(INVALID);
    }
    let mut client = Client::new(&url, options.clone(), cancelled);
    if let Some(address) = options.adaptive_mirror_origin.as_deref() {
        client.mirror = Some(Arc::new(mirror::Mirror::new(&client, &url, address)?));
    }
    if options.silent_lead.is_some() || options.direct_file {
        // Analyze one local file. Never follow references in a manifest.
        if url.scheme() != "file" || url.host().is_some() {
            return Err(INVALID);
        }
        return Input::open(client, url).map(Box::new).map(Media::Single);
    }
    if options.playlist_only || Protocol::from_path(url.path()) == Protocol::Playlist {
        let (text, base) = client.manifest(&url, MAX_BYTES)?;
        let entries = match Playlist::parse(&text).map_err(|_| INVALID)? {
            Playlist::Hls if options.playlist_only => return Err(INVALID),
            Playlist::Hls => return Ok(Media::Native(base)),
            Playlist::Channels(entries) => entries,
        };
        let mut playable = entries.into_iter().filter_map(|entry| {
            let link = base.join(&entry.reference).ok()?;
            let allowed = remote(&link) && (base.scheme() != "https" || link.scheme() == "https")
                || local_child(&base, &link);
            allowed.then_some((link, entry.title))
        });
        if options.playlist_only {
            let mut items = Vec::new();
            // A long redirect base can amplify thousands of short relative links.
            let mut remaining = MAX_BYTES * 2;
            for (link, title) in playable {
                remaining = remaining
                    .checked_sub(link.as_str().len() + title.len())
                    .ok_or(INVALID)?;
                let inherit = remote(&link) && link.origin() == client.origin;
                items
                    .push(serde_json::json!({"url":link.as_str(),"title":title,"inherit":inherit}));
            }
            return Ok(Media::Playlist(super::json(items.into())?));
        }
        url = playable.next().ok_or(INVALID)?.0;
    }
    match Protocol::from_path(url.path()) {
        Protocol::Hls => Ok(Media::Native(url)),
        Protocol::Dash => Ok(Media::Dash(Box::new(Dash::load(client, url)?))),
        _ => Ok(Media::Single(Box::new(Input::open(client, url)?))),
    }
}

// Local lists may contain relative media. Reject symlinks escaping the list's directory.
fn local_child(base: &Url, link: &Url) -> bool {
    let (Ok(list), Ok(child)) = (base.to_file_path(), link.to_file_path()) else {
        return false;
    };
    let Some(root) = list.parent().and_then(|dir| dir.canonicalize().ok()) else {
        return false;
    };
    child
        .canonicalize()
        .is_ok_and(|p| p.starts_with(root) && p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_reads_require_exact_ranges_and_honor_cancellation() {
        let cancelled = AtomicBool::new(false);
        let read = |size| {
            let body =
                source::Body::resource(16385, Some(1), Some("BYTES 1-16385/*"), None).unwrap();
            collect_body(Cursor::new(vec![42; size]), body, &cancelled)
        };
        assert_eq!(read(16384), Err(INVALID));
        assert_eq!(read(16385).unwrap().len(), 16385);
        assert_eq!(read(16386), Err(INVALID));
        cancelled.store(true, Ordering::Release);
        assert_eq!(read(16385), Err(-5));
    }
}
