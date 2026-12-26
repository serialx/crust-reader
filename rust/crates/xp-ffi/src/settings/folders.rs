//! The dictionary folders on the card, in the order of the list. C++ keeps the
//! names while a settings screen or a web request shows them.
use crate::dictionary::registry::Registry;
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr::NonNull,
};

#[path = "folder_order.rs"]
mod order;

extern "C" {
    fn xp_settings_folders_new(io: *mut Registry) -> *mut c_void;
    fn xp_settings_folders_count(folders: *const c_void) -> usize;
    fn xp_settings_folders_swap(folders: *mut c_void, i: usize, j: usize);
    fn xp_settings_folder(folders: *const c_void, index: usize) -> *const c_char;
    fn xp_settings_folders_delete(folders: *mut c_void);
}

pub(crate) struct Folders {
    raw: *mut c_void,
    count: usize,
}
impl Drop for Folders {
    fn drop(&mut self) {
        // SAFETY: scan transfers its one live allocation to this owner.
        unsafe { xp_settings_folders_delete(self.raw) }
    }
}
impl Folders {
    /// Read the card. None when memory is short.
    #[inline(never)]
    pub fn scan() -> Option<Self> {
        let mut io = MaybeUninit::uninit();
        // SAFETY: a successful allocation initializes the descriptor and
        // keeps both slots and all emitted rows alive until Drop. No names
        // escape while sort exchanges entire rows within the reported count.
        let (folders, swap) = unsafe {
            let raw = NonNull::new(xp_settings_folders_new(io.as_mut_ptr()))?.as_ptr();
            io.assume_init_ref().discover();
            let count = xp_settings_folders_count(raw);
            (Self { raw, count }, move |i, j| {
                xp_settings_folders_swap(raw, i, j)
            })
        };
        let folded = |i| {
            folders
                .name(i)
                .to_bytes()
                .iter()
                .map(u8::to_ascii_lowercase)
        };
        order::sort(folders.count, |i, j| folded(i).cmp(folded(j)).is_lt(), swap)?;
        Some(folders)
    }
    pub fn count(&self) -> usize {
        self.count
    }
    /// An empty name for an index outside the list.
    pub fn name(&self, index: usize) -> &CStr {
        if index >= self.count {
            return c"";
        }
        // SAFETY: after sorting, each checked name is stable until Drop.
        unsafe { CStr::from_ptr(xp_settings_folder(self.raw, index)) }
    }
}
