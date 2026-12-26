//! Huffman codes: ITU-T T.81, Annex C and clause F.2.2.

/// So many bits are looked up at once. Most codes are shorter, and most of these also have
/// room for the number behind them.
pub(super) const LOOK: u32 = 10;

/// This many zeros mean that a block has nothing else.
pub(super) const REST: u32 = 128;

/// What the codes of a table stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Use {
    /// How many bits an average has.
    Averages,
    /// So many zeros, and how many bits the frequency after them has.
    Rest,
}

/// What a look at the next bits finds: a value with all that belongs to it, or only a code.
///
/// The lowest seven bits say how long that is. Above them is one that says whether something is
/// left to read. Then come the zeros and the value, or what the code stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Found(u32);

impl Found {
    const PART: u32 = 0x80;
    /// No code that is so short begins like this.
    const NOTHING: Self = Self(Self::PART);

    fn whole(length: u32, zeros: u32, value: i32) -> Self {
        Self(length | zeros << 8 | (value as u32) << 16)
    }

    fn part(length: u32, symbol: u8) -> Self {
        Self(length | Self::PART | u32::from(symbol) << 8)
    }

    #[inline(always)]
    pub fn is_whole(self) -> bool {
        self.0 & Self::PART == 0
    }

    /// The bits that it takes.
    #[inline(always)]
    pub fn length(self) -> u32 {
        self.0 & 0x7f
    }

    /// The zeros before the value, or what the code stands for.
    #[inline(always)]
    pub fn zeros(self) -> u32 {
        self.0 >> 8 & 0xff
    }

    #[inline(always)]
    pub fn value(self) -> i32 {
        self.0 as i32 >> 16
    }
}

/// A set of codes, none of which is the beginning of another.
#[derive(Clone)]
pub(super) struct Codes {
    /// What a stream has said to get these, so that nobody has to make them again.
    source: Vec<u8>,
    /// What the next bits hold.
    found: Box<[Found; 1 << LOOK]>,
    /// The length and the meaning of the code at the beginning of the next bits, or zeros.
    short: Box<[(u8, u8); 1 << LOOK]>,
    /// Behind the last code of each length, as if all had 16 bits.
    ends: [u32; 17],
    /// What to add to a code of each length to find its symbol.
    first: [i32; 17],
    symbols: Vec<u8>,
}

impl Default for Codes {
    /// No codes at all.
    fn default() -> Self {
        Self {
            source: Vec::new(),
            found: Box::new([Found::NOTHING; _]),
            short: Box::new([(0, 0); _]),
            ends: [0; 17],
            first: [0; 17],
            symbols: Vec::new(),
        }
    }
}

/// The number that some bits stand for: table F.1. Those that begin with a zero are negative.
#[inline(always)]
pub(super) fn signed(bits: u32, size: u32) -> i32 {
    let is_negative = size > 0 && bits >> (size - 1) == 0;
    bits as i32 - if is_negative { (1 << size) - 1 } else { 0 }
}

impl Codes {
    /// Codes with so many of each length, in the order of their symbols. None if they do not
    /// fit into 16 bits.
    pub fn new(counts: &[u8; 16], symbols: &[u8], task: Use) -> Option<Self> {
        let mut codes = Self {
            source: [counts, symbols].concat(),
            symbols: symbols.to_vec(),
            ..Self::default()
        };
        let (mut code, mut index) = (0_u32, 0_usize);
        for (length, &count) in (1_u32..).zip(counts) {
            code <<= 1;
            codes.first[length as usize] = index as i32 - code as i32;
            for _ in 0..count {
                let symbol = *symbols.get(index)?;
                if code >> length > 0 {
                    return None;
                }
                if length <= LOOK {
                    let free = LOOK - length;
                    let from = (code << free) as usize;
                    codes.short[from..from + (1 << free)].fill((length as u8, symbol));
                }
                (code, index) = (code + 1, index + 1);
            }
            codes.ends[length as usize] = code << (16 - length);
        }
        for (next, (found, short)) in codes.found.iter_mut().zip(&*codes.short).enumerate() {
            *found = look(next as u32, *short, task);
        }
        Some(codes)
    }

    /// Whether a stream says the same again.
    pub fn is_from(&self, counts: &[u8; 16], symbols: &[u8]) -> bool {
        self.source.split_first_chunk() == Some((counts, symbols))
    }

    /// What the next bits hold.
    #[inline(always)]
    pub fn look(&self, hold: u64) -> Found {
        self.found[(hold >> (64 - LOOK)) as usize]
    }

    /// The length and the meaning of the next code. None if there is no such code.
    #[inline]
    pub fn read(&self, hold: u64) -> Option<(u32, u8)> {
        let (length, symbol) = self.short[(hold >> (64 - LOOK)) as usize];
        if length > 0 {
            return Some((length.into(), symbol));
        }
        let next = (hold >> 48) as u32;
        let length = (LOOK + 1..=16).find(|length| next < self.ends[*length as usize])?;
        let index = (next >> (16 - length)) as i32 + self.first[length as usize];
        Some((length, *self.symbols.get(usize::try_from(index).ok()?)?))
    }

    /// All codes: how they look, how long they are, and what they stand for.
    #[cfg(any(test, feature = "lab"))]
    pub fn list(&self) -> Vec<(u32, u32, u8)> {
        let mut list = Vec::new();
        let (mut code, mut symbols) = (0, self.symbols.iter());
        for (length, &count) in (1..).zip(self.source.iter().take(16)) {
            code <<= 1;
            for symbol in symbols.by_ref().take(count.into()) {
                list.push((code, length, *symbol));
                code += 1;
            }
        }
        list
    }
}

/// What so many bits hold if a code is at their beginning.
fn look(next: u32, (length, symbol): (u8, u8), task: Use) -> Found {
    let length = u32::from(length);
    let (zeros, size) = match task {
        Use::Averages => (0, u32::from(symbol)),
        Use::Rest => (u32::from(symbol >> 4), u32::from(symbol & 15)),
    };
    let left = LOOK - length;
    match (task, zeros, size) {
        _ if length == 0 => Found::NOTHING,
        (Use::Rest, 0, 0) => Found::whole(length, REST, 0),
        // These only have a meaning in progressive pictures.
        (Use::Rest, 1..15, 0) => Found::part(length, symbol),
        _ if size > left => Found::part(length, symbol),
        _ => {
            let bits = next >> (left - size) & ((1 << size) - 1);
            Found::whole(length + size, zeros, signed(bits, size))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codes of 2, 3, 3 and 12 bits.
    fn some() -> Codes {
        let mut counts = [0; 16];
        (counts[1], counts[2], counts[11]) = (1, 2, 1);
        Codes::new(&counts, &[0x00, 0x23, 0xf0, 0x7a], Use::Rest).unwrap()
    }

    /// Bits at the beginning of a longer number.
    fn hold(bits: u64, count: u32) -> u64 {
        bits << (64 - count)
    }

    #[test]
    fn codes_follow_from_their_lengths() {
        let codes = some();
        let expected = [(0b00, 2, 0x00), (0b010, 3, 0x23), (0b011, 3, 0xf0)];
        assert_eq!(codes.list()[..3], expected);
        assert_eq!(codes.list()[3], (0b1000_0000_0000, 12, 0x7a));
        for (code, length, symbol) in codes.list() {
            let found = codes.read(hold(code.into(), length));
            assert_eq!(found, Some((length, symbol)));
        }
        assert_eq!(codes.read(hold(0b1000_0000_0001, 12)), None);
        assert_eq!(codes.read(u64::MAX), None);
        assert_eq!(Codes::default().read(0), None);
    }

    #[test]
    fn one_look_finds_the_value_too() {
        let codes = some();
        // Two zeros, and then five in three bits.
        let whole = codes.look(hold(0b010_101, 6));
        assert!(whole.is_whole());
        assert_eq!((whole.length(), whole.zeros(), whole.value()), (6, 2, 5));
        let negative = codes.look(hold(0b010_010, 6));
        assert_eq!((negative.length(), negative.value()), (6, -5));
        let end = codes.look(0);
        assert_eq!((end.length(), end.zeros(), end.value()), (2, REST, 0));
        let zeros = codes.look(hold(0b011, 3));
        assert_eq!((zeros.length(), zeros.zeros(), zeros.value()), (3, 15, 0));
        assert_eq!(codes.look(hold(1, 1)), Found::NOTHING);
        assert!(!Found::NOTHING.is_whole() && Found::NOTHING.length() == 0);
    }

    #[test]
    fn a_value_without_room_is_left_for_later() {
        let mut counts = [0; 16];
        counts[1] = 3;
        let codes = Codes::new(&counts, &[0x08, 0x09, 0x10], Use::Rest).unwrap();
        let fits = codes.look(hold(0b00_1000_0001, 10));
        assert_eq!((fits.is_whole(), fits.value()), (true, 129));
        let long = codes.look(hold(0b01, 2));
        assert_eq!(
            (long.is_whole(), long.length(), long.zeros()),
            (false, 2, 0x09)
        );
        // One zero and then nothing makes no sense.
        let odd = codes.look(hold(0b10, 2));
        assert_eq!((odd.is_whole(), odd.zeros()), (false, 0x10));
        // For an average, all of it says how many bits there are.
        let codes = Codes::new(&counts, &[0x00, 0x09, 0x10], Use::Averages).unwrap();
        let none = codes.look(0);
        assert_eq!((none.is_whole(), none.zeros(), none.value()), (true, 0, 0));
        assert!(!codes.look(hold(0b10, 2)).is_whole());
    }

    #[test]
    fn codes_that_do_not_fit_are_refused() {
        let mut counts = [0; 16];
        counts[0] = 3;
        assert!(Codes::new(&counts, &[1, 2, 3], Use::Rest).is_none());
        counts[0] = 2;
        // The standard leaves out a code of ones alone. Some encoders do not know that.
        assert!(Codes::new(&counts, &[1, 2], Use::Rest).is_some());
        assert!(Codes::new(&counts, &[1], Use::Rest).is_none());
        counts[15] = 1;
        assert!(Codes::new(&counts, &[1, 2, 3], Use::Rest).is_none());
    }

    #[test]
    fn bits_that_begin_with_zero_are_negative() {
        let all = |size: u32| (0..1_u32 << size).map(move |bits| signed(bits, size));
        assert!(all(0).eq([0]));
        assert!(all(1).eq([-1, 1]));
        assert!(all(3).eq([-7, -6, -5, -4, 4, 5, 6, 7]));
        assert_eq!(signed(0, 15), -32767);
    }
}
