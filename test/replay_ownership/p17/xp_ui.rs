//! The shipping scene records and text storage of xp-ui.
#![allow(dead_code)]
pub mod scene;
#[path = "."]
pub mod network {
    #[path = "resources.rs"]
    pub mod wifi_resources;
}
pub mod xtc {
    pub const TITLE: u32 = 0x8000_0001;
    pub const FOOTER: u32 = 0x8000_0010;
}
