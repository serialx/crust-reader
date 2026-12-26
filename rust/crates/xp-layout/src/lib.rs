#![deny(unsafe_code)]
#![feature(optimize_attribute)]
#![no_std]

use xp_core::{bidi, css, section, text, textm, utf8, xml};

pub mod chapter;
pub mod hyphen;
pub mod page;
pub mod para;
