//! Public DASH fragments only. A mirror never receives a manifest, an
//! authorization challenge, a query string or a redirected request.
use super::{
    Body, Client, INVALID, NETWORK, Protocol, Response, Result, Url, request_delay,
    supports_renewal,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(super) struct Mirror {
    origin: Url,
    completed: AtomicUsize,
    changed: AtomicBool,
}

impl Mirror {
    pub fn new(client: &Client, url: &Url, address: &str) -> Result<Self> {
        let options = &client.options;
        let origin = Url::parse(address).map_err(|_| INVALID)?;
        if !supports_renewal(&origin)
            || !supports_renewal(url)
            || origin.origin() == url.origin()
            || origin.scheme() != url.scheme()
            || origin.path() != "/"
            || origin.query().is_some()
            || origin.fragment().is_some()
            || address.trim_end_matches('/') != origin.origin().ascii_serialization()
            || url.query().is_some()
            || url.fragment().is_some()
            || Protocol::from_path(url.path()) != Protocol::Dash
            || !options.headers.is_empty()
            || options.renew_bearer
            || options.playlist_only
            || options.direct_file
            || options.icy_metadata
        {
            return Err(INVALID);
        }
        Ok(Self {
            origin,
            completed: AtomicUsize::new(0),
            changed: AtomicBool::new(false),
        })
    }

    pub fn completed(&self) -> usize {
        self.completed.load(Ordering::Acquire)
    }
    pub fn record(&self) {
        self.completed.fetch_add(1, Ordering::Relaxed);
        self.changed.store(true, Ordering::Release);
    }
    pub fn changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    pub fn fetch(
        &self,
        client: &Client,
        link: &Url,
        range: Option<String>,
    ) -> Result<(Response<Body>, bool)> {
        if link.origin() != client.origin
            || !supports_renewal(link)
            || link.query().is_some()
            || link.fragment().is_some()
        {
            return client.get(link, range).map(|response| (response, false));
        }
        // Construct both requests without app headers. The agent has
        // redirects disabled. Never follow a redirect from either endpoint.
        let send = |target: &Url| {
            if client.cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            let mut request = client
                .agent
                .get(target.as_str())
                .header("Accept-Encoding", "identity");
            if let Some(value) = &range {
                request = request.header("Range", value);
            }
            request.call().map_err(|_| NETWORK)
        };
        let status = match send(link) {
            Ok(response) => {
                let code = response.status().as_u16();
                if matches!(code, 200 | 206) {
                    return Ok((response, false));
                }
                if response.headers().contains_key("Retry-After") {
                    return Err(code.into());
                }
                Some(code)
            }
            Err(NETWORK) => None,
            Err(code) => return Err(code),
        };
        let delay = request_delay(status, 0).ok_or_else(|| status.map_or(NETWORK, i32::from))?;
        client.pause(delay)?;
        let mut target = self.origin.clone();
        target.set_path(link.path());
        let response = send(&target)?;
        match response.status().as_u16() {
            200 | 206 => Ok((response, true)),
            code => Err(code.into()),
        }
    }
}
