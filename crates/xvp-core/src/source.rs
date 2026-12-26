//! Finite HTTP source negotiation. Learn the length from the first response,
//! share it between readers and validate every later response against it.
//! The caller owns sockets, timeouts and cancellation.

/// Maximum file body retained when a server cannot seek.
pub const DOWNLOAD_LIMIT: u64 = 64 * 1024 * 1024;
/// No single read may allocate more than this many bytes.
pub const READ_LIMIT: u64 = 256 * 1024;
/// File positions must survive a round trip through a JavaScript number.
const MAX_POSITION: u64 = (1 << 53) - 1;

/// An HTTP source can be read directly or needs further negotiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Use the original response as a bounded download.
    Download,
    /// The range was accepted, but its total size is hidden or unknown.
    NeedLength,
    /// Start independent readers sharing this exact source size.
    Ranges(u64),
}

/// Reasons that a body must not reach a decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// A response is too large to retain in memory.
    TooLarge,
    /// Invalid or conflicting length information.
    Length,
    /// A byte interval lies outside the file or does not match the request.
    Range,
    /// A range no longer belongs to the representation selected by the probe.
    Changed,
    /// The server did not return the required HTTP success code.
    Status(u16),
}

/// Only a strong HTTP entity tag can identify the exact bytes of a file.
/// Ignore malformed tags, weak tags and combined header values.
pub fn strong_etag(value: &str) -> Option<&str> {
    let opaque = value.strip_prefix('"')?.strip_suffix('"')?;
    opaque
        .chars()
        .all(|c| matches!(c as u32, 0x21 | 0x23..=0x7e | 0x80..=0xff))
        .then_some(value)
}

/// Once a server exposes a strong tag, require it on every partial response.
pub fn check_version(expected: Option<&str>, received: Option<&str>) -> Result<(), ReadError> {
    if expected.is_some() && expected != received {
        return Err(ReadError::Changed);
    }
    Ok(())
}

fn decimal(value: &str) -> Option<u64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn length(value: Option<&str>) -> Result<Option<u64>, ReadError> {
    value
        .map(|s| decimal(s.trim()).ok_or(ReadError::Length))
        .transpose()
}

fn checked_size(size: u64) -> Result<u64, ReadError> {
    if (1..=MAX_POSITION).contains(&size) {
        Ok(size)
    } else {
        Err(ReadError::Length)
    }
}

/// A Content-Range with inclusive bounds. A missing total is legal on a
/// partial response, in which case a separate length check is necessary.
#[derive(Debug, PartialEq, Eq)]
struct Interval {
    first: u64,
    last: u64,
    total: Option<u64>,
}

impl Interval {
    fn parse(header: &str) -> Result<Self, ReadError> {
        let (unit, rest) = header.trim().split_once(' ').ok_or(ReadError::Range)?;
        if !unit.eq_ignore_ascii_case("bytes") {
            return Err(ReadError::Range);
        }
        let (bounds, total) = rest.split_once('/').ok_or(ReadError::Range)?;
        let (first, last) = bounds.split_once('-').ok_or(ReadError::Range)?;
        let first = decimal(first).ok_or(ReadError::Range)?;
        let last = decimal(last).ok_or(ReadError::Range)?;
        let total = if total == "*" {
            None
        } else {
            Some(checked_size(decimal(total).ok_or(ReadError::Length)?)?)
        };
        if first > last || last >= MAX_POSITION || total.is_some_and(|size| last >= size) {
            return Err(ReadError::Range);
        }
        Ok(Self { first, last, total })
    }
}

/// What a server gives of a file, as its `Content-Range` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    /// The position behind the last byte of this answer.
    pub end: u64,
    /// The size of the file, unless the server hides it.
    pub total: Option<u64>,
}

/// Interpret the answer to a request for the bytes from `first` to `last`. The file can
/// end before that, and a server can give fewer bytes than it was asked for. So a host
/// that reads for real from the start needs no probe before.
pub fn part(
    status: u16,
    range: Option<&str>,
    content_length: Option<u64>,
    first: u64,
    last: u64,
) -> Result<Part, ReadError> {
    if status != 206 {
        return Err(ReadError::Status(status));
    }
    let count = |last: u64| last - first + 1;
    let asked = last >= first && last < MAX_POSITION;
    if !asked || content_length.is_some_and(|n| n == 0 || n > count(last)) {
        return Err(ReadError::Length);
    }
    let Some(header) = range else {
        let end = first + content_length.unwrap_or(count(last));
        return Ok(Part { end, total: None });
    };
    let span = Interval::parse(header)?;
    if span.first != first || span.last > last {
        return Err(ReadError::Range);
    }
    if content_length.is_some_and(|n| n != count(span.last)) {
        return Err(ReadError::Length);
    }
    Ok(Part {
        end: span.last + 1,
        total: span.total,
    })
}

/// Interpret the response to a bytes=0-1 probe. When CORS hides the range
/// header, preserve the ability to get a trustworthy length through HEAD.
pub fn probe(
    status: u16,
    range: Option<&str>,
    content_length: Option<&str>,
) -> Result<Access, ReadError> {
    negotiate(status, range, content_length, 1)
}

/// Interpret the answer to a request for the start of a file, however long. It tells what a
/// probe tells, and its body saves the next request. A server may end it early.
pub fn opening(
    status: u16,
    range: Option<&str>,
    content_length: Option<&str>,
) -> Result<Access, ReadError> {
    negotiate(status, range, content_length, MAX_POSITION - 1)
}

/// Interpret the first answer of a server that was asked for the bytes from 0 to `last`.
fn negotiate(
    status: u16,
    range: Option<&str>,
    content_length: Option<&str>,
    last: u64,
) -> Result<Access, ReadError> {
    if status == 200 {
        if length(content_length)?.is_some_and(|n| n > DOWNLOAD_LIMIT) {
            return Err(ReadError::TooLarge);
        }
        return Ok(Access::Download);
    }
    if status != 206 {
        return Err(ReadError::Status(status));
    }
    let part = part(status, range, length(content_length)?, 0, last)?;
    Ok(part.total.map_or(Access::NeedLength, Access::Ranges))
}

/// Complete negotiation if the range response omitted the total length.
pub fn after_head(status: u16, content_length: Option<&str>) -> Result<Access, ReadError> {
    if status == 200
        && let Some(n) = length(content_length)?
    {
        return checked_size(n).map(Access::Ranges);
    }
    Ok(Access::Download)
}

/// Validate a reader request before it reaches the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read {
    size: u64,
    first: u64,
    last: u64,
}

impl Read {
    /// Reject overflow, oversized allocations and reads across EOF.
    pub fn new(size: u64, offset: u64, count: u64) -> Result<Self, ReadError> {
        if count > READ_LIMIT {
            return Err(ReadError::Range);
        }
        Self::flow(size, offset, count)
    }

    /// A read of any length, for a host that takes its answer piece by piece
    /// and so never allocates all of it.
    pub fn flow(size: u64, offset: u64, count: u64) -> Result<Self, ReadError> {
        let size = checked_size(size)?;
        if count == 0 || offset >= size || count > size - offset {
            return Err(ReadError::Range);
        }
        Ok(Self {
            size,
            first: offset,
            last: offset + count - 1,
        })
    }

    /// The Range header for the request.
    pub fn header(self) -> String {
        format!("bytes={}-{}", self.first, self.last)
    }

    /// Reject mismatched or oversized responses before allocating a buffer.
    /// The host must also count the actual bytes delivered by the stream.
    pub fn validate(
        self,
        status: u16,
        range: Option<&str>,
        content_length: Option<&str>,
    ) -> Result<(), ReadError> {
        if status != 206 {
            return Err(ReadError::Status(status));
        }
        if length(content_length)?.is_some_and(|n| n != self.last - self.first + 1) {
            return Err(ReadError::Length);
        }
        if let Some(header) = range {
            let span = Interval::parse(header)?;
            if span.first != self.first
                || span.last != self.last
                || span.total.is_some_and(|n| n != self.size)
            {
                return Err(ReadError::Range);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_strong_tag_binds_independent_reads_to_one_version() {
        for tag in [r#"W/"x""#, r#""a", "b""#, "x", r#""a b""#, r#""x"#] {
            assert_eq!(strong_etag(tag), None);
        }
        let tag = Some(r#""abc,123""#);
        assert_eq!(tag.and_then(strong_etag), tag);
        assert_eq!(check_version(tag, tag), Ok(()));
        assert_eq!(check_version(None, tag), Ok(()));
        for other in [None, Some(r#""ABC,123""#), Some(r#"W/"abc,123""#)] {
            assert_eq!(check_version(tag, other), Err(ReadError::Changed));
        }
    }

    #[test]
    fn exposed_total_avoids_head_even_for_a_large_file() {
        assert_eq!(
            probe(206, Some("bytes 0-1/5000000000"), Some("2")),
            Ok(Access::Ranges(5_000_000_000))
        );
        assert_eq!(
            probe(206, Some("bytes 0-0/1"), Some("1")),
            Ok(Access::Ranges(1))
        );
        assert_eq!(
            probe(206, Some("bytes 0-1/*"), None),
            Ok(Access::NeedLength)
        );
        assert_eq!(probe(206, None, Some("2")), Ok(Access::NeedLength));
        assert_eq!(
            after_head(200, Some("104857600")),
            Ok(Access::Ranges(104857600))
        );
        assert_eq!(after_head(405, None), Ok(Access::Download));
    }

    #[test]
    fn the_first_real_read_tells_the_size_of_a_file() {
        let answer = |range, length| part(206, range, length, 0, 99);
        let ends = |end, total| Ok(Part { end, total });
        assert_eq!(
            answer(Some("bytes 0-99/5000000000"), Some(100)),
            ends(100, Some(5_000_000_000))
        );
        // The file is shorter than that, or the server gives less at once.
        assert_eq!(answer(Some("bytes 0-41/42"), None), ends(42, Some(42)));
        assert_eq!(
            answer(Some("bytes 0-49/900"), Some(50)),
            ends(50, Some(900))
        );
        assert_eq!(answer(Some("bytes 0-99/*"), None), ends(100, None));
        assert_eq!(answer(None, Some(100)), ends(100, None));
        assert_eq!(answer(None, None), ends(100, None));
        for (range, length) in [
            ("bytes 0-100/900", None),
            ("bytes 1-99/900", None),
            ("bytes 0-99/900", Some(99)),
            ("bytes 0-99/50", None),
            ("bytes 0-99/9007199254740992", None),
            ("0-99/900", None),
            ("", None),
        ] {
            assert!(answer(Some(range), length).is_err(), "{range}");
        }
        assert_eq!(answer(None, Some(101)), Err(ReadError::Length));
        assert_eq!(answer(None, Some(0)), Err(ReadError::Length));
        assert_eq!(part(200, None, None, 0, 99), Err(ReadError::Status(200)));
        for (first, last) in [(5, 4), (0, u64::MAX), (u64::MAX, u64::MAX)] {
            assert_eq!(part(206, None, None, first, last), Err(ReadError::Length));
        }
    }

    #[test]
    fn the_start_of_a_file_tells_its_size() {
        let size = 5_000_000_000;
        let whole = Some("bytes 0-4999999999/5000000000");
        assert_eq!(
            opening(206, whole, Some("5000000000")),
            Ok(Access::Ranges(size))
        );
        // A server that gives a large file in pieces, and one that hides the size.
        assert_eq!(
            opening(206, Some("bytes 0-1048575/5000000000"), Some("1048576")),
            Ok(Access::Ranges(size))
        );
        assert_eq!(opening(206, None, Some("900")), Ok(Access::NeedLength));
        assert_eq!(
            opening(206, Some("bytes 0-899/*"), None),
            Ok(Access::NeedLength)
        );
        assert_eq!(opening(200, None, Some("900")), Ok(Access::Download));
        assert_eq!(
            opening(200, None, Some("67108865")),
            Err(ReadError::TooLarge)
        );
        assert_eq!(opening(404, None, Some("x")), Err(ReadError::Status(404)));
        for (range, length) in [
            (Some("bytes 9-10/50"), None),
            (Some("bytes 0-49/50"), Some("51")),
            (Some("bytes 0-50/50"), None),
            (None, Some("0")),
        ] {
            assert!(opening(206, range, length).is_err(), "{range:?}");
        }
        // The answer to a probe is one, too, but a probe gets no more than it asked for.
        assert_eq!(
            opening(206, Some("bytes 0-1/900"), Some("2")),
            Ok(Access::Ranges(900))
        );
        assert_eq!(
            probe(206, Some("bytes 0-899/900"), None),
            Err(ReadError::Range)
        );
    }

    #[test]
    fn conflicting_lengths_and_unsolicited_downloads_are_rejected() {
        assert_eq!(
            probe(206, Some("bytes 0-1/100"), Some("1")),
            Err(ReadError::Length)
        );
        assert_eq!(probe(200, None, Some("67108865")), Err(ReadError::TooLarge));
        for malformed in [
            "bytes 1-2/32",
            "bytes 0-1/1",
            "bytes 1-0/2",
            "bytes 0-1/-1",
            "bytes 0-1/9007199254740992",
            "items 0-1/32",
        ] {
            assert!(probe(206, Some(malformed), None).is_err());
        }
    }

    #[test]
    fn a_seek_cannot_mix_two_different_resource_lengths() {
        let read = Read::new(1000, 950, 50).unwrap();
        assert_eq!(read.header(), "bytes=950-999");
        assert!(
            read.validate(206, Some("bytes 950-999/1000"), Some("50"))
                .is_ok()
        );
        assert_eq!(
            read.validate(206, Some("bytes 950-999/1001"), None),
            Err(ReadError::Range)
        );
        assert_eq!(read.validate(200, None, None), Err(ReadError::Status(200)));
        assert_eq!(read.validate(206, None, Some("51")), Err(ReadError::Length));
        for (start, count) in [
            (0, 0),
            (0, READ_LIMIT + 1),
            (u64::MAX, 2),
            (MAX_POSITION - 1, 2),
        ] {
            assert_eq!(Read::new(MAX_POSITION, start, count), Err(ReadError::Range));
        }
    }

    #[test]
    fn a_flow_is_longer_than_one_allocation_and_still_ends_with_the_file() {
        let size = 100 * READ_LIMIT;
        let flow = Read::flow(size, READ_LIMIT, 40 * READ_LIMIT).unwrap();
        assert_eq!(flow.header(), "bytes=262144-10747903");
        let whole = format!("bytes 262144-10747903/{size}");
        assert_eq!(flow.validate(206, Some(&whole), Some("10485760")), Ok(()));
        let short = format!("bytes 262144-10747902/{size}");
        assert_eq!(
            flow.validate(206, Some(&short), None),
            Err(ReadError::Range)
        );
        for (start, count) in [(0, 0), (0, size + 1), (size, 1), (size - 1, 2)] {
            assert_eq!(Read::flow(size, start, count), Err(ReadError::Range));
        }
    }
}
/// Policy for a URL after parsing and normalization by the host.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddressError {
    /// Network inputs must not include login credentials or local schemes.
    Unsupported,
    /// An HTTPS application cannot load insecure media.
    MixedContent,
}

/// Apply the same restrictions to a pasted URL, a redirect and each entry
/// of a playlist. Never pass the actual credentials through this interface.
pub fn check_address(
    scheme: &str,
    credentials: bool,
    secure_context: bool,
) -> Result<(), AddressError> {
    if credentials || !matches!(scheme, "http:" | "https:") {
        return Err(AddressError::Unsupported);
    }
    if secure_context && scheme == "http:" {
        return Err(AddressError::MixedContent);
    }
    Ok(())
}

/// Count the decoded bytes returned by a body stream. Content-Length may be
/// missing, or refer to compressed bytes. Never reserve memory based on it.
pub struct Body {
    limit: u64,
    consumed: u64,
    exact: bool,
}

impl Body {
    /// Bound a playlist or full download both at header time and as it arrives.
    pub fn bounded(limit: u64, content_length: Option<&str>) -> Result<Self, ReadError> {
        if length(content_length)?.is_some_and(|size| size > limit) {
            return Err(ReadError::TooLarge);
        }
        Ok(Self {
            limit,
            consumed: 0,
            exact: false,
        })
    }

    /// Bound a manifest, key or segment. Adaptive ranges may exceed the
    /// small random-read window and need not disclose the resource size.
    pub fn resource(
        limit: u64,
        first: Option<u64>,
        content_range: Option<&str>,
        content_length: Option<&str>,
    ) -> Result<Self, ReadError> {
        if !(1..=DOWNLOAD_LIMIT).contains(&limit) {
            return Err(ReadError::TooLarge);
        }
        let Some(first) = first else {
            return Self::bounded(limit, content_length);
        };
        let last = first
            .checked_add(limit - 1)
            .filter(|n| *n < MAX_POSITION)
            .ok_or(ReadError::Range)?;
        if let Some(header) = content_range {
            let returned = Interval::parse(header)?;
            if (first, last) != (returned.first, returned.last) {
                return Err(ReadError::Range);
            }
        }
        if length(content_length)?.is_some_and(|size| size != limit) {
            return Err(ReadError::Length);
        }
        Ok(Self {
            limit,
            consumed: 0,
            exact: true,
        })
    }

    /// Check a chunk before the host stores it and return its write offset.
    pub fn accept(&mut self, count: u64) -> Result<u64, ReadError> {
        if count > self.limit - self.consumed {
            return Err(if self.exact {
                ReadError::Range
            } else {
                ReadError::TooLarge
            });
        }
        let offset = self.consumed;
        self.consumed += count;
        Ok(offset)
    }

    /// A partial read must fill the entire requested interval before EOF.
    pub fn finish(&self) -> Result<(), ReadError> {
        if self.exact && self.consumed != self.limit {
            return Err(ReadError::Length);
        }
        Ok(())
    }
}

impl Read {
    /// Allocate a counter only after validating the requested interval.
    pub fn body(self) -> Body {
        Body {
            limit: self.last - self.first + 1,
            consumed: 0,
            exact: true,
        }
    }
}

#[cfg(test)]
mod body_tests {
    use super::*;

    #[test]
    fn adaptive_ranges_validate_visible_headers_and_exact_payloads() {
        for header in [
            Some("bytes 20-29/29"),
            Some("bytes 19-28/50"),
            Some("bytes 20-29"),
        ] {
            assert!(Body::resource(10, Some(20), header, None).is_err());
        }
        assert!(Body::resource(10, Some(20), None, Some("9")).is_err());
        assert!(Body::resource(2, Some(u64::MAX), None, None).is_err());
        for header in [None, Some("BYTES 20-29/*"), Some("bytes 20-29/50")] {
            let mut body = Body::resource(10, Some(20), header, None).unwrap();
            assert_eq!(body.accept(9), Ok(0));
            assert_eq!(body.finish(), Err(ReadError::Length));
            assert_eq!(body.accept(1), Ok(9));
            assert_eq!(body.finish(), Ok(()));
        }
        assert!(Body::resource(16, None, None, Some("17")).is_err());
    }

    #[test]
    fn late_chunks_cannot_overflow_the_byte_budget() {
        let mut body = Body::bounded(10, None).unwrap();
        assert_eq!(body.accept(7), Ok(0));
        assert_eq!(body.accept(u64::MAX), Err(ReadError::TooLarge));
        assert_eq!(body.accept(3), Ok(7));
        assert_eq!(body.finish(), Ok(()));
    }

    #[test]
    fn a_partial_body_requires_an_exact_match_across_chunks() {
        let mut body = Read::new(200, 20, 10).unwrap().body();
        assert_eq!(body.accept(4), Ok(0));
        assert_eq!(body.finish(), Err(ReadError::Length));
        assert_eq!(body.accept(6), Ok(4));
        assert_eq!(body.accept(1), Err(ReadError::Range));
        assert_eq!(body.finish(), Ok(()));
    }

    #[test]
    fn reject_credentials_and_secure_context_downgrades() {
        assert!(check_address("http:", false, false).is_ok());
        assert_eq!(
            check_address("http:", false, true),
            Err(AddressError::MixedContent)
        );
        assert_eq!(
            check_address("https:", true, true),
            Err(AddressError::Unsupported)
        );
        assert_eq!(
            check_address("file:", false, false),
            Err(AddressError::Unsupported)
        );
    }
}

/// Only the original origin may ask for a replacement bearer. A 403 can
/// mean insufficient scope. Retry-After always takes precedence.
pub fn may_renew_bearer(status: u16, original_origin: bool, retry_after: bool) -> bool {
    status == 401 && original_origin && !retry_after
}

/// RFC 6750 section 2.1, limited to 4096 bytes. No scheme prefix, spaces,
/// control characters or embedded padding. Never include a token in errors.
pub fn valid_bearer(token: &[u8]) -> bool {
    if token.is_empty() || token.len() > 4096 {
        return false;
    }
    let body = token.iter().take_while(|&&byte| byte != b'=').count();
    body > 0
        && token[..body].iter().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/')
        })
        && token[body..].iter().all(|&byte| byte == b'=')
}

#[cfg(test)]
mod bearer_tests {
    use super::{may_renew_bearer, valid_bearer};

    #[test]
    fn only_a_direct_unauthorized_challenge_permits_refresh() {
        assert!(may_renew_bearer(401, true, false));
        assert!(!may_renew_bearer(401, false, false));
        assert!(!may_renew_bearer(401, true, true));
        for status in [200, 302, 400, 403, 404, 407, 410, 429, 500, 503] {
            assert!(!may_renew_bearer(status, true, false));
        }
    }

    #[test]
    fn bearer_syntax_is_bounded_and_cannot_add_fields() {
        assert!(valid_bearer(b"09aZ-._~+/=="));
        assert!(valid_bearer(&[b'a'; 4096]));
        assert!(!valid_bearer(&[b'a'; 4097]));
        for token in ["", "=", "abc=def", "Bearer a", "x\r\nX: y", "x\0y", "å"] {
            assert!(!valid_bearer(token.as_bytes()));
        }
    }
}
