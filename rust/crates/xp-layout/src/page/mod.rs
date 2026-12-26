#![deny(unsafe_code)]
pub(crate) use xp_core::page::*;

pub mod builder;
#[cfg(test)]
mod tests;

#[cfg(test)]
use xp_core::section::{self, Kind};
