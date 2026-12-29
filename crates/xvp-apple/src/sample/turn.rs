//! Decodes the pictures of a film that cannot go to the screen as they are, and turns them.
//!
//! A phone writes what its sensor sees, and says in the file how to hold it. No output of
//! the system reads that: neither the layer for sample buffers nor the small window that
//! shows such a layer. So these pictures arrive there decoded and upright, and nothing that
//! comes after this has to know. The same goes for a film with subtitles drawn on it.

use super::{SampleBuffer, system::*};
use std::{ffi::c_void, sync::Arc, time::Duration};
use xvp_core::{
    display::Orientation,
    reorder::{Place, Reorder},
    time::Time,
};
use xvp_native::playback::Packet;

/// How many pictures a decoder works on while others wait for their turn.
const AHEAD: usize = 3;
/// More pictures than any decoder holds back.
const DEEPEST: usize = 32;
/// How often to look whether a screen whose clock stands still let go of a picture.
const LOOKS: u32 = 10;
/// As many pictures in a row can be damaged before the device counts as unable.
const FAILURES: u32 = 5;

/// What went wrong with the decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The system took it away. Another one can go on.
    Lost,
    /// It cannot decode this.
    Refused,
}

impl Trouble {
    /// What an error of the system means. None if only one picture is damaged.
    fn of(status: i32) -> Option<Self> {
        // An application in the background loses its decoder, and so does everybody when the
        // decoder of the device fails.
        const LOST: [i32; 4] = [-12903, -12911, -12913, -17690];
        LOST.contains(&status).then_some(Self::Lost)
    }
}

/// What there is to show.
pub enum Next {
    /// An upright picture that nobody else has, and its time.
    Picture(SampleBuffer, Time),
    /// Nothing without another packet.
    Packet,
    /// Nothing until the decoder is done with a picture.
    Decoder,
    /// Nothing until the screen has let go of a picture.
    Room,
    /// Nothing, because of the decoder.
    Trouble(Trouble),
}

struct Ticket {
    decoder: Arc<Decoder>,
    orientation: Orientation,
    number: usize,
    present: Time,
    length: Time,
    at_once: bool,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        // One that comes too late for the screen leaves without its picture.
        self.decoder.forget(self.number);
    }
}

/// The pictures of one film between its packets and the screen.
#[derive(Default)]
pub struct Upright {
    decoder: Option<Arc<Decoder>>,
    turner: Option<Turner>,
    order: Reorder<Ticket>,
    /// It is the next one, and waits for room.
    first: Option<Ticket>,
    description: Option<Owned<Description>>,
    held: Option<u32>,
    depth: usize,
    count: usize,
    failures: u32,
    length: Time,
    /// How often this looked for room in vain, and whether it got new memory after that.
    looks: u32,
    renewed: bool,
}

impl Upright {
    /// Whether no picture is on its way.
    pub fn is_empty(&self) -> bool {
        self.first.is_none() && self.order.is_empty()
    }

    /// How many finished pictures nobody has taken.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.decoder.as_ref().map_or(0, |decoder| decoder.kept())
    }

    /// Whether the decoder should get another packet before the next picture leaves.
    pub fn wants_more(&self) -> bool {
        let waiting = self.order.len() + usize::from(self.first.is_some());
        waiting < self.depth.max(AHEAD)
    }

    /// Whether the decoder should not get another packet for now.
    pub fn is_busy(&self) -> bool {
        self.decoder.as_ref().is_some_and(|it| it.is_full())
    }

    /// Forget all pictures, for a viewer who goes somewhere else.
    pub fn clear(&mut self) {
        // The next packet makes another decoder. This one ends with the last picture that
        // it still works on.
        self.decoder = None;
        self.order.clear();
        self.first = None;
        self.depth = 0;
        self.failures = 0;
        self.renewed = false;
        self.look_again();
    }

    /// The clock of the screen changed, so it can let go of pictures again.
    pub fn look_again(&mut self) {
        self.looks = 0;
    }

    /// Decode a packet, given with the buffer that was made from it.
    pub fn add(&mut self, packet: &Packet, sample: &SampleBuffer) -> Result<(), Trouble> {
        let track = &packet.format.track;
        let description = sample.0.description().ok_or(Trouble::Refused)?;
        let decoder = self.decoder.take().filter(|_| !packet.fresh);
        let decoder = match decoder.filter(|decoder| decoder.accepts(&description)) {
            Some(decoder) => decoder,
            None => {
                self.order.begin();
                self.held = track.held();
                Arc::new(Decoder::new(description).ok_or(Trouble::Refused)?)
            }
        };
        self.decoder = Some(decoder.clone());
        self.count += 1;
        let number = packet.shown.then_some(self.count);
        if let Err(status) = decoder.decode(&sample.0, number) {
            return self.failed(status);
        }
        if packet.shown {
            self.length = packet.duration;
            let place = Place {
                decode: packet.decode,
                present: packet.present,
                at_once: packet.at_once,
            };
            let ticket = Ticket {
                decoder,
                orientation: track.orientation(),
                number: self.count,
                present: packet.present,
                length: packet.duration,
                at_once: packet.at_once,
            };
            self.order.push(place, ticket);
        }
        Ok(())
    }

    /// The next picture for the screen. With `all`, no other packet follows.
    pub fn next(&mut self, all: bool) -> Next {
        loop {
            let all = all || self.depth >= DEEPEST;
            let first = self.first.take();
            let Some(ticket) = first.or_else(|| self.order.next(self.held, all)) else {
                // The ones that are there wait for more than the decoder was given.
                self.depth = self.order.len() + AHEAD;
                return Next::Packet;
            };
            let known = self.turner.as_ref().map(Turner::orientation);
            if known != Some(ticket.orientation) {
                self.turner = Turner::new(ticket.orientation);
            }
            let Some(turner) = &mut self.turner else {
                return Next::Trouble(Trouble::Refused);
            };
            if !turner.has_room() {
                self.first = Some(ticket);
                return Next::Room;
            }
            let Some(result) = ticket.decoder.take(ticket.number) else {
                self.first = Some(ticket);
                return Next::Decoder;
            };
            let result = result.and_then(|picture| turner.turn(&picture).ok_or(0));
            let picture = match result {
                Ok(picture) => picture,
                Err(status) => match self.failed(status) {
                    Ok(()) => continue,
                    Err(trouble) => return Next::Trouble(trouble),
                },
            };
            let Some(sample) = self.wrap(&picture, &ticket) else {
                return Next::Trouble(Trouble::Refused);
            };
            self.failures = 0;
            return Next::Picture(sample, ticket.present);
        }
    }

    /// When to look for room again. None if that is of no use, because the clock of the
    /// screen stands still.
    pub fn pause(&mut self, runs: bool) -> Option<Duration> {
        self.looks += 1;
        if !runs && self.looks > LOOKS {
            // A screen can keep pictures from before a seek until it gets others.
            if self.renewed {
                return None;
            }
            self.renewed = true;
            self.look_again();
            self.turner.as_mut().map(Turner::renew);
        }
        let count = self.turner.as_ref().map_or(1, Turner::count);
        let quarter = self.length.as_seconds() * f64::from(count) / 4.;
        Some(Duration::from_secs_f64(quarter.clamp(0.01, 0.1)))
    }

    fn failed(&mut self, status: i32) -> Result<(), Trouble> {
        if let Some(trouble) = Trouble::of(status) {
            return Err(trouble);
        }
        self.failures += 1;
        if self.failures < FAILURES {
            Ok(())
        } else {
            Err(Trouble::Refused)
        }
    }

    fn wrap(&mut self, picture: &Owned<Pixels>, ticket: &Ticket) -> Option<SampleBuffer> {
        let description = picture.described(self.description.take())?;
        let timing = Timing::new(ticket.present, ticket.length);
        let mut sample = Owned::<Sample>::decoded(picture, &description, &timing)?;
        self.description = Some(description);
        if ticket.at_once {
            sample.mark(kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue);
        }
        Some(SampleBuffer(sample))
    }
}

/// Puts pictures upright that another decoder made.
pub struct Frames(Turner);

impl Frames {
    /// None if they are upright, or if the system cannot turn any.
    pub fn new(orientation: Orientation) -> Option<Self> {
        let turner = (!orientation.is_upright()).then(|| Turner::new(orientation));
        turner.flatten().map(|turner| Self(turner.unlimited()))
    }

    /// The reader has already turned the picture. The decoder can still refer to
    /// its pixels, so draw on a private copy even when it is upright.
    pub fn copier() -> Option<Self> {
        Turner::new(Orientation::default()).map(|turner| Self(turner.unlimited()))
    }

    /// # Safety
    /// The reader holds this pixel buffer for the duration of the call.
    #[allow(unsafe_code)]
    pub unsafe fn copy(
        &mut self,
        picture: *const c_void,
        at: Time,
        duration: Time,
    ) -> Option<SampleBuffer> {
        // SAFETY: The caller holds the picture.
        let source = unsafe { Owned::<Pixels>::share(picture) }?;
        let picture = self.0.copy(&source)?;
        let description = picture.described(None)?;
        let timing = Timing::new(at, duration);
        Owned::<Sample>::decoded(&picture, &description, &timing).map(SampleBuffer)
    }

    /// An upright copy.
    ///
    /// # Safety
    /// The pointer is null or a `CVPixelBuffer` that is alive during the call.
    #[allow(unsafe_code)]
    pub unsafe fn turn(&mut self, picture: *const c_void) -> Option<Owned<Pixels>> {
        // SAFETY: The caller vouches for it.
        let picture = unsafe { Owned::<Pixels>::share(picture) }?;
        self.0.turn(&picture)
    }
}
