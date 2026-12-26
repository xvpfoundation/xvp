//! What a decoder has to know before the first packet.

/// The "magic cookie".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Info {
    /// How many samples of each channel a packet has, unless it says that it has fewer.
    pub samples: u32,
    /// How many bits a sample has.
    pub depth: u32,
    /// How fast the code for differences learns how large they are, in 512ths, and what it
    /// takes for their size at the start.
    pub speed: u32,
    pub mean: u32,
    /// The most low bits that it writes as they are. FFmpeg leaves this and the two above at
    /// zero if it packs nothing, and then no packet may use the code.
    pub limit: u32,
    pub channels: usize,
    pub rate: u32,
}

impl Info {
    /// Sixteen times as many samples as every encoder puts into a packet. No number in a
    /// file can ask for more memory than that.
    pub const MOST: u32 = 1 << 16;

    pub fn read(cookie: &[u8]) -> Option<Self> {
        // Old files have an atom with the name of the codec, and one around the cookie.
        let cookie = match cookie {
            [_, _, _, _, b'f', b'r', b'm', b'a', _, _, _, _, rest @ ..] => rest,
            _ => cookie,
        };
        let cookie = match cookie {
            [_, _, _, _, b'a', b'l', b'a', b'c', rest @ ..] => rest,
            _ => cookie,
        };
        // The version and the flags of a box. The cookie itself begins with the length of a
        // packet, and that is never zero.
        let cookie = cookie.strip_prefix(&[0; 4]).unwrap_or(cookie);
        // Hints about the longest run of zeros and the size of packets come before the rate.
        let &[
            a,
            b,
            c,
            d,
            version,
            depth,
            speed,
            mean,
            limit,
            channels,
            ref rest @ ..,
        ] = cookie.first_chunk::<24>()?;
        let info = Self {
            samples: u32::from_be_bytes([a, b, c, d]),
            depth: depth.into(),
            speed: speed.into(),
            mean: mean.into(),
            limit: limit.into(),
            channels: channels.into(),
            rate: u32::from_be_bytes(*rest.last_chunk()?),
        };
        let is_known = version == 0
            && matches!(info.depth, 16 | 20 | 24 | 32)
            && (1..=8).contains(&info.channels)
            && (1..=Self::MOST).contains(&info.samples)
            && info.rate > 0;
        is_known.then_some(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Apple writes it for a second of stereo.
    const COOKIE: &[u8; 24] =
        b"\0\0\x10\0\0\x10\x28\x0a\x0e\x02\0\xff\0\0\x20\x04\0\x0a\xc4\x40\0\0\xac\x44";

    #[test]
    fn a_cookie_is_found_behind_whatever_a_container_adds() {
        let info = Info {
            samples: 4096,
            depth: 16,
            speed: 40,
            mean: 10,
            limit: 14,
            channels: 2,
            rate: 44_100,
        };
        for front in [
            &b""[..],
            b"\0\0\0\0",
            b"\0\0\0\x24alac\0\0\0\0",
            b"\0\0\0\x0cfrmaalac\0\0\0\x24alac\0\0\0\0",
        ] {
            // The places of the channels can follow, or the end of a list of atoms.
            for behind in [
                &b""[..],
                b"\0\0\0\x18chan\0\0\0\0\0\x65\0\x02\0\0\0\0\0\0\0\0",
            ] {
                let cookie = [front, COOKIE, behind].concat();
                assert_eq!(Info::read(&cookie), Some(info), "{front:?}");
            }
            assert_eq!(Info::read(&[front, &COOKIE[..23]].concat()), None);
        }
        assert_eq!(Info::read(b""), None);
    }

    #[test]
    fn a_cookie_that_makes_no_sense_is_refused() {
        let read = |at: usize, value: u8| {
            let mut cookie = *COOKIE;
            cookie[at] = value;
            Info::read(&cookie).is_some()
        };
        // A packet of 65,536 samples is the longest one.
        assert!(read(1, 0) && !read(1, 1) && !read(0, 1));
        // A later version of the format.
        assert!(!read(4, 1));
        for (depth, is_known) in [
            (16, true),
            (20, true),
            (24, true),
            (32, true),
            (8, false),
            (0, false),
            (33, false),
        ] {
            assert_eq!(read(5, depth), is_known, "{depth} bits");
        }
        assert!(!read(9, 0) && read(9, 8) && !read(9, 9));
        // As FFmpeg writes it for sound that it does not pack.
        assert!(read(6, 0) && read(7, 0) && read(8, 0));
        let mut cookie = *COOKIE;
        cookie[20..].fill(0);
        assert_eq!(Info::read(&cookie), None);
        cookie = *COOKIE;
        cookie[..4].fill(0);
        assert_eq!(Info::read(&cookie), None);
    }
}
