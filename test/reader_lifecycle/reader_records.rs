// SAFETY(unsafe_code): The host driver gives the extracted product methods matching C records with writable outputs and borrows font bytes only during lookup.
// Host bindings for the shipping methods emitted by test_reader_records.py.
#![allow(dead_code)]
extern crate self as xp_ui;
use probe::{ble, live_settings, settings};

mod probe {
    use abi::{XpEpubLeaves, XpEpubRenderSpec, XpEpubSettings};
    use core::cell::RefCell;
    include!(concat!(env!("OUT_DIR"), "/methods.rs"));

    #[derive(Clone, Copy)]
    struct FontOwner;
    impl FontOwner {
        fn get(self) -> *mut u8 {
            core::ptr::null_mut()
        }
    }
    const BUILTIN_FONT_IDS: [i32; 4] = [101, 205, 309, 413];

    extern "C" {
        fn orientation(value: u8);
        fn reload();
        fn touch_input(controls: u8, next: u8, previous: u8);
        fn event(code: u8);
        fn exercise(
            set_byte: extern "C" fn(u8, u8),
            rotate: extern "C" fn(u8, u8),
            apply_text: extern "C" fn(),
            bluetooth: extern "C" fn(),
        );
    }
    static LEAVES: XpEpubLeaves = XpEpubLeaves {
        render_orientation: orientation,
        fonts_ensure_loaded: reload,
    };
    struct App {
        resources: Resources,
        epub: &'static XpEpubLeaves,
    }
    impl App {
        fn go_home(&self, _: u8, _: bool) {
            unsafe { event(b'H') }
        }
        fn open_control_center(&self, _: bool, _: bool, _: Option<u8>) {
            unsafe { event(b'P') }
        }
    }
    struct Resources {
        font_owner: FontOwner,
    }
    struct State {
        orientation: u8,
    }
    struct Reader {
        leaves: &'static XpEpubLeaves,
        resources: Resources,
        state: RefCell<State>,
    }
    struct Access;
    impl Drop for Access {
        fn drop(&mut self) {
            unsafe { event(b']') }
        }
    }
    impl Reader {
        fn ensure_fonts(&self) {
            unsafe { reload() };
        }
        fn new(orientation: u8) -> Self {
            Self {
                leaves: &LEAVES,
                resources: Resources {
                    font_owner: FontOwner,
                },
                state: RefCell::new(State { orientation }),
            }
        }
        fn model<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
            f(&mut self.state.borrow_mut())
        }
        fn lock_resources(&self) -> Access {
            unsafe { event(b'[') }
            Access
        }
        fn cache_current_position(&self, _: &Access) {
            unsafe { event(b'C') }
        }
        fn drop_section(&self, _: &Access) {
            unsafe { event(b'D') }
        }
    }
    impl XpEpubLeaves {
        fn radio_switch_off(&self) {
            unsafe { event(b'-') }
        }
        fn radio_request_connect(&self) {
            unsafe { event(b'+') }
        }
    }

    #[no_mangle]
    unsafe extern "C" fn sample(out: *mut XpEpubSettings, resolve: bool) {
        out.write(Reader::new(0).settings(resolve));
    }
    #[no_mangle]
    unsafe extern "C" fn spec(out: *mut XpEpubRenderSpec, width: u16, height: u16) {
        LEAVES.settings_render_spec(FontOwner, width, height, out);
    }
    #[no_mangle]
    extern "C" fn test_settings() {
        // SAFETY: the host driver uses these matching callbacks synchronously.
        unsafe { exercise(set_byte, rotate, apply_text, bluetooth) };
    }

    extern "C" fn set_byte(slot: u8, value: u8) {
        match slot {
            0 => LEAVES.settings_orientation(value),
            1 => LEAVES.settings_font_size(value),
            2 => LEAVES.settings_line_spacing(value),
            3 => LEAVES.settings_alignment(value),
            4 => LEAVES.settings_focus_reading(value),
            5 => LEAVES.settings_inversion(value),
            6 => LEAVES.settings_ble_enabled(value),
            _ => unreachable!(),
        }
    }
    #[no_mangle]
    extern "C" fn initial() {
        Reader::new(0).apply_initial_orientation();
    }
    #[no_mangle]
    extern "C" fn definition(home: bool, panel: bool) {
        App {
            epub: &LEAVES,
            resources: Resources {
                font_owner: FontOwner,
            },
        }
        .input(home, panel);
    }
    extern "C" fn rotate(current: u8, desired: u8) {
        let reader = Reader::new(current);
        reader.apply_orientation(desired);
        assert_eq!(reader.state.borrow().orientation, desired);
    }
    extern "C" fn apply_text() {
        Reader::new(0).apply_text_settings();
    }
    extern "C" fn bluetooth() {
        Reader::new(0).toggle_menu_bluetooth();
    }
}

mod font_sd {
    pub mod catalog {
        extern "C" {
            fn lookup(family: *const u8, len: usize) -> i32;
        }
        pub fn loaded_id(_: *mut (), family: &[u8]) -> i32 {
            unsafe { lookup(family.as_ptr(), family.len()) }
        }
    }
}
