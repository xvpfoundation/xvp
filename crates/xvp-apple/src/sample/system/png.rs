//! Decode a checked IMSC image with the PNG reader of the system.

use super::{Owned, Pointer, c_void, data, null};

enum Provider {}
enum Image {}
enum Space {}
enum Context {}

#[repr(C)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDataProviderCreateWithCFData(data: Pointer) -> Pointer;
    fn CGImageCreateWithPNGDataProvider(
        provider: Pointer,
        decode: *const f64,
        interpolate: bool,
        intent: i32,
    ) -> Pointer;
    fn CGImageGetWidth(image: Pointer) -> usize;
    fn CGImageGetHeight(image: Pointer) -> usize;
    fn CGColorSpaceCreateDeviceRGB() -> Pointer;
    fn CGBitmapContextCreate(
        bytes: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        pitch: usize,
        space: Pointer,
        info: u32,
    ) -> Pointer;
    fn CGContextDrawImage(context: Pointer, rect: Rect, image: Pointer);
}

/// Return RGBA with straight alpha, in the same row order as disc subtitles.
pub fn decode(bytes: &[u8], (width, height): (usize, usize)) -> Option<Vec<[u8; 4]>> {
    let source = data(bytes)?;
    let count = width.checked_mul(height)?;
    if count == 0 || count > 2048 * 2048 {
        return None;
    }
    let mut dots = vec![[0u8; 4]; count];
    // SAFETY: Each Create gives us one reference of its declared class. The
    // context borrows exactly height rows of four bytes per pixel, exclusively
    // until it is released here. No pointer into the vector escapes.
    unsafe {
        let provider = Owned::<Provider>::new(CGDataProviderCreateWithCFData(source.raw()))?;
        let image = Owned::<Image>::new(CGImageCreateWithPNGDataProvider(
            provider.raw(),
            null(),
            false,
            0,
        ))?;
        if CGImageGetWidth(image.raw()) != width || CGImageGetHeight(image.raw()) != height {
            return None;
        }
        let space = Owned::<Space>::new(CGColorSpaceCreateDeviceRGB())?;
        let premultiplied_last = 1;
        let context = Owned::<Context>::new(CGBitmapContextCreate(
            dots.as_mut_ptr().cast(),
            width,
            height,
            8,
            4 * width,
            space.raw(),
            premultiplied_last,
        ))?;
        let rect = Rect {
            x: 0.,
            y: 0.,
            width: width as f64,
            height: height as f64,
        };
        CGContextDrawImage(context.raw(), rect, image.raw());
    }
    for [r, g, b, alpha] in &mut dots {
        if *alpha != 0 && *alpha != 255 {
            let a = u32::from(*alpha);
            for channel in [r, g, b] {
                *channel = ((u32::from(*channel) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(dots)
}
