#[repr(C)]
pub(in crate::app::epub) struct Storage {
    open: unsafe extern "C" fn(*mut c_void, *const u8) -> bool,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> usize,
    close: unsafe extern "C" fn(*mut c_void),
    language: unsafe extern "C" fn() -> i32,
    pub(in crate::app::epub) reserve: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    append: unsafe extern "C" fn(*mut c_void, *const page::Info, u32) -> *mut u8,
    clear: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    pub(in crate::app::epub) static XP_HTML_STORAGE: Storage;
}

// The owner keeps all handles private until the last arena validates, and clears on failure.
pub(in crate::app::epub) unsafe fn append_page(
    pages: *mut c_void,
    bytes: &[u8],
    visible: u32,
) -> page::Result<usize> {
    let info = page::inspect(bytes)?;
    let raw = unsafe { (XP_HTML_STORAGE.append)(pages, &info, visible) };
    if raw.is_null() {
        return Err(page::Error::Invalid);
    }
    let arena = unsafe {
        raw.write_bytes(0, info.arena_size);
        core::slice::from_raw_parts_mut(raw, info.arena_size)
    };
    page::decode(bytes, visible, arena).and_then(|_| Page::validate_arena(arena))?;
    Ok(usize::from(info.elements))
}
