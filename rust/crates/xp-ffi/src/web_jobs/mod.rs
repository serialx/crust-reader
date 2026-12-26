#![deny(unsafe_code)]
//! Application transfer policy over synchronous platform leaves. No Rust allocation.
pub(crate) mod board;
pub(crate) mod dav;
pub(crate) mod flash;
pub(crate) mod lcp;
pub(crate) mod paths;
pub(crate) mod request;
