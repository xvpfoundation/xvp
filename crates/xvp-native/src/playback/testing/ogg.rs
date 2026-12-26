//! Writes Ogg files. No decoder ever sees them, so their packets can hold anything behind
//! the first byte, which says how long a packet lasts or whether it is a key picture.

use std::sync::LazyLock;

/// Samples in a packet of Opus, which begins with this byte: 20 ms in stereo.
pub const BLOCK: i64 = 960;
pub const OPUS: u8 = 0xfc;
/// Samples in front of the sound, which only settle the decoder.
pub const SKIP: i64 = 312;

/// A packet of a stream.
pub struct Packet {
    pub bytes: Vec<u8>,
    /// The position that the stream reaches with it.
    pub granule: i64,
    /// When it is over, in seconds. The pages of all streams are in this order.
    pub end: f64,
}

/// A stream with its headers.
pub struct Stream {
    pub headers: Vec<Vec<u8>>,
    pub packets: Vec<Packet>,
}

/// Sound of Opus from these packets, and what the author said about it.
pub fn opus(packets: impl IntoIterator<Item = Vec<u8>>, comments: &[(&str, &[u8])]) -> Stream {
    let mut head = b"OpusHead\x01\x02".to_vec();
    head.extend((SKIP as u16).to_le_bytes());
    head.extend(48_000_u32.to_le_bytes());
    head.extend([0; 3]);
    let mut tags = b"OpusTags\0\0\0\0".to_vec();
    tags.extend((comments.len() as u32).to_le_bytes());
    for (name, value) in comments {
        let comment = [name.as_bytes(), b"=", value].concat();
        tags.extend((comment.len() as u32).to_le_bytes());
        tags.extend(comment);
    }
    let packets = (1..).zip(packets).map(|(number, bytes)| Packet {
        bytes,
        granule: number * BLOCK,
        end: (number * BLOCK - SKIP) as f64 / 48_000.,
    });
    Stream {
        headers: vec![head, tags],
        packets: packets.collect(),
    }
}

/// The setup header of Vorbis with nothing but two kinds of packets: short ones, which begin
/// with zero, and long ones, which begin with two.
const SETUP: &[u8] = b"\x05vorbis\0BCV\x01\0\x01\0\0\0\0\0\0\x80\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x10\0\0\0\0\0\x08\0\0\0\0\x10";

/// Sound of Vorbis from these packets. The first one gives none.
pub fn vorbis(packets: impl IntoIterator<Item = Vec<u8>>) -> Stream {
    let mut head = b"\x01vorbis\0\0\0\0\x02".to_vec();
    head.extend(48_000_u32.to_le_bytes());
    // The bitrate, and the sizes of both blocks: 256 and 2048 samples.
    head.extend([0; 12]);
    head.extend([0xb8, 1]);
    let (mut granule, mut before) = (0, None);
    let packets = packets.into_iter().map(|bytes| {
        let block = if bytes[0] & 2 == 0 { 256 } else { 2048 };
        granule += before.replace(block).map_or(0, |last| (last + block) / 4);
        Packet {
            bytes,
            granule,
            end: granule as f64 / 48_000.,
        }
    });
    Stream {
        packets: packets.collect(),
        headers: vec![
            head,
            b"\x03vorbis\0\0\0\0\0\0\0\0\x01".to_vec(),
            SETUP.to_vec(),
        ],
    }
}

/// What each byte does to a checksum.
static TABLE: LazyLock<[u32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|byte| {
        (0..8).fold((byte as u32) << 24, |sum, _| {
            (sum << 1) ^ ((sum >> 31) * 0x04c1_1db7)
        })
    })
});

/// The checksum of a page.
fn checksum(page: &[u8]) -> u32 {
    page.iter().fold(0, |sum, &byte| {
        sum << 8 ^ TABLE[(sum >> 24) as usize ^ usize::from(byte)]
    })
}

/// Puts packets on pages.
struct Writer {
    serial: u32,
    number: u32,
    laces: Vec<u8>,
    body: Vec<u8>,
    /// The position after the last packet that ends on this page.
    granule: i64,
    /// Whether the page begins within a packet.
    continued: bool,
}

impl Writer {
    fn new(serial: u32) -> Self {
        Self {
            serial,
            number: 0,
            laces: Vec::new(),
            body: Vec::new(),
            granule: -1,
            continued: false,
        }
    }

    fn put(&mut self, bytes: &[u8], granule: i64, file: &mut Vec<u8>) {
        let mut parts: Vec<_> = bytes.chunks(255).collect();
        if bytes.len().is_multiple_of(255) {
            parts.push(&[]);
        }
        for part in parts {
            if self.laces.len() == 255 {
                let open = self.laces.last() == Some(&255);
                self.flush(0, file);
                self.continued = open;
            }
            self.laces.push(part.len() as u8);
            self.body.extend(part);
            if part.len() < 255 {
                self.granule = granule;
            }
        }
    }

    fn flush(&mut self, flags: u8, file: &mut Vec<u8>) {
        if self.laces.is_empty() {
            return;
        }
        let first = if self.number == 0 { 2 } else { 0 };
        let mut page = b"OggS\0".to_vec();
        page.push(flags | first | u8::from(self.continued));
        page.extend(self.granule.to_le_bytes());
        page.extend(self.serial.to_le_bytes());
        page.extend(self.number.to_le_bytes());
        page.extend([0; 4]);
        page.push(self.laces.len() as u8);
        page.append(&mut self.laces);
        page.append(&mut self.body);
        let sum = checksum(&page);
        page[22..26].copy_from_slice(&sum.to_le_bytes());
        file.extend(page);
        (self.granule, self.continued) = (-1, false);
        self.number += 1;
    }
}

/// A file with these streams. Each page has the packets of up to a second.
pub fn file(streams: &[Stream]) -> Vec<u8> {
    write(streams, 7)
}

/// Recordings one after the other, as a radio station sends its songs.
pub fn chain(songs: &[Stream]) -> Vec<u8> {
    let songs = (7..).zip(songs);
    songs
        .flat_map(|(serial, song)| write(std::slice::from_ref(song), serial))
        .collect()
}

fn write(streams: &[Stream], serial: u32) -> Vec<u8> {
    let mut file = Vec::new();
    let mut writers: Vec<_> = (serial..).take(streams.len()).map(Writer::new).collect();
    // All streams begin before anything else.
    for round in 0..3 {
        for (writer, stream) in writers.iter_mut().zip(streams) {
            if let Some(header) = stream.headers.get(round) {
                writer.put(header, 0, &mut file);
                writer.flush(0, &mut file);
            }
        }
    }
    let packets = streams.iter().enumerate();
    let packets = packets.flat_map(|(at, stream)| stream.packets.iter().map(move |p| (at, p)));
    let mut packets: Vec<_> = packets.collect();
    packets.sort_by(|a, b| a.1.end.total_cmp(&b.1.end));
    let mut begun = vec![0.; streams.len()];
    for (at, packet) in packets {
        writers[at].put(&packet.bytes, packet.granule, &mut file);
        if packet.end >= begun[at] + 1. {
            writers[at].flush(0, &mut file);
            begun[at] = packet.end;
        }
    }
    for writer in &mut writers {
        writer.flush(4, &mut file);
    }
    file
}
