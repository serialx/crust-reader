//! Compile the firmware's option_popup/rows.rs and the host page owner against
//! the real PresentationSource.h. Options.cpp supplies the drawing services.
#![allow(dead_code)]
use core::ffi::c_void;
type Raw = *mut c_void;

extern "C" {
    fn note(what: *const core::ffi::c_char, value: i32);
    fn permit(what: *const core::ffi::c_char) -> bool;
    fn describe(live: Raw, saved: Raw, selection: i32, out: *mut u8, size: usize) -> bool;
    fn save_labels(live: Raw) -> Raw;
    fn release_labels(saved: Raw);
    fn orientation() -> i32;
    fn set_orientation(value: i32);
    fn refresh_panel(mode: u8);
    fn selected(options: Raw) -> i32;
}

mod xp_ui {
    pub mod scene {
        pub enum Refresh {
            Fast = 2,
        }
    }
}
mod app {
    pub struct Resources {
        pub refresh: unsafe extern "C" fn(u8),
    }
    pub struct App {
        pub resources: Resources,
    }
    static APP: App = App {
        resources: Resources {
            refresh: super::refresh_panel,
        },
    };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }
    pub mod scene {
        pub mod list {
            use core::ffi::c_void;
            type Raw = *mut c_void;
            include!(concat!(env!("WORK"), "/list.rs"));
        }
    }
    pub mod epub {
        pub mod band_geometry {
            pub struct BandGeometry {
                pub stride: usize,
            }
            impl BandGeometry {
                pub fn current() -> Self {
                    Self { stride: 99 }
                }
            }
        }
    }
}
mod option_popup {
    use crate::xp_ui;
    use core::ffi::c_void;
    struct Rows {
        selection: unsafe extern "C" fn(*mut c_void) -> i32,
    }
    struct Options {
        rows: Rows,
    }
    static XP_EPUB_OPTIONS: Options = Options {
        rows: Rows {
            selection: crate::selected,
        },
    };
    #[path = "/rows.rs"]
    mod rows;

    #[no_mangle]
    unsafe extern "C" fn probe_submit(source: *const c_void, options: *mut c_void) -> bool {
        rows::submit(source, options)
    }
    #[no_mangle]
    unsafe extern "C" fn probe_deliver(
        owner: *mut c_void,
        operations: &'static crate::app::scene::list::Operations,
        visit: crate::app::scene::list::Use,
        context: *mut c_void,
        out: *mut c_void,
    ) {
        rows::deliver(owner, operations, visit, context, out)
    }
}
mod owner {
    use super::*;
    use crate::app::scene::list::Operations;
    include!(concat!(env!("WORK"), "/allocate.rs"));

    pub struct Source {
        live: Raw,
        saved: Raw,
        selection: i32,
    }
    /// Stands for the recorded dialog plan. ListBandPresentation in Options.cpp
    /// is the same model, so both owners must ask for the same steps.
    pub struct Overlay {
        used: usize,
        text: [u8; 64],
        strip: Vec<u8>,
        plan: bool,
    }
    impl Drop for Overlay {
        fn drop(&mut self) {
            unsafe { note(c"drop frame".as_ptr(), 0) }
        }
    }
    impl Overlay {
        unsafe fn reserve() -> Option<Box<Self>> {
            permit(c"frame".as_ptr()).then(|| {
                Box::new(Self {
                    used: 0,
                    text: [0; 64],
                    strip: Vec::new(),
                    plan: false,
                })
            })
        }
        unsafe fn charge(&mut self, bytes: usize) {
            self.used = bytes.min(24 * 1024);
            note(c"charge".as_ptr(), self.used as i32);
        }
        unsafe fn prepare(&mut self, _: &page::Page, source: &Source) -> bool {
            if !permit(c"strip".as_ptr()) {
                return false;
            }
            self.strip = vec![0; 80 * 99];
            if self.used >= 24 * 1024 || !permit(c"plan".as_ptr()) {
                return false;
            }
            self.plan = true;
            let Source {
                live,
                saved,
                selection,
            } = *source;
            describe(live, saved, selection, self.text.as_mut_ptr(), 64)
        }
        unsafe fn band(&mut self, page: &page::Page, first: i32, count: i32) -> *const u8 {
            let bytes = count as usize * 99;
            if !page.read(self.strip.as_mut_ptr(), first, count, bytes) {
                return core::ptr::null();
            }
            for (to, from) in self.strip.iter_mut().zip(&self.text) {
                *to ^= from;
            }
            self.strip.as_ptr()
        }
        fn bytes(&self) -> usize {
            self.used + if self.plan { 700 } else { 0 }
        }
    }
    unsafe fn allocate<T>(initialize: impl FnOnce(*mut T)) -> Option<Box<T>> {
        note(c"dialog bytes".as_ptr(), core::mem::size_of::<T>() as i32);
        permit(c"dialog".as_ptr()).then(|| production::allocate(initialize))?
    }
    #[path = "/page.rs"]
    mod page;
}
