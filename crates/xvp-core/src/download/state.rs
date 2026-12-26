//! What a download writes down, so that it can go on after its process has ended.
//!
//! It holds what the plan follows from, never the plan. The names in a plan are made
//! again each time, so a damaged state cannot lead out of the folder.

use super::{Document, Error, Wishes};

const HEAD: &[u8] = b"XVP download 1\n";
/// The longest name that a file of a download has.
const LONGEST: usize = 64;

/// Everything that a state holds.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Record {
    /// The address that a player opens. It never changes.
    pub source: String,
    /// The address to load from.
    pub address: String,
    pub wishes: Wishes,
    /// What the device said about formats.
    pub formats: Vec<(String, bool)>,
    pub documents: Vec<Document>,
    /// What a complete download consists of. The version that finished it chose the
    /// names, so a later one has nothing to work out.
    pub finished: Option<Finished>,
}

/// The files of a complete download.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Finished {
    /// The manifest that comes first. A film has none, and its files are its pieces in
    /// their order.
    pub main: String,
    pub files: Vec<(String, u64)>,
}

/// A sum that tells different bytes apart, by Fowler, Noll and Vo.
pub(super) fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Whether a name stays in its folder and means one file on every system.
pub(super) fn is_name(name: &str) -> bool {
    let plain = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.');
    (1..=LONGEST).contains(&name.len()) && !name.starts_with('.') && name.bytes().all(plain)
}

/// Fields one after the other, each with its length in front.
struct Writer(Vec<u8>);

impl Writer {
    fn bytes(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
    }

    fn number(&mut self, number: u64) {
        self.0.extend_from_slice(&number.to_le_bytes());
    }

    fn list<T>(&mut self, items: &[T], mut write: impl FnMut(&mut Self, &T)) {
        self.number(items.len() as u64);
        items.iter().for_each(|item| write(self, item));
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn number(&mut self) -> Option<u64> {
        let (number, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u64::from_le_bytes(*number))
    }

    fn bytes(&mut self) -> Option<Vec<u8>> {
        let length = usize::try_from(self.number()?).ok()?;
        let (bytes, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(bytes.to_vec())
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?).ok()
    }

    /// Grows with what is there, whatever the count says.
    fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.number()?;
        (0..count).map(|_| read(self)).collect()
    }
}

/// A number that can be missing.
fn optional(number: Option<u64>) -> u64 {
    number.map_or(0, |number| number.saturating_add(1))
}

impl Record {
    pub fn write(&self) -> Vec<u8> {
        let mut out = Writer(HEAD.to_vec());
        out.bytes(self.source.as_bytes());
        out.bytes(self.address.as_bytes());
        let wishes = &self.wishes;
        out.number(optional(wishes.max_height.map(u64::from)));
        out.number(u64::from(wishes.high_dynamic_range));
        out.list(&wishes.audio, |out, tag| out.bytes(tag.as_bytes()));
        out.list(&wishes.subtitles, |out, tag| out.bytes(tag.as_bytes()));
        out.list(&self.formats, |out, (format, plays)| {
            out.bytes(format.as_bytes());
            out.number(u64::from(*plays));
        });
        out.list(&self.documents, |out, document| {
            out.bytes(document.name.as_bytes());
            out.bytes(document.address.as_bytes());
            out.number(optional(document.total));
            out.bytes(&document.body);
        });
        out.number(u64::from(self.finished.is_some()));
        if let Some(finished) = &self.finished {
            out.bytes(finished.main.as_bytes());
            out.list(&finished.files, |out, (name, bytes)| {
                out.bytes(name.as_bytes());
                out.number(*bytes);
            });
        }
        let sum = sum(&out.0);
        out.number(sum);
        out.0
    }

    pub fn read(state: &[u8]) -> Result<Self, Error> {
        let whole = || {
            let (body, end) = state.split_last_chunk()?;
            (sum(body) == u64::from_le_bytes(*end)).then_some(body)
        };
        let body = whole().and_then(|body| body.strip_prefix(HEAD));
        body.and_then(|body| Self::parse(Reader(body)))
            .ok_or(Error::State)
    }

    fn parse(mut from: Reader<'_>) -> Option<Self> {
        let source = from.text()?;
        let address = from.text()?;
        let wishes = Wishes {
            max_height: match from.number()? {
                0 => None,
                height => Some(u32::try_from(height - 1).ok()?),
            },
            high_dynamic_range: from.number()? != 0,
            audio: from.list(Reader::text)?,
            subtitles: from.list(Reader::text)?,
        };
        let formats = from.list(|from| Some((from.text()?, from.number()? != 0)))?;
        let documents = from.list(|from| {
            Some(Document {
                name: from.text()?,
                address: from.text()?,
                total: from.number()?.checked_sub(1),
                body: from.bytes()?,
            })
        })?;
        let finished = if from.number()? == 0 {
            None
        } else {
            let main = from.text()?;
            let files = from.list(|from| Some((from.text()?, from.number()?)))?;
            let known = main.is_empty() || files.iter().any(|(name, _)| *name == main);
            let mut sum = 0_u64;
            for (name, bytes) in &files {
                sum = sum.checked_add(*bytes).filter(|_| is_name(name))?;
            }
            (known && !files.is_empty()).then_some(())?;
            Some(Finished { main, files })
        };
        from.0.is_empty().then_some(Self {
            source,
            address,
            wishes,
            formats,
            documents,
            finished,
        })
    }
}
