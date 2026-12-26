//! A decoder of the device, with the buffers that it has offered.
//!
//! The decoder lends a buffer for each packet and one for everything that comes out, and
//! says so whenever it likes. This keeps them in order, for the pictures and for the sound.

use crate::{
    bell::Bell,
    ndk::{self, Codec, Error, Event, Flags, Format, Info, Shape, Window},
    stage::Stage,
    track::{Setup, Value},
};
use std::{
    collections::VecDeque,
    ffi::{CStr, CString},
    sync::Arc,
    time::Duration,
};
use xvp_native::render::{Fault, Instant};

/// What came out of a decoder.
#[derive(Clone, Copy, Debug)]
pub enum Output {
    /// What follows looks like this.
    Shape(Shape),
    /// A picture, or some sound.
    Buffer(usize, Info),
    /// Everything since [`Machine::drain`].
    End,
}

/// What to open.
pub struct Order<'a> {
    /// The name of the decoder.
    pub name: &'a str,
    /// What it has to decode, as the device calls that.
    pub mime: &'a CStr,
    /// Everything else that it has to know.
    pub setup: Setup,
    /// Where the pictures go.
    pub window: Option<&'a Window>,
    /// The version of Android, by the number of its API.
    pub level: i32,
}

/// See the [module](self).
pub struct Machine {
    codec: Codec,
    /// Its name, for the log.
    name: String,
    stage: Arc<Stage>,
    setup: Setup,
    /// Buffers for packets.
    inputs: VecDeque<usize>,
    /// What came out, and nobody has taken yet.
    outputs: VecDeque<Output>,
    /// What it has to read before the next packet.
    parts: VecDeque<Vec<u8>>,
    /// It knows nothing yet, or has forgotten everything.
    begins: bool,
    /// Whether it got something since then.
    is_fed: bool,
    /// Whether anything ever came out.
    has_worked: bool,
    /// The time of the last packet.
    last: i64,
    /// When anything happened last.
    stirred: Instant,
}

impl Machine {
    /// Open a decoder, which rings when it has something to say. This can take a tenth of a
    /// second.
    pub fn open(stage: &Arc<Stage>, bell: &Arc<Bell>, order: Order<'_>) -> Result<Self, Fault> {
        let Order {
            name,
            mime,
            setup,
            window,
            level,
        } = order;
        let mut format = Format::new();
        format.set_text(c"mime", mime);
        for (name, value) in &setup.values {
            match value {
                Value::Number(number) => format.set(name, *number),
                Value::Real(number) => format.set_real(name, *number),
                Value::Bytes(bytes) => format.set_bytes(name, bytes),
            }
        }
        // Before Android 12, a flush could mix up what the decoder says by itself.
        let bell = (level >= 31).then(|| bell.clone());
        let code = CString::new(name).map_err(|_| Fault::Broken)?;
        let codec = Codec::open(&code, &format, window, bell);
        let codec = codec.map_err(|error| failed(stage, name, error))?;
        Ok(Self {
            codec,
            name: name.to_owned(),
            stage: stage.clone(),
            setup,
            inputs: VecDeque::new(),
            outputs: VecDeque::new(),
            parts: VecDeque::new(),
            begins: true,
            is_fed: false,
            has_worked: false,
            last: 0,
            stirred: ndk::now(),
        })
    }

    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How it wants the packets.
    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// The packets that follow belong to another track. The decoder reads about it in front
    /// of the next one.
    pub fn follow(&mut self, setup: Setup) {
        self.setup = setup;
        self.begins = true;
    }

    /// Hear everything that it has to say.
    fn listen(&mut self) -> Result<(), Fault> {
        while let Some(event) = self.codec.next() {
            self.stirred = ndk::now();
            match event {
                Event::Input(index) => self.inputs.push_back(index),
                Event::Shape(shape) => self.outputs.push_back(Output::Shape(shape)),
                Event::Output(index, info) => {
                    // The end can come with something in it, or alone.
                    if info.is_empty() && info.is_last() {
                        self.release(index)?;
                    } else {
                        self.outputs.push_back(Output::Buffer(index, info));
                    }
                    if info.is_last() {
                        self.outputs.push_back(Output::End);
                    }
                }
                Event::Broken(error) => return Err(self.failed(error)),
            }
        }
        while let Some(&index) = self.inputs.front()
            && let Some(part) = self.parts.pop_front()
        {
            self.inputs.pop_front();
            let place = self.codec.input(index);
            let place = place.and_then(|bytes| bytes.get_mut(..part.len()));
            place.ok_or(Fault::Broken)?.copy_from_slice(&part);
            let queued = self.codec.queue(index, part.len(), 0, Flags::SETUP);
            queued.map_err(|error| self.failed(error))?;
        }
        Ok(())
    }

    fn failed(&self, error: Error) -> Fault {
        failed(&self.stage, &self.name, error)
    }

    /// Whether it takes a packet.
    pub fn has_room(&mut self) -> Result<bool, Fault> {
        self.listen()?;
        Ok(self.parts.is_empty() && !self.inputs.is_empty())
    }

    /// Take a packet with this time. Ask for room first.
    pub fn feed(&mut self, packet: &[u8], key: i64, flags: Flags) -> Result<(), Fault> {
        let index = self.inputs.pop_front().ok_or(Fault::Broken)?;
        let place = self.codec.input(index).ok_or(Fault::Broken)?;
        let Some(size) = self.setup.write(packet, self.begins, place) else {
            // Nobody knew how large the packets are. The next decoder has more room.
            let size = self.setup.size(packet, self.begins);
            self.stage.need_input(size);
            return Err(Fault::Busy);
        };
        let queued = self.codec.queue(index, size, key, flags);
        queued.map_err(|error| self.failed(error))?;
        self.begins = false;
        self.is_fed = true;
        self.last = key;
        self.stirred = ndk::now();
        Ok(())
    }

    /// Give out everything that is left. Ask for room first.
    pub fn drain(&mut self) -> Result<(), Fault> {
        let index = self.inputs.pop_front().ok_or(Fault::Broken)?;
        // Some take this for the time of a packet, and none of them likes to go back.
        let queued = self.codec.queue(index, 0, self.last, Flags::LAST);
        self.is_fed = true;
        self.stirred = ndk::now();
        queued.map_err(|error| self.failed(error))
    }

    /// Forget everything.
    pub fn flush(&mut self) -> Result<(), Fault> {
        // Some cannot do it twice in a row, or before the first packet.
        if !std::mem::take(&mut self.is_fed) {
            return Ok(());
        }
        self.inputs.clear();
        // They do not say again what the output looks like.
        self.outputs
            .retain(|output| matches!(output, Output::Shape(_)));
        self.codec.flush().map_err(|error| self.failed(error))?;
        self.begins = true;
        self.stirred = ndk::now();
        if !self.has_worked {
            let parts = self.setup.parts().map(<[u8]>::to_vec);
            self.parts = parts.collect();
        }
        Ok(())
    }

    /// What came out next.
    pub fn next(&mut self) -> Result<Option<Output>, Fault> {
        if self.outputs.is_empty() {
            self.listen()?;
        }
        let output = self.outputs.pop_front();
        self.has_worked |= output.is_some();
        Ok(output)
    }

    /// The bytes of some sound, or of a picture if there is no window.
    pub fn bytes(&mut self, index: usize, info: Info) -> Option<&[u8]> {
        self.codec.output(index, info)
    }

    /// Everything that the decoder says about a buffer that came out of it.
    pub fn format(&self, index: usize) -> Option<Format> {
        self.codec.format(index)
    }

    /// Give a buffer back.
    pub fn release(&mut self, index: usize) -> Result<(), Fault> {
        self.stirred = ndk::now();
        let released = self.codec.release(index);
        released.map_err(|error| self.failed(error))
    }

    /// Give a buffer back, and show its picture from this moment on.
    pub fn show(&mut self, index: usize, at: Instant) -> Result<(), Fault> {
        self.stirred = ndk::now();
        let shown = self.codec.show(index, at);
        shown.map_err(|error| self.failed(error))
    }

    /// Show the pictures somewhere else from now on.
    pub fn move_to(&mut self, window: &Window) -> Result<(), Fault> {
        let moved = self.codec.move_to(window);
        moved.map_err(|error| self.failed(error))
    }

    /// It has to be done with so many pictures a second.
    pub fn hurry(&mut self, rate: f32) {
        let mut format = Format::new();
        format.set(c"priority", 0);
        format.set_real(c"operating-rate", rate);
        // It is only a hint, and not everybody takes it.
        let _ = self.codec.set(&format);
    }

    /// How often to ask it, if it says nothing by itself. The longer nothing happens, the
    /// less often.
    pub fn interval(&self) -> Option<Duration> {
        const SHORTEST: Duration = Duration::from_millis(2);
        // Whoever has nothing to say for so long waits for something, and not the other way.
        const DONE: Duration = Duration::from_secs(8);
        let quiet = ndk::now().since(self.stirred).max(0).cast_unsigned();
        let quiet = Duration::from_nanos(quiet);
        let is_awaited = self.codec.is_silent() && quiet < DONE;
        is_awaited.then(|| SHORTEST.max(quiet / 8))
    }
}

/// Write down why a decoder does not work, and tell what that means.
fn failed(stage: &Stage, name: &str, error: Error) -> Fault {
    match error {
        Error::BUSY => Fault::Busy,
        Error::TAKEN => Fault::Taken,
        _ => {
            stage.gave_up(name, &format!("{error:?}"));
            Fault::Broken
        }
    }
}
