#![deny(unsafe_code)]
//! Synchronous sleep artwork. Preparation may read the card. The installed
//! source only borrows resident bytes and the current physical band.
extern crate alloc;

pub(crate) mod bmp;
mod custom;
mod frame;
mod present;

pub use bmp::{alpha, Bitmap, Header, Input};
pub use custom::{custom, Source, Wallpaper};
#[cfg(feature = "display-uc8253")]
pub use frame::Destination;
pub use frame::{Frame, Png};
pub use present::*;

use alloc::vec::Vec;
use xp_ui::boot::{placement, Placement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    None,
    Mono,
    Inverted,
}

#[derive(Clone, Copy)]
pub struct Screen {
    pub width: i32,
    pub height: i32,
    pub crop: bool,
    pub filter: Filter,
}

impl Screen {
    pub fn original(self, supported: bool) -> bool {
        supported && self.filter == Filter::None
    }

    fn place(self, w: i32, h: i32) -> Placement {
        placement(w, h, self.width, self.height, self.crop)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Refused;
pub type Paint<T = ()> = Result<T, Refused>;

/// Why a picture was left out. xp_native_sleep_left_out has the same order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// There is no such file. This alone is not worth a message.
    #[default]
    Missing,
    /// The file is damaged or has an unsupported format.
    Unreadable,
    Memory,
    /// The page behind the picture cannot be drawn again.
    Page,
    /// The panel, its polarity or its band source did not accept the picture.
    Panel,
    CacheWrite,
    CacheRead,
    CachedOnly,
}

// Allocation is injectable so the host can refuse individual row windows.
pub trait Scratch {
    fn admit(&mut self, len: usize) -> Paint;
    /// The last reason before a failure is the one that counts.
    fn because(&mut self, _: Reason) {}
    /// The picture at this path is not shown. No path: there was none to try.
    fn left_out(&mut self, _: Option<&core::ffi::CStr>) {}
}

fn zeroed(scratch: &mut impl Scratch, len: usize) -> Paint<Vec<u8>> {
    let mut data = Vec::new();
    if scratch.admit(len).is_err() || data.try_reserve_exact(len).is_err() {
        scratch.because(Reason::Memory);
        return Err(Refused);
    }
    data.resize(len, 0);
    Ok(data)
}

mod cache;
pub use cache::Paths;
mod artwork;
#[path = "../../../../xp-ui/src/boot/sleep_files.rs"]
pub mod files;
pub use artwork::*;
