// The runner includes the shipping event definitions, using valid discriminants only.
extern crate self as xp_ui;
include!("events.rs");
mod net_log;
use core::ffi::{c_char, c_void, CStr};
use net_log::*;

#[no_mangle]
unsafe extern "C" fn run_case(
    family: u32,
    i: u32,
    x: *const c_char,
    y: *const c_char,
    a: usize,
    b: usize,
    c: usize,
    _: *mut c_void,
) {
    let left = CStr::from_ptr(x);
    let u = &left.to_bytes()[..a % 5];
    let v = &CStr::from_ptr(y).to_bytes()[..b % 5];
    let n = a as u32;
    match family {
        0 => life(lifecycle_event(i), n),
        1 => file(file_event(i), u, v),
        2 => upload(upload_event(i), u, v, a, b, c),
        3 if i != 2 => config(config_event(i), a, u),
        4 => plugin(
            match i {
                0 => Plugin::Rejected,
                1 => Plugin::Served,
                _ => Plugin::JsonOom,
            },
            u,
            v,
        ),
        5 => fetch(
            fetch_event(i),
            a,
            b as u32,
            left,
            c != 0,
            c"U".as_ptr().cast(),
        ),
        6 => job(job_event(i), n, u, v),
        7 if i != 14 => font(font_event(i), u, v, a, c != 0),
        8 => http(http_event(i), x.cast(), y.cast(), a, b),
        9 => wifi(wifi_event(i), x.cast(), u.len(), n),
        10 => {
            let e = match i {
                5 => License::LicenseFailed,
                6 => License::Fulfill,
                7 => License::UnlockFailed,
                12 => License::Keygen,
                13 => License::Enroll,
                14 => License::Identity,
                15 => License::Enrolled,
                18 => License::WrapFailed,
                _ => return,
            };
            license(e, x, y, n as i32)
        }
        11 => {
            transport(a != 0);
            crypto(left);
            activity(left, n);
            denied(x, b != 0);
            restore_error(x);
            finished(x.cast(), a != 0, b != 0);
            scroll(n as i32, b as u16);
            scene_error(c != 0);
            truncated();
            mkdir_failed(x);
            not_epub(n);
            downloading(x, y);
            move_failed(x);
            details_memory();
            cover_heap();
            cover_failed(n as i32);
            tokens_failed(x);
            cache_failed(x);
            cache_checked(x);
            connected();
        }
        _ => {}
    }
}
