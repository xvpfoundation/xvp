//! One independently appendable fragment of pictures, sound or both. The tracks keep
//! their original decode clocks so an MSE timestampOffset moves them together.

use super::{Audio, Codec, Sample, Video};

const FIXED_HEADER_BUDGET: usize = 2048;
const VIDEO: u32 = 1;
const AUDIO: u32 = 2;
const MATRIX: &[u32] = &[1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30];
const SYNC: u32 = 0x0200_0000;
const DEPENDENT: u32 = 0x0101_0000;

/// How wide the picture is shown, in 65,536ths. Its height stays as it is.
fn shown(video: &Video) -> u32 {
    let plain = u32::from(video.width) << 16;
    let (width, height) = video.aspect.unwrap_or((1, 1));
    u32::try_from(u64::from(plain) * u64::from(width) / u64::from(height)).unwrap_or(plain)
}

enum Track<'a> {
    Video(&'a Video),
    Audio(&'a Audio),
}

/// Nested boxes with sizes filled in when each one ends.
#[derive(Default)]
pub(crate) struct Writer(Vec<u8>);

impl Writer {
    pub(crate) fn with_capacity(bytes: usize) -> Self {
        Self(Vec::with_capacity(bytes))
    }

    pub(crate) fn bytes(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.0
    }

    pub(crate) fn words(&mut self, values: &[u32]) {
        for value in values {
            self.0.extend_from_slice(&value.to_be_bytes());
        }
    }

    pub(crate) fn begin(&mut self, tag: &[u8; 4]) -> usize {
        let start = self.0.len();
        self.words(&[0]);
        self.0.extend_from_slice(tag);
        start
    }

    // Positions always refer to four bytes reserved by begin() or run().
    pub(crate) fn patch(&mut self, position: usize, value: usize) {
        self.0[position..position + 4].copy_from_slice(&(value as u32).to_be_bytes());
    }

    pub(crate) fn end(&mut self, start: usize) {
        self.patch(start, self.0.len() - start);
    }

    pub(crate) fn atom(&mut self, tag: &[u8; 4], values: &[u32]) {
        let start = self.begin(tag);
        self.words(values);
        self.end(start);
    }

    fn pictures(&mut self, video: &Video) {
        let entry = self.begin(&video.name);
        self.words(&[0, 1, 0, 0, 0, 0]);
        self.words(&[u32::from(video.width) << 16 | u32::from(video.height)]);
        self.words(&[72 << 16, 72 << 16, 0]);
        self.0.extend_from_slice(&1u16.to_be_bytes());
        self.0.extend_from_slice(&[0; 32]); // unnamed compressor
        self.words(&[0x0018_ffff]);
        for (name, body) in &video.boxes {
            self.filled(name, body);
        }
        if let Some((width, height)) = video.aspect {
            self.atom(b"pasp", &[width, height]);
        }
        self.end(entry);
    }

    fn filled(&mut self, tag: &[u8; 4], body: &[u8]) {
        let start = self.begin(tag);
        self.bytes(body);
        self.end(start);
    }

    fn sound(&mut self, audio: &Audio) {
        let entry = self.begin(match audio.codec {
            Codec::Aac | Codec::Mp3 => b"mp4a",
            Codec::Ac3 => b"ac-3",
            Codec::Eac3 => b"ec-3",
        });
        // The field has room for less than 65,536. The clock of the track says it too.
        let rate = u16::try_from(audio.rate).unwrap_or_default();
        self.words(&[
            0,
            1,
            0,
            0,
            u32::from(audio.channels) << 16 | 16,
            0,
            u32::from(rate) << 16,
        ]);
        match audio.codec {
            Codec::Aac => self.stream(0x40, Some(&audio.config)),
            // The number says whether it uses the low rates of MPEG-2.
            Codec::Mp3 => self.stream(if audio.rate < 32_000 { 0x69 } else { 0x6b }, None),
            Codec::Ac3 => self.filled(b"dac3", &audio.config),
            Codec::Eac3 => self.filled(b"dec3", &audio.config),
        }
        self.end(entry);
    }

    // What an MPEG-4 decoder has to know. No size reaches 128, which takes two bytes.
    fn stream(&mut self, object: u8, config: Option<&[u8]>) {
        let start = self.begin(b"esds");
        self.words(&[0]);
        let specific = config.map_or(0, |config| 2 + config.len() as u8);
        self.0.extend_from_slice(&[
            3,
            21 + specific,
            0,
            AUDIO as u8,
            0, // ES descriptor
            4,
            13 + specific,
            object,
            0x15, // MPEG-4 audio decoder descriptor
        ]);
        self.0.extend_from_slice(&[0; 11]); // unspecified buffer size and bitrates
        if let Some(config) = config {
            self.0.extend_from_slice(&[5, config.len() as u8]);
            self.0.extend_from_slice(config);
        }
        self.0.extend_from_slice(&[6, 1, 2]); // predefined MP4 sync layer
        self.end(start);
    }

    fn track(&mut self, track: Track) {
        let (id, scale) = match track {
            Track::Video(_) => (VIDEO, 90_000),
            Track::Audio(audio) => (AUDIO, audio.rate),
        };
        let picture = id == VIDEO;
        let trak = self.begin(b"trak");
        let tkhd = self.begin(b"tkhd");
        self.words(&[
            7,
            0,
            0,
            id,
            0,
            0,
            0,
            0,
            0,
            if picture { 0 } else { 1 << 24 },
        ]);
        self.words(MATRIX);
        self.words(&match track {
            Track::Video(video) => [shown(video), u32::from(video.height) << 16],
            Track::Audio(_) => [0, 0],
        });
        self.end(tkhd);
        let mdia = self.begin(b"mdia");
        self.atom(b"mdhd", &[0, 0, 0, scale, 0, 0x55c4_0000]); // language und
        let handler = self.begin(b"hdlr");
        self.words(&[0, 0]);
        self.0
            .extend_from_slice(if picture { b"vide" } else { b"soun" });
        self.words(&[0; 3]);
        self.0.push(0);
        self.end(handler);
        let minf = self.begin(b"minf");
        if picture {
            self.atom(b"vmhd", &[1, 0, 0]);
        } else {
            self.atom(b"smhd", &[0, 0]);
        }
        let dinf = self.begin(b"dinf");
        let dref = self.begin(b"dref");
        self.words(&[0, 1]);
        self.atom(b"url ", &[1]); // self-contained
        self.end(dref);
        self.end(dinf);
        let stbl = self.begin(b"stbl");
        let stsd = self.begin(b"stsd");
        self.words(&[0, 1]);
        match track {
            Track::Video(video) => self.pictures(video),
            Track::Audio(audio) => self.sound(audio),
        }
        self.end(stsd);
        self.atom(b"stts", &[0, 0]);
        self.atom(b"stsc", &[0, 0]);
        self.atom(b"stsz", &[0, 0, 0]);
        self.atom(b"stco", &[0, 0]);
        self.end(stbl);
        self.end(minf);
        self.end(mdia);
        self.end(trak);
    }

    fn init(&mut self, video: Option<&Video>, audio: Option<&Audio>) {
        let ftyp = self.begin(b"ftyp");
        self.0.extend_from_slice(b"iso6\0\0\0\x01iso6isomavc1mp41");
        self.end(ftyp);
        let moov = self.begin(b"moov");
        let mvhd = self.begin(b"mvhd");
        self.words(&[0, 0, 0, 1000, 0, 1 << 16, 1 << 24, 0, 0]);
        self.words(MATRIX);
        self.words(&[0, 0, 0, 0, 0, 0, 3]);
        self.end(mvhd);
        let tracks = [video.map(Track::Video), audio.map(Track::Audio)];
        for track in tracks.into_iter().flatten() {
            self.track(track);
        }
        let mvex = self.begin(b"mvex");
        if video.is_some() {
            self.atom(b"trex", &[0, VIDEO, 1, 0, 0, 0]);
        }
        if let Some(audio) = audio {
            self.atom(b"trex", &[0, AUDIO, 1, audio.unit, 0, SYNC]);
        }
        self.end(mvex);
        self.end(moov);
    }

    // Return the data_offset field for patching after both runs are known.
    fn run(&mut self, id: u32, unit: u32, samples: &[Sample]) -> Option<usize> {
        let mut dts = samples.first()?.dts;
        let traf = self.begin(b"traf");
        self.atom(b"tfhd", &[0x0002_0000, id]); // default-base-is-moof
        self.atom(b"tfdt", &[1 << 24, (dts >> 32) as u32, dts as u32]);
        let trun = self.begin(b"trun");
        // Sound inherits duration and sync flags from trex, unless there is a gap. Video
        // carries explicit duration, size, flags and composition offset per sample.
        let steady = samples.iter().all(|s| s.duration == unit);
        let flags = if id == AUDIO {
            if steady { 0x201 } else { 0x301 }
        } else if samples.iter().any(|s| s.pts < s.dts) {
            0x0100_0f01
        } else {
            0x0f01
        };
        self.words(&[flags, samples.len() as u32]);
        let offset = self.0.len();
        self.words(&[0]);
        for sample in samples {
            if sample.dts != dts || sample.duration == 0 || sample.bytes.is_empty() {
                return None;
            }
            dts = dts.checked_add(u64::from(sample.duration))?;
            let size = sample.bytes.len() as u32;
            if id == VIDEO {
                let cts = i32::try_from(i128::from(sample.pts) - i128::from(sample.dts)).ok()?;
                let sync = if sample.key { SYNC } else { DEPENDENT };
                self.words(&[sample.duration, size, sync, cts as u32]);
            } else if sample.pts != sample.dts {
                return None;
            } else if steady {
                self.words(&[size]);
            } else {
                self.words(&[sample.duration, size]);
            }
        }
        self.end(trun);
        self.end(traf);
        Some(offset)
    }
}

/// Write what there is of both, if that takes no more bytes than the limit.
pub(super) fn mux(video: Option<Video>, audio: Option<Audio>, limit: usize) -> Option<Vec<u8>> {
    let bad = |v: &Video| v.width == 0 || v.height == 0 || v.boxes.is_empty();
    let strange = |a: &Audio| {
        !(1..=8).contains(&a.channels) || !(1..=96_000).contains(&a.rate) || a.config.len() > 64
    };
    if video.as_ref().is_some_and(bad)
        || audio.as_ref().is_some_and(strange)
        || (video.is_none() && audio.is_none())
    {
        return None;
    }
    // Bound every variable-length field before allocating. Reserve enough
    // room for the fixed headers too, without copying media into a scratch box.
    let boxes = video.iter().flat_map(|v| &v.boxes);
    let config: usize = boxes.map(|(_, body)| 8 + body.len()).sum();
    let mut size = FIXED_HEADER_BUDGET.checked_add(config)?;
    let pictures = video.as_ref().map(|v| (&v.samples, 16));
    let sound = audio.as_ref().map(|a| (&a.samples, 8));
    for (samples, stride) in [pictures, sound].into_iter().flatten() {
        size = size.checked_add(samples.len().checked_mul(stride)?)?;
        for sample in samples {
            size = size.checked_add(sample.bytes.len())?;
        }
    }
    if size > limit {
        return None;
    }
    let mut out = Writer(Vec::new());
    out.0.try_reserve_exact(size).ok()?;
    out.init(video.as_ref(), audio.as_ref());
    let moof = out.begin(b"moof");
    out.atom(b"mfhd", &[0, 1]);
    let mut runs = Vec::new();
    let tracks = [
        video.map(|v| (VIDEO, 0, v.samples)),
        audio.map(|a| (AUDIO, a.unit, a.samples)),
    ];
    for (id, unit, samples) in tracks.into_iter().flatten() {
        runs.push((out.run(id, unit, &samples)?, samples));
    }
    out.end(moof);
    let mdat = out.begin(b"mdat");
    for (offset, samples) in runs {
        out.patch(offset, out.0.len() - moof);
        for sample in samples {
            out.0.extend_from_slice(&sample.bytes);
        }
    }
    out.end(mdat);
    (out.0.len() <= size).then_some(out.0)
}

#[cfg(test)]
mod tests {
    use super::super::MAX_SEGMENT;
    use super::*;

    fn tracks() -> (Video, Audio) {
        let frame = |dts, pts, duration, key, bytes| Sample {
            dts,
            pts,
            duration,
            key,
            bytes,
        };
        let v = 5_000_000_000;
        let a = 4_500_000_000;
        let video = Video {
            name: *b"avc1",
            width: 640,
            height: 360,
            aspect: None,
            boxes: vec![(*b"avcC", vec![1, 100, 0, 31, 255])],
            samples: vec![
                frame(v, v, 3_000, true, vec![1, 2]),
                frame(v + 3_000, v + 6_000, 3_000, false, vec![3]),
                frame(v + 6_000, v + 3_000, 3_750, false, vec![4, 5]),
            ],
        };
        let audio = Audio {
            codec: Codec::Aac,
            rate: 44_100,
            channels: 1,
            unit: 1024,
            config: vec![0x12, 8],
            samples: vec![
                frame(a, a, 1024, true, vec![6]),
                frame(a + 1024, a + 1024, 1024, true, vec![7, 8]),
            ],
            rest: None,
        };
        (video, audio)
    }

    fn take<'a>(data: &mut &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
        let size = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
        assert_eq!(&data[4..8], tag);
        let (atom, rest) = data.split_at(size);
        *data = rest;
        &atom[8..]
    }

    fn words(data: &[u8]) -> Vec<u32> {
        let (words, tail) = data.as_chunks::<4>();
        assert!(tail.is_empty());
        words.iter().copied().map(u32::from_be_bytes).collect()
    }

    #[test]
    fn preserves_both_clocks_sync_flags_reordered_pts_and_payload_offsets() {
        let (video, audio) = tracks();
        let bytes = mux(Some(video), Some(audio), MAX_SEGMENT).unwrap();
        let mut file = bytes.as_slice();
        take(&mut file, b"ftyp");
        let mut moov = take(&mut file, b"moov");
        take(&mut moov, b"mvhd");
        for (id, rate) in [(1, 90_000), (2, 44_100)] {
            let mut track = take(&mut moov, b"trak");
            assert_eq!(words(take(&mut track, b"tkhd"))[3], id);
            let mut media = take(&mut track, b"mdia");
            assert_eq!(words(take(&mut media, b"mdhd"))[3], rate);
            take(&mut media, b"hdlr");
            let mut minf = take(&mut media, b"minf");
            take(&mut minf, if id == 1 { b"vmhd" } else { b"smhd" });
            take(&mut minf, b"dinf");
            let mut stbl = take(&mut minf, b"stbl");
            let mut entry = &take(&mut stbl, b"stsd")[8..];
            if id == 1 {
                let avc = take(&mut entry, b"avc1");
                assert_eq!(&avc[24..28], &[2, 128, 1, 104]);
                assert_eq!(take(&mut &avc[78..], b"avcC"), [1, 100, 0, 31, 255]);
            } else {
                let aac = take(&mut entry, b"mp4a");
                assert_eq!(&aac[16..20], &[0, 1, 0, 16]);
                let esds = take(&mut &aac[28..], b"esds");
                assert!(esds.ends_with(&[5, 2, 0x12, 8, 6, 1, 2]));
            }
        }
        let mut mvex = take(&mut moov, b"mvex");
        take(&mut mvex, b"trex");
        assert_eq!(
            words(take(&mut mvex, b"trex")),
            [0, 2, 1, 1024, 0, 0x0200_0000]
        );
        let mut moof = take(&mut file, b"moof");
        let offset = moof.len() as u32 + 16; // include both moof and mdat headers
        take(&mut moof, b"mfhd");
        let mut run = |id, time| {
            let mut traf = take(&mut moof, b"traf");
            assert_eq!(words(take(&mut traf, b"tfhd")), [0x20000, id]);
            let tfdt = take(&mut traf, b"tfdt");
            assert_eq!(&tfdt[..4], &[1, 0, 0, 0]);
            assert_eq!(u64::from_be_bytes(tfdt[4..].try_into().unwrap()), time);
            words(take(&mut traf, b"trun"))
        };
        assert_eq!(
            run(1, 5_000_000_000),
            [
                0x0100_0f01,
                3,
                offset,
                3000,
                2,
                0x0200_0000,
                0,
                3000,
                1,
                0x0101_0000,
                3000,
                3750,
                2,
                0x0101_0000,
                (-3000i32) as u32,
            ]
        );
        assert_eq!(run(2, 4_500_000_000), [0x201, 2, offset + 5, 1, 2]);
        assert_eq!(take(&mut file, b"mdat"), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(file.is_empty());
    }

    #[test]
    fn tells_the_shape_of_a_sample_and_the_width_that_follows_from_it() {
        let states = |aspect| {
            let (mut video, audio) = tracks();
            video.aspect = aspect;
            let bytes = mux(Some(video), Some(audio), usize::MAX).unwrap();
            let after = |tag: &[u8]| {
                let at = bytes.windows(4).position(|name| name == tag)?;
                Some(&bytes[at + 4..])
            };
            let size = words(&after(b"tkhd").unwrap()[76..84]);
            (size, after(b"pasp").map(|body| words(&body[..8])))
        };
        assert_eq!(states(None), (vec![640 << 16, 360 << 16], None));
        let anamorphic = (vec![(853 << 16) + 21_845, 360 << 16], Some(vec![4, 3]));
        assert_eq!(states(Some((4, 3))), anamorphic);
        // No track is that wide, so it only states the samples.
        let absurd = (vec![640 << 16, 360 << 16], Some(vec![65_535, 1]));
        assert_eq!(states(Some((65_535, 1))), absurd);
    }

    #[test]
    fn declines_gaps_unrepresentable_clocks_and_excessive_output() {
        let (mut video, audio) = tracks();
        video.samples[1].dts += 1;
        assert!(mux(Some(video), Some(audio), MAX_SEGMENT).is_none());
        let (video, mut audio) = tracks();
        audio.samples[0].duration = 1023; // The next one starts later.
        assert!(mux(Some(video), Some(audio), MAX_SEGMENT).is_none());
        let (mut video, audio) = tracks();
        video.samples[2].pts = u64::MAX;
        assert!(mux(Some(video), Some(audio), MAX_SEGMENT).is_none());
        let (video, mut audio) = tracks();
        audio.samples.clear();
        assert!(mux(Some(video), Some(audio), MAX_SEGMENT).is_none());
        let (mut video, audio) = tracks();
        video.samples[0].bytes = vec![0; MAX_SEGMENT];
        assert!(mux(Some(video), Some(audio), MAX_SEGMENT).is_none());
    }

    #[test]
    fn writes_one_track_the_shape_of_a_sample_and_a_gap() {
        let has = |bytes: &[u8], tag: &[u8]| bytes.windows(tag.len()).any(|w| w == tag);
        let (mut video, mut audio) = tracks();
        video.aspect = Some((4, 3));
        let film = mux(Some(video), None, MAX_SEGMENT).unwrap();
        assert!(has(&film, b"pasp\0\0\0\x04\0\0\0\x03"));
        assert!(has(&film, b"vide") && !has(&film, b"soun"));
        audio.samples[0].duration = 5000;
        audio.samples[1].dts += 5000 - 1024;
        audio.samples[1].pts = audio.samples[1].dts;
        let song = mux(None, Some(audio), MAX_SEGMENT).unwrap();
        assert!(!has(&song, b"vide") && has(&song, b"soun"));
        let run = song.windows(4).position(|w| w == b"trun").unwrap() + 4;
        let [flags, count, _, rest @ ..] = &words(&song[run..run + 28])[..] else {
            panic!()
        };
        assert_eq!((*flags, *count), (0x301, 2));
        assert_eq!(rest, [5000, 1, 1024, 2]);
        assert!(mux(None, None, MAX_SEGMENT).is_none());
    }
}
