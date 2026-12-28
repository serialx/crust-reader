//! Record a list or one popup with the fonts that its replay needs.
//!
//! The frame without layers keeps its own recorder in list.rs: the splash route has
//! no stack room, and that recorder does not tell why it refused.
extern crate alloc;
use super::layers::{Plan as Recording, Refusal};
use crate::{
    font_registry::Owner,
    font_runtime::screen::{
        xp_font_screen_end, xp_font_screen_load_pixels, xp_font_screen_page_pixels,
        xp_font_screen_pin_resident, xp_font_screen_scan_pixels, PixelCheck, ScreenPixels,
    },
    page_render::direct::Target,
    ui_plan::{self as plan, files, Plan, Recorder},
};
use alloc::boxed::Box;
use core::{
    ffi::{c_void, CStr},
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};
use xp_core::glyph::GlyphTarget;
use xp_ui::ffi::SceneView;

const KERNING: u8 = 1;
/// The binding keeps the glyphs of the list below the popup.
const OVER_LIST: u8 = 2;
/// SMALL_FONT_ID in BuiltinFontIds.h, compared by test/replay_ownership/p33.
const SMALL_FONT: i32 = -1769521860;

extern "C" {
    fn xp_ui_plan_signature(plan: *const c_void, seed: u32) -> u32;
}
impl Recording for Box<Plan> {
    fn bytes(&self) -> usize {
        unsafe { plan::xp_ui_plan_bytes(self) }
    }
    fn signature(&self, seed: u32) -> u32 {
        unsafe { xp_ui_plan_signature(ptr::from_ref(&**self).cast(), seed) }
    }
}

pub(in crate::app) struct Recorded {
    pub(in crate::app) plan: Box<Plan>,
    pub(in crate::app) generation: u32,
    /// A refused item or an unavailable glyph shortened the picture.
    pub(in crate::app) partial: bool,
}

pub(in crate::app) unsafe fn generation(fonts: *const Owner) -> u32 {
    (*(*fonts).registry.generation).load(Ordering::Acquire)
}

pub(super) unsafe fn create(t: &GlyphTarget, budget: usize) -> Option<Box<Plan>> {
    let raw = plan::xp_ui_plan_create(t.width as u16, t.height as u16, budget);
    NonNull::new(raw).map(|p| Box::from_raw(p.as_ptr()))
}

/// The font files stay open between measurement and binding.
pub(in crate::app) struct Files(Option<*const Owner>);
impl Files {
    pub(in crate::app) unsafe fn begin(fonts: *const Owner) -> Self {
        Self(files::xp_font_files_begin(fonts).then_some(fonts))
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        if let Some(fonts) = self.0 {
            unsafe { files::xp_font_files_cancel(fonts) }
        }
    }
}

/// Keep the font files open for a layout that comes before its list.
#[cfg(not(feature = "app-test"))]
pub(in crate::app) unsafe fn files() -> Files {
    Files::begin(super::target().fonts)
}

/// Page the space of `font` before a list that measures between words is recorded.
/// The caller holds the result until the list is on the panel or its visit has ended.
#[cfg(not(feature = "app-test"))]
#[inline(never)]
pub(in crate::app) unsafe fn space(font: i32) -> Files {
    let fonts = super::target().fonts;
    let files = Files::begin(fonts);
    if files.0.is_some() {
        xp_font_screen_page_pixels(fonts, font, c" ".as_ptr(), 1);
    }
    files
}

// Pixel binding can replace an SD menu style with a table built without
// kerning or ligatures. Track the tables used for layout, not the capacity
// reserved for them by the previous prewarm.
#[cfg(feature = "sd-font-catalog")]
pub(super) fn menu_tables(
    control: &mut xp_core::sdfont::control::Control<'_>,
    menu: &[xp_core::font::loaded::Entry; 3],
) -> u32 {
    let mut tables = 0;
    for entry in menu {
        let Some(face) = control.face(entry.id) else {
            continue;
        };
        for style in 0..4 {
            tables <<= 2;
            if let Some(s) = face.parsed().style(style) {
                tables |= u32::from(s.mini.kern_left_entry_count != 0);
                tables |= u32::from(s.mini.ligature_pair_count != 0) << 1;
            }
        }
    }
    tables
}

/// Record a scene that starts with a clear. The recorder and its labels are not
/// used after this call.
#[inline(never)]
pub(in crate::app) unsafe fn list(
    page: &Target,
    scene: &SceneView,
    recorder: &Recorder,
    budget: usize,
    log: fn(&[u8]),
) -> Result<Recorded, Refusal> {
    let t = &page.glyphs;
    let fonts = page.fonts;
    let mut pin = false;
    // Two binds at most. Either can request a final pinned recording.
    for _pass in 0..3 {
        let _files = (!pin).then(|| Files::begin(fonts));
        let mut plan = create(&page.glyphs, budget).ok_or(Refusal::Memory)?;
        let raw = ptr::from_mut(&mut *plan);
        if !(if pin {
            xp_font_screen_pin_resident(fonts)
        } else {
            xp_font_screen_scan_pixels(fonts)
        }) {
            return Err(Refusal::Memory);
        }
        let mut captured = generation(fonts);
        let mut partial = false;
        let ready = plan::xp_ui_plan_scene(
            raw,
            scene,
            t.orientation,
            t.clip,
            recorder,
            Some(&mut partial),
        );
        // Read this before the binding, which also moves the font table.
        let stable = captured == generation(fonts);
        if pin {
            if !xp_font_screen_end(fonts) {
                return Err(Refusal::Memory);
            }
        } else {
            let bound = if ready && stable {
                raw.cast()
            } else {
                ptr::null_mut()
            };
            #[cfg(feature = "sd-font-catalog")]
            let tables = || menu_tables(crate::font_sd::control(fonts), &(*fonts).builtin_ui);
            #[cfg(feature = "sd-font-catalog")]
            let measured = if _pass == 0 { tables() } else { 0 };
            match xp_font_screen_load_pixels(fonts, KERNING, bound) {
                ScreenPixels::Reloaded => {
                    pin = true;
                    continue;
                }
                ScreenPixels::Resident => {}
                admission @ (ScreenPixels::Bound | ScreenPixels::Degraded) => {
                    if matches!(admission, ScreenPixels::Degraded) {
                        log(b"List used built-in glyphs for unavailable SD characters");
                        partial = true;
                    }
                    // Retry once with fresh metrics. A second bound plan is
                    // usable even if another table was lost.
                    #[cfg(feature = "sd-font-catalog")]
                    if !partial && measured != 0 && measured != tables() {
                        continue;
                    }
                    captured = generation(fonts);
                }
                _ if ready && !stable => return Err(Refusal::Stale),
                _ => return Err(Refusal::Memory),
            }
        }
        if !ready || !plan::xp_ui_plan_ready(&plan) {
            return Err(Refusal::Memory);
        }
        if generation(fonts) != captured {
            return Err(Refusal::Stale);
        }
        if partial {
            log(b"List is not complete");
        }
        return Ok(Recorded {
            plan,
            generation: captured,
            partial,
        });
    }
    Err(Refusal::Memory)
}

/// How a popup shares its glyphs with the list below it.
pub(in crate::app) struct Below<'a> {
    /// The interface font of the popup.
    pub(in crate::app) font: i32,
    pub(in crate::app) keep_list: bool,
    /// Characters of the header that the next replay of the list draws.
    pub(in crate::app) header: Option<&'a CStr>,
}

/// Measure a label without a change of the font table below it.
pub(in crate::app) unsafe fn measured<R>(
    fonts: *const Owner,
    font: i32,
    f: impl FnOnce() -> R,
) -> R {
    let _files = crate::font_sd::control(fonts)
        .face(font)
        .map(|_| Files::begin(fonts));
    f()
}

/// Record one popup. `captured` is the font table of the list below it.
pub(in crate::app) unsafe fn popup(
    page: &Target,
    budget: usize,
    below: &Below<'_>,
    captured: &mut u32,
    partial: &mut bool,
    log: fn(&[u8]),
    draw: &mut dyn FnMut(&mut Plan),
) -> Result<Box<Plan>, Refusal> {
    let plan = create(&page.glyphs, budget);
    layer(page.fonts, plan, below, captured, partial, log, draw)
}

/// Record a popup in the plan of `create`. The caller needs no page target meanwhile.
#[inline(never)]
pub(super) unsafe fn layer(
    fonts: *const Owner,
    plan: Option<Box<Plan>>,
    below: &Below<'_>,
    captured: &mut u32,
    partial: &mut bool,
    log: fn(&[u8]),
    draw: &mut dyn FnMut(&mut Plan),
) -> Result<Box<Plan>, Refusal> {
    if crate::font_sd::control(fonts).face(below.font).is_none() {
        let mut plan = plan.ok_or(Refusal::Memory)?;
        let pin = PixelCheck::begin(fonts).ok_or(Refusal::Memory)?;
        let scanned = generation(fonts);
        draw(&mut plan);
        pin.finish().ok_or(Refusal::Memory)?;
        return if !plan::xp_ui_plan_ready(&plan) {
            Err(Refusal::Memory)
        } else if scanned != generation(fonts) {
            Err(Refusal::Stale)
        } else {
            Ok(plan)
        };
    }
    let files = Files::begin(fonts);
    let mut plan = plan.filter(|_| files.0.is_some()).ok_or(Refusal::Memory)?;
    // The next step of the popup records the header below it again.
    if let Some(header) = below.header {
        xp_font_screen_page_pixels(fonts, below.font, c"H".as_ptr(), 1);
        xp_font_screen_page_pixels(fonts, SMALL_FONT, header.as_ptr(), 1);
    }
    let scanned = generation(fonts);
    draw(&mut plan);
    let ready = plan::xp_ui_plan_ready(&plan);
    if ready && (scanned != *captured || scanned != generation(fonts)) {
        return Err(Refusal::Stale);
    }
    let mode = if below.keep_list { OVER_LIST } else { KERNING };
    let bound = if ready {
        ptr::from_mut(&mut *plan).cast()
    } else {
        ptr::null_mut()
    };
    match xp_font_screen_load_pixels(fonts, mode, bound) {
        ScreenPixels::Bound => {}
        ScreenPixels::Degraded => {
            log(b"Popup used built-in glyphs for unavailable SD characters");
            *partial = true;
        }
        _ => return Err(Refusal::Memory),
    }
    *captured = generation(fonts);
    if plan::xp_ui_plan_ready(&plan) {
        Ok(plan)
    } else {
        Err(Refusal::Memory)
    }
}
