// The two sizes are present in both families. Neither needs a fallback.
pub mod catalog {
    use core::ffi::{c_void, CStr};
    pub struct Catalog;
    pub struct Entry;
    pub fn catalog(_: *const u8) -> Catalog {
        Catalog
    }
    impl Catalog {
        pub fn families(&self) -> &[Entry] {
            &[Entry]
        }
    }
    impl Entry {
        pub fn name(&self) -> &CStr {
            c"Sample"
        }
    }
    pub fn selectable(_: *const u8, _: &[u8]) -> ([u32; 8], ()) {
        let mut bits = [0; 8];
        bits[0] = 1 << 14 | 1 << 18;
        (bits, ())
    }
    pub enum Action {
        BorrowSettings,
        Rejected,
    }
    pub fn xp_sd_fonts_apply(_: *const u8, _: *mut u8, _: *mut c_void) -> bool {
        crate::event("load");
        true
    }
}
