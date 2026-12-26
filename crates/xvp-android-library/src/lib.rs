//! The library that an app loads: `xvp-android`, and nothing else.
//!
//! The last crate has a say in the machine code of all others. When everything is put
//! together, its level decides whether loops work on several samples at once, also in crates
//! with a higher level. This one is built for speed and has no code of its own, so
//! `xvp-android` can stay small.

use xvp_android as _;
