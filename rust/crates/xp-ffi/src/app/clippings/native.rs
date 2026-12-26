use super::{
    abi,
    clippings::io::{File, Io, Mode},
    epub::abi::XpEpubLeaves,
    resources::Text,
};
use core::{ffi::c_void, ptr::NonNull};

#[repr(C)]
pub struct Physical {
    pub open: unsafe extern "C" fn(abi::Text, u32) -> *mut c_void,
    pub seek_relative: unsafe extern "C" fn(*mut c_void, u32) -> u8,
    pub available: unsafe extern "C" fn(*mut c_void) -> i32,
    pub truncate: unsafe extern "C" fn(*mut c_void, u32) -> u8,
    pub is_directory: unsafe extern "C" fn(*mut c_void) -> u8,
    pub next: unsafe extern "C" fn(*mut c_void, *mut u8) -> *mut c_void,
    pub name: unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> u32,
    pub epoch_seconds: unsafe extern "C" fn() -> i64,
    pub random: unsafe extern "C" fn(*mut u8, u32),
    pub identity: unsafe extern "C" fn(*mut c_void, *mut u32) -> u64,
}
const _: () = assert!(core::mem::size_of::<Physical>() == 10 * core::mem::size_of::<usize>());

#[derive(Clone, Copy)]
pub struct Native {
    pub leaves: &'static XpEpubLeaves,
    pub resources: &'static abi::Resources,
    pub physical: &'static Physical,
}

// The file never needs the session resources used to resolve its path.
pub struct Handle {
    raw: Option<NonNull<c_void>>,
    leaves: &'static XpEpubLeaves,
    physical: &'static Physical,
}
impl Handle {
    fn pointer(&self) -> *mut c_void {
        self.raw.expect("open clipping file").as_ptr()
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.close();
    }
}
impl File for Handle {
    fn read(&mut self, bytes: &mut [u8]) -> i32 {
        // SAFETY: The open file borrows the writable slice for this read.
        unsafe { (self.leaves.file_read)(self.pointer(), bytes.as_mut_ptr(), bytes.len() as u32) }
    }
    fn write(&mut self, bytes: &[u8]) -> usize {
        // SAFETY: The open file borrows the initialized bytes until write returns.
        unsafe {
            (self.leaves.file_write)(self.pointer(), bytes.as_ptr(), bytes.len() as u32) as usize
        }
    }
    fn seek(&mut self, offset: u32) -> bool {
        // SAFETY: The handle owns a live HalFile until close.
        unsafe { (self.leaves.file_seek)(self.pointer(), offset) != 0 }
    }
    fn seek_relative(&mut self, offset: u32) -> bool {
        // SAFETY: The handle owns a live HalFile until close.
        unsafe { (self.physical.seek_relative)(self.pointer(), offset) != 0 }
    }
    fn position(&self) -> u32 {
        // SAFETY: The handle owns a live HalFile until close.
        unsafe { (self.leaves.file_position)(self.pointer()) }
    }
    fn available(&self) -> i32 {
        // SAFETY: The handle owns a live HalFile until close.
        unsafe { (self.physical.available)(self.pointer()) }
    }
    fn size(&self) -> u32 {
        // SAFETY: The handle owns a live HalFile until close.
        unsafe { (self.leaves.file_size)(self.pointer()) }
    }
    fn truncate(&mut self, size: u32) -> bool {
        // SAFETY: This mutable borrow excludes other operations on the file.
        unsafe { (self.physical.truncate)(self.pointer(), size) != 0 }
    }
    fn flush(&mut self) {
        // SAFETY: This mutable borrow excludes other operations on the file.
        unsafe { (self.leaves.file_flush)(self.pointer()) };
    }
    fn close(&mut self) {
        if let Some(raw) = self.raw.take() {
            // SAFETY: Taking the pointer transfers the only close and delete to C++.
            unsafe { (self.leaves.file_close)(raw.as_ptr()) };
        }
    }
    fn identity(&self) -> (u64, u32) {
        let mut time = 0;
        // SAFETY: The live file writes only to the local timestamp.
        let size = unsafe { (self.physical.identity)(self.pointer(), &mut time) };
        (size, time)
    }
    fn is_directory(&self) -> bool {
        // SAFETY: The handle owns a live HalFile until close.
        unsafe { (self.physical.is_directory)(self.pointer()) != 0 }
    }
    fn next(&mut self) -> Result<Option<Self>, super::clippings::io::DirectoryError> {
        let mut failed = 0;
        // SAFETY: The directory is borrowed and any returned file is independently owned.
        let raw = unsafe { (self.physical.next)(self.pointer(), &mut failed) };
        if failed != 0 {
            return Err(super::clippings::io::DirectoryError);
        }
        Ok(NonNull::new(raw).map(|raw| Self {
            raw: Some(raw),
            leaves: self.leaves,
            physical: self.physical,
        }))
    }
    fn name(&self, out: &mut [u8]) -> usize {
        // SAFETY: The writable slice spans the advertised capacity.
        unsafe { (self.physical.name)(self.pointer(), out.as_mut_ptr(), out.len() as u32) as usize }
    }
}
impl Io for Native {
    type File = Handle;
    fn open(&self, path: &[u8], mode: Mode) -> Option<Handle> {
        let path = Text::copy(path).ok()?;
        let mode = match mode {
            Mode::Read => 0,
            Mode::Rewrite => 1,
            Mode::Append => 2,
            Mode::ReadWrite => 3,
        };
        let raw = NonNull::new(unsafe { (self.physical.open)(path.wire(), mode) })?;
        Some(Handle {
            raw: Some(raw),
            leaves: self.leaves,
            physical: self.physical,
        })
    }
    fn open_read(&self, path: &[u8]) -> Option<Handle> {
        let path = Text::copy(path).ok()?;
        let raw = NonNull::new(unsafe {
            (self.leaves.file_open_read)(path.wire(), abi::Text::from_terminated(b"CLIP\0"))
        })?;
        Some(Handle {
            raw: Some(raw),
            leaves: self.leaves,
            physical: self.physical,
        })
    }
    fn exists(&self, path: &[u8]) -> bool {
        // Allocation failure must never make an occupied destination look absent.
        self.checked_exists(path).unwrap_or(true)
    }
    fn checked_exists(&self, path: &[u8]) -> Result<bool, ()> {
        let path = Text::copy(path).map_err(|_| ())?;
        Ok(unsafe { (self.resources.path_exists)(path.wire()) != 0 })
    }
    fn remove_tree(&self, path: &[u8]) -> bool {
        Text::copy(path)
            .is_ok_and(|path| unsafe { (self.leaves.path_remove_tree)(path.wire()) != 0 })
    }
    fn mkdir(&self, path: &[u8]) {
        if let Ok(path) = Text::copy(path) {
            unsafe { (self.leaves.path_mkdir)(path.wire()) };
        }
    }
    fn remove(&self, path: &[u8]) -> bool {
        Text::copy(path).is_ok_and(|path| unsafe { (self.leaves.path_remove)(path.wire()) != 0 })
    }
    fn rename(&self, from: &[u8], to: &[u8]) -> bool {
        let (Ok(from), Ok(to)) = (Text::copy(from), Text::copy(to)) else {
            return false;
        };
        unsafe { (self.leaves.path_rename)(from.wire(), to.wire()) != 0 }
    }
    fn rename_prepared(&self, from: &[u8], to: &[u8]) -> bool {
        unsafe {
            (self.leaves.path_rename)(
                abi::Text::from_terminated(from),
                abi::Text::from_terminated(to),
            ) != 0
        }
    }
    fn moved(&self, from: &[u8], to: &[u8], old: &[u8], new: &[u8]) {
        super::epub::read_folder::book_moved(self.leaves, from, to, old, new);
    }
    fn path_hash(&self, path: &[u8]) -> u64 {
        unsafe { (self.leaves.native_path_hash)(abi::Text::from_bytes(path)) }
    }
    fn epoch_seconds(&self) -> i64 {
        unsafe { (self.physical.epoch_seconds)() }
    }
    fn random(&self, out: &mut [u8]) {
        unsafe { (self.physical.random)(out.as_mut_ptr(), out.len() as u32) };
    }
    #[cfg_attr(not(xp_log_level = "2"), inline(always))]
    fn log(&self, severity: u8, arguments: core::fmt::Arguments<'_>, tail: &[&[u8]]) {
        super::epub::book_owner::log::with_tail(self.leaves, severity, b"CLIP", arguments, tail);
    }
}
