//! Translate HTTP response headers and browser numbers at the WASM boundary.

use wasm_bindgen::prelude::*;
use xvp_core::source::{self, Access, Read, ReadError};

fn explain(error: ReadError) -> JsError {
    let message = match error {
        ReadError::Changed => "Media changed during playback. Reopen the source.",
        ReadError::Length => "Invalid or conflicting media size.",
        ReadError::Range => "Invalid media range response.",
        ReadError::TooLarge => "This video exceeds 64 MiB. The server must support byte ranges.",
        ReadError::Status(status) => {
            return JsError::new(&format!("Cannot open this source (HTTP {status})."));
        }
    };
    JsError::new(message)
}

/// Retain a visible strong validator for all tracks and future seeks.
#[wasm_bindgen]
pub fn strong_etag(value: &str) -> Option<String> {
    source::strong_etag(value).map(str::to_owned)
}

/// Describe the answer to the first request for a file, from its first byte on. The host can
/// download this response, issue a HEAD request or start the range reader.
#[wasm_bindgen]
pub struct FileAccess(Access);

#[wasm_bindgen]
impl FileAccess {
    /// Examine the headers without reading the body.
    #[wasm_bindgen(constructor)]
    pub fn new(
        status: u16,
        range: Option<String>,
        length: Option<String>,
    ) -> Result<Self, JsError> {
        source::opening(status, range.as_deref(), length.as_deref())
            .map(Self)
            .map_err(explain)
    }

    /// Whether a cross-origin response hid the resource size.
    pub fn needs_length(&self) -> bool {
        self.0 == Access::NeedLength
    }

    /// Resolve a missing size using the response to HEAD.
    pub fn head(&mut self, status: u16, length: Option<String>) -> Result<(), JsError> {
        if self.needs_length() {
            self.0 = source::after_head(status, length.as_deref()).map_err(explain)?;
        }
        Ok(())
    }

    /// The shared file length, or undefined for a bounded download.
    pub fn size(&self) -> Option<f64> {
        if let Access::Ranges(size) = self.0 {
            Some(size as f64)
        } else {
            None
        }
    }
}

fn offset(value: f64) -> Result<u64, JsError> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 {
        return Err(explain(ReadError::Range));
    }
    Ok(value as u64)
}

/// A single bounded HTTP request. The response is checked against the
/// original file size even after a seek or a redirect.
#[wasm_bindgen]
pub struct ByteRead(Read);

#[wasm_bindgen]
impl ByteRead {
    /// A trailing box that the file reader will need next.
    pub fn after_media(prefix: &[u8], size: f64) -> Option<f64> {
        xvp_core::file::movie::after_media(prefix, offset(size).ok()?).map(|at| at as f64)
    }

    /// Upper bound for the first file read while the codec worker starts.
    pub fn first_window(size: f64) -> Result<u32, JsError> {
        let size = offset(size)?;
        let count = size.min(source::READ_LIMIT);
        Read::new(size, 0, count).map_err(explain)?;
        Ok(count as u32)
    }

    /// Check the requested interval before constructing the Range header.
    #[wasm_bindgen(constructor)]
    pub fn new(size: f64, start: f64, count: f64) -> Result<Self, JsError> {
        Read::new(offset(size)?, offset(start)?, offset(count)?)
            .map(Self)
            .map_err(explain)
    }

    /// A longer interval, whose answer the caller takes piece by piece.
    pub fn flow(size: f64, start: f64, count: f64) -> Result<Self, JsError> {
        Read::flow(offset(size)?, offset(start)?, offset(count)?)
            .map(Self)
            .map_err(explain)
    }

    /// Value of the HTTP Range header.
    pub fn header(&self) -> String {
        self.0.header()
    }

    /// Reject mismatched headers before copying any network bytes.
    pub fn validate(
        &self,
        status: u16,
        range: Option<String>,
        length: Option<String>,
        expected: Option<String>,
        received: Option<String>,
    ) -> Result<ResponseBody, JsError> {
        self.0
            .validate(status, range.as_deref(), length.as_deref())
            .map_err(explain)?;
        source::check_version(expected.as_deref(), received.as_deref()).map_err(explain)?;
        Ok(ResponseBody {
            body: self.0.body(),
            kind: BodyKind::File,
        })
    }
}

/// Reject unsupported network sources after the host normalizes the URL.
#[wasm_bindgen]
pub fn check_address(scheme: &str, credentials: bool, secure_context: bool) -> Result<(), JsError> {
    source::check_address(scheme, credentials, secure_context).map_err(|error| {
        JsError::new(match error {
            source::AddressError::Unsupported => {
                "Enter an HTTP or HTTPS address without embedded credentials."
            }
            source::AddressError::MixedContent => "Use HTTPS for media on a secure page.",
        })
    })
}

/// A byte counter for a response. Each worker retains its own counter until
/// the network stream closes or the read is cancelled.
#[wasm_bindgen]
pub struct ResponseBody {
    body: source::Body,
    kind: BodyKind,
}

#[derive(Clone, Copy)]
enum BodyKind {
    File,
    Playlist,
    Adaptive,
}

impl BodyKind {
    fn error(self, error: ReadError) -> JsError {
        match (self, error) {
            (Self::Playlist, ReadError::TooLarge) => JsError::new(&format!(
                "This playlist exceeds {} MiB.",
                xvp_core::playlist::MAX_BYTES >> 20
            )),
            (Self::Adaptive, ReadError::TooLarge) => {
                JsError::new("Adaptive media response too large.")
            }
            _ => explain(error),
        }
    }
}

#[wasm_bindgen]
impl ResponseBody {
    /// Start a bounded download, including responses without Content-Length.
    #[wasm_bindgen(constructor)]
    pub fn new(playlist: bool, length: Option<String>) -> Result<Self, JsError> {
        let (kind, limit) = if playlist {
            (BodyKind::Playlist, xvp_core::playlist::MAX_BYTES as u64)
        } else {
            (BodyKind::File, source::DOWNLOAD_LIMIT)
        };
        let body =
            source::Body::bounded(limit, length.as_deref()).map_err(|err| kind.error(err))?;
        Ok(Self { body, kind })
    }

    /// Apply the manifest scheduler's budget before retaining any payload.
    pub fn resource(
        limit: u32,
        first: Option<f64>,
        range: Option<String>,
        length: Option<String>,
    ) -> Result<Self, JsError> {
        let body = source::Body::resource(
            u64::from(limit),
            first.map(offset).transpose()?,
            range.as_deref(),
            length.as_deref(),
        )
        .map_err(|error| BodyKind::Adaptive.error(error))?;
        Ok(Self {
            body,
            kind: BodyKind::Adaptive,
        })
    }

    /// Check the incoming chunk before storing it in a host buffer.
    pub fn accept(&mut self, count: f64) -> Result<usize, JsError> {
        self.body
            .accept(offset(count)?)
            .map(|pos| pos as usize)
            .map_err(|err| self.kind.error(err))
    }

    /// Require exact length for range requests.
    pub fn finish(&self) -> Result<(), JsError> {
        self.body.finish().map_err(explain)
    }
}
