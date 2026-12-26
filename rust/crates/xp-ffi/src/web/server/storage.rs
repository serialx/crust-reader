//! Pinned HAL file slots. Only the upload slots span callbacks. The other
//! three are destroyed and reinitialized at the end of each operation.
use super::*;
use crate::font_sd::{
    xp_native_sd_file_read, xp_native_sd_handle_destroy, xp_native_sd_handle_init,
};
use core::mem::MaybeUninit;
use xp_core::sdfont::io::Slot;

unsafe extern "C" {
    pub(super) fn xp_web_sd_exists(path: *const c_char) -> bool;
    fn xp_web_sd_directory(path: *const c_char) -> bool;
    fn xp_web_sd_mkdir(path: *const c_char) -> bool;
    fn xp_web_sd_rmdir(path: *const c_char) -> bool;
    fn xp_web_sd_remove(path: *const c_char) -> bool;
    fn xp_web_sd_replace(temp: *const c_char, path: *const c_char) -> bool;
    fn xp_web_sd_ensure(path: *const c_char);
    fn xp_web_sd_open(slot: *mut Slot, path: *const c_char) -> bool;
    fn xp_web_sd_read_open(slot: *mut Slot, path: *const c_char) -> bool;
    fn xp_web_sd_create(slot: *mut Slot, path: *const c_char, tag: *const c_char) -> bool;
    fn xp_web_sd_exclusive(slot: *mut Slot, path: *const c_char) -> bool;
    fn xp_web_sd_append(slot: *mut Slot, path: *const c_char) -> bool;
    fn xp_web_sd_opened(slot: *mut Slot) -> bool;
    fn xp_web_sd_is_dir(slot: *mut Slot) -> bool;
    fn xp_web_sd_size(slot: *mut Slot) -> usize;
    fn xp_web_sd_next(slot: *mut Slot, entry: *mut Slot) -> bool;
    fn xp_web_sd_name(slot: *mut Slot, name: *mut c_char, cap: usize) -> usize;
    fn xp_web_sd_write(slot: *mut Slot, data: *const u8, size: usize) -> usize;
    fn xp_web_sd_available(slot: *mut Slot) -> usize;
    fn xp_web_sd_flush(slot: *mut Slot);
    fn xp_web_sd_close(slot: *mut Slot) -> bool;
    #[cfg(feature = "web-session-test")]
    fn xp_web_clear_cache(path: *const c_char, cache: *const c_char, deleted: bool);
    #[cfg(feature = "web-session-test")]
    fn xp_web_sleep_image_changed(path: *const c_char);

}

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Use {
    General = 0,
    Upload = 3,
    Font,
    Plugin,
    Ws,
    Dav,
}
pub(super) struct Files(Vec<MaybeUninit<Slot>>);
impl Files {
    pub(super) fn new() -> Result<Self> {
        let count = Use::Dav as usize + 1;
        let mut slots = Vec::new();
        slots.try_reserve_exact(count).map_err(|_| ())?;
        slots.resize_with(count, MaybeUninit::<Slot>::uninit);
        for slot in &mut slots {
            // The vector will never resize after initial construction.
            unsafe { xp_native_sd_handle_init(slot.as_mut_ptr()) }
        }
        Ok(Self(slots))
    }
    pub(super) fn at(&mut self, index: usize) -> *mut Slot {
        self.0[index].as_mut_ptr()
    }
    pub(super) fn opened(&mut self, which: Use) -> bool {
        unsafe { xp_web_sd_opened(self.at(which as usize)) }
    }
    pub(super) fn reset(&mut self) {
        for slot in &mut self.0[..3] {
            unsafe {
                xp_native_sd_handle_destroy(slot.as_mut_ptr());
                xp_native_sd_handle_init(slot.as_mut_ptr());
            }
        }
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        for slot in &mut self.0 {
            unsafe { xp_native_sd_handle_destroy(slot.as_mut_ptr()) }
        }
    }
}

fn sleep_image_changed(path: &CStr) {
    #[cfg(feature = "web-session-test")]
    // SAFETY: The scripted host borrows the path only while recording the event.
    unsafe {
        xp_web_sleep_image_changed(path.as_ptr())
    }
    #[cfg(not(feature = "web-session-test"))]
    crate::library::cache::sleep_image_changed(path.to_bytes());
}

pub(super) unsafe fn book(
    c: &mut Context,
    op: u32,
    path: *const c_char,
    target: *const c_char,
) -> bool {
    // The cache name must be resolved while the book is still present.
    match op {
        0 | 1 => {
            let bytes = CStr::from_ptr(path).to_bytes();
            let Some(cache) = crate::app::web_services::cache(bytes) else {
                c.app.http_oom = true;
                return false;
            };
            if op == 1 {
                if !xp_web_sd_remove(path) {
                    return false;
                }
                sleep_image_changed(CStr::from_ptr(path));
            }
            if !cache.is_empty() {
                #[cfg(feature = "web-session-test")]
                xp_web_clear_cache(path, cache.wire().data.cast(), op == 1);
                #[cfg(not(feature = "web-session-test"))]
                crate::library::cache::clear(
                    CStr::from_ptr(path),
                    CStr::from_ptr(cache.wire().data.cast()),
                    op == 1,
                );
            }
            if op == 1 {
                return crate::app::web_services::delete_web_clippings(bytes);
            }
        }
        2 => sleep_image_changed(CStr::from_ptr(target)),
        3 => {
            sleep_image_changed(CStr::from_ptr(path));
            if crate::library::builder::book(CStr::from_ptr(path).to_bytes()) {
                crate::app::web_services::mark_web_library_dirty();
            }
        }
        _ => return false,
    }
    true
}

impl Context<'_> {
    // Same synchronous loans as Request::io. Never borrow a file over a
    // network write. Only the SDK's serialized DAV copy owns that lock.
    pub(super) unsafe fn file(
        &mut self,
        op: Io,
        index: usize,
        path: *const c_char,
        data: *mut u8,
        len: usize,
    ) -> usize {
        let which = if index == 0 {
            self.usage as usize
        } else {
            index
        };
        let files = &mut self.app.files;
        let f = files.at(which);
        match op {
            Io::Exists => xp_web_sd_exists(path) as usize,
            Io::IsDirectoryPath => xp_web_sd_directory(path) as usize,
            Io::Open => xp_web_sd_open(f, path) as usize,
            Io::OpenRead => xp_web_sd_read_open(f, path) as usize,
            Io::Close => xp_web_sd_close(f) as usize,
            Io::IsOpen => xp_web_sd_opened(f) as usize,
            Io::IsDir => xp_web_sd_is_dir(f) as usize,
            Io::Size => xp_web_sd_size(f),
            Io::Next => xp_web_sd_next(f, files.at(2)) as usize,
            Io::Name => xp_web_sd_name(f, data.cast(), len),
            Io::Read => xp_native_sd_file_read(f, data, len) as usize,
            Io::Write => xp_web_sd_write(f, data, len),
            Io::Mkdir => xp_web_sd_mkdir(path) as usize,
            Io::Remove => xp_web_sd_remove(path) as usize,
            Io::Rmdir => xp_web_sd_rmdir(path) as usize,
            Io::ClientWrite => {
                if self.content(Span { data, len }).is_ok() {
                    len
                } else {
                    0
                }
            }
            Io::ClientClear => 0,
            Io::Create if self.usage == Use::Upload => xp_web_sd_exclusive(f, path) as usize,
            Io::Create | Io::CreatePlugin => {
                let tag = match self.usage {
                    Use::Plugin => c"PLG",
                    Use::Ws => c"WS",
                    Use::Dav => c"DAV",
                    _ => c"WEB",
                };
                xp_web_sd_create(f, path, tag.as_ptr()) as usize
            }
            Io::Available => xp_web_sd_available(f),
            Io::EnsureDir => {
                xp_web_sd_ensure(path);
                0
            }
            Io::Replace => xp_web_sd_replace(path, data.cast()) as usize,
            Io::OpenAppend => xp_web_sd_append(f, path) as usize,
            Io::Flush => {
                xp_web_sd_flush(f);
                0
            }
        }
    }
}

pub(super) unsafe fn create_dav(slot: *mut Slot, path: *const c_char) -> bool {
    xp_web_sd_create(slot, path, c"DAV".as_ptr())
}
impl Files {
    pub(super) fn ws_open(&self) -> bool {
        unsafe { xp_web_sd_opened(self.0[Use::Ws as usize].as_ptr().cast_mut()) }
    }
}
