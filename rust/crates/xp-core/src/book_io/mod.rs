#![deny(unsafe_code)]
//! Format adapters. Buffers and platform resources remain caller-owned.
pub mod key;
pub mod txt;
pub mod xtc_image;
pub mod xtc_reader;
pub mod zip_read;

pub mod zip_index;

pub mod xtc_cover;
