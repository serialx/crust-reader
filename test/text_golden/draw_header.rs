// SAFETY(unsafe_code): The host fixture owns the services and title strings until both synchronous header recordings finish.
// Host entry for the firmware list header. The fixture owns all services and
// null-terminated strings until both recordings have consumed the same sample.
use super::{abi, text_paint};
use crate::ui_plan::{xp_ui_plan_image, xp_ui_plan_ready, Image, Plan};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use xp_core::glyph::Clip;
use xp_ui::{
    reader_chrome::hits::Control,
    scene::{Command, Rect},
};

#[path = "stable_owner.rs"]
mod stable_owner;
struct Bindings {
    resources: &'static abi::Resources,
}
extern "C" {
    fn draw_services() -> &'static abi::Resources;
}
unsafe fn bindings() -> Option<Bindings> {
    Some(Bindings {
        resources: draw_services(),
    })
}

#[no_mangle]
unsafe extern "C" fn draw_header(
    plan: *mut Plan,
    rect: Rect,
    title: *const u8,
    library: bool,
    supplied: bool,
    controls: &mut [Rect; 3],
) -> bool {
    let cmd = Command {
        rect,
        style: if supplied { 7 } else { 1 },
        ..Default::default()
    };
    let mut reading = supplied.then_some(HeaderSample {
        percentage: 42,
        charging: 0,
        clock: *b"09:55\0\0\0\0\0",
    });
    let mut hits = HeaderHits {
        controls: Default::default(),
        count: 0,
        scratch: MaybeUninit::uninit(),
    };
    for first in [true, false] {
        let source = if library {
            Source::Library(&mut hits, first)
        } else {
            Source::List
        };
        if !header(
            plan,
            &cmd,
            rect,
            &Header::titled(title),
            &mut reading,
            source,
        ) {
            return false;
        }
        if library {
            let sample = reading.as_ref().unwrap();
            assert_eq!(sample.percentage, if supplied { 42 } else { 63 });
            assert_eq!(
                &sample.clock[..5],
                if supplied { b"09:55" } else { b"12:34" }
            );
            if first {
                assert_eq!(hits.count, if supplied { 3 } else { 1 });
                for ((slot, action), out) in hits.controls[..hits.count as usize]
                    .iter()
                    .zip([6, 4, 5])
                    .zip(controls.iter_mut())
                {
                    assert_eq!(slot.action, action);
                    *out = slot.rect;
                }
                // A second recording must leave the first pass in charge.
                hits.count = 0;
            } else {
                assert_eq!(hits.count, 0);
            }
        }
    }
    xp_ui_plan_ready(&*plan)
}

// The same locked drawing leaves, with a host-owned target and caller scratch.
#[no_mangle]
unsafe extern "C" fn draw_measure(
    out: &mut xp_ui::header::passive::Measured,
    title: *const u8,
    trailing: *const u8,
    percent: *const u8,
    clock: *const u8,
    theme: bool,
    clip: Rect,
) {
    xp_native_header_measure(out, title, trailing, percent, clock, theme, clip);
}

#[no_mangle]
unsafe extern "C" fn draw_actions(
    back: Rect,
    search: Rect,
    refresh: Rect,
    library: bool,
    record: bool,
) {
    xp_native_header_actions(back, search, refresh, library, record);
}

#[no_mangle]
unsafe extern "C" fn draw_home_art(r: Rect, black: bool) {
    let mut page = MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
    let g = &page.assume_init_ref().glyphs;
    artwork(g, r, Art::Mask);
    artwork(g, r, Art::Ribbon(black));
    let icon = Rect {
        x: r.x + 3,
        y: r.y + 2,
        w: 32,
        h: 32,
    };
    artwork(g, icon, Art::Icon(6));
}
