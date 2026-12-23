//! Compile the recipe for the C3 with raw pointers. Its layout assertions are the test.
#![no_std]
#[path = "../../../rust/crates/xp-ui/src/scene.rs"]
pub mod scene;

pub mod handles {
    include!("handles.rs");
}

#[path = "recipe.rs"]
pub mod recipe;

#[repr(transparent)]
pub struct Ptr<T>(*mut T);
impl<T> Clone for Ptr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Ptr<T> {}
impl<T> PartialEq for Ptr<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T> Ptr<T> {
    pub fn new(p: *const T) -> Self {
        Self(p.cast_mut())
    }
    pub fn null() -> Self {
        Self(core::ptr::null_mut())
    }
    pub fn get(self) -> *mut T {
        self.0
    }
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

type Raw = *mut core::ffi::c_void;
pub type Replay = unsafe extern "C" fn(Raw, Raw, Raw, Raw, bool) -> bool;

pub fn crc32(_: &[u8]) -> u32 {
    0
}
