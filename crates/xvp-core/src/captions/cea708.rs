//! CEA-708 DTVCC packet, service and plain-text window state.
//! The caller supplies valid pairs in presentation order. Keep packet assembly
//! across timestamp groups, but publish changes only for complete packets.
//! Window styles, delay effects and multibyte P16 glyphs are skipped. The
//! transcript uses horizontal rows and orders windows by their anchors.

use crate::map::Map;
use crate::order::sort_by_key;
use std::collections::VecDeque;

const ROWS: usize = 15;
const COLUMNS: usize = 42;

#[derive(Default)]
pub(super) struct Decoder {
    packet: Vec<u8>,
    expected: usize,
    sequence: Option<u8>,
    services: Map<u8, Service>,
}

impl Decoder {
    /// Bit N indicates that SERVICE<N> may have changed, including a clear.
    pub(super) fn push(&mut self, kind: u8, first: u8, second: u8) -> u64 {
        match kind {
            3 => {
                self.packet.clear();
                // Size includes the header and is in pairs. Zero encodes 64.
                let pairs = match first & 63 {
                    0 => 64,
                    n => n as usize,
                };
                self.expected = pairs * 2;
                self.packet.extend_from_slice(&[first, second]);
            }
            2 if self.expected != 0 => self.packet.extend_from_slice(&[first, second]),
            _ => return 0,
        }
        if self.packet.len() != self.expected {
            return 0;
        }
        self.expected = 0;
        let sequence = self.packet[0] >> 6;
        let mut changed = 0;
        if let Some(last) = self.sequence.replace(sequence)
            && sequence != ((last + 1) & 3)
        {
            // A lost packet can contain a hide, clear or service reset.
            for &id in self.services.keys() {
                changed |= 1_u64 << id;
            }
            self.services.clear();
        }

        let mut data = &self.packet[1..];
        while let Some((&header, rest)) = data.split_first() {
            data = rest;
            let mut id = header >> 5;
            let size = usize::from(header & 31);
            if id == 7 {
                let Some((&extended, rest)) = data.split_first() else {
                    break;
                };
                data = rest;
                id = extended & 63;
                if id < 7 {
                    id = 0;
                }
            }
            let Some((block, rest)) = data.split_at_checked(size) else {
                break;
            };
            data = rest;
            if id != 0
                && !block.is_empty()
                && self
                    .services
                    .or_insert_with(id, Service::default)
                    .apply(block)
            {
                changed |= 1_u64 << id;
            }
        }
        changed
    }

    pub(super) fn text(&self, service: u8) -> String {
        let Some(service) = self.services.get(&service) else {
            return String::new();
        };
        let mut visible: Vec<_> = service
            .windows
            .iter()
            .flatten()
            .filter(|w| w.visible)
            .collect();
        sort_by_key(&mut visible, |w| {
            let (a, b, c) = w.position;
            u64::from(u32::from_be_bytes([0, a, b, c]))
        });
        // Eight windows × 15 × 42 BMP characters and row separators fit
        // inside the shared 16 KiB cue limit even for three-byte characters.
        let mut text = String::new();
        for window in visible {
            let mut gaps = 0;
            for row in &window.lines {
                let Some(start) = row.iter().position(|&c| c != ' ') else {
                    if gaps > 0 {
                        gaps += 1;
                    }
                    continue;
                };
                let end = row.iter().rposition(|&c| c != ' ').unwrap_or(start);
                if !text.is_empty() {
                    text.extend(std::iter::repeat_n('\n', gaps.max(1)));
                }
                text.extend(&row[start..=end]);
                gaps = 1;
            }
        }
        text
    }
}

#[derive(Default)]
struct Service {
    current: usize,
    windows: [Option<Window>; 8],
}

impl Service {
    fn apply(&mut self, mut block: &[u8]) -> bool {
        let mut changed = false;
        while let Some((&code, rest)) = block.split_first() {
            let Some(len) = length(code, rest) else { break };
            let Some((args, rest)) = rest.split_at_checked(len) else {
                break;
            };
            block = rest;
            match code {
                0x80..=0x87 => self.current = (code & 7) as usize,
                0x88..=0x8c => {
                    for (n, entry) in self.windows.iter_mut().enumerate() {
                        if args[0] & (1 << n) == 0 {
                            continue;
                        }
                        let Some(w) = entry else { continue };
                        changed |= w.visible || matches!(code, 0x89 | 0x8b);
                        match code {
                            0x88 => w.clear(),
                            0x89 => w.visible = true,
                            0x8a => w.visible = false,
                            0x8b => w.visible = !w.visible,
                            _ => *entry = None,
                        }
                    }
                }
                0x8f => {
                    changed |= self.windows.iter().flatten().any(|w| w.visible);
                    *self = Self::default();
                }
                0x98..=0x9f => {
                    self.current = (code & 7) as usize;
                    let window = self.windows[self.current].get_or_insert_with(Window::default);
                    changed |= window.visible;
                    window.define(args);
                    changed |= window.visible;
                }
                _ => {
                    if let Some(window) = &mut self.windows[self.current] {
                        changed |= window.apply(code, args) && window.visible;
                    }
                }
            }
        }
        changed
    }
}

// Bytes following the opcode. EXT1 includes the extended command itself.
// Always skip reserved operands inside their own block, never as printable
// text or as commands belonging to the next service.
fn length(code: u8, data: &[u8]) -> Option<usize> {
    Some(match code {
        0x10 => match *data.first()? {
            c @ 0..=0x1f => 1 + usize::from(c / 8),
            0x80..=0x87 => 5,
            0x88..=0x8f => 6,
            0x90..=0x9f => 2 + usize::from(data.get(1)? & 63),
            _ => 1,
        },
        0x11..=0x17 | 0x88..=0x8d => 1,
        0x18..=0x1f | 0x90 | 0x92 => 2,
        0x91 => 3,
        0x97 => 4,
        0x98..=0x9f => 6,
        _ => 0,
    })
}

#[derive(Default)]
struct Window {
    visible: bool,
    position: (u8, u8, u8),
    rows: usize,
    columns: usize,
    row: usize,
    column: usize,
    lines: VecDeque<[char; COLUMNS]>,
}

impl Window {
    fn define(&mut self, args: &[u8]) {
        self.visible = args[0] & 0x20 != 0;
        self.position = (args[1] & 127, args[2], args[0] & 7);
        // Unlocked windows can grow. Never exceed a widescreen grid.
        self.rows = if args[0] & 0x10 != 0 {
            usize::from((args[3] & 15) + 1).min(ROWS)
        } else {
            ROWS
        };
        self.columns = if args[0] & 8 != 0 {
            usize::from((args[4] & 63) + 1).min(COLUMNS)
        } else {
            COLUMNS
        };
        self.row = self.row.min(self.rows - 1);
        self.column = self.column.min(self.columns);
        self.lines.truncate(self.rows);
        for line in &mut self.lines {
            line[self.columns..].fill(' ');
        }
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.column = 0;
        self.row = 0;
    }

    fn newline(&mut self) {
        self.column = 0;
        if self.row + 1 == self.rows {
            self.lines.pop_front();
        } else {
            self.row += 1;
        }
    }

    fn apply(&mut self, code: u8, args: &[u8]) -> bool {
        match code {
            0x08 => {
                if self.column == 0 {
                    return false;
                }
                self.column -= 1;
                if let Some(row) = self.lines.get_mut(self.row) {
                    row[self.column] = ' ';
                }
            }
            0x0c => self.clear(),
            0x0d => self.newline(),
            0x0e => {
                self.column = 0;
                if let Some(row) = self.lines.get_mut(self.row) {
                    row.fill(' ');
                }
            }
            0x92 => {
                self.row = usize::from(args[0] & 15).min(self.rows - 1);
                self.column = usize::from(args[1] & 63).min(self.columns - 1);
                return false;
            }
            _ => {
                let Some(ch) = character(code, args) else {
                    return false;
                };
                if self.column == self.columns {
                    self.newline();
                }
                while self.lines.len() <= self.row {
                    self.lines.push_back([' '; COLUMNS]);
                }
                self.lines[self.row][self.column] = ch;
                self.column += 1;
            }
        }
        true
    }
}

fn character(code: u8, args: &[u8]) -> Option<char> {
    Some(match code {
        0x20..=0x7e | 0xa0..=0xff => char::from(code),
        0x7f => '♫',
        0x18 if args[0] == 0 && (0x20..=0x7e).contains(&args[1]) => char::from(args[1]),
        0x10 => match args[0] {
            0x20 => ' ',
            0x21 => '\u{a0}',
            0x25 => '…',
            0x2a => 'Š',
            0x2c => 'Œ',
            0x30 => '█',
            0x31 => '‘',
            0x32 => '’',
            0x33 => '“',
            0x34 => '”',
            0x35 => '•',
            0x39 => '™',
            0x3a => 'š',
            0x3c => 'œ',
            0x3d => '℠',
            0x3f => 'Ÿ',
            0x76 => '⅛',
            0x77 => '⅜',
            0x78 => '⅝',
            0x79 => '⅞',
            0x7a => '│',
            0x7b => '┐',
            0x7c => '└',
            0x7d => '─',
            0x7e => '┘',
            0x7f => '┌',
            0xa0 => '㏄',
            _ => return None,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const VISIBLE: &[u8] = &[0x98, 0x20, 0, 0, 1, 41, 0];

    fn packet(sequence: u8, blocks: &[(u8, &[u8])]) -> Vec<u8> {
        let mut bytes = vec![0];
        for &(id, block) in blocks {
            assert!(block.len() <= 31);
            bytes.push((id.min(7) << 5) | block.len() as u8);
            if id >= 7 {
                bytes.push(id);
            }
            bytes.extend_from_slice(block);
        }
        if !bytes.len().is_multiple_of(2) {
            bytes.push(0);
        }
        assert!(bytes.len() <= 128);
        bytes[0] = (sequence << 6) | ((bytes.len() / 2) as u8 & 63);
        bytes
    }

    fn send(d: &mut Decoder, sequence: u8, blocks: &[(u8, &[u8])]) -> u64 {
        let packet = packet(sequence, blocks);
        let mut mask = 0;
        for (i, &[first, second]) in packet.as_chunks::<2>().0.iter().enumerate() {
            assert_eq!(mask, 0);
            mask = d.push(if i == 0 { 3 } else { 2 }, first, second);
        }
        mask
    }

    #[test]
    fn service_one_display_and_clear_from_raw_dtvcc_pairs() {
        let mut d = Decoder::default();
        let packet = b"\x08\x2e\x98\x20\x00\x00\x01\x29\x00Bonjour";
        assert_eq!(d.push(3, packet[0], packet[1]), 0);
        for &[a, b] in packet[2..].as_chunks::<2>().0 {
            d.push(2, a, b);
        }
        assert_eq!(d.text(1), "Bonjour");
        assert_eq!(d.push(3, 0x42, 0x22), 0);
        assert_eq!(d.text(1), "Bonjour");
        assert_eq!(d.push(2, 0x88, 0x01), 2);
        assert!(d.text(1).is_empty());
    }

    #[test]
    fn full_widescreen_windows_stay_inside_the_shared_cue_limit() {
        let mut d = Decoder::default();
        let mut sequence = 0;
        let notes = [0x7f; 30];
        for n in 0..8 {
            let mut define = VISIBLE.to_vec();
            define[0] += n;
            send(&mut d, sequence, &[(63, &define)]);
            sequence = (sequence + 1) & 3;
            // Seven packets of 90 three-byte glyphs fill 15 rows of 42.
            for _ in 0..7 {
                send(
                    &mut d,
                    sequence,
                    &[(63, &notes), (63, &notes), (63, &notes)],
                );
                sequence = (sequence + 1) & 3;
            }
        }
        let text = d.text(63);
        assert_eq!(text.lines().count(), ROWS * 8);
        assert!(text.lines().all(|line| line.chars().count() == COLUMNS));
        assert!(text.len() <= 16 * 1024);
    }

    #[test]
    fn complete_packets_publish_only_affected_standard_and_extended_services() {
        let mut d = Decoder::default();
        assert_eq!(d.push(2, 0xff, 0xff), 0);
        let bytes = packet(
            3,
            &[
                (1, VISIBLE),
                (1, b"one"),
                (7, VISIBLE),
                (7, b"seven"),
                (63, VISIBLE),
                (63, b"last"),
            ],
        );
        let (last, prefix) = bytes.as_chunks::<2>().0.split_last().unwrap();
        for (i, &[first, second]) in prefix.iter().enumerate() {
            assert_eq!(d.push(if i == 0 { 3 } else { 2 }, first, second), 0);
            assert!(d.text(1).is_empty());
        }
        assert_eq!(d.push(2, last[0], last[1]), 2 | (1 << 7) | (1 << 63));
        assert_eq!(d.text(1), "one");
        assert_eq!(d.text(7), "seven");
        assert_eq!(d.text(63), "last");
        assert_eq!(send(&mut d, 0, &[]), 0);
        assert_eq!(send(&mut d, 1, &[(1, b"!")]), 2);
        assert_eq!(d.text(1), "one!");
        assert_eq!(d.text(63), "last");
        assert!(d.text(0).is_empty() && d.text(64).is_empty());
    }

    #[test]
    fn buffers_hidden_windows_then_displays_toggles_clears_and_deletes() {
        let mut d = Decoder::default();
        let hidden = b"\x98\x00\x3c\x00\x01\x29\x00below";
        let above = b"\x99\x20\x04\x00\x01\x29\x00above";
        assert_eq!(send(&mut d, 0, &[(1, hidden)]), 0);
        assert_eq!(d.text(1), "");
        send(&mut d, 1, &[(1, above), (1, &[0x89, 1])]);
        assert_eq!(d.text(1), "above\nbelow");
        send(&mut d, 2, &[(1, &[0x8a, 2, 0x80, b'!'])]);
        assert_eq!(d.text(1), "below!");
        send(&mut d, 3, &[(1, &[0x8b, 3])]);
        assert_eq!(d.text(1), "above");
        send(&mut d, 0, &[(1, &[0x88, 2, 0x89, 1])]);
        assert_eq!(d.text(1), "below!");
        send(&mut d, 1, &[(1, &[0x8c, 1, b'X', 0x89, 1])]);
        assert_eq!(d.text(1), "");
        send(&mut d, 2, &[(1, &[0x81, b'Y'])]);
        assert_eq!(d.text(1), "Y");
        assert_eq!(send(&mut d, 3, &[(1, &[0x8f, b'Z'])]), 2);
        assert_eq!(d.text(1), "");
    }

    #[test]
    fn handles_pen_location_backspace_and_bounded_roll_up() {
        let mut d = Decoder::default();
        let two_lines = b"\x98\x38\x00\x00\x01\x29\x00One\rTwo";
        send(&mut d, 0, &[(2, two_lines)]);
        assert_eq!(d.text(2), "One\nTwo");
        send(&mut d, 1, &[(2, b"\rFour\x08r!")]);
        assert_eq!(d.text(2), "Two\nFour!");
        send(&mut d, 2, &[(2, b"\x92\x00\x01a\x92\x01\x00\x0enew")]);
        assert_eq!(d.text(2), "Tao\nnew");
        send(&mut d, 3, &[(2, b"\x0creset")]);
        assert_eq!(d.text(2), "reset");
    }

    #[test]
    fn command_operands_cannot_inject_text_or_consume_the_next_service() {
        let mut d = Decoder::default();
        let commands = b"\x90xx\x91xxx\x97xxxx\x8dX\x8e\x11X\x19XX";
        let extended = b"\x10\x18XXX\x10\x80xxxx\x10\x90\xc2XX";
        let text = b"caf\xe9 \x10\x33Hi\x10\x34\x10\x25\x7f\x18\x00!\x10\x90\xff";
        let mask = send(
            &mut d,
            0,
            &[
                (1, VISIBLE),
                (1, commands),
                (1, extended),
                (1, text),
                (2, VISIBLE),
                (2, b"second"),
            ],
        );
        assert_eq!(mask, 6);
        assert_eq!(d.text(1), "café “Hi”…♫!");
        assert_eq!(d.text(2), "second");
        assert_eq!(send(&mut d, 1, &[(1, &[0x98, 0x8f, 0x8f]), (2, b"!")]), 4);
        assert_eq!(d.text(1), "café “Hi”…♫!");
        assert_eq!(d.text(2), "second!");
    }

    #[test]
    fn size_zero_is_a_full_packet_and_sequence_loss_retires_stale_windows() {
        let mut d = Decoder::default();
        let full: &[(u8, &[u8])] = &[
            (1, VISIBLE),
            (1, &[b'A'; 31]),
            (1, &[b'B'; 31]),
            (1, &[b'C'; 31]),
            (1, &[b'D'; 22]),
        ];
        assert_eq!(packet(0, full).len(), 128);
        assert_eq!(send(&mut d, 0, full), 2);
        assert_eq!(d.text(1).replace('\n', "").len(), 115);
        assert_eq!(d.push(3, 0x40 | 3, 0x24), 0);
        assert_eq!(d.push(2, b'H', b'i'), 0);
        assert!(!d.text(1).is_empty());
        assert_eq!(send(&mut d, 2, &[(6, VISIBLE), (6, b"now")]), 2 | 64);
        assert_eq!(d.text(1), "");
        assert_eq!(d.text(6), "now");
        assert_eq!(d.push(2, b'X', b'X'), 0);
        assert_eq!(d.text(6), "now");
    }
}
