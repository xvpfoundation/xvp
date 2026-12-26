//! Source-over composition on the decoder's private writable video surfaces.
//! Average coverage over each 2x2 chroma sample, including transparent pixels.
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
pub(crate) mod canvas;

/// A color in the numbers of a picture, and how opaque it is.
#[derive(Clone, Copy, Default)]
pub(crate) struct Shade {
    parts: [u32; 3],
    opaque: u32,
}

pub(crate) enum Ink<'a> {
    /// One color, and each byte says how much of it there is.
    Mask(Shade),
    /// Each byte is the number of a color.
    Palette(&'a [Shade; 256]),
}

/// One line, or two that share the samples of the colors. The first is even then.
pub(crate) struct Stripe<'a> {
    pub x: usize,
    pub y: usize,
    pub lines: [&'a [u8]; 2],
    pub ink: Ink<'a>,
}

pub(crate) struct Surface<'a> {
    pub width: usize,
    pub height: usize,
    pub plane: &'a mut [u8],
    pub pitch: usize,
    pub uv: &'a mut [u8],
    pub uv_pitch: usize,
    pub full: bool,
    pub deep: bool,
    pub matrix: i32,
    /// How bright paint gets at the most, of 255. HDR has a lot of room above white paper.
    pub white: u32,
}

fn mix(a: u32, old: u32, new: u32) -> u32 {
    if a == 255 {
        return new;
    }
    (old * (255 - a) + new * a + 127) / 255
}

fn channel(row: &mut [u8], i: usize, a: u32, color: u32, deep: bool) {
    if deep {
        let j = i * 2;
        let old = u16::from_le_bytes([row[j], row[j + 1]]) >> 6;
        let value = mix(a, u32::from(old), color * 4) as u16;
        row[j..j + 2].copy_from_slice(&(value << 6).to_le_bytes());
    } else {
        row[i] = mix(a, u32::from(row[i]), color) as u8;
    }
}
impl Ink<'_> {
    fn shade(&self, byte: u8) -> Shade {
        match self {
            Ink::Mask(shade) => Shade {
                opaque: (shade.opaque * u32::from(byte) + 127) / 255,
                ..*shade
            },
            Ink::Palette(shades) => shades[usize::from(byte)],
        }
    }
}
impl Surface<'_> {
    fn yuv(matrix: i32, full: bool, r: u32, g: u32, b: u32) -> [u32; 3] {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        let (kr, kb, cu, cv) = match matrix {
            1 => (54, 19, 138, 163), // BT.709
            9 => (67, 15, 136, 174), // BT.2020 non-constant luminance
            _ => (77, 29, 144, 183), // BT.601
        };
        let y = (kr * r + (256 - kr - kb) * g + kb * b + 128) >> 8;
        let chroma = |delta: i32| {
            (128 + if full {
                delta / 256
            } else {
                delta * 224 / (256 * 255)
            })
            .clamp(0, 255) as u32
        };
        [
            (if full { y } else { 16 + (y * 219 + 127) / 255 }) as u32,
            chroma((b - y) * cu),
            chroma((r - y) * cv),
        ]
    }
    /// Turn a color into the numbers of this picture.
    pub fn shade(&self, opaque: u8, rgb: [u8; 3]) -> Shade {
        // Some subtitles state their colors for the light of the film, and others for an
        // ordinary one, whose white would glare here. None of them says which. So only what is
        // brighter than paper gets darker, and keeps its hue.
        let brightest = rgb.into_iter().max().map_or(0, u32::from);
        let [r, g, b] = rgb.map(|part| match u32::from(part) {
            part if brightest > self.white => part * self.white / brightest,
            part => part,
        });
        let parts = if self.uv.is_empty() {
            [b, g, r]
        } else {
            Self::yuv(self.matrix, self.full, r, g, b)
        };
        Shade {
            parts,
            opaque: opaque.into(),
        }
    }
    /// Paint a picture that has a number for the color of each pixel, in a place with a left
    /// and an upper edge, a width and a height.
    pub fn draw(
        &mut self,
        dots: &[u8],
        argb: &[u32],
        size: (usize, usize),
        (x, y, width, height): (usize, usize, usize, usize),
    ) {
        if width == 0 || height == 0 || width > self.width || height > self.height {
            return;
        }
        let mut shades = [Shade::default(); 256];
        for (shade, argb) in shades.iter_mut().zip(argb) {
            let [opaque, rgb @ ..] = argb.to_be_bytes();
            *shade = self.shade(opaque, rgb);
        }
        let is_seen = |dot: &u8| shades[usize::from(*dot)].opaque > 0;
        let columns: Vec<_> = (0..width).map(|i| i * size.0 / width).collect();
        let mut scaled = [Vec::new(), Vec::new()];
        let mut row = 0;
        while row < height {
            let count = (height - row).min(2 - ((y + row) & 1));
            let sources = [row, row + count - 1].map(|row| {
                let start = row * size.1 / height * size.0;
                &dots[start..start + size.0]
            });
            // Most of a subtitle is empty, often whole lines.
            let first = sources
                .iter()
                .filter_map(|line| line.iter().position(is_seen));
            let last = sources
                .iter()
                .filter_map(|line| line.iter().rposition(is_seen));
            if let Some((first, last)) = first.min().zip(last.max()) {
                let from = columns.partition_point(|column| *column < first);
                let to = columns.partition_point(|column| *column <= last);
                for (scaled, source) in scaled.iter_mut().zip(sources) {
                    scaled.clear();
                    scaled.extend(columns[from..to].iter().map(|column| source[*column]));
                }
                let [upper, lower] = &scaled;
                self.paint(&Stripe {
                    x: x + from,
                    y: y + row,
                    lines: [upper, if count == 2 { lower } else { &[] }],
                    ink: Ink::Palette(&shades),
                });
            }
            row += count;
        }
    }
    pub fn paint(&mut self, stripe: &Stripe<'_>) {
        let bottom = self.height.saturating_sub(stripe.y).min(2);
        let lines = &stripe.lines[..bottom];
        let right = self.width.saturating_sub(stripe.x);
        if right == 0 {
            return;
        }
        if self.uv.is_empty() {
            for (j, line) in lines.iter().enumerate() {
                let row = &mut self.plane[(stripe.y + j) * self.pitch + stripe.x * 4..];
                let (pixels, _) = row.as_chunks_mut::<4>();
                for (pixel, byte) in pixels.iter_mut().zip(line.iter().take(right)) {
                    let shade = stripe.ink.shade(*byte);
                    for (old, new) in pixel.iter_mut().zip(shade.parts) {
                        *old = mix(shade.opaque, u32::from(*old), new) as u8;
                    }
                }
            }
            return;
        }
        let right = right.min(stripe.lines[0].len());
        let mut i = 0;
        while i < right {
            let x = stripe.x + i;
            let next = (i + 2 - (x & 1)).min(right);
            let (mut sum, mut u, mut v) = (0, 0, 0);
            for (j, line) in lines.iter().enumerate() {
                for (i, byte) in line.iter().enumerate().take(next).skip(i) {
                    let shade = stripe.ink.shade(*byte);
                    let (a, [luma, cb, cr]) = (shade.opaque, shade.parts);
                    if a == 0 {
                        continue;
                    }
                    let row = &mut self.plane[(stripe.y + j) * self.pitch..];
                    channel(row, stripe.x + i, a, luma, self.deep);
                    sum += a;
                    u += cb * a;
                    v += cr * a;
                }
            }
            if sum != 0 {
                let row = &mut self.uv[stripe.y / 2 * self.uv_pitch..];
                let x = x & !1;
                channel(row, x, (sum + 2) / 4, u / sum, self.deep);
                channel(row, x + 1, (sum + 2) / 4, v / sum, self.deep);
            }
            i = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corners_alpha_stride_and_bit_depth() {
        for deep in [false, true] {
            let mut pixels = [0; 24];
            let mut uv = [128; 12];
            let mut surface = Surface {
                width: 2,
                height: 2,
                plane: &mut pixels,
                pitch: 12,
                uv: &mut uv,
                uv_pitch: 12,
                full: false,
                deep,
                matrix: 1,
                white: 255,
            };
            surface.paint(&Stripe {
                x: 1,
                y: 1,
                lines: [&[255, 255], &[]],
                ink: Ink::Mask(surface.shade(255, [255; 3])),
            });
            assert_eq!(pixels[if deep { 15 } else { 13 }], 235);
            assert_eq!(&pixels[..12], &[0; 12]);
            assert_eq!(&uv[4..], &[128; 8]);
        }
    }
    #[test]
    fn palette_alpha_and_transparent_missing_entries() {
        let mut bytes = [0, 0, 0, 255, 1, 2, 3, 255];
        let mut surface = Surface {
            width: 2,
            height: 1,
            plane: &mut bytes,
            pitch: 8,
            uv: &mut [],
            uv_pitch: 0,
            full: true,
            deep: false,
            matrix: 1,
            white: 255,
        };
        surface.draw(&[0, 1], &[0x80ff0000], (2, 1), (0, 0, 2, 1));
        assert_eq!(bytes, [0, 0, 128, 255, 1, 2, 3, 255]);
    }
    #[test]
    fn a_larger_picture_has_the_dots_in_the_same_places() {
        const DOTS: [u8; 15] = [0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 2, 0, 0, 0, 0];
        const OPAQUE: [u32; 3] = [0, 255, 128];
        for (x, y) in [(0, 0), (1, 1), (2, 1), (5, 5)] {
            let (mut plane, mut uv) = ([20; 120], [128; 60]);
            Surface {
                width: 12,
                height: 10,
                plane: &mut plane,
                pitch: 12,
                uv: &mut uv,
                uv_pitch: 12,
                full: true,
                deep: false,
                matrix: 1,
                white: 255,
            }
            .draw(
                &DOTS,
                &OPAQUE.map(|opaque| opaque << 24 | 0xffffff),
                (5, 3),
                (x, y, 7, 5),
            );
            for (at, light) in plane.into_iter().enumerate() {
                let inside = (at % 12).checked_sub(x).zip((at / 12).checked_sub(y));
                let dot = inside
                    .filter(|(i, j)| *i < 7 && *j < 5)
                    .map_or(0, |(i, j)| DOTS[j * 3 / 5 * 5 + i * 5 / 7]);
                let expected = mix(OPAQUE[usize::from(dot)], 20, 255);
                assert_eq!(u32::from(light), expected, "{at} for {x} {y}");
            }
            assert_eq!(uv, [128; 60], "white has no color");
        }
    }
    #[test]
    fn white_does_not_glare_in_a_film_with_more_light() {
        let surface = |white| Surface {
            width: 0,
            height: 0,
            plane: &mut [],
            pitch: 0,
            uv: &mut [],
            uv_pitch: 0,
            full: true,
            deep: true,
            matrix: 9,
            white,
        };
        let shade = |white, rgb| surface(white).shade(255, rgb).parts;
        assert_eq!(shade(255, [255, 128, 0]), [0, 128, 255]);
        assert_eq!(shade(148, [255; 3]), [148; 3]);
        assert_eq!(shade(148, [255, 128, 0]), [0, 74, 148]);
        // It fits already.
        assert_eq!(shade(148, [148, 90, 0]), [0, 90, 148]);
    }
}
