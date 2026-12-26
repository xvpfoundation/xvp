//! Verify RPZA preroll independently of the MOV sync-sample flags.

/// A skipped 4×4 block inherits its previous pixels. Every other RPZA opcode
/// replaces whole blocks without referring to neighbors. Once all blocks have
/// been replaced, an earlier reference picture can no longer affect the output.
pub struct RpzaHistory {
    written: Vec<u32>,
    blocks: usize,
    missing: usize,
    packets_left: u16,
    bytes_left: usize,
}

impl RpzaHistory {
    /// Begin a single seek attempt. Dimensions must match the decoder.
    pub fn create(width: u32, height: u32) -> Option<Self> {
        if !(1..=4096 * 2304).contains(&width.checked_mul(height)?) {
            return None;
        }
        let blocks = (width.div_ceil(4) * height.div_ceil(4)) as usize;
        Some(Self {
            written: vec![0; blocks.div_ceil(32)],
            blocks,
            missing: blocks,
            packets_left: 256,
            bytes_left: 32 * 1024 * 1024,
        })
    }

    /// Observe packets in decode order. Return 1 for complete coverage, 0
    /// when earlier pixels still matter, or -1 permanently on invalid input
    /// or budget exhaustion. A decoder error also invalidates the attempt.
    pub fn observe(&mut self, data: &[u8]) -> i32 {
        if self.packets_left == 0
            || data.len() > 16 * 1024 * 1024
            || data.len() > self.bytes_left
            || self.packet(data).is_none()
        {
            self.packets_left = 0;
            return -1;
        }
        self.packets_left -= 1;
        self.bytes_left -= data.len();
        i32::from(self.missing == 0)
    }
}

impl RpzaHistory {
    fn packet(&mut self, data: &[u8]) -> Option<()> {
        let (&header, mut bytes) = data.split_first_chunk::<4>()?;
        if header[0] != 0xe1 || (u32::from_be_bytes(header) & 0x00ff_ffff) as usize != data.len() {
            return None;
        }
        let mut block = 0;
        while let Some(&opcode) = bytes.first() {
            let run = usize::from(opcode & 31) + 1;
            let (count, size) = match opcode {
                // A leading color encodes one block. The high bit of the
                // next color distinguishes a palette from 16 raw colors.
                0x00..=0x7f => (1, if bytes.get(2)? & 0x80 != 0 { 8 } else { 32 }),
                0x80..=0x9f => (run, 1),
                0xa0..=0xbf => (run, 3),
                0xc0..=0xdf => (run, 5 + run * 4),
                _ => return None,
            };
            bytes = bytes.get(size..)?;
            if block + count > self.blocks {
                return None;
            }
            if opcode & 0xe0 != 0x80 && self.missing != 0 {
                self.mark(block, count);
            }
            block += count;
        }
        (block == self.blocks).then_some(())
    }

    // At most 32 consecutive blocks, possibly spanning two words.
    fn mark(&mut self, first: usize, count: usize) {
        let mut mask = ((1u64 << count) - 1) << (first % 32);
        let mut index = first / 32;
        while mask != 0 {
            let word = &mut self.written[index];
            self.missing -= (mask as u32 & !*word).count_ones() as usize;
            *word |= mask as u32;
            mask >>= 32;
            index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(body: &[u8]) -> Vec<u8> {
        let mut data = ((body.len() as u32 + 4) | 0xe100_0000)
            .to_be_bytes()
            .to_vec();
        data.extend_from_slice(body);
        data
    }

    #[test]
    fn coverage_accumulates_across_deltas_and_partial_edge_blocks() {
        let mut history = RpzaHistory::create(70 * 4 - 1, 3).unwrap();
        // Skip 31, write 32 across a word boundary, skip seven.
        let middle = packet(&[0x9e, 0xbf, 0, 0, 0x86]);
        assert_eq!(history.observe(&middle), 0);
        assert_eq!(history.missing, 38);
        assert_eq!(history.observe(&middle), 0);
        assert_eq!(history.missing, 38);
        let edges = packet(&[0xbe, 0, 0, 0x9f, 0xa6, 0, 0]);
        assert_eq!(history.observe(&edges), 1);
        assert_eq!(history.observe(&packet(&[0x9f, 0x9f, 0x85])), 1);
    }

    #[test]
    fn raw_and_palette_opcodes_write_the_entire_picture() {
        let mut history = RpzaHistory::create(5, 5).unwrap();
        let mut body = vec![0x7f; 32];
        body.extend([0x7f, 0, 0x80, 0, 0, 0, 0, 0]);
        body.push(0xc1);
        body.extend([0; 12]);
        assert_eq!(history.observe(&packet(&body)), 1);
    }

    #[test]
    fn invalid_packets_permanently_invalidate_even_a_complete_history() {
        let good = packet(&[0xa0, 0, 0]);
        let mut bad_length = good.clone();
        bad_length[3] -= 1;
        for bad in [
            vec![],
            vec![0xe1, 0, 0],
            vec![0xff, 0, 0, 5, 0x80],
            bad_length,
            packet(&[]),
            packet(&[0x81]),
            packet(&[0x80, 0x80]),
            packet(&[0xa0, 0]),
            packet(&[0xc0, 0, 0, 0, 0, 0, 0, 0]),
            packet(&[0xe0]),
            packet(&[0, 0]),
            packet(&[0, 0, 0x80]),
            packet(&[0; 31]),
        ] {
            let mut history = RpzaHistory::create(4, 4).unwrap();
            assert_eq!(history.observe(&good), 1);
            assert_eq!(history.observe(&bad), -1, "{bad:?}");
            assert_eq!(history.observe(&good), -1);
        }
        let mut history = RpzaHistory::create(8, 4).unwrap();
        assert_eq!(history.observe(&good), -1);
        assert_eq!(history.observe(&packet(&[0xa1, 0, 0])), -1);
    }

    #[test]
    fn dimensions_and_both_history_budgets_are_bounded() {
        assert!(RpzaHistory::create(4096, 2304).is_some());
        for (w, h) in [(0, 4), (4, 0), (4097, 2304), (u32::MAX, u32::MAX)] {
            assert!(RpzaHistory::create(w, h).is_none());
        }
        let mut history = RpzaHistory::create(4, 4).unwrap();
        let skip = packet(&[0x80]);
        for _ in 0..256 {
            assert_eq!(history.observe(&skip), 0);
        }
        assert_eq!(history.observe(&skip), -1);
        let mut history = RpzaHistory::create(256, 256).unwrap();
        let raw = packet(&vec![0; 4096 * 32]);
        for _ in 0..255 {
            assert_eq!(history.observe(&raw), 1);
        }
        assert_eq!(history.observe(&raw), -1);
        assert_eq!(history.observe(&packet(&[0x9f; 128])), -1);
    }
}
