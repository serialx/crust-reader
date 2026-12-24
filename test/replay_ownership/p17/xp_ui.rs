//! The shipping scene records and text storage of xp-ui.
#![allow(dead_code)]
pub mod scene {
    include!(concat!(env!("WORK"), "/scene.rs"));
}
pub mod network {
    #[path = "."]
    pub mod wifi_resources {
        include!(concat!(env!("WORK"), "/resources.rs"));
    }
}
pub mod xtc {
    pub const TITLE: u32 = 0x8000_0001;
    pub const FOOTER: u32 = 0x8000_0010;
}
