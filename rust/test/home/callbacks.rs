// SAFETY(unsafe_code): These two host-only records preserve the contiguous callback slots in XP_APP_TEST.
pub type LibraryRebuild = unsafe extern "C" fn(
    *mut core::ffi::c_void,
    *mut *mut u8,
    *const core::ffi::c_void,
) -> *const core::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HomeBooks {
    pub xtc_storage: unsafe extern "C" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
        *mut *const core::ffi::c_void,
    ) -> *mut core::ffi::c_void,
    pub library_open: unsafe extern "C" fn() -> *mut core::ffi::c_void,
    pub library_count: unsafe extern "C" fn(*mut core::ffi::c_void, *mut u8) -> u64,
    pub library_row: unsafe extern "C" fn(*mut core::ffi::c_void, u32, *mut u8, usize) -> u8,
    pub library_close: unsafe extern "C" fn(*mut core::ffi::c_void, u8),
    pub library_rebuild: LibraryRebuild,
    pub book_open: unsafe extern "C" fn(BookKind, Text) -> *mut core::ffi::c_void,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HomePaint {
    pub rounded_mask: unsafe extern "C" fn(xp_ui::scene::Rect, u8, u8),
    pub polygon_draw: unsafe extern "C" fn(*const Point, u8, u8),
}
