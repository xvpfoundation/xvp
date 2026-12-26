//! What Rust asks of Kotlin: to pass something on, and for objects that only the virtual
//! machine can make.
#![expect(unsafe_code, reason = "calls the virtual machine")]

use crate::{
    jni::{self, Env, Global, Local, Method, Object, Outcome, Value},
    ndk::Window,
};
use std::{ops::Range, sync::OnceLock, time::Duration};
use xvp_native::render::{Depth, Instant, Shape};

/// The functions of the classes in `Host.kt`.
struct Functions {
    tell: Method<()>,
    open_sound: Method<Object>,
    open_placeholder: Method<Object>,
    copy: Method<Object>,
    release: Method<()>,
    leave: Method<()>,
    write: Method<i32>,
    play: Method<()>,
    clear: Method<()>,
    speed: Method<bool>,
    heard: Method<i64>,
    frames: Method<i64>,
    taken: Method<i64>,
    volume: Method<()>,
    route: Method<i64>,
    close: Method<()>,
    /// The classes, so that they stay loaded.
    _classes: [Global; 4],
}

static FUNCTIONS: OnceLock<Functions> = OnceLock::new();

/// Find everything. Call this once, when the library is loaded. None if something is
/// missing, so that nobody has to look for that later.
pub fn load(env: Env<'_>) -> Option<()> {
    let host = env.class(c"com/xvpfoundation/xvp/Host")?;
    let sound = env.class(c"com/xvpfoundation/xvp/SoundDevice")?;
    let place = env.class(c"com/xvpfoundation/xvp/Placeholder")?;
    let surface = env.class(c"android/view/Surface")?;
    // SAFETY: Each signature is the one in `Host.kt` or of Android, and says what the function
    // returns and how many values it takes. The classes are kept.
    let functions = unsafe {
        Functions {
            tell: env.method(host, c"tell", c"([B)V", 1)?,
            open_sound: env.method(
                host,
                c"openSound",
                c"(IIIZ)Lcom/xvpfoundation/xvp/SoundDevice;",
                4,
            )?,
            open_placeholder: env.method(
                host,
                c"openPlaceholder",
                c"()Lcom/xvpfoundation/xvp/Placeholder;",
                0,
            )?,
            copy: env.method(
                host,
                c"copy",
                c"(Landroid/view/Surface;)Landroid/view/Surface;",
                1,
            )?,
            release: env.method(surface, c"release", c"()V", 0)?,
            leave: env.method(place, c"leave", c"()V", 0)?,
            write: env.method(sound, c"write", c"(Ljava/nio/ByteBuffer;II)I", 3)?,
            play: env.method(sound, c"play", c"()V", 0)?,
            clear: env.method(sound, c"clear", c"()V", 0)?,
            speed: env.method(sound, c"speed", c"(FF)Z", 2)?,
            heard: env.method(sound, c"heard", c"()J", 0)?,
            frames: env.method(sound, c"frames", c"()J", 0)?,
            taken: env.method(sound, c"taken", c"()J", 0)?,
            volume: env.method(sound, c"volume", c"(F)V", 1)?,
            route: env.method(sound, c"route", c"()J", 0)?,
            close: env.method(sound, c"close", c"()V", 0)?,
            _classes: [
                env.keep(host)?,
                env.keep(sound)?,
                env.keep(place)?,
                env.keep(surface)?,
            ],
        }
    };
    FUNCTIONS.set(functions).ok()
}

/// Call something with the functions, and forget all objects that it got.
fn call<T>(work: impl FnOnce(Env<'_>, &Functions) -> Option<T>) -> Option<T> {
    let functions = FUNCTIONS.get()?;
    let framed = jni::visit(c"xvp", |env| env.frame(|env| work(env, functions)));
    framed??
}

/// The Kotlin side of a player.
pub struct Host(Global);

impl Host {
    /// # Safety
    /// The object is a `Host`.
    pub unsafe fn new(env: Env<'_>, object: Local<'_>) -> Option<Self> {
        env.keep(object).map(Self)
    }

    /// Pass on a message.
    pub fn tell(&self, message: &[u8]) {
        call(|env, functions| {
            let message = env.bytes(message)?;
            // SAFETY: It is a `Host`, and the function takes an array of bytes.
            unsafe { env.call(self.0.local(), &functions.tell, &[message.into()]) }
        });
    }

    /// Make a window that shows nothing.
    pub fn placeholder(&self) -> Option<Placeholder> {
        call(|env, functions| {
            // SAFETY: It is a `Host`, and the function takes nothing.
            let surface = unsafe { env.call(self.0.local(), &functions.open_placeholder, &[]) }?;
            // SAFETY: It is a `Surface`, and valid in this environment.
            let window = unsafe { Window::new(env.raw(), surface.raw()) }?;
            let surface = env.keep(surface)?;
            Some(Placeholder { window, surface })
        })
    }

    /// Another window with the same queue. What somebody says to it does not count for the
    /// first one.
    pub fn copy(&self, window: &Window) -> Option<Window> {
        call(|env, functions| {
            // SAFETY: It belongs to this thread.
            let surface = unsafe { Local::new(window.surface(env.raw())) }?;
            // SAFETY: It is a `Host`, and the function takes a `Surface`.
            let copy = unsafe { env.call(self.0.local(), &functions.copy, &[surface.into()]) }?;
            // SAFETY: It is a `Surface`, and valid in this environment.
            let window = unsafe { Window::new(env.raw(), copy.raw()) };
            // The window has a reference of its own, and nobody needs the object any more.
            // SAFETY: It is a `Surface`, and the function takes nothing.
            unsafe { env.call(copy, &functions.release, &[]) };
            window
        })
    }

    /// Open a sound device. None if Android has none for this.
    pub fn sound(&self, shape: Shape) -> Option<SoundDevice> {
        let rate = i32::try_from(shape.rate.get()).ok()?;
        let channels = i32::try_from(shape.channels).ok()?;
        let mask = shape.speakers.cast_signed();
        let is_float = i32::from(shape.depth == Depth::Float);
        let device = call(|env, functions| {
            let values = [rate, channels, mask, is_float].map(Value::from);
            // SAFETY: It is a `Host`, and the function takes three numbers and a truth
            // value, which has the size of a number here.
            let device = unsafe { env.call(self.0.local(), &functions.open_sound, &values) }?;
            env.keep(device)
        })?;
        Some(SoundDevice {
            shape,
            device,
            memory: None,
        })
    }
}

/// A window that shows nothing. A decoder needs one to go on while there is no other.
pub struct Placeholder {
    window: Window,
    surface: Global,
}

impl Placeholder {
    /// The window.
    pub fn window(&self) -> &Window {
        &self.window
    }
}

impl Drop for Placeholder {
    fn drop(&mut self) {
        call(|env, functions| {
            // SAFETY: It is a `Placeholder`, and the function takes nothing.
            unsafe { env.call(self.surface.local(), &functions.leave, &[]) }
        });
    }
}

/// An `AudioTrack`. All of this may take long if the sound goes another way, for example
/// from the speaker to headphones. That is why a thread of its own does it.
pub struct SoundDevice {
    /// What it plays.
    pub shape: Shape,
    device: Global,
    /// The memory that it reads from, in the form that Kotlin needs, and where that is.
    memory: Option<(Global, usize, usize)>,
}

impl SoundDevice {
    /// Set how loud it is, from 0 to 1.
    pub fn volume(&self, volume: f32) {
        // SAFETY: The function takes a number with decimals.
        unsafe { self.call(|functions| &functions.volume, &[volume.into()]) };
    }

    /// Play so many times as fast, and so many times as high. False if it cannot do that.
    pub fn speed(&self, rate: f64, pitch: f64) -> bool {
        let values = [(rate as f32).into(), (pitch as f32).into()];
        // SAFETY: The function takes two numbers with decimals.
        unsafe { self.call(|functions| &functions.speed, &values) }.unwrap_or(false)
    }

    /// Which way the sound goes, or 0 if nobody knows. Both the kind and the number of the
    /// device are in there.
    pub fn route(&self) -> i64 {
        // SAFETY: The function takes nothing.
        unsafe { self.call(|functions| &functions.route, &[]) }.unwrap_or(0)
    }

    /// # Safety
    /// It is a function of `SoundDevice` that takes these values.
    unsafe fn call<T>(
        &self,
        function: impl FnOnce(&Functions) -> &Method<T>,
        values: &[Value],
    ) -> Option<T>
    where
        T: for<'a> Outcome<Result<'a> = T>,
    {
        call(|env, functions| {
            // SAFETY: The caller vouches for it.
            unsafe { env.call(self.device.local(), function(functions), values) }
        })
    }

    /// Take as many of these bytes as there is room for. None if the device is gone.
    pub fn write(&mut self, memory: &[u8], range: Range<usize>) -> Option<usize> {
        let place = (memory.as_ptr().addr(), memory.len());
        let taken = call(|env, functions| {
            if self.memory.as_ref().map(|memory| (memory.1, memory.2)) != Some(place) {
                // SAFETY: `write` only reads it, and forgets it when it returns. If the
                // memory goes away, nobody uses this buffer before it is replaced here.
                let buffer = unsafe { env.buffer(memory) }?;
                self.memory = Some((env.keep(buffer)?, place.0, place.1));
            }
            let (buffer, ..) = self.memory.as_ref()?;
            let from = i32::try_from(range.start).ok()?;
            let until = i32::try_from(range.end).ok()?;
            let values = [buffer.local().into(), from.into(), until.into()];
            // SAFETY: The function takes a buffer and two numbers.
            unsafe { env.call(self.device.local(), &functions.write, &values) }
        })?;
        // Everything below zero is an error, and none of them goes away again.
        usize::try_from(taken).ok()
    }

    /// Play what it has, and what it gets.
    pub fn play(&mut self) {
        // SAFETY: The function takes nothing.
        unsafe { self.call(|functions| &functions.play, &[]) };
    }

    /// Fall silent, and forget everything that it has.
    pub fn clear(&mut self) {
        // SAFETY: As above.
        unsafe { self.call(|functions| &functions.clear, &[]) };
    }

    /// How many frames were heard since it was empty, and when that was.
    pub fn heard(&mut self) -> Option<(u64, Instant)> {
        // SAFETY: The function takes nothing.
        let at @ 1.. = unsafe { self.call(|functions| &functions.heard, &[]) }? else {
            return None;
        };
        // SAFETY: As above. This belongs to the moment that `heard` told.
        let frames = unsafe { self.call(|functions| &functions.frames, &[]) }?;
        Some((u64::try_from(frames).ok()?, Instant::from_nanos(at)))
    }

    /// How many frames it has begun to play since it was empty.
    pub fn taken(&mut self) -> u64 {
        // SAFETY: As above.
        let taken = unsafe { self.call(|functions| &functions.taken, &[]) };
        taken
            .and_then(|taken| u64::try_from(taken).ok())
            .unwrap_or(0)
    }
}

impl Drop for SoundDevice {
    fn drop(&mut self) {
        // SAFETY: As above.
        unsafe { self.call(|functions| &functions.close, &[]) };
    }
}

/// How long it takes from a device to an ear, if nobody has measured it yet. What goes
/// through the air takes longer.
pub fn usual_latency(route: i64) -> Duration {
    /// The kinds of an `AudioDeviceInfo` that use Bluetooth.
    const WIRELESS: [i64; 6] = [7, 8, 23, 26, 27, 30];
    let is_wireless = WIRELESS.contains(&(route & 0xff));
    Duration::from_millis(if is_wireless { 200 } else { 60 })
}
