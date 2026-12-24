// Compile the device-only retry branch with a persistent index shortage.
use core::cell::Cell;
extern "C" {
    #[cfg(not(candidate))]
    fn xp_native_book_index_complete();
    #[cfg(not(candidate))]
    fn xp_native_restore_navigation() -> bool;
    fn trace(c: u8);
}

struct Session {
    leaves: Leaves,
    resources: Resources,
    waiting: Cell<bool>,
}
struct Resources {
    font_owner: (),
}
struct Leaves;
impl Leaves {
    unsafe fn font_release(&self, _: ()) {
        trace(b'F');
    }
}
struct State {
    ready: bool,
}
impl Session {
    fn entry_resources(&self) {}
    fn load_book(&self, _: &(), show: bool, indexing: bool) -> bool {
        unsafe {
            trace(match (show, indexing) {
                (true, false) => b'A',
                (false, true) => b'R',
                _ => b'!',
            })
        };
        self.waiting.set(true);
        false
    }
    fn waiting_for_index_memory(&self) -> bool {
        self.waiting.get()
    }
    fn model(&self, update: impl FnOnce(&mut State)) {
        let mut state = State { ready: true };
        update(&mut state);
        unsafe { trace(if state.ready { b'!' } else { b'X' }) };
    }
}

extern crate self as xp_ui;
mod app {
    use super::*;
    mod lifetime {
        use super::*;
        include!("entry.rs");
    }

    #[no_mangle]
    pub extern "C" fn failed_retry() -> bool {
        Session {
            leaves: Leaves,
            resources: Resources { font_owner: () },
            waiting: Cell::new(false),
        }
        .entry_load_book()
    }

    #[cfg(candidate)]
    mod startup {
        pub mod splash {
            extern "C" {
                #[link_name = "expectedSplash"]
                pub fn xp_splash_replay();
            }
        }
    }

    #[cfg(candidate)]
    pub(super) mod popup {
        extern "C" {
            fn xp_native_restore_navigation(expected: unsafe extern "C" fn()) -> bool;
        }
        include!("popup.rs");
    }

    #[cfg(not(candidate))]
    pub(super) mod popup {
        pub fn book_index_complete() {
            unsafe { super::super::xp_native_book_index_complete() };
        }
        pub fn restore_navigation() -> bool {
            unsafe { super::super::xp_native_restore_navigation() }
        }
    }

    #[cfg(candidate)]
    mod scene {
        pub mod overlay {
            extern "C" {
                pub fn clear_canvas();
            }
        }
    }

    #[cfg(candidate)]
    mod runtime {
        extern "C" {
            pub fn app_initialized() -> bool;
            pub fn uses_band() -> u32;
            pub fn caller_held() -> u8;
            pub fn acquire();
            pub fn release();
        }
        pub struct App {
            pub epub: crate::Leaves,
            pub runtime: Runtime,
        }
        pub struct Runtime {
            pub render_owned_by_current_task_retire_p18: unsafe extern "C" fn() -> u8,
        }
        pub fn app() -> Option<&'static App> {
            static APP: App = App {
                epub: crate::Leaves,
                runtime: Runtime {
                    render_owned_by_current_task_retire_p18: caller_held,
                },
            };
            unsafe { app_initialized() }.then_some(&APP)
        }
        pub trait Services {
            fn render_lock(&self) -> Guard;
        }
        pub struct Guard;
        impl Services for App {
            fn render_lock(&self) -> Guard {
                unsafe { acquire() };
                Guard
            }
        }
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe { release() };
            }
        }
        pub mod epub {
            pub mod display {
                pub enum Query {
                    UsesBandPath,
                }
                pub trait Physical {
                    fn query(&self, query: Query) -> u32;
                }
                impl Physical for crate::Leaves {
                    fn query(&self, _: Query) -> u32 {
                        unsafe { super::super::uses_band() }
                    }
                }
            }
        }
    }
    #[cfg(candidate)]
    use runtime::*;

    #[no_mangle]
    pub extern "C" fn index_complete() {
        popup::book_index_complete();
    }
    #[no_mangle]
    pub extern "C" fn restore_navigation() -> bool {
        popup::restore_navigation()
    }
}
