//! The shipping scene records, text storage and list handles of xp-ui.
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
include!(concat!(env!("WORK"), "/handles.rs"));
