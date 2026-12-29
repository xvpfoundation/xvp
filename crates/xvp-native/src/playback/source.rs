//! What a stream and a film have in common.
//!
//! A source is a small engine of its own. It is told what happened and answers with
//! what it wants, in the terms of [`xvp_core::engine`], except that its media comes
//! unpacked and in decoding order. The player carries that out: it keeps the media on
//! the shelves, moves the clock and passes downloads on to the platform.

use super::{
    Cause, Fetch, Format, Kind, Lane, News, Packet,
    interface::{Response, Status},
};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use xvp_core::{
    captions::Cue,
    engine::{Error, Preferences},
    file::Track,
    time::Time,
};

/// Something that supplies the shelves with media.
///
/// After every input the player carries out what is in the [`Outbox`], in order, and
/// then asks for the deadline. The first input starts the source, so say before
/// [`Input::Tick`] where to begin and whether to play.
pub(super) trait Feed {
    /// Account for one event. `now` is any clock that never goes backwards. Nothing
    /// happens for a download that the source does not know or has given up.
    fn handle(&mut self, input: Input<'_>, now: Duration, out: &mut Outbox);

    /// When to send [`Input::Tick`], if nothing else happens before.
    fn deadline(&self) -> Option<Duration>;

    /// Bits per second that the network carried lately, or 0.
    fn speed(&self) -> f64;
}

/// A stretch that a shelf can show again, from a key picture on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Held {
    /// The shelf.
    pub lane: Lane,
    /// Where it starts on the timeline.
    pub from: Time,
    /// Where it ends.
    pub until: Time,
}

/// What a source is told.
#[derive(Clone, Debug)]
pub(super) enum Input<'a> {
    /// The viewer wants to play. After the end, that is from the beginning.
    Play,
    /// The viewer wants to pause.
    Pause,
    /// The viewer wants to be somewhere else. Before anything is known, this is where
    /// to start.
    Seek {
        /// The new position.
        to: Time,
        /// What the shelves hold, in any order. Without it all is loaded anew.
        held: &'a [Held],
    },
    /// The position of the clock. Not between [`Act::Flush`] and the moment when the
    /// clock is where that sent it.
    Position(Time),
    /// The outputs have nothing to show at the position.
    Starved {
        /// Where they could go on, if a shelf holds media from later.
        next: Option<Time>,
    },
    /// How fast the viewer wants to play.
    Rate(f64),
    /// Hold the clock when less than this remains.
    Reserve(Time),
    /// The viewer chose one of the offered qualities or tracks, or leaves the choice to
    /// the source again.
    Select {
        /// The output that it is about.
        lane: Lane,
        /// Position in the offer.
        choice: Option<usize>,
    },
    /// The viewer chose subtitles, or none.
    Subtitle {
        /// Position in the offer.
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
    /// The viewer points at this moment of the timeline to see a picture of it, or no
    /// longer does. Only the last one counts.
    Preview(Option<Time>),
    /// Somebody wants exactly the picture at this moment, with one answer.
    Thumbnail(Time),
    /// What the application, the screen and the device allow has changed.
    Prefer(Preferences),
    /// The answer to [`Act::Inspect`], one for each format in its order.
    Inspected(&'a [bool]),
    /// A server answered.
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
    /// The deadline has come.
    Tick,
}

/// Something that a source wants. It means what the command of the same name of
/// [`xvp_core::engine`] means.
#[derive(Debug, PartialEq)]
pub(super) enum Act {
    /// Download this and tell what comes of it.
    Fetch(Fetch),
    /// Give a download up and tell nothing more about it.
    Cancel(u32),
    /// Find out which of these MIME types the device decodes.
    Inspect(Vec<String>),
    /// Put this on a shelf. What ends at or before the place from which the source loads
    /// is there for the decoder only and has [`Packet::shown`] unset, except for the last
    /// picture before the end of everything.
    Append {
        /// The shelf.
        lane: Lane,
        /// The download or stretch that it is a part of. Media of one number goes on
        /// where the last of it ended.
        media: u32,
        /// In decoding order.
        packets: Vec<Packet>,
    },
    /// Whether more of a download is on its way to a shelf. Until it is whole, it can fill
    /// what is missing in front of other media.
    Grows {
        /// The shelf.
        lane: Lane,
        /// The number that comes with it.
        media: u32,
        /// False once it is whole. Not needed if it is forgotten.
        more: bool,
    },
    /// What was given of this download does not count. The same time is filled again.
    Forget {
        /// The shelf.
        lane: Lane,
        /// The number that came with it.
        media: u32,
    },
    /// Show this position next. See [`super::shelf::Shelf::keep`] and
    /// [`super::shelf::Shelf::rewind`].
    Flush {
        /// The position.
        to: Time,
        /// Keep the media in this stretch, which does not come again. All other goes.
        keep: Option<(Time, Time)>,
    },
    /// Empty one output and its shelf. Its media comes again, in what the viewer chose.
    /// The other one stays as it is.
    Replace {
        /// The output.
        lane: Lane,
        /// Where its media goes on, which is the position.
        from: Time,
    },
    /// Move the clock to this position and go on with the media that is here. There is
    /// nothing to show before it. See [`super::shelf::Shelf::skip`].
    Skip(Time),
    /// Let go of the media before this position.
    Release(Time),
    /// Let the clock run.
    Run,
    /// Hold the clock.
    Hold,
    /// This output gets no more media, unless a [`Act::Flush`] or a [`Act::Replace`]
    /// follows.
    End(Lane),
    /// The chosen subtitles for a stretch of the timeline. They replace all that touch
    /// it, and nothing else is to be shown there.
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
    /// Tell the application. Everything but [`News::Cues`], which the player makes from
    /// [`Act::Cues`].
    Tell(News),
    /// The address has a source of the other kind. The player opens it as that, and
    /// nothing follows from here.
    Is(Kind),
    /// The source does not understand the file, but the reader of somebody else may, or the
    /// other way round. Nothing follows from here.
    Pass,
    /// The source cannot go on. The session decides whether to open it again.
    Fail(Error),
}

/// Everything that the sources of one player want, in order. There is one for all of
/// them, because no number may come twice in the life of a player.
#[derive(Debug, Default)]
pub(super) struct Outbox {
    acts: VecDeque<Act>,
    downloads: u32,
    formats: u32,
}

impl Outbox {
    /// The next thing to do.
    pub fn next(&mut self) -> Option<Act> {
        self.acts.pop_front()
    }

    /// Add something to do.
    pub fn push(&mut self, act: Act) {
        self.acts.push_back(act);
    }

    /// Tell the application what to show in the controls.
    pub fn status(&mut self, status: Status) {
        self.push(Act::Tell(News::Status(status)));
    }

    /// A number for a download that has none like it.
    pub fn number(&mut self) -> u32 {
        self.downloads += 1;
        self.downloads
    }

    /// A format with a number of its own.
    pub fn format(&mut self, track: Track) -> Arc<Format> {
        self.formats += 1;
        let number = self.formats;
        Arc::new(Format { number, track })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_source_wants_comes_in_order_and_no_number_comes_twice() {
        let mut out = Outbox::default();
        assert_eq!((out.number(), out.number()), (1, 2));
        out.push(Act::Cancel(2));
        out.status(Status::Playing);
        assert_eq!(out.next(), Some(Act::Cancel(2)));
        let playing = News::Status(Status::Playing);
        assert_eq!(out.next(), Some(Act::Tell(playing)));
        assert_eq!(out.next(), None);
    }
}
