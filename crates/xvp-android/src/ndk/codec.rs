//! The decoders of the device.

use super::{
    format::{AMediaFormat, Format},
    later::later,
    window::{ANativeWindow, Window},
};
use crate::bell::{Bell, lock};
use std::{
    collections::VecDeque,
    ffi::{CStr, c_char, c_long, c_void},
    fmt,
    ops::BitOr,
    ptr::{NonNull, null_mut},
    sync::{Arc, Mutex},
};
use xvp_native::{contain, render::Instant};

#[repr(C)]
struct AMediaCodec([u8; 0]);

/// An `AMediaCodecBufferInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    /// Never to be added to a pointer: the one that the decoder gives starts there already.
    offset: i32,
    size: i32,
    /// The time that came with the packet, in microseconds.
    pub time: i64,
    flags: u32,
}

impl Info {
    /// Whether the decoder has nothing more to give.
    pub fn is_last(&self) -> bool {
        self.flags & Flags::LAST.0 != 0
    }

    /// Whether there is nothing in it. A picture for a window has no bytes that anybody
    /// could read, but it has a size.
    pub fn is_empty(&self) -> bool {
        self.size <= 0
    }
}

/// What a decoder has to know about a packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags(u32);

impl Flags {
    /// Decoding can start here.
    pub const KEY: Self = Self(1);
    /// Nothing follows. The decoder gives out what it kept back.
    pub const LAST: Self = Self(4);
    /// It is no packet, but tells the decoder about the ones that follow.
    pub const SETUP: Self = Self(2);
    /// Others need it, but nothing comes out for it. Only from Android 14 on.
    pub const HIDDEN: Self = Self(32);
}

impl BitOr for Flags {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

type OnInput = unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, i32);
type OnOutput = unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, i32, *mut Info);
type OnFormat = unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, *mut AMediaFormat);
type OnError = unsafe extern "C" fn(*mut AMediaCodec, *mut c_void, i32, i32, *const c_char);

/// An `AMediaCodecOnAsyncNotifyCallback`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Callbacks {
    input: OnInput,
    output: OnOutput,
    format: OnFormat,
    error: OnError,
}

#[link(name = "mediandk")]
unsafe extern "C" {
    fn AMediaCodec_createCodecByName(name: *const c_char) -> *mut AMediaCodec;
    fn AMediaCodec_configure(
        codec: *mut AMediaCodec,
        format: *const AMediaFormat,
        window: *mut ANativeWindow,
        crypto: *mut c_void,
        flags: u32,
    ) -> i32;
    fn AMediaCodec_start(codec: *mut AMediaCodec) -> i32;
    fn AMediaCodec_flush(codec: *mut AMediaCodec) -> i32;
    fn AMediaCodec_stop(codec: *mut AMediaCodec) -> i32;
    fn AMediaCodec_delete(codec: *mut AMediaCodec) -> i32;
    fn AMediaCodec_getInputBuffer(
        codec: *mut AMediaCodec,
        index: usize,
        size: *mut usize,
    ) -> *mut u8;
    fn AMediaCodec_getOutputBuffer(
        codec: *mut AMediaCodec,
        index: usize,
        size: *mut usize,
    ) -> *mut u8;
    fn AMediaCodec_dequeueInputBuffer(codec: *mut AMediaCodec, micros: i64) -> isize;
    fn AMediaCodec_queueInputBuffer(
        codec: *mut AMediaCodec,
        index: usize,
        offset: c_long,
        size: usize,
        time: u64,
        flags: u32,
    ) -> i32;
    fn AMediaCodec_dequeueOutputBuffer(
        codec: *mut AMediaCodec,
        info: *mut Info,
        micros: i64,
    ) -> isize;
    fn AMediaCodec_getOutputFormat(codec: *mut AMediaCodec) -> *mut AMediaFormat;
    fn AMediaCodec_releaseOutputBuffer(codec: *mut AMediaCodec, index: usize, show: bool) -> i32;
    fn AMediaCodec_releaseOutputBufferAtTime(
        codec: *mut AMediaCodec,
        index: usize,
        nanos: i64,
    ) -> i32;
    fn AMediaCodec_setOutputSurface(codec: *mut AMediaCodec, window: *mut ANativeWindow) -> i32;
    fn AMediaCodec_setParameters(codec: *mut AMediaCodec, format: *const AMediaFormat) -> i32;
}

later! { Later from c"libmediandk.so" {
    fn AMediaCodec_setAsyncNotifyCallback(*mut AMediaCodec, Callbacks, *mut c_void) -> i32;
    fn AMediaCodec_getBufferFormat(*mut AMediaCodec, usize) -> *mut AMediaFormat;
}}

/// Why a decoder does not do what it should.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Error(i32);

impl Error {
    /// The device has no decoder with this name.
    pub const MISSING: Self = Self(-10_002);
    /// Others use all that the device has, for now.
    pub const BUSY: Self = Self(1100);
    /// The device took the decoder away for another app.
    pub const TAKEN: Self = Self(1101);
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::MISSING => f.write_str("missing"),
            Self::BUSY => f.write_str("busy"),
            Self::TAKEN => f.write_str("taken away"),
            Self(code) => write!(f, "error {code}"),
        }
    }
}

fn check(status: i32) -> Result<(), Error> {
    if status == 0 {
        Ok(())
    } else {
        Err(Error(status))
    }
}

/// What a decoder says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// It takes a packet into this buffer.
    Input(usize),
    /// It decoded something into this buffer.
    Output(usize, Info),
    /// What it gives out from now on looks like this.
    Shape(Shape),
    /// It cannot go on.
    Broken(Error),
}

/// What decoded pictures or samples look like. Zero stands for what the decoder left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Pixels in a line of the buffer.
    pub width: i32,
    /// Lines in the buffer.
    pub height: i32,
    /// The part of the buffer that is meant to be seen: the first and the last column, then
    /// the first and the last line. None if it is all of it.
    pub crop: Option<[i32; 4]>,
    /// Samples a second.
    pub rate: i32,
    /// How many channels.
    pub channels: i32,
    /// Which speakers they are for, as an `AudioFormat` says it.
    pub mask: i32,
    /// How a sample is stored, as an `AudioFormat` says it.
    pub encoding: i32,
}

impl Shape {
    /// Find it in everything that a decoder says.
    pub fn read(format: &Format) -> Self {
        let number = |name| format.get(name).unwrap_or(0);
        let crop =
            [c"crop-left", c"crop-right", c"crop-top", c"crop-bottom"].map(|name| format.get(name));
        Self {
            width: number(c"width"),
            height: number(c"height"),
            crop: match crop {
                [Some(left), Some(right), Some(top), Some(bottom)] => {
                    Some([left, right, top, bottom])
                }
                _ => None,
            },
            rate: number(c"sample-rate"),
            channels: number(c"channel-count"),
            mask: number(c"channel-mask"),
            encoding: number(c"pcm-encoding"),
        }
    }
}

/// What a decoder said and nobody has read yet.
#[derive(Debug)]
struct Inbox {
    events: Mutex<VecDeque<Event>>,
    /// Wakes the thread that reads them.
    bell: Arc<Bell>,
}

impl Inbox {
    fn push(&self, event: Event) {
        lock(&self.events).push_back(event);
        self.bell.ring();
    }
}

/// Run something with the inbox of a callback.
///
/// # Safety
/// `inbox` is the pointer that a [`Codec`] gave to its decoder.
unsafe fn with(inbox: *mut c_void, run: impl FnOnce(&Inbox)) {
    contain(|| {
        // SAFETY: The `Codec` keeps its inbox until the decoder is deleted, and then no
        // callback runs any more. An inbox can be shared between threads.
        run(unsafe { &*inbox.cast::<Inbox>() });
    });
}

unsafe extern "C" fn on_input(_: *mut AMediaCodec, inbox: *mut c_void, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    // SAFETY: It is the pointer from `open`.
    unsafe { with(inbox, |inbox| inbox.push(Event::Input(index))) };
}

unsafe extern "C" fn on_output(
    _: *mut AMediaCodec,
    inbox: *mut c_void,
    index: i32,
    info: *mut Info,
) {
    let (Ok(index), false) = (usize::try_from(index), info.is_null()) else {
        return;
    };
    // SAFETY: The decoder lends a complete one during this call.
    let info = unsafe { *info };
    // SAFETY: It is the pointer from `open`.
    unsafe { with(inbox, |inbox| inbox.push(Event::Output(index, info))) };
}

unsafe extern "C" fn on_format(_: *mut AMediaCodec, inbox: *mut c_void, format: *mut AMediaFormat) {
    // SAFETY: The decoder makes one for this call and forgets it, so it is ours to delete.
    let Some(format) = (unsafe { Format::from_raw(format) }) else {
        return;
    };
    let shape = Event::Shape(Shape::read(&format));
    // SAFETY: It is the pointer from `open`.
    unsafe { with(inbox, |inbox| inbox.push(shape)) };
}

unsafe extern "C" fn on_error(
    _: *mut AMediaCodec,
    inbox: *mut c_void,
    error: i32,
    _: i32,
    _: *const c_char,
) {
    // SAFETY: It is the pointer from `open`.
    unsafe { with(inbox, |inbox| inbox.push(Event::Broken(Error(error)))) };
}

/// A decoder that runs.
pub struct Codec {
    codec: NonNull<AMediaCodec>,
    inbox: Option<Arc<Inbox>>,
}

// SAFETY: A decoder has a thread of its own, and takes calls from any other one.
unsafe impl Send for Codec {}

impl Codec {
    /// Start a decoder. With a bell, it rings when it has something to say. Without one, it
    /// has to be asked. This can take a tenth of a second.
    pub fn open(
        name: &CStr,
        format: &Format,
        window: Option<&Window>,
        bell: Option<Arc<Bell>>,
    ) -> Result<Self, Error> {
        // SAFETY: The name ends with a zero.
        let codec = unsafe { AMediaCodec_createCodecByName(name.as_ptr()) };
        let codec = NonNull::new(codec).ok_or(Error::MISSING)?;
        // From here on, the decoder is deleted whatever happens.
        let mut this = Self { codec, inbox: None };
        if let Some(bell) = bell {
            this.listen(bell)?;
        }
        let window = window.map_or(null_mut(), Window::raw);
        // SAFETY: All of them exist. The decoder keeps a reference to the window, and copies
        // the format. A decoder needs neither a crypto nor flags.
        check(unsafe { AMediaCodec_configure(this.raw(), format.raw(), window, null_mut(), 0) })?;
        // SAFETY: The decoder exists. Calls in a wrong state give an error.
        check(unsafe { AMediaCodec_start(this.raw()) })?;
        Ok(this)
    }

    fn listen(&mut self, bell: Arc<Bell>) -> Result<(), Error> {
        let set = Later::get().AMediaCodec_setAsyncNotifyCallback;
        let set = set.ok_or(Error::MISSING)?;
        let callbacks = Callbacks {
            input: on_input,
            output: on_output,
            format: on_format,
            error: on_error,
        };
        let inbox = Arc::new(Inbox {
            events: Mutex::default(),
            bell,
        });
        let pointer = Arc::as_ptr(&inbox).cast_mut().cast();
        self.inbox = Some(inbox);
        // SAFETY: The callbacks have the right types and take this pointer, which stays
        // valid until `drop` has deleted the decoder.
        check(unsafe { set(self.raw(), callbacks, pointer) })
    }

    fn raw(&self) -> *mut AMediaCodec {
        self.codec.as_ptr()
    }

    /// Whether it has to be asked from time to time, because it does not ring.
    pub fn is_silent(&self) -> bool {
        self.inbox.is_none()
    }

    /// What it says next.
    pub fn next(&mut self) -> Option<Event> {
        match &self.inbox {
            Some(inbox) => lock(&inbox.events).pop_front(),
            None => self.ask(),
        }
    }

    fn ask(&mut self) -> Option<Event> {
        const CHANGED: isize = -2;
        const OTHER_BUFFERS: isize = -3;
        const LATER: isize = -1;
        let broken = |code| Event::Broken(Error(i32::try_from(code).unwrap_or(i32::MIN)));
        // SAFETY: The decoder exists.
        match unsafe { AMediaCodec_dequeueInputBuffer(self.raw(), 0) } {
            index @ 0.. => return Some(Event::Input(index.cast_unsigned())),
            LATER => {}
            code => return Some(broken(code)),
        }
        loop {
            let mut info = Info::default();
            // SAFETY: The decoder exists, and fills in the information.
            let index = unsafe { AMediaCodec_dequeueOutputBuffer(self.raw(), &raw mut info, 0) };
            return match index {
                0.. => Some(Event::Output(index.cast_unsigned(), info)),
                LATER => None,
                CHANGED => self.shape().map(Event::Shape),
                // Older ways to get at the buffers had to know this.
                OTHER_BUFFERS => continue,
                code => Some(broken(code)),
            };
        }
    }

    /// What it gives out looks like this now.
    fn shape(&self) -> Option<Shape> {
        // SAFETY: The decoder exists, and the caller deletes the format.
        let format = unsafe { Format::from_raw(AMediaCodec_getOutputFormat(self.raw())) };
        format.map(|format| Shape::read(&format))
    }

    /// Everything that it says about a buffer that came out of it. Before Android 9 that is
    /// what it says about the last one, and a decoder with callbacks does not say it then.
    pub fn format(&self, index: usize) -> Option<Format> {
        let format = match Later::get().AMediaCodec_getBufferFormat {
            // SAFETY: The decoder exists, and gives nothing for a wrong index.
            Some(get) => unsafe { get(self.raw(), index) },
            // SAFETY: The decoder exists.
            None => unsafe { AMediaCodec_getOutputFormat(self.raw()) },
        };
        // SAFETY: Both make one for the caller, who deletes it.
        unsafe { Format::from_raw(format) }
    }

    /// The buffer for a packet. It is a mistake to ask for one that the decoder did not
    /// offer, and there is none then.
    pub fn input(&mut self, index: usize) -> Option<&mut [u8]> {
        let mut size = 0;
        // SAFETY: The decoder exists, and refuses a wrong index.
        let bytes = unsafe { AMediaCodec_getInputBuffer(self.raw(), index, &raw mut size) };
        if bytes.is_null() {
            return None;
        }
        // SAFETY: The decoder offered this buffer, so nobody else uses it until it is
        // queued or flushed. Both need the decoder exclusively, as this slice does.
        Some(unsafe { std::slice::from_raw_parts_mut(bytes, size) })
    }

    /// Hand over the beginning of a buffer.
    pub fn queue(
        &mut self,
        index: usize,
        size: usize,
        micros: i64,
        flags: Flags,
    ) -> Result<(), Error> {
        let time = micros.cast_unsigned();
        // SAFETY: The decoder exists. It refuses a wrong index or size.
        check(unsafe { AMediaCodec_queueInputBuffer(self.raw(), index, 0, size, time, flags.0) })
    }

    /// The decoded samples in a buffer.
    pub fn output(&mut self, index: usize, info: Info) -> Option<&[u8]> {
        let mut size = 0;
        // SAFETY: The decoder exists, and refuses a wrong index.
        let bytes = unsafe { AMediaCodec_getOutputBuffer(self.raw(), index, &raw mut size) };
        // The size is that of the whole buffer up to Android 15, and that of the samples
        // from 16 on.
        let used = usize::try_from(info.size).ok()?;
        if bytes.is_null() || used > size {
            return None;
        }
        // SAFETY: The pointer is where the samples start. The buffer belongs to this side
        // until it is released or flushed. Both need the decoder exclusively, which this
        // slice prevents.
        Some(unsafe { std::slice::from_raw_parts(bytes, used) })
    }

    /// Give a buffer back without showing it.
    pub fn release(&mut self, index: usize) -> Result<(), Error> {
        // SAFETY: The decoder exists, and refuses a wrong index.
        check(unsafe { AMediaCodec_releaseOutputBuffer(self.raw(), index, false) })
    }

    /// Give a buffer back and show its picture with the first refresh of the display after
    /// this moment. It always needs one: without it, the time of the packet would count.
    pub fn show(&mut self, index: usize, at: Instant) -> Result<(), Error> {
        // SAFETY: The decoder exists, and refuses a wrong index.
        check(unsafe { AMediaCodec_releaseOutputBufferAtTime(self.raw(), index, at.nanos()) })
    }

    /// Forget all packets and everything that was decoded. No buffer of before counts any
    /// more.
    pub fn flush(&mut self) -> Result<(), Error> {
        // SAFETY: The decoder exists.
        check(unsafe { AMediaCodec_flush(self.raw()) })?;
        let Some(inbox) = &self.inbox else {
            return Ok(());
        };
        // Everything from before the flush is in the inbox by now, since the callbacks run
        // on the thread that did the flush. It says nothing more before it is started.
        // Only what the output looks like is not told again.
        lock(&inbox.events).retain(|event| matches!(event, Event::Shape(_) | Event::Broken(_)));
        // SAFETY: As above.
        check(unsafe { AMediaCodec_start(self.raw()) })
    }

    /// Show the pictures somewhere else from now on.
    pub fn move_to(&mut self, window: &Window) -> Result<(), Error> {
        // SAFETY: Both exist, and the decoder keeps a reference to the window.
        check(unsafe { AMediaCodec_setOutputSurface(self.raw(), window.raw()) })
    }

    /// Change something while it runs.
    pub fn set(&mut self, format: &Format) -> Result<(), Error> {
        // SAFETY: Both exist, and the decoder copies the format.
        check(unsafe { AMediaCodec_setParameters(self.raw(), format.raw()) })
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        // Some devices only free everything if a decoder was stopped before. This fails if
        // it never ran, which does not matter.
        // SAFETY: The decoder exists.
        unsafe { AMediaCodec_stop(self.raw()) };
        // SAFETY: Nobody uses it after this. Its thread has ended when this returns, so no
        // callback needs the inbox any more.
        unsafe { AMediaCodec_delete(self.raw()) };
    }
}
