//! Decoded pictures: what makes them from encoded ones, and what turns them.

use super::*;
use crate::paint::canvas::Canvas;
use std::{
    ops::RangeInclusive,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use xvp_core::display::{Display, Orientation};

/// A decoded picture.
pub enum Pixels {}
/// Memory for decoded pictures that is used again.
enum Pool {}
/// Something that turns pictures.
enum Rotation {}
/// Some values in a row.
enum List {}

/// A picture, or the reason why there is none.
type Outcome = Result<Owned<Pixels>, Status>;

/// What a decoder does. It hears that from threads of the system.
#[derive(Default)]
struct Work {
    /// The numbers of the pictures that somebody waits for.
    wanted: Vec<usize>,
    /// What it made, by the number of the picture.
    made: Vec<(usize, Outcome)>,
    /// How many pictures it still works on.
    count: usize,
    /// When it last finished one, or began after it had nothing to do.
    since: Option<Instant>,
}

/// So many pictures are in a decoder at the most. More would not make it faster, and
/// whoever goes somewhere else has to wait for them.
const MOST: usize = 8;
/// Something is wrong with a decoder that takes this long for one picture.
const PATIENCE: Duration = Duration::from_secs(2);

impl Work {
    /// Whether nothing more comes from it.
    fn is_over(&self) -> bool {
        let slow = |since: Instant| since.elapsed() > PATIENCE;
        self.count == 0 || self.since.is_some_and(slow)
    }

    /// Whether it is enough for now.
    fn is_full(&self) -> bool {
        self.count >= MOST && !self.is_over()
    }

    /// A finished picture. None if it can still come.
    fn take(&mut self, number: usize) -> Option<Outcome> {
        let at = self.made.iter().position(|(known, _)| *known == number);
        match at {
            Some(at) => Some(self.made.swap_remove(at).1),
            None => self.is_over().then_some(Err(0)),
        }
    }
}

/// Decodes pictures away from the thread that asks.
pub struct Decoder {
    session: Owned<Session>,
    description: Owned<Description>,
    work: Box<Mutex<Work>>,
}

// SAFETY: A session can be used from any thread, and what it calls back takes a lock.
unsafe impl Sync for Decoder {}

unsafe extern "C" {
    fn xvp_copy_pixels(source: Pointer, pixels: Pointer) -> Status;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFRetain(object: Pointer) -> Pointer;
    fn CFEqual(one: Pointer, other: Pointer) -> u8;
    fn CFNumberGetValue(number: Pointer, kind: isize, out: *mut c_void) -> u8;
    fn CFArrayCreate(
        allocator: Pointer,
        values: *const Pointer,
        count: isize,
        callbacks: Pointer,
    ) -> Pointer;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferGetFormatDescription(sample: Pointer) -> Pointer;
    fn CMSampleBufferGetImageBuffer(sample: *mut c_void) -> *mut c_void;
    fn CMVideoFormatDescriptionCreateForImageBuffer(
        allocator: Pointer,
        picture: Pointer,
        out: *mut Pointer,
    ) -> Status;
    fn CMVideoFormatDescriptionMatchesImageBuffer(description: Pointer, picture: Pointer) -> u8;
    fn CMSampleBufferCreateReadyWithImageBuffer(
        allocator: Pointer,
        picture: Pointer,
        description: Pointer,
        timing: *const Timing,
        out: *mut Pointer,
    ) -> Status;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    safe static kCVPixelBufferPixelFormatTypeKey: Constant;
    safe static kCVPixelBufferWidthKey: Constant;
    safe static kCVPixelBufferHeightKey: Constant;
    safe static kCVPixelBufferIOSurfacePropertiesKey: Constant;
    safe static kCVPixelBufferMetalCompatibilityKey: Constant;
    safe static kCVPixelBufferPoolAllocationThresholdKey: Constant;
    safe static kCVImageBufferYCbCrMatrixKey: Constant;
    safe static kCVImageBufferYCbCrMatrix_ITU_R_709_2: Constant;
    safe static kCVImageBufferYCbCrMatrix_ITU_R_2020: Constant;
    safe static kCVImageBufferPixelAspectRatioKey: Constant;
    safe static kCVImageBufferPixelAspectRatioHorizontalSpacingKey: Constant;
    safe static kCVImageBufferPixelAspectRatioVerticalSpacingKey: Constant;
    safe static kCVImageBufferCleanApertureKey: Constant;
    safe static kCVImageBufferCleanApertureWidthKey: Constant;
    safe static kCVImageBufferCleanApertureHeightKey: Constant;
    safe static kCVImageBufferCleanApertureHorizontalOffsetKey: Constant;
    safe static kCVImageBufferCleanApertureVerticalOffsetKey: Constant;
    fn CVPixelBufferGetWidth(picture: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(picture: *mut c_void) -> usize;
    fn CVPixelBufferGetPixelFormatType(picture: *mut c_void) -> u32;
    fn CVPixelBufferPoolCreate(
        allocator: Pointer,
        attributes: Pointer,
        picture: Pointer,
        out: *mut Pointer,
    ) -> Status;
    fn CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(
        allocator: Pointer,
        pool: Pointer,
        attributes: Pointer,
        out: *mut Pointer,
    ) -> Status;
    fn CVBufferCopyAttachment(buffer: Pointer, name: Pointer, mode: *mut u32) -> Pointer;
    fn CVBufferSetAttachment(buffer: Pointer, name: Pointer, value: Pointer, mode: u32);
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    safe static kVTPixelRotationPropertyKey_Rotation: Constant;
    safe static kVTPixelRotationPropertyKey_FlipHorizontalOrientation: Constant;
    safe static kVTRotation_0: Constant;
    safe static kVTRotation_CW90: Constant;
    safe static kVTRotation_180: Constant;
    safe static kVTRotation_CCW90: Constant;
    fn VTSessionSetProperty(session: Pointer, name: Pointer, value: Pointer) -> Status;
    fn VTDecompressionSessionCanAcceptFormatDescription(
        session: Pointer,
        description: Pointer,
    ) -> u8;
    fn VTDecompressionSessionDecodeFrame(
        session: Pointer,
        sample: Pointer,
        flags: u32,
        owner: *mut c_void,
        info: *mut u32,
    ) -> Status;
    fn VTDecompressionSessionWaitForAsynchronousFrames(session: Pointer) -> Status;
    fn VTPixelRotationSessionCreate(allocator: Pointer, out: *mut Pointer) -> Status;
    fn VTPixelRotationSessionRotateImage(
        session: Pointer,
        source: Pointer,
        destination: Pointer,
    ) -> Status;
}

/// Pictures in the form that every screen of Apple takes: with eight or ten bits, and for
/// each with the usual or with the full range. A decoder picks the one that is closest to
/// what it has.
const FORMATS: [u32; 4] = [code(b"420v"), code(b"420f"), code(b"x420"), code(b"xf20")];

/// What says how wide and how high a pixel is.
fn spacing() -> [Constant; 2] {
    [
        kCVImageBufferPixelAspectRatioHorizontalSpacingKey,
        kCVImageBufferPixelAspectRatioVerticalSpacingKey,
    ]
}

/// A whole number.
fn whole(value: u32) -> Option<Owned<Number>> {
    number(value.into())
}

fn list<T>(values: &[Owned<T>]) -> Option<Owned<List>> {
    let pointers: Vec<_> = values.iter().map(Owned::raw).collect();
    let count = pointers.len().try_into().ok()?;
    // SAFETY: All values are objects, and the list keeps references of its own.
    unsafe {
        let callbacks = &raw const kCFTypeArrayCallBacks;
        Owned::new(CFArrayCreate(null(), pointers.as_ptr(), count, callbacks))
    }
}

/// Memory that the screen can read without a copy.
fn shared() -> Option<Owned<Dictionary>> {
    let mut attributes = Owned::<Dictionary>::empty()?;
    let surface = Owned::<Dictionary>::empty()?;
    attributes.set(&kCVPixelBufferIOSurfacePropertiesKey, &surface);
    attributes.set(&kCVPixelBufferMetalCompatibilityKey, &kCFBooleanTrue);
    Some(attributes)
}

impl Owned<Sample> {
    /// A reference to how its media is encoded.
    pub fn description(&self) -> Option<Owned<Description>> {
        // SAFETY: The buffer keeps its description alive until this has a reference too.
        unsafe {
            let description = CMSampleBufferGetFormatDescription(self.raw());
            (!description.is_null())
                .then(|| Owned::new(CFRetain(description)))
                .flatten()
        }
    }

    /// Its picture, if that is decoded.
    pub fn pixels(&self) -> Option<Owned<Pixels>> {
        // SAFETY: The buffer keeps its picture alive until this has a reference too.
        unsafe { Owned::<Pixels>::share(CMSampleBufferGetImageBuffer(self.raw().cast_mut())) }
    }

    /// One decoded picture.
    pub fn decoded(
        picture: &Owned<Pixels>,
        description: &Owned<Description>,
        timing: &Timing,
    ) -> Option<Self> {
        // SAFETY: The description fits the picture, or the call fails.
        unsafe {
            made(|out| {
                CMSampleBufferCreateReadyWithImageBuffer(
                    null(),
                    picture.raw(),
                    description.raw(),
                    timing,
                    out,
                )
            })
        }
    }
}

impl Owned<Pixels> {
    /// Take a picture that somebody else holds.
    ///
    /// # Safety
    /// `picture` is null or a `CVPixelBuffer`.
    pub unsafe fn share(picture: Pointer) -> Option<Self> {
        // SAFETY: The caller promises it, and this reference is a new one.
        (!picture.is_null())
            .then(|| unsafe { Self::new(CFRetain(picture)) })
            .flatten()
    }

    /// Width and height as they are in memory.
    pub fn size(&self) -> (u32, u32) {
        // SAFETY: It is a picture.
        let size = unsafe {
            (
                CVPixelBufferGetWidth(self.raw().cast_mut()),
                CVPixelBufferGetHeight(self.raw().cast_mut()),
            )
        };
        (size.0 as u32, size.1 as u32)
    }

    /// How wide and how high a pixel is. None if nothing says so.
    fn spacing(&self) -> Option<[f64; 2]> {
        self.numbers(kCVImageBufferPixelAspectRatioKey, spacing())
    }

    /// Width and height with square pixels.
    pub fn square(&self) -> (u32, u32) {
        let (width, height) = self.size();
        let shape = self
            .spacing()
            .and_then(|[across, down]| Display::new(width, height, 0., across as i32, down as i32));
        shape.map_or((width, height), |shape| (shape.width, shape.height))
    }

    /// How it makes light and colors of red, green and blue, as H.273 numbers it.
    pub fn matrix(&self) -> i32 {
        let name = kCVImageBufferYCbCrMatrixKey;
        // SAFETY: The copy is a new reference, and all are objects.
        let known = unsafe {
            let copy = CVBufferCopyAttachment(self.raw(), name.pointer(), null_mut());
            Owned::<Text>::new(copy).map(|matrix| {
                let is = |known: Constant| CFEqual(matrix.raw(), known.pointer()) != 0;
                match () {
                    () if is(kCVImageBufferYCbCrMatrix_ITU_R_709_2) => 1,
                    () if is(kCVImageBufferYCbCrMatrix_ITU_R_2020) => 9,
                    () => 6,
                }
            })
        };
        // Players take a film that does not say it for what its size suggests.
        known.unwrap_or(if self.size().1 > 576 { 1 } else { 6 })
    }

    /// Its pixels, to paint on. Nobody else may have the picture yet.
    pub(crate) fn canvas(&self) -> Option<Canvas> {
        // SAFETY: It comes from a pool in here, and whatever turned the picture has filled it.
        unsafe { Canvas::new(self.raw().cast_mut()) }
    }

    fn format(&self) -> u32 {
        // SAFETY: It is a picture.
        unsafe { CVPixelBufferGetPixelFormatType(self.raw().cast_mut()) }
    }

    /// Describe it, unless `known` does so already.
    pub fn described(&self, known: Option<Owned<Description>>) -> Option<Owned<Description>> {
        // SAFETY: Both are alive.
        let fits = |known: &Owned<Description>| unsafe {
            CMVideoFormatDescriptionMatchesImageBuffer(known.raw(), self.raw()) != 0
        };
        known.filter(fits).or_else(|| {
            // SAFETY: It is a picture, and the description is a new object.
            unsafe {
                made(|out| CMVideoFormatDescriptionCreateForImageBuffer(null(), self.raw(), out))
            }
        })
    }

    /// Some numbers that go with it, by their names.
    fn numbers<const N: usize>(&self, name: Constant, parts: [Constant; N]) -> Option<[f64; N]> {
        const DOUBLE: isize = 13;
        // SAFETY: The copy is a new reference. It is only used as a dictionary if it is one,
        // and what is no number leaves zero.
        unsafe {
            let copy = CVBufferCopyAttachment(self.raw(), name.pointer(), null_mut());
            let copy = Owned::<Dictionary>::new(copy)?;
            if CFGetTypeID(copy.raw()) != CFDictionaryGetTypeID() {
                return None;
            }
            Some(parts.map(|part| {
                let mut value = 0_f64;
                let found = CFDictionaryGetValue(copy.raw(), part.pointer());
                if !found.is_null() {
                    CFNumberGetValue(found, DOUBLE, (&raw mut value).cast());
                }
                value
            }))
        }
    }

    fn note<const N: usize>(&self, name: Constant, parts: [(Constant, f64); N]) -> Option<()> {
        const PROPAGATE: u32 = 1;
        let mut list = Owned::<Dictionary>::empty()?;
        for (part, value) in parts {
            list.set(&part, &number(value)?);
        }
        // SAFETY: All are alive, and nobody else has the picture yet.
        unsafe { CVBufferSetAttachment(self.raw(), name.pointer(), list.raw(), PROPAGATE) }
        Some(())
    }
}

unsafe extern "C" fn arrive(
    work: *mut c_void,
    number: *mut c_void,
    status: Status,
    _: u32,
    picture: Pointer,
    _: Moment,
    _: Moment,
) {
    // SAFETY: The decoder outlives its session, which has called back for the last time
    // when the decoder goes away.
    let work = unsafe { &*work.cast::<Mutex<Work>>() };
    // SAFETY: The picture is alive during this call, and the reference is a new one.
    let picture = unsafe { Owned::<Pixels>::share(picture) };
    let result = picture.filter(|_| status == 0).ok_or(status);
    let mut work = work.lock().unwrap_or_else(PoisonError::into_inner);
    work.count = work.count.saturating_sub(1);
    work.since = Some(Instant::now());
    // Nobody waits for one that is only there for the others, or that came too late.
    let number = number.addr();
    if work.wanted.contains(&number) {
        work.made.push((number, result));
    }
}

impl Decoder {
    /// Make one for media of this kind. None if the system has none.
    pub fn new(description: Owned<Description>) -> Option<Self> {
        let formats: Option<Vec<_>> = FORMATS.into_iter().map(whole).collect();
        let mut attributes = shared()?;
        attributes.set(&kCVPixelBufferPixelFormatTypeKey, &list(&formats?)?);
        let work = Box::<Mutex<Work>>::default();
        let callback = Callback {
            function: arrive,
            owner: (&raw const *work).cast_mut().cast(),
        };
        // SAFETY: The attributes are a dictionary, and the work stays where it is until
        // the session is over.
        let session = unsafe {
            made::<Session>(|out| {
                VTDecompressionSessionCreate(
                    null(),
                    description.raw(),
                    null(),
                    attributes.raw(),
                    &callback,
                    out,
                )
            })
        }?;
        Some(Self {
            session,
            description,
            work,
        })
    }

    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it has enough to do for now.
    pub fn is_full(&self) -> bool {
        self.work().is_full()
    }

    /// Whether it can go on with media of this kind.
    pub fn accepts(&self, description: &Owned<Description>) -> bool {
        // SAFETY: Both are alive.
        self.description.raw() == description.raw()
            || unsafe {
                let (session, description) = (self.session.raw(), description.raw());
                VTDecompressionSessionCanAcceptFormatDescription(session, description) != 0
            }
    }

    /// Begin to decode a picture. One without a number is only there for the others.
    pub fn decode(&self, sample: &Owned<Sample>, number: Option<usize>) -> Result<(), Status> {
        const AWAY: u32 = 1;
        const SILENT: u32 = 2;
        let flags = if number.is_some() {
            AWAY
        } else {
            AWAY | SILENT
        };
        let name = std::ptr::without_provenance_mut(number.unwrap_or(0));
        let mut work = self.work();
        work.wanted.extend(number);
        if work.count == 0 {
            work.since = Some(Instant::now());
        }
        work.count += 1;
        drop(work);
        // SAFETY: Both are alive, and the number is not used as an address.
        let status = unsafe {
            let (session, sample) = (self.session.raw(), sample.raw());
            VTDecompressionSessionDecodeFrame(session, sample, flags, name, null_mut())
        };
        if status == 0 {
            return Ok(());
        }
        // It says nothing more about this one.
        let mut work = self.work();
        work.count = work.count.saturating_sub(1);
        work.wanted.retain(|&wanted| Some(wanted) != number);
        Err(status)
    }

    /// How many finished pictures nobody has taken.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.work().made.len()
    }

    /// Nobody waits for this picture any more.
    pub fn forget(&self, number: usize) {
        let mut work = self.work();
        work.wanted.retain(|&wanted| wanted != number);
        work.made.retain(|(made, _)| *made != number);
    }

    /// A finished picture. The error is the one of the system, or zero if it gave neither a
    /// picture nor an error. None if it still works on that.
    pub fn take(&self, number: usize) -> Option<Outcome> {
        self.work().take(number)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: Nobody uses the session after this. Its last call is over when the wait is.
        unsafe {
            VTDecompressionSessionWaitForAsynchronousFrames(self.session.raw());
            VTDecompressionSessionInvalidate(self.session.raw());
        }
    }
}

/// The memory that all turned pictures together should take. Ten bits need twice as much.
const MEMORY: u64 = 256 << 20;
/// How many there are at once. A layer of the system takes about nine. After a seek it keeps
/// the old ones until it gets others.
const COUNTS: RangeInclusive<u64> = 14..=24;

/// Pictures of one kind, and where their memory comes from.
struct Supply {
    size: (u32, u32),
    format: u32,
    pool: Owned<Pool>,
    /// Says that there are at most this many at once.
    limit: Owned<Dictionary>,
    count: u32,
}

impl Supply {
    fn new(size: (u32, u32), format: u32) -> Option<Self> {
        let mut attributes = shared()?;
        attributes.set(&kCVPixelBufferPixelFormatTypeKey, &whole(format)?);
        attributes.set(&kCVPixelBufferWidthKey, &whole(size.0)?);
        attributes.set(&kCVPixelBufferHeightKey, &whole(size.1)?);
        // SAFETY: The attributes are a dictionary.
        let pool =
            unsafe { made(|out| CVPixelBufferPoolCreate(null(), null(), attributes.raw(), out)) }?;
        let bytes = u64::from(size.0) * u64::from(size.1) * 3;
        let bytes = if FORMATS[..2].contains(&format) {
            bytes / 2
        } else {
            bytes
        };
        let count = (MEMORY / bytes.max(1)).clamp(*COUNTS.start(), *COUNTS.end()) as u32;
        let mut limit = Owned::<Dictionary>::empty()?;
        limit.set(&kCVPixelBufferPoolAllocationThresholdKey, &whole(count)?);
        Some(Self {
            size,
            format,
            pool,
            limit,
            count,
        })
    }

    /// Room for one more. None if all are in use.
    fn take(&self, limited: bool) -> Option<Owned<Pixels>> {
        let limit = if limited { self.limit.raw() } else { null() };
        // SAFETY: The limit is a dictionary, and the picture is a new object.
        unsafe {
            made(|out| {
                let pool = self.pool.raw();
                CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(null(), pool, limit, out)
            })
        }
    }
}

/// Puts decoded pictures upright.
pub struct Turner {
    session: Owned<Rotation>,
    orientation: Orientation,
    /// Whether the memory for turned pictures has an end.
    limited: bool,
    /// Whether the system can make pixels square while it turns.
    scales: bool,
    supply: Option<Supply>,
    spare: Option<Owned<Pixels>>,
}

impl Turner {
    /// Make one for pictures that a camera took like this.
    pub fn new(orientation: Orientation) -> Option<Self> {
        // SAFETY: The result is a new session, which ends with its last reference.
        let session: Owned<Rotation> =
            unsafe { made(|out| VTPixelRotationSessionCreate(null(), out)) }?;
        // The session flips after the turn.
        let turn = match orientation.turns_before_flip() {
            1 => kVTRotation_CW90,
            2 => kVTRotation_180,
            3 => kVTRotation_CCW90,
            _ => kVTRotation_0,
        };
        let flip = if orientation.mirrored {
            kCFBooleanTrue
        } else {
            kCFBooleanFalse
        };
        for (name, value) in [
            (kVTPixelRotationPropertyKey_Rotation, turn),
            (kVTPixelRotationPropertyKey_FlipHorizontalOrientation, flip),
        ] {
            // SAFETY: All three are alive.
            let status =
                unsafe { VTSessionSetProperty(session.raw(), name.pointer(), value.pointer()) };
            if status != 0 {
                return None;
            }
        }
        Some(Self {
            session,
            orientation,
            limited: true,
            scales: true,
            supply: None,
            spare: None,
        })
    }

    /// For somebody who counts the pictures that wait for the screen anyway.
    pub fn unlimited(mut self) -> Self {
        self.limited = false;
        self
    }

    /// What it was made for.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Take new memory for the next pictures. The old one is free once nobody shows it.
    pub fn renew(&mut self) {
        self.supply = None;
        self.spare = None;
    }

    /// How many turned pictures there are at the most.
    pub fn count(&self) -> u32 {
        self.supply.as_ref().map_or(1, |supply| supply.count)
    }

    /// Whether another picture can be turned, or whether all are on their way to the screen.
    pub fn has_room(&mut self) -> bool {
        let Some(supply) = &self.supply else {
            return true;
        };
        let limited = self.limited;
        self.spare = self.spare.take().or_else(|| supply.take(limited));
        self.spare.is_some()
    }

    fn take(&mut self, size: (u32, u32), format: u32) -> Option<Owned<Pixels>> {
        let same = |supply: &Supply| supply.size == size && supply.format == format;
        if !self.supply.as_ref().is_some_and(same) {
            self.spare = None;
            self.supply = Supply::new(size, format);
        }
        self.has_room();
        self.spare.take()
    }

    /// The reader has turned the picture already. Making its pixels square here
    /// would change the picture whenever a subtitle appeared.
    pub fn copy(&mut self, picture: &Owned<Pixels>) -> Option<Owned<Pixels>> {
        let copy = self.take(picture.size(), picture.format())?;
        // SAFETY: Both pictures are alive. Only this call can write the new one.
        if unsafe { xvp_copy_pixels(picture.raw(), copy.raw()) } == 0 {
            return Some(copy);
        }
        // Leave layouts we cannot map to the system.
        drop(copy);
        self.turn(picture)
    }

    /// The same picture upright, with square pixels if possible. None if the system cannot
    /// turn it, or if there is no room.
    pub fn turn(&mut self, picture: &Owned<Pixels>) -> Option<Owned<Pixels>> {
        // The system makes pixels square by their width alone, which is wrong after a
        // quarter turn.
        let square = if self.scales {
            picture.square()
        } else {
            picture.size()
        };
        let turned = self.take(self.orientation.turned(square), picture.format())?;
        // SAFETY: All are alive, and nobody else has the new picture yet.
        let status = unsafe {
            let (session, source) = (self.session.raw(), picture.raw());
            VTPixelRotationSessionRotateImage(session, source, turned.raw())
        };
        if status != 0 {
            if square == picture.size() {
                return None;
            }
            // Not every system can turn, flip and scale at once, such as the simulator.
            self.scales = false;
            return self.turn(picture);
        }
        let wider = f64::from(square.0) / f64::from(picture.size().0);
        self.shape(picture, &turned, wider)?;
        Some(turned)
    }

    /// Turn what says how to show a picture, which is so much wider now.
    fn shape(&self, picture: &Owned<Pixels>, turned: &Owned<Pixels>, wider: f64) -> Option<()> {
        if let Some([across, down]) = picture.spacing() {
            let (across, down) = if wider == 1. {
                self.orientation.turned((across, down))
            } else {
                (1., 1.)
            };
            let [wide, high] = spacing();
            let values = [(wide, across), (high, down)];
            turned.note(kCVImageBufferPixelAspectRatioKey, values)?;
        }
        let parts = [
            kCVImageBufferCleanApertureWidthKey,
            kCVImageBufferCleanApertureHeightKey,
            kCVImageBufferCleanApertureHorizontalOffsetKey,
            kCVImageBufferCleanApertureVerticalOffsetKey,
        ];
        let name = kCVImageBufferCleanApertureKey;
        if let Some([width, height, x, y]) = picture.numbers(name, parts) {
            let (width, height) = self.orientation.turned((width * wider, height));
            let (x, y) = self.orientation.moved((x * wider, y));
            let [wide, high, right, below] = parts;
            let values = [(wide, width), (high, height), (right, x), (below, y)];
            turned.note(name, values)?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_picture_keeps_its_shape_even_if_the_system_cannot_scale() {
        let supply = Supply::new((64, 48), u32::from_be_bytes(*b"420v")).unwrap();
        let picture = supply.take(false).unwrap();
        let [across, down] = spacing();
        picture
            .note(
                kCVImageBufferPixelAspectRatioKey,
                [(across, 2.), (down, 1.)],
            )
            .unwrap();
        for (turns, mirrored) in [(1, false), (1, true), (2, true)] {
            let orientation = Orientation { turns, mirrored };
            let mut turner = Turner::new(orientation).unwrap();
            let turned = turner.turn(&picture).unwrap();
            assert_eq!(turned.size(), orientation.turned((128, 48)));
            assert_eq!(turned.spacing(), Some([1., 1.]));
            turner.scales = false;
            let turned = turner.turn(&picture).unwrap();
            assert_eq!(turned.size(), orientation.turned((64, 48)));
            assert_eq!(turned.spacing(), Some(orientation.turned((2., 1.)).into()));
        }
    }

    #[test]
    fn a_decoder_that_stands_still_holds_nobody_up() {
        let mut work = Work::default();
        // Nothing comes from one that has nothing to do.
        assert!(!work.is_full() && matches!(work.take(1), Some(Err(0))));
        work.since = Some(Instant::now());
        work.count = MOST - 1;
        assert!(!work.is_full() && work.take(1).is_none());
        work.count = MOST;
        assert!(work.is_full());
        work.made.push((1, Err(-1)));
        assert!(matches!(work.take(1), Some(Err(-1))) && work.take(1).is_none());
        work.since = Instant::now().checked_sub(PATIENCE * 2);
        assert!(!work.is_full() && matches!(work.take(1), Some(Err(0))));
    }
}
