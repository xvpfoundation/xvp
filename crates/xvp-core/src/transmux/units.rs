//! Follow the pictures of H.264 and H.265 unit by unit, for a reader of files that finds
//! the units itself. It needs only the start of each: all of a header or a message, and a
//! few bytes of a slice.

use super::avc::{Avc, messages};
use super::bits::Bits;
use super::hevc::Hevc;
use super::pictures::{Codec, Half, Headers, Number, Place};
use super::{Ratio, Video};

/// What the units of a picture say about it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// Whether a decoder can start with it.
    pub key: bool,
    /// How many pictures later everything is right, if it starts here.
    pub recovery: u32,
    /// Whether pictures that are shown before it can follow it and need some from before it.
    pub open: bool,
    /// Whether it is one of those that a decoder cannot show after such a start.
    pub needs: bool,
    /// Set if it has only every other line.
    pub half: Option<Half>,
    /// How long it lasts by the headers, in ticks of 90 kHz.
    pub duration: Option<u32>,
    /// Its place among those that are shown before and after it. None if they come in that
    /// order, or if it does not say.
    pub number: Option<Number>,
}

/// What the headers say about all pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub width: u32,
    pub height: u32,
    /// The shape of one sample, when stated.
    pub aspect: Option<Ratio>,
    /// How long a picture lasts, in ticks of 90 kHz.
    pub duration: Option<u32>,
    /// The headers themselves, each behind a start code.
    pub config: Vec<u8>,
    /// What describes the decoder and the colors, by the names of the boxes of MP4.
    pub boxes: Vec<([u8; 4], Vec<u8>)>,
}

/// The pictures of one stream.
pub(crate) struct Units {
    kind: Kind,
    /// The picture on its way.
    seen: Seen,
}

enum Kind {
    Avc(Avc<true>),
    Hevc(Hevc),
}

impl Units {
    /// Those of H.264.
    pub fn avc() -> Self {
        Self {
            kind: Kind::Avc(Avc::new()),
            seen: Seen::default(),
        }
    }

    /// Those of H.265.
    pub fn hevc() -> Self {
        Self {
            kind: Kind::Hevc(Hevc::new()),
            seen: Seen::default(),
        }
    }

    /// Where a unit can lie in the data of a picture.
    pub fn place(&self, unit: &[u8]) -> Place {
        match &self.kind {
            // What only decoders for several views know can also lie between two slices.
            Kind::Avc(_) if unit.first().is_some_and(|kind| kind & 31 > 9) => Place::Anywhere,
            Kind::Avc(_) => Avc::<true>::place(unit),
            Kind::Hevc(_) => Hevc::place(unit),
        }
    }

    /// Whether a unit only marks where a picture begins.
    pub fn is_mark(&self, unit: &[u8]) -> bool {
        let first = unit.first();
        first.is_some_and(|first| match &self.kind {
            Kind::Avc(_) => first & 31 == 9,
            Kind::Hevc(_) => first >> 1 & 63 == 35,
        })
    }

    /// Remember a header that is known from elsewhere.
    pub fn learn(&mut self, unit: &[u8]) {
        match &mut self.kind {
            Kind::Avc(units) => units.learn(unit),
            Kind::Hevc(units) => units.learn(unit),
        };
    }

    /// Look at the next unit of a picture. One that nobody can read is as good as none.
    pub fn add(&mut self, unit: &[u8]) {
        let Some((&first, rest)) = unit.split_first() else {
            return;
        };
        let seen = &mut self.seen;
        match &mut self.kind {
            Kind::Avc(units) => {
                match first & 31 {
                    5 => seen.key = true,
                    6 => {
                        if let Some(count) = recovery(rest) {
                            seen.recovery = count;
                        }
                    }
                    _ => {}
                }
                let _ = units.unit(unit, false);
                if matches!(first & 31, 1 | 5) && seen.number.is_none() {
                    seen.number = units.number(unit);
                }
            }
            Kind::Hevc(units) => {
                match first >> 1 & 63 {
                    8 | 9 => seen.needs = true,
                    16..=21 => seen.key = true,
                    _ => {}
                }
                let _ = units.unit(unit, false);
                if first >> 1 & 63 < 32 && seen.number.is_none() {
                    seen.number = units.number(unit);
                }
            }
        }
    }

    /// What the units since the last call make up.
    pub fn picture(&mut self) -> Seen {
        let mut seen = std::mem::take(&mut self.seen);
        match &mut self.kind {
            Kind::Avc(units) => {
                let fresh = seen.key;
                if let Some(picture) = units.picture() {
                    (seen.key, seen.half) = (picture.key, picture.half);
                }
                units.clear();
                seen.duration = units.duration();
                units.headers().settle();
                // Nothing that follows a fresh start is shown before it.
                seen.open = seen.key && !fresh;
                if fresh {
                    seen.recovery = 0;
                }
            }
            Kind::Hevc(units) => {
                units.picture();
                seen.duration = units.duration();
                units.headers().settle();
            }
        }
        seen
    }

    /// What the headers that the last picture needed say. None if they never came.
    pub fn describe(self) -> Option<Shape> {
        let (config, duration, videos) = match self.kind {
            Kind::Avc(mut units) => {
                let config = in_use(units.headers())?;
                (config, units.duration(), units.describe()?)
            }
            Kind::Hevc(mut units) => {
                let config = in_use(units.headers())?;
                (config, units.duration(), units.describe()?)
            }
        };
        let Video {
            width,
            height,
            aspect,
            boxes,
            ..
        } = videos.into_iter().next_back()?;
        Some(Shape {
            width: width.into(),
            height: height.into(),
            aspect,
            duration,
            config,
            boxes,
        })
    }
}

/// The headers that the last picture needed, those above others first.
fn in_use<S: Copy>(headers: &mut Headers<S>) -> Option<Vec<u8>> {
    let part = headers.parts.last()?;
    let pictures = part.pictures.iter().map(|(_, bytes)| bytes);
    let all = [&part.video, &part.sequence].into_iter().chain(pictures);
    let mut config = Vec::new();
    // Nothing is above a sequence of H.264.
    for unit in all.filter(|unit| !unit.is_empty()) {
        config.extend([0, 0, 0, 1]);
        config.extend(unit);
    }
    Some(config)
}

/// How many pictures it takes until all of the screen is right, if messages of H.264 say that
/// a decoder can start with their picture.
fn recovery(unit: &[u8]) -> Option<u32> {
    let mut found = None;
    messages(unit, |kind, body| {
        if kind == 6 {
            found = found.or(Some(Bits::plain(body).ue(1 << 16).unwrap_or(0)));
        }
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transmux::pictures::start;

    /// Written by x264: High at 320x180, 25 pictures a second.
    const SPS: &[u8] = b"\x67\x64\0\x0c\xac\xd9\x41\x41\x9f\x9f\x01\x10\0\0\x03\0\x10\0\0\x03\x03\x20\xf1\x42\x99\x60";
    const PPS: &[u8] = b"\x68\xef\x8f\xcb";

    #[test]
    fn a_picture_says_whether_a_decoder_can_start_with_it() {
        let mut units = Units::avc();
        for unit in [&[9, 0xf0][..], SPS, PPS, &[0x65, 0x88, 0x84, 0, 0x33, 0xff]] {
            units.add(unit);
        }
        let seen = units.picture();
        assert!(seen.key && !seen.open && seen.half.is_none());
        assert_eq!(seen.duration, Some(3600));
        // A message about eight pictures, and then a slice that needs others.
        for unit in [
            &[6, 6, 2, 0x13, 0x10, 0x80][..],
            &[0x41, 0x9a, 0x24, 0x6c, 0x43],
        ] {
            units.add(unit);
        }
        let seen = units.picture();
        assert!(seen.key && seen.open);
        assert_eq!(seen.recovery, 8);
        units.add(&[0x41, 0x9a, 0x24, 0x6c, 0x43]);
        assert!(!units.picture().key);
    }

    #[test]
    fn what_other_decoders_understand_can_lie_between_two_slices() {
        let units = Units::avc();
        // Headers, slices of a second view, and what stands in front of a slice.
        for kind in [14, 15, 20] {
            assert_eq!(units.place(&[0x60 | kind, 0x40]), Place::Anywhere, "{kind}");
        }
        assert_eq!(units.place(SPS), Place::Front);
    }

    #[test]
    fn the_headers_in_use_become_the_configuration() {
        let mut units = Units::avc();
        units.learn(SPS);
        units.learn(PPS);
        assert!(Units::avc().describe().is_none());
        units.add(&[0x65, 0x88, 0x84, 0, 0x33, 0xff]);
        units.picture();
        let shape = units.describe().unwrap();
        assert_eq!((shape.width, shape.height), (320, 180));
        assert_eq!(shape.boxes[0].0, *b"avcC");
        let first = start(&shape.config).unwrap();
        assert!(shape.config[first..].starts_with(SPS));
        assert!(shape.config.ends_with(PPS));
    }

    #[test]
    fn headers_can_change_as_often_as_they_like() {
        let mut units = Units::avc();
        for round in 0..100_u8 {
            // Two pictures of different sizes take turns.
            let mut other = SPS.to_vec();
            other[3] = 10 + round % 2;
            units.add(&other);
            units.add(PPS);
            units.add(&[0x65, 0x88, 0x84, 0, 0x33, 0xff]);
            assert_eq!(units.picture().duration, Some(3600), "{round}");
        }
        assert_eq!(units.describe().unwrap().config[7], 11);
    }

    #[test]
    fn a_picture_of_h265_can_need_what_came_before_the_start() {
        let mut units = Units::hevc();
        for (kind, key, needs) in [(21, true, false), (9, false, true), (6, false, false)] {
            units.add(&[kind << 1, 1, 0xa0, 0]);
            let seen = units.picture();
            assert_eq!((seen.key, seen.needs), (key, needs), "{kind}");
        }
        assert!(units.is_mark(&[70, 1, 80]));
        assert_eq!(units.place(&[70, 1, 80]), Place::Front);
    }
}
