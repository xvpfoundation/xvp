//! ICY alternates fixed spans of compressed audio with a length byte and
//! zero to 255 blocks of 16 bytes. HTTP chunks need not respect any boundary.

use std::borrow::Cow;

/// Parser scoped to one HTTP response. Retains metadata only.
pub struct Reader {
    interval: usize,
    audio: usize,
    remaining: Option<usize>,
    block: Vec<u8>,
    title: Option<String>,
}

impl Reader {
    /// Accept 512 bytes through 1 MiB between metadata blocks.
    pub fn new(interval: usize) -> Option<Self> {
        (512..=1_048_576).contains(&interval).then_some(Self {
            interval,
            audio: interval,
            remaining: None,
            block: Vec::new(),
            title: None,
        })
    }

    /// Consume an audio prefix without copying it. Zero with nonempty
    /// input means that a metadata byte is next.
    pub fn audio(&mut self, available: usize) -> usize {
        let n = self.audio.min(available);
        self.audio -= n;
        n
    }

    /// Number of metadata bytes to supply, including a separate length step.
    pub fn needed(&self) -> usize {
        if self.audio != 0 {
            0
        } else {
            self.remaining.unwrap_or(1)
        }
    }

    /// Supply at most the requested metadata prefix. A truncated block
    /// stays private until all of its declared bytes arrive.
    pub fn accept(&mut self, part: &[u8]) -> bool {
        if part.is_empty() || part.len() > self.needed() {
            return false;
        }
        let left = if let Some(n) = self.remaining {
            self.block.extend_from_slice(part);
            n - part.len()
        } else {
            usize::from(part[0]) * 16
        };
        if left == 0 {
            self.title = stream_title(&self.block);
            self.block.clear();
            self.remaining = None;
            self.audio = self.interval;
        } else {
            self.remaining = Some(left)
        }
        true
    }
    /// Take the last complete title once. An explicit empty title clears it.
    pub fn take_title(&mut self) -> Option<String> {
        self.title.take()
    }
}

fn stream_title(block: &[u8]) -> Option<String> {
    // Older stations send Latin-1, whose bytes are the code points.
    let text = match std::str::from_utf8(block) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => block.iter().copied().map(char::from).collect(),
    };
    let text = text.trim_end_matches('\0');
    // Do not follow StreamUrl or parse fields embedded inside a quoted value.
    let mut fields = text;
    while !fields.is_empty() {
        let (key, rest) = fields.trim_start().split_once("='")?;
        if !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let (value, next) = rest.split_once("';")?;
        if key.eq_ignore_ascii_case("StreamTitle") {
            return (value.len() <= 512 && !value.chars().any(char::is_control))
                .then(|| value.to_owned());
        }
        fields = next;
    }
    None
}

/// Frame an MPEG-1 Layer III station without assuming constant bitrate.
/// The caller keeps an incomplete suffix and presents it again with more data.
#[derive(Default)]
pub struct Frames {
    skipped: usize,
    samples: u64,
    rate: u32,
    channels: u8,
}

/// A scan consumes only whole frames or a known prefix of initial noise.
#[derive(Debug, PartialEq, Eq)]
pub enum Scan {
    /// Wait for the rest of the header or payload.
    More,
    /// Discard this many bytes before the first sync.
    Skip(usize),
    /// Submit this many bytes as one chunk.
    Frame(usize),
    /// Invalid stream, lost framing or changed decoder configuration.
    Invalid,
}

fn header(data: &[u8]) -> Option<(usize, u32, u8)> {
    let [0xff, 0xfa | 0xfb, flags, mode, ..] = *data else {
        return None;
    };
    let kbps = [
        0usize, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
    ][usize::from(flags >> 4)];
    let rate = [44100, 48000, 32000, 0][usize::from((flags >> 2) & 3)];
    if kbps == 0 || rate == 0 {
        return None;
    }
    let length = 144000 * kbps / rate + usize::from((flags >> 1) & 1);
    Some((length, rate as u32, if mode >> 6 == 3 { 1 } else { 2 }))
}

impl Frames {
    /// Verify two adjacent headers before locking onto a mid-stream join.
    pub fn scan(&mut self, data: &[u8]) -> Scan {
        if data.len() < 4 {
            return Scan::More;
        }
        if let Some((size, rate, channels)) = header(data) {
            if self.rate != 0 && (rate, channels) != (self.rate, self.channels) {
                return Scan::Invalid;
            }
            if data.len() < size + if self.rate == 0 { 4 } else { 0 } {
                return Scan::More;
            }
            if self.rate != 0
                || header(&data[size..]).is_some_and(|(_, r, c)| (r, c) == (rate, channels))
            {
                self.rate = rate;
                self.channels = channels;
                self.samples += 1152;
                return Scan::Frame(size);
            }
        }
        let count = data[1..]
            .windows(4)
            .position(|w| header(w).is_some())
            .map_or(data.len() - 3, |i| i + 1);
        self.skipped = self.skipped.saturating_add(count);
        if self.rate != 0 || self.skipped > 65536 {
            Scan::Invalid
        } else {
            Scan::Skip(count)
        }
    }
    /// Sample position at the start of the next frame, in seconds.
    pub fn position(&self) -> f64 {
        self.samples as f64 / f64::from(self.rate.max(1))
    }
    /// Sample rate after synchronization.
    pub fn rate(&self) -> u32 {
        self.rate
    }
    /// Number of channels after synchronization.
    pub fn channels(&self) -> u8 {
        self.channels
    }
}

/// Strip interleaved metadata in place. Titles use the start of the MP3
/// frame that straddles the boundary, as in the WebCodecs reader. Decoders
/// that read ahead must release them against the presentation clock.
pub struct Station {
    blocks: Reader,
    frames: Frames,
    tail: Vec<u8>,
    titles: std::collections::VecDeque<(f64, String)>,
}

impl Station {
    /// Require exactly one decimal interval on an MPEG audio response.
    pub fn new(content_type: &str, interval: &str) -> Option<Self> {
        if !content_type
            .split(';')
            .next()?
            .trim()
            .eq_ignore_ascii_case("audio/mpeg")
            || interval.len() > 7
            || !interval.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        Some(Self {
            blocks: Reader::new(interval.parse().ok()?)?,
            frames: Frames::default(),
            tail: Vec::new(),
            titles: std::collections::VecDeque::new(),
        })
    }

    /// The returned prefix is audio only. Discard the station on failure.
    pub fn filter(&mut self, data: &mut [u8]) -> Option<usize> {
        let (mut read, mut written) = (0, 0);
        while read < data.len() {
            let count = self.blocks.audio((data.len() - read).min(4096));
            if count > 0 {
                self.tail.extend_from_slice(&data[read..read + count]);
                let mut start = 0;
                loop {
                    match self.frames.scan(&self.tail[start..]) {
                        Scan::Frame(n) | Scan::Skip(n) => start += n,
                        Scan::More => break,
                        Scan::Invalid => return None,
                    }
                }
                self.tail.drain(..start);
                data.copy_within(read..read + count, written);
                written += count;
                read += count;
            } else {
                let n = self.blocks.needed().min(data.len() - read);
                if !self.blocks.accept(&data[read..read + n]) {
                    return None;
                }
                read += n;
                if let Some(title) = self.blocks.take_title() {
                    // Bound probe read-ahead even for a hostile station.
                    if self.titles.len() >= 256 {
                        return None;
                    }
                    self.titles.push_back((self.frames.position(), title));
                }
            }
        }
        Some(written)
    }

    /// Dequeue the next title at or before the decoded sample time.
    pub fn due(&mut self, time: f64) -> Option<(f64, String)> {
        self.titles.pop_front_if(|(at, _)| *at <= time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn station_preserves_frames_and_times_split_titles() {
        let mut frame = [0; 384];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0xc0]);
        let audio = frame.repeat(4);
        let mut wire = Vec::new();
        for (block, title) in audio.chunks(512).zip(["Sound", "", "Next"]) {
            wire.extend_from_slice(block);
            wire.push(2);
            let start = wire.len();
            wire.extend_from_slice(format!("StreamTitle='{title}';").as_bytes());
            wire.resize(start + 32, 0);
        }
        for size in [1, 2, 7, 31, 383, 512, 1024, 4096] {
            let mut reader = Station::new("Audio/MPEG; charset=utf-8", "512").unwrap();
            let mut output = Vec::new();
            for chunk in wire.clone().chunks_mut(size) {
                let n = reader.filter(chunk).unwrap();
                output.extend_from_slice(&chunk[..n]);
            }
            assert_eq!(output, audio);
            assert_eq!(reader.due(0.023), None);
            assert_eq!(reader.due(0.024), Some((0.024, "Sound".into())));
            assert_eq!(reader.due(0.048), Some((0.048, String::new())));
            assert_eq!(reader.due(0.095), None);
            assert_eq!(reader.due(0.096), Some((0.096, "Next".into())));
            assert_eq!(reader.due(10.), None);
        }
        for interval in ["+512", "0", "512,512", "1048577", "00000512"] {
            assert!(Station::new("audio/mpeg", interval).is_none());
        }
        assert!(Station::new("audio/mpegurl", "512").is_none());
        let mut full = Station::new("audio/mpeg", "512").unwrap();
        assert!(full.filter(&mut wire.repeat(86)).is_none());
    }

    #[test]
    fn titles_can_be_latin_1() {
        let title = |block: &[u8]| stream_title(block);
        assert_eq!(
            title(b"StreamTitle='Bj\xf6rk';\0\0").as_deref(),
            Some("Björk")
        );
        assert_eq!(
            title("StreamTitle='Björk';".as_bytes()).as_deref(),
            Some("Björk")
        );
        assert_eq!(title(b"StreamTitle='\x9b31m';"), None);
    }

    #[test]
    fn mp3_join_checks_the_next_header_and_counts_samples_across_bitrate_changes() {
        let mut f = Frames::default();
        let mut data = [0; 768];
        data[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0xc0]);
        data[384..388].copy_from_slice(&[0xff, 0xfa, 0x86, 0xc0]);
        for n in 0..388 {
            assert_eq!(f.scan(&data[..n]), Scan::More);
            assert_eq!(f.position(), 0.);
        }
        assert_eq!(f.scan(&data), Scan::Frame(384));
        assert_eq!((f.rate(), f.channels()), (48000, 1));
        assert_eq!(f.scan(&data[384..]), Scan::Frame(337));
        assert_eq!(f.position(), 0.048);
        data[3] = 0;
        assert_eq!(f.scan(&data), Scan::Invalid);
        data[2] = 0x90;
        data[3] = 0xc0;
        assert_eq!(f.scan(&data), Scan::Invalid);
        assert_eq!(f.scan(&[0; 4]), Scan::Invalid);
    }

    #[test]
    fn join_preserves_split_sync_and_limits_initial_junk() {
        let mut f = Frames::default();
        assert_eq!(f.scan(&[0, 0, 0xff, 0xfb, 0x94]), Scan::Skip(2));
        assert_eq!(f.scan(&[0; 65537]), Scan::Skip(65534));
        assert_eq!(f.scan(&[0; 4]), Scan::Invalid);
        assert_eq!(header(&[0xff, 0xfb, 0xee, 0]), None);
        assert_eq!(header(&[0xff, 0xfb, 0xea, 0]), Some((1441, 32000, 2)));
    }

    #[test]
    fn framing_survives_every_split() {
        let mut block = "StreamUrl='other';StreamTitle='Björk – صوت';"
            .as_bytes()
            .to_vec();
        block.resize(64, 0);
        for at in 1..block.len() {
            let mut reader = Reader::new(8192).unwrap();
            assert_eq!(reader.audio(8000), 8000);
            assert_eq!(reader.audio(300), 192);
            assert!(reader.accept(&[4]));
            assert!(reader.accept(&block[..at]));
            assert_eq!(reader.audio(100), 0);
            assert_eq!(reader.take_title(), None);
            assert!(reader.accept(&block[at..]));
            assert_eq!(reader.take_title().as_deref(), Some("Björk – صوت"));
            assert_eq!(reader.take_title(), None);
            assert_eq!(reader.audio(9000), 8192);
            assert!(reader.accept(&[0]));
            assert_eq!(reader.audio(10), 10);
        }
    }
    #[test]
    fn invalid_headers_and_metadata_cannot_change_audio_boundaries() {
        for n in [0, 511, 1_048_577, usize::MAX] {
            assert!(Reader::new(n).is_none())
        }
        let mut r = Reader::new(512).unwrap();
        assert!(!r.accept(&[1]));
        assert_eq!(r.audio(999), 512);
        assert!(r.accept(&[255]));
        assert!(!r.accept(&[0; 4081]));
        assert!(r.accept(&[255; 4080]));
        assert_eq!(r.take_title(), None);
        assert_eq!(r.audio(7), 7);
        for bad in [b"StreamTitle='x\n';".as_slice(), b"StreamTitle='x"] {
            assert_eq!(stream_title(bad), None)
        }
        assert_eq!(stream_title(b"StreamTitle='';"), Some(String::new()));
    }
}
