//! Bounded compressed history for clear, packet-aligned AVC/AAC broadcasts.
//! Boundary detection is only a hint. Recheck the whole snapshot using
//! the strict transport parser before making it available for playback.
use super::{MAX_SEGMENT, ts};
use std::{collections::VecDeque, sync::Arc};

const PACKET: usize = 188;
const GROUPS: usize = 64;

/// One writer per connection. Never splice across a reconnect.
pub struct Replay {
    limit: usize,
    groups: VecDeque<Arc<[u8]>>,
    sealed: usize,
    current: Vec<u8>,
    started: bool,
    pat: Option<usize>,
    packet: [u8; PACKET],
    used: usize,
}

/// Clone only references under the writer's lock. Validation and copying
/// run separately so the network and decoder can continue to make progress.
pub struct Snapshot(Vec<Arc<[u8]>>);

impl Snapshot {
    /// Return the original multiplexed bytes with both stream clocks intact.
    pub fn validated(self) -> Option<Vec<u8>> {
        let bytes = self.0.concat();
        super::transport_stream(&bytes, false)?;
        Some(bytes)
    }
}

impl Replay {
    /// Limit compressed payload bytes, including the unfinished group.
    pub fn new(limit: usize) -> Option<Self> {
        (256 * 1024..=MAX_SEGMENT).contains(&limit).then(|| Self {
            limit,
            groups: VecDeque::new(),
            sealed: 0,
            current: Vec::new(),
            started: false,
            pat: None,
            packet: [0; PACKET],
            used: 0,
        })
    }

    /// The newest group needs the next independently decodable boundary.
    pub fn snapshot(&self) -> Option<Snapshot> {
        (!self.groups.is_empty()).then(|| Snapshot(self.groups.iter().cloned().collect()))
    }

    /// Network read boundaries need not coincide with packet boundaries.
    pub fn push(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let count = bytes.len().min(PACKET - self.used);
            self.packet[self.used..self.used + count].copy_from_slice(&bytes[..count]);
            self.used += count;
            bytes = &bytes[count..];
            if self.used == PACKET {
                self.used = 0;
                self.accept();
            }
        }
    }

    fn reset(&mut self) {
        self.groups.clear();
        self.sealed = 0;
        self.current.clear();
        self.started = false;
        self.pat = None;
    }

    fn accept(&mut self) {
        let p = &self.packet;
        if p[0] != 0x47
            || p[1] & 0x80 != 0
            || p[3] & 0xc0 != 0
            || p[3] & 0x30 == 0
            || (p[3] & 0x20 != 0 && (p[4] > 183 || (p[4] > 0 && p[5] & 0x80 != 0)))
        {
            self.reset();
            return;
        }
        let start = p[1] & 0x40 != 0;
        if start && p[1] & 31 == 0 && p[2] == 0 {
            if !self.started {
                self.current.clear();
            }
            self.pat = Some(self.current.len());
        } else if start
            && self.pat.is_some()
            && ts::payload(p).is_some_and(|(data, _)| data.starts_with(&[0, 0, 1, 0xe0]))
        {
            let boundary = self.pat.take().unwrap_or_default();
            if p[3] & 0x20 != 0 && p[4] > 0 && p[5] & 0x40 != 0 {
                if self.started {
                    let next = self.current.split_off(boundary);
                    let group = std::mem::replace(&mut self.current, next);
                    self.sealed += group.len();
                    self.groups.push_back(group.into());
                }
                self.started = true;
            }
        }
        if !self.started && self.pat.is_none() {
            return;
        }
        while self.sealed + self.current.len() + PACKET > self.limit || self.groups.len() > GROUPS {
            let Some(group) = self.groups.pop_front() else {
                self.reset();
                return;
            };
            self.sealed -= group.len();
        }
        self.current.extend_from_slice(&self.packet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unit(marker: u8) -> Vec<u8> {
        let mut pat = [0; PACKET];
        pat[..4].copy_from_slice(&[0x47, 0x40, 0, 0x10]);
        let mut random = [marker; PACKET];
        random[..10].copy_from_slice(&[0x47, 0x41, 0, 0x30, 1, 0x40, 0, 0, 1, 0xe0]);
        [pat, random].concat()
    }
    #[test]
    fn splits_only_on_complete_random_access_and_never_promotes_unvalidated_data() {
        let mut replay = Replay::new(1 << 20).unwrap();
        let data = [unit(1), unit(2), unit(3)].concat();
        for part in data.chunks(29) {
            replay.push(part);
        }
        let snapshot = replay.snapshot().unwrap();
        assert_eq!(snapshot.0.concat(), data[..4 * PACKET]);
        replay.push(&[0; PACKET]);
        assert!(replay.snapshot().is_none());
        assert!(snapshot.validated().is_none());
    }
    #[test]
    fn oversized_groups_and_encrypted_packets_cannot_escape_the_cap() {
        assert!(Replay::new(0).is_none());
        assert!(Replay::new(MAX_SEGMENT + 1).is_none());
        let mut replay = Replay::new(1 << 18).unwrap();
        for i in 0..100 {
            replay.push(&unit(i));
        }
        assert_eq!(replay.groups.len(), GROUPS);
        let mut packet = [0; PACKET];
        packet[..4].copy_from_slice(&[0x47, 1, 0, 0x10]);
        for _ in 0..1500 {
            replay.push(&packet);
            assert!(replay.sealed + replay.current.len() <= replay.limit);
        }
        assert!(replay.snapshot().is_none());
        replay.push(&unit(1));
        replay.push(&unit(2));
        packet[3] = 0x90;
        replay.push(&packet);
        assert!(replay.snapshot().is_none());
    }
}
