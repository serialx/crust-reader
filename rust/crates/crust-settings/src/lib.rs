#![no_std]
#![forbid(unsafe_code)]

//! Settings owns no lock. The firmware supplies one shared view after startup.
//! The safe interface protects Settings code only. Native ordinary accesses
//! and unported Rust clients can still race these accesses. A single chip
//! load or store does not make such mixed accesses safe.
//!
//! A name is copied one byte at a time, not as one transaction. In particular,
//! section/edits.rs:47–49 can overlap section/rows.rs:140–148,258–265
//! (f1c049588). One queued paint can show the wrong dictionary selection.

pub mod buttons;
pub mod clock;
pub mod ids;
pub mod menu;
pub mod screen;
pub mod section;
pub mod state;
pub mod store;
pub mod text;
pub use store::live::Settings;
