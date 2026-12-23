// The modules above app/epub/xtc/resident.rs over the scripted world. check.py includes this
// file twice: around the shipping file and around the same file with the edits of switch.py.
pub use crate::page_render::band_geometry;
pub mod render {
    use crate::Raw;
    extern "C" {
        pub fn xp_native_reader_source(owner: Raw, operation: u8) -> bool;
    }
}
pub mod render_resources {
    pub mod renderer {
        pub mod bands {
            pub use crate::xtc_status;
        }
    }
}
pub mod xtc {
    use crate::app::{abi, app_abi as wire, App};
    use crate::{app, home_books::Xtc, stable_owner, Text};
    use core::{
        cell::{Cell, UnsafeCell},
        ffi::c_void,
        ptr::{self, NonNull},
    };

    pub struct Book {
        parser: Xtc,
        pages: u32,
    }
    impl Book {
        unsafe fn view(parser: &Xtc, _: bool) -> crate::home_books::View {
            parser.view()
        }
    }
    pub struct Session {
        path: Text,
        page: Cell<u32>,
        displayed: UnsafeCell<page::Displayed>,
    }
    impl Session {
        fn page(&self) -> u32 {
            self.page.get()
        }
        fn publish_first_paint(&self) {
            crate::note(c"input-enabled", 0);
        }
        pub fn open(path: &[u8]) -> (Box<Self>, Box<Book>) {
            let session = Self {
                path: Text::copy(path).unwrap(),
                page: Cell::new(0),
                displayed: UnsafeCell::new(Default::default()),
            };
            let parser = Xtc::open(app::app().unwrap().resources, path).unwrap();
            (Box::new(session), Box::new(Book { parser, pages: 3 }))
        }
        pub fn owner(&self) -> *mut c_void {
            self.displayed.get().cast()
        }
        /// The request of render_page. It forgets nothing: the panel update does.
        pub fn turn(&self, book: &Book, index: u32, depth: u8, half: bool) -> i32 {
            self.page.set(index);
            match self.resident(app::app().unwrap(), book, index, depth, half) {
                Some(true) => 2,
                Some(false) => 1,
                None => 0,
            }
        }
        pub fn forget(&self) {
            self.forget_page()
        }
    }

    pub mod page {
        extern crate alloc;
        use super::*;
        use crate::app::log;
        #[allow(unused_imports)]
        use crate::{list, physical, xp_core, xp_ui};
        use crate::{operation, Kind, STR_PAGE_LOAD_ERROR, XP_XTC_PHYSICAL};
        use xp_ui::boot::XtcOverlay;

        include!("page.inc");
        impl Book {
            // Only the pixels of the bar matter here, not its chapter text.
            fn layout(&self, _: &App, index: u32) -> Option<(abi::XpEpubStatus, XtcOverlay)> {
                let title = crate::title()?;
                Some((
                    abi::XpEpubStatus {
                        title,
                        book_progress: index as f32,
                        page: index as i32 + 1,
                        ..Default::default()
                    },
                    XtcOverlay {
                        draw: 1,
                        padding_bottom: 7,
                        ..Default::default()
                    },
                ))
            }
        }
        #[path = "RESIDENT"]
        mod resident;
        pub use resident::Displayed;
    }
}
