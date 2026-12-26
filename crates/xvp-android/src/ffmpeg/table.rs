//! The other side of `ffmpeg/xvp_ffmpeg.h`, line by line. The comments are there.

use std::ffi::{c_char, c_void};

pub const VERSION: u32 = 1;
pub const NO_TIME: i64 = i64::MIN;

pub const OK: i32 = 0;
pub const END: i32 = 1;
pub const AGAIN: i32 = 2;
pub const DAMAGED: i32 = -1;
pub const UNSUPPORTED: i32 = -2;
pub const NO_BYTES: i32 = -3;
pub const NO_MEMORY: i32 = -4;

pub const VIDEO: i32 = 0;
pub const AUDIO: i32 = 1;
pub const TEXT: i32 = 2;

pub const DEFAULT: i32 = 1;
pub const FORCED: i32 = 2;
pub const DESCRIPTION: i32 = 4;
pub const COVER: i32 = 8;

#[repr(C)]
pub struct Bytes {
    pub owner: *mut c_void,
    pub read: unsafe extern "C" fn(*mut c_void, *mut u8, i32) -> i32,
    pub seek: unsafe extern "C" fn(*mut c_void, i64) -> i32,
    pub size: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Format {
    pub codec: *const c_char,
    pub config: *const u8,
    pub bit_rate: i64,
    pub speakers: u64,
    pub config_size: i32,
    pub tag: u32,
    pub profile: i32,
    pub level: i32,
    pub width: i32,
    pub height: i32,
    pub sample_rate: i32,
    pub channels: i32,
    pub block: i32,
    pub frame: i32,
    pub coded_bits: i32,
    pub raw_bits: i32,
    pub colors: [i32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Track {
    pub format: Format,
    pub language: *const c_char,
    pub title: *const c_char,
    pub start: i64,
    pub length: i64,
    pub kind: i32,
    pub flags: i32,
    pub matrix: [i32; 4],
    pub aspect: [i32; 2],
    pub rate: [i32; 2],
    pub tick: [i32; 2],
    pub dolby: [i32; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct File {
    pub format: *const c_char,
    pub start: i64,
    pub length: i64,
    pub tracks: i32,
    pub chapters: i32,
}

#[repr(C)]
pub struct Chapter {
    pub start: i64,
    pub end: i64,
    pub title: *const c_char,
}

#[repr(C)]
pub struct Tag {
    pub place: *const c_void,
    pub key: *const c_char,
    pub value: *const c_char,
}

#[repr(C)]
pub struct Packet {
    pub bytes: *const u8,
    pub present: i64,
    pub decode: i64,
    pub length: i64,
    pub size: i32,
    pub track: i32,
    pub is_key: i32,
}

#[repr(C)]
#[derive(Default)]
pub struct Sound {
    pub time: i64,
    pub speakers: u64,
    pub rate: i32,
    pub channels: i32,
    pub length: i32,
    pub is_float: i32,
}

#[repr(C)]
#[derive(Default)]
pub struct Picture {
    pub time: i64,
    pub width: i32,
    pub height: i32,
    pub aspect: [i32; 2],
    pub colors: [i32; 4],
}

/// A reader that is open, as only the library knows it.
#[repr(C)]
pub struct Reader {
    _hidden: [u8; 0],
}

/// The same for a decoder.
#[repr(C)]
pub struct Decoder {
    _hidden: [u8; 0],
}

type Text = *const c_char;

#[repr(C)]
pub struct Table {
    pub version: unsafe extern "C" fn() -> Text,
    pub decodes: unsafe extern "C" fn(Text) -> i32,
    pub reads: unsafe extern "C" fn(Text) -> i32,

    pub open: unsafe extern "C" fn(*const Bytes, *mut *mut Reader, *mut File) -> i32,
    pub track: unsafe extern "C" fn(*mut Reader, i32, *mut Track) -> i32,
    pub chapter: unsafe extern "C" fn(*mut Reader, i32, *mut Chapter) -> i32,
    pub tag: unsafe extern "C" fn(*mut Reader, i32, *mut Tag) -> i32,
    pub cover: unsafe extern "C" fn(*mut Reader, i32, *mut *const u8, *mut i32) -> i32,
    pub select: unsafe extern "C" fn(*mut Reader, *const u8, i32),
    pub next: unsafe extern "C" fn(*mut Reader, *mut Packet) -> i32,
    pub seek: unsafe extern "C" fn(*mut Reader, i32, i64) -> i32,
    pub close: unsafe extern "C" fn(*mut Reader),

    pub begin: unsafe extern "C" fn(*const Format, i32, *mut *mut Decoder) -> i32,
    pub send: unsafe extern "C" fn(*mut Decoder, *const u8, i32, i64, i32) -> i32,
    pub sound: unsafe extern "C" fn(*mut Decoder, *mut Sound) -> i32,
    pub samples: unsafe extern "C" fn(*mut Decoder, *mut u8, i64) -> i32,
    pub picture: unsafe extern "C" fn(*mut Decoder, *mut Picture) -> i32,
    pub planes: unsafe extern "C" fn(*mut Decoder, *const *mut u8, *const i32) -> i32,
    pub forget: unsafe extern "C" fn(*mut Decoder),
    pub end: unsafe extern "C" fn(*mut Decoder),
}

/// The function that gives out the table.
pub type Entry = unsafe extern "C" fn(u32) -> *const Table;

// The header has the same numbers.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Bytes>() == 32);
    assert!(size_of::<Format>() == 96);
    assert!(size_of::<Track>() == 200);
    assert!(size_of::<File>() == 32);
    assert!(size_of::<Chapter>() == 24);
    assert!(size_of::<Tag>() == 24);
    assert!(size_of::<Packet>() == 48);
    assert!(size_of::<Sound>() == 32);
    assert!(size_of::<Picture>() == 40);
    assert!(size_of::<Table>() == 20 * 8);
};
