//! Draws subtitles that are pictures into the pictures of a film.
//!
//! So they are wherever the film is: in a copy of the picture and in the small window of the
//! system, which only shows the film.

use super::SampleBuffer;
use crate::paint::Surface;
use xvp_core::captions::Picture;

impl SampleBuffer {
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
