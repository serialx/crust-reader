#![allow(dead_code)]
use core::ffi::c_void;
#[path = "../../../rust/crates/xp-ffi/src/ble.rs"]
mod ble;
#[path = "../../../rust/crates/xp-ffi/src/json.rs"]
mod json;
#[path = "../../../rust/crates/xp-ffi/src/json_value.rs"]
mod json_value;
#[path = "../../../rust/crates/xp-ffi/src/saved_json.rs"]
mod saved_json;
#[path = "../../../rust/crates/xp-ffi/src/settings.rs"]
mod settings;
#[path = "../../../rust/crates/xp-ffi/src/i18n.rs"]
mod i18n;
// Settings can look for dictionary and plugin folders. The stores never do.
mod dictionary {
    pub mod registry {
        pub enum Registry {}
        impl Registry {
            pub fn discover(&self) -> bool {
                panic!("unexpected dictionary scan")
            }
        }
    }
}
mod plugin {
    pub struct Roots;
    #[allow(non_upper_case_globals)]
    pub static xp_plugin_roots: Roots = Roots;
    pub mod scan_oracle {
        pub enum Locations {}
        pub unsafe fn xp_plugin_scan(_: *const Locations, _: bool) -> bool {
            panic!("unexpected plugin scan")
        }
    }
}
mod sleep_files;
mod app {
    pub mod abi {
        pub struct Resources;
        impl Resources {
            pub fn sleep_loading() {
                panic!("unexpected sleep join")
            }
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn xp_crc32(bytes: *const u8, len: usize) -> u32 {
    let _ = (bytes, len);
    panic!("recents/state must not call credential CRC")
}
#[derive(Clone, Copy)]
struct Runtime {
    sleep_enter: unsafe extern "C" fn(bool, *mut usize, u8) -> bool,
}
impl Runtime {
    fn frontlight_set(&self, value: u8) {
        assert_eq!(value, 0);
    }
}
mod exchange {
    pub fn sleep(runtime:super::Runtime, timeout:bool, start:u8, release:u8) {
        let mut slot=0;
        unsafe {
            if (runtime.sleep_enter)(timeout,&mut slot,start) {
                (runtime.sleep_enter)(timeout,&mut slot,release);
            }
        }
    }
}
struct App {
    runtime: Runtime,
}
impl App {
    fn prepare_sleep_sync(&self) {
        unsafe { prepare_sleep_sync() };
    }
}
extern "C" {
    fn prepare_sleep_sync();
    fn record_sleep_event();
}
unsafe fn sleep_events(app: &App, timeout: bool, entry: *mut usize) {
    extern "C" {
        fn before_sleep();
    }
    record_sleep_event();
    assert!((app.runtime.sleep_enter)(
        timeout,
        entry,
        SleepPhase::Join as u8
    ));
    before_sleep();
}
include!(env!("SLEEP_DRIVER"));
#[no_mangle]
pub extern "C" fn test_sleep(
    sleep_enter: unsafe extern "C" fn(bool, *mut usize, u8) -> bool,
    timeout: bool,
) {
    sleep(
        &App {
            runtime: Runtime { sleep_enter },
        },
        timeout,
    );
}

mod app_abi {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Text {
        pub data: *const u8,
        pub len: usize,
    }
    impl Text {
        pub unsafe fn bytes<'a>(self) -> Option<&'a [u8]> {
            if self.len == 0 {
                Some(&[])
            } else if self.data.is_null() {
                None
            } else {
                Some(unsafe { core::slice::from_raw_parts(self.data, self.len) })
            }
        }
    }
    #[repr(C)]
    pub struct Book {
        pub path: Text,
        pub title: Text,
        pub author: Text,
        pub cover: Text,
    }
    #[repr(C)]
    pub struct Resources {
        pub path_exists: unsafe extern "C" fn(Text) -> u8,
    }
}
mod abi {
    use super::*;
    #[repr(C)]
    pub struct XpEpubLeaves {
        pub store_document: unsafe extern "C" fn(
            u8,
            *mut c_void,
            *mut settings::wire::OutputSink,
            *mut settings::PersistOps,
            *mut settings::State,
        ),
        pub log: unsafe extern "C" fn(u8, app_abi::Text, app_abi::Text),
    }
}
mod book_owner {
    pub mod log {
        pub fn with_tail(
            leaves: &super::super::abi::XpEpubLeaves,
            severity: u8,
            origin: &[u8],
            args: core::fmt::Arguments<'_>,
            tail: &[&[u8]],
        ) {
            let mut text = args.to_string().into_bytes();
            for part in tail {
                text.extend_from_slice(part);
            }
            unsafe {
                (leaves.log)(
                    severity,
                    crate::app_abi::Text {
                        data: origin.as_ptr(),
                        len: origin.len(),
                    },
                    crate::app_abi::Text {
                        data: text.as_ptr(),
                        len: text.len(),
                    },
                )
            };
        }
    }
}
#[path = "../../../rust/crates/xp-ffi/src/app/epub/stores.rs"]
mod stores;
#[no_mangle]
pub unsafe extern "C" fn r3_store_call(
    leaves: *const abi::XpEpubLeaves,
    resources: *const app_abi::Resources,
    operation: u8,
    args: *const app_abi::Book,
) -> bool {
    let leaves = unsafe { &*leaves };
    match operation {
        0 => unsafe {
            stores::save_state(leaves);
            true
        },
        1 => unsafe {
            stores::add(leaves, &*resources, &*args);
            true
        },
        2 => unsafe { stores::remove(leaves, (*args).path) },
        3 => unsafe {
            stores::update_path(
                leaves,
                (*args).path,
                (*args).title,
                (*args).author,
                (*args).cover,
            );
            true
        },
        _ => panic!("unknown operation"),
    }
}
