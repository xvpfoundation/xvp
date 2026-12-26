//! Decodes the pictures that a viewer sees while looking for a place in a film.
//!
//! The decoder has no window, so its pictures come as bytes. It stays open for the next
//! question, because a finger on a timeline asks many of them.

use crate::{
    bell::{Bell, lock},
    catalog,
    choice::{self, Choice},
    engine,
    jni::attached,
    log::{self, Level},
    machine::{Machine, Order, Output},
    ndk::{self, Flags, Info, Shape},
    sketch::{Colors, Layout, Picture},
    stage::Stage,
    track::{self, Setup, Value, unpacked},
    wire,
    worker::Tray,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};
use xvp_core::{display::Display, file::Track};
use xvp_native::{
    playback::{Format, Packet},
    render::Fault,
};

/// A decoder that says nothing for so long never will.
const PATIENCE: Duration = Duration::from_secs(2);
/// The processor decodes pictures with so many pixels fast enough. Then the decoder of the
/// chip is free for the film, and many devices have only one.
const LARGE: u64 = 1920 * 1088;
/// No codec has a time before this, and some decoders do not like those below zero.
const BEGIN: i64 = 1_000_000_000_000;

/// A small picture, as red, green, blue and an empty byte.
type Small = (wire::Shape, Vec<u8>);

/// See the [module](self).
pub struct Glance {
    tray: Tray,
    /// The last question. Nobody waits for the answer to an older one.
    newest: Arc<AtomicU32>,
    eye: Arc<Mutex<Option<Eye>>>,
}

/// A decoder without a window.
struct Eye {
    machine: Machine,
    bell: Arc<Bell>,
    format: Arc<Format>,
}

impl Glance {
    /// Nobody has asked for anything yet.
    pub fn new() -> Self {
        Self {
            tray: Tray::new(c"xvp.glance", attached),
            newest: Arc::default(),
            eye: Arc::default(),
        }
    }

    /// Decode these and make a small picture of the last one. No side of it has more pixels
    /// than `size`. The engine gets it for the question with this number.
    pub fn draw(
        &self,
        stage: &Arc<Stage>,
        item: u32,
        number: u32,
        size: u32,
        packets: Vec<Packet>,
    ) {
        self.newest.store(number, Ordering::Relaxed);
        let (stage, newest, eye) = (stage.clone(), self.newest.clone(), self.eye.clone());
        self.tray.put(move || {
            if newest.load(Ordering::Relaxed) == number && !stage.is_closed() {
                let picture = look(&stage, &mut lock(&eye), size, &packets);
                stage.tell(engine::Note::Drawn {
                    item,
                    number,
                    picture,
                });
            }
        });
    }

    /// Nobody looks for a place any more, so the decoder can go.
    pub fn rest(&self) {
        let eye = self.eye.clone();
        self.tray.put(move || drop(lock(&eye).take()));
    }

    /// Wait until the thread and the decoder are gone.
    pub fn finish(&self) {
        self.tray.finish();
        drop(lock(&self.eye).take());
    }
}

/// Find a decoder that makes a picture of this.
fn look(stage: &Arc<Stage>, eye: &mut Option<Eye>, size: u32, packets: &[Packet]) -> Option<Small> {
    if let Some(known) = eye.as_mut().filter(|eye| eye.takes(packets))
        && let Ok(picture) = known.look(size, packets)
    {
        return picture;
    }
    // The next one can be opened only once this one is gone.
    drop(eye.take());
    let device = catalog::wait()?;
    let track = &packets.first()?.format.track;
    let is_small = u64::from(track.width) * u64::from(track.height) <= LARGE;
    for choice in choice::choices(device, track, is_small) {
        let Choice::Device(decoder) = choice else {
            continue;
        };
        let opened = Eye::new(stage, decoder, device.level, packets);
        let looked = opened.and_then(|mut eye| Ok((eye.look(size, packets)?, eye)));
        if let Ok((picture, opened)) = looked {
            *eye = Some(opened);
            return picture;
        }
    }
    None
}

impl Eye {
    fn new(
        stage: &Arc<Stage>,
        decoder: &wire::device::Decoder,
        level: i32,
        packets: &[Packet],
    ) -> Result<Self, Fault> {
        /// Any order of the samples that the device can explain.
        const FLEXIBLE: i32 = 0x7f42_0888;
        /// Others go first.
        const LATER: i32 = 1;
        let first = packets.first().ok_or(Fault::Missing)?;
        let format = &first.format;
        let bytes = bytes(first)?;
        let mut setup = Setup::new(&format.track, &bytes, level).ok_or(Fault::Broken)?;
        for (name, value) in [(c"color-format", FLEXIBLE), (c"priority", LATER)] {
            setup.values.push((name, Value::Number(value)));
        }
        let largest = packets.iter().map(|packet| packet.data.size).max();
        // Some parameters go in front of the first one.
        let room = largest.unwrap_or(0) + (64 << 10);
        setup.at_least(c"max-input-size", u32::try_from(room).unwrap_or(0));
        let bell = Arc::new(Bell::default());
        let order = Order {
            name: &decoder.name,
            mime: choice::type_of(decoder, &format.track).ok_or(Fault::Broken)?,
            setup,
            window: None,
            level,
        };
        Ok(Self {
            machine: Machine::open(stage, &bell, order)?,
            bell,
            format: format.clone(),
        })
    }

    /// Whether these belong to what it decodes.
    fn takes(&self, packets: &[Packet]) -> bool {
        packets.first().is_some_and(|first| {
            let is_same = first.format.track == self.format.track;
            let is_new = |bytes: &[u8]| self.machine.setup().is_outdated(bytes);
            is_same && bytes(first).is_ok_and(|bytes| !is_new(&bytes))
        })
    }

    fn look(&mut self, size: u32, packets: &[Packet]) -> Result<Option<Small>, Fault> {
        let key = |packet: &Packet| BEGIN + (packet.present.as_seconds() * 1e6).round() as i64;
        let wanted = packets.last().map(key).ok_or(Fault::Missing)?;
        self.machine.flush()?;
        let mut packets = packets.iter();
        let mut is_drained = false;
        // How far it is from the wanted one, and where it is.
        let mut nearest: Option<(u64, usize, Info)> = None;
        let mut until = ndk::now() + PATIENCE;
        'look: loop {
            while let Some(output) = self.machine.next()? {
                until = ndk::now() + PATIENCE;
                match output {
                    Output::Shape(_) => (),
                    Output::End => break 'look,
                    Output::Buffer(index, info) => {
                        let distance = info.time.abs_diff(wanted);
                        let is_nearer = nearest.is_none_or(|(known, ..)| distance <= known);
                        let old = if is_nearer {
                            nearest.replace((distance, index, info)).map(|old| old.1)
                        } else {
                            Some(index)
                        };
                        if let Some(old) = old {
                            self.machine.release(old)?;
                        }
                        if distance == 0 {
                            break 'look;
                        }
                    }
                }
            }
            if self.machine.has_room()? && !is_drained {
                match packets.next() {
                    Some(packet) => {
                        let flags = if packet.key {
                            Flags::KEY
                        } else {
                            Flags::default()
                        };
                        self.machine.feed(&bytes(packet)?, key(packet), flags)?;
                    }
                    None => {
                        is_drained = true;
                        self.machine.drain()?;
                    }
                }
                continue;
            }
            let left = until.since(ndk::now());
            if left <= 0 {
                return Err(Fault::Broken);
            }
            let left = Duration::from_nanos(left.cast_unsigned());
            let pause = self.machine.interval().unwrap_or(left);
            self.bell.sleep(Some(pause.min(left)));
        }
        let Some((_, index, info)) = nearest else {
            return Err(Fault::Broken);
        };
        let format = self.machine.format(index).ok_or(Fault::Broken)?;
        let track = &self.format.track;
        let bytes = self.machine.bytes(index, info);
        let picture = bytes.and_then(|bytes| picture_of(bytes, &format, track));
        let small = picture.and_then(|picture| picture.shrink(size));
        self.machine.release(index)?;
        if small.is_none() {
            // Another decoder can write it in a way that somebody understands.
            let (name, format) = (self.machine.name(), format.describe());
            let line = format!("{name} writes pictures that nobody understands: {format}");
            log::write(Level::Debug, line);
        }
        small.map(Some).ok_or(Fault::Broken)
    }
}

fn bytes(packet: &Packet) -> Result<std::borrow::Cow<'_, [u8]>, Fault> {
    let bytes = packet.data.bytes().ok_or(Fault::Broken)?;
    unpacked(&packet.format.track, bytes).ok_or(Fault::Broken)
}

/// What the bytes of a decoder mean.
fn picture_of<'a>(bytes: &'a [u8], format: &ndk::Format, track: &Track) -> Option<Picture<'a>> {
    let shape = Shape::read(format);
    let positive = |number: i32| usize::try_from(number).ok().filter(|number| *number > 0);
    let number = |name, usual| format.get(name).and_then(positive).or(positive(usual));
    let layout = format.bytes(c"image-data").and_then(Layout::read);
    let layout = layout.or_else(|| {
        let row = number(c"stride", shape.width)?;
        let lines = number(c"slice-height", shape.height)?;
        Layout::named(format.get(c"color-format")?, row, lines)
    })?;
    let [left, right, top, bottom] =
        shape
            .crop
            .unwrap_or([0, shape.width - 1, 0, shape.height - 1]);
    let corner = [usize::try_from(left).ok()?, usize::try_from(top).ok()?];
    let size = [right - left + 1, bottom - top + 1].map(|side| u32::try_from(side).ok());
    let [Some(width), Some(height)] = size else {
        return None;
    };
    let (x, y) = track.aspect;
    let [x, y] = [x, y].map(|side| i32::try_from(side).unwrap_or(1));
    Some(Picture {
        bytes,
        layout,
        colors: Colors::new(track::colors(track), height),
        corner,
        size: [width, height],
        display: Display::new(width, height, f64::from(track.rotation), x, y)?,
        mirrored: track.mirrored,
    })
}
