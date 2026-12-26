//! Bound embedded album art before passing compressed bytes to an image decoder.
//! This inspects framing and dimensions only. Decoding can still fail.

/// MIME for a supported attached image within the compressed and pixel limits.
pub fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    let (kind, width, height) = if let Some(data) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") {
        let (width, height) = png(data)?;
        ("image/png", width, height)
    } else {
        let (width, height) = jpeg(
            bytes
                .strip_prefix(&[0xff, 0xd8])?
                .strip_suffix(&[0xff, 0xd9])?,
        )?;
        ("image/jpeg", width, height)
    };
    (width > 0 && height > 0 && width <= 4096 && height <= 4096 && width * height <= 8_388_608)
        .then_some(kind)
}

fn word(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}

fn png(data: &[u8]) -> Option<(u32, u32)> {
    let header = data.strip_prefix(b"\0\0\0\rIHDR")?;
    let width = word(header)?;
    let height = word(header.get(4..)?)?;
    // Never initiate animated playback from a cover. Account for each
    // chunk's length, type and checksum before advancing.
    let mut rest = data.get(25..)?;
    let mut image = false;
    for _ in 0..4096 {
        let size = usize::try_from(word(rest)?).ok()?;
        match rest.get(4..8)? {
            b"acTL" | b"IHDR" => return None,
            b"IDAT" => image = true,
            b"IEND" => return (size == 0 && rest.len() == 12 && image).then_some((width, height)),
            _ => {}
        }
        rest = rest.get(size.checked_add(12)?..)?;
    }
    None
}

fn jpeg(mut bytes: &[u8]) -> Option<(u32, u32)> {
    let mut dimensions = None;
    for _ in 0..512 {
        bytes = bytes.strip_prefix(&[0xff])?;
        while bytes.first() == Some(&0xff) {
            bytes = &bytes[1..];
        }
        let (&marker, rest) = bytes.split_first()?;
        let size = usize::from(u16::from_be_bytes(rest.get(..2)?.try_into().ok()?));
        let payload = rest.get(2..size)?;
        match marker {
            0xc0..=0xc2 if dimensions.is_none() => {
                let height = u16::from_be_bytes(payload.get(1..3)?.try_into().ok()?);
                let width = u16::from_be_bytes(payload.get(3..5)?.try_into().ok()?);
                dimensions = Some((width.into(), height.into()));
            }
            0xda => return dimensions,
            0xc4 | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => {}
            _ => return None,
        }
        bytes = rest.get(size..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_truncated_and_oversized_headers() {
        let mut picture = vec![
            0xff, 0xd8, 0xff, 0xe0, 0, 3, 7, 0xff, 0xc0, 0, 8, 8, 1, 14, 1, 224, 1, 0xff, 0xda, 0,
            2, 0xff, 0xd9,
        ];
        assert_eq!(mime(&picture), Some("image/jpeg"));
        for size in 0..picture.len() {
            assert!(mime(&picture[..size]).is_none());
        }
        picture[12] = 17;
        assert!(mime(&picture).is_none());
        picture[12] = 1;
        picture[5] = 0;
        assert!(mime(&picture).is_none());
    }

    #[test]
    fn static_png_only() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\xe0\0\0\x01\x0e".to_vec();
        png.resize(33, 0);
        png.extend_from_slice(b"\0\0\0\x01IDATxxxxx\0\0\0\0IENDxxxx");
        assert_eq!(mime(&png), Some("image/png"));
        for size in 0..png.len() {
            assert!(mime(&png[..size]).is_none());
        }
        png[37..41].copy_from_slice(b"acTL");
        assert!(mime(&png).is_none());
        png[33..37].fill(0xff);
        assert!(mime(&png).is_none());
    }
}
