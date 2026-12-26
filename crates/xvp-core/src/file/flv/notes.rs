//! What a writer says about its file. None of it is sure, and much of it is missing.

use super::amf::{self, Value};
use super::seek::Cue;
use crate::file::track::Track;
use crate::file::{Kind, Tags};

/// The notes of a file, as far as anything here needs them.
#[derive(Default)]
pub struct Notes {
    /// When the film ends, in seconds.
    pub duration: Option<f64>,
    /// Width and height of the pictures.
    pub size: (u32, u32),
    /// Pictures per second, or zero.
    pub rate: f64,
    /// Whether FFmpeg wrote the file.
    pub ffmpeg: bool,
    pub tags: Tags,
    /// How long the file is in bytes.
    length: Option<f64>,
    /// Whether there is sound, and whether there are pictures.
    has: [Option<bool>; 2],
    /// Whether they have a codec.
    codecs: [bool; 2],
    /// Where independent pictures are, in seconds and in bytes.
    times: Vec<f64>,
    places: Vec<f64>,
}

fn index(kind: Kind) -> usize {
    usize::from(kind == Kind::Video)
}

impl Notes {
    /// Read the notes in a tag. What an earlier one said stays.
    pub fn read(&mut self, note: &[u8]) {
        let mut name: &[u8] = &[];
        let (mut times, mut places) = (Vec::new(), Vec::new());
        amf::read(note, &mut |names, value| match (names, value) {
            ([], Value::Text(text)) => name = text,
            _ if name != b"onMetaData" => {}
            (&[field], _) => self.field(field, value),
            ([b"keyframes", b"times"], Value::Number(time)) => times.push(time),
            ([b"keyframes", b"filepositions"], Value::Number(place)) => places.push(place),
            _ => {}
        });
        if self.times.is_empty() {
            (self.times, self.places) = (times, places);
        }
    }

    fn field(&mut self, name: &[u8], value: Value) {
        match (name, value) {
            (b"videocodecid", Value::Number(0.)) => {}
            (b"videocodecid", _) => self.codecs[1] = true,
            (b"audiocodecid", _) => self.codecs[0] = true,
            (b"hasAudio", Value::Flag(has)) => _ = self.has[0].get_or_insert(has),
            (b"hasVideo", Value::Flag(has)) => _ = self.has[1].get_or_insert(has),
            (_, Value::Number(number)) if number.is_finite() && number > 0. => match name {
                b"duration" => _ = self.duration.get_or_insert(number),
                b"filesize" | b"fileSize" | b"bytelength" => {
                    self.length.get_or_insert(number);
                }
                b"framerate" if self.rate == 0. => self.rate = number,
                b"width" if self.size.0 == 0 => self.size.0 = number as u32,
                b"height" if self.size.1 == 0 => self.size.1 = number as u32,
                _ => {}
            },
            (b"encoder", Value::Text(text)) => self.ffmpeg |= text.starts_with(b"Lavf"),
            (_, Value::Text(text)) => {
                let field = match name {
                    b"title" => "title",
                    b"artist" => "artist",
                    b"album" => "album",
                    b"album_artist" => "album_artist",
                    b"composer" => "composer",
                    b"genre" => "genre",
                    b"date" => "date",
                    b"copyright" => "copyright",
                    b"track" => "track",
                    b"disc" => "disc",
                    _ => return,
                };
                self.tags.push(Some(field), text);
            }
            _ => {}
        }
    }

    /// Whether the file has sound or pictures, if the notes tell.
    pub fn has(&self, kind: Kind) -> Option<bool> {
        let index = index(kind);
        self.has[index].or(self.codecs[index].then_some(true))
    }

    /// Whether they were written for a file of this length. Then nothing was cut off since.
    pub fn is_whole(&self, size: u64) -> bool {
        self.length == Some(size as f64)
    }

    /// The places between two others where independent pictures are, in order. Nothing if
    /// the lists contradict themselves.
    pub fn index(&self, from: u64, to: u64) -> Vec<Cue> {
        let mut cues: Vec<Cue> = Vec::new();
        if self.times.len() != self.places.len() {
            return cues;
        }
        for (&time, &place) in self.times.iter().zip(&self.places) {
            // The rest of a file can be missing, and some lists begin with its header.
            if !(from as f64..to as f64).contains(&place) || !(0. ..1e9).contains(&time) {
                continue;
            }
            let cue = Cue {
                time: (time * 1e3).round() as i64,
                at: place as u64,
            };
            match cues.last() {
                Some(last) if last.at == cue.at => {}
                Some(last) if last.at > cue.at || last.time > cue.time => return Vec::new(),
                _ => cues.push(cue),
            }
        }
        cues
    }
}

/// Take what the pictures were made for from the notes that come with them.
pub fn colors(track: &mut Track, note: &[u8]) {
    const PLACES: [&[u8]; 8] = [
        b"greenX",
        b"greenY",
        b"blueX",
        b"blueY",
        b"redX",
        b"redY",
        b"whitePointX",
        b"whitePointY",
    ];
    const LIGHTS: [&[u8]; 2] = [b"maxLuminance", b"minLuminance"];
    let mut color = [2, 2, 2, 0];
    let (mut places, mut lights, mut most) = ([None; 8], [None; 2], [0; 2]);
    amf::read(note, &mut |names, value| {
        let (&[group, name], Value::Number(number)) = (names, value) else {
            return;
        };
        let find = |names: &[&[u8]]| names.iter().position(|known| *known == name);
        // In steps of 0.00002, and of 0.0001 candelas on a square meter.
        let step = |scale: f64, most: f64| {
            Some((number * scale).round()).filter(|n| (0. ..=most).contains(n))
        };
        match group {
            b"colorConfig" => {
                let code = number as u16;
                match name {
                    b"colorPrimaries" => color[0] = code,
                    b"transferCharacteristics" => color[1] = code,
                    b"matrixCoefficients" => color[2] = code,
                    _ => {}
                }
            }
            b"hdrCll" => match name {
                b"maxCLL" => most[0] = number as u16,
                b"maxFall" => most[1] = number as u16,
                _ => {}
            },
            b"hdrMdcv" => {
                if let Some(place) = find(&PLACES).and_then(|at| places.get_mut(at)) {
                    *place = step(5e4, 5e4).map(|place| place as u16);
                } else if let Some(light) = find(&LIGHTS).and_then(|at| lights.get_mut(at)) {
                    *light = step(1e4, u32::MAX.into()).map(|light| light as u32);
                }
            }
            _ => {}
        }
    });
    track.color = (color != [2, 2, 2, 0]).then_some(color);
    let places: Option<Vec<u16>> = places.into_iter().collect();
    if let (Some(places), [Some(most), Some(least)]) = (places, lights) {
        let mut record: Vec<_> = places
            .iter()
            .flat_map(|place| place.to_be_bytes())
            .collect();
        record.extend(most.to_be_bytes());
        record.extend(least.to_be_bytes());
        track.record(*b"mdcv", &record);
    }
    if most != [0, 0] {
        track.record(*b"clli", most.map(u16::to_be_bytes).as_flattened());
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A name as notes have it.
    pub fn name(name: &str) -> Vec<u8> {
        [&(name.len() as u16).to_be_bytes()[..], name.as_bytes()].concat()
    }

    pub fn text(text: &str) -> Vec<u8> {
        [&[2][..], &name(text)].concat()
    }

    pub fn number(number: f64) -> Vec<u8> {
        [&[0][..], &number.to_be_bytes()].concat()
    }

    pub fn numbers(all: &[f64]) -> Vec<u8> {
        let count = (all.len() as u32).to_be_bytes();
        let all: Vec<_> = all.iter().map(|&one| number(one)).collect();
        [&[10][..], &count, &all.concat()].concat()
    }

    pub fn object(fields: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let fields = fields.iter();
        let fields: Vec<_> = fields
            .map(|(field, value)| [name(field), value.clone()].concat())
            .collect();
        [&[3][..], &fields.concat(), &[0, 0, 9]].concat()
    }

    pub fn note(fields: &[(&str, Vec<u8>)]) -> Vec<u8> {
        [text("onMetaData"), object(fields)].concat()
    }

    fn read(fields: &[(&str, Vec<u8>)]) -> Notes {
        let mut notes = Notes::default();
        notes.read(&note(fields));
        notes
    }

    #[test]
    fn notes_describe_a_film() {
        let mut notes = read(&[
            ("duration", number(12.5)),
            ("width", number(640.)),
            ("height", number(360.)),
            ("framerate", number(25.)),
            ("videocodecid", number(7.)),
            ("filesize", number(1000.)),
            ("encoder", text("Lavf63.1.100")),
            ("title", text("A film")),
            ("artist", text("Someone")),
            ("comment", text("Not for others")),
        ]);
        assert_eq!(
            (notes.duration, notes.size, notes.rate),
            (Some(12.5), (640, 360), 25.)
        );
        assert!(notes.ffmpeg && notes.is_whole(1000) && !notes.is_whole(999));
        assert_eq!(
            (notes.has(Kind::Video), notes.has(Kind::Audio)),
            (Some(true), None)
        );
        let tags = [
            ("title", "A film".to_owned()),
            ("artist", "Someone".to_owned()),
        ];
        assert_eq!(notes.tags.text, tags);
        // Later ones only fill in.
        notes.read(&note(&[
            ("duration", number(3.)),
            ("audiocodecid", text("mp4a")),
        ]));
        assert_eq!(
            (notes.duration, notes.has(Kind::Audio)),
            (Some(12.5), Some(true))
        );
        // Others are not about the file.
        notes.read(&[text("onCuePoint"), object(&[("album", text("No"))])].concat());
        assert_eq!(notes.tags.text, tags);
        // Writers have several names for the size of a file.
        for name in ["fileSize", "bytelength"] {
            assert!(read(&[(name, number(1000.))]).is_whole(1000), "{name}");
        }
    }

    #[test]
    fn what_a_file_has_counts_more_than_the_name_of_a_codec() {
        let flag = |flag: bool| vec![1, flag.into()];
        let notes = read(&[("videocodecid", number(2.)), ("hasVideo", flag(false))]);
        assert_eq!(notes.has(Kind::Video), Some(false));
        assert_eq!(read(&[("videocodecid", number(0.))]).has(Kind::Video), None);
        assert_eq!(
            read(&[("audiocodecid", number(0.))]).has(Kind::Audio),
            Some(true)
        );
    }

    #[test]
    fn numbers_that_mean_nothing_are_left_out() {
        for wrong in [0., -1., f64::NAN, f64::INFINITY] {
            let notes = read(&[("duration", number(wrong)), ("framerate", number(wrong))]);
            assert_eq!((notes.duration, notes.rate), (None, 0.));
        }
        assert_eq!(read(&[("width", number(1e300))]).size, (u32::MAX, 0));
    }

    #[test]
    fn an_index_counts_if_its_lists_fit_each_other() {
        let index = |times: &[f64], places: &[f64]| {
            let lists = [
                ("filepositions", numbers(places)),
                ("times", numbers(times)),
            ];
            let cues = read(&[("keyframes", object(&lists))]).index(13, 1000);
            let cues: Vec<_> = cues.iter().map(|cue| (cue.time, cue.at)).collect();
            cues
        };
        let good = [(0, 13), (400, 100), (800, 900)];
        assert_eq!(index(&[0., 0.4, 0.8], &[13., 100., 900.]), good);
        // The header at the start, and what was cut off since.
        assert_eq!(
            index(&[0., 0., 0.4, 0.8, 2.], &[9., 13., 100., 900., 1000.]),
            good
        );
        assert_eq!(index(&[0., 0., 0.4, 0.8], &[13., 13., 100., 900.]), good);
        assert_eq!(index(&[0., 0.4], &[13., 100., 900.]), []);
        assert_eq!(index(&[0., 0.8, 0.4], &[13., 100., 900.]), []);
        assert_eq!(index(&[0., 0.4, 0.8], &[13., 900., 100.]), []);
        assert_eq!(index(&[f64::NAN, 0.4], &[13., 100.]), [(400, 100)]);
        assert_eq!(index(&[], &[]), []);
    }

    #[test]
    fn colors_are_described_as_in_mp4() {
        let config = [
            ("bitDepth", number(10.)),
            ("colorPrimaries", number(9.)),
            ("transferCharacteristics", number(16.)),
            ("matrixCoefficients", number(9.)),
        ];
        let screen = [
            ("redX", number(0.68)),
            ("redY", number(0.32)),
            ("greenX", number(0.265)),
            ("greenY", number(0.69)),
            ("blueX", number(0.15)),
            ("blueY", number(0.06)),
            ("whitePointX", number(0.3127)),
            ("whitePointY", number(0.329)),
            ("maxLuminance", number(1000.)),
            ("minLuminance", number(0.005)),
        ];
        let light = [("maxCLL", number(1000.)), ("maxFall", number(400.))];
        let all = [
            ("colorConfig", object(&config)),
            ("hdrCll", object(&light)),
            ("hdrMdcv", object(&screen)),
        ];
        let mut track = Track::new(Kind::Video, 1);
        colors(&mut track, &[text("colorInfo"), object(&all)].concat());
        assert_eq!(track.color, Some([9, 16, 9, 0]));
        let numbers = [13250_u16, 34500, 7500, 3000, 34000, 16000, 15635, 16450];
        let mut record: Vec<_> = numbers.iter().flat_map(|n| n.to_be_bytes()).collect();
        record.extend([0, 0x98, 0x96, 0x80, 0, 0, 0, 50]);
        let expected = [(*b"mdcv", record), (*b"clli", vec![3, 0xe8, 1, 0x90])];
        assert_eq!(track.records, expected);
        // Without all of it, a screen says nothing.
        let mut track = Track::new(Kind::Video, 1);
        let part = [("hdrMdcv", object(&screen[1..]))];
        colors(&mut track, &[text("colorInfo"), object(&part)].concat());
        assert_eq!((track.color, track.records), (None, Vec::new()));
    }
}
