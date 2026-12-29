// SAFETY(unsafe_code): The file and the save buffers belong to this test thread.
// Only the real settings codec borrows them, synchronously, until save end or close.
use crate::{
    settings::{self, wire},
    SettingsSpan,
};
use core::{
    cell::{Cell, RefCell},
    ffi::c_void,
    mem::MaybeUninit,
};
use crust_app::settings::store::{schema::fact, values::BYTES};

#[repr(align(4))]
struct Backing([u8; BYTES + 1]);

thread_local! {
    // One permanent store per test thread, first byte at address 1 mod 4.
    // table::live returns a static view. The backing must outlive the visits.
    static RECORD: *mut u8 = Box::leak(Box::new(Backing([0; BYTES + 1]))).0.as_mut_ptr().wrapping_add(1);
    static FILE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static FAIL: Cell<bool> = const { Cell::new(false) };
}
#[no_mangle]
extern "C" fn xp_settings_record() -> *mut u8 {
    RECORD.with(|p| *p)
}

#[repr(C)]
struct Probes([bool; fact::NATIVE as usize]);
#[no_mangle]
extern "C" fn xp_settings_board() -> Probes {
    // Save.cpp SAVE_FACTS and StoreTestBoard.h, non-touch.
    use fact::*;
    let mut p = Probes([false; NATIVE as usize]);
    for key in [
        DOUBLE_CLICK,
        COVER_GRID,
        FRONT_KEYS,
        FADING_FIX,
        LIGHT_BUILD,
        WARM_BUILD,
        HAPTIC_BUILD,
        SLIDE_BUILD,
        LIGHT,
    ] {
        p.0[key as usize] = true;
    }
    p
}
#[no_mangle]
extern "C" fn xp_settings_plugins_begin(_: *mut c_void, _: *const u8, _: *mut u8) {
    unreachable!()
}
#[no_mangle]
extern "C" fn xp_settings_plugins_end(_: *mut c_void) {
    unreachable!()
}

// Native save ABI. The temporary string lives in save.rs's aligned slot.
#[repr(C)]
struct Sink(
    *mut c_void,
    unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
);
#[repr(C)]
struct File(*mut c_void, unsafe extern "C" fn(*mut c_void, u32) -> bool);
unsafe extern "C" fn append(p: *mut c_void, bytes: *const u8, n: usize) -> bool {
    if n != 0 {
        (*p.cast::<Vec<u8>>()).extend_from_slice(core::slice::from_raw_parts(bytes, n));
    }
    true
}
unsafe extern "C" fn span(p: *mut c_void, n: usize) -> *mut u8 {
    let out = &mut *p.cast::<Vec<u8>>();
    let start = out.len();
    out.resize(start + n, 0);
    out.as_mut_ptr().add(start)
}
unsafe extern "C" fn persist(p: *mut c_void, op: u32) -> bool {
    match op {
        3 => {
            crate::event("mkdir:/.crosspoint");
            true
        }
        5 => {
            crate::event("writeFile:/.crosspoint/settings.json");
            if FAIL.get() {
                return false;
            }
            FILE.set((*p.cast::<Vec<u8>>()).clone());
            true
        }
        _ => unreachable!(),
    }
}
#[no_mangle]
unsafe extern "C" fn xp_settings_save_begin(
    p: *mut usize,
    sink: *mut wire::OutputSink,
    file: *mut settings::PersistOps,
) -> SettingsSpan {
    const {
        assert!(size_of::<Vec<u8>>() <= size_of::<[usize; 12]>());
        assert!(align_of::<Vec<u8>>() <= align_of::<usize>());
        assert!(size_of::<Sink>() == size_of::<wire::OutputSink>());
        assert!(align_of::<Sink>() == align_of::<wire::OutputSink>());
        assert!(size_of::<File>() == size_of::<settings::PersistOps>());
        assert!(align_of::<File>() == align_of::<settings::PersistOps>());
    }
    p.cast::<Vec<u8>>().write(Vec::new());
    sink.cast::<Sink>().write(Sink(p.cast(), append));
    file.cast::<File>().write(File(p.cast(), persist));
    span
}
#[no_mangle]
unsafe extern "C" fn xp_settings_save_end(p: *mut usize, ok: bool) {
    p.cast::<Vec<u8>>().drop_in_place();
    assert_eq!(ok, !FAIL.get());
}
pub fn reload() {
    FILE.with_borrow(|doc| unsafe {
        let mut context = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        let bytes = settings::Bytes {
            data: doc.as_ptr(),
            len: doc.len(),
        };
        assert_eq!(
            wire::xp_store_input(
                context.as_mut_ptr(),
                c"/.crosspoint/settings.json".as_ptr(),
                bytes,
                ops.as_mut_ptr()
            ),
            0
        );
        let migrate = settings::table::xp_settings_read(ops.as_ptr());
        wire::xp_store_input_close(context.as_mut_ptr());
        assert!(!migrate);
    });
}
pub fn begin(defaults: &str) {
    FILE.set(defaults.as_bytes().to_vec());
    FAIL.set(false);
    reload();
}
pub fn file() -> String {
    FILE.with_borrow(|v| String::from_utf8(v.clone()).unwrap())
}
pub fn fail_write() {
    FAIL.set(true)
}
