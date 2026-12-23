// The modules above app/epub/xtc/resident.rs over the scripted world. The page itself, its rows
// and its services are the shipping files.
pub use crate::page_render::band_geometry;
pub mod display {
    use crate::{app::Epub, display_source::DisplaySource};
    pub enum Query {
        Inverted,
        IsUc8279,
        UsesBandPath,
    }
    extern "C" {
        fn p20_source(source: *mut DisplaySource) -> bool;
    }
    pub trait Physical {
        fn query(&self, query: Query) -> u32;
        fn source(&self, source: *mut DisplaySource) -> bool;
    }
    impl Physical for Epub {
        fn query(&self, query: Query) -> u32 {
            match query {
                Query::Inverted => unsafe { crate::p20_inverted().into() },
                Query::IsUc8279 => 0,
                Query::UsesBandPath => 1,
            }
        }
        fn source(&self, source: *mut DisplaySource) -> bool {
            unsafe { p20_source(source) }
        }
    }
}
pub mod book_owner {
    pub mod log {
        use crate::{app::Epub, note};
        use core::{ffi::CStr, fmt::Write};
        struct Line([u8; 160], usize);
        impl Write for Line {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                self.0[self.1..][..s.len()].copy_from_slice(s.as_bytes());
                self.1 += s.len();
                Ok(())
            }
        }
        pub fn message(_: &Epub, level: u8, tag: &[u8], text: core::fmt::Arguments) {
            let mut line = Line([0; 160], 0);
            let _ = write!(line, "{}: {}", core::str::from_utf8(tag).unwrap(), text);
            note(CStr::from_bytes_until_nul(&line.0).unwrap(), level.into());
        }
        /// Only a start screen reports its bands.
        pub fn with_tail(_: &Epub, _: u8, _: &[u8], _: core::fmt::Arguments, _: &[u8]) {
            unreachable!()
        }
    }
}
pub mod render {
    use crate::Raw;
    extern "C" {
        pub fn xp_native_reader_source(owner: Raw, operation: u8) -> bool;
    }
    /// The interface of render/actions.rs over the native action layer. The p19 test compares
    /// the shipping file with that layer.
    pub mod actions {
        use super::super::render_resources::ActionLabels;
        use crate::{
            app::scene::list::{Replay, Use},
            Raw,
        };
        use core::cell::Cell;
        type Remember = unsafe fn(Raw, &ActionLabels) -> bool;
        pub struct Source {
            pub owner: Raw,
            pub root: Replay,
            pub page: Replay,
            pub labels: ActionLabels,
            pub remember: Remember,
        }
        extern "C" {
            fn p20_actions(
                owner: Raw,
                root: Replay,
                page: Replay,
                labels: &ActionLabels,
                remember: unsafe extern "C" fn(Raw, &ActionLabels) -> bool,
                visit: Use,
                context: Raw,
                out: Raw,
                repeat: bool,
            ) -> bool;
        }
        thread_local!(static REMEMBER: Cell<Option<Remember>> = const { Cell::new(None) });
        unsafe extern "C" fn remember(owner: Raw, labels: &ActionLabels) -> bool {
            REMEMBER.get().unwrap()(owner, labels)
        }
        pub unsafe fn replay(s: &Source, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
            REMEMBER.set(Some(s.remember));
            p20_actions(
                s.owner, s.root, s.page, &s.labels, remember, visit, context, out, repeat,
            )
        }
        /// The first field of DetachedRows. RustEpubResources.cpp asserts its place.
        pub unsafe fn allows_changed_source(out: Raw) -> bool {
            *out.cast::<bool>()
        }
    }
}
pub mod render_resources {
    #[derive(Clone, Copy, Default)]
    #[repr(C)]
    pub struct ActionLabels {
        pub messages: [*const u8; 2],
        pub progress: [u8; 2],
    }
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
        pub fn forget(&self) {
            self.forget_page()
        }
    }

    pub mod page {
        extern crate alloc;
        use super::*;
        use core::mem::MaybeUninit;
        use crate::app::epub::{book_owner::log, display::Physical};
        use crate::{operation, Kind, STR_PAGE_LOAD_ERROR, XP_XTC_PHYSICAL};
        use xp_ui::boot::XtcOverlay;

        include!("page.inc");
        impl Session {
            /// The request of render_page. It forgets nothing: the panel update does.
            pub fn turn(&self, book: &Book, index: u32, depth: u8, half: bool) -> i32 {
                self.page.set(index);
                match self.resident(app::app().unwrap(), book, index, depth, half) {
                    Some(true) => 2,
                    Some(false) => 1,
                    None => 0,
                }
            }
        }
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
        #[path = "ROOT/rust/crates/xp-ffi/src/app/epub/xtc/resident.rs"]
        mod resident;
        pub(in crate::app::epub::xtc) use resident::Displayed;
    }
}
