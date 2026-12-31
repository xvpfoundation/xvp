//! libass owns style parsing, shaping and rasterization. No library handle or
//! borrowed glyph mask leaves its worker. External scripts live across seeks.
use super::{Ref, Result};
use crate::paint::{Ink, Stripe, Surface};
use std::{
    ffi::{CString, c_char},
    ptr,
};

#[repr(C)]
struct Image {
    width: i32,
    height: i32,
    stride: i32,
    bitmap: *const u8,
    color: u32,
    x: i32,
    y: i32,
    next: *const Image,
    kind: i32,
}
unsafe extern "C" {
    fn xvp_extra(decoder: Ref, index: i32, size: *mut i32) -> *const u8;
    fn xvp_bitmap_track(decoder: Ref) -> i32;
    fn xvp_ass_events(track: Ref) -> i32;
    fn ass_set_check_readorder(track: Ref, check: i32);
    fn xvp_ass_library() -> Ref;
    fn ass_library_done(library: Ref);
    fn ass_add_font(library: Ref, name: *const c_char, data: *const u8, size: i32);
    fn ass_renderer_init(library: Ref) -> Ref;
    fn ass_renderer_done(renderer: Ref);
    fn ass_set_fonts(
        renderer: Ref,
        font: *const c_char,
        family: *const c_char,
        provider: i32,
        config: *const c_char,
        update: i32,
    );
    fn ass_set_cache_limits(renderer: Ref, glyphs: i32, megabytes: i32);
    fn ass_set_frame_size(renderer: Ref, w: i32, h: i32);
    fn ass_set_storage_size(renderer: Ref, w: i32, h: i32);
    fn ass_new_track(library: Ref) -> Ref;
    fn ass_read_memory(library: Ref, data: *mut u8, size: usize, codepage: *const c_char) -> Ref;
    fn ass_free_track(track: Ref);
    fn ass_process_codec_private(track: Ref, data: *const u8, size: i32);
    fn ass_process_chunk(track: Ref, data: *const u8, size: i32, start: i64, duration: i64);
    fn ass_configure_prune(track: Ref, delay: i64);
    fn ass_flush_events(track: Ref);
    fn ass_render_frame(renderer: Ref, track: Ref, ms: i64, change: *mut i32) -> *const Image;
}

const DEFAULT:&[u8]=b"[Script Info]
ScriptType: v4.00+
PlayResX: 640
PlayResY: 360
ScaledBorderAndShadow: yes
[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Helvetica,24,&H00FFFFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,1.6,1,2,16,16,18,1
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
";

pub(super) struct Renderer {
    library: Ref,
    renderer: Ref,
    track: Ref,
    resolution: (usize, usize),
    sequence: u64,
}

impl Renderer {
    pub fn new(native: Ref, document: Option<&str>, duration: f64) -> Result<Option<Self>> {
        // SAFETY: `native` is the open decoder that the caller owns on this thread.
        if document.is_none() && unsafe { xvp_bitmap_track(native) } != 0 {
            return Ok(None);
        }
        // SAFETY: No preconditions. `this` owns the library, and later the
        // renderer and track, until Drop. Null is checked below.
        let library = unsafe { xvp_ass_library() };
        let mut this = Self {
            library,
            renderer: ptr::null_mut(),
            track: ptr::null_mut(),
            resolution: (0, 0),
            sequence: 0,
        };
        if this.library.is_null() {
            return Err(-9);
        }
        let mut bytes = 0;
        for index in 0..64 {
            let mut size = 0;
            // SAFETY: The open decoder checks the index and writes the size
            // through a live reference. The bytes it returns belong to the
            // decoder, which outlives this call.
            let data = unsafe { xvp_extra(native, index, &mut size) };
            if data.is_null()
                || !(1..=8 * 1024 * 1024).contains(&size)
                || bytes + size > 16 * 1024 * 1024
            {
                continue;
            }
            bytes += size;
            let name = CString::new(format!("attachment-{index}.ttf")).map_err(|_| -9)?;
            // SAFETY: `data` is non-null and holds `size` bytes, both checked
            // above. libass copies the name and the bytes into its private
            // font store before it returns.
            unsafe {
                ass_add_font(this.library, name.as_ptr(), data, size);
            }
        }
        // SAFETY: The library is non-null. The renderer is checked before
        // use. The font arguments are a static string or null, which libass
        // reads as "no file" and "no configuration".
        unsafe {
            this.renderer = ass_renderer_init(this.library);
            if this.renderer.is_null() {
                return Err(-9);
            }
            ass_set_cache_limits(this.renderer, 2048, 16);
            ass_set_fonts(
                this.renderer,
                ptr::null(),
                c"Helvetica".as_ptr(),
                1,
                ptr::null(),
                0,
            );
        }
        if let Some(script) = document
            && !script
                .trim_start_matches('\u{feff}')
                .trim_start()
                .starts_with('<')
            && script
                .lines()
                .any(|line| line.trim().eq_ignore_ascii_case("[Events]"))
        {
            let mut bytes = script.as_bytes().to_vec();
            // SAFETY: The pointer and length describe a private buffer. libass
            // copies it before parsing and keeps no pointer to it.
            this.track = unsafe {
                ass_read_memory(this.library, bytes.as_mut_ptr(), bytes.len(), ptr::null())
            };
            if !this.track.is_null() {
                return Ok(Some(this));
            }
        }
        // SAFETY: The library is non-null. Null is checked below.
        this.track = unsafe { ass_new_track(this.library) };
        if this.track.is_null() {
            return Err(-9);
        }
        let mut size = 0;
        // SAFETY: As for the attachments above. Index -1 asks for the header
        // of the selected subtitle track.
        let header = unsafe { xvp_extra(native, -1, &mut size) };
        // SAFETY: The track is non-null. Either buffer holds at least the
        // stated number of bytes, and libass copies what it reads.
        unsafe {
            if document.is_none() && !header.is_null() && (1..=1024 * 1024).contains(&size) {
                ass_process_codec_private(this.track, header, size);
            } else {
                ass_process_codec_private(this.track, DEFAULT.as_ptr(), DEFAULT.len() as i32);
            }
        }
        if let Some(script) = document {
            for cue in xvp_core::captions::parse_for_media(script, None, duration).ok_or(-9)? {
                this.plain(
                    &cue.text,
                    cue.start,
                    cue.end - cue.start,
                    cue.placement,
                    &cue.styles,
                );
            }
        } else {
            // SAFETY: The track is non-null and both calls only set fields on it.
            unsafe {
                // Packet order comes from the demuxer. Avoid allocating a sparse
                // deduplication bitmap indexed by attacker-controlled ReadOrder.
                ass_set_check_readorder(this.track, 0);
                ass_configure_prune(this.track, 65_000);
            }
        }
        Ok(Some(this))
    }

    fn chunk(&self, data: &str, start: f64, duration: f64) {
        if data.len() > 65536
            || !duration.is_finite()
            || !(0.0..=86400.).contains(&duration)
            || start.abs() > 1e10
        {
            return;
        }
        // SAFETY: A constructed renderer always has a track. The length is
        // bounded above and fits in an `i32`. libass copies the bytes.
        unsafe {
            ass_process_chunk(
                self.track,
                data.as_ptr(),
                data.len() as i32,
                (start * 1000.).round() as i64,
                (duration * 1000.).round() as i64,
            );
        }
    }
    fn plain(
        &mut self,
        text: &str,
        start: f64,
        duration: f64,
        placement: Option<xvp_core::captions::Placement>,
        styles: &[xvp_core::captions::StyleRun],
    ) {
        let escaped = crate::caption_text::escaped(text, styles);
        // Use the default script's 640 x 360 canvas. Only validated numeric
        // fields can form override tags. User text remains escaped.
        let tag = placement.map_or_else(String::new, |p| {
            let anchor = 7 + (p.anchor_x * 2.) as i32 - 3 * (p.anchor_y * 2.) as i32;
            format!(r"{{\an{anchor}\pos({:.2},{:.2})}}", p.x * 640., p.y * 360.)
        });
        self.chunk(
            &format!("{},0,Default,,0,0,0,,{tag}{escaped}", self.sequence),
            start,
            duration,
        );
        self.sequence += 1;
    }
    pub fn packet(&mut self, raw: &str, styled: bool, start: f64, duration: f64) {
        // Pruning handles normal playback. Also bound streams containing
        // many overlapping or far-future events.
        // SAFETY: A constructed renderer always has a track. This reads one field.
        if unsafe { xvp_ass_events(self.track) } >= 1024 {
            return;
        }
        if styled {
            self.chunk(raw, start, duration);
        } else if let Some(text) = xvp_core::captions::packet(raw, false) {
            self.plain(&text, start, duration, None, &[]);
        }
    }
    pub fn flush(&mut self) {
        // SAFETY: A constructed renderer always has a track.
        unsafe {
            ass_flush_events(self.track);
        }
        self.sequence = 0;
    }
    pub fn render(&mut self, width: usize, height: usize, time: f64) -> Option<Images<'_>> {
        if (width, height) != self.resolution {
            self.resolution = (width, height);
            // SAFETY: A constructed renderer is non-null. The sizes come from
            // a decoded picture and fit in an `i32`.
            unsafe {
                ass_set_frame_size(self.renderer, width as i32, height as i32);
                ass_set_storage_size(self.renderer, width as i32, height as i32);
            }
        }
        // SAFETY: The renderer and track are non-null and belong together.
        // A null change pointer asks libass not to report one.
        let head = unsafe {
            ass_render_frame(
                self.renderer,
                self.track,
                (time * 1000.).round() as i64,
                ptr::null_mut(),
            )
        };
        // SAFETY: libass returns null or the head of a list that stays valid
        // until the next call on this renderer. The returned borrow of
        // `self` prevents that call while the images are in use.
        unsafe { head.as_ref() }.map(Images)
    }
}
impl Drop for Renderer {
    fn drop(&mut self) {
        // SAFETY: Each handle is owned here and freed once, the track and the
        // renderer before the library that created them. A constructor that
        // failed part of the way left the rest null.
        unsafe {
            if !self.track.is_null() {
                ass_free_track(self.track);
            }
            if !self.renderer.is_null() {
                ass_renderer_done(self.renderer);
            }
            if !self.library.is_null() {
                ass_library_done(self.library);
            }
        }
    }
}
pub(super) struct Images<'a>(&'a Image);
impl Images<'_> {
    pub fn paint(self, surface: &mut Surface<'_>) {
        let mut node = Some(self.0);
        let mut budget = 32 * 1024 * 1024;
        for _ in 0..4096 {
            let Some(image) = node else {
                break;
            };
            // SAFETY: Each node points to the next image of the same frame or
            // to null. The list lives as long as the borrow held by `self`.
            node = unsafe { image.next.as_ref() };
            if image.x < 0
                || image.y < 0
                || image.width <= 0
                || image.height <= 0
                || image.bitmap.is_null()
                || image.stride < image.width
            {
                continue;
            }
            let (width, height, stride) = (
                image.width as usize,
                image.height as usize,
                image.stride as usize,
            );
            if width * height > budget {
                break;
            }
            budget -= width * height;
            let [red, green, blue, clear] = image.color.to_be_bytes();
            let shade = surface.shade(255 - clear, [red, green, blue]);
            // The final mask row has no guaranteed padding. Borrow only initialized bytes.
            let mut row = 0;
            while row < height {
                let rows = (height - row).min(2 - ((image.y as usize + row) & 1));
                let mut lines: [&[u8]; 2] = [&[], &[]];
                for (j, mask) in lines.iter_mut().take(rows).enumerate() {
                    // SAFETY: The bitmap is non-null and holds `stride` bytes
                    // for every row but the last, which holds `width`. The
                    // row index is below `height` and `width <= stride`.
                    *mask = unsafe {
                        std::slice::from_raw_parts(image.bitmap.add((row + j) * stride), width)
                    };
                }
                surface.paint(&Stripe {
                    x: image.x as usize,
                    y: image.y as usize + row,
                    lines,
                    ink: Ink::Mask(shade),
                });
                row += rows;
            }
        }
    }
}
