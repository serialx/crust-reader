// SAFETY(unsafe_code): The HAL constructs a file and a mutable String in one borrowed slot.
use super::Buffer;
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};

#[repr(C, align(8))]
struct Native([MaybeUninit<usize>; 30]);
#[repr(transparent)]
pub(crate) struct Slot(MaybeUninit<Native>);
pub(crate) struct Document<'a>(&'a mut Native, Buffer);
unsafe extern "C" {
    fn xp_native_plugin_metadata(slot: &mut Slot, tag: *const c_char, path: *const c_char)
        -> usize;
    fn xp_plugin_doc_read(slot: &mut Native, size: usize) -> Buffer;
    // SAFETY: Native is initialized by open and exclusively borrowed until drop.
    safe fn xp_plugin_doc_close(slot: &mut Native);
    fn xp_plugin_doc_drop(slot: &mut Native);
    // SAFETY: only the address of the initialized native string is returned.
    safe fn xp_plugin_doc_text(slot: &mut Native) -> *mut c_void;
}
impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: the native constructor runs even when open fails.
        unsafe { xp_plugin_doc_drop(self.0) }
    }
}
impl Slot {
    pub(crate) fn new() -> Self {
        Self(MaybeUninit::uninit())
    }
    #[inline(always)]
    fn open(&mut self, tag: &CStr, path: &CStr) -> (Document<'_>, usize) {
        // SAFETY: both strings are terminated and the returned guard retains the exclusive borrow.
        let (size, doc) = unsafe {
            let size = xp_native_plugin_metadata(self, tag.as_ptr(), path.as_ptr());
            (size, self.0.assume_init_mut())
        };
        (
            Document(
                doc,
                Buffer {
                    data: core::ptr::null_mut(),
                    len: 0,
                },
            ),
            size,
        )
    }
    #[inline]
    pub(super) fn metadata(&mut self, path: &CStr) -> Option<Document<'_>> {
        let (mut doc, size) = self.open(c"PHTP", path);
        if let Err(error) = doc.read(size, 2048) {
            if error == ReadError::Memory {
                crate::net_log::document_oom(c"PHTP", size, path)
            }
            return None;
        }
        doc.close();
        Some(doc)
    }
    pub(crate) fn readme(&mut self, path: &CStr, cap: usize) -> Option<Document<'_>> {
        let (mut doc, size) = self.open(c"PCAT", path);
        let result = doc.read(size, cap);
        doc.close();
        if let Err(error) = result {
            if error == ReadError::Memory {
                crate::net_log::document_oom(c"PCAT", size, path)
            }
            crate::net_log::unreadable(cap, path);
            return None;
        }
        Some(doc)
    }
}
#[derive(PartialEq)]
enum ReadError {
    Unreadable,
    Memory,
}
impl Document<'_> {
    fn read(&mut self, size: usize, cap: usize) -> Result<(), ReadError> {
        if size == 0 || size > cap {
            return Err(ReadError::Unreadable);
        }
        if crate::font_sd::heap_caps_get_largest_free_block(1 << 2) < size + 512 {
            return Err(ReadError::Memory);
        }
        // SAFETY: size is bounded and native storage remains borrowed until Drop.
        self.1 = unsafe { xp_plugin_doc_read(self.0, size) };
        if self.1.len == size {
            Ok(())
        } else {
            Err(ReadError::Unreadable)
        }
    }
    fn close(&mut self) {
        // SAFETY: the HAL closes only if its initialized file is open.
        xp_plugin_doc_close(self.0)
    }
    pub(super) fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: only successful exact reads return a guard. Closing the file retains its string.
        unsafe { core::slice::from_raw_parts_mut(self.1.data, self.1.len) }
    }
    pub(crate) fn text(&mut self) -> *mut c_void {
        // SAFETY: the popup moves the native string synchronously before Drop.
        xp_plugin_doc_text(self.0)
    }
}

#[repr(C, align(8))]
struct Title([MaybeUninit<usize>; 12]);
unsafe extern "C" {
    fn xp_readme_init(slot: &mut Title, title: super::Span);
    fn xp_readme_transfer(slot: &mut Title, text: *mut c_void) -> *mut c_void;
    fn xp_readme_drop(slot: &mut Title);
}
impl Drop for Title {
    fn drop(&mut self) {
        // SAFETY: the synchronous popup call has finished with this initialized title.
        unsafe { xp_readme_drop(self) }
    }
}
pub(crate) fn with_readme(path: &CStr, title: &[u8], cap: usize, open: impl FnOnce(*mut c_void)) {
    let mut request = Title([MaybeUninit::uninit(); 12]);
    // SAFETY: construct at the final address. The title is copied before any file access.
    unsafe { xp_readme_init(&mut request, super::Span::new(title)) };
    let mut slot = Slot::new();
    if let Some(mut doc) = slot.readme(path, cap) {
        // SAFETY: the request and text stay alive until the popup takes the text.
        open(unsafe { xp_readme_transfer(&mut request, doc.text()) });
    };
}
