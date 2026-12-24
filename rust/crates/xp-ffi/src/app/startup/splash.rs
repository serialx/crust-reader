//! Boot publishes a renderer-owned recipe only after dropping its upload.
//! Recovery builds a fresh portrait plan and restores the angle before delivery.
use super::*;
use crate::{
    app::{
        scene::list,
        text_paint::{self, XP_APP_TEXT_FACTS},
    },
    page_render::direct::xp_native_render_target,
    ui_plan::{self, Image, Plan, Recorder},
};
use xp_core::glyph::Clip;
use xp_ui::scene::Rect;
#[cfg(not(feature = "simple-band-compare"))]
use xp_ui::scene::Scene;

extern "C" {
    fn xp_native_splash_logo() -> *const u8;
    #[cfg(not(feature = "simple-band-compare"))]
    fn xp_native_splash_publish(replay: list::Replay);
}

#[cfg(not(feature = "simple-band-compare"))]
pub(super) unsafe fn boot(app: &App, scene: &Scene<'_>, labels: &Labels) {
    if list::present(app, scene, &recorder(labels)).is_none() {
        (XP_STARTUP.failed)()
    }
    xp_native_splash_publish(xp_splash_replay);
}

// The native renderer is stable until shutdown. The lock serializes the
// orientation loan, plan preparation and the synchronous visitor.
#[no_mangle]
pub(in crate::app) unsafe extern "C" fn xp_splash_replay(
    owner: *mut c_void,
    visit: list::Use,
    context: *mut c_void,
    out: *mut c_void,
    _repeat: bool,
) -> bool {
    if visit.is_some() != out.is_null() {
        return false;
    }
    let Some(app) = crate::app::app() else {
        return false;
    };
    let page = list::target();
    if owner != page.native {
        return false;
    }
    (app.epub.render_orientation)(0);
    let frozen = portrait(app);
    (app.epub.render_orientation)(page.glyphs.orientation);
    let Some(frozen) = frozen else { return false };
    list::deliver(frozen, visit, context, out, true);
    true
}

#[inline(never)]
unsafe fn portrait(app: &App) -> Option<list::FrozenOwner> {
    let mut commands = [Command::default(); 5];
    let labels = splash_labels(app);
    let scene = build(app, layout(app, view::SPLASH), &mut commands, &labels)?;
    list::freeze(app, &scene, &recorder(&labels))
}

// These callbacks stay within Rust's synchronous scene recorder.
fn recorder(labels: &Labels) -> Recorder {
    Recorder {
        context: ptr::from_ref(labels).cast_mut().cast(),
        valid: Some(check),
        resource: Some(record),
        preview: ptr::null_mut(),
    }
}
unsafe extern "C" fn check(_: *mut c_void, h: u32, generation: u32) -> bool {
    generation == 1 && matches!(h, view::LOGO | view::VERSION..=view::SUBTITLE)
}

unsafe extern "C" fn record(
    context: *mut c_void,
    plan: *mut Plan,
    c: &Command,
    clip: Rect,
    _text: *const u8,
    _len: usize,
) -> bool {
    let mut page = MaybeUninit::uninit();
    let cache = xp_native_render_target(page.as_mut_ptr()) != 0;
    let page = page.assume_init_mut();
    let t = &mut page.glyphs;
    if c.resource == view::LOGO {
        // Logo120 is already in physical row order. Rotate only its origin.
        let mut r = c.rect;
        let (w, h) = (t.width as i16, t.height as i16);
        (r.x, r.y) = match t.orientation {
            0 => (r.y, h - r.x - r.h),
            1 => (w - r.x - r.w, h - r.y - r.h),
            2 => (w - r.y - r.w, r.x),
            _ => (r.x, r.y),
        };
        if r.x >= 0 && r.y >= 0 && r.w > 0 && r.h > 0 {
            let bits = xp_native_splash_logo();
            let image = Image {
                bits,
                rect: r,
                width: r.w as u16,
                height: r.h as u16,
                mode: 0,
                rotation: 0,
                flags: 4,
            };
            ui_plan::xp_ui_plan_image(
                &mut *plan,
                &image,
                Clip {
                    left: 0,
                    top: 0,
                    right: t.width,
                    bottom: t.height,
                },
                3,
                (XP_APP_TEXT_FACTS.flash)(bits),
            );
        }
    } else {
        if cache {
            t.scanning = crate::font_runtime::scanning(page.fonts);
        }
        t.clip = Clip {
            left: clip.x.into(),
            top: clip.y.into(),
            right: i32::from(clip.x) + i32::from(clip.w),
            bottom: i32::from(clip.y) + i32::from(clip.h),
        };
        let bytes = text(&*context.cast(), c.resource)
            .bytes()
            .unwrap_or_default();
        text_paint::draw(c, bytes, page, cache, plan.cast());
    }
    ui_plan::xp_ui_plan_ready(&*plan)
}
