//! Who makes the pictures.

use super::{
    easel::{Easel, Sheet},
    eye::{self, Eye, Frame},
};
use crate::{
    host::{Host, Placeholder},
    ndk::Window,
    window::Seat,
    wire,
    worker::Tray,
};
use std::time::Duration;
use xvp_core::file::Track;
use xvp_native::{
    playback::{Format, Packet},
    render::{Decoder, Fault, Instant, Join, Made, Picture},
};

/// One of them that somebody has opened, on the way to the thread that uses it.
pub enum Opened {
    /// A decoder of the device.
    Device(eye::Opened),
    /// This library, and the window that it paints on.
    Own(Easel, Option<Seat>),
}

/// See the [module](self).
pub enum Maker {
    /// A decoder of the device.
    Device(Eye),
    /// This library.
    Own(Easel),
}

/// A decoded picture.
pub enum Shot {
    /// It is still in the memory of the device.
    Device(Frame),
    /// Somebody has to paint it.
    Own(Sheet),
}

impl Maker {
    /// Use what somebody has opened on this thread.
    pub fn new(opened: Opened, tray: Tray, host: &Host) -> Self {
        match opened {
            Opened::Device(opened) => Self::Device(Eye::new(opened, tray)),
            Opened::Own(mut easel, seat) => {
                if let Some(seat) = seat {
                    easel.sit(seat, host);
                }
                Self::Own(easel)
            }
        }
    }

    /// The window that it shows its pictures on.
    pub fn window(&self) -> Option<Window> {
        match self {
            Self::Device(eye) => eye.window(),
            Self::Own(easel) => easel.window(),
        }
    }

    /// Whether it needs nothing from the device to go to another window.
    pub fn is_own(&self) -> bool {
        matches!(self, Self::Own(_))
    }

    /// Show the pictures on this window from now on.
    pub fn sit(&mut self, seat: Seat, host: &Host) {
        match self {
            Self::Device(eye) => eye.sit(seat),
            Self::Own(easel) => easel.sit(seat, host),
        }
    }

    /// Let go of the window. `placeholder` makes something to show the pictures on instead.
    /// If the decoder cannot do that, another one has to be opened.
    pub fn stand(&mut self, can_move: bool, placeholder: impl FnOnce() -> Option<Placeholder>) {
        match self {
            Self::Device(eye) => eye.stand(can_move, placeholder),
            Self::Own(easel) => easel.stand(),
        }
    }

    /// It has to be done with so many pictures a second.
    pub fn hurry(&self, rate: f32) {
        // This library is as fast as it can be.
        if let Self::Device(eye) = self {
            eye.hurry(rate);
        }
    }

    /// How the last picture looked that the display got.
    pub fn shown(&self) -> Option<wire::Shape> {
        match self {
            Self::Device(eye) => eye.shown(),
            Self::Own(easel) => easel.shown(),
        }
    }

    /// Whether the display has the pictures that the renderer has given away after so many
    /// orders. If not, the bell rings once it has them.
    pub fn has_landed(&self, landed: u32) -> bool {
        match self {
            Self::Device(_) => true,
            Self::Own(easel) => easel.is_painted(landed),
        }
    }

    /// How many pictures did not get to the display in time although the renderer has given
    /// them away, since the last question.
    pub fn skipped(&self) -> u64 {
        match self {
            // Only the display knows.
            Self::Device(_) => 0,
            Self::Own(easel) => easel.skipped(),
        }
    }

    /// What it decodes.
    pub fn track(&self) -> &Track {
        match self {
            Self::Device(eye) => eye.track(),
            Self::Own(easel) => easel.track(),
        }
    }
}

impl Decoder for Maker {
    type Output = Shot;

    fn join(&self, last: &Format, next: &Packet) -> Join {
        match self {
            Self::Device(eye) => eye.join(last, next),
            Self::Own(easel) => easel.join(last, next),
        }
    }

    fn has_room(&mut self) -> Result<bool, Fault> {
        match self {
            Self::Device(eye) => eye.has_room(),
            Self::Own(easel) => easel.has_room(),
        }
    }

    fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault> {
        match self {
            Self::Device(eye) => eye.feed(packet, key),
            Self::Own(easel) => easel.feed(packet, key),
        }
    }

    fn drain(&mut self) -> Result<(), Fault> {
        match self {
            Self::Device(eye) => eye.drain(),
            Self::Own(easel) => easel.drain(),
        }
    }

    fn flush(&mut self) -> Result<(), Fault> {
        match self {
            Self::Device(eye) => eye.flush(),
            Self::Own(easel) => easel.flush(),
        }
    }

    fn next(&mut self) -> Result<Option<Made<Shot>>, Fault> {
        fn shot<T>(made: Made<T>, wrap: impl FnOnce(T) -> Shot) -> Made<Shot> {
            match made {
                Made::Output(key, picture) => Made::Output(key, wrap(picture)),
                Made::End => Made::End,
            }
        }
        Ok(match self {
            Self::Device(eye) => eye.next()?.map(|made| shot(made, Shot::Device)),
            Self::Own(easel) => easel.next()?.map(|made| shot(made, Shot::Own)),
        })
    }

    fn interval(&self) -> Option<Duration> {
        match self {
            Self::Device(eye) => eye.interval(),
            Self::Own(easel) => easel.interval(),
        }
    }
}

impl Picture for Shot {
    fn show(self, at: Instant) {
        match self {
            Self::Device(frame) => frame.show(at),
            Self::Own(sheet) => sheet.show(at),
        }
    }
}
