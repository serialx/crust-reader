use super::{abi, ffi, utility::*, App, Command};
use crate::app::{header, icons, scene};
use core::ffi::c_void;
use xp_core::{glyph::GlyphTarget, i18n::ids};
use xp_ui::scene::Rect;

extern "C" {
    static XP_PANEL_ICONS: [*const u8; 8];
}

struct Frame<'a> {
    resources: &'a abi::Resources,
    state: &'a State,
}

unsafe extern "C" fn valid(_: *mut c_void, h: u32, g: u32) -> u8 {
    u8::from(
        g == 1
            && matches!(
                h,
                BRIGHT_LABEL | WARM_LABEL | BRIGHT_VALUE | WARM_VALUE | MINUS | PLUS | BATTERY | SUN
                    ..=BLUETOOTH_OFF
            ),
    )
}

unsafe extern "C" fn resource(
    context: *mut c_void,
    target: *const GlyphTarget,
    command: *const Command,
    clip: Rect,
) {
    let frame = &*context.cast::<Frame>();
    let c = &*command;
    let mut buf = [0u8; 8];
    let text = match c.resource {
        BATTERY => return header::home(c.rect, None),
        SUN..=BLUETOOTH_OFF => {
            let bits = XP_PANEL_ICONS[(c.resource - SUN) as usize];
            let size = if c.resource == ORIENTATION_ICON {
                24
            } else {
                32
            };
            return icons::panel(target, bits, size, c, clip);
        }
        BRIGHT_LABEL => frame.resources.translate(ids::STR_BRIGHTNESS),
        WARM_LABEL => frame.resources.translate(ids::STR_WARMTH),
        MINUS => abi::Text::from_terminated(b"-\0"),
        PLUS => abi::Text::from_terminated(b"+\0"),
        BRIGHT_VALUE | WARM_VALUE => {
            let percent = if c.resource == BRIGHT_VALUE {
                frame.state.brightness
            } else {
                frame.state.warmth
            };
            owner::format_number(&mut buf, b"%u%%", i32::from(percent));
            abi::Text::from_terminated(
                core::ffi::CStr::from_ptr(buf.as_ptr().cast()).to_bytes_with_nul(),
            )
        }
        _ => return,
    };
    frame.resources.draw_text(c, clip, text);
}

pub(super) unsafe fn paint(app: &App, state: &State, view: &ffi::SceneView) -> bool {
    let mut frame = Frame {
        resources: app.resources,
        state,
    };
    let resources = ffi::Paint {
        context: core::ptr::from_mut(&mut frame).cast(),
        clear: None,
        text: None,
        resource_valid: Some(valid),
        resource: Some(resource),
    };
    scene::paint(app.resources, view, &resources) != 0
}
