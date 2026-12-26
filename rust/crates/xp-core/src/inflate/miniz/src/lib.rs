#![deny(unsafe_code)]
#![feature(optimize_attribute)]
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
pub mod inflate;
mod shared;
pub use shared::update_adler32;
