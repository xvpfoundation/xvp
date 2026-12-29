//! What Kotlin wants.

use super::Reader;
use std::time::Duration;
use xvp_core::{client_data::ClientData, time::Time};
use xvp_native::playback::{Cause, Kind, Lane, Response};

/// Something for the engine to do or to know.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Open this in place of what is open.
    Open(Box<Opening>),
    /// Get this ready, so that it starts at once when it is opened. None if nothing is known
    /// to come.
    Prepare(Option<Box<Opening>>),
    /// Kotlin knows that playback has gone on with what it had to get ready. What it said before
    /// this was about the item before.
    Follow {
        /// The item that plays now.
        item: u32,
        /// Names this command, like one that moves.
        number: u32,
    },
    /// Let go of everything that is open.
    Close,
    /// The viewer wants to play.
    Play,
    /// The viewer wants to pause.
    Pause,
    /// The viewer wants to be somewhere else. The number is higher with each command that
    /// moves.
    Seek {
        /// Names this command.
        number: u32,
        /// Where to go.
        to: Time,
    },
    /// The viewer wants to see the next picture, or the one before.
    Step {
        /// Names this command.
        number: u32,
        /// Whether it is the next one.
        forward: bool,
    },
    /// How fast to play.
    Rate(f64),
    /// The viewer chose a quality or a sound, or leaves the choice to the player again.
    Select {
        /// What it is about.
        lane: Lane,
        /// Its place in the offer.
        choice: Option<usize>,
    },
    /// The viewer chose subtitles, none, or leaves it to the rules.
    Subtitles {
        /// None for the rules. The inner one is none for no subtitles.
        choice: Option<Option<usize>>,
        /// More of them to show as well. They have to be in a file of their own.
        second: Option<usize>,
        /// Show all of them so much later.
        delay: Time,
    },
    /// Play this part of the item again and again, or no longer.
    Repeat(Option<(Time, Time)>),
    /// Play the sound so much later than the pictures.
    SoundDelay(Time),
    /// Change how the sound sounds.
    Effects(Effects),
    /// The viewer has one more file with subtitles for what is open. An offer has it behind
    /// all others.
    Script(Script),
    /// What the viewer, the screen and the network want has changed.
    Prefer(Wishes),
    /// The viewer looks for a place and wants to see it in small.
    Preview {
        /// Names the question in the answer.
        number: u32,
        /// The place. None if nobody looks any more.
        at: Option<Time>,
        /// No side of the picture has more pixels.
        size: u32,
    },
    /// The viewer wants to leave the ad.
    Skip,
    /// How loud to play, from 0 to 1.
    Volume(f64),
    /// Whether the device has a network at all.
    Online(bool),
    /// The system needs memory, or another player needs a decoder.
    Rest,
    /// A server answered.
    Responded {
        /// The item that it belongs to.
        item: u32,
        /// The download.
        id: u32,
        /// What it said before the first byte.
        reply: Reply,
    },
    /// All of a download is there.
    Finished {
        /// The item that it belongs to.
        item: u32,
        /// The download.
        id: u32,
    },
    /// A download ended early.
    Broke {
        /// The item that it belongs to.
        item: u32,
        /// The download.
        id: u32,
        /// Why.
        cause: Cause,
    },
}

/// What to open, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    /// Names it in everything that is said about it. It is a number like those of the
    /// commands that move, because opening moves too.
    pub item: u32,
    /// Where it is.
    pub address: Address,
    /// Other places with the same show.
    pub backups: Vec<String>,
    /// What it is, if the application knows.
    pub kind: Option<Kind>,
    /// Where to start. None for where it wants to.
    pub start: Option<Time>,
    /// Where to stop, as if the media ended there.
    pub end: Option<Time>,
    /// The time since 1970.
    pub date: Time,
    /// What a delivery network learns.
    pub client_data: Option<ClientData>,
    /// Whether to play the ads that it announces.
    pub breaks: bool,
    /// Whether to load fonts attached to the film.
    pub embedded_fonts: bool,
    /// Whether to play as soon as it can.
    pub plays: bool,
    /// How fast. This counts for everything from now on, so what only gets ready does not say it.
    pub rate: f64,
    /// Subtitles in files of their own. An offer has them behind those of the media.
    pub scripts: Vec<Script>,
    /// What to choose by.
    pub wishes: Wishes,
}

/// Subtitles in a file of their own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Script {
    /// Where the file is. Kotlin loads it.
    pub address: String,
    /// A name for the viewer, or nothing.
    pub label: String,
    /// The language, or nothing.
    pub language: String,
    /// Whether everybody should read them.
    pub forced: bool,
    /// Whether they also say what can be heard.
    pub captions: bool,
}

/// Where the bytes come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// The complete address. It says what the file is, and names it in requests.
    pub text: String,
    /// A file that Kotlin has opened, and that is closed here. Without it, Kotlin gets the
    /// bytes.
    pub file: Option<File>,
}

/// A file, or a part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File {
    /// Its number for the system.
    pub descriptor: i32,
    /// Where it begins in there.
    pub offset: u64,
    /// How long it is.
    pub length: u64,
}

/// How the sound sounds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    /// So many semitones higher.
    pub pitch: f64,
    /// So many decibels louder, for each band of the equalizer. Those that are not there
    /// stay as they are.
    pub gains: Vec<f64>,
}

/// What the player chooses by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wishes {
    /// The languages to hear, the best one first.
    pub languages: Vec<String>,
    /// Whether the sound should describe the pictures.
    pub description: Option<bool>,
    /// Which subtitles to show.
    pub subtitles: Subtitles,
    /// No picture with more lines.
    pub height: Option<u32>,
    /// No quality with more bits a second.
    pub bitrate: Option<u64>,
    /// Whether the screen shows high dynamic range, and may.
    pub high_dynamic_range: bool,
    /// Pixels that the picture covers.
    pub surface: Option<(u32, u32)>,
    /// How far from the end of a live stream to be.
    pub distance: Option<Time>,
    /// How many seconds of it can be replayed.
    pub history: u32,
    /// Decode on the processor where that is possible.
    pub software: bool,
    /// Whether the display may go dark for a moment to refresh in step with a film.
    pub matches_rate: bool,
}

/// Which subtitles to show if nobody has chosen any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subtitles {
    /// The languages, the best one first.
    pub languages: Vec<String>,
    /// Whether the viewer wants them in any case. Otherwise only when the sound is in none
    /// of the languages.
    pub always: bool,
    /// Whether everybody gets only what everybody should read.
    pub forced_only: bool,
    /// Whether those are better that also say what can be heard.
    pub captions: bool,
}

/// What a server said before the first byte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// Size of the body, if known.
    pub length: Option<u64>,
    /// `Content-Range`.
    pub range: Option<String>,
    /// `ETag`.
    pub version: Option<String>,
    /// `Date`.
    pub date: Option<String>,
    /// `Retry-After`, as a time to wait.
    pub wait: Option<Duration>,
    /// Where it came from in the end.
    pub address: String,
    /// `icy-name`, the name of a radio station.
    pub station: Option<String>,
    /// `icy-metaint`, so many bytes lie between two notes about the song.
    pub interval: Option<u32>,
    /// It comes from this device, as with a download.
    pub nearby: bool,
}

impl Reply {
    /// The same for the player.
    pub fn response(&self) -> Response<'_> {
        Response {
            status: self.status,
            length: self.length,
            range: self.range.as_deref(),
            version: self.version.as_deref(),
            date: self.date.as_deref(),
            wait: self.wait,
            address: &self.address,
            station: self.station.as_deref(),
            interval: self.interval,
            nearby: self.nearby,
        }
    }
}

impl Command {
    /// Read a message. None if it is damaged, which would be a mistake in this SDK.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let command = Self::fields(&mut from)?;
        from.0.is_empty().then_some(command)
    }

    fn fields(from: &mut Reader<'_>) -> Option<Self> {
        Some(match from.byte()? {
            1 => Self::Open(Box::new(opening(from)?)),
            2 => Self::Play,
            3 => Self::Pause,
            4 => Self::Seek {
                number: from.number()?,
                to: from.time()?,
            },
            5 => Self::Step {
                number: from.number()?,
                forward: from.flag()?,
            },
            6 => Self::Rate(from.real()?),
            7 => Self::Select {
                lane: lane(from)?,
                choice: choice(from)?,
            },
            8 => Self::Subtitles {
                choice: from.maybe(choice)?,
                second: choice(from)?,
                delay: from.time()?,
            },
            9 => Self::Prefer(wishes(from)?),
            10 => Self::Skip,
            11 => Self::Volume(from.real()?),
            12 => Self::Online(from.flag()?),
            13 => Self::Rest,
            14 => Self::Responded {
                item: from.number()?,
                id: from.number()?,
                reply: reply(from)?,
            },
            15 => Self::Finished {
                item: from.number()?,
                id: from.number()?,
            },
            16 => Self::Broke {
                item: from.number()?,
                id: from.number()?,
                cause: match from.byte()? {
                    0 => Cause::Lost,
                    1 => Cause::Timeout,
                    2 => Cause::Refused,
                    _ => return None,
                },
            },
            17 => Self::Prepare(from.maybe(opening)?.map(Box::new)),
            18 => Self::Close,
            19 => Self::Preview {
                number: from.number()?,
                at: from.maybe(Reader::time)?,
                size: from.number()?,
            },
            20 => Self::Repeat(from.maybe(|from| Some((from.time()?, from.time()?)))?),
            21 => Self::SoundDelay(from.time()?),
            22 => Self::Script(script(from)?),
            23 => Self::Follow {
                item: from.number()?,
                number: from.number()?,
            },
            24 => Self::Effects(Effects {
                pitch: from.real()?,
                gains: from.list(Reader::real)?,
            }),
            _ => return None,
        })
    }
}

fn lane(from: &mut Reader<'_>) -> Option<Lane> {
    Lane::ALL.get(usize::from(from.byte()?)).copied()
}

/// A place in a list, or -1 for none.
fn choice(from: &mut Reader<'_>) -> Option<Option<usize>> {
    match from.int()? {
        -1 => Some(None),
        place => usize::try_from(place).ok().map(Some),
    }
}

fn opening(from: &mut Reader<'_>) -> Option<Opening> {
    let options;
    Some(Opening {
        item: from.number()?,
        address: Address {
            text: from.text()?,
            file: from.maybe(|from| {
                Some(File {
                    descriptor: from.int()?,
                    offset: from.size()?,
                    length: from.size()?,
                })
            })?,
        },
        backups: from.list(Reader::text)?,
        kind: match from.byte()? {
            0 => None,
            1 => Some(Kind::Stream),
            2 => Some(Kind::Film),
            _ => return None,
        },
        start: from.maybe(Reader::time)?,
        end: from.maybe(Reader::time)?,
        date: from.time()?,
        client_data: from.maybe(|from| {
            Some(ClientData {
                content: from.text()?,
                session: from.text()?,
                headers: from.flag()?,
            })
        })?,
        breaks: {
            options = from.byte()?;
            if options > 3 {
                return None;
            }
            options & 1 != 0
        },
        embedded_fonts: options & 2 != 0,
        plays: from.flag()?,
        rate: from.real()?,
        scripts: from.list(script)?,
        wishes: wishes(from)?,
    })
}

fn script(from: &mut Reader<'_>) -> Option<Script> {
    Some(Script {
        address: from.text()?,
        label: from.maybe(Reader::text)?.unwrap_or_default(),
        language: from.maybe(Reader::text)?.unwrap_or_default(),
        forced: from.flag()?,
        captions: from.flag()?,
    })
}

fn wishes(from: &mut Reader<'_>) -> Option<Wishes> {
    Some(Wishes {
        languages: from.list(Reader::text)?,
        description: from.maybe(Reader::flag)?,
        subtitles: Subtitles {
            languages: from.list(Reader::text)?,
            always: from.flag()?,
            forced_only: from.flag()?,
            captions: from.flag()?,
        },
        height: from.maybe(Reader::number)?,
        bitrate: from.maybe(Reader::size)?,
        high_dynamic_range: from.flag()?,
        surface: from.maybe(|from| Some((from.number()?, from.number()?)))?,
        distance: from.maybe(Reader::time)?,
        history: from.number()?,
        software: from.flag()?,
        matches_rate: from.flag()?,
    })
}

fn reply(from: &mut Reader<'_>) -> Option<Reply> {
    Some(Reply {
        status: from.int()?.try_into().ok()?,
        length: from.maybe(Reader::size)?,
        range: from.maybe(Reader::text)?,
        version: from.maybe(Reader::text)?,
        date: from.maybe(Reader::text)?,
        wait: from.maybe(Reader::duration)?,
        address: from.text()?,
        station: from.maybe(Reader::text)?,
        interval: from.maybe(Reader::number)?,
        nearby: from.flag()?,
    })
}
