//! XVP's own decoders in WebAssembly.
//!
//! They have a module of their own, which a page loads when its browser cannot play
//! the sound or the pictures of a file.

mod pictures;
mod sound;

pub use pictures::{Outcome, PictureDecoder};
pub use sound::SoundDecoder;
