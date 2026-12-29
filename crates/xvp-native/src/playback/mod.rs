//! Plays a source on any native platform.
//!
//! The platform does what only it can: it downloads, decodes, draws and keeps the
//! clock. Everything that takes a decision is here, without input, output or
//! threads, so that a test can play a film in no time. Only a [`Reader`] of somebody else
//! has a thread, because it waits for its bytes.
//!
//! Tell the player what happened, with the time and the position of the clock. Then
//! carry out its orders until there are none, and come back at its deadline.

mod broadcast;
mod captions;
mod choices;
mod cues;
mod downloads;
mod earlier;
mod film;
mod foreign;
mod interface;
mod parts;
mod player;
mod readers;
mod shelf;
mod source;
mod steps;
mod stream;
mod unpack;

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
pub(crate) mod tests;

pub use film::names::mime;
pub use foreign::{Bytes, Contents, Reader, Sample};
pub use interface::*;
pub use player::{Player, separate_pictures};
pub use readers::Readers;

/// Where an output is in a pair of them.
const fn index(lane: Lane) -> usize {
    match lane {
        Lane::Picture => 0,
        Lane::Sound => 1,
    }
}
