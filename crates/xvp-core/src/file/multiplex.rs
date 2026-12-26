//! Files that mix their streams in small packets, as broadcasts and discs have them.
//!
//! [`transport`] and [`program`] know the two kinds of such files. Each walks through the
//! packets and hands out the pieces of every stream. From there on both are the same, and
//! that is what is here:
//!
//! - [`pes`] reads the headers in the streams, and [`timeline`] puts their times in a row.
//! - [`pictures`] and [`sound`] make packets for a decoder. These need not begin where a
//!   packet of the file does, so they look at the bytes themselves: [`scan`] finds the units
//!   of a stream of pictures, and [`spans`] remembers where everything lies in the file.
//!   [`mpeg`], [`dts`] and [`plain`] know what no other reader has.
//! - [`signs`] takes out the subtitles that are pictures, as they are.
//! - [`times`] works out when a picture is shown that does not say so, with the help of
//!   [`order`], and [`gate`] leaves out the ones that a decoder cannot show after a seek.
//! - [`open`] finds out what a file holds, [`hunt`] finds a moment in it, and [`cursor`]
//!   reads a track from there.
//!
//! Such a file has no header and no index. What it holds stands in its first packets, and
//! how long it is in the last ones. To find a moment one has to look at the times of a few
//! places.

pub mod cursor;
mod dts;
mod gate;
mod hunt;
mod mpeg;
pub mod open;
mod order;
pub mod pes;
pub mod pictures;
pub mod plain;
mod scan;
pub mod signs;
pub mod sound;
mod spans;
#[cfg(test)]
pub mod tests;
pub mod timeline;
mod times;

use super::window::{Need, Window};
use super::{Packing, Part, Track, program, transport};
use pes::Stamp;
use pictures::{Coding, Pictures};
use signs::Signs;
use sound::{Shape, Sound};
use std::sync::Arc;
use timeline::Stated;

/// Ticks in a second, on the clock of all such files.
pub const SCALE: u32 = 90_000;

/// Bytes of a stream that lie in one place in the file.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    /// The number of the stream in its file.
    pub stream: usize,
    /// Where they lie in the file.
    pub at: u64,
    pub data: &'a [u8],
    /// The times in the header in front of them, if there is one.
    pub stamp: Option<Stamp>,
    /// How many bytes follow that header, if it says so.
    pub rest: Option<usize>,
    /// See [`Span::packet`](spans::Span::packet) and the field behind it.
    pub packet: Option<u64>,
    pub run: Option<u32>,
    /// Whether something in front of them is missing.
    pub torn: bool,
}

/// What a step through a file comes to.
#[derive(Clone, Copy, Debug)]
pub enum Found<'a> {
    Piece(Piece<'a>),
    /// Nothing that matters here.
    Nothing,
    /// The file ends.
    End,
}

/// How to read a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Pictures(Coding),
    Sound(sound::Kind),
    Signs(signs::Kind),
}

/// A stream, as far as it is known before its first packet.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub track: Track,
    /// None if nobody here can read it.
    pub form: Option<Form>,
}

/// Goes through the packets of a file, step by step.
#[derive(Clone, Debug)]
pub enum Walk {
    Transport(transport::Walk),
    Program(program::Walk),
}

impl Walk {
    /// Go on at another place in the file.
    fn jump(&mut self, at: u64) {
        match self {
            Self::Transport(walk) => walk.jump(at),
            Self::Program(walk) => walk.jump(at),
        }
    }

    /// Where a hole begins, if it is in one. Somebody left room there, or what belongs there
    /// never came.
    fn hole(&self) -> Option<u64> {
        match self {
            Self::Transport(walk) => walk.hole(),
            Self::Program(walk) => walk.hole(),
        }
    }

    /// How far it got.
    fn at(&self) -> u64 {
        match self {
            Self::Transport(walk) => walk.at(),
            Self::Program(walk) => walk.at(),
        }
    }

    fn next<'a>(&mut self, window: &'a Window) -> Result<Found<'a>, Need> {
        match self {
            Self::Transport(walk) => walk.next(window),
            Self::Program(walk) => walk.next(window),
        }
    }

    /// Settle on the streams that count, if they are known. `hurry` says not to wait for
    /// others.
    fn settle(&mut self, hurry: bool) -> bool {
        match self {
            Self::Transport(walk) => walk.settle(hurry),
            Self::Program(walk) => walk.settle(hurry),
        }
    }

    fn streams(&self) -> Vec<Stream> {
        match self {
            Self::Transport(walk) => walk.streams().cloned().collect(),
            Self::Program(walk) => walk.streams().cloned().collect(),
        }
    }

    fn is_scrambled(&self) -> bool {
        match self {
            Self::Transport(walk) => walk.is_scrambled(),
            Self::Program(walk) => walk.is_scrambled(),
        }
    }

    /// How a stream is stored.
    fn packing(&self, form: Option<Form>) -> Packing {
        match (self, form) {
            (Self::Transport(walk), Some(Form::Pictures(_))) => {
                Packing::Transport(u8::try_from(walk.step()).unwrap_or(0))
            }
            (_, Some(Form::Sound(sound::Kind::Latm))) => Packing::Latm,
            _ => Packing::Plain,
        }
    }
}

/// What a decoder gets at once: a picture or a frame of sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// Where its bytes lie.
    pub parts: Vec<Part>,
    /// When it is shown or heard, in ticks.
    pub time: i64,
    pub duration: u64,
    /// When it is decoded.
    pub decode: i64,
    /// From when on everything is right, if a decoder starts with it.
    pub ready: i64,
    /// Whether a decoder can start with it.
    pub key: bool,
    /// Whether some that are shown before it can follow it and need what came before it.
    pub open: bool,
    /// Whether it is one of those, if that is known.
    pub needs: bool,
    /// What a decoder of sound has to know before it, if that is not what the track says.
    pub shape: Option<Arc<Shape>>,
}

/// Makes the packets of one stream from its pieces.
enum Lane {
    Pictures(Coding, Box<Pictures>),
    Sound(sound::Kind, Box<Sound>),
    Signs(Box<Signs>),
}

impl Lane {
    fn new(form: Form) -> Self {
        match form {
            Form::Pictures(coding) => Self::Pictures(coding, Box::new(Pictures::new(coding))),
            Form::Sound(kind) => Self::Sound(kind, Box::new(Sound::new(kind))),
            Form::Signs(kind) => Self::Signs(Box::new(Signs::new(kind))),
        }
    }

    fn push(&mut self, piece: &Piece<'_>, stated: Option<Stated>) {
        match self {
            Self::Pictures(_, pictures) => pictures.push(piece, stated),
            Self::Sound(_, sound) => sound.push(piece, stated),
            Self::Signs(signs) => signs.push(piece, stated),
        }
    }

    /// Another one for the same stream, which knows its headers.
    fn again(&self, track: &Track) -> Self {
        match self {
            Self::Pictures(coding, _) => {
                let mut pictures = Pictures::new(*coding);
                pictures.learn(&track.config);
                Self::Pictures(*coding, Box::new(pictures))
            }
            Self::Sound(kind, known) => {
                let mut sound = Sound::new(*kind);
                sound.learn(known);
                Self::Sound(*kind, Box::new(sound))
            }
            Self::Signs(signs) => Self::Signs(Box::new(signs.again())),
        }
    }

    /// Nothing follows.
    fn finish(&mut self) {
        match self {
            Self::Pictures(_, pictures) => pictures.finish(),
            Self::Sound(_, sound) => sound.finish(),
            Self::Signs(signs) => signs.finish(),
        }
    }

    /// The place in the file where the next packet begins, or can begin.
    fn since(&self) -> Option<u64> {
        match self {
            Self::Pictures(_, pictures) => pictures.since(),
            Self::Sound(_, sound) => sound.since(),
            Self::Signs(signs) => signs.since(),
        }
    }

    /// The next packet in decoding order.
    fn pop(&mut self) -> Option<Packet> {
        match self {
            Self::Pictures(_, pictures) => pictures.pop(),
            Self::Sound(_, sound) => sound.pop(),
            Self::Signs(signs) => signs.pop(),
        }
    }
}
