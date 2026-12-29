//! Plain-text CEA-608 display memories (47 CFR §79.101, caption mode).
//! Keep the 15×32 grid for editing and roll-up. Only the text snapshot loses
//! outer whitespace, empty rows and style attributes.

const ROWS: usize = 15;
const COLS: usize = 32;
const EMPTY: [u8; COLS] = [b' '; COLS];

// One byte per cell: basic codes unmodified, the two extended sets at
// 0x80 and 0xa0, special characters at 0xc0. Expand to UTF-8 only on read.
fn glyph(cell: u8) -> char {
    const EXTRA: [char; 80] = [
        'Á', 'É', 'Ó', 'Ú', 'Ü', 'ü', '´', '¡', '*', '‘', '—', '©', '℠', '•', '“', '”', 'À', 'Â',
        'Ç', 'È', 'Ê', 'Ë', 'ë', 'Î', 'Ï', 'ï', 'Ô', 'Ù', 'ù', 'Û', '«', '»', 'Ã', 'ã', 'Í', 'Ì',
        'ì', 'Ò', 'ò', 'Õ', 'õ', '{', '}', '\\', '^', '_', '|', '~', 'Ä', 'ä', 'Ö', 'ö', 'ß', '¥',
        '¤', '¦', 'Å', 'å', 'Ø', 'ø', '┌', '┐', '└', '┘', '®', '°', '½', '¿', '™', '¢', '£', '♪',
        'à', ' ', 'è', 'â', 'ê', 'î', 'ô', 'û',
    ];
    match cell {
        0x2a => 'á',
        0x5c => 'é',
        0x5e => 'í',
        0x5f => 'ó',
        0x60 => 'ú',
        0x7b => 'ç',
        0x7c => '÷',
        0x7d => 'Ñ',
        0x7e => 'ñ',
        0x7f => '█',
        0x80..=0xcf => EXTRA[usize::from(cell - 0x80)],
        _ => char::from(cell),
    }
}

/// Consecutive rows with the same indentation. Keep the grid coordinates compact in history.
#[derive(PartialEq)]
pub(super) struct Rows {
    pub end: u16,
    first: u8,
    last: u8,
    column: u8,
    end_column: u8,
    roll: bool,
}

impl Rows {
    pub fn placement(&self) -> super::Placement {
        let bottom = self.roll || self.last >= 7;
        let row = if bottom { self.last + 1 } else { self.first };
        let right = self.column >= COLS as u8 / 2;
        let edge = if right { self.end_column } else { self.column };
        // The caption grid occupies the title-safe area. Anchor roll-up at the baseline.
        super::Placement {
            x: 0.05 + 0.9 * f64::from(edge) / COLS as f64,
            y: 0.1 + 0.8 * f64::from(row) / ROWS as f64,
            anchor_x: f64::from(right),
            anchor_y: f64::from(bottom),
            align: f64::from(right),
            physical: true,
            logical_anchor: false,
            direction: super::Direction::Horizontal,
            size: None,
            line: None,
            region: None,
        }
    }
}

struct Screen {
    rows: [[u8; COLS]; ROWS],
    row: usize,
    col: usize,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            rows: [EMPTY; ROWS],
            row: ROWS - 1,
            col: 0,
        }
    }
}

impl Screen {
    fn text(&self, roll: bool, groups: &mut Vec<Rows>) -> String {
        let mut out = String::new();
        for (index, row) in self.rows.iter().enumerate() {
            let line = row.trim_ascii();
            if !line.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.extend(line.iter().copied().map(glyph));
                let column = (COLS - row.trim_ascii_start().len()) as u8;
                let last = if roll { self.row } else { index } as u8;
                if let Some(group) = groups.last_mut()
                    && (roll || (group.last + 1 == last && group.column == column))
                {
                    group.end = out.len() as u16;
                    group.last = last;
                    group.end_column = group.end_column.max(column + line.len() as u8);
                } else {
                    groups.push(Rows {
                        end: out.len() as u16,
                        first: index as u8,
                        last,
                        column,
                        end_column: column + line.len() as u8,
                        roll,
                    });
                }
            }
        }
        out
    }

    fn put(&mut self, cell: u8) {
        // Keep one past the right edge so a final extended character can
        // still replace its fallback. Further writes replace column 32.
        let col = self.col.min(COLS - 1);
        self.rows[self.row][col] = cell;
        self.col = col + 1;
    }

    fn backspace(&mut self) {
        if self.col > 0 {
            self.col -= 1;
            self.rows[self.row][self.col] = b' ';
        }
    }

    fn window(&mut self, base: usize, height: usize) {
        let base = base.max(height - 1);
        let old_end = self.row + 1;
        let count = height.min(old_end);
        let top = base + 1 - count;
        self.rows.copy_within(old_end - count..old_end, top);
        self.rows[..top].fill(EMPTY);
        self.rows[base + 1..].fill(EMPTY);
        self.row = base;
    }
}

#[derive(Default, Clone, Copy)]
enum Mode {
    #[default]
    Pop,
    Paint,
    Roll(usize),
}

#[derive(Default)]
struct Channel {
    screens: [Screen; 2],
    front: usize,
    mode: Mode,
    // Text services T1–T4 share the transport, but do not edit the captions.
    text_service: bool,
}

impl Channel {
    fn write_screen(&mut self) -> &mut Screen {
        let hidden = usize::from(matches!(self.mode, Mode::Pop));
        &mut self.screens[self.front ^ hidden]
    }

    fn command(&mut self, first: u8, second: u8) -> bool {
        // Miscellaneous commands use 0x14 or 0x15 depending on the field.
        if matches!(first, 0x14 | 0x15) && second < 0x30 {
            match second {
                0x20 => self.mode = Mode::Pop,
                0x25..=0x27 => {
                    let height = usize::from(second - 0x23);
                    if matches!(self.mode, Mode::Roll(_)) {
                        let screen = &mut self.screens[self.front];
                        screen.window(screen.row, height);
                    } else {
                        self.screens = Default::default();
                    }
                    self.mode = Mode::Roll(height);
                }
                0x29 => self.mode = Mode::Paint,
                0x2a | 0x2b => {
                    self.text_service = true;
                    return false;
                }
                0x2f => {
                    // End of Caption swaps the memories without erasing either.
                    self.front ^= 1;
                    self.mode = Mode::Pop;
                    self.write_screen().col = 0;
                }
                _ if self.text_service => return false,
                0x2c => {
                    self.screens[self.front].rows.fill(EMPTY);
                    return true;
                }
                0x2e => {
                    self.screens[self.front ^ 1] = Screen::default();
                    return false;
                }
                _ => return self.edit(first, second),
            }
            self.text_service = false;
            return matches!(second, 0x25..=0x27 | 0x2f);
        }
        !self.text_service && self.edit(first, second)
    }

    fn edit(&mut self, first: u8, second: u8) -> bool {
        let mode = self.mode;
        let screen = self.write_screen();
        match (first, second) {
            (_, 0x40..=0x7f) => {
                // Preamble Address Code: row bits are not in screen order.
                const ROW: [usize; 16] = [11, 0, 1, 2, 3, 4, 12, 13, 14, 15, 5, 6, 7, 8, 9, 10];
                let index = (first & 7) * 2 + ((second >> 5) & 1);
                let Some(row) = ROW[usize::from(index)].checked_sub(1) else {
                    return false;
                };
                if let Mode::Roll(height) = mode {
                    screen.window(row, height);
                } else {
                    screen.row = row;
                }
                screen.col = if second & 0x10 == 0 {
                    0
                } else {
                    usize::from(second & 14) * 2
                };
                return false;
            }
            (0x17, 0x21..=0x23) => {
                screen.col = (screen.col + usize::from(second & 3)).min(COLS - 1);
                return false;
            }
            (0x14 | 0x15, 0x21) => screen.backspace(),
            (0x14 | 0x15, 0x24) => screen.rows[screen.row][screen.col..].fill(b' '),
            (0x14 | 0x15, 0x2d) => {
                let Mode::Roll(height) = mode else {
                    return false;
                };
                let base = screen.row;
                screen
                    .rows
                    .copy_within(base + 2 - height..=base, base + 1 - height);
                screen.rows[base] = EMPTY;
                screen.col = 0;
            }
            // Mid-row attributes, flash-on and transparent space occupy a cell.
            (0x11, 0x20..=0x2f | 0x39) | (0x14 | 0x15, 0x28) => screen.put(b' '),
            (0x11, 0x30..=0x3f) => screen.put(0xc0 | (second & 15)),
            (0x12 | 0x13, 0x20..=0x3f) => {
                // Encoders send an ASCII approximation first for old receivers.
                screen.backspace();
                screen.put(0x80 | ((first & 1) << 5) | (second & 31));
            }
            _ => return false,
        }
        !matches!(mode, Mode::Pop)
    }
}

#[derive(Default)]
struct Field {
    channels: [Channel; 2],
    selected: Option<usize>,
    repeat: Option<(u8, u8)>,
}

#[derive(Default)]
pub(super) struct Decoder {
    fields: [Field; 2],
}

impl Decoder {
    /// Input bytes include odd parity. Return the potentially changed service
    /// (1..=4), or zero if the caller can skip taking a visible snapshot.
    pub(super) fn push(&mut self, field: u8, first: u8, second: u8) -> u8 {
        let Some(state) = self.fields.get_mut(usize::from(field)) else {
            return 0;
        };
        let repeat = state.repeat.take();
        let (a, b) = (first & 0x7f, second & 0x7f);
        // A flipped bit in the first byte of a repeat can turn a command
        // into apparent printable data. Its intact second byte identifies it.
        if first.count_ones() & 1 == 0 && repeat.is_some_and(|(_, previous)| previous == b) {
            return 0;
        }
        if field == 1 && (1..=15).contains(&a) {
            // XDS start/continue/end pairs and their payload belong to no
            // caption channel. Wait for a new caption address to resume.
            state.selected = None;
            return 0;
        }
        if (0x10..0x20).contains(&a) {
            if b < 0x20
                || first.count_ones() & 1 == 0
                || second.count_ones() & 1 == 0
                || repeat == Some((a, b))
            {
                return 0;
            }
            // Suppress only the second transmission, never a third or a
            // repeated printable pair. Redundancy is per field.
            state.repeat = Some((a, b));
            let index = usize::from((a >> 3) & 1);
            state.selected = Some(index);
            if state.channels[index].command(a & !8, b) {
                return field * 2 + index as u8 + 1;
            }
        } else if let Some(index) = state.selected {
            let channel = &mut state.channels[index];
            if channel.text_service || (a < 0x20 && b < 0x20) {
                return 0;
            }
            let screen = channel.write_screen();
            for byte in [first, second] {
                if byte & 0x7f >= 0x20 {
                    screen.put(if byte.count_ones() & 1 == 0 {
                        0x7f
                    } else {
                        byte & 0x7f
                    });
                }
            }
            if !matches!(channel.mode, Mode::Pop) {
                return field * 2 + index as u8 + 1;
            }
        }
        0
    }

    pub(super) fn text(&self, channel: u8) -> String {
        self.read(channel, &mut Vec::new())
    }

    pub(super) fn read(&self, channel: u8, groups: &mut Vec<Rows>) -> String {
        if !(1..=4).contains(&channel) {
            return String::new();
        }
        let index = usize::from(channel - 1);
        let service = &self.fields[index / 2].channels[index % 2];
        service.screens[service.front].text(matches!(service.mode, Mode::Roll(_)), groups)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn odd(byte: u8) -> u8 {
        byte | (((byte.count_ones() as u8 & 1) ^ 1) << 7)
    }

    fn send(cc: &mut Decoder, a: u8, b: u8) -> u8 {
        cc.push(0, odd(a), odd(b))
    }

    #[test]
    fn raw_pop_on_swaps_memories_once_per_control_pair() {
        let mut cc = Decoder::default();
        for [a, b] in [[0x94, 0x20], [0x94, 0xae], [0x94, 0x70], [0xc8, 0x49]] {
            assert_eq!(cc.push(0, a, b), 0);
        }
        assert_eq!(cc.text(1), "");
        assert_eq!(cc.push(0, 0x94, 0x2f), 1);
        assert_eq!(cc.push(0, 0x94, 0x2f), 0);
        assert_eq!(cc.text(1), "HI");
        assert_eq!(send(&mut cc, b'O', b'K'), 0);
        assert_eq!(cc.text(1), "HI");
        assert_eq!(send(&mut cc, 0x14, 0x2f), 1);
        assert_eq!(cc.text(1), "OK");
        // The next two EOCs represent one new command. Prior content survives.
        assert_eq!(send(&mut cc, 0x14, 0x2f), 0);
        assert_eq!(send(&mut cc, 0x14, 0x2f), 1);
        assert_eq!(cc.text(1), "HI");
        assert_eq!(send(&mut cc, 0x14, 0x2e), 0);
        assert_eq!(cc.text(1), "HI");
        send(&mut cc, 0x14, 0x2f);
        assert_eq!(cc.text(1), "");
        assert_eq!(send(&mut cc, 0x14, 0x2c), 1);
    }

    #[test]
    fn paint_on_addresses_rows_out_of_order_and_edits_without_erasing_indent() {
        let mut cc = Decoder::default();
        for (a, b) in [
            (0x14, 0x29),
            (0x14, 0x60),
            (b'A', b'B'),
            (0x14, 0x72),
            (b'C', b'D'),
            (0x17, 0x22),
            (b'E', b'F'),
            (0x14, 0x21),
            (0x14, 0x21),
            (0x11, 0x40),
            (b'1', b'2'),
            (0x14, 0x2d),
            (b'3', b'4'),
        ] {
            send(&mut cc, a, b);
        }
        assert_eq!(cc.text(1), "1234\nAB  CD  E");
        send(&mut cc, 0x14, 0x72);
        send(&mut cc, 0x14, 0x24);
        assert_eq!(cc.text(1), "1234\nAB");
        assert_eq!(send(&mut cc, 0x14, 0x2c), 1);
        assert_eq!(cc.text(1), "");
    }

    #[test]
    fn roll_up_moves_resizes_and_forgets_discarded_lines() {
        let mut cc = Decoder::default();
        send(&mut cc, 0x14, 0x29);
        send(&mut cc, b'X', b'X');
        send(&mut cc, 0x14, 0x25);
        assert_eq!(cc.text(1), "");
        for (a, b) in [
            (b'a', 0),
            (0x14, 0x2d),
            (0x14, 0x2d),
            (b'b', 0),
            (0x11, 0x60), // relocate two rows to the top of the screen
            (0x14, 0x27), // grow to four, preserving only the existing lines
        ] {
            send(&mut cc, a, b);
        }
        assert_eq!(cc.text(1), "a\nb");
        for ch in b"cd" {
            send(&mut cc, 0x14, 0x2d);
            send(&mut cc, *ch, 0);
        }
        assert_eq!(cc.text(1), "a\nb\nc\nd");
        send(&mut cc, 0x14, 0x25);
        assert_eq!(cc.text(1), "c\nd");
        send(&mut cc, 0x14, 0x26);
        send(&mut cc, 0x14, 0x60);
        send(&mut cc, 0x14, 0x2d);
        send(&mut cc, b'e', 0);
        assert_eq!(cc.text(1), "c\nd\ne");
    }

    #[test]
    fn channels_repeat_tracking_and_text_services_are_independent() {
        let mut cc = Decoder::default();
        for (i, code) in [0x14, 0x1c, 0x15, 0x1d].into_iter().enumerate() {
            let field = i as u8 / 2;
            cc.push(field, odd(code), odd(0x29));
            assert_eq!(cc.push(field, odd(b'1' + i as u8), odd(0)), i as u8 + 1);
        }
        send(&mut cc, 0x19, 0x37);
        cc.push(1, odd(0x01), odd(0x03)); // XDS
        cc.push(1, odd(b'X'), odd(b'X'));
        cc.push(1, odd(0x0f), odd(b'Y'));
        assert_eq!(send(&mut cc, 0x19, 0x37), 0);
        send(&mut cc, 0x14, 0x2a); // T1
        send(&mut cc, b'Z', b'Z');
        send(&mut cc, 0x14, 0x29);
        send(&mut cc, b'!', 0);
        assert_eq!(cc.push(1, odd(0x15), odd(0x29)), 0);
        assert_eq!(cc.push(1, odd(b'?'), odd(0)), 3);
        assert_eq!([1, 2, 3, 4].map(|n| cc.text(n)), ["1!", "2♪", "3?", "4"]);
        assert_eq!(cc.push(2, odd(b'?'), odd(0)), 0);
        assert_eq!((cc.text(0), cc.text(255)), (String::new(), String::new()));
    }

    #[test]
    fn honors_parity_padding_spacing_and_extended_replacements() {
        let mut cc = Decoder::default();
        send(&mut cc, 0x14, 0x29);
        assert_eq!(cc.push(0, 0x94 ^ 0x40, 0x29), 0);
        for (a, b) in [
            (b'C', b'a'),
            (b'f', 0x5c),
            (0x11, 0x20),
            (0x11, 0x20),
            (b'A', 0),
            (0x12, 0x20),
            (0x12, 0x20),
            (b'o', 0),
            (0x13, 0x33),
            (0x11, 0x39),
            (0x11, 0x37),
            (b'!', b'!'),
            (b'!', b'!'),
        ] {
            send(&mut cc, a, b);
        }
        assert_eq!(cc.push(0, 0x94, 0xac), 0); // invalid EDM parity
        assert_eq!(cc.push(0, 0x14, 0x2c), 0);
        assert_eq!(cc.push(0, 0x80, 0x80), 0);
        assert_eq!(cc.push(0, odd(b'?'), odd(b'X') ^ 0x80), 1);
        assert_eq!(cc.text(1), "Café Áö ♪!!!!?█");
    }

    #[test]
    fn right_edge_remains_editable_and_does_not_wrap() {
        let mut cc = Decoder::default();
        send(&mut cc, 0x14, 0x29);
        for _ in 0..24 {
            send(&mut cc, b'A', b'B');
        }
        send(&mut cc, 0x13, 0x34);
        assert_eq!(cc.text(1), format!("{}Aß", "AB".repeat(15)));
        send(&mut cc, 0x14, 0x21);
        assert_eq!(cc.text(1), format!("{}A", "AB".repeat(15)));
    }
}
