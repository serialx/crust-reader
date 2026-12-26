#![deny(unsafe_code)]
#![feature(optimize_attribute)]
#![no_std]

//! Bounded scenes. Owners lend storage; a failed build never becomes paintable.
pub mod app;
pub mod battery;
pub mod caption;
pub mod draw;
pub mod scene;
pub mod theme;

#[cfg(test)]
mod tests;

pub mod model;

pub mod ffi;

pub mod list;

pub mod xtc;

pub mod dictionary;
pub mod header;
pub mod home;
pub mod keyboard;
pub mod keyboard_view;
pub mod reader_chrome;
pub mod reader_chrome_ffi;
pub mod side;
pub mod utility;

pub mod settings;
pub mod text_settings;

pub mod boot;

pub mod catalog;

pub mod koreader;
pub mod updates;

pub mod network;

pub mod reader;

pub mod runtime;
pub mod runtime_ffi;
