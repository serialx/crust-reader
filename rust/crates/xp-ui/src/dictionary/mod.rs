#![deny(unsafe_code)]
//! Dictionary and clipping screen models over borrowed page/font resources.
mod asserts;
pub mod definition;
pub mod ffi;
pub mod paint;
pub mod plain;
pub mod popup;
pub mod selection;
#[cfg(test)]
mod tests;
pub mod view;
