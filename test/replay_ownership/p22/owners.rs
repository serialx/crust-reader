// The module tree around the shipping owners. probe.rs and device.rs both include it.
#[path = "display_source.rs"]
pub mod display_source;
pub mod glyph {
    include!("glyph.inc");
}
pub mod app {
    pub mod scene {
        pub mod list {
            include!("list.inc");
        }
    }
    pub mod stable_owner {
        use core::{alloc::Layout, ptr::NonNull};
        use std_alloc::{alloc::alloc, boxed::Box};
        include!("allocate.inc");
    }
    pub mod epub {
        pub mod children {
            pub mod lookup_bands {
                #[path = "publication.rs"]
                pub mod publication;
                #[path = "physical.rs"]
                pub mod publication_physical;
                pub use publication::Loan;
            }
        }
        pub mod option_popup {
            use crate::Raw;
            #[path = "page.rs"]
            pub mod page;
            #[path = "white.rs"]
            pub mod white;
            pub struct Source {
                pub live: Raw,
                pub saved: *const core::ffi::c_void,
                pub selection: i16,
                pub title: bool,
            }
            pub struct White {
                pub save: unsafe extern "C" fn(Raw) -> Raw,
                pub release: unsafe extern "C" fn(Raw),
            }
            pub struct Rows {
                pub white: White,
            }
            pub struct Options {
                pub rows: Rows,
            }
            extern "C" {
                fn p22_save(popup: Raw) -> Raw;
                fn p22_unsave(saved: Raw);
            }
            pub static XP_EPUB_OPTIONS: Options = Options {
                rows: Rows {
                    white: White {
                        save: p22_save,
                        release: p22_unsave,
                    },
                },
            };
        }
    }
}
