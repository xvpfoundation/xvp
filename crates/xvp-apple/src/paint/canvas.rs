//! The pixels of a decoded picture, for whoever paints on them.
#![allow(unsafe_code)]
use super::Surface;
use std::{ffi::c_void, ptr::null_mut};

type Ref = *mut c_void;
type Constant = *const c_void;
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferGetWidth(buffer: Ref) -> usize;
    fn CVPixelBufferGetHeight(buffer: Ref) -> usize;
    fn CVPixelBufferGetPixelFormatType(buffer: Ref) -> u32;
    fn CVPixelBufferLockBaseAddress(buffer: Ref, flags: usize) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: Ref, flags: usize) -> i32;
    fn CVPixelBufferGetBaseAddress(buffer: Ref) -> *mut u8;
    fn CVPixelBufferGetBytesPerRow(buffer: Ref) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(buffer: Ref, plane: usize) -> *mut u8;
    fn CVPixelBufferGetBytesPerRowOfPlane(buffer: Ref, plane: usize) -> usize;
    fn CVBufferCopyAttachment(buffer: Constant, name: Constant, mode: *mut u32) -> Constant;
    static kCVImageBufferTransferFunctionKey: Constant;
    static kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ: Constant;
    static kCVImageBufferTransferFunction_ITU_R_2100_HLG: Constant;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFEqual(one: Constant, other: Constant) -> u8;
    fn CFRelease(object: Constant);
}

// The private copy and sws_scale both produce the visible bytes of each
// row. The pool may leave row padding uninitialized. A Rust [u8] requires
// every byte to be initialized, even when the painter skips the padding.
//
// SAFETY: base must point to a writable plane of rows × pitch bytes under the
// caller's exclusive lock. The first visible bytes of each row are valid.
unsafe fn prepare_plane(base: *mut u8, pitch: usize, rows: usize, visible: usize) -> Option<usize> {
    let len = pitch.checked_mul(rows)?;
    if base.is_null() || visible == 0 || pitch < visible || len > isize::MAX as usize {
        return None;
    }
    if visible != pitch {
        for row in 0..rows {
            // SAFETY: The checked row length bounds both the offset and
            // the write to the unused tail of this row.
            unsafe {
                base.add(row * pitch + visible)
                    .write_bytes(0, pitch - visible)
            };
        }
    }
    Some(len)
}

/// A picture that nobody else uses, locked for as long as this lives.
pub(crate) struct Canvas(Ref);

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: `new` locked the buffer with the same flags, and this unlocks
        // it once.
        unsafe {
            CVPixelBufferUnlockBaseAddress(self.0, 0);
        }
    }
}

impl Canvas {
    /// None if the system does not lend the pixels.
    ///
    /// # Safety
    /// `buffer` is a `CVPixelBuffer` from a pool of XVP that outlives this. Its
    /// visible pixels are there, and nobody else reads or writes them.
    pub unsafe fn new(buffer: Ref) -> Option<Self> {
        // SAFETY: The caller vouches for it.
        (unsafe { CVPixelBufferLockBaseAddress(buffer, 0) } == 0).then_some(Self(buffer))
    }

    /// How bright white paper is in this picture, of 255: 203 candela in HDR, as ITU-R BT.2408
    /// has it, and otherwise as bright as it gets.
    fn white(&self) -> u32 {
        // SAFETY: The buffer is alive, and the names are constants of the system. The copy is a
        // new reference or null, which ends here.
        unsafe {
            let name = kCVImageBufferTransferFunctionKey;
            let transfer = CVBufferCopyAttachment(self.0, name, null_mut());
            if transfer.is_null() {
                return 255;
            }
            let is = |known| CFEqual(transfer, known) != 0;
            let white = if is(kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ) {
                148 // 58 %
            } else if is(kCVImageBufferTransferFunction_ITU_R_2100_HLG) {
                191 // 75 %
            } else {
                255
            };
            CFRelease(transfer);
            white
        }
    }

    /// None for a kind of picture that nothing here paints on.
    pub fn surface(&mut self, matrix: i32) -> Option<Surface<'_>> {
        let (buffer, white) = (self.0, self.white());
        // SAFETY: Only XVP's own BGRA, NV12 and P010 pools reach this method,
        // because a hardware picture is copied into one first, and the buffer
        // is locked for as long as the guard lives. Each plane
        // is checked for null and for a row wide enough for `width` before a
        // slice is made over `pitch * height` bytes, which Core Video
        // allocates for it. The planes do not overlap, and the returned
        // surface borrows the guard, so it cannot outlive the lock.
        unsafe {
            let width = CVPixelBufferGetWidth(buffer);
            let height = CVPixelBufferGetHeight(buffer);
            let format = CVPixelBufferGetPixelFormatType(buffer).to_be_bytes();
            let deep = matches!(&format, b"x420" | b"xf20");
            let full = matches!(&format, b"420f" | b"xf20");
            let planar = match &format {
                b"BGRA" => false,
                b"420v" | b"420f" | b"x420" | b"xf20" => true,
                _ => return None,
            };
            let (base, pitch) = if planar {
                (
                    CVPixelBufferGetBaseAddressOfPlane(buffer, 0),
                    CVPixelBufferGetBytesPerRowOfPlane(buffer, 0),
                )
            } else {
                (
                    CVPixelBufferGetBaseAddress(buffer),
                    CVPixelBufferGetBytesPerRow(buffer),
                )
            };
            let bytes = width.checked_mul(if !planar {
                4
            } else if deep {
                2
            } else {
                1
            })?;
            let len = prepare_plane(base, pitch, height, bytes)?;
            let plane = std::slice::from_raw_parts_mut(base, len);
            let mut uv_pitch = 0;
            let uv = if planar {
                // One sample of the colors is for two pixels, also at an odd edge.
                let bytes = bytes.checked_next_multiple_of(if deep { 4 } else { 2 })?;
                let ptr = CVPixelBufferGetBaseAddressOfPlane(buffer, 1);
                uv_pitch = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1);
                let len = prepare_plane(ptr, uv_pitch, height.div_ceil(2), bytes)?;
                std::slice::from_raw_parts_mut(ptr, len)
            } else {
                &mut []
            };
            Some(Surface {
                width,
                height,
                plane,
                pitch,
                uv,
                uv_pitch,
                deep,
                full,
                matrix,
                white,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_is_initialized_without_modifying_visible_pixels_or_guard_bytes() {
        let mut bytes = [71u8; 14];
        let base = bytes.as_mut_ptr();
        // SAFETY: Both valid geometries fit inside the exclusive 14-byte
        // array. Invalid dimensions are rejected before accessing base.
        unsafe {
            assert_eq!(prepare_plane(base, 6, 2, 4), Some(12));
            assert_eq!(prepare_plane(base, 6, 2, 6), Some(12));
            assert_eq!(prepare_plane(base, 3, 2, 4), None);
            assert_eq!(prepare_plane(base, usize::MAX, 2, 4), None);
        }
        assert_eq!(bytes, [71, 71, 71, 71, 0, 0, 71, 71, 71, 71, 0, 0, 71, 71]);
    }
}
