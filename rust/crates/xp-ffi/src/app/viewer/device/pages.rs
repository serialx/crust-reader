//! Packed pages by address. The panel source, detached rows and native frames share them.
use super::{
    pack::{self, Heap, Open},
    page::{self, Area, Packing, Page},
    physical::{self, GlyphTarget},
    *,
};
use crate::app::Box;

pub(super) use page::write;

/// The decoder and panel only borrow the pixels. A detached image takes the owner.
pub(super) struct Owned(pub(super) Box<Page>);
impl Owned {
    pub(super) fn raw(&self) -> Raw {
        ptr::from_ref(&*self.0).cast_mut().cast()
    }
    pub(super) fn decoder(&mut self) -> Raw {
        ptr::from_mut(&mut *self.0).cast()
    }
    pub(super) fn generation(&self) -> u32 {
        self.0.generation(current_target().orientation)
    }
    pub(super) unsafe fn paint(&self, band: &GlyphTarget) -> bool {
        self.0.paint(band, 0);
        true
    }
}

fn current_target() -> GlyphTarget {
    // SAFETY: the viewer holds the render lock while sampling the native target.
    unsafe { physical::target() }
}

fn target() -> Option<GlyphTarget> {
    let target = current_target();
    (target.width == panel::width() && target.height == panel::height()).then_some(target)
}

/// Pack an open BMP. `dither` is for this read only.
#[inline(never)]
pub(super) fn bitmap(file: &mut Bitmap, size: &Size, dither: bool) -> Result<Owned> {
    let (reader, file) = file.get().ok_or(Error::Io)?.split();
    let mut open = Open {
        reader,
        file,
        shortage: false,
    };
    let page = pack::pack(
        &mut open,
        &target().ok_or(Error::Shortage)?,
        size.absolute,
        dither,
        panel::inverted(),
        &mut Heap,
    )
    .map_err(error)?;
    Ok(Owned(page))
}
/// An empty page for the picture decoders. `write` fills it.
pub(super) fn empty(size: &Size) -> Result<Owned> {
    let area = Area {
        x: size.x,
        y: size.y,
        width: size.width,
        height: size.height,
    };
    let packing = if size.gray {
        Packing::Levels
    } else {
        Packing::Paper
    };
    target()
        .and_then(|target| Page::new(&target, area, size.gray, size.absolute, packing))
        .map(Owned)
        .ok_or(Error::Shortage)
}
use crate::{
    font_runtime::screen::{xp_font_screen_load_pixels, PixelCheck, ScreenPixels},
    ui_plan,
};
use application::hints::{compose, Front};
use core::ptr::NonNull;
use xp_core::glyph::Clip;

const ROWS: usize = 16;

/// One live band. Only the native prepared-text cursor needs a C++ scope.
struct Pass<'a, 'b> {
    front: &'a mut Front<'b>,
    page: &'a mut Page,
    band: GlyphTarget,
}

#[inline(never)]
pub(super) fn hints(page: &mut Owned, flags: u8, mono: bool) -> bool {
    let p = &mut *page.0;
    if !p.complete() {
        return false;
    }
    // SAFETY: the render lock keeps the panel, translations and sampled theme live.
    unsafe {
        let mut target = MaybeUninit::uninit();
        let cache = crate::page_render::direct::xp_native_render_target(target.as_mut_ptr()) != 0;
        let target = target.assume_init_mut();
        let mut facts = MaybeUninit::uninit();
        (application::hints::XP_BUTTON_HINTS.sample)(target.native, facts.as_mut_ptr());
        let facts = facts.assume_init();
        let blank = abi::Text::from_bytes(&[]);
        let labels = facts.map(
            &[
                tr(STR_BACK),
                if flags & 1 != 0 {
                    tr(STR_SET_SLEEP_COVER)
                } else {
                    blank
                },
                if flags & 2 != 0 {
                    abi::Text::from_bytes(b"<")
                } else {
                    blank
                },
                if flags & 4 != 0 {
                    abi::Text::from_bytes(b">")
                } else {
                    blank
                },
            ],
            target.glyphs.orientation,
        );
        let mut front = application::hints::Front {
            services: app().resources,
            target,
            cache,
            facts,
            labels,
        };
        // UI_10_FONT_ID also selects the file route with touch on (no labels).
        let fonts = front.target.fonts;
        let sd = crate::font_sd::control(fonts).face(1322569422).is_some();
        let resident = if sd {
            None
        } else {
            let Some(check) = PixelCheck::begin(fonts) else {
                return false;
            };
            Some(check)
        };
        let captured = capture(p, &mut front, mono, sd);
        resident.is_none_or(|check| check.finish().is_some()) && captured
    }
}

#[inline(never)]
unsafe fn capture(page: &mut Page, front: &mut Front<'_>, mono: bool, sd: bool) -> bool {
    // SAFETY: the render lock pins the page, fonts and both adjacent scratch strips.
    let Some(scratch) = rows::Strip::reserve(ROWS * 2) else {
        return false;
    };
    let mut band = ptr::read(&front.target.glyphs);
    if band.stride != physical::stride() as i32 || band.height != panel::height() {
        return false;
    }
    let (right, bottom) = if band.orientation & 1 == 0 {
        (band.height, band.width)
    } else {
        (band.width, band.height)
    };
    band.buffer = scratch.as_ptr();
    band.strip = 1;
    band.clip = Clip {
        left: 0,
        top: 0,
        right,
        bottom,
    };
    let plan = if sd {
        let Some(plan) = record(front, &band) else {
            return false;
        };
        Some(plan)
    } else {
        None
    };
    let count = if mono || !page.gray { 1 } else { 3 };
    let mut pass = Pass { front, page, band };
    for plane in 0..count {
        pass.band.plane = plane;
        pass.band.absolute = u8::from(pass.page.absolute && plane != 0);
        pass.band.origin_y = 0;
        pass.band.rows = 0;
        if let Some(plan) = plan.as_ref().filter(|_| plane == 0 || pass.page.absolute) {
            if !page::hints::next(pass.page, &mut pass.band, plane) {
                return false;
            }
            while pass.band.rows != 0 {
                if !ui_plan::xp_ui_plan_replay(plan, &pass.band)
                    || !page::hints::next(pass.page, &mut pass.band, plane)
                {
                    return false;
                }
            }
        } else if !paint_plane(&mut pass) {
            return false;
        }
    }
    true
}

#[inline(never)]
unsafe fn record(front: &mut Front<'_>, band: &GlyphTarget) -> Option<Box<ui_plan::Plan>> {
    // SAFETY: the plan and its file metrics are exclusively owned until binding.
    let raw = NonNull::new(ui_plan::xp_ui_plan_create(
        band.width as u16,
        band.height as u16,
        24 * 1024,
    ))?;
    let plan = Box::from_raw(raw.as_ptr());
    let fonts = front.target.fonts;
    if !ui_plan::files::xp_font_files_begin(fonts) {
        return None;
    }
    let (mut canvas, labels) = front.band(ptr::read(band), false, raw.as_ptr().cast());
    compose(&mut canvas, labels, None, true);
    const OVER_LIST: u8 = 2;
    let admission = xp_font_screen_load_pixels(fonts, OVER_LIST, raw.as_ptr().cast());
    (matches!(admission, ScreenPixels::Bound | ScreenPixels::Degraded)
        && ui_plan::xp_ui_plan_ready(&plan))
    .then_some(plan)
}

// One preparation per plane. The renderer borrows the four-word frame
// until the last strip, including on a failed page advance.
#[inline(never)]
unsafe fn paint_plane(pass: &mut Pass<'_, '_>) -> bool {
    let mut storage = core::mem::MaybeUninit::uninit();
    let Some(labels) = crate::app::text_paint::cursor::Pass::prepare(Some(&mut storage)) else {
        return false;
    };
    let mut rows = hint_strip(pass, true);
    while rows > 0 {
        if labels.next().is_none() {
            return false;
        }
        rows = hint_strip(pass, false);
    }
    rows == 0 && labels.finish().is_some()
}

#[inline(never)]
unsafe fn hint_strip(pass: &mut Pass<'_, '_>, preparing: bool) -> i32 {
    let band = &mut pass.band;
    if preparing {
        band.rows = ROWS as i32;
        band.buffer_len = ROWS as u32 * band.stride as u32;
        band.buffer.write_bytes(255, band.buffer_len as usize);
    }
    let (mut canvas, labels) = pass
        .front
        .band(ptr::read(band), !preparing, ptr::null_mut());
    compose(&mut canvas, labels, None, true);
    if preparing {
        band.rows = 0;
    }
    let plane = band.plane;
    if page::hints::next(pass.page, band, plane) {
        band.rows
    } else {
        -1
    }
}
