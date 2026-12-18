//! Both implementations use the same scripted HAL and the real APP_STATE.
//! Handles are unique C++ loans. No path or byte slice survives a call.
use crate::settings;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::NonNull;
#[path = "../../../rust/crates/xp-ui/src/boot/sleep_files.rs"]
mod selection;
use selection::{Cycle, File, Files, Kind};

type Raw = *mut c_void;
extern "C" {
    fn image_open(path: *const c_char) -> Raw;
    fn image_next(dir: Raw) -> Raw;
    fn image_close(file: Raw);
    fn image_directory(file: Raw) -> bool;
    fn image_name(file: Raw, name: *mut u8, len: usize);
    fn image_bitmap(file: Raw) -> bool;
    fn image_seek(file: Raw) -> bool;
    fn image_read(file: Raw, bytes: *mut u8, len: usize) -> usize;
    fn image_scratch(len: usize) -> bool;
    fn image_draw(path: *const c_char) -> bool;
    fn image_delay(ms: u32);
    fn image_random(upper: u32) -> u32;
    fn image_cycle(overlay: bool, out: *mut Cycle);
    fn image_publish(overlay: bool, cycle: Cycle);
}

struct Handle(NonNull<c_void>);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { image_close(self.0.as_ptr()) }
    }
}
impl File for Handle {
    fn is_directory(&self) -> bool {
        unsafe { image_directory(self.0.as_ptr()) }
    }
    fn next(&mut self) -> Option<Self> {
        NonNull::new(unsafe { image_next(self.0.as_ptr()) }).map(Self)
    }
    fn get_name(&self, name: &mut [u8]) {
        unsafe { image_name(self.0.as_ptr(), name.as_mut_ptr(), name.len()) }
    }
    fn parse_bitmap(&mut self) -> bool {
        unsafe { image_bitmap(self.0.as_ptr()) }
    }
    fn seek_start(&mut self) -> bool {
        unsafe { image_seek(self.0.as_ptr()) }
    }
    fn read(&mut self, bytes: &mut [u8]) -> usize {
        unsafe { image_read(self.0.as_ptr(), bytes.as_mut_ptr(), bytes.len()) }
    }
}

struct Fixture;
impl Files for Fixture {
    type File = Handle;
    fn open(&self, path: &CStr) -> Option<Handle> {
        NonNull::new(unsafe { image_open(path.as_ptr()) }).map(Handle)
    }
    fn scratch(&self, bytes: usize) -> Option<Vec<u8>> {
        unsafe { image_scratch(bytes) }.then(|| vec![0; bytes])
    }
    fn random(&self, upper: u32) -> u32 {
        unsafe { image_random(upper) }
    }
    fn cycle(&self, kind: Kind) -> Cycle {
        let mut cycle = Cycle { count: 0, state: 0 };
        unsafe { image_cycle(kind == Kind::Overlay, &mut cycle) };
        cycle
    }
    fn save(&self, kind: Kind, cycle: Cycle) {
        unsafe { image_publish(kind == Kind::Overlay, cycle) }
        settings::save::save_sleep_state();
    }
    fn delay_ms(&self, ms: u32) {
        unsafe { image_delay(ms) }
    }
}

#[no_mangle]
pub extern "C" fn test_select_image(overlay: bool) -> bool {
    let kind = if overlay {
        Kind::Overlay
    } else {
        Kind::Standard
    };
    selection::paint(&Fixture, kind, |path| unsafe { image_draw(path.as_ptr()) })
}

#[no_mangle]
pub extern "C" fn test_cycle_next(cycle: &mut Cycle, total: u16) -> u16 {
    cycle.next(core::num::NonZeroU16::new(total).unwrap(), &mut |upper| {
        Fixture.random(upper)
    })
}

/// Safety: the native validator loans its 29-byte stack header for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_png_sleep_header(bytes: *const u8, len: usize) -> bool {
    xp_core::png::sleep_header(core::slice::from_raw_parts(bytes, len))
}
