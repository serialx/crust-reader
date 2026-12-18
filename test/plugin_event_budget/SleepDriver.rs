// Compile the shipping sleep driver with strict network callbacks. The plugin
// suite separately exercises the encoder, outbox and transport.
#![no_std]
use core::ffi::c_void;

mod abi {
    pub struct Screenshot {
        pub reader_type: u8,
        pub progress_percent: i32,
        pub end_progress_percent: i32,
    }
}
const EMPTY_SCREENSHOT: abi::Screenshot = abi::Screenshot {
    reader_type: 0,
    progress_percent: 0,
    end_progress_percent: 0,
};
unsafe fn screenshot_info(
    sink: unsafe extern "C" fn(*mut c_void, *const abi::Screenshot),
    ctx: *mut c_void,
) {
    sink(ctx, &EMPTY_SCREENSHOT);
}
mod settings {
    pub mod save {
        pub fn save_sleep_state() {}
    }
}
mod plugin {
    pub mod drain {
        extern "C" {
            pub fn wants_connect() -> bool;
            pub fn before_sleep();
        }
    }
}
struct Leaves {
    wifi_connected: unsafe extern "C" fn() -> u8,
    sleep_enter: unsafe extern "C" fn(bool, *mut usize, u8) -> bool,
}
impl Leaves {
    fn frontlight_set(&self, _: u8) {}
    fn prepare_sleep(&self, _: &App) {}
    fn emit_sleep(&self, _: Option<(i32, i32)>) {}
}
struct App<'a> {
    epub: &'a Leaves,
    navigation: &'a Leaves,
    runtime: &'a Leaves,
}
impl App<'_> {
    fn prepare_sleep_sync(&self) {
        extern "C" {
            fn prepare_sleep_sync();
        }
        unsafe { prepare_sleep_sync() };
    }
}
mod exchange {
    pub fn sleep(runtime:&super::Leaves, timeout:bool, start:u8, release:u8) {
        let mut slot=0;
        unsafe {
            if (runtime.sleep_enter)(timeout,&mut slot,start) {
                (runtime.sleep_enter)(timeout,&mut slot,release);
            }
        }
    }
}
mod driver {
    use super::*;
    include!(env!("SLEEP_DRIVER"));

    #[no_mangle]
    pub extern "C" fn run_sleep(
        wifi_connected: unsafe extern "C" fn() -> u8,
        sleep_enter: unsafe extern "C" fn(bool, *mut usize, u8) -> bool,
    ) {
        let leaves = Leaves {
            wifi_connected,
            sleep_enter,
        };
        sleep(
            &App {
                epub: &leaves,
                navigation: &leaves,
                runtime: &leaves,
            },
            false,
        );
    }
}
