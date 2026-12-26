//! Reads a file, and has the system decode the buffers that were made from it.
#![expect(unsafe_code, reason = "calls system frameworks")]

use super::super::{Buffers, SampleBuffer, system::*};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{Arc, PoisonError, RwLock},
};
use xvp_core::{
    file::{File, Kind, Opening, Step, Track},
    time::{Time, Timescale},
};
use xvp_native::playback::{Format, Packet, Piece};

/// An `AudioBuffer`.
#[repr(C)]
struct Buffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

/// An `AudioBufferList` with one buffer.
#[repr(C)]
struct List {
    count: u32,
    one: Buffer,
}

/// A `CGSize`.
#[repr(C)]
struct Size {
    width: f64,
    height: f64,
}

/// An `AudioFormatListItem`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Layer {
    basic: Basic,
    layout: u32,
}

unsafe extern "C" {
    fn CFRelease(object: Pointer);
    fn CMSampleBufferGetFormatDescription(sample: Pointer) -> Pointer;
    fn CMSampleBufferGetNumSamples(sample: Pointer) -> isize;
    fn CMSampleBufferGetImageBuffer(sample: *mut c_void) -> *mut c_void;
    fn CMSampleBufferGetDataBuffer(sample: Pointer) -> Pointer;
    fn CMSampleBufferGetPresentationTimeStamp(sample: Pointer) -> Moment;
    fn CMSampleBufferGetOutputPresentationTimeStamp(sample: Pointer) -> Moment;
    fn CMSampleBufferGetDuration(sample: Pointer) -> Moment;
    fn CMSampleBufferGetOutputDuration(sample: Pointer) -> Moment;
    fn CMSampleBufferGetAudioStreamPacketDescriptionsPtr(
        sample: Pointer,
        packets: *mut *const Packed,
        size: *mut usize,
    ) -> i32;
    fn CMTimeGetSeconds(time: Moment) -> f64;
    fn CMSampleBufferGetSampleAttachmentsArray(sample: Pointer, create: u8) -> Pointer;
    fn CMGetAttachment(bearer: Pointer, name: Constant, mode: *mut u32) -> Pointer;
    fn CMBlockBufferGetDataPointer(
        block: Pointer,
        offset: usize,
        length: *mut usize,
        total: *mut usize,
        out: *mut *const u8,
    ) -> i32;
    fn CMFormatDescriptionGetMediaSubType(description: Pointer) -> u32;
    fn CMVideoFormatDescriptionGetPresentationDimensions(
        description: Pointer,
        shape: u8,
        crop: u8,
    ) -> Size;
    fn CMFormatDescriptionGetExtension(description: Pointer, name: Constant) -> Pointer;
    fn CMAudioFormatDescriptionGetFormatList(
        description: Pointer,
        size: *mut usize,
    ) -> *const Layer;
    fn CFArrayGetValueAtIndex(array: Pointer, index: isize) -> Pointer;
    fn CFDictionaryGetValue(dictionary: Pointer, name: Pointer) -> Pointer;
    fn CFDataGetBytePtr(data: Pointer) -> *const u8;
    fn CFDataGetLength(data: Pointer) -> isize;
    fn CFEqual(one: Pointer, other: Pointer) -> u8;
    fn CMBlockBufferGetDataLength(block: Pointer) -> usize;
    fn CMBlockBufferCopyDataBytes(
        block: Pointer,
        offset: usize,
        size: usize,
        out: *mut c_void,
    ) -> i32;
    fn CMAudioFormatDescriptionGetStreamBasicDescription(description: Pointer) -> *const Basic;
    fn CMAudioFormatDescriptionGetRichestDecodableFormat(description: Pointer) -> *const Basic;
    fn CMAudioFormatDescriptionGetMagicCookie(
        description: Pointer,
        size: *mut usize,
    ) -> *const c_void;
    fn VTDecompressionSessionCreate(
        allocator: Pointer,
        description: Pointer,
        specification: Pointer,
        attributes: Pointer,
        callback: *const Callback,
        out: *mut Pointer,
    ) -> i32;
    fn VTDecompressionSessionDecodeFrame(
        session: Pointer,
        sample: Pointer,
        flags: u32,
        owner: *mut c_void,
        info: *mut u32,
    ) -> i32;
    fn VTDecompressionSessionFinishDelayedFrames(session: Pointer) -> i32;
    fn VTDecompressionSessionWaitForAsynchronousFrames(session: Pointer) -> i32;
    fn VTDecompressionSessionInvalidate(session: Pointer);
    fn CVPixelBufferLockBaseAddress(picture: *mut c_void, flags: usize) -> i32;
    fn CVPixelBufferUnlockBaseAddress(picture: *mut c_void, flags: usize) -> i32;
    fn CVPixelBufferGetBaseAddressOfPlane(picture: *mut c_void, plane: usize) -> *mut u8;
    fn CVPixelBufferGetBytesPerRowOfPlane(picture: *mut c_void, plane: usize) -> usize;
    fn CVPixelBufferGetWidth(picture: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(picture: *mut c_void) -> usize;
    fn CVPixelBufferGetPixelFormatType(picture: *mut c_void) -> u32;
    fn AudioConverterNew(from: *const Basic, to: *const Basic, out: *mut Pointer) -> i32;
    fn AudioConverterSetProperty(
        converter: Pointer,
        property: u32,
        size: u32,
        value: *const c_void,
    ) -> i32;
    fn AudioConverterFillComplexBuffer(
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
    fn AudioConverterDispose(converter: Pointer) -> i32;
}

/// Open a file that lies in memory.
pub fn open(bytes: &[u8]) -> Option<File> {
    let mut opening = Opening::new(bytes.len() as u64);
    opening.nearby();
    opening.equipped();
    let mut step = opening.start();
    loop {
        match step {
            Step::Read { offset, count } => {
                step = opening.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(file) => return file,
        }
    }
}

/// All packets of a track, in decoding order. They share the file.
pub fn packets(whole: &Arc<Vec<u8>>, file: &File, index: usize) -> Vec<Packet> {
    let track = file.about().tracks[index].clone();
    let clock = Timescale::new(track.scale).unwrap();
    let format = Arc::new(Format { number: 1, track });
    let mut cursor = file.seek(index, f64::MIN).unwrap();
    let mut packets = Vec::new();
    loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => {
                cursor.provide(&whole[offset as usize..][..count]);
            }
            Step::Done(None) => break,
            Step::Done(Some(sample)) => {
                assert!(!sample.more, "these clips have whole packets");
                let present = clock.time(sample.time);
                packets.push(Packet {
                    format: format.clone(),
                    data: Piece {
                        whole: whole.clone(),
                        offset: sample.offset as usize,
                        size: sample.size as usize,
                    },
                    decode: present,
                    present,
                    duration: clock.time(sample.time + sample.duration as i64) - present,
                    key: sample.key,
                    shown: true,
                    fresh: packets.is_empty(),
                    at_once: false,
                });
            }
        }
    }
    // A picture is decoded before all that follow it in the file are shown.
    let mut first = Time::MAX;
    for packet in packets.iter_mut().rev() {
        first = first.min(packet.present);
        packet.decode = first;
    }
    packets
}

/// The first track of a kind in a file.
pub fn first(bytes: Vec<u8>, kind: Kind) -> Vec<Packet> {
    let file = open(&bytes).expect("a reader knows this file");
    let tracks = &file.about().tracks;
    let index = tracks.iter().position(|track| track.kind == kind).unwrap();
    packets(&Arc::new(bytes), &file, index)
}

/// The same packets with a track that is described differently.
pub fn as_track(packets: &[Packet], change: impl FnOnce(&mut Track)) -> Vec<Packet> {
    let mut track = packets[0].format.track.clone();
    change(&mut track);
    let format = Arc::new(Format { number: 2, track });
    let mut packets = packets.to_vec();
    for packet in &mut packets {
        packet.format = format.clone();
    }
    packets
}

/// Wrap everything, with as much in each buffer as belongs together.
pub fn wrap(packets: &[Packet]) -> Vec<Made> {
    let mut buffers = Buffers::default();
    let mut made = Vec::new();
    let mut rest = packets;
    while !rest.is_empty() {
        let count = (1..rest.len())
            .find(|&count| !buffers.joins(&rest[..count], &rest[count]))
            .unwrap_or(rest.len());
        let (held, tail) = rest.split_at(count);
        made.push(Made(buffers.wrap(held).expect("the system takes it")));
        rest = tail;
    }
    made
}

/// A finished buffer, to look at it.
pub struct Made(pub SampleBuffer);

impl Made {
    pub fn raw(&self) -> Pointer {
        self.0.0.raw()
    }

    /// From when to when it lasts, in seconds.
    pub fn span(&self) -> (f64, f64) {
        // SAFETY: It is a sample buffer.
        unsafe {
            let start = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(self.raw()));
            let length = CMTimeGetSeconds(CMSampleBufferGetDuration(self.raw()));
            (start, start + length)
        }
    }

    /// The same after cutting what nobody hears.
    pub fn heard(&self) -> (f64, f64) {
        // SAFETY: It is a sample buffer.
        unsafe {
            let start = CMTimeGetSeconds(CMSampleBufferGetOutputPresentationTimeStamp(self.raw()));
            let length = CMTimeGetSeconds(CMSampleBufferGetOutputDuration(self.raw()));
            (start, start + length)
        }
    }

    /// What the system is told about the only picture.
    pub fn is_marked(&self, name: Constant, value: Constant) -> bool {
        // SAFETY: The buffer has one sample with a dictionary, if it has any.
        unsafe {
            let marks = CMSampleBufferGetSampleAttachmentsArray(self.raw(), 0);
            !marks.is_null()
                && CFDictionaryGetValue(CFArrayGetValueAtIndex(marks, 0), name.pointer())
                    == value.pointer()
        }
    }

    /// Whether it is there for more than the decoder.
    pub fn is_shown(&self) -> bool {
        !self.is_marked(kCMSampleAttachmentKey_DoNotDisplay, kCFBooleanTrue)
    }

    /// Whether the decoder begins anew.
    pub fn resets(&self) -> bool {
        let name = kCMSampleBufferAttachmentKey_ResetDecoderBeforeDecoding;
        // SAFETY: It is a sample buffer.
        unsafe { !CMGetAttachment(self.raw(), name, null_mut()).is_null() }
    }

    pub fn count(&self) -> usize {
        // SAFETY: It is a sample buffer.
        unsafe { CMSampleBufferGetNumSamples(self.raw()) as usize }
    }

    /// A copy of the media.
    pub fn bytes(&self) -> Vec<u8> {
        // SAFETY: The buffer has a block, and there is room for all of it.
        unsafe {
            let block = CMSampleBufferGetDataBuffer(self.raw());
            let mut bytes = vec![0; CMBlockBufferGetDataLength(block)];
            let out = bytes.as_mut_ptr().cast();
            assert_eq!(CMBlockBufferCopyDataBytes(block, 0, bytes.len(), out), 0);
            bytes
        }
    }

    /// The brightness of each sample, line by line, if the buffer has a decoded picture of
    /// eight bits.
    pub fn light(&self) -> Option<Vec<u8>> {
        // SAFETY: The picture belongs to the buffer, and is locked while its rows are read.
        unsafe {
            let picture = CMSampleBufferGetImageBuffer(self.raw().cast_mut());
            if picture.is_null() {
                return None;
            }
            let format = CVPixelBufferGetPixelFormatType(picture).to_be_bytes();
            assert!(matches!(&format, b"420v" | b"420f"), "{format:?}");
            let (width, height) = (
                CVPixelBufferGetWidth(picture),
                CVPixelBufferGetHeight(picture),
            );
            CVPixelBufferLockBaseAddress(picture, 1);
            let start = CVPixelBufferGetBaseAddressOfPlane(picture, 0);
            let row = CVPixelBufferGetBytesPerRowOfPlane(picture, 0);
            let lines = (0..height).map(|y| std::slice::from_raw_parts(start.add(y * row), width));
            let light = lines.flatten().copied().collect();
            CVPixelBufferUnlockBaseAddress(picture, 1);
            Some(light)
        }
    }

    /// Width and height with square samples.
    pub fn shape(&self) -> (usize, usize) {
        // SAFETY: It is a description of pictures.
        let size =
            unsafe { CMVideoFormatDescriptionGetPresentationDimensions(self.description(), 1, 1) };
        (size.width as usize, size.height as usize)
    }

    /// Where the media starts, and how much of it lies there.
    pub fn place(&self) -> (*const u8, usize) {
        let (mut start, mut size) = (null(), 0);
        // SAFETY: The buffer has a block, which outlives the call.
        unsafe {
            let block = CMSampleBufferGetDataBuffer(self.raw());
            CMBlockBufferGetDataPointer(block, 0, &mut size, null_mut(), &mut start);
        }
        (start, size)
    }

    /// The codec.
    pub fn codec(&self) -> [u8; 4] {
        // SAFETY: It is a description.
        unsafe { CMFormatDescriptionGetMediaSubType(self.description()) }.to_be_bytes()
    }

    /// Width and height of the pictures.
    pub fn size(&self) -> (usize, usize) {
        // SAFETY: It is a description of pictures.
        let size =
            unsafe { CMVideoFormatDescriptionGetPresentationDimensions(self.description(), 0, 0) };
        (size.width as usize, size.height as usize)
    }

    /// Whether the description says this.
    pub fn says(&self, name: Constant, value: &impl Object) -> bool {
        // SAFETY: Both are alive, and any objects can be compared.
        unsafe {
            let found = CMFormatDescriptionGetExtension(self.description(), name);
            !found.is_null() && CFEqual(found, value.pointer()) != 0
        }
    }

    /// A box of the description.
    pub fn atom(&self, name: &str) -> Option<Vec<u8>> {
        let atoms = kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms;
        let name = text(name)?;
        // SAFETY: The list has bytes, which are copied while the description is alive.
        unsafe {
            let atoms = CMFormatDescriptionGetExtension(self.description(), atoms);
            if atoms.is_null() {
                return None;
            }
            let data = CFDictionaryGetValue(atoms, name.pointer());
            if data.is_null() {
                return None;
            }
            let size = CFDataGetLength(data) as usize;
            Some(std::slice::from_raw_parts(CFDataGetBytePtr(data), size).to_vec())
        }
    }

    /// Codec, rate, channels and layout of sound, the best first.
    pub fn layers(&self) -> Vec<([u8; 4], u32, u32, u32)> {
        let mut size = 0;
        // SAFETY: The list belongs to the description, which is alive.
        unsafe {
            let list = CMAudioFormatDescriptionGetFormatList(self.description(), &mut size);
            if list.is_null() {
                return Vec::new();
            }
            std::slice::from_raw_parts(list, size / size_of::<Layer>())
                .iter()
                .map(|Layer { basic, layout }| {
                    let codec = basic.id.to_be_bytes();
                    (codec, basic.rate as u32, basic.channels, layout >> 16)
                })
                .collect()
        }
    }

    fn description(&self) -> Pointer {
        // SAFETY: It is a sample buffer, which keeps its description alive.
        unsafe { CMSampleBufferGetFormatDescription(self.raw()) }
    }

    fn packets(&self) -> Vec<(i64, u32, u32)> {
        let (mut packets, mut size) = (null(), 0);
        // SAFETY: The list belongs to the buffer and is read before it can go away.
        unsafe {
            let sample = self.raw();
            CMSampleBufferGetAudioStreamPacketDescriptionsPtr(sample, &mut packets, &mut size);
            if packets.is_null() {
                return Vec::new();
            }
            std::slice::from_raw_parts(packets, size / size_of::<Packed>())
                .iter()
                .map(|packet| (packet.offset, packet.frames, packet.size))
                .collect()
        }
    }
}

/// A picture that came out of a decoder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub time: f64,
    pub size: (usize, usize),
    pub format: [u8; 4],
    /// All samples of the first plane added up, if it has eight bits.
    pub light: u64,
}

unsafe extern "C" fn shown(
    owner: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: u32,
    picture: Pointer,
    present: Moment,
    _: Moment,
) {
    // SAFETY: The owner is the list in `pictures`, which waits for the last call. The
    // system calls this for one picture after the other.
    let list = unsafe { &mut *owner.cast::<Vec<Result<Shown, i32>>>() };
    if status != 0 || picture.is_null() {
        list.push(Err(status));
        return;
    }
    let picture = picture.cast_mut();
    // SAFETY: The picture is alive during this call, and locked while its rows are read.
    unsafe {
        let size = (
            CVPixelBufferGetWidth(picture),
            CVPixelBufferGetHeight(picture),
        );
        let format = CVPixelBufferGetPixelFormatType(picture).to_be_bytes();
        CVPixelBufferLockBaseAddress(picture, 1);
        let mut light = 0;
        if format == *b"420v" || format == *b"420f" {
            let start = CVPixelBufferGetBaseAddressOfPlane(picture, 0);
            let row = CVPixelBufferGetBytesPerRowOfPlane(picture, 0);
            for y in 0..size.1 {
                let line = std::slice::from_raw_parts(start.add(y * row), size.0);
                light += line.iter().map(|&byte| u64::from(byte)).sum::<u64>();
            }
        }
        CVPixelBufferUnlockBaseAddress(picture, 1);
        list.push(Ok(Shown {
            time: CMTimeGetSeconds(present),
            size,
            format,
            light,
        }));
    }
}

/// Held for writing while a decoder is asked for that a virtual Mac promises and does
/// not have. There, that breaks whatever else is decoded at the time.
pub static ALONE: RwLock<()> = RwLock::new(());

/// Decode pictures. The error is the one of the system.
pub fn pictures(made: &[Made]) -> Result<Vec<Shown>, i32> {
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    decode(made)
}

/// The same for a test that holds `ALONE`.
pub fn decode(made: &[Made]) -> Result<Vec<Shown>, i32> {
    let mut list: Vec<Result<Shown, i32>> = Vec::new();
    let callback = Callback {
        function: shown,
        owner: (&raw mut list).cast(),
    };
    let mut session = null();
    // SAFETY: All buffers have one description. The list outlives the session, which has
    // called back for the last time when the wait is over.
    unsafe {
        let description = made[0].description();
        let status = VTDecompressionSessionCreate(
            null(),
            description,
            null(),
            null(),
            &callback,
            &mut session,
        );
        if status != 0 {
            return Err(status);
        }
        let mut worst = 0;
        for made in made {
            let status =
                VTDecompressionSessionDecodeFrame(session, made.raw(), 0, null_mut(), null_mut());
            if status != 0 {
                worst = status;
            }
        }
        VTDecompressionSessionFinishDelayedFrames(session);
        VTDecompressionSessionWaitForAsynchronousFrames(session);
        VTDecompressionSessionInvalidate(session);
        CFRelease(session);
        if worst != 0 {
            return Err(worst);
        }
    }
    list.into_iter().collect()
}

/// What a converter still has to read.
struct Supply {
    parts: Vec<(Vec<u8>, u32, u32)>,
    next: usize,
    packed: Packed,
    plain: bool,
}

const DRY: i32 = 1;

unsafe extern "C" fn supply(
    _: Pointer,
    count: *mut u32,
    out: *mut List,
    descriptions: *mut *const Packed,
    owner: *mut c_void,
) -> i32 {
    // SAFETY: The owner is the supply in `sound`, and the converter lends the rest. It
    // reads each part before it asks for the next one.
    unsafe {
        let supply = &mut *owner.cast::<Supply>();
        let Some((bytes, frames, packets)) = supply.parts.get(supply.next) else {
            *count = 0;
            // Without an error, the converter also hands out what it has left.
            return if supply.plain { 0 } else { DRY };
        };
        supply.next += 1;
        supply.packed = Packed {
            offset: 0,
            frames: *frames,
            size: bytes.len() as u32,
        };
        *count = *packets;
        (*out).one.size = bytes.len() as u32;
        (*out).one.data = bytes.as_ptr().cast_mut().cast();
        if !descriptions.is_null() {
            *descriptions = if supply.plain { null() } else { &supply.packed };
        }
    }
    0
}

/// Sound that came out of a decoder.
pub struct Heard {
    pub rate: f64,
    pub channels: usize,
    /// One sample of each channel after the other.
    pub samples: Vec<f32>,
}

impl Heard {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    /// How loud a tone is in the middle of a channel, from 0 to 1.
    pub fn tone(&self, channel: usize, hertz: f64) -> f64 {
        let count = self.frames();
        let part = count / 4..count * 3 / 4;
        let length = part.len() as f64;
        let turn = std::f64::consts::TAU * hertz / self.rate;
        let (mut across, mut up) = (0., 0.);
        for at in part {
            let value = f64::from(self.samples[at * self.channels + channel]);
            let (sin, cos) = (turn * at as f64).sin_cos();
            across += value * cos;
            up += value * sin;
        }
        2. * across.hypot(up) / length
    }
}

/// Decode sound, from what the buffers say about it.
pub fn sound(made: &[Made]) -> Result<Heard, i32> {
    let description = made[0].description();
    let mut supply_of = Supply {
        parts: Vec::new(),
        next: 0,
        packed: Packed {
            offset: 0,
            frames: 0,
            size: 0,
        },
        plain: false,
    };
    // SAFETY: The description belongs to the first buffer.
    let (basic, rich) = unsafe {
        let basic = *CMAudioFormatDescriptionGetStreamBasicDescription(description);
        let rich = CMAudioFormatDescriptionGetRichestDecodableFormat(description);
        (basic, rich.as_ref().map_or(basic, |rich| *rich))
    };
    supply_of.plain = basic.bytes_per_packet > 0;
    for made in made {
        let bytes = made.bytes();
        if supply_of.plain {
            let count = made.count() as u32;
            supply_of.parts.push((bytes, 0, count));
        } else {
            for (offset, frames, size) in made.packets() {
                let part = bytes[offset as usize..][..size as usize].to_vec();
                supply_of.parts.push((part, frames, 1));
            }
        }
    }
    let channels = rich.channels;
    let float = Basic {
        rate: rich.rate,
        flags: 1 | 8,
        bytes_per_packet: 4 * channels,
        frames_per_packet: 1,
        bytes_per_frame: 4 * channels,
        channels,
        bits: 32,
        ..Basic::new(code(b"lpcm"))
    };
    let mut samples = Vec::new();
    // SAFETY: The converter reads the supply until it is disposed of, and writes no more
    // than the room that it is told.
    unsafe {
        let mut converter = null();
        let status = AudioConverterNew(&rich, &float, &mut converter);
        if status != 0 {
            return Err(status);
        }
        let mut size = 0;
        let cookie = CMAudioFormatDescriptionGetMagicCookie(description, &mut size);
        if size > 0 {
            let property = code(b"dmgc");
            AudioConverterSetProperty(converter, property, size as u32, cookie);
        }
        const ROOM: usize = 8192;
        let mut block = vec![0_f32; ROOM * channels as usize];
        let status = loop {
            let mut count = ROOM as u32;
            let one = Buffer {
                channels,
                size: (block.len() * 4) as u32,
                data: block.as_mut_ptr().cast(),
            };
            let mut out = List { count: 1, one };
            let status = AudioConverterFillComplexBuffer(
                converter,
                supply,
                (&raw mut supply_of).cast(),
                &mut count,
                &mut out,
                null_mut(),
            );
            samples.extend(&block[..count as usize * channels as usize]);
            if status != 0 || count == 0 {
                break status;
            }
        };
        AudioConverterDispose(converter);
        if status != 0 && status != DRY {
            return Err(status);
        }
    }
    Ok(Heard {
        rate: rich.rate,
        channels: channels as usize,
        samples,
    })
}
