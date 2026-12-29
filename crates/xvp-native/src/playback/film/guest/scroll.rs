//! The subtitles of one track that another reader gives.
//!
//! Every track with texts is read along, so that another choice is there at once. Pictures stay
//! packed until somebody wants to see them, and then only some of them are unpacked in advance.

use crate::playback::{
    Format, Packet, Piece, Sample,
    film::texts::{self, LARGE, MANY},
    source::Act,
};
use std::{collections::VecDeque, sync::Arc};
use xvp_core::{
    captions::{Cue, pictures::Pictures},
    time::Time,
};

/// A subtitle without a stated length is on the screen for this long. A picture stays until
/// the next one comes.
const LASTING: Time = Time::from_millis(4_000);
/// So many bytes of pictures wait for their time, and the others stay packed.
const WAITING: usize = 4 * 1024 * 1024;
/// Who shows a picture without an end hears this long in advance that it goes on.
const NOTICE: Time = Time::from_millis(5_000);

/// See the [module](self).
pub struct Scroll {
    /// Position in the list of the file.
    pub track: usize,
    format: Arc<Format>,
    /// From where on every subtitle is here.
    pub from: Time,
    cues: Vec<Cue>,
    /// Whether the player has all of them.
    pub told: bool,
    /// Until where the player knows what there is.
    until: Time,
    /// Reads the subtitles if they are pictures.
    pictures: Option<Pictures>,
    /// Those that are still packed.
    queue: VecDeque<Packet>,
    pages: texts::Pages,
}

impl Scroll {
    /// A track without any subtitles yet.
    pub fn new(track: usize, format: Arc<Format>, pictures: Option<Pictures>) -> Self {
        Self {
            track,
            format,
            from: Time::ZERO,
            cues: Vec::new(),
            told: false,
            until: Time::ZERO,
            pictures,
            queue: VecDeque::new(),
            pages: texts::Pages::default(),
        }
    }

    /// The reader goes somewhere else. Texts of another place are still right if a viewer
    /// comes back there, but a picture can need the ones before it.
    pub fn restart(&mut self, from: Time) {
        (self.from, self.told) = (from, false);
        if matches!(self.format.track.codec, "eia_608" | "dvb_teletext") {
            self.pages = texts::Pages::default();
            self.cues.clear();
        }
        if let Some(pictures) = &mut self.pictures {
            pictures.restart();
            self.cues.clear();
            self.queue.clear();
        }
    }

    /// Nobody goes back to before this.
    pub fn release(&mut self, old: Time) {
        self.from = self.from.max(old);
        if self.pictures.is_some() {
            let old = old.as_seconds();
            self.cues.retain(|cue| cue.end > old);
        }
    }

    /// Remember a subtitle that the reader found.
    pub fn add(&mut self, sample: Sample) {
        let Some(present) = sample.present.or(sample.decode) else {
            return;
        };
        let stated = sample.duration > Time::ZERO;
        let usual = if self.pictures.is_some() {
            Time::ZERO
        } else {
            LASTING
        };
        let packet = Packet {
            format: Arc::clone(&self.format),
            data: Piece::all(sample.bytes),
            decode: present,
            present,
            duration: if stated { sample.duration } else { usual },
            key: true,
            shown: true,
            fresh: false,
            at_once: false,
        };
        let mut total = 0;
        if self.pictures.is_some() {
            self.queue.push_back(packet);
            let fits = |packet: &&Packet| {
                total += packet.data.bytes().map_or(0, <[u8]>::len);
                total <= LARGE
            };
            let count = self.queue.iter().rev().take(MANY).take_while(fits).count();
            self.queue.drain(..self.queue.len() - count);
            return;
        }
        // The reader can come by the same place again.
        if let Some(changed) = self.pages.read(
            &packet,
            packet.data.bytes().unwrap_or_default(),
            true,
            &mut self.cues,
        ) {
            self.told &= !changed;
        } else if let Some(cue) = texts::cue(&packet).filter(|cue| !self.cues.contains(cue)) {
            self.cues.push(cue);
            self.told = false;
        }
        let fits = |cue: &&Cue| {
            total += texts::size(cue);
            total <= LARGE
        };
        let count = self.cues.iter().rev().take(MANY).take_while(fits).count();
        self.cues.drain(..self.cues.len() - count);
    }

    /// Unpack the pictures that come next after a moment.
    fn unpack(&mut self, at: Time) {
        let Some(pictures) = &mut self.pictures else {
            return;
        };
        let at = at.as_seconds();
        loop {
            let coming = self.cues.iter().filter(|cue| cue.start > at);
            if coming.map(texts::size).sum::<usize>() > WAITING {
                break;
            }
            let Some(packet) = self.queue.pop_front() else {
                break;
            };
            if let Some(data) = texts::unwrap(&packet) {
                let (start, duration) = (packet.present, packet.duration);
                self.told &= !pictures.read(&data, start, duration, &mut self.cues);
            }
        }
    }

    /// What the player should know about them at a moment, if that is new. The reader came
    /// by everything until `known`.
    pub fn show(&mut self, at: Time, known: Time, second: bool) -> Option<Act> {
        self.unpack(at);
        let known = known.max(self.from);
        // It is on the screen for as long as nobody says that it goes.
        let is_open = |cue: &Cue| cue.end == f64::INFINITY;
        let goes_on = known > self.until && self.until < at + NOTICE;
        let goes_on = goes_on && self.cues.iter().any(is_open);
        if std::mem::replace(&mut self.told, true) && !goes_on {
            return None;
        }
        let from = self.from.as_seconds();
        let cues = self.cues.iter().filter(|cue| cue.end > from);
        let cues: Vec<_> = cues.cloned().collect();
        // A subtitle stays to its end, even if nobody knows yet what comes with it.
        let ends = cues.iter().filter_map(|cue| Time::from_seconds(cue.end));
        self.until = ends.fold(known, Time::max);
        Some(Act::Cues {
            second,
            from: self.from,
            until: self.until,
            cues: Some(cues),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{Lane, testing};

    #[test]
    fn line_21_triplets_do_not_cross_a_seek() {
        let mut format = testing::format(1, Lane::Sound);
        Arc::make_mut(&mut format).track.codec = "eia_608";
        let mut scroll = Scroll::new(0, format, None);
        let sample = |at, bytes: &[u8]| Sample {
            track: 0,
            bytes: bytes.to_vec(),
            present: Some(Time::from_millis(at)),
            decode: None,
            duration: Time::ZERO,
            key: true,
        };
        scroll.add(sample(0, b"\xfc\x94"));
        scroll.add(sample(1000, b"\xfc\x94\x29\xfc\xc8\xe9"));
        scroll.add(sample(3000, b"\xfc\x94\x2c"));
        assert_eq!(scroll.cues.len(), 1);
        assert_eq!((&*scroll.cues[0].text, scroll.cues[0].end), ("Hi", 3.));
        scroll.restart(Time::ZERO);
        scroll.add(sample(1000, b"\xfc\xc8\xe9"));
        assert!(scroll.cues.is_empty());
    }
}
