#![allow(unsafe_code)]
//! Buffered selector resources. RenderLock keeps the frozen state and page live
//! until the scene has been published and the font frame ended.
use crate::{app, font_runtime, page_render::direct};
use core::{ffi::c_void, mem::MaybeUninit, ptr, slice};
use xp_core::{
    glyph::{Clip, GlyphTarget},
    i18n::ids::{STR_BOOKMARK_OPTION, STR_CLIP, STR_LOOKUP},
};
use xp_ui::{
    dictionary::{
        ffi::selection_paint,
        selection::{Layout, State, Word},
        view,
    },
    ffi::Paint,
    scene::{Command, Rect},
};

#[repr(C)]
struct Frame<'a> {
    state: &'a State,
    layout: &'a Layout,
    words: *const Word,
    count: u32,
    bytes: *const u8,
    len: usize,
    font: i32,
    x: i32,
    y: i32,
    prewarmed: bool,
}

fn action(handle: u32) -> Option<u16> {
    [STR_LOOKUP, STR_CLIP, STR_BOOKMARK_OPTION]
        .get(handle.checked_sub(view::LOOKUP)? as usize)
        .copied()
}

unsafe extern "C" fn valid(_: *mut c_void, handle: u32, generation: u32) -> u8 {
    u8::from(
        generation == 1
            && (matches!(handle, view::PAGE | view::SELECTION | view::FOOTER)
                || action(handle).is_some()),
    )
}

// Take a fresh target on each pass. Incremental paints can clip the page
// more narrowly than the safe area without changing the renderer's clip.
#[inline(never)]
unsafe fn page(frame: &mut Frame, clip: Clip) {
    let mut target = MaybeUninit::uninit();
    direct::xp_native_render_target(target.as_mut_ptr());
    let target = target.assume_init_mut();
    let fonts = target.fonts;
    let request = direct::Request {
        font: frame.font,
        x: frame.x,
        y: frame.y,
        mode: 0,
        plan: ptr::null_mut(),
        bounds: ptr::null_mut(),
        count: 0,
        prepare: 0,
        dither_images: 0,
    };
    let bytes = slice::from_raw_parts(frame.bytes, frame.len);
    let pass = |target: &mut direct::Target| {
        target.glyphs.clip = clip;
        target.glyphs.scanning = font_runtime::scanning(fonts);
        let status = direct::paint(bytes, target, &request);
        if status != 0 {
            if let Some(app) = app::app() {
                super::super::render::log_page_status(app.epub, status);
            }
        }
    };
    font_runtime::begin(fonts);
    frame.prewarmed = true;
    pass(target);
    font_runtime::finish(fonts);
    direct::xp_native_render_target(target);
    pass(target);
}

unsafe extern "C" fn draw(
    context: *mut c_void,
    target: *const GlyphTarget,
    command: *const Command,
    rect: Rect,
) {
    let frame = &mut *context.cast::<Frame>();
    let clip = Clip {
        left: rect.x.into(),
        top: rect.y.into(),
        right: i32::from(rect.x) + i32::from(rect.w),
        bottom: i32::from(rect.y) + i32::from(rect.h),
    };
    match (*command).resource {
        view::PAGE => page(frame, clip),
        view::SELECTION => {
            let mut band = target.read();
            band.clip = clip;
            if selection_paint(frame.state, frame.words, frame.count, frame.layout, &band) == 0 {
                let Some(app) = app::app() else { return };
                app.epub.log_line(
                    1,
                    app::abi::Text::from_bytes(b"RUI"),
                    app::abi::Text::from_bytes(b"Invalid selection span"),
                );
            }
        }
        handle => {
            let Some(app) = app::app() else { return };
            if handle == view::FOOTER {
                super::selection_scene::footer(app.resources, frame.state);
            } else if let Some(id) = action(handle) {
                app.resources
                    .draw_text(command, rect, app.resources.translate(id));
            }
        }
    }
}

#[no_mangle]
unsafe extern "C" fn xp_ui_selection_resources(frame: *mut Frame) -> Paint {
    Paint {
        context: frame.cast(),
        clear: None,
        text: None,
        resource_valid: Some(valid),
        resource: Some(draw),
    }
}

#[cfg(all(target_os = "none", not(feature = "app-test")))]
pub(super) unsafe fn present(
    owner: super::selection_render::Source,
    loan: &super::selection_render::Frame,
    scene: &xp_ui::ffi::SceneView,
    resources: &app::abi::Resources,
) -> bool {
    let mut frame = Frame {
        state: &*loan.state,
        layout: &*loan.layout,
        words: loan.words,
        count: loan.count,
        bytes: loan.bytes,
        len: loan.len,
        font: loan.font,
        x: loan.left + (*loan.next).offset_x,
        y: loan.top + (*loan.next).offset_y,
        prewarmed: false,
    };
    let paint = xp_ui_selection_resources(&mut frame);
    let complete = app::scene::paint(resources, scene, &paint) != 0;
    if complete {
        super::selection_render::commit(owner, scene.refresh);
    } else {
        app::app().unwrap().epub.log_line(
            1,
            app::abi::Text::from_bytes(b"RUI"),
            app::abi::Text::from_bytes(b"Invalid scene in ClipSelection"),
        );
    }
    if frame.prewarmed {
        font_runtime::end(resources.font_owner.get().cast());
    }
    complete
}
