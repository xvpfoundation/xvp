//! What Rust tells.

use super::{Drawn, Script, Writer};
use crate::choice;
use std::time::Duration;
use xvp_core::{
    breaks::Ad,
    captions::{Cue, Direction},
    engine::{Error, Making, Missing, Quality},
    language::parts,
    time::Time,
};
use xvp_native::playback::{Fetch, Lane, News, Offer, Preview, Reason, Status};

/// Something for Kotlin to do or to know. All of it is about one item.
#[derive(Debug)]
pub enum Message<'a> {
    /// Get this from a server.
    Fetch(&'a Fetch),
    /// Get a file with subtitles, wherever it is.
    Script {
        /// Names the download.
        id: u32,
        /// Where the file is.
        address: &'a str,
    },
    /// This download is of no use any more.
    Cancel(u32),
    /// The engine has news.
    News {
        /// What it is.
        news: &'a News,
        /// The last command that moves and that the engine had heard by then.
        number: u32,
    },
    /// What there is to choose from, and the subtitles in files of their own.
    Offer(&'a Offer, &'a [Script]),
    /// These subtitles are to be seen from now on.
    Cues {
        /// Those that the viewer chose.
        first: &'a [Cue],
        /// Those that come on top.
        second: &'a [Cue],
        /// The pictures of all of them.
        drawn: &'a Drawn,
    },
    /// The picture for this question, or none.
    Preview {
        /// Which question.
        number: u32,
        /// The picture.
        picture: Option<Small<'a>>,
    },
    /// The viewer sees this ad now, or none any more. If somebody knows, this has the length
    /// of the ad.
    Ad(Option<(&'a Ad, Option<Time>)>),
    /// These subtitles are on, by their place in the offer, or none.
    Subtitles(Option<usize>),
    /// What this command wanted is on the screen, or can be heard.
    Ready(u32),
    /// The viewer sees or hears the item for the first time, and that for so long already.
    Begun(Duration),
    /// The item is over, and playback has gone on already with what had to get ready.
    Followed {
        /// The last command that had moved the item.
        number: u32,
        /// What plays now.
        next: u32,
    },
    /// Nobody can load or read a file with subtitles.
    Useless {
        /// Its place among those files.
        script: usize,
        /// Why.
        error: &'a Error,
    },
    /// How the picture looks on the screen. It counts once the picture is there.
    Picture(Shape),
    /// A decoder works on a lane from now on.
    Decoder {
        /// Which one.
        lane: Lane,
        /// Its name.
        name: &'a str,
    },
    /// A decoder or a sound device gave up, and another one goes on in its place.
    Recovered {
        /// The name of the one that gave up.
        name: &'a str,
        /// What it said.
        detail: &'a str,
    },
    /// Nothing here plays this item. It is over.
    Declined {
        /// The last command that has moved the clock.
        number: u32,
        /// Why, in a few words.
        reason: &'a str,
        /// What nothing here decodes, as MIME types.
        missing: &'a [String],
        /// Whether the add-on would help, and the app lacks it.
        needs_ffmpeg: bool,
    },
    /// Nothing decodes this sound, so the film plays without it.
    Mute(&'a str),
    /// Nothing decodes this item, or shows it. It is over.
    Broken {
        /// The name of the last decoder or device.
        name: &'a str,
        /// What it said.
        detail: &'a str,
    },
    /// There is a mistake in XVP, and the item is over.
    Mistake(&'a str),
}

/// A small picture of a place that the viewer looks for.
#[derive(Clone, Copy, Debug)]
pub enum Small<'a> {
    /// A part of an image that Kotlin can read.
    Image(&'a Preview),
    /// The pixels themselves: red, green, blue and one that says nothing.
    Pixels {
        /// How it looks.
        shape: Shape,
        /// Line after line, without a gap.
        pixels: &'a [u8],
    },
}

/// The size of a picture as it is shown: turned the right way and with square pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// From left to right.
    pub width: u32,
    /// From top to bottom.
    pub height: u32,
}

impl Message<'_> {
    /// Write it down for Kotlin.
    pub fn write(&self, item: u32) -> Vec<u8> {
        let mut to = Writer::default();
        self.fields(&mut to, item);
        to.0
    }

    fn fields(&self, to: &mut Writer, item: u32) {
        let mut start = |kind| {
            to.byte(kind);
            to.number(item);
        };
        match *self {
            Self::Fetch(it) => {
                start(1);
                fetch(to, it);
            }
            Self::Script { id, address } => {
                start(1);
                to.number(id);
                to.text(address);
                to.maybe(None, Writer::number);
                to.flag(false);
                to.byte(reason(Reason::Text));
                to.flag(false);
                to.flag(false);
                to.maybe(None, Writer::number);
                to.count(0);
            }
            Self::Cancel(id) => {
                start(2);
                to.number(id);
            }
            Self::News { news, number } => news_of(to, item, news, number),
            Self::Offer(it, scripts) => {
                start(if it.two_subtitles { 30 } else { 5 });
                offer(to, it, scripts);
            }
            Self::Cues {
                first,
                second,
                drawn,
            } => {
                start(7);
                let first = first.iter().map(|cue| (cue, false));
                let second = second.iter().map(|cue| (cue, true));
                let all: Vec<_> = first.chain(second).collect();
                to.list(all.into_iter(), |to, (it, is_second)| {
                    cue(to, it, drawn);
                    to.byte(u8::from(is_second) | (u8::from(it.appearance.is_some()) << 1));
                    if let Some(style) = &it.appearance {
                        to.byte(style.flags);
                        to.int(style.rgba.rotate_right(8) as i32);
                        to.text(style.family.as_deref().unwrap_or_default());
                        to.real(style.size);
                        for edge in [style.outline, style.shadow] {
                            to.maybe(edge, |to, (width, color)| {
                                to.real(width);
                                to.int(color.rotate_right(8) as i32);
                            });
                        }
                        to.maybe(style.sampled(), |to, frame| {
                            to.real(frame.opacity);
                            to.real(frame.scale[0]);
                            to.real(frame.scale[1]);
                            to.real(frame.rotation);
                            to.list(frame.karaoke.iter(), |to, part| {
                                to.int(part.start.into());
                                to.int(part.end.into());
                                to.real(part.progress);
                                to.int(part.secondary.rotate_right(8) as i32);
                                to.flag(part.outline);
                            });
                        });
                    }
                });
            }
            Self::Preview { number, picture } => {
                start(12);
                to.number(number);
                small(to, picture);
            }
            Self::Ad(ad) => {
                start(16);
                to.maybe(ad, |to, (ad, length)| {
                    to.text(&ad.id);
                    to.count(ad.index);
                    to.count(ad.count);
                    to.maybe(length, Writer::time);
                    to.flag(ad.skippable);
                    to.flag(ad.offered);
                });
            }
            Self::Subtitles(choice) => {
                start(17);
                to.maybe(choice, Writer::count);
            }
            Self::Ready(number) => {
                start(20);
                to.number(number);
            }
            Self::Begun(ago) => {
                start(19);
                to.duration(ago);
            }
            Self::Followed { number, next } => {
                start(27);
                to.number(number);
                to.number(next);
            }
            Self::Useless { script, error } => {
                start(18);
                to.count(script);
                failure(to, error);
            }
            Self::Picture(shape) => {
                start(21);
                to.number(shape.width);
                to.number(shape.height);
            }
            Self::Decoder { lane, name } => {
                start(22);
                to.lane(lane);
                to.text(name);
            }
            Self::Recovered { name, detail } => {
                start(23);
                to.text(name);
                to.text(detail);
            }
            Self::Declined {
                number,
                reason,
                missing,
                needs_ffmpeg,
            } => {
                start(15);
                to.number(number);
                to.text(reason);
                to.list(missing.iter(), |to, name| to.text(name));
                to.flag(needs_ffmpeg);
            }
            Self::Mute(codec) => {
                start(24);
                to.text(codec);
            }
            Self::Broken { name, detail } => {
                start(25);
                to.text(name);
                to.text(detail);
            }
            Self::Mistake(detail) => {
                start(26);
                to.text(detail);
            }
        }
    }
}

impl Writer {
    fn lane(&mut self, lane: Lane) {
        self.byte(match lane {
            Lane::Picture => 0,
            Lane::Sound => 1,
        });
    }

    /// A text, or nothing if it is empty.
    fn name(&mut self, text: &str) {
        self.maybe(Some(text).filter(|text| !text.is_empty()), Self::text);
    }

    fn seconds(&mut self, seconds: f64) {
        // The end of the last cue can be infinite.
        let nanos = seconds * 1e9;
        self.long(nanos.round() as i64);
    }
}

fn fetch(to: &mut Writer, fetch: &Fetch) {
    to.number(fetch.id);
    to.text(&fetch.address);
    to.maybe(fetch.range, |to, (first, last)| {
        to.size(first);
        to.size(last);
    });
    to.flag(fetch.header);
    to.byte(reason(fetch.reason));
    to.flag(fetch.fresh);
    to.flag(fetch.anonymous);
    to.maybe(fetch.patience, Writer::duration);
    to.list(fetch.headers.iter(), |to, (name, value)| {
        to.text(name);
        to.text(value);
    });
}

const fn reason(reason: Reason) -> u8 {
    match reason {
        Reason::Manifest => 0,
        Reason::Media => 1,
        Reason::Key => 2,
        Reason::Text => 3,
        Reason::Preview => 4,
        Reason::Service => 5,
    }
}

fn small(to: &mut Writer, picture: Option<Small<'_>>) {
    match picture {
        Some(Small::Image(Preview::Cell {
            image,
            column,
            row,
            columns,
            rows,
        })) => {
            to.byte(1);
            for place in [column, row, columns, rows] {
                to.number(*place);
            }
            to.bytes(image.bytes().unwrap_or_default());
        }
        Some(Small::Pixels { shape, pixels }) => {
            to.byte(2);
            to.number(shape.width);
            to.number(shape.height);
            to.bytes(pixels);
        }
        // Somebody has to decode frames first.
        None | Some(Small::Image(Preview::Frames(_))) => to.byte(0),
    }
}

fn news_of(to: &mut Writer, item: u32, news: &News, number: u32) {
    let mut start = |kind| {
        to.byte(kind);
        to.number(item);
    };
    match news {
        News::Status(status) => {
            start(3);
            to.number(number);
            to.byte(match status {
                Status::Loading => 0,
                Status::Paused => 1,
                Status::Playing => 2,
                Status::Buffering => 3,
                Status::Reconnecting { .. } => 4,
                Status::Ended => 5,
                Status::Failed => 6,
            });
            to.number(match status {
                Status::Reconnecting { attempt } => *attempt,
                _ => 0,
            });
        }
        News::Timeline {
            start: first,
            end,
            live,
            distance,
        } => {
            start(4);
            to.time(*first);
            to.time(*end);
            to.flag(*live);
            to.time(*distance);
        }
        News::Chosen { lane, choice } => {
            start(6);
            to.lane(*lane);
            to.count(*choice);
        }
        News::Date(date) => {
            start(8);
            to.maybe(*date, Writer::time);
        }
        News::Range { start: at, range } => {
            start(9);
            to.time(*at);
            to.text(&range.id);
            to.name(&range.class);
            to.time(range.start);
            to.maybe(range.duration, Writer::time);
            to.text(&range.attributes);
        }
        News::Message(message) => {
            start(28);
            to.time(message.start);
            to.maybe(message.duration, Writer::time);
            to.text(&message.scheme);
            to.name(&message.value);
            to.long(message.id.into());
            to.bytes(&message.data);
            to.maybe(message.title.as_deref(), Writer::text);
        }
        News::SessionData(data) => {
            start(29);
            to.list(data.iter(), |to, data| {
                to.text(&data.id);
                language(to, &data.language);
                to.text(&data.value);
                to.maybe(data.file.as_ref(), |to, file| {
                    to.text(&file.address);
                    to.flag(file.raw);
                });
            });
        }
        News::About { tags, chapters } => {
            start(10);
            to.list(tags.iter(), |to, (name, value)| {
                to.text(name);
                to.text(value);
            });
            to.list(chapters.iter(), |to, chapter| {
                to.seconds(chapter.start);
                to.seconds(chapter.end);
                to.text(&chapter.title);
            });
        }
        News::Font(font) => {
            start(31);
            let bytes = font.bytes().unwrap_or_default();
            let family = xvp_core::captions::ass::font_family(bytes);
            to.text(family.as_deref().unwrap_or_default());
            to.bytes(if family.is_some() { bytes } else { &[] });
        }
        News::Cover(image) => {
            start(11);
            to.bytes(image.bytes().unwrap_or_default());
        }
        News::Lost(error) => {
            start(13);
            failure(to, error);
        }
        News::Failed(error) => {
            start(14);
            to.number(number);
            failure(to, error);
        }
        // Whoever hears of these has more to say, and does that with a message of its own.
        News::Offer(_)
        | News::Cues(_)
        | News::SecondCues(_)
        | News::Preview(_)
        | News::Second(_)
        | News::Declined(_) => {}
    }
}

/// A language as Android names it. Nothing if the media does not know it.
fn language(to: &mut Writer, tag: &str) {
    let tag = match parts(tag) {
        (language, "") => language,
        _ => tag,
    };
    let is_known = !tag.eq_ignore_ascii_case("und");
    to.name(if is_known { tag } else { "" });
}

fn offer(to: &mut Writer, offer: &Offer, scripts: &[Script]) {
    let quality = |to: &mut Writer, quality: &Quality| {
        to.name(&quality.label);
        to.name(&quality.mime);
        language(to, &quality.language);
        to.size(quality.bandwidth);
        to.maybe(quality.shape.size, |to, (width, height)| {
            to.number(width);
            to.number(height);
        });
        to.maybe(quality.shape.frame_rate(), Writer::real);
        to.maybe(quality.shape.channels, Writer::number);
        to.byte(match quality.formats.video_range {
            Some("PQ") => 2,
            Some("HLG") => 1,
            _ => 0,
        });
        to.flag(quality.description);
        making(to, quality.making);
    };
    to.list(offer.pictures.iter(), quality);
    to.list(offer.sounds.iter(), quality);
    to.count(offer.subtitles.len() + scripts.len());
    for subtitle in &offer.subtitles {
        to.name(&subtitle.label);
        language(to, &subtitle.language);
        to.text(subtitle.codec);
        to.flag(subtitle.forced);
        to.flag(subtitle.captions || subtitle.inside.is_some());
        making(to, subtitle.making);
        let service = subtitle.inside.map(|inside| inside.service.instream_id());
        to.maybe(service, |to, service| to.text(&service));
    }
    for script in scripts {
        to.name(&script.label);
        language(to, &script.language);
        to.text("");
        to.flag(script.forced);
        to.flag(script.captions);
        making(to, Making::default());
        to.maybe(None, Writer::text);
    }
    to.list(offer.missing.iter(), quality);
}

fn making(to: &mut Writer, making: Making) {
    to.flag(making.generated);
    to.flag(making.translated);
}

fn cue(to: &mut Writer, cue: &Cue, drawn: &Drawn) {
    to.seconds(cue.start);
    to.seconds(cue.end);
    to.text(&cue.text);
    to.list(cue.styles.iter(), |to, style| {
        to.int(style.start.into());
        to.int(style.end.into());
        to.byte(style.flags | (u8::from(style.color.is_some()) << 7));
        if let Some(rgb) = style.color {
            let opacity = cue.appearance.as_ref().map_or(255, |line| line.rgba & 255);
            to.int(((opacity << 24) | rgb) as i32);
        }
    });
    to.maybe(cue.placement.as_ref(), |to, place| {
        to.real(place.x);
        to.real(place.y);
        to.real(place.anchor_x);
        to.real(place.anchor_y);
        to.maybe(place.line, Writer::int);
        to.maybe(place.size, Writer::real);
        to.real(place.align);
        to.flag(place.physical);
        to.flag(place.logical_anchor);
        to.byte(match place.direction {
            Direction::Horizontal => 0,
            Direction::Left => 1,
            Direction::Right => 2,
        });
        to.maybe(place.region, |to, region| {
            to.byte(region.index);
            to.byte(region.lines);
            to.flag(region.scroll_up);
        });
    });
    let picture = cue.picture.as_deref();
    let picture = picture.and_then(|picture| Some((picture, drawn.number(picture)?)));
    to.maybe(picture, |to, (picture, (number, is_new))| {
        to.number(number);
        let place = picture.place;
        for part in [place.left, place.top, place.width, place.height] {
            to.real(part);
        }
        if !is_new {
            to.byte(0);
        } else if let Some(png) = picture.png() {
            to.byte(2);
            to.bytes(png);
        } else {
            to.byte(1);
            to.number(picture.width);
            to.number(picture.height);
            to.bytes(&picture.pixels());
        }
    });
}

pub(super) fn failure(to: &mut Writer, error: &Error) {
    let mut texts: Vec<&str> = Vec::new();
    let mut status = 0;
    let mut pause = None;
    to.byte(match error {
        Error::Network => 0,
        Error::Timeout => 1,
        Error::Http(code) => {
            status = *code;
            2
        }
        Error::Busy { status: code, wait } => {
            status = *code;
            pause = Some(Time::from(*wait));
            2
        }
        Error::Refused => 3,
        Error::Unsupported(Missing::Decoder(mimes)) => {
            texts.extend(mimes.iter().map(String::as_str));
            4
        }
        Error::Unsupported(Missing::Quality) => 5,
        Error::Unsupported(Missing::Feature(name)) => {
            texts.push(name);
            6
        }
        Error::Media(detail) => {
            texts.push(detail);
            7
        }
        // Both lists can grow, and then this has to know.
        _ => 8,
    });
    to.number(status.into());
    to.maybe(pause, Writer::time);
    to.list(texts.into_iter(), Writer::text);
    let is_helped = |mimes| choice::needs_ffmpeg(mimes, &[]);
    to.flag(matches!(error, Error::Unsupported(Missing::Decoder(mimes)) if is_helped(mimes)));
}
