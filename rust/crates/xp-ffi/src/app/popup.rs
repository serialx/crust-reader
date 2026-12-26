//! Loading popup composition; native code only supplies theme facts and refresh.
use super::abi::{Resources, Text};
use crate::{
    page_render::direct::{xp_native_render_target, Target},
    text_run::Run,
};
use core::{mem::MaybeUninit, ptr, slice};
use xp_core::{glyph::Surface, strip::Strip};
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
use xp_ui::{
    dictionary::popup::Bounds,
    scene::{Command, Kind},
};
use xp_ui::{dictionary::popup::Layout, scene::Rect};

#[repr(C)]
#[derive(Default)]
pub struct Facts {
    pub layout: Layout,
    pub progress_height: i16,
    pub progress_outline: u8,
    pub progress_clamp: u8,
    pub progress_fill_black: u8,
    pub progress_outline_black: u8,
}
const _: () = assert!(core::mem::size_of::<Facts>() == 40);

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
extern "C" {
    fn xp_native_restore_navigation(expected: super::scene::list::Replay) -> bool;
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) fn book_index_complete() {
    use super::epub::display::{Physical, Query};
    use xp_ui::app::Services;

    let Some(app) = super::app().filter(|app| app.epub.query(Query::UsesBandPath) != 0) else {
        return;
    };
    // The caller may already hold the non-recursive render mutex.
    let _guard = (!render_held(app)).then(|| app.render_lock());
    unsafe { super::scene::overlay::clear_canvas() };
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) fn restore_navigation() -> bool {
    use super::epub::display::{Physical, Query};
    use xp_ui::app::Services;

    let Some(app) = super::app().filter(|app| app.epub.query(Query::UsesBandPath) != 0) else {
        return false;
    };
    // Keep the origin lookup, install and publication under the same guard.
    let _guard = (!render_held(app)).then(|| app.render_lock());
    unsafe { xp_native_restore_navigation(super::startup::splash::xp_splash_replay) }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
fn render_held(app: &super::App) -> bool {
    // SAFETY: The runtime and its non-recursive render lock live with the app.
    unsafe { (app.runtime.render_owned_by_current_task_retire_p18)() != 0 }
}

/// Send the screen below the shown popup again. A refusal keeps the last picture.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
pub(super) unsafe fn redraw_shown() {
    use super::{presentation_source::xp_native_sleep_displayed, scene};
    let shown = scene::kept::root_of(xp_native_sleep_displayed().cast());
    if !shown.is_null() {
        scene::shown::xp_screen_redraw(shown.cast());
    }
}

/// Every C3 image is band-only, so this always replaces the buffered notice there.
#[cfg(all(
    feature = "display-uc8253",
    feature = "band-only",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
pub(super) unsafe fn white_popup(text: Text) -> bool {
    // Clippings already holds the render lifetime lock. A refused notice
    // leaves the previous picture in place until the list is ready.
    if let Some(app) = super::app() {
        let text = text.bytes().unwrap_or_default();
        measure_notice(app.resources, text, None);
        if (app.runtime.render_owned_by_current_task_retire_p18)() != 0 {
            let _ = super::epub::option_popup::white::notice(app, text);
        }
    }
    true
}

#[cfg(all(
    feature = "display-uc8253",
    feature = "band-only",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
#[inline(never)]
pub(super) unsafe fn measure_notice(
    resources: &Resources,
    text: &[u8],
    plan: Option<&mut crate::ui_plan::Plan>,
) {
    let mut facts = Facts::default();
    (resources.popup_facts)(&mut facts);
    let layout = &facts.layout;
    let (target, cache) = target();
    let run = Run::new(&target, cache);
    let width = run.width_styled(layout.font, text, layout.bold);
    let height = run.height(layout.font);
    let Some(plan) = plan else { return };
    let bounds = layout.bounds(width, height);
    for layer in layout.body(bounds) {
        crate::ui_plan::xp_ui_plan_shape(
            plan,
            &layer.command(),
            target.glyphs.clip,
            target.glyphs.orientation,
        );
    }
    let (x, y) = layout.text_origin(bounds);
    run.paint_styled(
        layout.font,
        x,
        y,
        text,
        layout.bold,
        layout.inverted != 0,
        ptr::from_mut(plan).cast(),
    );
}

/// Measure one centered label in the current orientation.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
#[inline(never)]
pub(super) unsafe fn label_bounds(facts: &Facts, text: &[u8]) -> Bounds {
    let resources = super::app().unwrap().resources;
    let layout = &facts.layout;
    // The run of a glyph target would add that target to the font walk's stack.
    let engine = xp_core::textm::native::Engine::new(resources.text_provider());
    let width = engine.width(layout.font, text, layout.bold, -1);
    layout.bounds(width, resources.line_height(layout.font))
}

/// Record one label and its optional progress bar. The caller owns the font scope
/// and measures the bounds first, so that both font walks do not nest.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
#[inline(never)]
pub(super) unsafe fn record_label(
    facts: &Facts,
    bounds: Bounds,
    text: &[u8],
    percent: Option<u8>,
    plan: &mut crate::ui_plan::Plan,
) {
    let layout = &facts.layout;
    let (target, cache) = target();
    let (clip, orientation) = (target.glyphs.clip, target.glyphs.orientation);
    let mut shape = |command: &Command| {
        crate::ui_plan::xp_ui_plan_shape(plan, command, clip, orientation);
    };
    for layer in layout.body(bounds) {
        shape(&layer.command());
    }
    let bar = percent.and_then(|percent| {
        layout.progress(
            bounds.as_rect(),
            facts.progress_height,
            percent.into(),
            facts.progress_clamp != 0,
        )
    });
    let (x, y) = layout.text_origin(bounds);
    Run::new(&target, cache).paint_styled(
        layout.font,
        x,
        y,
        text,
        layout.bold,
        layout.inverted != 0,
        ptr::from_mut(plan).cast(),
    );
    let Some((bar, fill)) = bar else { return };
    let mut shape = |command: &Command| {
        crate::ui_plan::xp_ui_plan_shape(plan, command, clip, orientation);
    };
    let paint = |black: u8| u8::from(black == 0);
    if facts.progress_outline != 0 {
        shape(&Command {
            kind: Kind::Stroke as u8,
            rect: bar.as_rect(),
            width: 1,
            paint: paint(facts.progress_outline_black),
            ..Command::default()
        });
    }
    if fill > 0 {
        shape(&Command {
            kind: Kind::Fill as u8,
            rect: Bounds { w: fill, ..bar }.as_rect(),
            paint: paint(facts.progress_fill_black),
            ..Command::default()
        });
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
/// Record a label and its bar. The font walks of both calls do not nest.
#[inline(never)]
pub(super) unsafe fn label(
    app: &super::App,
    text: *const u8,
    value: i16,
    plan: &mut crate::ui_plan::Plan,
) {
    let mut facts = Facts::default();
    (app.resources.popup_facts)(&mut facts);
    let text = core::ffi::CStr::from_ptr(text.cast()).to_bytes();
    let bounds = label_bounds(&facts, text);
    let percent = (value != i16::MIN).then_some(value.clamp(0, 255) as u8);
    record_label(&facts, bounds, text, percent, plan);
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
/// Record a bar whose label is gone.
#[inline(never)]
pub(super) unsafe fn record_bar(
    app: &super::App,
    box_: [i32; 4],
    value: i16,
    plan: &mut crate::ui_plan::Plan,
) {
    let mut facts = Facts::default();
    (app.resources.popup_facts)(&mut facts);
    let [x, y, w, h] = box_;
    let Some((bar, fill)) = facts.layout.progress(
        Bounds { x, y, w, h }.as_rect(),
        facts.progress_height,
        value.into(),
        facts.progress_clamp != 0,
    ) else {
        return;
    };
    let (target, _) = target();
    let (clip, orientation) = (target.glyphs.clip, target.glyphs.orientation);
    let paint = |black: u8| u8::from(black == 0);
    if facts.progress_outline != 0 {
        crate::ui_plan::xp_ui_plan_shape(
            plan,
            &Command {
                kind: Kind::Stroke as u8,
                rect: bar.as_rect(),
                width: 1,
                paint: paint(facts.progress_outline_black),
                ..Command::default()
            },
            clip,
            orientation,
        );
    }
    if fill > 0 {
        crate::ui_plan::xp_ui_plan_shape(
            plan,
            &Command {
                kind: Kind::Fill as u8,
                rect: Bounds { w: fill, ..bar }.as_rect(),
                paint: paint(facts.progress_fill_black),
                ..Command::default()
            },
            clip,
            orientation,
        );
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
/// Where a popup of a Rust caller goes.
#[derive(Clone, Copy)]
pub(super) enum Place {
    /// Over the shown screen.
    Shown,
    /// Over a copy of the shown screen, under the lock of the caller.
    Copied,
    /// Over this source only. The caller keeps it until the call returns.
    Lent(*const super::presentation_source::Source),
}

/// Write the box of a label to `bounds`. False means that the panel does not take bands.
/// It returns before the popup is drawn, so its frame is not below a replay.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
#[inline(never)]
unsafe fn place_label(message: *const u8, bounds: &mut [i32; 4]) -> bool {
    use super::epub::display::{Physical, Query};
    let Some(app) = super::app() else {
        return false;
    };
    if app.epub.query(Query::UsesBandPath) == 0 {
        return false;
    }
    if !message.is_null() {
        *bounds = super::scene::overlay::bounds(app, message);
    }
    true
}

/// Draw a label, or without a `message` a bar in `bounds`. A label writes its box to `bounds`.
/// None means that the panel does not take bands. A refused popup keeps the last picture.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
#[inline(never)]
pub(super) unsafe fn over_bands(
    message: *const u8,
    bounds: &mut [i32; 4],
    percent: i32,
    place: Place,
) -> Option<bool> {
    use super::scene::overlay;
    if !place_label(message, bounds) {
        return None;
    }
    let request = overlay::Request {
        message,
        bounds,
        progress: percent,
        refresh: fast,
        options: ptr::null(),
    };
    let source = match place {
        Place::Lent(source) => source,
        Place::Shown | Place::Copied => ptr::null(),
    };
    let copied = matches!(place, Place::Copied);
    Some(overlay::xp_popup_submit(&request, source, copied))
}
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(test, feature = "app-test"))
))]
pub(in crate::app) unsafe extern "C" fn fast(_: *mut core::ffi::c_void) {
    (super::app().unwrap().resources.refresh)(xp_ui::scene::Refresh::Fast as u8)
}

impl Resources {
    /// Called between loading saved networks and entering station mode.
    pub(crate) fn sleep_loading() {
        if let Some(app) = super::app() {
            let resources = app.resources;
            // SAFETY: The built-in translation is terminated and outlives the synchronous draw.
            unsafe {
                resources.popup_draw(resources.translate(xp_core::i18n::ids::STR_LOADING_POPUP));
            }
        }
    }

    pub unsafe fn popup_draw(&self, text: Text) -> Rect {
        #[cfg(any(test, feature = "app-test"))]
        {
            (self.popup_draw)(text)
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            #[cfg(all(feature = "display-uc8253", target_os = "none"))]
            {
                let mut bounds = [0; 4];
                if over_bands(text.data, &mut bounds, 0, Place::Shown).is_some() {
                    let [x, y, w, h] = bounds.map(|v| v as i16);
                    return Rect { x, y, w, h };
                }
            }
            self.popup_direct(text)
        }
    }
    // The band call above can freeze a whole page. Keep these facts out of its frame.
    #[cfg(not(any(test, feature = "app-test")))]
    #[inline(never)]
    unsafe fn popup_direct(&self, text: Text) -> Rect {
        let mut facts = Facts::default();
        (self.popup_facts)(&mut facts);
        let (mut target, cache) = target();
        let rect = paint(&facts, text.bytes().unwrap_or_default(), &mut target, cache);
        (self.refresh)(xp_ui::scene::Refresh::Fast as u8);
        rect
    }
    pub unsafe fn popup_progress(&self, rect: Rect, percent: i32) {
        #[cfg(any(test, feature = "app-test"))]
        {
            (self.popup_progress)(rect, percent);
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            #[cfg(all(feature = "display-uc8253", target_os = "none"))]
            {
                let mut bounds = [rect.x, rect.y, rect.w, rect.h].map(i32::from);
                if over_bands(ptr::null(), &mut bounds, percent, Place::Shown).is_some() {
                    return;
                }
            }
            let mut facts = Facts::default();
            (self.popup_facts)(&mut facts);
            let (target, _) = target();
            progress(&facts, rect, percent, &target);
            (self.refresh)(xp_ui::scene::Refresh::Fast as u8);
        }
    }
}
unsafe fn target() -> (Target, bool) {
    let mut target = MaybeUninit::uninit();
    let cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    let mut target = target.assume_init();
    target.glyphs.scanning = if cache {
        crate::font_runtime::scanning(target.fonts)
    } else {
        0
    };
    (target, cache)
}

#[inline(never)]
pub(crate) unsafe fn paint(f: &Facts, text: &[u8], target: &mut Target, cache: bool) -> Rect {
    let l = &f.layout;
    let run = Run::new(target, cache);
    let text_width = run.width_styled(l.font, text, l.bold);
    let text_height = run.height(l.font);
    let bounds = l.bounds(text_width, text_height);
    if !target.glyphs.buffer.is_null() && target.glyphs.valid() {
        // Geometry's exclusive framebuffer loan ends before text lends it again.
        {
            let bytes =
                slice::from_raw_parts_mut(target.glyphs.buffer, target.glyphs.buffer_len as usize);
            if let Some(mut strip) = Strip::new(ptr::read(&target.glyphs), bytes) {
                for layer in l.body(bounds) {
                    xp_ui::draw::geometry(&mut strip, &layer.command());
                }
            }
        }
        let (x, y) = l.text_origin(bounds);
        run.draw_styled(l.font, x, y, text, l.bold, l.inverted != 0);
    }
    bounds.as_rect()
}

#[inline(never)]
pub(crate) unsafe fn progress(f: &Facts, r: Rect, percent: i32, target: &Target) {
    if target.glyphs.buffer.is_null() {
        return;
    }
    let Some((bar, fill)) = f
        .layout
        .progress(r, f.progress_height, percent, f.progress_clamp != 0)
    else {
        return;
    };
    let bytes = slice::from_raw_parts_mut(target.glyphs.buffer, target.glyphs.buffer_len as usize);
    if let Some(mut surface) = Surface::new(&target.glyphs, bytes) {
        if f.progress_outline != 0 {
            for (dx, dy, w, h) in [
                (0, 0, bar.w, 1),
                (bar.w - 1, 0, 1, bar.h),
                (0, bar.h - 1, bar.w, 1),
                (0, 0, 1, bar.h),
            ] {
                surface.fill(bar.x + dx, bar.y + dy, w, h, f.progress_outline_black != 0);
            }
        }
        if fill > 0 {
            surface.fill(bar.x, bar.y, fill, bar.h, f.progress_fill_black != 0);
        }
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_popup(
    facts: *const Facts,
    text: Text,
    rect: *mut Rect,
    percent: i32,
    is_progress: u8,
) {
    let (mut target, cache) = target();
    if is_progress != 0 {
        progress(&*facts, *rect, percent, &target);
    } else {
        *rect = paint(
            &*facts,
            text.bytes().unwrap_or_default(),
            &mut target,
            cache,
        );
    }
}
