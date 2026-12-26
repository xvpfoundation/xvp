//! Adjust code values on the worker's private surfaces before drawing captions.
//! Only planes affected by the selected controls are visited.
use crate::paint::Surface;

#[cfg_attr(
    any(target_os = "ios", target_os = "macos", target_os = "tvos"),
    derive(serde::Deserialize),
    serde(deny_unknown_fields)
)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Adjustments {
    pub brightness: i16,
    pub contrast: u8,
    pub saturation: u8,
}

impl Adjustments {
    pub fn valid(self) -> bool {
        (-100..=100).contains(&self.brightness) && self.contrast <= 200 && self.saturation <= 200
    }

    pub fn neutral(self) -> bool {
        self.brightness == 0 && self.contrast == 100 && self.saturation == 100
    }

    pub fn apply(self, frame: &mut Surface<'_>) {
        if self.neutral() {
            return;
        }
        let contrast = f32::from(self.contrast) / 100.;
        let brightness = f32::from(self.brightness) / 100.;
        let saturation = f32::from(self.saturation) / 100.;
        let luma = |v: f32, black: f32, white: f32| {
            let mid = (black + white) * 0.5;
            (mid + (v - mid) * contrast + brightness * (white - black)).clamp(black, white)
        };
        if frame.uv.is_empty() {
            // Odd sizes and some RGB sources use BGRA. Preserve alpha and row padding.
            for row in frame.plane.chunks_exact_mut(frame.pitch) {
                for pixel in row[..frame.width * 4].as_chunks_mut::<4>().0 {
                    let [b, g, r, _] = pixel.map(f32::from);
                    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    let level = luma(y, 0., 255.);
                    for channel in &mut pixel[..3] {
                        *channel = (level + (f32::from(*channel) - y) * saturation).round() as u8;
                    }
                }
            }
            return;
        }
        let (black, white, center, extent) = match (frame.deep, frame.full) {
            (false, false) => (16., 235., 128., 112.),
            (false, true) => (0., 255., 128., 128.),
            (true, false) => (64., 940., 512., 448.),
            (true, true) => (0., 1023., 512., 512.),
        };
        if self.brightness != 0 || self.contrast != 100 {
            map_plane(frame.plane, frame.pitch, frame.width, frame.deep, |v| {
                luma(v, black, white)
            });
        }
        if self.saturation != 100 {
            map_plane(frame.uv, frame.uv_pitch, frame.width, frame.deep, |v| {
                center + ((v - center) * saturation).clamp(-extent, extent)
            });
        }
    }
}

// Build the transfer table on the stack. No per-pixel floating point or
// intermediate frame allocation on NV12 and P010.
fn map_plane(plane: &mut [u8], pitch: usize, width: usize, deep: bool, map: impl Fn(f32) -> f32) {
    if deep {
        let table: [u16; 1024] =
            std::array::from_fn(|i| (map(i as f32).round().min(1023.) as u16) << 6);
        for row in plane.chunks_exact_mut(pitch) {
            for word in row[..width * 2].as_chunks_mut::<2>().0 {
                *word = table[usize::from(u16::from_le_bytes(*word) >> 6)].to_le_bytes();
            }
        }
    } else {
        let table: [u8; 256] = std::array::from_fn(|i| map(i as f32).round() as u8);
        for row in plane.chunks_exact_mut(pitch) {
            for value in &mut row[..width] {
                *value = table[usize::from(*value)];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NORMAL: Adjustments = Adjustments {
        brightness: 0,
        contrast: 100,
        saturation: 100,
    };

    #[test]
    fn neutral_and_bounds() {
        assert!(NORMAL.valid() && NORMAL.neutral());
        assert!(
            !Adjustments {
                brightness: -101,
                ..NORMAL
            }
            .valid()
        );
        assert!(
            !Adjustments {
                contrast: 201,
                ..NORMAL
            }
            .valid()
        );
        assert!(
            !Adjustments {
                saturation: 201,
                ..NORMAL
            }
            .valid()
        );
        let mut frame = Surface {
            width: 2,
            height: 2,
            pitch: 4,
            plane: &mut [0, 255, 1, 2, 16, 235, 3, 4],
            uv: &mut [63, 54, 9, 10],
            uv_pitch: 4,
            deep: false,
            full: false,
            matrix: 1,
            white: 255,
        };
        NORMAL.apply(&mut frame);
        assert_eq!(frame.plane, [0, 255, 1, 2, 16, 235, 3, 4]);
        Adjustments {
            brightness: 10,
            saturation: 0,
            ..NORMAL
        }
        .apply(&mut frame);
        assert_eq!(frame.plane, [22, 235, 1, 2, 38, 235, 3, 4]);
        assert_eq!(frame.uv, [128, 128, 9, 10]);
    }

    #[test]
    fn p010_and_bgra_preserve_precision_and_alpha() {
        let mut frame = Surface {
            width: 2,
            height: 2,
            pitch: 4,
            plane: &mut [0; 8],
            uv: &mut [255; 4],
            uv_pitch: 4,
            deep: true,
            full: true,
            matrix: 1,
            white: 255,
        };
        Adjustments {
            brightness: 100,
            saturation: 0,
            ..NORMAL
        }
        .apply(&mut frame);
        assert_eq!(frame.plane, [192, 255, 192, 255, 192, 255, 192, 255]);
        assert_eq!(frame.uv, [0, 128, 0, 128]);
        let mut rgb = Surface {
            width: 1,
            height: 1,
            pitch: 5,
            plane: &mut [0, 0, 255, 175, 9],
            uv: &mut [],
            uv_pitch: 0,
            deep: false,
            full: true,
            matrix: 1,
            white: 255,
        };
        Adjustments {
            contrast: 0,
            saturation: 0,
            ..NORMAL
        }
        .apply(&mut rgb);
        assert_eq!(rgb.plane, [128, 128, 128, 175, 9]);
    }
}
