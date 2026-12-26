//! Whether the pictures of the painter are on the display already. The renderer counts a picture
//! as shown when it gives it away, and painting it takes a moment.

/// See the [module](self).
#[derive(Default)]
pub struct Landing {
    /// So many pictures the renderer has given away.
    given: u64,
    /// So many of them were painted or left out.
    painted: u64,
    /// The last order that somebody asked about, and how many pictures were given away by then.
    asked: (u32, u64),
    /// Whether somebody waits for them.
    is_awaited: bool,
}

impl Landing {
    /// One more is on its way.
    pub fn give(&mut self) {
        self.given += 1;
    }

    /// Nobody paints any more, so nobody should wait for that.
    pub fn give_up(&mut self) {
        self.painted = self.given;
    }

    /// Whether the first pictures are there that the renderer has given away after so many
    /// orders.
    pub fn is_done(&mut self, orders: u32) -> bool {
        if self.asked.0 != orders {
            self.asked = (orders, self.given);
        }
        self.is_awaited = self.painted < self.asked.1;
        !self.is_awaited
    }

    /// So many pictures are done by now. This tells whether somebody has waited for that.
    pub fn paint(&mut self, painted: u64) -> bool {
        self.painted = painted;
        self.is_awaited && painted >= self.asked.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(count: usize) -> Landing {
        let mut landing = Landing::default();
        (0..count).for_each(|_| landing.give());
        landing
    }

    #[test]
    fn a_picture_is_there_once_it_is_painted() {
        let mut landing = given(2);
        assert!(!landing.is_done(3));
        assert!(!landing.paint(1));
        assert!(!landing.is_done(3));
        assert!(landing.paint(2));
        assert!(landing.is_done(3));
    }

    #[test]
    fn nobody_waits_for_the_pictures_that_follow() {
        let mut landing = given(1);
        assert!(!landing.is_done(3));
        // A painter that is always behind would never be done with all of them.
        landing.give();
        landing.give();
        assert!(landing.paint(1));
        assert!(landing.is_done(3));
        assert!(!landing.paint(2));
        // They count again for the next order.
        assert!(!landing.is_done(4));
        assert!(landing.paint(3));
    }

    #[test]
    fn nobody_waits_for_a_painter_that_is_gone() {
        let mut landing = given(1);
        assert!(!landing.is_done(1));
        landing.give_up();
        assert!(landing.is_done(1));
    }
}
