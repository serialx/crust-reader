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
) -> bool {
    let cmd = Command {
        rect,
        style: 1,
        ..Default::default()
    };
    let mut reading = None;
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
    }
    xp_ui_plan_ready(&*plan)
}
