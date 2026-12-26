#![forbid(unsafe_code)]
//! GIF decoding uses a separate package so the pixel loop can be optimized for speed.
pub use xp_gif::*;
