//! DVB teletext subtitle pages. EN 300 472 supplies the packets and EN 300 706
//! the page controls, row addressing and Latin character tables.

use super::Cue;

/// One decoder per selected track. A page has a header followed by up to 24 rows.
#[derive(Default)]
pub struct Decoder {
    page: Option<[u8; 2]>,
    rows: [String; 24],
    start: Option<f64>,
    receiving: bool,
    serial: bool,
    subset: u8,
}

impl Decoder {
    /// Magazine and page from the service descriptor, or the first subtitle page.
    pub fn new(config: &[u8]) -> Self {
        Self {
            page: config.first_chunk().copied(),
            ..Self::default()
        }
    }

    /// A complete PES payload at its presentation time. A replacement page ends
    /// the previous subtitle even when its own page is blank.
    pub fn push(&mut self, data: &[u8], at: f64) -> Option<Cue> {
        let &[0x10..=0x1f, ref payload @ ..] = data else {
            return None;
        };
        if !at.is_finite() || self.start.is_some_and(|start| at < start) {
            return None;
        }
        let mut rest = payload;
        let mut closed = None;
        while let &[kind, size, ref tail @ ..] = rest {
            let Some((unit, next)) = tail.split_at_checked(size as usize) else {
                break;
            };
            rest = next;
            if matches!(kind, 2 | 3) && unit.len() == 44 && unit[1] == 0xe4 {
                closed = self.packet(kind, &unit[2..], at).or(closed);
            }
        }
        closed
    }

    fn packet(&mut self, kind: u8, data: &[u8], at: f64) -> Option<Cue> {
        // DVB sends the least significant teletext bit first.
        let address = hamming(data[0].reverse_bits())? | hamming(data[1].reverse_bits())? << 4;
        let magazine = address & 7;
        let row = address >> 3;
        let body = &data[2..];
        let ours = self.page.is_some_and(|page| page[0] == magazine);
        if row != 0 {
            if self.receiving && ours && kind == 3 && row <= 24 {
                self.rows[usize::from(row - 1)] = line(body, self.subset)?;
            }
            return None;
        }

        // In serial mode any new header ends reception. In parallel mode each
        // magazine sends its pages independently.
        if self.serial || ours {
            self.receiving = false;
        }
        let mut header = [0; 8];
        for (n, byte) in header.iter_mut().zip(body) {
            *n = hamming(byte.reverse_bits())?;
        }
        let page = [magazine, header[0] | header[1] << 4];
        if kind != 3
            || header[5] & 8 == 0
            || page[1] == 0xff
            || *self.page.get_or_insert(page) != page
        {
            return None;
        }
        let closed = self.current(at);
        if header[3] & 8 != 0 {
            for row in &mut self.rows {
                row.clear();
            }
        }
        self.receiving = header[6] & 8 == 0;
        self.start = self.receiving.then_some(at);
        self.serial = header[7] & 1 != 0;
        self.subset = (header[7] & 14).reverse_bits() >> 4;
        closed
    }

    /// The page on screen until the given time. An open page has no end yet.
    pub fn current(&self, end: f64) -> Option<Cue> {
        let start = self.start.filter(|start| *start < end)?;
        let mut text = String::new();
        for row in self.rows.iter().filter(|row| !row.is_empty()) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(row);
        }
        (!text.is_empty()).then_some(Cue {
            start,
            end,
            text,
            styles: Vec::new(),
            placement: None,
            appearance: None,
            picture: None,
        })
    }
}

// Hamming 8/4 (§8.2). Valid words are at least four bits apart.
const CODE: [u8; 16] = [
    0x15, 0x02, 0x49, 0x5e, 0x64, 0x73, 0x38, 0x2f, 0xd0, 0xc7, 0x8c, 0x9b, 0xa1, 0xb6, 0xfd, 0xea,
];

fn hamming(byte: u8) -> Option<u8> {
    CODE.iter()
        .position(|word| (word ^ byte).count_ones() <= 1)
        .map(|i| i as u8)
}

fn line(body: &[u8], subset: u8) -> Option<String> {
    let mut boxed = false;
    let mut text = String::new();
    for byte in body {
        if byte.count_ones() % 2 == 0 {
            return None;
        }
        match byte.reverse_bits() & 127 {
            0x0b => boxed = true,
            0x0a => boxed = false,
            32 if text.is_empty() => {}
            code @ 32..=126 if boxed => text.push(letter(code, subset)),
            _ if !text.is_empty() => text.push(' '),
            _ => {}
        }
    }
    text.truncate(text.trim_end().len());
    Some(text)
}

// Default Latin G0 character set, tables 32 and 36.
fn letter(code: u8, subset: u8) -> char {
    let letters = match subset {
        0 => "£$@←½→↑#—¼‖¾÷",
        1 => "#$§ÄÖÜ^_°äöüß",
        2 => "#¤ÉÄÖÅÜ_éäöåü",
        3 => "£$é°ç→↑#ùàòèì",
        4 => "éïàëêùî#èâôûç",
        5 => "ç$¡áéíóú¿üñèà",
        6 => "#ůčťžýířéáěúš",
        _ => return char::from(code),
    };
    b"#$@[\\]^_\x60{|}~"
        .iter()
        .position(|n| *n == code)
        .and_then(|i| letters.chars().nth(i))
        .unwrap_or_else(|| char::from(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(row: u8, data: &[u8]) -> Vec<u8> {
        let address = row << 3;
        let mut bytes = vec![0x10, 3, 44, 0x20, 0xe4];
        bytes.extend([address & 15, address >> 4].map(|n| CODE[n as usize].reverse_bits()));
        bytes.extend(data.iter().map(|b| b.reverse_bits()));
        bytes.resize(47, 0x04);
        bytes
    }

    fn header(options: u8) -> Vec<u8> {
        unit(0, &[8, 8, 0, 8, 0, 8, 0, options].map(|n| CODE[n as usize]))
    }

    fn line(row: u8, text: &[u8]) -> Vec<u8> {
        let mut data = b"\x0b\x0b".to_vec();
        data.extend_from_slice(text);
        data.extend_from_slice(b"\x0a\x0aOutside");
        for byte in &mut data {
            if byte.count_ones() % 2 == 0 {
                *byte |= 128;
            }
        }
        unit(row, &data)
    }

    #[test]
    fn rows_of_one_page_last_until_the_next_header() {
        let mut reader = Decoder::new(&[0, 0x88]);
        let mut start = header(0);
        start.extend_from_slice(&line(23, b"two")[1..]);
        assert!(reader.push(&start, 1.).is_none());
        reader.push(&line(21, b"one"), 1.04);
        assert!(reader.push(&header(0), 0.9).is_none());
        assert!(reader.push(&header(0), f64::NAN).is_none());
        let cue = reader.push(&header(0), 4.).unwrap();
        assert_eq!((cue.start, cue.end, &*cue.text), (1., 4., "one\ntwo"));
        assert!(reader.current(5.).is_none());
        let mut other = Decoder::new(&[7, 0x88]);
        other.push(&start, 1.);
        assert!(other.current(2.).is_none());
    }

    #[test]
    fn one_wrong_bit_in_an_address_is_corrected_and_two_are_detected() {
        for (n, code) in CODE.into_iter().enumerate() {
            for bit in 0..8 {
                assert_eq!(hamming(code ^ (1 << bit)), Some(n as u8));
                for second in 0..bit {
                    assert!(hamming(code ^ (1 << bit) ^ (1 << second)).is_none());
                }
            }
        }
        let mut reader = Decoder::default();
        reader.push(&header(0), 1.);
        for (row, errors) in [(1, 3), (2, 1), (3, 0)] {
            let mut data = line(row, b"read");
            data[6] ^= errors;
            if row == 3 {
                data[11] ^= 1;
            }
            reader.push(&data, 1.);
        }
        assert_eq!(reader.current(2.).unwrap().text, "read");
    }

    #[test]
    fn national_letters_follow_the_page_controls() {
        for (options, expected) in [
            (0, "£@←÷"),
            (8, "#§Äß"),
            (4, "#ÉÄü"),
            (12, "£é°ì"),
            (2, "éàëç"),
            (10, "ç¡áà"),
            (6, "#čťš"),
            (14, "#@[~"),
        ] {
            let mut reader = Decoder::default();
            reader.push(&header(options), 0.);
            reader.push(&line(24, b"#@[~"), 0.);
            assert_eq!(reader.current(1.).unwrap().text, expected);
        }
    }
}
