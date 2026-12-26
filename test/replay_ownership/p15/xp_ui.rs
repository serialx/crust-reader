//! The shipping scene records, text storage and list handles of xp-ui.
#![allow(dead_code)]
pub mod scene;
#[path = "."]
pub mod network {
    #[path = "resources.rs"]
    pub mod wifi_resources;
}
include!("handles.rs");
