//! What Kotlin says about the device, once.

use super::Reader;

/// The device that this runs on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// The version of Android, by the number of its API.
    pub level: i32,
    /// The company and the names of the model and the device, in small letters.
    pub names: [String; 3],
    /// The system tells an app of a refresh of the display so many nanoseconds after it.
    pub offset: i64,
    /// What it can decode, the best one first. One that does several kinds is there several
    /// times.
    pub decoders: Vec<Decoder>,
}

/// One kind of media that a decoder of the device takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoder {
    /// Its name.
    pub name: String,
    /// The MIME type, in small letters.
    pub mime: String,
    /// Whether it runs on the processor, and not on a chip for this.
    pub is_software: bool,
    /// Whether the size of the pictures can change while it runs.
    pub is_adaptive: bool,
    /// The largest pictures. Zeros for sound.
    pub size: (u32, u32),
    /// Its profiles, each with the highest level, as the numbers of a `CodecProfileLevel`.
    pub profiles: Vec<(i32, i32)>,
}

impl Device {
    /// Read a message. None if it is damaged.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let device = Self {
            level: from.int()?,
            names: [from.text()?, from.text()?, from.text()?],
            offset: from.long()?,
            decoders: from.list(decoder)?,
        };
        from.0.is_empty().then_some(device)
    }
}

fn decoder(from: &mut Reader<'_>) -> Option<Decoder> {
    Some(Decoder {
        name: from.text()?,
        mime: from.text()?,
        is_software: from.flag()?,
        is_adaptive: from.flag()?,
        size: (from.number()?, from.number()?),
        profiles: from.list(|from| Some((from.int()?, from.int()?)))?,
    })
}
