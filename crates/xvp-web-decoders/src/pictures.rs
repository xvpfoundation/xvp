use std::collections::VecDeque;
use wasm_bindgen::prelude::*;
use xvp_picture::{Error, mpeg4};

/// The number of a color that nobody names.
const OPEN: u16 = 2;

/// What became of a packet.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It could be read.
    Fine,
    /// It breaks a rule of its format. The next one can be good again.
    Damaged,
    /// It uses a part of the format that this decoder does not know. Another may.
    Unsupported,
}

impl From<Result<(), Error>> for Outcome {
    fn from(result: Result<(), Error>) -> Self {
        match result {
            Ok(()) => Self::Fine,
            Err(Error::Damaged) => Self::Damaged,
            Err(Error::Unsupported) => Self::Unsupported,
        }
    }
}

/// Turns the packets of one track into pictures, from a moment on. Times are in
/// microseconds.
#[wasm_bindgen]
#[derive(Default)]
pub struct PictureDecoder {
    decoder: mpeg4::Decoder,
    from: i64,
    /// What the file says about colors: three numbers of ITU-T H.273, and 1 for a full range.
    color: Option<Vec<u16>>,
    /// When packets begin whose picture is not out yet, and how long they last.
    lengths: Vec<(i64, f64)>,
    /// The last picture that begins before that moment. The time of the next one tells
    /// whether it is still seen then.
    held: Option<mpeg4::Shown>,
    /// When the one before it begins, for a viewer who steps back.
    before: Option<i64>,
    ready: VecDeque<mpeg4::Shown>,
    current: Option<Current>,
    /// The planes of the current picture one after the other, as every browser takes them.
    samples: Vec<u8>,
}

/// What a browser wants to know about a picture.
struct Current {
    time: i64,
    duration: f64,
    width: usize,
    height: usize,
}

#[wasm_bindgen]
impl PictureDecoder {
    /// Start with the picture shown at a time in microseconds. Those before it are decoded
    /// and left out.
    #[wasm_bindgen(constructor)]
    pub fn new(from: f64, color: Option<Vec<u16>>) -> Self {
        Self {
            from: from as i64,
            color,
            ..Self::default()
        }
    }

    /// Read what the file says about the whole track.
    pub fn configure(&mut self, config: &[u8]) -> Outcome {
        self.decoder.configure(config).into()
    }

    /// Decode a packet. [`advance`](Self::advance) goes through its pictures.
    pub fn decode(&mut self, packet: &[u8], time: f64, duration: f64) -> Outcome {
        self.lengths.push((time as i64, duration));
        let outcome = self.decoder.decode(packet, time as i64).into();
        self.collect();
        outcome
    }

    /// There are no more packets. The last pictures come out.
    pub fn finish(&mut self) {
        self.decoder.finish();
        self.collect();
        self.ready.extend(self.held.take());
    }

    fn collect(&mut self) {
        while let Some(shown) = self.decoder.shown() {
            let begin = shown.time;
            if begin <= self.from {
                self.lengths.retain(|(other, _)| *other >= begin);
                let last = self.held.replace(shown);
                self.before = last.map(|last| last.time).or(self.before);
            } else {
                self.ready.extend(self.held.take());
                self.ready.push_back(shown);
            }
            if begin == self.from {
                self.ready.extend(self.held.take());
            }
        }
    }

    /// Go on to the next picture. False if it needs more packets.
    pub fn advance(&mut self) -> bool {
        self.current = self.ready.pop_front().map(|shown| self.unpack(&shown));
        self.current.is_some()
    }

    fn unpack(&mut self, shown: &mpeg4::Shown) -> Current {
        let mpeg4::Shown { time, picture, .. } = shown;
        let (width, height) = (picture.width, picture.height);
        self.samples.clear();
        for (at, plane) in picture.planes.iter().enumerate() {
            // Four samples share a color, so a browser wants an even width and height.
            let shrink = 1 + usize::from(at > 0);
            let across = width.next_multiple_of(2) / shrink;
            let down = height.next_multiple_of(2) / shrink;
            for line in plane.samples.chunks_exact(plane.stride).take(down) {
                self.samples.extend_from_slice(&line[..across]);
            }
        }
        let known = self.lengths.iter().find(|(begin, _)| begin == time);
        let duration = known.map_or(0., |&(_, duration)| duration);
        self.lengths.retain(|(begin, _)| begin > time);
        Current {
            time: *time,
            duration,
            width,
            height,
        }
    }

    /// When the picture begins.
    #[wasm_bindgen(getter)]
    pub fn time(&self) -> f64 {
        self.current.as_ref().map_or(0., |now| now.time as f64)
    }

    /// How long it is seen, or 0 if the file does not tell.
    #[wasm_bindgen(getter)]
    pub fn duration(&self) -> f64 {
        self.current.as_ref().map_or(0., |now| now.duration)
    }

    /// When the picture before it begins, if that one did not come out. Tells it once.
    pub fn previous(&mut self) -> Option<f64> {
        self.before.take().map(|time| time as f64)
    }

    /// The width to show.
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> usize {
        self.current.as_ref().map_or(0, |now| now.width)
    }

    /// The height to show.
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> usize {
        self.current.as_ref().map_or(0, |now| now.height)
    }

    /// Where the samples are in the memory of this module: brightness and two colors
    /// without gaps, with an even width and height.
    #[wasm_bindgen(getter)]
    pub fn samples(&self) -> usize {
        self.samples.as_ptr() as usize
    }

    /// How many samples there are.
    #[wasm_bindgen(getter)]
    pub fn size(&self) -> usize {
        self.samples.len()
    }

    /// Whether samples use all values of a byte, if the stream or else the file tells.
    #[wasm_bindgen(getter)]
    pub fn full(&self) -> Option<bool> {
        let file = || Some(*self.color.as_ref()?.get(3)? == 1);
        self.decoder.colors().map(|own| own.full).or_else(file)
    }

    /// Primaries, transfer and matrix in the numbers of ITU-T H.273. The stream knows best,
    /// but it can leave open what the file says.
    #[wasm_bindgen(getter)]
    pub fn colors(&self) -> Vec<u16> {
        let own = self.decoder.colors().and_then(|own| own.names);
        let file = self.color.as_ref();
        (0..3)
            .map(|at| {
                let numbers = [
                    own.map(|names| names[at].into()),
                    file.and_then(|file| file.get(at).copied()),
                ];
                let known = |number: &u16| !matches!(*number, 0 | OPEN);
                numbers.into_iter().flatten().find(known).unwrap_or(OPEN)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xvp_picture::mpeg4::random::{Made, Parts, make};

    const STEP: i64 = 40_000;

    /// A film with pictures that come later in the file than they are shown.
    fn film() -> Made {
        let mut films = (0..100).map(|seed| make(seed, Parts::ALL, 8));
        films.find(|film| film.parts.between).unwrap()
    }

    /// Plays it from a moment on. Tells when each picture begins, and when the one before
    /// the first of them did.
    fn play(film: &Made, from: i64) -> (Vec<i64>, Option<i64>) {
        let mut decoder = PictureDecoder::new(from as f64, None);
        assert_eq!(decoder.configure(&film.config), Outcome::Fine);
        let (mut times, mut previous) = (Vec::new(), None);
        let mut look = |decoder: &mut PictureDecoder| {
            while decoder.advance() {
                let time = decoder.time() as i64;
                let picture = &film.pictures[(time / STEP) as usize];
                assert_eq!(decoder.samples, picture.packed());
                assert_eq!(decoder.duration(), STEP as f64);
                let before = decoder.previous().map(|time| time as i64);
                assert!(times.is_empty() || before.is_none());
                previous = previous.or(before);
                times.push(time);
            }
        };
        for (at, packet) in film.packets.iter().enumerate() {
            let time = at as i64 * STEP;
            let outcome = decoder.decode(packet, time as f64, STEP as f64);
            assert_eq!(outcome, Outcome::Fine);
            look(&mut decoder);
        }
        decoder.finish();
        look(&mut decoder);
        (times, previous)
    }

    #[test]
    fn a_seek_begins_with_the_picture_that_is_seen_then() {
        let film = film();
        let count = film.pictures.len() as i64;
        let since = |first: i64| (first..count).map(|at| at * STEP).collect::<Vec<_>>();
        assert_eq!(play(&film, 0), (since(0), None));
        // A picture that begins later is no reason to wait for it.
        assert_eq!(play(&film, -STEP), (since(0), None));
        for at in 1..count {
            let before = Some((at - 1) * STEP);
            assert_eq!(play(&film, at * STEP), (since(at), before));
            assert_eq!(play(&film, at * STEP + STEP / 2), (since(at), before));
        }
        // The last one stays until the end.
        assert_eq!(play(&film, 99 * STEP).0, since(count - 1));
    }

    #[test]
    fn an_exact_seek_does_not_wait_for_another_picture() {
        let film = film();
        let mut decoder = PictureDecoder::new(0., None);
        decoder.configure(&film.config);
        let packets = film.packets.iter().enumerate();
        let shown = packets.map(|(at, packet)| {
            decoder.decode(packet, at as f64, 1.);
            decoder.advance()
        });
        // The second packet says that the first picture is complete.
        assert_eq!(shown.take(2).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn lengths_of_pictures_do_not_pile_up() {
        let film = film();
        let mut decoder = PictureDecoder::new(1e9, None);
        decoder.configure(&film.config);
        for (at, packet) in film.packets.iter().enumerate() {
            decoder.decode(packet, at as f64, 1.);
        }
        assert!(decoder.lengths.len() < 4);
    }

    #[test]
    fn the_file_names_the_colors_that_the_stream_leaves_open() {
        let tell = |stream: &[u8], file: Option<[u16; 4]>| {
            let mut decoder = PictureDecoder::new(0., file.map(Vec::from));
            decoder.configure(&[&[0, 0, 1, 0xb5], stream].concat());
            (decoder.colors(), decoder.full())
        };
        let file = Some([9, 16, 9, 0]);
        assert_eq!(tell(&[], None), (vec![2, 2, 2], None));
        assert_eq!(tell(&[], file), (vec![9, 16, 9], Some(false)));
        // Video with a full range, the primaries and matrix of BT.709, and no transfer.
        let stream = [
            0b0000_1110,
            0b1110_0000,
            0b0010_0000,
            0b0100_0000,
            0b0010_0000,
        ];
        assert_eq!(tell(&stream, None), (vec![1, 2, 1], Some(true)));
        assert_eq!(tell(&stream, file), (vec![1, 16, 1], Some(true)));
        // The same without a single name.
        assert_eq!(
            tell(&[0b0000_1110, 0b1100_0000], file),
            (vec![9, 16, 9], Some(true))
        );
    }

    #[test]
    fn tells_damage_from_what_it_does_not_know() {
        let mut decoder = PictureDecoder::new(0., None);
        // A picture without anything that describes it.
        let packet = [0, 0, 1, 0xb6, 0x10, 0x60];
        assert_eq!(decoder.decode(&packet, 0., 0.), Outcome::Damaged);
        // The first kind of layer, with a shape other than a rectangle.
        let config = [0, 0, 1, 0x20, 0, 0x84, 0x80];
        assert_eq!(decoder.configure(&config), Outcome::Unsupported);
        assert!(!decoder.advance());
    }
}
