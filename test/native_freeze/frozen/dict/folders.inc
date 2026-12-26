//! The dictionary folders on the card, in the order of the list. C++ keeps the
//! names while a settings screen or a web request shows them.
use crate::dictionary::registry::{xp_dictionary_registry, Registry};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
};

extern "C" {
    fn xp_settings_folders_new(io: *mut Registry) -> *mut c_void;
    fn xp_settings_folders_sort(folders: *mut c_void) -> usize;
    fn xp_settings_folder(folders: *const c_void, index: usize) -> *const c_char;
    fn xp_settings_folders_delete(folders: *mut c_void);
}

pub(crate) struct Folders {
    raw: *mut c_void,
    count: usize,
}
impl Drop for Folders {
    fn drop(&mut self) {
        unsafe { xp_settings_folders_delete(self.raw) }
    }
}
impl Folders {
    /// Read the card. None when memory is short.
    #[inline(never)]
    pub fn scan() -> Option<Self> {
        unsafe {
            let mut io = MaybeUninit::uninit();
            let raw = xp_settings_folders_new(io.as_mut_ptr());
            if raw.is_null() {
                return None;
            }
            let mut folders = Self { raw, count: 0 };
            xp_dictionary_registry(io.as_ptr(), ptr::null(), 0, true);
            folders.count = xp_settings_folders_sort(raw);
            Some(folders)
        }
    }
    pub fn count(&self) -> usize {
        self.count
    }
    /// An empty name for an index outside the list.
    pub fn name(&self, index: usize) -> &CStr {
        if index >= self.count {
            return c"";
        }
        unsafe { CStr::from_ptr(xp_settings_folder(self.raw, index)) }
    }
}
