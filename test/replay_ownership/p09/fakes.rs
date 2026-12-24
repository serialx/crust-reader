// Fakes of the shown list. They write what they are asked for into a log.
pub struct App;
pub static APP: App = App;
std::thread_local!(static LOG: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) });
pub fn note(what: &'static str) {
    LOG.with_borrow_mut(|log| log.push(what));
}
pub fn taken() -> String {
    LOG.take().join(" ")
}
pub mod presentation_source {
    use core::ffi::c_void;
    pub type Use = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
    pub type Replay =
        unsafe extern "C" fn(*mut c_void, Use, *mut c_void, *mut c_void, bool) -> bool;
    #[repr(C)]
    pub struct Source {
        pub owner: *mut c_void,
        pub replay: Replay,
    }
}
pub mod epub {
    pub mod children {
        pub mod list {
            #[derive(Clone, Copy)]
            pub struct HeaderSample;
        }
    }
}
pub mod scene {
    pub mod list {
        pub mod layered {
            pub struct Again;
            pub enum Window {
                None,
                Popups,
            }
        }
        pub mod sleep_copy {
            pub enum First {
                Now,
            }
        }
    }
    pub mod shown_list {
        use super::list::{
            layered::{Again, Window},
            sleep_copy::First,
        };
        use crate::app::{epub::children::list::HeaderSample, note, presentation_source::*, App};
        use core::ffi::c_void;
        use xp_ui::scene::Command;
        pub trait Describe {
            /// None refuses the picture.
            const KNOWN: bool;
        }
        #[repr(C)]
        pub struct ShownList {
            pub source: Source,
            pub count: u16,
            pub rest: [usize; 4],
        }
        impl ShownList {
            pub fn commands(&self) -> u16 {
                self.count
            }
        }
        pub struct Update(pub u16);
        impl Update {
            pub unsafe fn finish(self, slot: *mut ShownList, source: Source, _: &str) {
                note("finish");
                slot.write(ShownList {
                    source,
                    count: self.0,
                    rest: [0; 4],
                });
            }
        }
        pub unsafe fn install<T: Describe>(
            _: &'static App,
            commands: &[Command],
            _: &mut T,
            _: Option<HeaderSample>,
            window: Window,
        ) -> Option<Update> {
            note(match window {
                Window::None => "install",
                Window::Popups => "install(popups)",
            });
            T::KNOWN.then_some(Update(commands.len() as u16))
        }
        pub unsafe fn again<T: Describe>(
            _: &'static App,
            commands: &[Command],
            _: &mut T,
            shown: &mut ShownList,
        ) -> Option<Again> {
            assert_eq!(commands.len(), shown.count.into());
            note("again");
            T::KNOWN.then_some(Again)
        }
        pub unsafe fn lend(
            _: Again,
            _: &mut ShownList,
            visit: Use,
            _: *mut c_void,
            out: *mut c_void,
        ) -> bool {
            assert_eq!(visit.is_some(), out.is_null());
            note("lend");
            true
        }
        pub unsafe fn copy<T: Describe>(
            _: &'static App,
            _: &[Command],
            _: &mut T,
            _: &ShownList,
            _: First,
            out: *mut c_void,
        ) -> bool {
            assert!(!out.is_null());
            note("copy");
            T::KNOWN
        }
    }
}
