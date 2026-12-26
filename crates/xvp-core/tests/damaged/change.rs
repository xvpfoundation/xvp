//! Numbers that look random, and the damage they do.

/// The same numbers in every run on every machine.
pub struct Random(u64);

impl Random {
    pub fn new(name: &str, input: u64) -> Self {
        let name = name.bytes().fold(0xcbf2_9ce4_8422_2325, |sum: u64, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Self(name ^ input.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }

    /// Any number.
    pub fn any(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// A number below a limit, or zero.
    pub fn below(&mut self, limit: usize) -> usize {
        (self.any() % limit.max(1) as u64) as usize
    }

    /// True once in so many times.
    pub fn once_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// What tends to break a reader.
const TOKENS: &[&[u8]] = &[
    b"0",
    b"-1",
    b"4294967295",
    b"9007199254740993",
    b"18446744073709551615",
    b"0.0000001",
    b"1e308",
    b"NaN",
    b"PT0S",
    b"00:00:00.000",
    b"$Time$",
    b"$Number%09d$",
    b"@",
    b"\"",
    b"<",
    b">",
    b"&amp;",
    b"{\\pos(1,2)}",
    b"\n",
    b"\xc3\xa9",
    b"\0\0\0\0",
    b"\0\0\0\x01",
    b"\x7f\xff\xff\xff",
    b"\x80\0\0\0",
    b"\xff\xff\xff\xff",
];

/// Bring a sample out of order in up to six places.
pub fn damage(random: &mut Random, sample: &[u8], other: &[u8]) -> Vec<u8> {
    let mut data = sample.to_vec();
    for _ in 0..random.below(7) {
        if data.is_empty() {
            break;
        }
        let at = random.below(data.len());
        let rest = data.len() - at;
        match random.below(8) {
            0 => data[at] ^= 1 << random.below(8),
            1 => data[at] = random.any() as u8,
            2 => drop(data.drain(at..at + 1 + random.below(rest.min(16)))),
            3 => data.truncate(at),
            4 | 5 => {
                let token = *random.pick(TOKENS);
                let old = random.below(token.len() + 1).min(rest);
                data.splice(at..at + old, token.iter().copied());
            }
            6 => {
                let copy = data[at..at + random.below(rest.min(64) + 1)].to_vec();
                let to = random.below(data.len());
                data.splice(to..to, copy);
            }
            _ => {
                let from = random.below(other.len());
                let count = random.below((other.len() - from).min(200) + 1);
                data.splice(at..at, other[from..from + count].iter().copied());
            }
        }
    }
    data
}
