//! Draws subtitles that are pictures into the pictures of a film.
//!
//! So they are wherever the film is: in a copy of the picture and in the small window of the
//! system, which only shows the film.

use super::SampleBuffer;
use crate::paint::Surface;
use xvp_core::captions::Picture;

impl SampleBuffer {
    /// Width and height of the decoded picture in here, with square pixels.
    pub fn extent(&self) -> Option<(u32, u32)> {
        self.0.pixels().map(|pixels| pixels.square())
    }

    /// Draw on the picture in here, the last one on top. It is decoded, and nobody has it yet.
    pub fn draw<'a>(&mut self, pictures: impl Iterator<Item = &'a Picture>) {
        let mut pictures = pictures.peekable();
        if pictures.peek().is_none() {
            return;
        }
        let Some(pixels) = self.0.pixels() else {
            return;
        };
        let matrix = pixels.matrix();
        if let Some(mut canvas) = pixels.canvas()
            && let Some(mut surface) = canvas.surface(matrix)
        {
            pictures.for_each(|picture| draw(picture, &mut surface));
        }
    }
}

fn draw(picture: &Picture, surface: &mut Surface<'_>) {
    let across = |part: f64| (part * surface.width as f64).round() as usize;
    let down = |part: f64| (part * surface.height as f64).round() as usize;
    let place = picture.place;
    let (width, height) = (across(place.width), down(place.height));
    let x = across(place.left).min(surface.width.saturating_sub(width));
    let y = down(place.top).min(surface.height.saturating_sub(height));
    let size = (picture.width as usize, picture.height as usize);
    surface.draw(
        picture.dots(),
        &picture.colors(),
        size,
        (x, y, width, height),
    );
}

impl SampleBuffer {
    /// A coverage mask from Core Text, laid out on a 640 point wide picture.
    /// Use the same color conversion and paper white as picture subtitles.
    pub fn caption(
        &mut self,
        mask: &[u8],
        size: (usize, usize),
        ink: u32,
        background: u32,
        above: bool,
    ) {
        let (w, h) = size;
        if w == 0 || h == 0 || w > 640 || h > 320 || mask.len() != w * h {
            return;
        }
        let Some(pixels) = self.0.pixels() else {
            return;
        };
        let matrix = pixels.matrix();
        let Some(mut canvas) = pixels.canvas() else {
            return;
        };
        let Some(mut surface) = canvas.surface(matrix) else {
            return;
        };
        let scale = (surface.width as f64 / 640.).min(surface.height as f64 * 0.45 / h as f64);
        let width = (w as f64 * scale).round() as usize;
        let height = (h as f64 * scale).round() as usize;
        let x = (surface.width - width) / 2;
        let margin = surface.height / 12;
        let y = if above {
            margin
        } else {
            surface.height - height - margin
        };
        let colors: [u32; 256] = std::array::from_fn(|i| {
            let foreground = ink.to_be_bytes();
            let behind = background.to_be_bytes();
            let a = i as u32 * u32::from(foreground[0]);
            let b = (255 * 255 - a) * u32::from(behind[0]) / 255;
            let channel = |k: usize| {
                (a * u32::from(foreground[k]) + b * u32::from(behind[k])) / (a + b).max(1)
            };
            ((a + b) / 255) << 24 | channel(1) << 16 | channel(2) << 8 | channel(3)
        });
        surface.draw(mask, &colors, size, (x, y, width, height));
    }
}
