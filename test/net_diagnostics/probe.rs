// SAFETY(unsafe_code): write case separators through the same C stream as the native logger.
// The runner includes the shipping event definitions, using valid discriminants only.
extern crate self as xp_ui;
include!("events.rs");
mod net_log;
unsafe extern "C" {
    safe fn marker(n: u32, family: u32, i: u32);
}
fn main() {
    let mut state = 73u32;
    for n in 0..24 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let (a, b) = match n {
            0 => (0, 0),
            1 => (u32::MAX, 3),
            _ => (state, state >> 7),
        };
        for (family, limit) in [27, 17, 24, 12, 3, 3, 5, 15, 18, 13, 19, 1]
            .into_iter()
            .enumerate()
        {
            for i in 0..limit {
                marker(n, family as u32, i);
                run_case(family, i, a as usize, b as usize, n as usize % 7);
            }
        }
    }
}
use net_log::*;
fn run_case(family: usize, i: u32, a: usize, b: usize, c: usize) {
    let left = c"AB%Z";
    let right = c"yxwv";
    let (x, y) = (left.as_ptr(), right.as_ptr());
    let u = &left.to_bytes()[..a % 5];
    let v = &right.to_bytes()[..b % 5];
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
                5 => OpdsEvent::LicenseFailed,
                6 => OpdsEvent::Fulfill,
                7 => OpdsEvent::UnlockFailed,
                12 => OpdsEvent::Keygen,
                13 => OpdsEvent::Enroll,
                14 => OpdsEvent::Identity,
                15 => OpdsEvent::Enrolled,
                18 => OpdsEvent::WrapFailed,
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
