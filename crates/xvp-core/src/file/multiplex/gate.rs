//! Leave out the pictures that a decoder cannot show after it began in the middle of a film.

use super::Packet;

/// Some pictures are shown before the one that a decoder began with but come after it, and
/// need others that came before both.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gate {
    /// When the first picture is shown, and whether such ones can follow it.
    first: Option<(i64, bool)>,
    /// Whether another picture came since then that a decoder can start with.
    over: bool,
}

impl Gate {
    /// Whether a decoder can show the next picture. Until the first one that it can begin
    /// with, it can show none.
    pub fn admits(&mut self, packet: &Packet) -> bool {
        let Some((time, open)) = self.first else {
            self.first = packet.key.then_some((packet.time, packet.open));
            return packet.key;
        };
        self.over |= packet.key;
        self.over || !(packet.needs || open && packet.time < time)
    }

    /// When the first picture is shown.
    pub fn first(&self) -> Option<i64> {
        self.first.map(|(time, _)| time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(time: i64, key: bool, open: bool, needs: bool) -> Packet {
        Packet {
            parts: Vec::new(),
            time,
            duration: 1,
            decode: time,
            ready: time,
            key,
            open,
            needs,
            shape: None,
        }
    }

    #[test]
    fn pictures_before_the_first_one_are_left_out() {
        let mut gate = Gate::default();
        assert!(!gate.admits(&packet(1, false, false, false)));
        assert_eq!(gate.first(), None);
        assert!(gate.admits(&packet(5, true, true, false)));
        assert!(!gate.admits(&packet(3, false, false, false)));
        assert!(gate.admits(&packet(8, false, false, false)));
        // The ones around the next start have everything that they need.
        assert!(gate.admits(&packet(12, true, true, false)));
        assert!(gate.admits(&packet(10, false, false, false)));
        assert_eq!(gate.first(), Some(5));
    }

    #[test]
    fn some_pictures_say_what_they_need() {
        let mut gate = Gate::default();
        assert!(gate.admits(&packet(5, true, false, false)));
        assert!(!gate.admits(&packet(3, false, false, true)));
        assert!(gate.admits(&packet(4, false, false, false)));
        assert!(gate.admits(&packet(9, true, false, false)));
        assert!(gate.admits(&packet(7, false, false, true)));
    }
}
