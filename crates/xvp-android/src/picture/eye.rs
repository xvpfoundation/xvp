//! A decoder for pictures, and where they go.

use crate::{
    host::Placeholder,
    log::{self, Level},
    machine::{Machine, Output},
    ndk::{self, Flags, Shape, Window},
    track::{Setup, unpacked},
    veil::{self, Veil},
    window::Seat,
    wire,
    worker::Tray,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use xvp_core::{display::Display, file::Track};
use xvp_native::{
    playback::{Format, Packet},
    render::{Decoder, Fault, Instant, Join, Made, Picture},
};

/// A decoder that somebody has opened, on the way to the thread that uses it.
pub struct Opened {
    /// The decoder.
    pub machine: Machine,
    /// The window that it shows its pictures on.
    pub seat: Option<Seat>,
    /// Where they go while there is none.
    pub placeholder: Option<Placeholder>,
    /// What it was opened for.
    pub format: Arc<Format>,
    /// The largest pictures that it takes, if their size can change.
    pub room: Option<(u32, u32)>,
    /// The version of Android, by the number of its API.
    pub level: i32,
}

/// What the frames share with their decoder. All of them stay on one thread.
struct Stand {
    /// None once it is closed.
    opened: RefCell<Option<Opened>>,
    /// Counts how often it had to forget everything.
    turn: Cell<u32>,
    /// How the last picture looked that the display got.
    shown: Cell<Option<wire::Shape>>,
}

/// See the [module](self).
pub struct Eye {
    stand: Rc<Stand>,
    /// What the last packet belongs to.
    format: Arc<Format>,
    /// How the pictures look that come next.
    shape: Option<Shape>,
    /// Something went wrong that the renderer does not know yet.
    fault: Option<Fault>,
    /// None if the decoder is not told which pictures nobody sees.
    veil: Option<Veil>,
    /// Closes it.
    tray: Tray,
}

/// A decoded picture. The decoder has few of them, and gets this one back when it is
/// dropped.
pub struct Frame {
    stand: Rc<Stand>,
    /// The number of its buffer, and the turn in which that was valid.
    index: usize,
    turn: u32,
    shape: Option<wire::Shape>,
    is_over: bool,
}

impl Eye {
    /// Use a decoder on this thread.
    pub fn new(opened: Opened, tray: Tray) -> Self {
        let is_told = veil::is_trusted(opened.machine.name(), opened.level);
        Self {
            veil: is_told.then(Veil::default),
            format: opened.format.clone(),
            stand: Rc::new(Stand {
                opened: RefCell::new(Some(opened)),
                turn: Cell::new(0),
                shown: Cell::new(None),
            }),
            shape: None,
            fault: None,
            tray,
        }
    }

    fn with<T>(&self, run: impl FnOnce(&mut Opened) -> Result<T, Fault>) -> Result<T, Fault> {
        run(self
            .stand
            .opened
            .borrow_mut()
            .as_mut()
            .ok_or(Fault::Broken)?)
    }

    /// The window that it shows its pictures on.
    pub fn window(&self) -> Option<Window> {
        let opened = self.stand.opened.borrow();
        let seat = opened.as_ref()?.seat.as_ref();
        seat.map(|seat| seat.window().clone())
    }

    /// Show the pictures on this window from now on.
    pub fn sit(&mut self, seat: Seat) {
        let moved = self.with(|opened| {
            opened.machine.move_to(seat.window())?;
            // The one before is free from here on.
            opened.seat = Some(seat);
            Ok(())
        });
        self.settle(moved);
    }

    /// Let go of the window. `placeholder` makes something to show the pictures on instead.
    /// If the decoder cannot do that, another one has to be opened.
    pub fn stand(&mut self, can_move: bool, placeholder: impl FnOnce() -> Option<Placeholder>) {
        let moved = self.with(|opened| {
            if !can_move {
                return Err(Fault::Busy);
            }
            if opened.placeholder.is_none() {
                opened.placeholder = placeholder();
            }
            let placeholder = opened.placeholder.as_ref().ok_or(Fault::Busy)?;
            opened.machine.move_to(placeholder.window())?;
            opened.seat = None;
            Ok(())
        });
        self.settle(moved);
    }

    /// If it did not work, tell the renderer the next time that it asks. The window from
    /// before has to be free in any case, because somebody waits for that. The same decoder
    /// can work with another window, and nothing is wrong with what it has decoded.
    fn settle(&mut self, moved: Result<(), Fault>) {
        if moved.is_err() {
            self.close();
            self.fault.get_or_insert(Fault::Busy);
        }
    }

    /// It has lost a picture, because it was told that nobody sees the ones before. The same
    /// decoder does it without being told, so it is not broken.
    fn lost(&self) -> Fault {
        let told = self.with(|opened| {
            let name = opened.machine.name();
            log::write(
                Level::Warning,
                format!("{name} lost a picture, and has to show every one from now on"),
            );
            veil::distrust(name);
            Ok(())
        });
        told.err().unwrap_or(Fault::Busy)
    }

    fn check(&mut self) -> Result<(), Fault> {
        self.fault.take().map_or(Ok(()), Err)
    }

    /// It has to be done with so many pictures a second.
    pub fn hurry(&self, rate: f32) {
        // A decoder that is closed has no hurry.
        let _ = self.with(|opened| {
            opened.machine.hurry(rate);
            Ok(())
        });
    }

    /// How the last picture looked that the display got.
    pub fn shown(&self) -> Option<wire::Shape> {
        self.stand.shown.get()
    }

    /// What it decodes.
    pub fn track(&self) -> &Track {
        &self.format.track
    }

    /// Give everything back, on another thread. The window is free after that.
    fn close(&self) {
        if let Some(opened) = self.stand.opened.take() {
            self.tray.put(move || opened.close());
        }
    }
}

impl Opened {
    fn close(self) {
        let Self {
            machine,
            seat,
            placeholder,
            ..
        } = self;
        // In this order, since the decoder uses the others until it is gone.
        drop(machine);
        drop(seat);
        drop(placeholder);
    }

    /// How a packet goes together with what the decoder got last, if both have the same
    /// codec.
    fn join(&self, last: &Track, packet: &Packet) -> Join {
        let next = &packet.format.track;
        let is_same = |a: &Track, b: &Track| {
            let size = |track: &Track| (track.width, track.height, track.aspect);
            let shape = |track: &Track| (size(track), track.orientation());
            shape(a) == shape(b) && a.config == b.config && a.records == b.records
        };
        // What the pictures say themselves counts as well.
        let bytes = packet.data.bytes().filter(|_| packet.key);
        let bytes = bytes.and_then(|bytes| unpacked(next, bytes));
        let setup = self.machine.setup();
        let is_new = bytes.is_some_and(|bytes| setup.is_outdated(&bytes));
        if is_same(last, next) && !is_new {
            return Join::On;
        }
        // The decoder has to know these from the start.
        let start = |track: &Track| (track.color, track.orientation(), track.packing.clone());
        let Some((width, height)) = self.room.filter(|_| start(last) == start(next)) else {
            return Join::Other;
        };
        if next.width <= width && next.height <= height {
            Join::On
        } else {
            Join::Other
        }
    }
}

impl Decoder for Eye {
    type Output = Frame;

    fn join(&self, last: &Format, next: &Packet) -> Join {
        let track = &next.format.track;
        let codec = |track: &Track| (track.codec, track.dolby);
        if codec(&last.track) != codec(track) {
            return Join::Other;
        }
        let join = self.with(|opened| Ok(opened.join(&last.track, next)));
        join.unwrap_or(Join::Other)
    }

    fn has_room(&mut self) -> Result<bool, Fault> {
        self.check()?;
        let has_room = self.with(|opened| opened.machine.has_room())?;
        if let Some(veil) = &mut self.veil {
            veil.offer(has_room);
        }
        Ok(has_room)
    }

    fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault> {
        let bytes = packet.data.bytes().ok_or(Fault::Broken)?;
        let bytes = unpacked(&packet.format.track, bytes).ok_or(Fault::Broken)?;
        let is_new = self.format.track != packet.format.track;
        let mut flags = if packet.key {
            Flags::KEY
        } else {
            Flags::default()
        };
        if let Some(veil) = &mut self.veil
            && veil.feed(key, packet.shown)
        {
            flags = flags | Flags::HIDDEN;
        }
        let fed = self.with(|opened| {
            let machine = &mut opened.machine;
            if is_new || (packet.key && machine.setup().is_outdated(&bytes)) {
                let setup = Setup::new(&packet.format.track, &bytes, opened.level);
                machine.follow(setup.ok_or(Fault::Broken)?);
            }
            machine.feed(&bytes, key, flags)
        });
        self.format = packet.format.clone();
        fed
    }

    fn drain(&mut self) -> Result<(), Fault> {
        self.with(|opened| opened.machine.drain())
    }

    fn flush(&mut self) -> Result<(), Fault> {
        self.check()?;
        self.stand.turn.update(|turn| turn + 1);
        if let Some(veil) = &mut self.veil {
            veil.forget();
        }
        self.with(|opened| opened.machine.flush())
    }

    fn next(&mut self) -> Result<Option<Made<Frame>>, Fault> {
        self.check()?;
        loop {
            let output = self.with(|opened| opened.machine.next())?;
            let (index, info) = match output {
                Some(Output::Buffer(index, info)) => (index, info),
                Some(Output::End) => {
                    let owes = self.veil.as_ref().is_some_and(Veil::owes);
                    return if owes {
                        Err(self.lost())
                    } else {
                        Ok(Some(Made::End))
                    };
                }
                Some(Output::Shape(shape)) => {
                    self.shape = Some(shape);
                    continue;
                }
                None => {
                    let veil = self.veil.as_mut();
                    let is_stuck = veil.is_some_and(|veil| veil.is_stuck(ndk::now()));
                    return if is_stuck { Err(self.lost()) } else { Ok(None) };
                }
            };
            if self.veil.as_mut().is_some_and(|veil| !veil.lift(info.time)) {
                return Err(self.lost());
            }
            let shape = self.shape.and_then(|shape| upright(shape, self.track()));
            let frame = Frame {
                stand: self.stand.clone(),
                index,
                turn: self.stand.turn.get(),
                shape,
                is_over: false,
            };
            return Ok(Some(Made::Output(info.time, frame)));
        }
    }

    fn interval(&self) -> Option<Duration> {
        let opened = self.stand.opened.borrow();
        opened.as_ref()?.machine.interval()
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        // What the display has stays there. No other picture of this decoder is worth
        // anything.
        self.close();
    }
}

impl Frame {
    /// Do the last thing with the buffer, if the decoder still knows it.
    fn finish(&mut self, run: impl FnOnce(&mut Machine, usize) -> Result<(), Fault>) {
        if std::mem::replace(&mut self.is_over, true) || self.turn != self.stand.turn.get() {
            return;
        }
        if let Some(opened) = &mut *self.stand.opened.borrow_mut() {
            // If that does not work, the decoder says so by itself.
            let _ = run(&mut opened.machine, self.index);
        }
    }
}

impl Picture for Frame {
    fn show(mut self, at: Instant) {
        self.stand.shown.set(self.shape.or(self.stand.shown.get()));
        self.finish(|machine, index| machine.show(index, at));
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        self.finish(Machine::release);
    }
}

/// How large the pictures are when they stand upright and every pixel is a square.
fn upright(shape: Shape, track: &Track) -> Option<wire::Shape> {
    let (width, height) = match shape.crop {
        Some([left, right, top, bottom]) => (right - left + 1, bottom - top + 1),
        None => (shape.width, shape.height),
    };
    let size = [width, height].map(|side| u32::try_from(side).ok());
    let [Some(width), Some(height)] = size else {
        return None;
    };
    let (x, y) = track.aspect;
    let [x, y] = [x, y].map(|side| i32::try_from(side).unwrap_or(1));
    let display = Display::new(width, height, f64::from(track.rotation), x, y)?;
    let (width, height) = display.surface();
    Some(wire::Shape { width, height })
}
