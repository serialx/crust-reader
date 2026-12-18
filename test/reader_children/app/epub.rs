// The fixture's stand-in for the production `app::epub` module. The reader
// children mount here, at their production depth, so `super::` and
// `super::super::` in the production files resolve as they do there.

// This file lives outside the `epub` module directory, so name its path.
#[path = "../children.rs"]
pub(crate) mod children;

// A reader-list popup borrows the parent only on the X3 firmware target.
pub(crate) enum EpubSession {}

pub mod abi {
    pub struct XpEpubLeaves {
        pub child_list_icon: unsafe extern "C" fn(u8, xp_ui::scene::Rect, xp_ui::scene::Rect, u8),
        pub child_selection_physical: Hints,
    }
    pub struct Hints {
        pub directional_hints: unsafe extern "C" fn(*const crate::app::abi::Text),
    }
    impl Hints {
        pub unsafe fn draw_directions(
            &self,
            _: &crate::app::abi::Resources,
            labels: &[crate::app::abi::Text; 6],
        ) {
            (self.directional_hints)(labels.as_ptr());
        }
    }
    #[repr(C)]
    pub struct XpEpubHeap {
        pub free_bytes: u32,
        pub largest_block: u32,
    }
}
// This crate exercises the four O4a children. Real Page/selection owners run
// in reader_selection_ownership, which compiles the complete App instead.
pub mod page_owner {
    pub(crate) struct Page;
    impl Drop for Page {
        fn drop(&mut self) {}
    }
    impl Page {
        pub(crate) fn view(&self) -> xp_core::page::Page<'_> {
            panic!("selection requires the real App composition")
        }
    }
}
// The real `render_resources` pulls the page_render/display_source graph this
// crate does not compile. `selection_owned` stores only its two-word FontScan.
pub(crate) mod render_resources {
    #[repr(C)]
    pub(crate) struct FontScan {
        pub(crate) owner: *const core::ffi::c_void,
        pub(crate) active: bool,
    }
    impl FontScan {
        pub(crate) const EMPTY: Self = Self {
            owner: core::ptr::null(),
            active: false,
        };
    }
    const _: () = assert!(core::mem::size_of::<FontScan>() == 2 * core::mem::size_of::<usize>());
}
