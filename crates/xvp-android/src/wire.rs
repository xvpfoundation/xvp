//! What Rust and Kotlin tell each other, as bytes.
//!
//! JNI has no types to speak of, so nearly everything goes through one function in each
//! direction. A message is a number for its kind and then its fields, one after the other
//! and with the lowest byte first. Kotlin has the same list in `Messages.kt`. A test on each
//! side reads the same samples, so neither can change alone.

pub mod device;
pub mod download;
mod drawn;
mod incoming;
mod outgoing;
#[cfg(test)]
mod tests;

pub use drawn::Drawn;
#[cfg(test)]
pub use incoming::Address;
pub use incoming::{Command, Effects, File, Opening, Reply, Script, Subtitles, Wishes};
pub use outgoing::{Message, Shape, Small};

use std::time::Duration;
use xvp_core::time::Time;

/// Times are nanoseconds here. That is finer than a [`Time`], so nothing is lost on the way
/// there and back.
pub fn nanos(time: Time) -> i64 {
    // There are 705,600,000 units in a second.
    let nanos = (i128::from(time.units()) * 625 * 2 + 441).div_euclid(441 * 2);
    i64::try_from(nanos).unwrap_or(if nanos < 0 { i64::MIN } else { i64::MAX })
}

/// The other way.
pub fn time(nanos: i64) -> Time {
    let units = (i128::from(nanos) * 441 * 2 + 625).div_euclid(625 * 2);
    // It gets smaller, so it fits.
    Time::from_units(units as i64)
}

/// Pairs of an address and a title, one after the other.
pub fn list(entries: &[(String, String)]) -> Vec<u8> {
    let mut to = Writer::default();
    to.list(entries.iter(), |to, (address, title)| {
        to.text(address);
        to.text(title);
    });
    to.0
}

/// Writes the fields of a message.
#[derive(Debug, Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn byte(&mut self, value: u8) {
        self.0.push(value);
    }

    fn flag(&mut self, value: bool) {
        self.byte(value.into());
    }

    fn int(&mut self, value: i32) {
        self.0.extend(value.to_le_bytes());
    }

    /// A number that is never negative. Nothing here gets too large for it.
    fn number(&mut self, value: u32) {
        self.int(value.try_into().unwrap_or(i32::MAX));
    }

    /// The same for a count or an index.
    fn count(&mut self, value: usize) {
        self.int(value.try_into().unwrap_or(i32::MAX));
    }

    fn long(&mut self, value: i64) {
        self.0.extend(value.to_le_bytes());
    }

    fn real(&mut self, value: f64) {
        self.0.extend(value.to_le_bytes());
    }

    /// A number that is never negative and can be large, such as a size. Kotlin has no number
    /// without a sign that is as easy to use.
    fn size(&mut self, value: u64) {
        self.long(value.try_into().unwrap_or(i64::MAX));
    }

    fn time(&mut self, value: Time) {
        self.long(nanos(value));
    }

    fn duration(&mut self, value: Duration) {
        self.long(value.as_nanos().try_into().unwrap_or(i64::MAX));
    }

    fn bytes(&mut self, value: &[u8]) {
        self.count(value.len());
        self.0.extend(value);
    }

    fn text(&mut self, value: &str) {
        self.bytes(value.as_bytes());
    }

    /// Whether there is one, and then the value.
    fn maybe<T>(&mut self, value: Option<T>, write: impl FnOnce(&mut Self, T)) {
        self.flag(value.is_some());
        if let Some(value) = value {
            write(self, value);
        }
    }

    /// How many there are, and then each of them.
    fn list<T>(&mut self, values: impl ExactSizeIterator<Item = T>, write: impl Fn(&mut Self, T)) {
        self.count(values.len());
        for value in values {
            write(self, value);
        }
    }
}

/// Reads the fields of a message. Every function gives None if the message is over too
/// early or makes no sense.
#[derive(Debug)]
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (first, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*first)
    }

    fn byte(&mut self) -> Option<u8> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn flag(&mut self) -> Option<bool> {
        self.byte().map(|byte| byte != 0)
    }

    fn int(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    /// A number that is never negative.
    fn number(&mut self) -> Option<u32> {
        self.int()?.try_into().ok()
    }

    fn long(&mut self) -> Option<i64> {
        self.array().map(i64::from_le_bytes)
    }

    fn real(&mut self) -> Option<f64> {
        self.array().map(f64::from_le_bytes)
    }

    /// A number that is never negative and can be large, such as a size.
    fn size(&mut self) -> Option<u64> {
        self.long()?.try_into().ok()
    }

    fn time(&mut self) -> Option<Time> {
        self.long().map(time)
    }

    /// How long something takes, or a time of the clock of Kotlin.
    fn duration(&mut self) -> Option<Duration> {
        self.size().map(Duration::from_nanos)
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let size = self.number()? as usize;
        self.0.split_off(..size)
    }

    fn text(&mut self) -> Option<String> {
        // Kotlin allows half of a character, which nobody can read here.
        Some(String::from_utf8_lossy(self.bytes()?).into_owned())
    }

    fn maybe<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        if self.flag()? {
            read(self).map(Some)
        } else {
            Some(None)
        }
    }

    fn list<T>(&mut self, read: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.number()?;
        // A wrong count ends with the message, and no memory is set aside for it.
        (0..count).map(|_| read(self)).collect()
    }
}
