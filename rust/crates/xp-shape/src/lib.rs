#![deny(unsafe_code)]
//! OpenType shaping of the Indic scripts. `service` is what the firmware uses. It is a port of
//! CrossPoint's shaper, whose C++ sources are in `test/shaper_reference`.
//!
//! Results are the same as those of the C++ shaper for every font and text, damaged fonts
//! included (`test/shape_diff` compares the two). A font can never make this crate panic or
//! abort: reads outside a table give zero, lists never grow past what was reserved, and each
//! allocation can fail. `test/shape_diff/no_panic.py` checks the compiled code for that.
#![no_std]

extern crate alloc;

pub mod buffer;
pub mod cache;
pub mod categories;
pub mod digest;
pub mod face;
pub mod heap;
pub mod host;
pub mod list;
pub mod lookup;
pub mod lookup_type;
pub mod memory;
pub mod plan;
pub mod scripts;
pub mod service;
pub mod shaper;
pub mod shared;
pub mod sort;
pub mod table;
pub mod text;
pub mod tokens;
