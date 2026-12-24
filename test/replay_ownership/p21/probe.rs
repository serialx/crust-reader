//! Compile the firmware's option_popup/rows.rs and option_popup/page.rs against
//! the real PresentationSource.h. Options.cpp supplies the drawing services.
#![allow(dead_code)]
use core::ffi::c_void;
type Raw = *mut c_void;

extern "C" {
    fn note(what: *const core::ffi::c_char, value: i32);
    fn permit(what: *const core::ffi::c_char) -> bool;
    fn describe(live: Raw, saved: *const c_void, selection: i32, out: *mut u8, size: usize)
        -> bool;
    fn save_labels(live: Raw) -> Raw;
    fn release_labels(saved: Raw);
    fn orientation() -> i32;
    fn set_orientation(value: i32);
    fn refresh_panel(mode: u8);
    fn selected(options: Raw) -> i32;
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
            pub unsafe fn log_failure(_: &[u8]) {}
        }
        /// The request of a source that keeps its frame. The shipping text is in popup/Sources.cpp.
        pub mod overlay {
            use crate::app::{presentation_source::Source, scene::list::Rows};
            use core::ffi::c_void;
            type Raw = *mut c_void;
            #[repr(C)]
            pub struct Request {
                pub message: *const u8,
                pub bounds: *const [i32; 4],
                pub progress: i32,
                pub refresh: unsafe extern "C" fn(Raw),
                pub options: *const c_void,
            }
            #[derive(Clone, Copy, PartialEq, Eq)]
            pub enum Answer {
                Drawn,
                Unsupported,
                Refused,
            }
            pub unsafe fn above(source: *const Source, request: &Request) -> Answer {
                struct Above<'a>(&'a Request, Answer);
                unsafe extern "C" fn visit(raw: Raw, rows: *mut Rows) {
                    let above = &mut *raw.cast::<Above<'_>>();
                    above.1 = match (*rows).popup {
                        None => Answer::Unsupported,
                        Some(popup) if popup((*rows).owner, core::ptr::from_ref(above.0).cast()) => {
                            Answer::Drawn
                        }
                        Some(_) => Answer::Refused,
                    };
                }
                let mut above = Above(request, Answer::Refused);
                ((*source).replay)(
                    (*source).owner,
                    Some(visit),
                    core::ptr::from_mut(&mut above).cast(),
                    core::ptr::null_mut(),
                    false,
                );
                above.1
            }
        }
    }
    pub mod presentation_source {
        #[repr(C)]
        pub struct Source {
            pub owner: *mut core::ffi::c_void,
            pub replay: super::scene::list::Replay,
        }
    }
    pub mod popup {
        pub unsafe extern "C" fn fast(_: *mut core::ffi::c_void) {
            (super::APP.resources.refresh)(2)
        }
    }
    pub mod stable_owner {
        use std::alloc::{alloc, Layout};
        use std::ptr::NonNull;
        mod production {
            use super::*;
            include!(concat!(env!("WORK"), "/allocate.rs"));
        }
        /// The script may refuse the owner.
        pub unsafe fn allocate<T>(initialize: impl FnOnce(*mut T)) -> Option<Box<T>> {
            super::super::permit(c"dialog".as_ptr()).then(|| production::allocate(initialize))?
        }
    }
    pub mod epub {
        pub mod children {
            pub mod lookup_bands {
                use crate::app::{epub::band_geometry::BandGeometry, scene::list::Operations};
                use std::{mem::ManuallyDrop, ptr};
                type Raw = *mut core::ffi::c_void;
                include!(concat!(env!("WORK"), "/loan.rs"));
            }
        }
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
        pub mod option_popup {
            use crate::app::{
                epub::children::lookup_bands::Loan,
                scene::list::{xp_native_splash_adopt, Operations},
            };
            use core::ffi::c_void;
            pub struct Source {
                pub live: *mut c_void,
                pub saved: *const c_void,
                pub selection: i16,
                pub title: bool,
            }
            pub struct White {
                pub save: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
                pub release: unsafe extern "C" fn(*mut c_void),
            }
            pub struct Rows {
                selection: unsafe extern "C" fn(*mut c_void) -> i32,
                pub white: White,
            }
            pub struct Options {
                pub rows: Rows,
            }
            pub static XP_EPUB_OPTIONS: Options = Options {
                rows: Rows {
                    selection: crate::selected,
                    white: White {
                        save: crate::save_labels,
                        release: crate::release_labels,
                    },
                },
            };
            #[path = "/page.rs"]
            mod page;
            #[path = "/rows.rs"]
            mod rows;

            /// Stands for option_popup/white.rs. It keeps the allocations, the budget and the paint
            /// order of the recorded dialog.
            pub mod white {
                use super::Source;
                use crate::{describe, note, permit, set_orientation};
                pub struct DialogFrame {
                    used: usize,
                    text: [u8; 64],
                    strip: Vec<u8>,
                    plan: bool,
                }
                impl Drop for DialogFrame {
                    fn drop(&mut self) {
                        unsafe { note(c"drop frame".as_ptr(), 0) }
                    }
                }
                impl DialogFrame {
                    unsafe fn new(source: &Source, charge: usize) -> Option<Box<Self>> {
                        if !permit(c"frame".as_ptr()) {
                            return None;
                        }
                        let mut frame = Box::new(Self {
                            used: charge.min(24 * 1024),
                            text: [0; 64],
                            strip: Vec::new(),
                            plan: false,
                        });
                        note(c"charge".as_ptr(), frame.used as i32);
                        if !permit(c"strip".as_ptr()) {
                            return None;
                        }
                        frame.strip = vec![0; 80 * 99];
                        if frame.used >= 24 * 1024 || !permit(c"plan".as_ptr()) {
                            return None;
                        }
                        frame.plan = true;
                        assert!(source.title);
                        let text = frame.text.as_mut_ptr();
                        describe(source.live, source.saved, source.selection.into(), text, 64)
                            .then_some(frame)
                    }
                    pub unsafe fn over(
                        &mut self,
                        first: i32,
                        count: i32,
                        base: impl FnOnce(*mut u8) -> bool,
                    ) -> *const u8 {
                        assert!(first >= 0 && count <= 80);
                        if !base(self.strip.as_mut_ptr()) {
                            return core::ptr::null();
                        }
                        for (to, from) in self.strip.iter_mut().zip(&self.text) {
                            *to ^= from;
                        }
                        self.strip.as_ptr()
                    }
                    pub unsafe fn bytes(&self) -> usize {
                        if self.plan {
                            700
                        } else {
                            0
                        }
                    }
                }
                pub unsafe fn orientation() -> u8 {
                    crate::orientation() as u8
                }
                pub unsafe fn oriented(
                    target: u8,
                    source: &Source,
                    charge: usize,
                ) -> Option<Box<DialogFrame>> {
                    let current = crate::orientation();
                    set_orientation(target.into());
                    let frame = DialogFrame::new(source, charge);
                    set_orientation(current);
                    frame
                }
            }

            #[no_mangle]
            unsafe extern "C" fn probe_wrap(
                out: *mut c_void,
                operations: &'static Operations,
                page: *mut c_void,
                live: *mut c_void,
                selection: i32,
                repeat: bool,
            ) -> bool {
                let Some(rows) = page::wrap(Loan::new(page, operations), live, selection, repeat)
                else {
                    return false;
                };
                let (owner, operations) = rows.into_parts();
                xp_native_splash_adopt(out, owner, operations);
                true
            }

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
    }
}
