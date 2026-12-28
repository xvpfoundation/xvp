//! A packet at a time through the system AAC decoder.
use super::{Basic, Description, Owned, Packed, Pointer, code};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

/// An `AudioBuffer`.
#[repr(C)]
pub(crate) struct Buffer {
    pub channels: u32,
    pub size: u32,
    pub data: *mut c_void,
}

/// An `AudioBufferList` with one buffer.
#[repr(C)]
pub(crate) struct List {
    pub count: u32,
    pub one: Buffer,
}

unsafe extern "C" {
    pub(crate) fn CMAudioFormatDescriptionGetMagicCookie(
        description: Pointer,
        size: *mut usize,
    ) -> *const c_void;
    pub(crate) fn AudioConverterNew(from: *const Basic, to: *const Basic, out: *mut Pointer)
    -> i32;
    pub(crate) fn AudioConverterSetProperty(
        converter: Pointer,
        property: u32,
        size: u32,
        value: *const c_void,
    ) -> i32;
    pub(crate) fn AudioConverterFillComplexBuffer(
        converter: Pointer,
        supply: unsafe extern "C" fn(
            Pointer,
            *mut u32,
            *mut List,
            *mut *const Packed,
            *mut c_void,
        ) -> i32,
        owner: *mut c_void,
        packets: *mut u32,
        out: *mut List,
        descriptions: *mut Packed,
    ) -> i32;
    pub(crate) fn AudioConverterDispose(converter: Pointer) -> i32;
}

/// An AAC decoder and the format of its interleaved output.
pub struct Converter {
    raw: Pointer,
    pub description: Owned<Description>,
    pub channels: usize,
    pub rate: u32,
    input: Box<Input>,
}

// SAFETY: The player moves between queues but uses its converter serially.
unsafe impl Send for Converter {}

impl Drop for Converter {
    fn drop(&mut self) {
        // SAFETY: This is the only owner, and no call outlives it.
        unsafe { AudioConverterDispose(self.raw) };
    }
}

// Audio Toolbox can keep the bytes and their description until the next callback.
struct Input {
    data: Vec<u8>,
    packet: Packed,
}

struct Request<'a> {
    input: &'a mut Input,
    packet: Option<&'a [u8]>,
}

unsafe extern "C" fn supply(
    _: Pointer,
    count: *mut u32,
    out: *mut List,
    descriptions: *mut *const Packed,
    owner: *mut c_void,
) -> i32 {
    // SAFETY: The converter supplies a list with one buffer and the input in decode.
    unsafe {
        let request = &mut *owner.cast::<Request<'_>>();
        let Some(packet) = request.packet.take() else {
            *count = 0;
            return 1;
        };
        let input = &mut request.input;
        input.data.clear();
        input.data.extend_from_slice(packet);
        input.packet.size = packet.len() as u32;
        *count = 1;
        (*out).one.size = input.packet.size;
        (*out).one.data = input.data.as_mut_ptr().cast();
        if !descriptions.is_null() {
            *descriptions = &input.packet;
        }
    }
    0
}

impl Converter {
    pub fn new(from: &Basic, source: &Owned<Description>) -> Option<Self> {
        if from.id != code(b"aac ")
            || from.frames_per_packet != 1024
            || !matches!(from.channels, 1 | 2)
            || !(8000. ..=96000.).contains(&from.rate)
        {
            return None;
        }
        let channels = from.channels;
        let plain = Basic {
            rate: from.rate,
            flags: 4 | 8,
            bytes_per_packet: 2 * channels,
            frames_per_packet: 1,
            bytes_per_frame: 2 * channels,
            channels,
            bits: 16,
            ..Basic::new(code(b"lpcm"))
        };
        let description = Owned::<Description>::sound(&plain, &[], &[])?;
        let mut raw = null();
        // SAFETY: The two formats and source are live until the converter has copied
        // their contents. It is owned from the moment creation succeeds.
        unsafe {
            if AudioConverterNew(from, &plain, &mut raw) != 0 {
                return None;
            }
            let decoder = Self {
                raw,
                description,
                channels: channels as usize,
                rate: plain.rate as u32,
                input: Box::new(Input {
                    data: Vec::new(),
                    packet: Packed {
                        offset: 0,
                        frames: 0,
                        size: 0,
                    },
                }),
            };
            let mut size = 0;
            let cookie = CMAudioFormatDescriptionGetMagicCookie(source.raw(), &mut size);
            if size > 0
                && AudioConverterSetProperty(raw, code(b"dmgc"), size.try_into().ok()?, cookie) != 0
            {
                return None;
            }
            Some(decoder)
        }
    }

    pub fn decode(&mut self, packet: &[u8], samples: &mut [i16]) -> Option<()> {
        if samples.len() != 1024 * self.channels {
            return None;
        }
        u32::try_from(packet.len()).ok()?;
        let mut request = Request {
            input: &mut self.input,
            packet: Some(packet),
        };
        let mut count = 1024;
        let one = Buffer {
            channels: self.channels as u32,
            size: std::mem::size_of_val(samples) as u32,
            data: samples.as_mut_ptr().cast(),
        };
        let mut out = List { count: 1, one };
        // SAFETY: The output holds exactly one packet. The input and its description
        // stay in the converter until it consumes the packet.
        let result = unsafe {
            AudioConverterFillComplexBuffer(
                self.raw,
                supply,
                (&raw mut request).cast(),
                &mut count,
                &mut out,
                null_mut(),
            )
        };
        (result == 0 && count == 1024 && request.packet.is_none()).then_some(())
    }
}
