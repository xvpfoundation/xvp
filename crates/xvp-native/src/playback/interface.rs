//! Everything that crosses the line between the player and a platform.

use std::{sync::Arc, time::Duration};
use xvp_core::{
    breaks::{self, Ad},
    captions::Cue,
    client_data::{ClientData, Note},
    engine::{DateRange, Error, Message, Preferences, Quality, SessionData, Subtitle},
    file::{Chapter, Track},
    time::Time,
};

/// An output with a decoder and a queue of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Pictures.
    Picture,
    /// Sound.
    Sound,
}

impl Lane {
    /// Both, the picture first.
    pub const ALL: [Self; 2] = [Self::Picture, Self::Sound];
}

/// What an application opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    /// The complete address. The platform reads whatever it can name: a server, a
    /// disk or bytes that the application supplies.
    pub address: String,
    /// Other places with the same show, for when this one is down or silent. The
    /// first two count.
    pub backups: Vec<String>,
    /// What it is, if the application knows. Otherwise the address and then the
    /// first bytes tell.
    pub kind: Option<Kind>,
    /// Where to start. None for where the source wants its viewers to.
    pub start: Option<Time>,
    /// The bytes are on this device, where many small reads take no time.
    pub nearby: bool,
    /// The time since 1970 by the clock of the device.
    pub date: Time,
    /// What to tell a delivery network with each request. None to tell nothing.
    pub client_data: Option<ClientData>,
    /// Play the breaks that a stream announces, such as ads. The platform needs a second
    /// player for them, see [`Second`].
    pub breaks: bool,
}

/// The kinds of source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A manifest that lists segments.
    Stream,
    /// One file with everything in it.
    Film,
}

/// Something that happened on the platform.
#[derive(Debug)]
pub enum Event<'a> {
    /// The viewer wants to play.
    Play,
    /// The viewer wants to pause.
    Pause,
    /// The viewer wants to be somewhere else.
    Seek(Time),
    /// How fast to play, from 0.25 to 4. Playing and pausing are not a rate.
    Rate(f64),
    /// The viewer chose one of the listed qualities or tracks, or leaves the choice
    /// to the player again.
    Select {
        /// The output that it is about.
        lane: Lane,
        /// Position in [`Offer::pictures`] or [`Offer::sounds`].
        choice: Option<usize>,
    },
    /// The viewer chose subtitles, or none.
    Subtitle {
        /// Position in [`Offer::subtitles`].
        choice: Option<usize>,
        /// Show them this much later than the picture.
        delay: Time,
    },
    /// Another text track of the same film, with its own offset.
    SecondSubtitle {
        /// Position in the offer.
        choice: Option<usize>,
        /// Show this language this much later.
        delay: Time,
    },
    /// The viewer points at this moment of the timeline to see a picture of it, or
    /// no longer does. There can be several answers, each better than the last one, or none if
    /// the viewer would see no difference.
    Preview(Option<Time>),
    /// Somebody wants the picture at this moment, and nothing before it. There is one answer,
    /// unless another question follows.
    Thumbnail(Time),
    /// What the application, the screen and the device allow has changed.
    Prefer(Preferences),
    /// Something happened in the second player.
    Second {
        /// The number of [`Second::Open`].
        number: u32,
        /// What it was.
        event: breaks::Event,
    },
    /// The viewer wants to leave the break that plays.
    Skip,
    /// The answer to [`Order::Inspect`], one for each format in its order.
    Inspected(Vec<bool>),
    /// A server answered, or whoever else has the bytes.
    Responded {
        /// The download.
        id: u32,
        /// What it said before the first byte.
        response: Response<'a>,
    },
    /// Some more of a download arrived.
    Received {
        /// The download.
        id: u32,
        /// The next bytes.
        bytes: &'a [u8],
    },
    /// All of a download arrived.
    Finished(u32),
    /// A download ended early.
    Broke {
        /// The download.
        id: u32,
        /// Why.
        cause: Cause,
    },
    /// An output dropped everything that it was given, as the system makes it do in
    /// the background. It wants to go on where it was.
    Lost(Lane),
    /// An output cannot decode what it was given last.
    Refused(Lane),
    /// The first picture, or that of the last seek, is on the screen, so the next seek need not
    /// wait. A platform that always tells says so with [`super::Player::lands`]. One that cannot
    /// tell goes on with the usual pace.
    Landed,
    /// The device has no network at all, or has one again. Meanwhile a source that played
    /// is not given up, and it goes on as soon as the network is back.
    Network {
        /// Whether there is none.
        away: bool,
    },
    /// The time that [`super::Player::deadline`] gave has come, or something else is a
    /// good moment to look at the clock.
    Tick,
}

/// What a server said before the first byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Response<'a> {
    /// The HTTP status. A disk answers as a server would: 206 for a part.
    pub status: u16,
    /// Size of the body, if known.
    pub length: Option<u64>,
    /// `Content-Range`.
    pub range: Option<&'a str>,
    /// `ETag`.
    pub version: Option<&'a str>,
    /// `Date`.
    pub date: Option<&'a str>,
    /// `Retry-After`, as a time to wait.
    pub wait: Option<Duration>,
    /// Where it finally came from, after any redirects.
    pub address: &'a str,
    /// `icy-name`, the name of a radio station.
    pub station: Option<&'a str>,
    /// `icy-metaint`: a radio station puts a note about the song behind each time so many
    /// bytes. It only does if it was asked to, see [`Fetch::headers`].
    pub interval: Option<u32>,
    /// It comes from this device, whatever the address says, as with a download. So its speed
    /// says nothing about the network.
    pub nearby: bool,
}

/// Why a download ended early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The connection was lost, or never made.
    Lost,
    /// Nothing arrived for as long as [`Fetch::patience`] allows.
    Timeout,
    /// The application or the system does not allow this address.
    Refused,
}

/// Something the platform must do.
#[derive(Debug)]
pub enum Order {
    /// Download this.
    Fetch(Fetch),
    /// Give a download up and report nothing more about it.
    Cancel(u32),
    /// Find out which of these MIME types the device decodes and answer with
    /// [`Event::Inspected`].
    Inspect(Vec<String>),
    /// There is something in [`super::Player::next`] for this output again.
    Supply(Lane),
    /// Drop everything that the output has not shown yet. The last picture stays on
    /// the screen until another one comes.
    Flush(Lane),
    /// Set the clock that both outputs follow.
    Clock {
        /// How fast it runs. Zero holds it.
        rate: f64,
        /// Where it goes on. None for where it is.
        at: Option<Time>,
    },
    /// Tell the application.
    Tell(News),
}

/// One download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetch {
    /// Names it from now on. Never used twice by a player.
    pub id: u32,
    /// The complete address.
    pub address: String,
    /// The first and the last byte to ask for. None for all of it.
    pub range: Option<(u64, u64)>,
    /// Ask for the headers only.
    pub header: bool,
    /// What it is for.
    pub reason: Reason,
    /// Ask the server itself. An answer from a cache would be of no use.
    pub fresh: bool,
    /// Send no cookies or other credentials.
    pub anonymous: bool,
    /// Report [`Cause::Timeout`] if nothing arrives for this long.
    pub patience: Option<Duration>,
    /// Headers to add, for the delivery network.
    pub headers: Vec<(&'static str, String)>,
    /// What the player knows about the media in it.
    pub(super) note: Note,
}

/// What a download is for. A platform can put the urgent ones first, and tell an
/// application that wants to sign or count requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// What describes a stream.
    Manifest,
    /// Pictures or sound.
    Media,
    /// A key that opens the media.
    Key,
    /// Subtitles.
    Text,
    /// Pictures for the timeline. Everything else is more urgent.
    Preview,
    /// The time, or which server to prefer.
    Service,
}

/// What the application is told.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// What to show in the controls.
    Status(Status),
    /// Where a viewer can go. A live stream moves on and says so again.
    Timeline {
        /// The first position.
        start: Time,
        /// The end of the media that exists.
        end: Time,
        /// Whether more will follow.
        live: bool,
        /// How far from the end a viewer belongs who goes to the live edge.
        distance: Time,
    },
    /// What there is to choose from. It replaces an earlier one.
    Offer(Offer),
    /// What an output gets from here on.
    Chosen {
        /// The output.
        lane: Lane,
        /// Position in [`Offer::pictures`] or [`Offer::sounds`].
        choice: usize,
    },
    /// The subtitles to show now, in place of all before. They are in the order in
    /// which to draw them.
    Cues(Vec<Cue>),
    /// Replace the second language only.
    SecondCues(Vec<Cue>),
    /// The date at position zero, as the time since 1970. None if nobody knows.
    Date(Option<Time>),
    /// The service marks a stretch of the timeline, such as an ad.
    Range {
        /// Where it starts.
        start: Time,
        /// What the service says about it.
        range: DateRange,
    },
    /// The manifest announces something at a moment of the timeline.
    Message(Message),
    /// What the service says about the whole stream.
    SessionData(Vec<SessionData>),
    /// What a file says about itself.
    About {
        /// A field name as FFmpeg spells it, and its value.
        tags: Vec<(&'static str, String)>,
        /// Chapters in order.
        chapters: Vec<Chapter>,
    },
    /// A cover picture as JPEG or PNG.
    Cover(Piece),
    /// A font attached to a film. Only with [Preferences::embedded_fonts].
    Font(Piece),
    /// An answer to [`Event::Preview`] or [`Event::Thumbnail`]. None if there is no picture.
    Preview(Option<Preview>),
    /// The second player has something to do, which shows the breaks of a stream.
    Second(Second),
    /// The connection is gone while the viewer does not play, so nothing brings it back
    /// by itself. The next [`Event::Play`] or [`Event::Seek`] tries again.
    Lost(Error),
    /// This player cannot play the source, but another one may. Nothing follows.
    Declined(&'static str),
    /// Playback is over. Nothing follows.
    Failed(Error),
}

/// What a second player has to do, which shows the breaks of a stream over it. While it
/// shows one, the status of this player says what the viewer wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Second {
    /// Open this ad in place of what is there. Do not show or play it yet. Answer with
    /// [`Event::Second`], and say several times a second how far it is.
    Open {
        /// Names it in the answers.
        number: u32,
        /// Where it is.
        address: String,
    },
    /// Show it over this player. This comes again when something in it changes. None once
    /// the break is over: the status of this player counts again, but the last picture of
    /// the break stays.
    Show(Option<Ad>),
    /// Play it, or pause it.
    Play(bool),
    /// Remove it. This player has its own picture again.
    Close,
}

/// What a viewer can choose from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    /// Qualities of the picture, the cheapest first.
    pub pictures: Vec<Quality>,
    /// Languages and qualities of the sound, in the order of the source.
    pub sounds: Vec<Quality>,
    /// Subtitles, in the order of the source. Some are pictures. A host draws those as
    /// [`News::Cues`] brings them, or into the film, see [`super::Player::draws`].
    pub subtitles: Vec<Subtitle>,
    /// Whether a second subtitle track of this source can play alongside the first.
    pub two_subtitles: bool,
    /// Pictures and sound of a file that nothing here decodes. If that is all its sound, it
    /// plays without any.
    pub missing: Vec<Quality>,
}

/// What the controls show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Nothing can be shown yet.
    #[default]
    Loading,
    /// Ready, and waiting for the viewer.
    Paused,
    /// The clock runs.
    Playing,
    /// The viewer wants to play and media is on its way.
    Buffering,
    /// The connection was lost, and everything that was loaded is played. The next
    /// attempt starts by itself.
    Reconnecting {
        /// How many there were, with this one.
        attempt: u32,
    },
    /// Everything was played.
    Ended,
    /// Playback is over, see [`News::Failed`].
    Failed,
}

/// Bytes that several owners share. They are freed with the last one.
#[derive(Clone, Debug)]
pub struct Piece {
    /// The download that they are a part of.
    pub whole: Arc<Vec<u8>>,
    /// Where they start in it.
    pub offset: usize,
    /// How many there are.
    pub size: usize,
}

impl Piece {
    /// All of a download.
    pub fn all(bytes: Vec<u8>) -> Self {
        let size = bytes.len();
        let whole = Arc::new(bytes);
        Self {
            whole,
            offset: 0,
            size,
        }
    }

    /// The bytes. None if the numbers do not fit.
    pub fn bytes(&self) -> Option<&[u8]> {
        self.whole.get(self.offset..)?.get(..self.size)
    }
}

impl PartialEq for Piece {
    fn eq(&self, other: &Self) -> bool {
        self.bytes() == other.bytes()
    }
}

/// How to decode what an output gets.
#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    /// Tells it from every other one of this player. An output that remembers the
    /// last number knows when to set up its decoder anew.
    pub number: u32,
    /// The codec, its configuration, size, color and so on.
    pub track: Track,
}

/// One encoded picture or block of sound, in decoding order.
#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    /// What decodes it.
    pub format: Arc<Format>,
    /// The encoded bytes, as they are in the file. [`Track::packing`] says how to
    /// unpack them, unless the player has already done that.
    pub data: Piece,
    /// When to decode it, on the timeline. It never goes back within a format, unless the
    /// decoder begins anew.
    pub decode: Time,
    /// When to present it, on the timeline.
    pub present: Time,
    /// How long it lasts.
    pub duration: Time,
    /// Whether decoding can start here.
    pub key: bool,
    /// False if it is only there for the decoder, because its time is before the
    /// place where the viewer goes on.
    pub shown: bool,
    /// Whether nothing that the decoder knows carries over from what came before.
    pub fresh: bool,
    /// Whether it is the picture of the place where the viewer went, and nothing was
    /// shown there yet. It can go on the screen as soon as it is decoded.
    pub at_once: bool,
}

/// Where a viewer went who wanted to see one picture more, or one less.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The time of the picture.
    pub to: Time,
    /// Whether the output has the picture, so that it only takes the clock to show it.
    /// Otherwise this is a seek like any other.
    pub ready: bool,
}

/// A picture for a moment of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    /// One cell of a grid in an image.
    Cell {
        /// The image as JPEG, PNG or whatever the service has.
        image: Piece,
        /// Counted from the left.
        column: u32,
        /// Counted from the top.
        row: u32,
        /// How many there are side by side.
        columns: u32,
        /// How many there are one below the other.
        rows: u32,
    },
    /// Decode these in order and show the last one.
    Frames(Vec<Packet>),
}

/// How things are going, for an application that shows it or measures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Health {
    /// How far the media reaches that is here without a gap from the position on.
    pub buffered: Time,
    /// Bits per second that the network carried lately, or 0.
    pub speed: f64,
    /// Bytes that arrived since the source was opened.
    pub received: u64,
    /// Bytes of media in memory.
    pub kept: u64,
    /// How often playback had to wait for media after it began.
    pub stalls: u32,
    /// How long the viewer waited in all of them.
    pub waited: Duration,
}
