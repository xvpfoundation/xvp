//! Read common media files on the page, without the general demuxer. The host
//! moves bytes. Every decision about them is made here.

use js_sys::{Array, Object, Reflect, Uint8Array, Uint16Array};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use xvp_core::file::{Cursor, File, Kind, Opening, Packing, Part, Sample, Step, Track};

/// A clear AAC-LC track for the browser's audio decoder. Rate, channels and
/// configuration length, then the configuration bytes and one row per packet
/// (offset, size and presentation time in microseconds).
#[wasm_bindgen]
pub fn aac_packets(setup: &[u8], media: &[u8]) -> Option<Vec<f64>> {
    let header = xvp_core::fragment::Header::read(setup)?;
    let [track] = header.tracks() else {
        return None;
    };
    if header.is_protected()
        || track.kind != Kind::Audio
        || track.codec != "aac"
        || !(1..=2).contains(&track.channels)
        || !(8000..=96000).contains(&track.sample_rate)
        || !(2..=64).contains(&track.config.len())
        || track.config[0] >> 3 != 2
    {
        return None;
    }
    // Keep the staging work of a single decode bounded. Longer and unusual
    // fragments still have the streaming decoder in the worker.
    let samples = header.samples_up_to(media, 512)?;
    if samples.is_empty() {
        return None;
    }
    let mut rows = vec![
        f64::from(track.sample_rate),
        f64::from(track.channels),
        track.config.len() as f64,
    ];
    rows.extend(track.config.iter().copied().map(f64::from));
    for sample in samples {
        rows.extend([
            sample.offset as f64,
            sample.size as f64,
            (sample.present.as_seconds() * 1e6).round(),
        ]);
    }
    Some(rows)
}

#[test]
fn streamed_sound_needs_its_setup_and_every_packet() {
    let file = include_bytes!("../../../testdata/stream/english.mp4");
    let (setup, media) = file.split_at(765);
    let packets = aac_packets(setup, &media[..6129]).unwrap();
    assert_eq!(packets[0], 48_000.);
    let rows = &packets[3 + packets[2] as usize..];
    assert_eq!(rows.len(), 91 * 3);
    let header = xvp_core::fragment::Header::read(setup).unwrap();
    assert!(header.samples_up_to(&media[..6129], 90).is_none());
    assert_eq!(header.samples_up_to(&media[..6129], 91).unwrap().len(), 91);
    assert!(
        rows.as_chunks::<3>()
            .0
            .iter()
            .all(|row| row[0] + row[1] <= 6129.)
    );
    let next = aac_packets(setup, &media[6129..6129 + 6507]).unwrap();
    assert_eq!(rows[2], -21_333.);
    assert_eq!(next[5 + next[2] as usize], 1_920_000.);
    assert!(aac_packets(setup, &media[..6128]).is_none());
    assert!(aac_packets(&[], media).is_none());
}

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** One track of a file. Its position in the list is its index. */
export type FileTrackInfo = {
  kind: 'video' | 'audio' | 'text' | 'other'
  codec: string
  language: string
  title: string
  /** Whether the author wants it to play without a choice by the viewer. */
  enabled: boolean
  forced: boolean
  description: boolean
  width: number
  height: number
  rotation: number
  sarNum: number
  sarDen: number
  fps: number
  srgb420: boolean
  /** Primaries, transfer and matrix in the numbers of H.273, and 1 for a full range. */
  color?: Uint16Array
  dolby: boolean
  profile: number
  level: number
  rate: number
  channels: number
  /** By how much the times of the samples are rounded, in microseconds. */
  tickUs: number
  /** Decoder configuration, if the codec has any. */
  extra?: Uint8Array<ArrayBuffer>
  /** Bytes that every sample begins with, and that the file leaves out. */
  prefix?: Uint8Array<ArrayBuffer>
  /** Whether each sample is a zlib stream. */
  zlib: boolean
  /** How many lines precede the text of a caption. */
  lines: number
}
/** A stretch of the file in bytes. */
export type FilePart = [offset: number, size: number]
/** What a file says about itself. Times are in seconds. */
export type FileInfo = {
  format: string
  duration: number
  origin: number
  /** Where the last sound or picture ends in the file, if a list tells. */
  end?: number
  chapters: { start: number; end: number; title: string }[]
  tags: [name: string, value: string][]
  cover?: FilePart
  fonts: FilePart[]
  tracks: FileTrackInfo[]
}
"#;

fn object<const N: usize>(fields: [(&str, JsValue); N]) -> Object {
    let object = Object::new();
    for (name, value) in fields {
        // Setting a field of a plain object cannot fail.
        let _ = Reflect::set(&object, &name.into(), &value);
    }
    object
}

fn bytes(data: &[u8]) -> JsValue {
    if data.is_empty() {
        JsValue::UNDEFINED
    } else {
        Uint8Array::from(data).into()
    }
}

fn describe(track: &Track) -> Object {
    let kind = match track.kind {
        Kind::Video => "video",
        Kind::Audio => "audio",
        Kind::Text => "text",
        Kind::Other => "other",
    };
    // H.273: BT.709 primaries and matrix, sRGB transfer, limited range.
    let srgb = track.codec == "h264" && track.color == Some([1, 13, 1, 0]);
    object([
        ("kind", kind.into()),
        ("codec", track.codec.into()),
        ("language", (&*track.language).into()),
        ("title", (&*track.title).into()),
        ("enabled", track.enabled.into()),
        ("forced", track.forced.into()),
        ("description", track.description.into()),
        ("width", track.width.into()),
        ("height", track.height.into()),
        ("rotation", track.rotation.into()),
        ("sarNum", track.aspect.0.into()),
        ("sarDen", track.aspect.1.into()),
        ("fps", track.rate.into()),
        ("srgb420", srgb.into()),
        (
            "color",
            track.color.map_or(JsValue::UNDEFINED, |color| {
                Uint16Array::from(&color[..]).into()
            }),
        ),
        ("dolby", track.dolby.into()),
        ("profile", track.profile.into()),
        ("level", track.level.into()),
        ("rate", track.sample_rate.into()),
        ("channels", track.channels.into()),
        ("tickUs", track.rounding().into()),
        ("extra", bytes(&track.config)),
        (
            "prefix",
            match &track.packing {
                Packing::Prefix(prefix) => bytes(prefix),
                _ => JsValue::UNDEFINED,
            },
        ),
        ("zlib", (track.packing == Packing::Zlib).into()),
        (
            "lines",
            match track.packing {
                Packing::Lines(count) => count.into(),
                _ => 0.into(),
            },
        ),
    ])
}

fn part(part: &Part) -> JsValue {
    Array::of2(&(part.offset as f64).into(), &part.size.into()).into()
}

/// So many bytes tell what most files are, and where a movie goes on.
const HEAD: usize = 16;

/// A file whose header is being read, and then its reader or nothing.
#[wasm_bindgen]
pub struct MediaFile {
    opening: Opening,
    offset: u64,
    count: usize,
    /// Whether the first bytes of a read can be enough.
    peeks: bool,
    /// How much this step takes if they are not.
    whole: usize,
    file: Option<Rc<File>>,
}

#[wasm_bindgen]
impl MediaFile {
    /// Begin with the length of the file in bytes.
    #[wasm_bindgen(constructor)]
    pub fn new(size: f64) -> Self {
        let opening = Opening::new(size as u64);
        let step = opening.start();
        let mut file = Self {
            opening,
            offset: 0,
            count: 0,
            peeks: true,
            whole: 0,
            file: None,
        };
        file.settle(step);
        file
    }

    /// The file is on this device, where many small reads take no time. Say so
    /// before the first read.
    pub fn nearby(&mut self) {
        self.opening.nearby();
        (self.peeks, self.count) = (false, self.whole);
    }

    /// The host has no other reader, so list a sound or a subtitle that this one
    /// does not understand and read the rest. Say so before the first read.
    pub fn alone(&mut self) {
        self.opening.alone();
    }

    fn settle(&mut self, step: Step<Option<File>>) {
        (self.count, self.whole) = (0, 0);
        match step {
            Step::Read { offset, count } => {
                self.peeks &= self.opening.ahead() == 0;
                let first = if self.peeks { HEAD } else { count };
                (self.offset, self.count, self.whole) = (offset, count.min(first), count);
            }
            Step::Done(file) => {
                self.file = file.map(Rc::new);
                // A page is told once what a file says about itself. The index can wait for
                // the first cursor that needs it.
                if self.file.is_some()
                    && !self.opening.is_told()
                    && let Step::Read { offset, count } = self.opening.later()
                {
                    (self.offset, self.count) = (offset, count);
                }
            }
        }
    }

    /// Where to read next.
    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> f64 {
        self.offset as f64
    }

    /// How many bytes to read next, or 0 once everything is known or the file
    /// turned out to need the general demuxer.
    #[wasm_bindgen(getter)]
    pub fn count(&self) -> usize {
        self.count
    }

    /// Supply exactly those bytes.
    pub fn provide(&mut self, bytes: &[u8]) {
        if bytes.len() < self.whole && !self.opening.enough(bytes) {
            (self.peeks, self.count) = (false, self.whole);
            return;
        }
        let step = self.opening.provide(bytes);
        self.settle(step);
    }

    /// Everything the header says. Undefined for a declined file.
    #[wasm_bindgen(unchecked_return_type = "FileInfo | undefined")]
    pub fn describe(&self) -> Option<Object> {
        let file = self.file.as_ref()?;
        let about = file.about();
        let chapters = about.chapters.iter().map(|chapter| {
            object([
                ("start", chapter.start.into()),
                ("end", chapter.end.into()),
                ("title", (&*chapter.title).into()),
            ])
        });
        let tags = about.tags.text.iter();
        let tags = tags.map(|(name, value)| Array::of2(&(*name).into(), &(&**value).into()));
        let cover = about.cover.as_ref();
        Some(object([
            ("format", file.format().into()),
            ("duration", about.duration.into()),
            ("origin", about.origin.into()),
            ("end", file.end().map(|end| end as f64).into()),
            ("chapters", chapters.collect::<Array>().into()),
            ("tags", tags.collect::<Array>().into()),
            ("cover", cover.map_or(JsValue::UNDEFINED, part)),
            (
                "fonts",
                about.fonts.iter().map(part).collect::<Array>().into(),
            ),
            (
                "tracks",
                about.tracks.iter().map(describe).collect::<Array>().into(),
            ),
        ]))
    }

    /// Read a track from the sample that decoding needs for `seconds`.
    pub fn seek(&self, index: usize, seconds: f64) -> Option<MediaCursor> {
        let file = Rc::clone(self.file.as_ref()?);
        let cursor = file.seek(index, seconds)?;
        let scale = 1e6 / f64::from(file.about().tracks[index].scale);
        Some(MediaCursor {
            file,
            cursor,
            scale,
            first: None,
            offset: 0,
            count: 0,
        })
    }

    /// Whether a decoder can take a picture that is shown before the one it began with.
    pub fn decodable(&self, index: usize, picture: &[u8]) -> bool {
        let track = |file: &Rc<File>| Some(file.about().tracks.get(index)?.decodable(picture));
        self.file.as_ref().and_then(track).unwrap_or(true)
    }
}

/// A position in one track. It keeps the file alive on its own.
#[wasm_bindgen]
pub struct MediaCursor {
    file: Rc<File>,
    cursor: Cursor,
    /// Microseconds in one tick.
    scale: f64,
    /// The time of the first sample.
    first: Option<i64>,
    offset: u64,
    count: usize,
}

impl MediaCursor {
    pub(crate) fn seek_picture(&self, seconds: f64) -> Option<f64> {
        let ticks = self.file.seek_picture(&self.cursor, seconds)?;
        Some((ticks as f64 * self.scale).round())
    }
}

#[wasm_bindgen]
impl MediaCursor {
    /// Offset, size, timestamp, duration and flags of up to `count` samples in turn,
    /// with times in microseconds. The flags are 1 for one that decoding can start
    /// with, plus 2 for one that the next one continues, plus 4 for one that is shown
    /// before the first one, see [`MediaFile::decodable`]. Nothing if the file has to be
    /// read first, and nothing without such a wish at the end of the track.
    pub fn next(&mut self, count: usize) -> Vec<f64> {
        self.count = 0;
        let mut rows = Vec::with_capacity(5 * count);
        while rows.len() < 5 * count {
            let Sample {
                offset,
                size,
                time,
                duration,
                key,
                more,
            } = match self.file.next(&mut self.cursor) {
                Step::Done(Some(sample)) => sample,
                Step::Done(None) => break,
                // The samples so far do not have to wait for this.
                Step::Read { offset, count } => {
                    (self.offset, self.count) = (offset, count);
                    break;
                }
            };
            // A writer without a new picture can repeat the last one this way.
            if size == 0 {
                continue;
            }
            let first = *self.first.get_or_insert(time);
            rows.extend([
                offset as f64,
                size.into(),
                (time as f64 * self.scale).round(),
                duration as f64 * self.scale,
                f64::from(
                    u8::from(key) | u8::from(more) << 1 | u8::from(!key && time < first) << 2,
                ),
            ]);
        }
        rows
    }

    /// Where to read next.
    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> f64 {
        self.offset as f64
    }

    /// How many bytes to read before the next samples can be told, or 0.
    #[wasm_bindgen(getter)]
    pub fn count(&self) -> usize {
        self.count
    }

    /// Supply exactly those bytes.
    pub fn provide(&mut self, bytes: &[u8]) {
        self.count = 0;
        self.cursor.provide(bytes);
    }

    /// How far the file has been read in microseconds, if that is known. Captions
    /// can be minutes apart.
    #[wasm_bindgen(getter)]
    pub fn reached(&self) -> Option<f64> {
        let time = self.cursor.reached()?;
        Some(time as f64 * self.scale)
    }
}
