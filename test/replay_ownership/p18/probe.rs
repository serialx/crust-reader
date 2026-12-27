// SAFETY(unsafe_code): The host probe borrows the reader and test buffers from Pages.cpp for each call.
// The release counter only checks the owner for null and retains no pointer.
#![allow(dead_code)]
use std::alloc::{GlobalAlloc, Layout, System};

extern "C" {
    fn test_allocate(bytes: usize) -> bool;
    fn test_free(bytes: usize);
}
struct Heap;
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !test_allocate(layout.size()) {
            return std::ptr::null_mut();
        }
        let out = System.alloc(layout);
        // The strip is not cleared. Its painter must write every byte.
        out.write_bytes(0xa5, layout.size());
        out
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        test_free(layout.size());
        System.dealloc(at, layout);
    }
}
#[global_allocator]
static HEAP: Heap = Heap;

mod page_render {
    pub mod images {
        pub mod resident {
            pub mod history {
                extern crate alloc;
                use core::{
                    ffi::c_void,
                    ptr,
                    sync::atomic::{AtomicPtr, Ordering},
                };
                include!("history.rs");

                #[no_mangle]
                extern "C" fn test_registry() -> *mut ReaderImages {
                    registry()
                }
                #[no_mangle]
                extern "C" fn test_fingerprints(layout: u32, count: u32) {
                    let values = match count {
                        0 => Fingerprints::Empty,
                        _ => Fingerprints::Several((0..count).map(|i| layout ^ i).collect()),
                    };
                    publish(layout, values);
                }
            }
        }
    }
}

mod font_runtime {
    use core::cell::Cell;

    thread_local!(static RELEASES: Cell<u32> = const { Cell::new(0) });

    pub fn release(owner: *const (), operation: u8) {
        assert!(!owner.is_null());
        assert_eq!(operation, 3);
        RELEASES.with(|count| count.set(count.get() + 1));
    }

    #[no_mangle]
    extern "C" fn test_releases() -> u32 {
        RELEASES.with(Cell::get)
    }
}

mod css {
    pub fn boxed<T>(value: T) -> Option<Box<T>> {
        unsafe { crate::app::stable_owner::allocate(|out: *mut T| out.write(value)) }
    }
}

mod app {
    pub(crate) mod stable_owner;
    pub mod abi {
        pub struct Runtime {
            pub model_lock: unsafe extern "C" fn(),
            pub model_unlock: unsafe extern "C" fn(),
        }
    }
    pub struct App {
        pub runtime: &'static abi::Runtime,
    }
    extern "C" {
        fn test_lock();
        fn test_unlock();
    }
    static RUNTIME: abi::Runtime = abi::Runtime {
        model_lock: test_lock,
        model_unlock: test_unlock,
    };
    static APP: App = App { runtime: &RUNTIME };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }
    pub mod scene {
        pub mod shown_list {
            use core::ffi::c_void;
            type Raw = *mut c_void;
            include!("sleep_flag.rs");
        }
        pub mod list {
            use core::ffi::c_void;
            type Raw = *mut c_void;
            include!("list.rs");
        }
    }
    pub mod epub {
        use core::cell::Cell;
        pub mod band_geometry {
            pub(in crate::app) struct BandGeometry {
                pub(in crate::app) stride: usize,
                pub(in crate::app) height: usize,
            }
            impl BandGeometry {
                pub(in crate::app) fn current() -> Self {
                    Self { stride: 99, height: 528 }
                }
            }
        }
        // The two stand-ins have zero size. Reader in Pages.cpp keeps its layout.
        #[derive(Clone, Copy)]
        pub struct FontOwner;
        impl FontOwner {
            pub fn get(&self) -> *const Self {
                self
            }
        }
        #[derive(Clone, Copy)]
        pub struct Resources {
            pub font_owner: FontOwner,
        }
        #[repr(C)]
        pub struct EpubSession {
            pub resources: Resources,
            pub page: Cell<u8>,
            pub orientation: Cell<u8>,
            pub readable: Cell<bool>,
            pub lost: Cell<bool>,
            pub operands: Cell<bool>,
            pub freezes: Cell<u32>,
            pub reopens: Cell<u32>,
        }
        impl EpubSession {
            fn borrowed_resources(&self) {}
            fn transparent_sleep(&self) -> bool {
                true
            }
            unsafe fn freeze_page(
                &self,
                _: &(),
                lost: &mut bool,
                mono: Option<&mut render::renderer::bands::Mono>,
            ) -> Option<Box<render::FrozenPage>> {
                self.freezes.set(self.freezes.get() + 1);
                *lost = self.lost.get();
                if *lost || !self.readable.get() {
                    return None;
                }
                let page = render::FrozenPage::new(self.page.get(), self.orientation.get())?;
                if let Some(image) = mono {
                    if !image.raster(|dst, y, n| page.paint(dst, y, n)) {
                        return None;
                    }
                }
                Some(page)
            }
        }
        pub(in crate::app) mod toolbar_bands {
            pub(in crate::app) mod pending {
                use crate::app::epub::render::FrozenPage;
                use core::ptr::NonNull;
                #[no_mangle]
                static mut test_pending: *mut FrozenPage = core::ptr::null_mut();
                pub(in crate::app::epub) unsafe fn page() -> Option<NonNull<FrozenPage>> {
                    NonNull::new(test_pending)
                }
            }
        }
        pub mod render {
            use super::EpubSession;
            use core::sync::atomic::AtomicU32;
            pub mod renderer {
                pub mod bands {
                    extern crate alloc;
                    use core::ptr;
                    const ROWS: usize = 80;
                    mod abi {
                        pub use crate::app::epub::Resources;
                        pub const MEMORY_DEFAULT: u8 = 0;
                    }
                    struct Allocation(Vec<u8>);
                    impl Allocation {
                        fn allocate(_: abi::Resources, _: u8, size: usize) -> Option<Self> {
                            let mut bytes = Vec::new();
                            bytes.try_reserve_exact(size).ok()?;
                            bytes.resize(size, 0);
                            Some(Self(bytes))
                        }
                        fn as_ptr(&self) -> *mut u8 {
                            self.0.as_ptr().cast_mut()
                        }
                        fn len(&self) -> usize {
                            self.0.len()
                        }
                    }
                    include!("mono.rs");
                }
                pub use super::FrozenPage;
            }
            #[repr(C)]
            pub struct FrozenPage {
                references: AtomicU32,
                page: u8,
                orientation: u8,
            }
            impl FrozenPage {
                pub unsafe fn new(page: u8, orientation: u8) -> Option<Box<Self>> {
                    crate::app::stable_owner::allocate(|out: *mut Self| {
                        out.write(Self {
                            references: AtomicU32::new(1),
                            page,
                            orientation,
                        });
                    })
                }
                pub fn orientation(&self) -> u8 {
                    self.orientation
                }
                pub unsafe fn paint(&self, out: *mut u8, first: u16, rows: u16) -> bool {
                    for row in 0..usize::from(rows) {
                        let ink = self.page ^ (first as u8).wrapping_add(row as u8);
                        out.add(row * 99).write_bytes(ink, 99);
                    }
                    self.page != 0
                }
            }
            // The root stays out of this test. test/replay_ownership/p19 covers it.
            mod actions {
                use crate::app::scene::list::{xp_native_replay_publish, Replay};
                pub(super) unsafe fn publish(owner: *mut core::ffi::c_void, root: Replay) {
                    xp_native_replay_publish(owner, root)
                }
            }
            mod replay {
                use super::{EpubSession, FrozenPage};
                use crate::app::scene::list::Use;
                use core::ffi::c_void;
                pub(super) unsafe extern "C" fn xp_epub_reader_replay(
                    _: *mut c_void,
                    _: Use,
                    _: *mut c_void,
                    _: *mut c_void,
                    _: bool,
                ) -> bool {
                    unreachable!()
                }
                include!("references.rs");
                pub(super) struct SavedPage {
                    reader: *const EpubSession,
                    page: u8,
                    file: u8,
                }
                extern "C" {
                    static mut test_file: u8;
                    static mut test_orientation: u8;
                }
                impl SavedPage {
                    pub(super) unsafe fn capture(owner: &EpubSession) -> Option<Box<Self>> {
                        if !owner.operands.get() {
                            return None;
                        }
                        crate::app::stable_owner::allocate(|out: *mut Self| {
                            out.write(Self {
                                reader: owner,
                                page: owner.page.get(),
                                file: test_file,
                            });
                        })
                    }
                    pub(super) unsafe fn reopen_at(&self, turn: u8) -> Option<Box<FrozenPage>> {
                        // The fixture frees the pixels of the reader but keeps its counters.
                        (*self.reader).reopens.set((*self.reader).reopens.get() + 1);
                        test_orientation = turn;
                        if self.file != test_file {
                            return None;
                        }
                        FrozenPage::new(self.page, turn)
                    }
                }
            }
            pub(super) mod pages;
            #[no_mangle]
            unsafe extern "C" fn test_ensure(reader: &EpubSession) -> bool {
                pages::ensure(reader)
            }
            #[no_mangle]
            unsafe extern "C" fn test_publish(reader: &EpubSession) {
                pages::publish(reader)
            }
            #[no_mangle]
            unsafe extern "C" fn test_close(reader: &EpubSession) {
                pages::close(reader)
            }
            #[no_mangle]
            unsafe extern "C" fn test_open(
                reader: &EpubSession,
                page: core::ptr::NonNull<FrozenPage>,
            ) -> *mut pages::OpenPage {
                let node = Box::into_raw(Box::new(pages::OpenPage::new()));
                (*node).record(reader, page);
                node
            }
            #[no_mangle]
            unsafe extern "C" fn test_leave(node: *mut pages::OpenPage) {
                drop(Box::from_raw(node));
            }
            #[no_mangle]
            unsafe extern "C" fn test_shown(reader: &EpubSession) -> *const FrozenPage {
                pages::shown(reader).map_or(core::ptr::null(), core::ptr::from_ref)
            }
            #[no_mangle]
            unsafe extern "C" fn test_borrow(reader: *const EpubSession) -> *const FrozenPage {
                pages::borrow(reader.as_ref())
                    .map_or(core::ptr::null(), |p| p.as_ptr().cast_const())
            }
        }
    }
}
