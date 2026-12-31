//! One worker-local compositor. Only a privately owned pixel buffer is
//! modified. A hardware decoder's surface may be a reference for later
//! pictures, so the caller replaces it with a copy before anything is drawn.
#![allow(unsafe_code)]
mod ass;
use super::{Options, Result};
use crate::paint::{Surface, canvas::Canvas};
use std::{
    collections::VecDeque,
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};

#[repr(C)]
#[derive(Default)]
struct Bitmap {
    data: *const u8,
    colors: *const u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    stride: i32,
    count: i32,
    canvas_width: i32,
    canvas_height: i32,
}
struct Tile {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    indices: Vec<u8>,
    colors: Vec<u32>,
    canvas: (usize, usize),
}

struct DisplaySet {
    start: f64,
    end: f64,
    tiles: Vec<Tile>,
    bytes: usize,
}
type Ref = *mut c_void;
unsafe extern "C" {
    fn xvp_bitmap(decoder: Ref, index: u32, bitmap: *mut Bitmap) -> i32;
    fn CMSampleBufferGetImageBuffer(sample: Ref) -> Ref;
    fn CVPixelBufferGetWidth(buffer: Ref) -> usize;
    fn CVPixelBufferGetHeight(buffer: Ref) -> usize;
}

impl Tile {
    fn paint(&self, surface: &mut Surface<'_>) {
        let (w, h) = self.canvas;
        let (x, y, width, height) = if w > 0 && h > 0 {
            (
                self.x * surface.width / w,
                self.y * surface.height / h,
                self.width * surface.width / w,
                self.height * surface.height / h,
            )
        } else {
            (self.x, self.y, self.width, self.height)
        };
        let size = (self.width, self.height);
        surface.draw(&self.indices, &self.colors, size, (x, y, width, height));
    }
}

pub(super) struct Compositor {
    picture: Option<crate::picture::Adjustments>,
    text: Option<ass::Renderer>,
    sets: VecDeque<DisplaySet>,
    delay: Arc<AtomicI64>,
    external: bool,
}
impl Compositor {
    pub fn new(native: Ref, options: &Options, duration: f64) -> Result<Self> {
        Ok(Self {
            picture: options.picture,
            text: if options.document.is_some() || options.subtitle_track.is_some() {
                ass::Renderer::new(native, options.document.as_deref(), duration)?
            } else {
                None
            },
            sets: VecDeque::new(),
            delay: options.delay.clone(),
            external: options.document.is_some(),
        })
    }
    pub fn reset(&mut self) {
        self.sets.clear();
        if !self.external
            && let Some(text) = &mut self.text
        {
            text.flush();
        }
    }
    pub fn packet(&mut self, raw: &str, ass: bool, start: f64, duration: f64) {
        if !self.external
            && let Some(text) = &mut self.text
        {
            text.packet(raw, ass, start, duration);
        }
    }
    pub fn bitmap(&mut self, native: Ref, start: f64, duration: f64) {
        if self.external || !start.is_finite() {
            return;
        }
        let mut set = DisplaySet {
            start,
            end: start + duration,
            tiles: Vec::new(),
            bytes: 0,
        };
        const LIMIT: usize = 16 * 1024 * 1024;
        for index in 0..64 {
            let mut b = Bitmap::default();
            // SAFETY: pointers belong to this decoder until the next packet.
            if unsafe { xvp_bitmap(native, index, &mut b) } == 0 {
                break;
            }
            if b.x < 0
                || b.y < 0
                || !(1..=8192).contains(&b.width)
                || !(1..=8192).contains(&b.height)
                || !(b.width..=32768).contains(&b.stride)
                || !(1..=256).contains(&b.count)
            {
                continue;
            }
            let (width, height) = (b.width as usize, b.height as usize);
            set.bytes += width * height + b.count as usize * 4;
            if set.bytes > LIMIT {
                return;
            }
            let mut indices = Vec::with_capacity(width * height);
            for row in 0..height {
                // SAFETY: The adapter returns a rectangle only with non-null
                // data of `stride` bytes for each of `height` rows, and the
                // checks above hold `width <= stride`. The bytes are copied
                // before the next packet replaces them.
                indices.extend_from_slice(unsafe {
                    std::slice::from_raw_parts(b.data.add(row * b.stride as usize), width)
                });
            }
            // SAFETY: A bitmap rectangle carries a non-null palette of 256
            // entries, and `count` is at most 256. The entries are copied.
            let colors = unsafe { std::slice::from_raw_parts(b.colors, b.count as usize) }.to_vec();
            set.tiles.push(Tile {
                x: b.x as usize,
                y: b.y as usize,
                width,
                height,
                indices,
                colors,
                canvas: (
                    b.canvas_width.max(0) as usize,
                    b.canvas_height.max(0) as usize,
                ),
            });
        }
        // A PGS clear packet is an empty display set, with the same timing rules.
        while self.sets.len() >= 32
            || self.sets.iter().map(|s| s.bytes).sum::<usize>() + set.bytes > LIMIT
        {
            self.sets.pop_front();
        }
        self.sets.push_back(set);
    }
    pub fn delay_seconds(&self) -> f64 {
        self.delay.load(Ordering::Relaxed) as f64 / 1000.
    }

    /// Draw the active subtitles and picture adjustments. Return whether
    /// subtitle pixels were drawn.
    ///
    /// A `shared` picture belongs to the hardware decoder. `private` replaces
    /// the sample with a copy and is called only when there is something to
    /// draw, so most pictures reach the display without a copy.
    pub fn render(
        &mut self,
        mut sample: Ref,
        pts: f64,
        matrix: i32,
        shared: bool,
        private: impl FnOnce(&mut Ref) -> bool,
    ) -> bool {
        let time = pts - self.delay_seconds();
        while self.sets.get(1).is_some_and(|s| s.start <= time) {
            self.sets.pop_front();
        }
        let active = self
            .sets
            .front()
            .filter(|s| s.start <= time && time < s.end && !s.tiles.is_empty());
        // SAFETY: frame has a retained CMSampleBuffer and has not crossed the queue.
        let buffer = unsafe { CMSampleBufferGetImageBuffer(sample) };
        if buffer.is_null() {
            return false;
        }
        // SAFETY: The image buffer is non-null and retained by the sample.
        let (w, h) = unsafe {
            (
                CVPixelBufferGetWidth(buffer),
                CVPixelBufferGetHeight(buffer),
            )
        };
        let glyphs = self.text.as_mut().and_then(|r| r.render(w, h, time));
        let captioned = glyphs.is_some() || active.is_some();
        if !captioned && self.picture.is_none() {
            return false;
        }
        let buffer = if shared {
            if !private(&mut sample) {
                return false;
            }
            // SAFETY: The copy succeeded, so the sample is a new retained
            // CMSampleBuffer that this worker owns.
            let copy = unsafe { CMSampleBufferGetImageBuffer(sample) };
            if copy.is_null() {
                return false;
            }
            copy
        } else {
            buffer
        };
        // SAFETY: As above. The buffer is private to this worker.
        let Some(mut canvas) = (unsafe { Canvas::new(buffer) }) else {
            return false;
        };
        let Some(mut surface) = canvas.surface(matrix) else {
            return false;
        };
        if let Some(picture) = self.picture {
            picture.apply(&mut surface);
        }
        if let Some(set) = active {
            for tile in &set.tiles {
                tile.paint(&mut surface);
            }
        }
        if let Some(images) = glyphs {
            images.paint(&mut surface);
        }
        captioned
    }
}
