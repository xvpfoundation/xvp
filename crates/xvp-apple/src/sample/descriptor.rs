//! The descriptors of MPEG-4, in which the system wants the setup of older decoders.

// A tag, a length in four bytes as most writers have it, and what belongs to it.
fn part(tag: u8, body: &[&[u8]]) -> Vec<u8> {
    let size: usize = body.iter().map(|part| part.len()).sum();
    let mut out = vec![tag];
    out.extend([21, 14, 7, 0].map(|shift| {
        let more = if shift > 0 { 128 } else { 0 };
        (size >> shift & 127) as u8 | more
    }));
    out.extend(body.concat());
    out
}

/// An elementary stream descriptor for a kind of object and a kind of stream.
pub fn stream(object: u8, stream: u8, config: &[u8]) -> Vec<u8> {
    // Buffer size and bit rates, which nobody needs to know.
    let decoder = [object, stream << 2 | 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let config = part(5, &[config]);
    part(
        3,
        &[&[0; 3], &part(4, &[&decoder, &config]), &part(6, &[&[2]])],
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn lengths_count_what_is_inside() {
        let stream = super::stream(0x40, 5, &[0x11, 0x90]);
        let [
            3,
            128,
            128,
            128,
            size,
            0,
            0,
            0,
            4,
            128,
            128,
            128,
            20,
            0x40,
            0x15,
            ..,
        ] = stream[..]
        else {
            panic!("{stream:?}");
        };
        assert_eq!(usize::from(size), stream.len() - 5);
        assert!(stream.ends_with(&[5, 128, 128, 128, 2, 0x11, 0x90, 6, 128, 128, 128, 1, 2]));
        // A length has seven bits in each byte.
        let long = super::stream(0x40, 5, &[0; 300]);
        assert!(long.windows(5).any(|five| five == [5, 128, 128, 130, 44]));
    }
}
