//! Everything that crosses the line between the engine and a host.

use super::Error;
pub use crate::adaptive::{
    Shape,
    events::Event as Message,
    hls::{DateRange, Formats, Making, SessionData, SessionFile},
};
use crate::{
    adaptive::Resource,
    captions::{Cue, broadcast::Service},
    history::History,
    memory::Memory,
    recovery::request_delay,
    time::Time,
};
use std::time::Duration;

/// Names one download. Never used twice in a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RequestId(pub(super) u32);

impl RequestId {
    /// The number to send across a language boundary.
    pub const fn get(self) -> u32 {
        self.0
    }

    /// The request that a host names. An unknown one is ignored.
    pub const fn from_host(number: u32) -> Self {
        Self(number)
    }
}

/// Media with its own decoder and its own place in the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Track {
    /// Pictures.
    Video,
    /// Sound.
    Audio,
}

/// What a download is for, and so who reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// What describes the stream. The engine reads it, so answer with
    /// [`Event::Body`]. A live one is asked for again and again. Never take it
    /// from a cache without asking the server.
    Manifest,
    /// The segments of one HLS quality. Like a manifest, but a live server can
    /// hold its answer until there is news.
    Playlist,
    /// Where the segments of one DASH quality lie in its file. Answer with
    /// [`Event::Body`], and with exactly the bytes that were asked for.
    Index,
    /// A part of the subtitles, at most 2 MiB. Answer with [`Event::Body`].
    Text,
    /// The 16 bytes of an AES-128 key. Keep it until it is cancelled and answer
    /// with [`Event::Stored`].
    Key,
    /// Which of several servers to prefer. Answer with [`Event::Body`], at most
    /// 64 KiB. Send no credentials and use no cache.
    Steering,
    /// A picture for the timeline, or the setup that decodes it, at most 8 MiB.
    /// Keep it until it is cancelled and answer with [`Event::Stored`].
    Preview,
    /// The time by a clock of the service. Answer with [`Event::Body`].
    Clock {
        /// Ask with HEAD and hand over the `Date` header instead of a body.
        header: bool,
    },
    /// Decoder setup. Keep it until it is cancelled and answer with
    /// [`Event::Stored`]. After [`Event::Headless`] this is another segment, whose
    /// headers the one that lacks them needs.
    Setup {
        /// The track that needs it.
        track: Track,
        /// Position in the announced qualities of that track.
        quality: usize,
        /// MIME type of the media it decodes, or empty if only the setup tells.
        /// It can change on the way.
        mime: String,
        /// Decrypt it with this before anything else.
        lock: Option<Lock>,
    },
    /// One segment. Keep it until it is appended or cancelled and answer with
    /// [`Event::Stored`].
    Segment {
        /// The track it belongs to.
        track: Track,
        /// Position in the announced qualities of that track.
        quality: usize,
        /// The setup that decodes it, unless the media contains one. It can
        /// still be on its way. If that fails, the next setup for the same track
        /// takes its place.
        setup: Option<RequestId>,
        /// Media with another number was recorded apart. No headers and no sound go on
        /// from one to the next.
        recording: u64,
        /// Counts the segments of a quality, and within one of them the parts of it that
        /// a live service offers before all of it.
        number: (u64, u16),
        /// How long it plays.
        length: Time,
        /// Decrypt it with this before anything else.
        lock: Option<Lock>,
        /// The service can still be recording it, and then sends each piece as
        /// soon as it exists. Only the time that a piece takes to arrive tells
        /// how fast the connection is, so report that in [`Event::Stored`].
        growing: bool,
    },
}

/// AES-128 in CBC mode with PKCS #7 padding over a whole download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    /// The key, which the host already has.
    pub key: RequestId,
    /// The initialization vector.
    pub iv: [u8; 16],
}

/// Why a download failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No complete response arrived.
    Lost,
    /// The host stopped waiting.
    Timeout,
    /// The server answered with this HTTP status.
    Status(u16),
    /// The same, and it asked to be left alone for a while with a `Retry-After`
    /// header.
    Busy {
        /// The HTTP status.
        status: u16,
        /// How long to wait.
        wait: Duration,
    },
    /// The application does not allow this address. Nothing was sent.
    Refused,
    /// All of it arrived, and it is not what was asked for.
    Damaged,
}

impl Failure {
    /// Whether the server works and lacks just this.
    pub(super) fn is_missing(self) -> bool {
        matches!(self, Self::Status(404 | 410))
    }

    /// Whether the network or the server can be back a little later.
    pub(super) fn passes(self) -> bool {
        match self {
            Self::Lost | Self::Timeout => true,
            Self::Status(status) => request_delay(Some(status), 0).is_some(),
            Self::Busy { .. } | Self::Refused | Self::Damaged => false,
        }
    }
}

/// One quality or language of a track.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quality {
    /// Advertised bits per second.
    pub bandwidth: u64,
    /// MIME type with its codecs. Empty if the source does not say.
    pub mime: String,
    /// Resolution or name, for a person to choose by.
    pub label: String,
    /// Language of the sound, if the source says.
    pub language: String,
    /// Whether the sound describes the picture.
    pub description: bool,
    /// Who made the sound.
    pub making: Making,
    /// What the source says about its range and codecs.
    pub formats: Formats,
    /// What the source says about its size, rate and channels.
    pub shape: Shape,
    /// The group of captions that the picture itself carries.
    pub captions: Option<usize>,
}

/// Subtitles to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtitle {
    /// Name, for a person to choose by. It can be empty.
    pub label: String,
    /// Language, if the source says.
    pub language: String,
    /// Short name of the format.
    pub codec: &'static str,
    /// Whether everybody should see them, such as the words of an alien.
    pub forced: bool,
    /// Who wrote them.
    pub making: Making,
    /// The track describes sounds as well as speech.
    pub captions: bool,
    /// Captions that the picture carries. The host decodes them, and the engine
    /// loads nothing more for them.
    pub inside: Option<Inside>,
}

/// How many [`Command::Cues`] the engine expects the host to keep.
pub const STRETCHES: usize = 8;

/// Names captions that the picture carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inside {
    /// Only pictures with this [`Quality::captions`] carry them.
    pub group: usize,
    /// The service within the group.
    pub service: Service,
}

/// What the application, the screen and the device allow. Send it again when
/// something changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preferences {
    /// Leave out pictures that cost more bits per second. Counts when a source
    /// opens.
    pub max_bitrate: Option<u64>,
    /// The language to hear. Empty for the one that the source prefers. There can be
    /// several with commas in between, the best one first.
    pub language: String,
    /// Whether the sound should describe the picture.
    pub description: Option<bool>,
    /// Whether the screen shows high dynamic range.
    pub high_dynamic_range: bool,
    /// Pixels that the picture covers. More would only cost data.
    pub surface: Option<(u32, u32)>,
    /// A picture this high makes the device drop frames.
    pub overload: Option<u32>,
    /// Whether the host can get licences for protected media. The media tells
    /// its decoder what it needs, so the engine passes it on as it is.
    pub licences: bool,
    /// Whether the application has another address to try. The engine then does
    /// not insist on a manifest that cannot be read, and has less patience with a
    /// server that is silent.
    pub alternatives: bool,
    /// How much of a live stream a viewer can replay without the network.
    pub history: History,
    /// How far from the end of a live stream the viewer wants to be. None for
    /// where the service wants its viewers.
    pub distance: Option<Time>,
    /// Whether to load the subtitle fonts of this file. Only for a trusted source.
    pub embedded_fonts: bool,
    /// How much media there is memory for. None for as much as seems useful.
    pub memory: Option<Memory>,
}

/// A stretch that an output can still show of one track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// The track.
    pub track: Track,
    /// Where it starts on the timeline.
    pub from: Time,
    /// Where it ends.
    pub until: Time,
}

/// Where to find the picture for a moment of the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The media that shows it, which the host has. It keeps it until the engine
    /// cancels it, because the next moment can be in it as well.
    pub media: RequestId,
    /// How to get at the picture.
    pub view: View,
}

/// How to get a picture out of its media.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The media is an image with a grid of pictures.
    Cell {
        /// Counted from the left.
        column: u32,
        /// Counted from the top.
        row: u32,
        /// How many there are side by side.
        columns: u32,
        /// How many there are one below the other.
        rows: u32,
    },
    /// The media is a piece of video.
    Frame {
        /// What decodes it, unless the media contains that. The host has it.
        setup: Option<RequestId>,
        /// The picture to show, counted from the first one.
        at: Time,
    },
}

/// What an application shows.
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
    /// Everything was played.
    Ended,
    /// The session is over, see [`Command::Fail`].
    Failed,
}

/// How long a download took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Took {
    /// All of it, without the pauses of a service that was still recording the media.
    pub all: Duration,
    /// How much of that was over when the server answered. It says nothing about the speed
    /// of the connection.
    pub wait: Duration,
}

impl Took {
    /// How many bytes can arrive during the wait for the next answer. Keep at least
    /// three quarters of this transfer free of competition, even on a slow server.
    pub fn overlap(self, bytes: u32, total: u32) -> u32 {
        self.lead(bytes, total, Duration::ZERO)
    }

    /// The next video needs time for a complete key frame to reach the decoder.
    /// Allow up to two refreshes without increasing the byte or fraction limits.
    pub fn video_overlap(self, bytes: u32, total: u32) -> u32 {
        self.lead(bytes, total, (self.wait / 2).min(Duration::from_millis(32)))
    }

    fn lead(self, bytes: u32, total: u32, extra: Duration) -> u32 {
        let body = self.all.saturating_sub(self.wait);
        if bytes >= total
            || body < Duration::from_millis(40)
            || self.wait < Duration::from_millis(8)
        {
            return 0;
        }
        let wait = self
            .wait
            .saturating_add(extra)
            .min(Duration::from_millis(250));
        let lead = f64::from(bytes) * wait.as_secs_f64() / body.as_secs_f64();
        (lead.round() as u32).min(total / 4).min(512 * 1024)
    }
}

/// Something that happened in the host.
#[derive(Clone, Debug, PartialEq)]
pub enum Event<'a> {
    /// The application opened a source.
    Open {
        /// Where its manifest is.
        address: &'a str,
        /// The time since 1970 by the clock of the device. A live service can
        /// overrule it.
        date: Time,
    },
    /// The viewer wants to play.
    Play,
    /// The viewer wants to pause.
    Pause,
    /// The viewer watches faster or slower from now on. At 2 the media in hand lasts
    /// half as long and costs twice the connection. Playing and pausing are not a
    /// rate. The engine counts with 0.25 to 4 and ignores what no viewer can want.
    Rate(f64),
    /// The viewer wants to be somewhere else. Before anything is known, this is where
    /// a recording starts. A live stream starts close to live all the same.
    Seek {
        /// The new position.
        to: Time,
        /// Everything that the output could show again, in any order. Without
        /// it the engine loads all of it anew.
        held: &'a [Held],
    },
    /// The output refused this segment in an earlier session, even after it was
    /// loaded again. Do without it.
    Avoid(Resource),
    /// The viewer points at this moment of the timeline to see a picture of it,
    /// or no longer does. Only the last one counts.
    Preview(Option<Time>),
    /// What may be chosen changed. Without this everything may.
    Prefer(Preferences),
    /// The viewer chose one of the announced qualities, or leaves the choice to
    /// the engine again.
    Select {
        /// The track that it is about.
        track: Track,
        /// Position in its announced qualities.
        quality: Option<usize>,
    },
    /// The viewer chose subtitles, or none.
    Subtitle {
        /// Position in the announced ones.
        track: Option<usize>,
        /// Show them this much later than the picture.
        delay: Time,
    },
    /// Choose a second subtitle track on the same timeline.
    SecondSubtitle {
        /// Position in the announced ones.
        track: Option<usize>,
        /// Show this language this much later than the picture.
        delay: Time,
    },
    /// The answer to [`Command::Inspect`], one for each format in its order.
    Inspected(&'a [bool]),
    /// Something that the engine reads arrived.
    Body {
        /// The request it answers.
        id: RequestId,
        /// All of it.
        body: &'a [u8],
        /// Where it finally came from, after any redirects.
        address: &'a str,
    },
    /// The host has a complete download and keeps it.
    Stored {
        /// The request it answers.
        id: RequestId,
        /// Size of the body.
        bytes: u32,
        /// From the request to the last byte.
        took: Took,
        /// When the media of a segment starts, on its own clock. If that is unknown,
        /// the clock of an HLS segment counts from its start.
        start: Option<Time>,
    },
    /// The beginning of a segment arrived. Only a host that can show media while
    /// it arrives sends this, at most once for each download. The engine can
    /// then hand the segment to the output before [`Event::Stored`].
    Started {
        /// The request it belongs to.
        id: RequestId,
        /// When its media starts, on its own clock. If that is still unknown, HLS waits
        /// for all of it.
        start: Option<Time>,
    },
    /// All of a segment is here, but its pictures need headers from an earlier one that
    /// the host never had. The engine asks for one as the setup of this segment. When that
    /// is here, answer for the segment with [`Event::Stored`], or say this again if it was
    /// of no use. The engine cancels a segment that nothing helps.
    Headless {
        /// The request that the segment answers.
        id: RequestId,
    },
    /// A segment is still on its way. Report this a few times a second, so that
    /// the engine can give up on one that would arrive too late.
    Progress {
        /// The request it belongs to.
        id: RequestId,
        /// What has arrived.
        bytes: u32,
        /// Size of the whole body, if the server says so.
        total: Option<u32>,
        /// Since the request.
        took: Took,
    },
    /// A download failed.
    Failed {
        /// The request it answers.
        id: RequestId,
        /// What went wrong.
        failure: Failure,
    },
    /// The position the output has reached.
    Position(Time),
    /// The output has nothing to show at its position. Some outputs stop a little
    /// before the end of what they hold.
    Starved {
        /// Where it could go on, if it holds media from later.
        next: Option<Time>,
    },
    /// The time that [`super::Engine::deadline`] gave has come.
    Tick,
}

/// Something the host must do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Download this and report the result once.
    Fetch {
        /// Names the download from now on.
        id: RequestId,
        /// The complete address and the bytes to ask for. A setup can be in the
        /// address itself, see [`crate::adaptive::smooth::embedded`], and a
        /// segment can be of a kind that
        /// [`crate::adaptive::smooth::is_fragment`] tells.
        from: Resource,
        /// Who reads it.
        purpose: Purpose,
        /// Report [`Failure::Timeout`] if the server sends nothing for this long.
        /// Without one, wait as long as the application allows.
        patience: Option<Duration>,
        /// Ask the server itself. What came before made no sense, and a cache can
        /// have kept it.
        fresh: bool,
    },
    /// Abandon a download, or drop its body. Report nothing more about it.
    Cancel(RequestId),
    /// Find out which of these MIME types the device decodes.
    Inspect(Vec<String>),
    /// What may follow, before any media. Some outputs set up a decoder for all
    /// of it at once.
    Announce {
        /// Qualities of the picture, the cheapest first. Empty without one.
        video: Vec<Quality>,
        /// Languages and qualities of the sound, in the order of the source.
        audio: Vec<Quality>,
    },
    /// What the service says about the whole stream, before anything can play. The
    /// address of a file is complete, but only an application may want to load it.
    SessionData(Vec<SessionData>),
    /// The media will need a licence for this, a `pssh` box. Whoever asks for it now
    /// has it sooner. The media says so itself later. Comes only with
    /// [`Preferences::licences`].
    Licence(Vec<u8>),
    /// All subtitles that a viewer can choose. A live stream can add more at the
    /// end and says so again.
    Subtitles(Vec<Subtitle>),
    /// The chosen subtitles for a stretch of the timeline. Show no others there,
    /// because the next stretch can repeat a cue. Keep the newest
    /// [`STRETCHES`] of the same choice.
    Cues {
        /// Whether these are for the second language.
        second: bool,
        /// Where the stretch starts.
        from: Time,
        /// Where it ends.
        until: Time,
        /// None if they could not be loaded. Playback goes on without them.
        cues: Option<Vec<Cue>>,
    },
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
    /// Let go of the media before this position. The viewer is well past it, and
    /// memory is scarce. With a limit for [memory](Preferences::memory), it is only
    /// some seconds away. So keep the picture from which decoding gets there.
    Release(Time),
    /// Hand media to the output. After [`Event::Started`] it can still be on its
    /// way. If that download then fails or is cancelled, what the output took of
    /// it does not count, and the same time is filled again.
    Append {
        /// The track it belongs to.
        track: Track,
        /// The setup that decodes it, unless the media contains one.
        setup: Option<RequestId>,
        /// The media. The host may drop it afterwards.
        media: RequestId,
        /// Media with another number was recorded apart, like an ad in a film.
        /// Nothing that a decoder knows carries over, even if the clock does.
        recording: u64,
        /// Add this to every media time.
        shift: Time,
        /// The output already has what comes before this. The media can repeat
        /// some of it.
        from: Time,
        /// Where all of it lies on the timeline.
        span: (Time, Time),
    },
    /// Show this position next.
    Flush {
        /// The position.
        to: Time,
        /// Keep the media in this stretch of the timeline, which the engine does
        /// not send again. Empty the output of all other.
        keep: Option<(Time, Time)>,
    },
    /// Empty the output of one track. Its media comes again in the quality or the
    /// language that the viewer chose. The other track stays as it is.
    Replace {
        /// The track.
        track: Track,
        /// Where its media starts, which is the position.
        from: Time,
    },
    /// Go on from this position with the media that the output has. There is
    /// nothing to show before it.
    Skip(Time),
    /// Let the playback clock run.
    Run,
    /// Hold the playback clock.
    Hold,
    /// This track has no more media.
    End(Track),
    /// The date at position zero, as the time since 1970, if the media around the
    /// playhead was recorded in one go since then. None if nobody knows.
    Date(Option<Time>),
    /// The service marks a stretch of the timeline, such as an ad. It replaces an
    /// earlier one with the same name. After [`Command::Flush`] all that matter
    /// come again.
    Range {
        /// Where it starts. Its own start is a date.
        start: Time,
        /// What the service says about it.
        range: DateRange,
    },
    /// The manifest announces something at a moment of the timeline, such as an ad.
    /// It can be long before that moment. It replaces an earlier one with the same
    /// scheme, value and number at the same time. After [`Command::Flush`] all that
    /// matter come again.
    Message(Message),
    /// The answer to [`Event::Preview`]. None if there is no picture.
    Preview(Option<Picture>),
    /// Tell the application.
    Status(Status),
    /// The session is over. Nothing follows.
    Fail(Error),
}
