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
            /// The copied labels. p33 checks the shipping saved.rs.
            pub mod saved {
                use crate::Raw;
                pub type Dialog = core::ffi::c_void;
                extern "C" {
                    #[link_name = "p22_save"]
                    pub fn xp_option_copy(popup: Raw) -> *mut Dialog;
                    #[link_name = "p22_unsave"]
                    pub fn release(saved: *mut Dialog);
                }
            }
        }
    }
}
