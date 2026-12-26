//! The header of a packet of one stream, as both kinds of files have it. Clause 2.4.3.6 of
//! ISO/IEC 13818-1, and clause 2.4.3.3 of ISO/IEC 11172-1 before it.

use crate::transmux::timestamp;

/// When the first picture or frame that begins in a packet is due, on a clock that starts
/// again after 33 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    /// When it is shown or heard.
    pub present: Option<u64>,
    /// When it is decoded, if that is another time.
    pub decode: Option<u64>,
}

/// What the header says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub stamp: Stamp,
    /// Which of the two kinds of sound it has, if they share a stream.
    pub part: Option<u8>,
    /// Whether only subscribers can read it.
    pub scrambled: bool,
    /// Bytes of the header.
    pub size: usize,
    /// Bytes behind it, if the packet says how long it is.
    pub rest: Option<usize>,
}

/// What comes of the first bytes of a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The header goes on behind them.
    Cut,
    /// This is no packet of pictures or sound.
    Strange,
    Whole(Head),
}

/// Read the header at the start of these bytes. `old` allows the form of MPEG-1, which only
/// program streams have.
pub fn read(bytes: &[u8], old: bool) -> Reading {
    let Some((start, rest)) = bytes.split_at_checked(6) else {
        let mark = [0, 0, 1];
        return if bytes.starts_with(&mark) || mark.starts_with(bytes) {
            Reading::Cut
        } else {
            Reading::Strange
        };
    };
    let &[0, 0, 1, 0xbd | 0xc0..=0xef | 0xfd, high, low] = start else {
        return Reading::Strange;
    };
    let Some(&first) = rest.first() else {
        return Reading::Cut;
    };
    let fields = match first >> 6 {
        2 => newer(rest),
        _ if old => older(rest),
        _ => return Reading::Strange,
    };
    let Reading::Whole(mut head) = fields else {
        return fields;
    };
    head.size += start.len();
    let length = usize::from(u16::from_be_bytes([high, low]));
    head.rest = (length > 0).then(|| (start.len() + length).saturating_sub(head.size));
    Reading::Whole(head)
}

fn newer(fields: &[u8]) -> Reading {
    let &[first, flags, size, ref rest @ ..] = fields else {
        return Reading::Cut;
    };
    let Some(fields) = rest.get(..size.into()) else {
        return Reading::Cut;
    };
    let present = timestamp(fields, None).filter(|_| flags & 0x80 != 0);
    let decode = fields.get(5..).and_then(|fields| timestamp(fields, None));
    Reading::Whole(Head {
        stamp: Stamp {
            present,
            decode: decode.filter(|_| flags & 0xc0 == 0xc0),
        },
        part: part(flags, fields),
        scrambled: first & 0x30 != 0,
        size: 3 + usize::from(size),
        rest: None,
    })
}

// The number that tells two kinds of sound apart. It stands at the very end, behind
// everything else that a header can have.
fn part(flags: u8, fields: &[u8]) -> Option<u8> {
    if flags & 1 == 0 {
        return None;
    }
    let sizes = [(0x80, 5), (0x20, 6), (0x10, 3), (8, 1), (4, 1), (2, 2)];
    let stated = sizes.iter().filter(|(flag, _)| flags & flag != 0);
    let decode = if flags & 0xc0 == 0xc0 { 5 } else { 0 };
    let before = decode + stated.map(|(_, size)| size).sum::<usize>();
    let (&more, mut fields) = fields.get(before..)?.split_first()?;
    // Whose length nobody needs to know here: private data, the header of a pack, a counter
    // and the size of a buffer.
    if more & 0x41 != 1 {
        return None;
    }
    for (flag, size) in [(0x80, 16), (0x20, 2), (0x10, 2)] {
        if more & flag != 0 {
            fields = fields.get(size..)?;
        }
    }
    match *fields {
        [size, part, ..] if size & 0x7f > 0 && part < 0x80 => Some(part),
        _ => None,
    }
}

fn older(fields: &[u8]) -> Reading {
    let filled = fields.iter().take_while(|&&byte| byte == 0xff).count();
    if filled > 16 {
        return Reading::Strange;
    }
    let mut size = filled;
    let first = |size: usize| fields.get(size).map(|byte| byte >> 4);
    // How much a decoder has to store.
    if first(size).is_some_and(|first| first >> 2 == 1) {
        size += 2;
    }
    let Some(kind) = first(size) else {
        return Reading::Cut;
    };
    let times = fields.get(size..).unwrap_or_default();
    let (count, least) = match kind {
        2 => (1, 5),
        3 => (2, 10),
        0 if times.starts_with(&[0x0f]) => (0, 1),
        _ => return Reading::Strange,
    };
    if times.len() < least {
        return Reading::Cut;
    }
    let time = |from: usize| timestamp(times.get(from..)?, None);
    Reading::Whole(Head {
        stamp: Stamp {
            present: time(0).filter(|_| count > 0),
            decode: time(5).filter(|_| count > 1),
        },
        size: size + least,
        ..Head::default()
    })
}

#[cfg(test)]
pub(in crate::file) mod tests {
    use super::*;

    /// A time as a header has it, with the bits in front of it.
    pub fn time(mark: u8, ticks: u64) -> [u8; 5] {
        let part = |shift: u32| (((ticks >> shift & 0x7fff) << 1 | 1) as u16).to_be_bytes();
        let ([b, c], [d, e]) = (part(15), part(0));
        [mark << 4 | ((ticks >> 30 & 7) << 1) as u8 | 1, b, c, d, e]
    }

    /// A packet of a stream. A length of zero says nothing about it.
    pub fn packet(id: u8, present: Option<u64>, decode: Option<u64>, data: &[u8]) -> Vec<u8> {
        let mut fields = Vec::new();
        let mut flags = 0;
        if let Some(present) = present {
            flags |= 0x80;
            fields.extend(time(if decode.is_some() { 3 } else { 2 }, present));
        }
        if let Some(decode) = decode {
            flags |= 0x40;
            fields.extend(time(1, decode));
        }
        let length = 3 + fields.len() + data.len();
        let length = u16::try_from(length).unwrap_or(0).to_be_bytes();
        let mut packet = vec![0, 0, 1, id, length[0], length[1], 0x80, flags];
        packet.push(fields.len() as u8);
        packet.extend(fields);
        packet.extend(data);
        packet
    }

    #[test]
    fn a_header_states_times_and_its_length() {
        let bytes = packet(0xe0, Some((1 << 33) - 1), Some(90_000), b"abc");
        let Reading::Whole(head) = read(&bytes, false) else {
            panic!("no header");
        };
        assert_eq!(head.stamp.present, Some((1 << 33) - 1));
        assert_eq!(head.stamp.decode, Some(90_000));
        assert_eq!((head.size, head.rest), (19, Some(3)));
        for size in 0..19 {
            assert_eq!(read(&bytes[..size], false), Reading::Cut, "{size}");
        }
    }

    #[test]
    fn what_fills_up_a_header_is_no_time() {
        let mut bytes = packet(0xe0, Some(90_000), None, &[]);
        bytes.extend([0xff; 5]);
        bytes[8] += 5;
        let Reading::Whole(head) = read(&bytes, false) else {
            panic!("no header");
        };
        assert_eq!(
            (head.stamp.present, head.stamp.decode),
            (Some(90_000), None)
        );
        assert_eq!(head.size, bytes.len());
    }

    #[test]
    fn whatever_is_no_header_of_pictures_or_sound_is_strange() {
        // Padding, a table of a program stream, another start and something else.
        for bytes in [
            &[0, 0, 1, 0xbe, 0, 9, 0x80][..],
            &[0, 0, 1, 0xbc, 0, 9, 0x80],
            &[0, 1],
        ] {
            assert_eq!(read(bytes, true), Reading::Strange, "{bytes:?}");
        }
        // The form of MPEG-1 has no place in a transport stream.
        let old = [0, 0, 1, 0xe0, 0, 9, 0x0f];
        assert_eq!(read(&old, false), Reading::Strange);
        assert!(matches!(read(&old, true), Reading::Whole(_)));
    }

    #[test]
    fn an_old_header_can_be_filled_up() {
        let mut bytes = vec![0, 0, 1, 0xc0, 0, 30, 0xff, 0xff, 0x40, 0x20];
        bytes.extend(time(3, 7200));
        bytes.extend(time(1, 3600));
        let Reading::Whole(head) = read(&bytes, true) else {
            panic!("no header");
        };
        assert_eq!(
            (head.stamp.present, head.stamp.decode),
            (Some(7200), Some(3600))
        );
        assert_eq!((head.size, head.rest), (20, Some(16)));
        for size in 0..20 {
            assert_eq!(read(&bytes[..size], true), Reading::Cut, "{size}");
        }
        bytes[6..].fill(0xff);
        assert_eq!(read(&bytes, true), Reading::Cut);
        assert_eq!(
            read(&[&bytes[..6], &[0xff; 17]].concat(), true),
            Reading::Strange
        );
    }

    #[test]
    fn two_kinds_of_sound_in_one_stream_have_numbers() {
        // A time, and then an extension with private data and the number behind it.
        let mut fields = time(2, 0).to_vec();
        fields.push(0x8f);
        fields.extend([0; 16]);
        fields.extend([0x81, 0x76]);
        let mut bytes = vec![0, 0, 1, 0xfd, 0, 0, 0x80, 0x81, fields.len() as u8];
        bytes.extend(&fields);
        let part = |bytes: &[u8]| match read(bytes, false) {
            Reading::Whole(head) => head.part,
            _ => None,
        };
        assert_eq!(part(&bytes), Some(0x76));
        // It says that there is none.
        *bytes.last_mut().unwrap() = 0xff;
        assert_eq!(part(&bytes), None);
        bytes[7] = 0x80;
        assert_eq!(part(&bytes), None);
    }

    #[test]
    fn scrambled_content_says_so() {
        let mut bytes = packet(0xe0, None, None, b"abc");
        bytes[6] |= 0x10;
        let Reading::Whole(head) = read(&bytes, false) else {
            panic!("no header");
        };
        assert!(head.scrambled);
        assert_eq!(head.stamp, Stamp::default());
    }
}
