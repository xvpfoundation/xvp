//! The functions that Kotlin calls, as `Native.kt` declares them.
//!
//! A player is a number here, so a call that comes too late finds nothing instead of memory
//! that is gone.
#![expect(unsafe_code, reason = "called by the virtual machine")]

use crate::{
    catalog, choice, display, download,
    engine::Note,
    ffmpeg,
    files::Part,
    host::{self, Host},
    jni::{self, Bytes, Env, Export, Local},
    list, log,
    ndk::Window,
    stage::{Role, Stage, UNKNOWN},
    window,
    wire::{
        self, Command, Message,
        download::{Origin, Question},
        nanos,
    },
};
use std::{ffi::c_void, ptr::null_mut, time::Duration};
use xvp_native::{contain, playback::Lane};

type Raw = *mut c_void;

/// The machine has loaded this library, and finds everything else through this function.
///
/// # Safety
/// Only the machine calls it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn JNI_OnLoad(machine: Raw, _reserved: Raw) -> i32 {
    /// Kotlin gets an error for every other number.
    const REFUSED: i32 = -1;
    let loaded = contain(|| {
        log::catch_breaks();
        // SAFETY: The machine passes itself.
        let env = unsafe { jni::load(machine) }?;
        host::load(env)?;
        let native = env.class(c"com/xvpfoundation/xvp/Native")?;
        env.register(native, &exports()).then_some(jni::VERSION)
    });
    loaded.flatten().unwrap_or(REFUSED)
}

fn exports() -> [Export; 21] {
    // SAFETY: Each function takes what its signature says, behind the table and the class.
    unsafe {
        [
            Export::new(
                c"create",
                c"(Lcom/xvpfoundation/xvp/Host;)J",
                create as *const c_void,
            ),
            Export::new(c"run", c"(JI)V", run as *const c_void),
            Export::new(c"send", c"(J[BI)V", send as *const c_void),
            Export::new(c"received", c"(JII[BII)Z", received as *const c_void),
            Export::new(
                c"receivedBuffer",
                c"(JIILjava/nio/ByteBuffer;II)Z",
                received_buffer as *const c_void,
            ),
            Export::new(
                c"offered",
                c"(JIILjava/nio/ByteBuffer;II)Z",
                offered as *const c_void,
            ),
            Export::new(
                c"window",
                c"(JLandroid/view/Surface;)V",
                show_on as *const c_void,
            ),
            Export::new(c"watchDisplay", c"()V", watch_display as *const c_void),
            Export::new(c"position", c"(JI)J", position as *const c_void),
            Export::new(c"progress", c"(J)[J", progress as *const c_void),
            Export::new(c"statistics", c"(J)[J", statistics as *const c_void),
            Export::new(c"route", c"(J)V", route as *const c_void),
            Export::new(c"close", c"(J)V", close as *const c_void),
            Export::new(c"decoders", c"([BI)Z", decoders as *const c_void),
            Export::new(c"plays", c"([BI)Z", plays as *const c_void),
            Export::new(c"hasFfmpeg", c"()Z", has_ffmpeg as *const c_void),
            Export::new(c"playlist", c"([BI[BI)[B", playlist as *const c_void),
            Export::new(c"openDownload", c"([BI)J", open_download as *const c_void),
            Export::new(c"askDownload", c"(J[BI)[B", ask_download as *const c_void),
            Export::new(c"closeDownload", c"(J)V", close_download as *const c_void),
            Export::new(
                c"awaitFree",
                c"(Landroid/view/Surface;)Z",
                await_free as *const c_void,
            ),
        ]
    }
}

/// Run a call from Kotlin. If it breaks, that goes to the log, and Kotlin gets the usual
/// value.
fn call<T>(env: Raw, usual: T, body: impl FnOnce(Env<'_>) -> Option<T>) -> T {
    let result = contain(|| {
        // SAFETY: Kotlin passes the table of this thread, and the call ends after this.
        body(unsafe { Env::new(env) }?)
    });
    result.flatten().unwrap_or(usual)
}

/// Open a player. It plays once its three threads run.
extern "system" fn create(env: Raw, _class: Raw, host: Raw) -> i64 {
    call(env, 0, |env| {
        // SAFETY: Kotlin passes a `Host`.
        let host = unsafe { Host::new(env, Local::new(host)?) }?;
        Some(Stage::open(host))
    })
}

/// Do the work of one of the three threads, until the player is closed.
extern "system" fn run(_env: Raw, _class: Raw, player: i64, role: i32) {
    let (Some(stage), Some(role)) = (Stage::find(player), Role::new(role)) else {
        return;
    };
    if contain(|| stage.run(role)).is_none() {
        // There is a mistake in here. The others stop. Kotlin asks where playback was, closes
        // this one and begins anew.
        stage.stop();
        let detail = log::last_break();
        stage.host().tell(&Message::Mistake(&detail).write(0));
    }
}

/// Take a message.
extern "system" fn send(env: Raw, _class: Raw, player: i64, message: Raw, size: i32) {
    call(env, (), |env| {
        // SAFETY: Kotlin passes an array of bytes.
        let command = unsafe { read(env, message, 0, size) }?;
        let command = Command::read(&command)?;
        // From here on the file is ours, even if nobody plays it any more.
        let file = match &command {
            Command::Open(opening) => Some(opening),
            Command::Prepare(opening) => opening.as_ref(),
            _ => None,
        };
        let file = file.and_then(|opening| {
            let file = opening.address.file.as_ref()?;
            Some((opening.item, Part::new(file)))
        });
        Stage::find(player)?.obey(command, file);
        Some(())
    });
}

/// Take a part of a download, and wait if there is too much of it already. False if nobody
/// wants more.
extern "system" fn received(
    env: Raw,
    _class: Raw,
    player: i64,
    item: i32,
    id: i32,
    bytes: Raw,
    from: i32,
    size: i32,
) -> u8 {
    let is_wanted = call(env, false, |env| {
        let stage = Stage::find(player)?;
        // SAFETY: Kotlin passes an array of bytes.
        let bytes = unsafe { read(env, bytes, from, size) }?;
        Some(stage.deliver(note(item, id, bytes)?))
    });
    u8::from(is_wanted)
}

/// The same with a direct buffer, as the network of the system fills it.
extern "system" fn received_buffer(
    env: Raw,
    _class: Raw,
    player: i64,
    item: i32,
    id: i32,
    buffer: Raw,
    from: i32,
    size: i32,
) -> u8 {
    let is_wanted = call(env, false, |env| {
        let stage = Stage::find(player)?;
        // SAFETY: Kotlin passes a buffer, and does not touch it before this returns.
        let bytes = unsafe { copy(env, buffer, from, size) }?;
        Some(stage.deliver(note(item, id, bytes)?))
    });
    u8::from(is_wanted)
}

/// The same on the thread of the network, which must not wait. False if there is too much of
/// it already, too.
extern "system" fn offered(
    env: Raw,
    _class: Raw,
    player: i64,
    item: i32,
    id: i32,
    buffer: Raw,
    from: i32,
    size: i32,
) -> u8 {
    let is_taken = call(env, false, |env| {
        let stage = Stage::find(player)?;
        // SAFETY: Kotlin passes a buffer, and does not touch it before this returns.
        let bytes = unsafe { copy(env, buffer, from, size) }?;
        Some(stage.offer(note(item, id, bytes)?))
    });
    u8::from(is_taken)
}

/// # Safety
/// `buffer` is a direct buffer, and nobody writes into it before this returns.
unsafe fn copy(env: Env<'_>, buffer: Raw, from: i32, size: i32) -> Option<Vec<u8>> {
    let (from, size) = (usize::try_from(from).ok()?, usize::try_from(size).ok()?);
    // SAFETY: As above.
    let bytes = unsafe { env.memory(Local::new(buffer)?, from, size) }?;
    Some(bytes.to_vec())
}

fn note(item: i32, id: i32, bytes: Vec<u8>) -> Option<Note> {
    let (item, id) = (u32::try_from(item).ok()?, u32::try_from(id).ok()?);
    Some(Note::Received { item, id, bytes })
}

/// Hear from the display on this thread, which has a loop of Android.
extern "system" fn watch_display(_env: Raw, _class: Raw) {
    contain(display::watch);
}

/// Show the pictures on this surface, or on none. This returns when the last one is free.
extern "system" fn show_on(env: Raw, _class: Raw, player: i64, surface: Raw) {
    call(env, (), |env| {
        // SAFETY: Kotlin passes a `Surface` or null.
        let window = unsafe { Local::new(surface).and_then(|_| Window::new(env.raw(), surface)) };
        Stage::find(player)?.show_on(window);
        Some(())
    });
}

/// Where playback is after the command with this number, in nanoseconds.
extern "system" fn position(env: Raw, _class: Raw, player: i64, number: i32) -> i64 {
    call(env, UNKNOWN, |_| {
        let number = u32::try_from(number).ok()?;
        let position = Stage::find(player)?.position(number)?;
        Some(nanos(position))
    })
}

/// How far the ad is, and what is loaded, as an array of numbers.
extern "system" fn progress(env: Raw, _class: Raw, player: i64) -> Raw {
    call(env, null_mut(), |env| {
        let progress = Stage::find(player)?.progress();
        env.numbers(&progress).map(Local::raw)
    })
}

/// How it goes with the item that is open, as an array of numbers.
extern "system" fn statistics(env: Raw, _class: Raw, player: i64) -> Raw {
    call(env, null_mut(), |env| {
        let statistics = Stage::find(player)?.statistics();
        env.numbers(&statistics).map(Local::raw)
    })
}

/// The sound goes another way.
extern "system" fn route(env: Raw, _class: Raw, player: i64) {
    call(env, (), |_| {
        Stage::find(player)?.send(Lane::Sound, crate::stage::Note::Route);
        Some(())
    });
}

/// Close a player. Its threads end soon after this.
extern "system" fn close(env: Raw, _class: Raw, player: i64) {
    call(env, (), |_| {
        Stage::close(player);
        Some(())
    });
}

/// Learn what the device can decode.
extern "system" fn decoders(env: Raw, _class: Raw, message: Raw, size: i32) -> u8 {
    let is_fine = call(env, false, |env| {
        // SAFETY: Kotlin passes an array of bytes.
        let message = unsafe { read(env, message, 0, size) }?;
        let is_fine = catalog::learn(&message);
        Stage::wake_all();
        Some(is_fine)
    });
    u8::from(is_fine)
}

/// Whether the device plays files with a MIME type.
extern "system" fn plays(env: Raw, _class: Raw, mime: Raw, size: i32) -> u8 {
    let plays = call(env, false, |env| {
        // SAFETY: Kotlin passes an array of bytes.
        let mime = unsafe { read(env, mime, 0, size) }?;
        Some(choice::plays_file(
            catalog::wait()?,
            str::from_utf8(&mime).ok()?,
        ))
    });
    u8::from(plays)
}

/// Whether the add-on with FFmpeg is in the app and fits.
extern "system" fn has_ffmpeg(env: Raw, _class: Raw) -> u8 {
    u8::from(call(env, false, |_| Some(ffmpeg::library().is_some())))
}

/// The addresses and titles in a list from this address. Null if it is no list.
extern "system" fn playlist(
    env: Raw,
    _class: Raw,
    text: Raw,
    size: i32,
    address: Raw,
    length: i32,
) -> Raw {
    call(env, null_mut(), |env| {
        // SAFETY: Kotlin passes two arrays of bytes.
        let (text, address) =
            unsafe { (read(env, text, 0, size)?, read(env, address, 0, length)?) };
        let entries = list::read(&text, str::from_utf8(&address).ok()?)?;
        env.bytes(&wire::list(&entries)).map(Local::raw)
    })
}

/// Open a download. Zero if its state is of no use.
extern "system" fn open_download(env: Raw, _class: Raw, message: Raw, size: i32) -> i64 {
    call(env, 0, |env| {
        // SAFETY: Kotlin passes an array of bytes.
        let origin = unsafe { read(env, message, 0, size) }?;
        download::open(Origin::read(&origin)?)
    })
}

/// Tell a download something, or ask it. Null if nobody has understood that.
extern "system" fn ask_download(
    env: Raw,
    _class: Raw,
    number: i64,
    message: Raw,
    size: i32,
) -> Raw {
    call(env, null_mut(), |env| {
        // SAFETY: Kotlin passes an array of bytes.
        let question = unsafe { read(env, message, 0, size) }?;
        let plays =
            |format: &str| catalog::wait().is_none_or(|device| choice::plays(device, format));
        let answer = download::ask(number, Question::read(&question)?, plays)?;
        env.bytes(&answer.write()).map(Local::raw)
    })
}

/// Forget a download. Its files stay.
extern "system" fn close_download(env: Raw, _class: Raw, number: i64) {
    call(env, (), |_| {
        download::close(number);
        Some(())
    });
}

/// Wait until no player uses this surface any more, so that it can go away.
extern "system" fn await_free(env: Raw, _class: Raw, surface: Raw) -> u8 {
    const PATIENCE: Duration = Duration::from_millis(500);
    let is_free = call(env, false, |env| {
        // SAFETY: Kotlin passes a `Surface`.
        let window = unsafe { Window::new(env.raw(), Local::new(surface)?.raw()) }?;
        Some(window::is_free(&window, None, PATIENCE))
    });
    u8::from(is_free)
}

/// Copy a part of an array.
///
/// # Safety
/// It is null or an array of bytes.
unsafe fn read(env: Env<'_>, array: Raw, from: i32, size: i32) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    // SAFETY: The caller vouches for it.
    let array = unsafe { Bytes::new(Local::new(array)?) };
    let (from, size) = (usize::try_from(from).ok()?, usize::try_from(size).ok()?);
    env.read(array, from, size, &mut bytes).then_some(bytes)
}
