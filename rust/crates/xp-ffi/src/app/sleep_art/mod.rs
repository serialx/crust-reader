//! Synchronous sleep artwork. Preparation may read the card. The installed
//! source only borrows resident bytes and the current physical band.
extern crate alloc;

pub(crate) mod bmp;
mod custom;
mod frame;
mod present;

pub use bmp::{alpha, Bitmap, Header, Input};
pub use custom::{custom, Source, Wallpaper};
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

// Allocation is injectable so the host can refuse individual row windows.
pub trait Scratch {
    fn admit(&mut self, len: usize) -> Paint;
}

fn zeroed(scratch: &mut impl Scratch, len: usize) -> Paint<Vec<u8>> {
    scratch.admit(len)?;
    let mut data = Vec::new();
    data.try_reserve_exact(len).map_err(|_| Refused)?;
    data.resize(len, 0);
    Ok(data)
}

mod cache;
pub use cache::Paths;
mod artwork;
#[path = "../../../../xp-ui/src/boot/sleep_files.rs"]
pub mod files;
pub use artwork::*;
