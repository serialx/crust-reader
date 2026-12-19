//! XP_PLUGIN_PHYSICAL (include/xp_plugin_physical.h): named native storage
//! and radio leaves for the plugin owners. No Rust targets.
use core::ffi::c_char;

#[repr(C)]
pub(in crate::app) struct Physical {
    pub exists: unsafe extern "C" fn(*const c_char) -> bool,
    pub mkdir: unsafe extern "C" fn(*const c_char) -> bool,
    pub remove: unsafe extern "C" fn(*const c_char) -> bool,
    pub rmdir: unsafe extern "C" fn(*const c_char) -> bool,
    pub write: unsafe extern "C" fn(*const c_char, *const u8, usize) -> bool,
    pub replace: unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    pub radio_off: unsafe extern "C" fn(),
}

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
