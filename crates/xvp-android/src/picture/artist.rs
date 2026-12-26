//! Who decodes the pictures that an [`Easel`](super::easel::Easel) paints.
//!
//! This library decodes some codecs by itself. FFmpeg does all the others, if the app has it.

use crate::{
    choice::Choice,
    ffmpeg::{self, Pictures},
    track,
};
use std::sync::Arc;
use xvp_core::file::Track;
use xvp_picture::{Colors, Error, Picture, jpeg, mpeg2, mpeg4};

/// See the [module](self).
pub enum Artist {
    Own(Own),
    Ffmpeg(Box<Pictures>),
}

/// A decoder of this library.
pub struct Own {
    hand: Box<dyn Hand>,
    /// The shape of a pixel, if the pictures themselves say it.
    aspect: (u32, u32),
}

/// What our own decoders have in common.
trait Hand: Send {
    /// Begin with the description of a track. This tells the shape of a pixel, if it is there.
    fn begin(&mut self, config: &[u8]) -> Result<Option<(u32, u32)>, Error>;
    fn decode(&mut self, packet: &[u8], time: i64) -> Result<(), Error>;
    fn shown(&mut self) -> Option<(i64, Arc<Picture>)>;
    fn colors(&self) -> Option<Colors>;
    fn finish(&mut self);
}

macro_rules! hand {
    ($codec:ident) => {
        impl Hand for $codec::Decoder {
            fn begin(&mut self, config: &[u8]) -> Result<Option<(u32, u32)>, Error> {
                match self.configure(config) {
                    // The pictures often say it once more.
                    Ok(()) | Err(Error::Damaged) => {}
                    Err(Error::Unsupported) => return Err(Error::Unsupported),
                }
                Ok($codec::describe(config).map(|(_, aspect)| aspect))
            }

            fn decode(&mut self, packet: &[u8], time: i64) -> Result<(), Error> {
                self.decode(packet, time)
            }

            fn shown(&mut self) -> Option<(i64, Arc<Picture>)> {
                self.shown().map(|shown| (shown.time, shown.picture))
            }

            fn colors(&self) -> Option<Colors> {
                self.colors()
            }

            fn finish(&mut self) {
                self.finish();
            }
        }
    };
}

hand!(jpeg);
hand!(mpeg2);
hand!(mpeg4);

/// A decoded picture, and how to show it.
pub struct Work {
    /// What came in with its packet.
    pub time: i64,
    pub picture: Arc<Picture>,
    /// The shape of a pixel, or zeros if nobody knows.
    pub aspect: (u32, u32),
    /// Primaries, transfer, matrix, and whether the samples use their full range.
    pub colors: Option<[u16; 4]>,
}

impl Artist {
    /// Open the decoder that somebody has chosen for a track.
    pub fn open(choice: Choice<'_>, track: &Track) -> Result<Self, Error> {
        match choice {
            Choice::Own => {
                let mut own = Own {
                    hand: match track.codec {
                        "mjpeg" => Box::<jpeg::Decoder>::default(),
                        "mpeg1video" | "mpeg2video" => Box::<mpeg2::Decoder>::default(),
                        "mpeg4" => Box::<mpeg4::Decoder>::default(),
                        _ => return Err(Error::Unsupported),
                    },
                    aspect: (0, 0),
                };
                own.follow(track)?;
                Ok(Self::Own(own))
            }
            Choice::Ffmpeg => Ok(Self::Ffmpeg(Box::new(pictures(track)?))),
            Choice::Device(_) => Err(Error::Unsupported),
        }
    }

    /// Whether it can go on from one track to another as if nothing had happened.
    pub fn goes_on(last: &Track, next: &Track) -> bool {
        last.config == next.config && last.records == next.records
    }

    /// The next packet belongs to another track with the same codec.
    pub fn follow(&mut self, track: &Track) -> Result<(), Error> {
        match self {
            Self::Own(own) => own.follow(track),
            Self::Ffmpeg(decoder) => {
                **decoder = pictures(track)?;
                Ok(())
            }
        }
    }

    /// Decode a packet. Its picture can come out of [`Self::next`] some packets later.
    pub fn decode(&mut self, bytes: &[u8], time: i64, is_key: bool) -> Result<(), Error> {
        match self {
            Self::Own(own) => own.hand.decode(bytes, time),
            Self::Ffmpeg(decoder) => decoder.decode(bytes, time, is_key).map_err(plain),
        }
    }

    /// No packet follows for now, so give out everything.
    pub fn finish(&mut self) {
        match self {
            Self::Own(own) => own.hand.finish(),
            Self::Ffmpeg(decoder) => decoder.finish(),
        }
    }

    /// Forget everything that came before.
    pub fn forget(&mut self) {
        match self {
            Self::Own(own) => {
                own.hand.finish();
                while own.hand.shown().is_some() {}
            }
            Self::Ffmpeg(decoder) => decoder.forget(),
        }
    }

    /// The next picture of a track.
    pub fn next(&mut self, track: &Track) -> Option<Work> {
        let is_known = track.aspect.0 > 0 && track.aspect.1 > 0;
        let aspect = |own| if is_known { track.aspect } else { own };
        Some(match self {
            Self::Own(own) => {
                let (time, picture) = own.hand.shown()?;
                let colors = own.hand.colors().map(|colors| {
                    let names = colors.names.unwrap_or_default().map(u16::from);
                    let [primaries, transfer, matrix] = names;
                    [primaries, transfer, matrix, u16::from(colors.full)]
                });
                Work {
                    time,
                    picture,
                    aspect: aspect(own.aspect),
                    colors: track::colors(track).or(colors),
                }
            }
            Self::Ffmpeg(decoder) => {
                let drawn = decoder.next()?;
                Work {
                    time: drawn.time,
                    picture: drawn.picture,
                    aspect: aspect(drawn.aspect),
                    // It knows those of the track, and has converted some of them.
                    colors: Some(drawn.colors),
                }
            }
        })
    }
}

impl Own {
    fn follow(&mut self, track: &Track) -> Result<(), Error> {
        self.aspect = self.hand.begin(&track.config)?.unwrap_or_default();
        Ok(())
    }
}

fn pictures(track: &Track) -> Result<Pictures, Error> {
    let library = ffmpeg::library().ok_or(Error::Unsupported)?;
    Pictures::open(library, track).map_err(plain)
}

fn plain(error: ffmpeg::Error) -> Error {
    match error {
        ffmpeg::Error::Damaged => Error::Damaged,
        ffmpeg::Error::Unsupported => Error::Unsupported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::tests::film;

    #[test]
    fn each_choice_gets_its_own_decoder() {
        let open = |choice, codec| Artist::open(choice, &film(codec, &[])).err();
        for codec in ["mjpeg", "mpeg1video", "mpeg2video", "mpeg4"] {
            assert_eq!(open(Choice::Own, codec), None, "{codec}");
        }
        assert_eq!(open(Choice::Own, "h264"), Some(Error::Unsupported));
        // No test has the add-on under its name.
        assert_eq!(open(Choice::Ffmpeg, "h264"), Some(Error::Unsupported));
    }

    #[test]
    fn a_decoder_goes_on_with_what_looks_the_same() {
        let mut last = film("mpeg4", &[1, 2]);
        let mut next = last.clone();
        next.language = "deu".to_owned();
        assert!(Artist::goes_on(&last, &next));
        next.config = vec![1, 3];
        assert!(!Artist::goes_on(&last, &next));
        last.config = next.config.clone();
        next.records.push((*b"ffmp", vec![1]));
        assert!(!Artist::goes_on(&last, &next));
    }
}
