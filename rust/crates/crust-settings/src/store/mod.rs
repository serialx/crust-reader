#![forbid(unsafe_code)]
//! Settings shared by the device, the web editor and the saved document.
/// Keys have permanent storage. A trailing zero lets the firmware pass
/// the original bytes to the document reader, which caches key addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(&'static str);

impl Key {
    pub fn name(self) -> &'static str {
        self.0.strip_suffix('\0').expect("terminated key")
    }
    pub fn terminated(self) -> &'static [u8] {
        self.0.as_bytes()
    }
}
macro_rules! key {
    ($name:literal) => {
        super::Key(concat!($name, "\0"))
    };
}

pub mod codec;
pub mod files;
pub mod font;
pub mod labels;
pub mod live;
pub mod radio;
pub mod schema;
pub mod values;
