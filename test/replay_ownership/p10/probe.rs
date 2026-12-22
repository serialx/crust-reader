// Single-threaded activity double. The C++ reference changes the active
// receipt and checks release counts independently of the operation table.
mod app {
    use std::{
        ffi::c_void,
        mem::MaybeUninit,
        ptr::{self, NonNull},
    };
    mod list {
        use super::*;
        include!(concat!(env!("OUT_DIR"), "/list.rs"));
        pub(super) fn target() -> Page {
            Page {
                glyphs: Glyphs {
                    orientation: unsafe { angle() },
                },
            }
        }
    }
    use list::{Operations, Replay, Rows, Use};
    include!(concat!(env!("OUT_DIR"), "/replay.rs"));

    extern "C" {
        fn angle() -> u8;
        fn rotate(o: u8);
        fn failure() -> u8;
        fn dropped();
        fn freeze(binding: *mut c_void);
    }
    struct Page {
        glyphs: Glyphs,
    }
    struct Glyphs {
        orientation: u8,
    }
    struct BandGeometry {
        height: usize,
        stride: usize,
    }
    impl BandGeometry {
        fn current() -> Self {
            Self {
                height: 528,
                stride: 99,
            }
        }
    }
    struct App {
        navigation: Navigation,
        epub: Leaves,
    }
    struct Leaves {
        render_orientation: unsafe extern "C" fn(u8),
    }
    struct Navigation;
    struct Keyboard {
        object: NonNull<c_void>,
    }
    enum Target {
        Keyboard(NonNull<Keyboard>),
        Home,
    }
    static mut ACTIVE: Option<NonNull<Keyboard>> = None;
    impl Navigation {
        fn current(&self) -> Option<Target> {
            if unsafe { failure() } == 7 {
                return Some(Target::Home);
            }
            unsafe { ACTIVE.map(Target::Keyboard) }
        }
    }
    fn app() -> Option<&'static App> {
        Some(&App {
            navigation: Navigation,
            epub: Leaves {
                render_orientation: rotate,
            },
        })
    }
    struct NativeMemory;
    struct KeyboardImage<T>(T);
    impl<T> Drop for KeyboardImage<T> {
        fn drop(&mut self) {
            unsafe { dropped() }
        }
    }
    impl Keyboard {
        fn host(&self) -> &Self {
            self
        }
        fn last_image(&self) -> Option<Box<KeyboardImage<NativeMemory>>> {
            (unsafe { failure() } != 2).then(|| Box::new(KeyboardImage(NativeMemory)))
        }
    }
    unsafe fn allocate<T>(init: impl FnOnce(*mut T)) -> Option<Box<T>> {
        if failure() == 1 {
            return None;
        }
        let mut owner = Box::<T>::new_uninit();
        init(owner.as_mut_ptr());
        Some(owner.assume_init())
    }
    unsafe fn rebuild(_: &App, _: &KeyboardImage<NativeMemory>, binding: &mut Binding) -> bool {
        freeze(ptr::from_mut(binding).cast());
        !(*binding.pixels).operations.is_null()
    }
    #[no_mangle]
    unsafe extern "C" fn exercise(slot: Raw, valid: bool, visit: Use, out: Raw) -> bool {
        let mut other = [0u32; 13];
        let mut keyboard = Keyboard {
            object: if failure() == 8 {
                NonNull::from(&mut other).cast()
            } else {
                NonNull::new(slot).unwrap()
            },
        };
        ACTIVE = valid.then(|| NonNull::from(&mut keyboard));
        let ok = (Binding::new(slot).replay)(slot, visit, ptr::null_mut(), out, true);
        ACTIVE = None;
        ok
    }
}
