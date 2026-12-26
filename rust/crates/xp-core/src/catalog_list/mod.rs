#![forbid(unsafe_code)]
//! Manifest-selected plugin rows. The physical reader supplies one chunk at a
//! time. The sink owns each finished row, even if a later chunk is malformed.
extern crate alloc;
use crate::opds::{assign, Error};
use alloc::vec::Vec;

pub mod json;
pub mod xml;

pub const CAPTURE_BUDGET: usize = 64 * 1024;

fn charge(remaining: &mut usize, bytes: usize) -> Result<(), Error> {
    *remaining = remaining.checked_sub(bytes).ok_or(Error::Invalid)?;
    Ok(())
}
