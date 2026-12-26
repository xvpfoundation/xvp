//! Explicit SDR rendition of limited-range BT.2020 non-constant-luminance
//! pictures. Transfer functions follow BT.2100-3. The shoulder and gamut
//! clipping are this player's choices, independent of display metadata.

const STEPS: usize = 4096;

/// Select the transfer declared on the decoded picture.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    /// PQ, absolute luminance up to 10,000 cd/m².
    Pq,
    /// HLG, reference environment with black at zero and a 1,000 cd/m² peak.
    Hlg,
}

fn linear(x: f64, transfer: Transfer) -> f64 {
    match transfer {
        Transfer::Pq => {
            let v = x.powf(1.0 / 78.84375);
            ((v - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * v)).powf(16384.0 / 2610.0) * 100.0
        }
        Transfer::Hlg if x <= 0.5 => x * x / 3.0,
        Transfer::Hlg => (((x - 0.55991073) / 0.17883277).exp() + 0.28466892) / 12.0,
    }
}

fn encode(x: f64) -> u8 {
    let v = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (255.0 * v).round() as u8
}

fn index(x: f32) -> usize {
    (x.clamp(0.0, 1.0) * STEPS as f32 + 0.5) as usize
}

/// Per-stream lookup tables keep nonlinear powers off the pixel path.
pub struct Mapper {
    input: Vec<f32>,
    output: Vec<u8>,
    hlg: Option<Vec<f32>>,
}

impl Mapper {
    /// Allocate bounded tables once, outside the picture loop.
    pub fn new(transfer: Transfer) -> Self {
        let grid = (0..=STEPS).map(|i| i as f64 / STEPS as f64);
        Self {
            input: grid.clone().map(|x| linear(x, transfer) as f32).collect(),
            output: grid.clone().map(encode).collect(),
            hlg: (transfer == Transfer::Hlg)
                .then(|| grid.map(|x| (10.0 * x.powf(0.4)) as f32).collect()),
        }
    }

    /// Map one pixel, given as limited-range codes of ten bits. Output RGBA8.
    pub fn rgba(&self, y: u16, cb: u16, cr: u16) -> [u8; 4] {
        let y = (f32::from(y) - 64.0) / 876.0;
        let cb = (f32::from(cb) - 512.0) / 896.0;
        let cr = (f32::from(cr) - 512.0) / 896.0;
        let r = self.input[index(y + 1.4746 * cr)];
        let g = self.input[index(y - 0.164553 * cb - 0.571353 * cr)];
        let b = self.input[index(y + 1.8814 * cb)];
        let luma = 0.2627 * r + 0.678 * g + 0.0593 * b;
        // The HLG reference display uses a system gamma of 1.2. Index
        // through a square root to retain detail in the lowest scene stops.
        let scale = self
            .hlg
            .as_ref()
            .map_or(1.0, |table| table[index(luma.sqrt())]);
        let light = luma * scale;
        // Extended Reinhard on linear luminance. Reference white is 100
        // cd/m² and 1,000 cd/m² maps to full scale. Scale RGB together.
        let gain = scale * (1.0 + light / 100.0) / (1.0 + light);
        // Linear BT.2020 to linear BT.709, D65. Clip to the sRGB cube.
        let channel = |x| self.output[index(x * gain)];
        [
            channel(1.660491 * r - 0.587641 * g - 0.072850 * b),
            channel(-0.124550 * r + 1.1329 * g - 0.008350 * b),
            channel(-0.018151 * r - 0.100579 * g + 1.118_73 * b),
            255,
        ]
    }

    /// Map one active I420P10LE row to BGRA without reading or writing
    /// stride padding. Chroma is shared by adjacent pairs of luma samples.
    pub fn bgra_row(&self, y: &[u8], u: &[u8], v: &[u8], dst: &mut [u8]) -> bool {
        let width = u.len();
        if !(2..=8192).contains(&width)
            || !width.is_multiple_of(2)
            || y.len() != width * 2
            || v.len() != width
            || dst.len() != width * 4
        {
            return false;
        }
        let read = |plane: &[u8], i| u16::from_le_bytes([plane[i], plane[i + 1]]);
        for (x, pixel) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let c = x & !1;
            let [r, g, b, a] = self.rgba(read(y, x * 2), read(u, c), read(v, c));
            *pixel = [b, g, r, a];
        }
        true
    }

    /// Convert tightly packed I420P10 little-endian planes with even coded
    /// dimensions. Replicate chroma across each 2×2 block. Output RGBA8.
    pub fn map(&self, width: usize, height: usize, bytes: &[u8]) -> Option<Vec<u8>> {
        if width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || (width | height) & 1 != 0
            || width * height > 8 * 1024 * 1024
            || bytes.len() != width * height * 3
        {
            return None;
        }
        let (y, uv) = bytes.split_at(width * height * 2);
        let (u, v) = uv.split_at(uv.len() / 2);
        let read =
            |plane: &[u8], offset: usize| u16::from_le_bytes([plane[offset], plane[offset + 1]]);
        let mut out = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            for x in 0..width {
                let c = (row / 2) * width + (x & !1);
                out.extend_from_slice(&self.rgba(
                    read(y, (row * width + x) * 2),
                    read(u, c),
                    read(v, c),
                ));
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_levels_and_chroma() {
        let pq = Mapper::new(Transfer::Pq);
        let hlg = Mapper::new(Transfer::Hlg);
        assert!((linear(0.5080784215, Transfer::Pq) - 1.0).abs() < 1e-6);
        assert!((linear(0.75, Transfer::Hlg).powf(1.2) * 1000.0 - 203.15).abs() < 0.1);
        for (map, code, expected) in [
            (&pq, 64, 0),
            (&pq, 509, 188),
            (&pq, 723, 255),
            (&hlg, 721, 215),
            (&hlg, 940, 255),
        ] {
            let [r, g, b, a] = map.rgba(code, 512, 512);
            assert!(r.abs_diff(expected) <= 1, "{code} gave {r}");
            assert_eq!([r, r, 255], [g, b, a]);
        }
        let [r, g, b, _] = pq.rgba(400, 512, 700);
        assert!(r > g && r > b);
    }

    #[test]
    fn padded_bgra_matches_the_planar_reference_without_overwriting_padding() {
        let words = [64u16, 300, 509, 640, 721, 940, 495, 495, 473, 556, 556, 473];
        let data: Vec<_> = words.into_iter().flat_map(u16::to_le_bytes).collect();
        for transfer in [Transfer::Pq, Transfer::Hlg] {
            let map = Mapper::new(transfer);
            let reference = map.map(4, 2, &data).unwrap();
            let mut output = [13; 36];
            for i in 0..2 {
                let row = &mut output[i * 18..i * 18 + 16];
                let luma = &data[i * 8..i * 8 + 8];
                assert!(!map.bgra_row(&luma[..7], &data[16..20], &data[20..], row));
                assert!(!map.bgra_row(luma, &data[16..19], &data[20..], row));
                assert!(map.bgra_row(luma, &data[16..20], &data[20..], row));
                for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                    let j = i * 16 + x * 4;
                    assert_eq!(
                        *pixel,
                        [reference[j + 2], reference[j + 1], reference[j], 255]
                    );
                }
                assert_eq!(&output[i * 18 + 16..i * 18 + 18], &[13, 13]);
            }
        }
    }

    #[test]
    fn bounded_420_planes() {
        let pq = Mapper::new(Transfer::Pq);
        let input: Vec<_> = [64u16, 509, 723, 940, 512, 512]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let pixels = pq.map(2, 2, &input).unwrap();
        assert_eq!(pixels.len(), 16);
        assert_eq!([pixels[0], pixels[8], pixels[12]], [0, 255, 255]);
        for (w, h) in [(0, 2), (4, 1), (3, 2), (8192, 8192), (usize::MAX, 2)] {
            assert!(pq.map(w, h, &input).is_none());
        }
        assert!(pq.map(2, 2, &input[..11]).is_none());
    }
}
