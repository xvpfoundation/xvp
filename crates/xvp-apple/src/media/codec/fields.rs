//! FFmpeg owns the writable picture only during this callback. Retained
//! field bytes are copied into safe Rust, never stored as borrowed pointers.
use super::{Reader, Result, Sample, c_void, contain};
use crate::media::input::FieldMode;
use xvp_core::{
    fields::{First, Plane},
    telecine::{Cadence, FieldAction},
};

#[repr(C)]
pub(super) struct Picture {
    data: [*mut u8; 3],
    stride: [i32; 3],
    width: [i32; 3],
    height: [i32; 3],
    format: i32,
}

pub(super) type Filter = unsafe extern "C" fn(*mut c_void, *mut Picture, *mut Sample) -> i32;

pub(super) struct Fields {
    first: First,
    film: Option<Cadence>,
    fps: f64,
    format: Option<i32>,
    planes: [Plane; 3],
}

impl Fields {
    pub fn new(mode: FieldMode, fps: f64) -> Result<Self> {
        use FieldMode::*;
        let first = match mode {
            InterpolateTop | FilmTop => First::Top,
            InterpolateBottom | FilmBottom => First::Bottom,
        };
        let film = match mode {
            InterpolateTop | InterpolateBottom => None,
            FilmTop | FilmBottom => Some(Cadence::new(fps, 0., 0.).ok_or(-1)?),
        };
        Ok(Self {
            first,
            film,
            fps,
            format: None,
            planes: Default::default(),
        })
    }

    pub fn seek(&mut self, start: f64) -> Result<f64> {
        if self.film.is_none() {
            return Ok(start);
        }
        let film = Cadence::new(self.fps, 0., start).ok_or(-1)?;
        let preroll = film.start();
        self.planes = Default::default();
        self.format = None;
        self.film = Some(film);
        Ok(preroll)
    }

    pub fn complete(&self) -> bool {
        self.film.as_ref().is_none_or(Cadence::complete)
    }

    unsafe fn filter(&mut self, picture: &mut Picture, sample: &mut Sample) -> Option<i32> {
        let action = if let Some(film) = &mut self.film {
            if sample.measured_pts == 0 {
                return None;
            }
            let action = film.accept(sample.pts * 1e6)?;
            if action == FieldAction::Skip {
                return Some(0);
            }
            if self
                .format
                .replace(picture.format)
                .is_some_and(|f| f != picture.format)
            {
                return None;
            }
            if action != FieldAction::Retain {
                sample.pts = film.timestamp() / 1e6;
                sample.duration = 1.25 / self.fps;
                if action == FieldAction::Picture {
                    return Some(1);
                }
            }
            Some(action)
        } else {
            None
        };
        for (i, plane) in self.planes.iter_mut().enumerate() {
            let width = usize::try_from(picture.width[i]).ok()?;
            if width == 0 {
                continue;
            }
            let height = usize::try_from(picture.height[i]).ok()?;
            let stride = picture.stride[i] as isize;
            let ptr = picture.data[i];
            if ptr.is_null() || stride.unsigned_abs() < width || width > 32768 || height > 8192 {
                return None;
            }
            let mut rows: Vec<_> = (0..height)
                .map(|row| {
                    // SAFETY: field_picture supplies a live, exclusively writable
                    // AVFrame. Active rows do not overlap, including for negative
                    // strides. Never borrow or read the uninitialized padding.
                    unsafe {
                        std::slice::from_raw_parts_mut(ptr.offset(row as isize * stride), width)
                    }
                })
                .collect();
            if !plane.process(&mut rows, self.first, action) {
                return None;
            }
        }
        Some(i32::from(action != Some(FieldAction::Retain)))
    }
}

pub(super) unsafe extern "C" fn filter(
    ctx: *mut c_void,
    picture: *mut Picture,
    sample: *mut Sample,
) -> i32 {
    if ctx.is_null() || picture.is_null() || sample.is_null() {
        return -1;
    }
    contain(|| {
        // SAFETY: all three allocations are disjoint and exclusively borrowed
        // during the synchronous worker callback.
        let (reader, picture, sample) =
            unsafe { (&mut *ctx.cast::<Reader>(), &mut *picture, &mut *sample) };
        // SAFETY: field_picture supplies valid disjoint writable rows.
        unsafe { reader.fields.as_mut()?.filter(picture, sample) }
    })
    .flatten()
    .unwrap_or(-1)
}
