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
    if let Some(png) = picture.png() {
        if width <= surface.width
            && height <= surface.height
            && let Some(dots) = super::system::png::decode(png, size)
        {
            paint_png(surface, &dots, size, (x, y, width, height));
        }
        return;
    }
    surface.draw(
        picture.dots(),
        &picture.colors(),
        size,
        (x, y, width, height),
    );
}

// Two lines of 128 pixels fit in a palette without reducing the colors.
// Keep pixels sharing a chroma sample together even at an odd origin.
fn paint_png(
    surface: &mut Surface<'_>,
    dots: &[[u8; 4]],
    size: (usize, usize),
    (x, y, width, height): (usize, usize, usize, usize),
) {
    use crate::paint::{Ink, Shade, Stripe};
    let indices: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut shades = [Shade::default(); 256];
    let mut row = 0;
    while row < height {
        let lines = (height - row).min(2 - ((y + row) & 1));
        let mut col = 0;
        while col < width {
            let columns = (width - col).min(128 - ((x + col) & 1));
            for j in 0..lines {
                let base = (row + j) * size.1 / height * size.0;
                for i in 0..columns {
                    let [rgb @ .., alpha] = dots[base + (col + i) * size.0 / width];
                    shades[j * 128 + i] = surface.shade(alpha, rgb);
                }
            }
            surface.paint(&Stripe {
                x: x + col,
                y: y + row,
                lines: [
                    &indices[..columns],
                    &indices[128..128 + (lines - 1) * columns],
                ],
                ink: Ink::Palette(&shades),
            });
            col += columns;
        }
        row += lines;
    }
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
        // Even two tall masks must leave a gap between the languages.
        let scale = (surface.width as f64 / 640.).min(surface.height as f64 * 0.38 / h as f64);
        let width = (w as f64 * scale).round() as usize;
        let height = (h as f64 * scale).round() as usize;
        let x = (surface.width - width) / 2;
        let margin = surface.height / 16;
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
