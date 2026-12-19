//! XP_PLUGIN_PHYSICAL (include/xp_plugin_physical.h): named native storage
//! and radio leaves for the plugin owners. No Rust targets.
use crate::{
    app::epub::events::{Append, Codec},
    hal::storage::ReadServices,
    library::builder::LibraryIo,
    plugin::{drain::catalog::device::Transport, Span, Subscriber},
};
use core::ffi::{c_char, c_void};

/// XpPluginRequestStorage.
pub(in crate::app) const REQUEST_WORDS: usize = 188;
#[repr(C, align(8))]
pub(in crate::app) struct RequestStorage(pub [usize; REQUEST_WORDS]);
/// XpPluginReadmeStorage.
#[repr(C, align(8))]
pub(in crate::app) struct ReadmeStorage(pub [usize; 40]);
#[repr(C)]
pub(in crate::app) struct Header {
    pub key: Span,
    pub value: Span,
}

#[repr(C)]
pub(in crate::app) struct Physical {
    pub exists: unsafe extern "C" fn(*const c_char) -> bool,
    pub mkdir: unsafe extern "C" fn(*const c_char) -> bool,
    pub remove: unsafe extern "C" fn(*const c_char) -> bool,
    pub rmdir: unsafe extern "C" fn(*const c_char) -> bool,
    pub write: unsafe extern "C" fn(*const c_char, *const u8, usize) -> bool,
    pub replace: unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    pub radio_off: unsafe extern "C" fn(),
    pub open: unsafe extern "C" fn(*const c_char, bool) -> *mut c_void,
    pub is_directory: unsafe extern "C" fn(*mut c_void) -> bool,
    pub size: unsafe extern "C" fn(*mut c_void) -> usize,
    pub read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i32,
    pub next: unsafe extern "C" fn(*mut c_void, *mut c_char, usize, *mut bool) -> bool,
    pub close: unsafe extern "C" fn(*mut c_void),
    pub remove_dir: unsafe extern "C" fn(*const c_char) -> bool,
    pub plugins_enabled: unsafe extern "C" fn() -> bool,
    pub hub_hidden: unsafe extern "C" fn() -> bool,
    pub hub_prompt: unsafe extern "C" fn() -> *mut u8,
    pub md5: unsafe extern "C" fn(*const u8, usize, *mut c_char),
    pub library: unsafe extern "C" fn(*mut c_void, *mut *mut u8) -> *const LibraryIo,
    pub event_codec: Codec,
    pub event_append: Append,
    pub subscribers: unsafe extern "C" fn() -> *const Subscriber,
    pub session: unsafe extern "C" fn(bool) -> *mut c_void,
    pub close_session: unsafe extern "C" fn(*mut c_void),
    pub request: unsafe extern "C" fn(
        *mut RequestStorage,
        *mut c_void,
        Span,
        Span,
        Span,
        *const Header,
        usize,
        usize,
        *const c_char,
        *mut Transport,
    ) -> bool,
    pub release: unsafe extern "C" fn(*mut RequestStorage),
    pub readme:
        unsafe extern "C" fn(*mut ReadmeStorage, *const c_char, Span) -> *const ReadServices,
    pub readme_done: unsafe extern "C" fn(*mut ReadmeStorage, u32) -> *mut c_void,
    pub release_readme: unsafe extern "C" fn(*mut ReadmeStorage),
    pub family: *const c_char,
    pub version: *const c_char,
    pub capabilities: *const c_char,
    pub api: i32,
}
// The table holds only constant pointers to static strings.
unsafe impl Sync for Physical {}

unsafe extern "C" {
    #[link_name = "XP_PLUGIN_PHYSICAL"]
    pub(in crate::app) static PHYSICAL: Physical;
}

/// A NUL-terminated path built from parts on the stack. A path that does not
/// fit is empty, and every operation on it fails.
pub(in crate::app) struct Path {
    bytes: [u8; 128],
    len: usize,
}

impl Path {
    pub(in crate::app) fn new(parts: &[&[u8]]) -> Self {
        let mut path = Self {
            bytes: [0; 128],
            len: 0,
        };
        let total: usize = parts.iter().map(|p| p.len()).sum();
        if total >= path.bytes.len() || parts.iter().any(|p| p.contains(&0)) {
            return path;
        }
        for part in parts {
            path.bytes[path.len..path.len + part.len()].copy_from_slice(part);
            path.len += part.len();
        }
        path
    }
    pub(in crate::app) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
    fn c(&self) -> *const c_char {
        self.bytes.as_ptr().cast()
    }
    pub(in crate::app) fn exists(&self) -> bool {
        self.len != 0 && unsafe { (PHYSICAL.exists)(self.c()) }
    }
    pub(in crate::app) fn mkdir(&self) -> bool {
        self.len != 0 && unsafe { (PHYSICAL.mkdir)(self.c()) }
    }
    pub(in crate::app) fn remove(&self) -> bool {
        self.len != 0 && unsafe { (PHYSICAL.remove)(self.c()) }
    }
    pub(in crate::app) fn rmdir(&self) -> bool {
        self.len != 0 && unsafe { (PHYSICAL.rmdir)(self.c()) }
    }
    pub(in crate::app) fn write(&self, data: &[u8]) -> bool {
        self.len != 0 && unsafe { (PHYSICAL.write)(self.c(), data.as_ptr(), data.len()) }
    }
    /// Storage.replaceFile(self, to).
    pub(in crate::app) fn replace(&self, to: &Path) -> bool {
        self.len != 0 && to.len != 0 && unsafe { (PHYSICAL.replace)(self.c(), to.c()) }
    }
}
