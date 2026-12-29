//! The few functions of Core Foundation, Core Media, Core Video, Video Toolbox and
//! Audio Toolbox that samples need, declared by hand.
//!
//! The crates `objc2-core-media` and friends declare all of these frameworks. They would
//! add seven dependencies for some forty functions, and their functions are as unsafe to
//! call as these. So the declarations are here and in `pixels`. Outside of the two, only
//! `Frames::turn` is unsafe, which takes a picture from FFmpeg. An object can only be made
//! with its own type, and it is released once.
#![expect(unsafe_code, reason = "calls system frameworks")]

use std::{
    ffi::{CStr, c_char, c_void},
    marker::PhantomData,
    ptr::{NonNull, null, null_mut},
    sync::Arc,
};
use xvp_core::time::{Time, Timescale};
use xvp_native::playback::Piece;

pub(super) mod audio;
mod pixels;
pub(super) mod png;

pub use pixels::{Decoder, Pixels, Turner};

/// An object of the system, or null.
pub type Pointer = *const c_void;
type Status = i32;

/// The class of a [`Owned`] object. Only the type matters, there are no values.
pub enum Text {}
/// Bytes.
pub enum Data {}
/// A number.
pub enum Number {}
/// A list of names and values that can still grow.
pub enum Dictionary {}
/// How to decode a track.
pub enum Description {}
/// Encoded media in memory.
pub enum Block {}
/// Media with its times, encoded or as a decoded picture.
pub enum Sample {}
/// A decoder of pictures.
pub enum Session {}

/// One reference to an object of the system.
pub struct Owned<T> {
    object: NonNull<c_void>,
    class: PhantomData<fn() -> T>,
}

// SAFETY: Core Foundation counts references atomically. An object of these classes is
// complete before it leaves the function that makes it, and nothing changes it later.
unsafe impl<T> Send for Owned<T> {}

impl<T> Owned<T> {
    /// Take over a reference.
    ///
    /// # Safety
    /// `object` is null or an object of class `T`, with a reference that nobody else
    /// releases.
    unsafe fn new(object: Pointer) -> Option<Self> {
        let object = NonNull::new(object.cast_mut())?;
        Some(Self {
            object,
            class: PhantomData,
        })
    }

    /// The object, as long as this reference exists.
    pub fn raw(&self) -> Pointer {
        self.object.as_ptr()
    }

    /// The object together with this reference. The caller releases it.
    pub fn into_raw(self) -> *mut c_void {
        let object = self.object.as_ptr();
        std::mem::forget(self);
        object
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: This reference is released here and nowhere else.
        unsafe { CFRelease(self.raw()) }
    }
}

/// A constant of the system. It lives as long as the process.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Constant(Pointer);

// SAFETY: It points to an object that never changes and never goes away.
unsafe impl Sync for Constant {}

/// Something that can be a value in a dictionary.
pub trait Object {
    /// The object, valid as long as `self`.
    fn pointer(&self) -> Pointer;
}

impl<T> Object for Owned<T> {
    fn pointer(&self) -> Pointer {
        self.raw()
    }
}

impl Object for Constant {
    fn pointer(&self) -> Pointer {
        self.0
    }
}

/// A `CMTime`.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct Moment {
    value: i64,
    scale: i32,
    flags: u32,
    epoch: i64,
}

impl Moment {
    /// No time at all.
    pub const NONE: Self = Self {
        value: 0,
        scale: 0,
        flags: 0,
        epoch: 0,
    };

    /// The same time, exactly.
    pub fn new(time: Time) -> Self {
        const UNITS: Timescale = Timescale::new(Time::PER_SECOND as u32).unwrap();
        Self::tick(time.units(), UNITS)
    }

    /// The time of a tick.
    pub fn tick(value: i64, clock: Timescale) -> Self {
        Self {
            value,
            scale: clock.get() as i32,
            flags: 1,
            epoch: 0,
        }
    }
}

/// A `CMSampleTimingInfo`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Timing {
    /// How long it lasts.
    pub duration: Moment,
    /// When to show it.
    pub present: Moment,
    /// When to decode it.
    pub decode: Moment,
}

impl Timing {
    /// The times of a packet with one picture. Nobody knows how long it lasts if that is
    /// zero.
    pub fn new(present: Time, duration: Time) -> Self {
        Self {
            duration: if duration > Time::ZERO {
                Moment::new(duration)
            } else {
                Moment::NONE
            },
            present: Moment::new(present),
            decode: Moment::NONE,
        }
    }
}

/// An `AudioStreamBasicDescription`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Basic {
    /// Samples per second.
    pub rate: f64,
    /// The codec.
    pub id: u32,
    /// What the codec makes of it.
    pub flags: u32,
    /// Zero if packets differ.
    pub bytes_per_packet: u32,
    /// Zero if packets differ.
    pub frames_per_packet: u32,
    /// Zero for compressed sound.
    pub bytes_per_frame: u32,
    /// How many channels.
    pub channels: u32,
    /// Zero for compressed sound.
    pub bits: u32,
    /// Always zero.
    pub reserved: u32,
}

/// An `AudioFormatListItem`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Listed {
    basic: Basic,
    layout: u32,
}

/// An `AudioFormatInfo`.
#[repr(C)]
struct Known {
    basic: Basic,
    cookie: *const u8,
    size: u32,
}

/// An `AudioStreamPacketDescription`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Packed {
    /// Where the packet starts.
    pub offset: i64,
    /// How many samples of each channel it has, or zero if all have as many.
    pub frames: u32,
    /// How many bytes it has.
    pub size: u32,
}

/// A `CMBlockBufferCustomBlockSource`.
#[repr(C, packed(4))]
struct Source {
    version: u32,
    allocate: Option<extern "C" fn(*mut c_void, usize) -> *mut c_void>,
    free: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, usize)>,
    owner: *mut c_void,
}

/// A `VTDecompressionOutputCallbackRecord`.
#[repr(C)]
pub struct Callback {
    /// Gets each picture, or the reason why there is none.
    pub function:
        unsafe extern "C" fn(*mut c_void, *mut c_void, Status, u32, Pointer, Moment, Moment),
    /// The first argument.
    pub owner: *mut c_void,
}

/// A `CMVideoDimensions`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Dimensions {
    width: i32,
    height: i32,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    pub safe static kCFBooleanTrue: Constant;
    pub safe static kCFBooleanFalse: Constant;
    fn CFRelease(object: Pointer);
    fn CFStringCreateWithBytes(
        allocator: Pointer,
        bytes: *const u8,
        count: isize,
        encoding: u32,
        external: u8,
    ) -> Pointer;
    fn CFDataCreate(allocator: Pointer, bytes: *const u8, count: isize) -> Pointer;
    fn CFNumberCreate(allocator: Pointer, kind: isize, value: Pointer) -> Pointer;
    fn CFDictionaryCreateMutable(
        allocator: Pointer,
        room: isize,
        keys: Pointer,
        values: Pointer,
    ) -> Pointer;
    fn CFDictionaryCreateMutableCopy(allocator: Pointer, room: isize, other: Pointer) -> Pointer;
    fn CFDictionarySetValue(dictionary: Pointer, name: Pointer, value: Pointer);
    fn CFDictionaryGetValue(dictionary: Pointer, name: Pointer) -> Pointer;
    safe fn CFDictionaryGetTypeID() -> usize;
    fn CFGetTypeID(object: Pointer) -> usize;
    fn CFArrayGetCount(array: Pointer) -> isize;
    fn CFArrayGetValueAtIndex(array: Pointer, index: isize) -> Pointer;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    pub safe static kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms: Constant;
    pub safe static kCMFormatDescriptionExtension_ColorPrimaries: Constant;
    pub safe static kCMFormatDescriptionExtension_TransferFunction: Constant;
    pub safe static kCMFormatDescriptionExtension_YCbCrMatrix: Constant;
    pub safe static kCMFormatDescriptionExtension_FullRangeVideo: Constant;
    pub safe static kCMFormatDescriptionExtension_MasteringDisplayColorVolume: Constant;
    pub safe static kCMFormatDescriptionExtension_ContentLightLevelInfo: Constant;
    pub safe static kCMFormatDescriptionExtension_PixelAspectRatio: Constant;
    pub safe static kCMFormatDescriptionKey_PixelAspectRatioHorizontalSpacing: Constant;
    pub safe static kCMFormatDescriptionKey_PixelAspectRatioVerticalSpacing: Constant;
    pub safe static kCMFormatDescriptionExtension_CleanAperture: Constant;
    pub safe static kCMFormatDescriptionKey_CleanApertureWidth: Constant;
    pub safe static kCMFormatDescriptionKey_CleanApertureHeight: Constant;
    pub safe static kCMFormatDescriptionKey_CleanApertureHorizontalOffset: Constant;
    pub safe static kCMFormatDescriptionKey_CleanApertureVerticalOffset: Constant;
    pub safe static kCMSampleAttachmentKey_NotSync: Constant;
    pub safe static kCMSampleAttachmentKey_DependsOnOthers: Constant;
    pub safe static kCMSampleAttachmentKey_DisplayImmediately: Constant;
    pub safe static kCMSampleAttachmentKey_DoNotDisplay: Constant;
    pub safe static kCMSampleBufferAttachmentKey_ResetDecoderBeforeDecoding: Constant;
    pub safe static kCMSampleBufferAttachmentKey_TrimDurationAtStart: Constant;
    pub safe static kCMSampleBufferAttachmentKey_TrimDurationAtEnd: Constant;
    fn CMTimeCopyAsDictionary(time: Moment, allocator: Pointer) -> Pointer;
    fn CMSetAttachment(bearer: Pointer, name: Pointer, value: Pointer, mode: u32);
    fn CMVideoFormatDescriptionCreate(
        allocator: Pointer,
        codec: u32,
        width: i32,
        height: i32,
        extensions: Pointer,
        out: *mut Pointer,
    ) -> Status;
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(
        allocator: Pointer,
        count: usize,
        sets: *const *const u8,
        sizes: *const usize,
        header: i32,
        out: *mut Pointer,
    ) -> Status;
    fn CMVideoFormatDescriptionCreateFromHEVCParameterSets(
        allocator: Pointer,
        count: usize,
        sets: *const *const u8,
        sizes: *const usize,
        header: i32,
        extensions: Pointer,
        out: *mut Pointer,
    ) -> Status;
    fn CMVideoFormatDescriptionGetDimensions(description: Pointer) -> Dimensions;
    fn CMFormatDescriptionGetExtensions(description: Pointer) -> Pointer;
    fn CMAudioFormatDescriptionCreate(
        allocator: Pointer,
        basic: *const Basic,
        layout_size: usize,
        layout: *const u32,
        cookie_size: usize,
        cookie: *const u8,
        extensions: Pointer,
        out: *mut Pointer,
    ) -> Status;
    fn CMBlockBufferCreateEmpty(
        allocator: Pointer,
        parts: u32,
        flags: u32,
        out: *mut Pointer,
    ) -> Status;
    fn CMBlockBufferAppendMemoryBlock(
        buffer: Pointer,
        memory: *mut c_void,
        length: usize,
        allocator: Pointer,
        source: *const Source,
        offset: usize,
        size: usize,
        flags: u32,
    ) -> Status;
    fn CMBlockBufferGetDataLength(buffer: Pointer) -> usize;
    fn CMSampleBufferCreateReady(
        allocator: Pointer,
        block: Pointer,
        description: Pointer,
        samples: isize,
        timings: isize,
        timing: *const Timing,
        sizes: isize,
        size: *const usize,
        out: *mut Pointer,
    ) -> Status;
    fn CMAudioSampleBufferCreateReadyWithPacketDescriptions(
        allocator: Pointer,
        block: Pointer,
        description: Pointer,
        samples: isize,
        present: Moment,
        packets: *const Packed,
        out: *mut Pointer,
    ) -> Status;
    fn CMSampleBufferGetSampleAttachmentsArray(sample: Pointer, create: u8) -> Pointer;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    safe fn CVColorPrimariesGetStringForIntegerCodePoint(code: i32) -> Constant;
    safe fn CVTransferFunctionGetStringForIntegerCodePoint(code: i32) -> Constant;
    safe fn CVYCbCrMatrixGetStringForIntegerCodePoint(code: i32) -> Constant;
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    safe fn VTIsHardwareDecodeSupported(codec: u32) -> u8;
    fn VTDecompressionSessionCreate(
        allocator: Pointer,
        description: Pointer,
        specification: Pointer,
        attributes: Pointer,
        callback: *const Callback,
        out: *mut Pointer,
    ) -> Status;
    fn VTDecompressionSessionInvalidate(session: Pointer);
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioFormatGetPropertyInfo(
        property: u32,
        specifier_size: u32,
        specifier: Pointer,
        size: *mut u32,
    ) -> Status;
    fn AudioFormatGetProperty(
        property: u32,
        specifier_size: u32,
        specifier: Pointer,
        size: *mut u32,
        value: *mut c_void,
    ) -> Status;
    fn AudioFileStreamOpen(
        owner: *mut c_void,
        property: extern "C" fn(*mut c_void, Pointer, u32, *mut u32),
        packets: extern "C" fn(*mut c_void, u32, u32, Pointer, *const Packed),
        hint: u32,
        out: *mut Pointer,
    ) -> Status;
    fn AudioFileStreamParseBytes(
        stream: Pointer,
        size: u32,
        bytes: *const u8,
        flags: u32,
    ) -> Status;
    fn AudioFileStreamGetProperty(
        stream: Pointer,
        property: u32,
        size: *mut u32,
        value: *mut c_void,
    ) -> Status;
    fn AudioFileStreamClose(stream: Pointer) -> Status;
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// The letters of a name as one number.
pub const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// Call a function that makes an object, and take over what it made.
///
/// # Safety
/// `make` stores null or an owned object of class `T`.
unsafe fn made<T>(make: impl FnOnce(*mut Pointer) -> Status) -> Option<Owned<T>> {
    let mut object = null();
    let status = make(&mut object);
    // SAFETY: The caller promises it. An object that comes with an error is released.
    let object = unsafe { Owned::new(object) };
    object.filter(|_| status == 0)
}

/// Text. None if it is too long for the system.
pub fn text(text: &str) -> Option<Owned<Text>> {
    const UTF8: u32 = 0x0800_0100;
    let count = text.len().try_into().ok()?;
    // SAFETY: The bytes are read during the call, and the result is a new string.
    unsafe {
        Owned::new(CFStringCreateWithBytes(
            null(),
            text.as_ptr(),
            count,
            UTF8,
            0,
        ))
    }
}

/// A copy of some bytes.
pub fn data(bytes: &[u8]) -> Option<Owned<Data>> {
    let count = bytes.len().try_into().ok()?;
    // SAFETY: The bytes are copied during the call, and the result is a new object.
    unsafe { Owned::new(CFDataCreate(null(), bytes.as_ptr(), count)) }
}

/// A number.
pub fn number(value: f64) -> Option<Owned<Number>> {
    const DOUBLE: isize = 13;
    // SAFETY: The kind says that the pointer leads to a double.
    unsafe { Owned::new(CFNumberCreate(null(), DOUBLE, (&raw const value).cast())) }
}

/// A time in the form that attachments have.
fn time(moment: Moment) -> Option<Owned<Dictionary>> {
    // SAFETY: Any time is valid, and the result is a new dictionary.
    unsafe { Owned::new(CMTimeCopyAsDictionary(moment, null())) }
}

impl Owned<Dictionary> {
    /// An empty one.
    pub fn empty() -> Option<Self> {
        // SAFETY: The callbacks are the ones for objects of Core Foundation, which are
        // the only ones that go in.
        unsafe {
            Self::new(CFDictionaryCreateMutable(
                null(),
                0,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            ))
        }
    }

    /// Set a value. The dictionary keeps a reference of its own.
    pub fn set(&mut self, name: &impl Object, value: &impl Object) {
        // SAFETY: All three are alive, and nobody else has the dictionary yet.
        unsafe { CFDictionarySetValue(self.raw(), name.pointer(), value.pointer()) }
    }

    /// A copy of a dictionary in it.
    pub fn inner(&self, name: Constant) -> Option<Self> {
        // SAFETY: The value lives as long as this dictionary does, and it is only copied
        // as a dictionary if it is one.
        unsafe {
            let value = CFDictionaryGetValue(self.raw(), name.0);
            if value.is_null() || CFGetTypeID(value) != CFDictionaryGetTypeID() {
                return None;
            }
            Self::new(CFDictionaryCreateMutableCopy(null(), 0, value))
        }
    }
}

/// What the system calls a number of H.273. None if it does not know it.
fn named(constant: Constant) -> Option<Constant> {
    (!constant.0.is_null()).then_some(constant)
}

/// The name of color primaries.
pub fn primaries(number: u16) -> Option<Constant> {
    named(CVColorPrimariesGetStringForIntegerCodePoint(number.into()))
}

/// The name of a transfer function.
pub fn transfer(number: u16) -> Option<Constant> {
    named(CVTransferFunctionGetStringForIntegerCodePoint(
        number.into(),
    ))
}

/// The name of a color matrix.
pub fn matrix(number: u16) -> Option<Constant> {
    named(CVYCbCrMatrixGetStringForIntegerCodePoint(number.into()))
}

/// Which codec wrote a set of parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// H.264.
    Avc,
    /// H.265.
    Hevc,
}

impl Owned<Description> {
    /// Describe pictures.
    pub fn picture(
        codec: u32,
        (width, height): (u32, u32),
        extensions: &Owned<Dictionary>,
    ) -> Option<Self> {
        let (width, height) = (width.try_into().ok()?, height.try_into().ok()?);
        // SAFETY: The extensions are a dictionary, which the description copies.
        unsafe {
            made(|out| {
                let extensions = extensions.raw();
                CMVideoFormatDescriptionCreate(null(), codec, width, height, extensions, out)
            })
        }
    }

    /// Let the system read parameter sets, which come without start codes or lengths.
    pub fn parameters(family: Family, sets: &[&[u8]], header: usize) -> Option<Self> {
        let header = header.try_into().ok()?;
        let sizes: Vec<_> = sets.iter().map(|set| set.len()).collect();
        let sets: Vec<_> = sets.iter().map(|set| set.as_ptr()).collect();
        let (count, sets, sizes) = (sets.len(), sets.as_ptr(), sizes.as_ptr());
        // SAFETY: Both lists have `count` entries, and each size belongs to its set.
        // The function copies the sets.
        unsafe {
            made(|out| match family {
                Family::Avc => CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    null(),
                    count,
                    sets,
                    sizes,
                    header,
                    out,
                ),
                Family::Hevc => CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    null(),
                    count,
                    sets,
                    sizes,
                    header,
                    null(),
                    out,
                ),
            })
        }
    }

    /// Describe sound. The layout has the words of an `AudioChannelLayout`. If there are
    /// only zeros, nobody knows it.
    pub fn sound(basic: &Basic, layout: &[u32], cookie: &[u8]) -> Option<Self> {
        let known = layout.iter().any(|&word| word != 0);
        let size = if known { size_of_val(layout) } else { 0 };
        // SAFETY: A layout has nothing but words of four bytes, and the system gets their
        // size. The description copies them and the cookie.
        unsafe {
            made(|out| {
                CMAudioFormatDescriptionCreate(
                    null(),
                    basic,
                    size,
                    if known { layout.as_ptr() } else { null() },
                    cookie.len(),
                    if cookie.is_empty() {
                        null()
                    } else {
                        cookie.as_ptr()
                    },
                    null(),
                    out,
                )
            })
        }
    }

    /// Coded width and height of pictures.
    pub fn size(&self) -> (u32, u32) {
        // SAFETY: Only pictures reach this. Sound would give zeros.
        let size = unsafe { CMVideoFormatDescriptionGetDimensions(self.raw()) };
        (size.width.unsigned_abs(), size.height.unsigned_abs())
    }

    /// A copy of the extensions that one can add to.
    pub fn extensions(&self) -> Option<Owned<Dictionary>> {
        // SAFETY: The list belongs to the description, and the copy to the caller.
        unsafe {
            let list = CMFormatDescriptionGetExtensions(self.raw());
            if list.is_null() {
                return Owned::<Dictionary>::empty();
            }
            Owned::new(CFDictionaryCreateMutableCopy(null(), 0, list))
        }
    }
}

/// Drop the reference that a block kept to its bytes.
///
/// # Safety
/// `owner` came from [`Arc::into_raw`] and was not used since.
unsafe extern "C" fn free<T>(owner: *mut c_void, _: *mut c_void, _: usize) {
    // SAFETY: The caller promises it. A block calls this once.
    drop(unsafe { Arc::from_raw(owner.cast_const().cast::<T>()) });
}

impl Owned<Block> {
    /// One without any bytes, and room for so many parts.
    pub fn empty(parts: usize) -> Option<Self> {
        let parts = parts.try_into().ok()?;
        // SAFETY: The result is a new block.
        unsafe { made(|out| CMBlockBufferCreateEmpty(null(), parts, 0, out)) }
    }

    /// Add a part of a download. Nothing is copied: the block keeps the download in
    /// memory until the system has read it.
    pub fn share(&mut self, piece: &Piece) -> Option<()> {
        self.add(piece.bytes()?, piece.whole.clone())
    }

    /// Add bytes that nobody else has.
    pub fn give(&mut self, bytes: Vec<u8>) -> Option<()> {
        let owner = Arc::new(bytes);
        self.add(&owner.clone(), owner)
    }

    // `bytes` belong to `owner`.
    fn add(&mut self, bytes: &[u8], owner: Arc<Vec<u8>>) -> Option<()> {
        if bytes.is_empty() {
            return None;
        }
        debug_assert!(owner.as_ptr_range().contains(&bytes.as_ptr()));
        let source = Source {
            version: 0,
            allocate: None,
            free: Some(free::<Vec<u8>>),
            owner: Arc::into_raw(owner).cast_mut().cast(),
        };
        let memory = bytes.as_ptr().cast_mut().cast();
        // SAFETY: The bytes are part of a vector that nobody changes while there are
        // several owners, and the block is one of them until it calls `free`. Decoders
        // and renderers only read a block. Should the call fail, then the system does not
        // say whether it freed the owner, so the memory is rather lost than freed twice.
        let status = unsafe {
            CMBlockBufferAppendMemoryBlock(
                self.raw(),
                memory,
                bytes.len(),
                null(),
                &source,
                0,
                bytes.len(),
                0,
            )
        };
        (status == 0).then_some(())
    }

    /// How many bytes it has.
    pub fn len(&self) -> usize {
        // SAFETY: It is a block.
        unsafe { CMBlockBufferGetDataLength(self.raw()) }
    }
}

impl Owned<Sample> {
    /// One picture with all of a block.
    pub fn picture(
        block: &Owned<Block>,
        description: &Owned<Description>,
        timing: &Timing,
    ) -> Option<Self> {
        let size = block.len();
        // SAFETY: There is one sample, with one entry in each list.
        unsafe {
            made(|out| {
                CMSampleBufferCreateReady(
                    null(),
                    block.raw(),
                    description.raw(),
                    1,
                    1,
                    timing,
                    1,
                    &size,
                    out,
                )
            })
        }
    }

    /// Packets of compressed sound in a row.
    pub fn packets(
        block: &Owned<Block>,
        description: &Owned<Description>,
        present: Moment,
        packets: &[Packed],
    ) -> Option<Self> {
        Self::sound(block, description, present, packets.len(), packets.as_ptr())
    }

    /// So many plain samples of sound.
    pub fn plain(
        block: &Owned<Block>,
        description: &Owned<Description>,
        present: Moment,
        frames: usize,
    ) -> Option<Self> {
        Self::sound(block, description, present, frames, null())
    }

    fn sound(
        block: &Owned<Block>,
        description: &Owned<Description>,
        present: Moment,
        count: usize,
        packets: *const Packed,
    ) -> Option<Self> {
        let count = count.try_into().ok().filter(|&count| count > 0)?;
        // SAFETY: There is a packet for each sample, or none for samples of one size.
        // The function copies them and compares them with the length of the block.
        unsafe {
            made(|out| {
                CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                    null(),
                    block.raw(),
                    description.raw(),
                    count,
                    present,
                    packets,
                    out,
                )
            })
        }
    }

    /// Say something about the first sample.
    pub fn mark(&mut self, name: Constant, value: Constant) {
        // SAFETY: The list has a dictionary for each sample that is still open to
        // change, because nobody else has the buffer yet.
        unsafe {
            let marks = CMSampleBufferGetSampleAttachmentsArray(self.raw(), 1);
            if !marks.is_null() && CFArrayGetCount(marks) > 0 {
                CFDictionarySetValue(CFArrayGetValueAtIndex(marks, 0), name.0, value.0);
            }
        }
    }

    /// Say something about the whole buffer.
    pub fn attach(&mut self, name: Constant, value: &impl Object) {
        const PROPAGATE: u32 = 1;
        // SAFETY: All of them are alive, and the buffer keeps a reference to the value.
        unsafe { CMSetAttachment(self.raw(), name.0, value.pointer(), PROPAGATE) }
    }

    /// Leave out a part of the sound after decoding it.
    pub fn trim(&mut self, name: Constant, length: Moment) -> Option<()> {
        self.attach(name, &time(length)?);
        Some(())
    }
}

/// Ask for a list about formats of sound. It is empty if the system has no answer.
///
/// # Safety
/// Any bytes make a valid `T`, and `known` has whatever it points to.
unsafe fn ask<T: Copy + Default>(property: u32, known: Option<&Known>) -> Vec<T> {
    const MOST: usize = 1024;
    let known_size = known.map_or(0, |_| size_of::<Known>() as u32);
    let known = known.map_or(null(), |known| (&raw const *known).cast());
    let mut size = 0;
    // SAFETY: The specifier has its size, or there is none.
    let status = unsafe { AudioFormatGetPropertyInfo(property, known_size, known, &mut size) };
    let room = size as usize / size_of::<T>();
    if status != 0 || !(1..=MOST).contains(&room) {
        return Vec::new();
    }
    let mut values = vec![T::default(); room];
    size = (room * size_of::<T>()) as u32;
    // SAFETY: There is room for `size` bytes, and the caller says that they make a `T`.
    let status = unsafe {
        let values = values.as_mut_ptr().cast();
        AudioFormatGetProperty(property, known_size, known, &mut size, values)
    };
    values.truncate(match status {
        0 => size as usize / size_of::<T>(),
        _ => 0,
    });
    values
}

/// The formats of sound that the system decodes.
pub fn sounds() -> Vec<u32> {
    // SAFETY: The answer is a list of numbers.
    unsafe { ask(code(b"acif"), None) }
}

/// How many channels a layout has, given as the words of an `AudioChannelLayout`. None if
/// the system does not know it.
pub fn places(layout: &[u32]) -> Option<u32> {
    let size = size_of_val(layout).try_into().ok()?;
    let (mut count, mut room) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: The specifier has its size, and there is room for one number.
    let status = unsafe {
        let count = (&raw mut count).cast();
        AudioFormatGetProperty(
            code(b"nchm"),
            size,
            layout.as_ptr().cast(),
            &mut room,
            count,
        )
    };
    (status == 0).then_some(count)
}

impl Basic {
    /// A codec, and nothing else yet.
    pub fn new(id: u32) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }

    /// Complete it from the configuration of the decoder. With layers it is the lowest
    /// one, which every decoder has.
    pub fn complete(mut self, cookie: &[u8]) -> Option<Self> {
        let mut size = size_of::<Self>() as u32;
        let count = cookie.len().try_into().ok()?;
        let cookie = if cookie.is_empty() {
            null()
        } else {
            cookie.as_ptr()
        };
        // SAFETY: The value is a description with room for one, and the specifier has
        // `count` bytes.
        let status = unsafe {
            let value = (&raw mut self).cast();
            AudioFormatGetProperty(code(b"fmti"), count, cookie.cast(), &mut size, value)
        };
        (status == 0 && self.id != 0).then_some(self)
    }

    /// The speakers of the lowest layer, as a tag. Zero if the system does not tell.
    pub fn speakers(&self, cookie: &[u8]) -> u32 {
        let known = Known {
            basic: *self,
            cookie: cookie.as_ptr(),
            size: cookie.len().try_into().unwrap_or(0),
        };
        // SAFETY: The answer is a list of descriptions, which are plain numbers, and the
        // cookie is alive during the call.
        let layers: Vec<Listed> = unsafe { ask(code(b"flst"), Some(&known)) };
        layers.last().map_or(0, |layer| layer.layout)
    }

    /// Read the header of a frame of MPEG sound.
    pub fn of_frame(frame: &[u8]) -> Option<Self> {
        let header: &[u8; 4] = frame.first_chunk()?;
        let mut basic = Self::default();
        let mut size = size_of::<Self>() as u32;
        // SAFETY: The value is a description with room for one, and the specifier is a
        // header, which is all that the system needs.
        let status = unsafe {
            let value = (&raw mut basic).cast();
            AudioFormatGetProperty(code(b"admp"), 4, header.as_ptr().cast(), &mut size, value)
        };
        (status == 0).then_some(basic)
    }
}

/// The best format in frames of AAC that have an ADTS header. Their headers only tell
/// about the lowest layer, and the layers above it are in the frames.
pub fn best(frames: &[u8]) -> Option<u32> {
    const MOST: usize = 8;
    extern "C" fn property(_: *mut c_void, _: Pointer, _: u32, _: *mut u32) {}
    extern "C" fn packets(_: *mut c_void, _: u32, _: u32, _: Pointer, _: *const Packed) {}
    let count = frames.len().try_into().ok()?;
    let mut stream = null();
    let mut layers = [Listed::default(); MOST];
    let mut size = size_of_val(&layers) as u32;
    // SAFETY: The stream reads `count` bytes during the call and fills no more than the
    // list. It is closed here, and its two callbacks do nothing.
    let status = unsafe {
        let hint = code(b"adts");
        if AudioFileStreamOpen(null_mut(), property, packets, hint, &mut stream) != 0 {
            return None;
        }
        AudioFileStreamParseBytes(stream, count, frames.as_ptr(), 0);
        let list = layers.as_mut_ptr().cast();
        let status = AudioFileStreamGetProperty(stream, code(b"flst"), &mut size, list);
        AudioFileStreamClose(stream);
        status
    };
    (status == 0 && size > 0).then_some(layers[0].basic.id)
}

/// Whether this device decodes a format of pictures without its processor.
pub fn has_hardware(codec: u32) -> bool {
    VTIsHardwareDecodeSupported(codec) != 0
}

/// Ask for a decoder that the system only gives to applications that want it.
pub fn register(codec: u32) {
    const NAME: &CStr = c"VTRegisterSupplementalVideoDecoderIfAvailable";
    const ANYWHERE: *mut c_void = (-2_isize) as *mut c_void;
    // SAFETY: iOS and tvOS have the function since 26.2, so it cannot be linked. If it
    // is there, it has this signature.
    unsafe {
        let function = dlsym(ANYWHERE, NAME.as_ptr());
        if !function.is_null() {
            let register: extern "C" fn(u32) = std::mem::transmute(function);
            register(codec);
        }
    }
}

/// Whether the system has a decoder for these pictures, even if it is busy.
pub fn has_decoder(description: &Owned<Description>) -> bool {
    const BUSY: Status = -12913;
    matches!(try_decoder(description), 0 | BUSY)
}

/// Whether the system finds no decoder at all, whatever it promised.
pub fn lacks_decoder(description: &Owned<Description>) -> bool {
    const MISSING: Status = -12906;
    try_decoder(description) == MISSING
}

/// Make a decoder and end it again.
fn try_decoder(description: &Owned<Description>) -> Status {
    let mut status = 0;
    // SAFETY: Without a callback, the session can only be made and ended.
    let session = unsafe {
        made::<Session>(|out| {
            let description = description.raw();
            status = VTDecompressionSessionCreate(null(), description, null(), null(), null(), out);
            status
        })
    };
    if let Some(session) = &session {
        // SAFETY: It is a session, and nobody uses it after this.
        unsafe { VTDecompressionSessionInvalidate(session.raw()) }
    }
    status
}
