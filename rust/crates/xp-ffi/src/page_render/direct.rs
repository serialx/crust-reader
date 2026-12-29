//! Direct composition for Rust Page owners and the native-origin Page adapter.
use super::*;
use crate::font_registry::{self as fonts, Owner};
use core::cell::Cell;
use xp_core::glyph::{Draw, GlyphTarget};

#[repr(C)]
pub(crate) struct Target {
    pub(crate) glyphs: GlyphTarget,
    pub(crate) fonts: *const Owner,
    pub(crate) native: *mut c_void,
    pub(crate) inverted: u8,
}
#[repr(C)]
pub(crate) struct Request {
    pub(crate) font: i32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) mode: u8,
    pub(crate) plan: *mut Plan,
    pub(crate) bounds: *mut c_void,
    pub(crate) count: usize,
    pub(crate) prepare: u8,
    pub(crate) dither_images: u8,
}
const _: () = {
    assert!(
        core::mem::size_of::<Target>()
            == if cfg!(target_pointer_width = "32") {
                64
            } else {
                80
            }
    );
    assert!(
        core::mem::size_of::<Request>()
            == if cfg!(target_pointer_width = "32") {
                32
            } else {
                48
            }
    );
    assert!(core::mem::offset_of!(Target, fonts) == core::mem::size_of::<GlyphTarget>());
};
struct Direct<'a> {
    arena: &'a [u8],
    target: &'a Target,
    font: Cell<i32>,
    style: Cell<u8>,
    dither_images: bool,
}
extern "C" {
    pub(crate) fn xp_native_render_target(out: *mut Target) -> u8;
    #[cfg(feature = "chapter-test")]
    fn xp_native_page_test_glyph(
        font: *const FontData,
        placement: *const textm::draw::Placement,
        x: i32,
        y: i32,
        style: u8,
    );
}

#[inline(always)]
pub(super) fn observer() -> Option<Observer> {
    #[cfg(feature = "chapter-test")]
    return Some(observe);
    #[cfg(not(feature = "chapter-test"))]
    None
}

#[cfg(feature = "chapter-test")]
unsafe extern "C" fn observe(
    raw: *mut c_void,
    placement: *const textm::draw::Placement,
    x: i32,
    y: i32,
) {
    let resources = &*raw.cast::<Direct<'_>>();
    let font = Owner::slot(
        resources.target.fonts,
        resources.font.get(),
        resources.style.get(),
    )
    .read();
    xp_native_page_test_glyph(font, placement, x, y, resources.style.get());
}

#[inline(never)]
pub(crate) unsafe fn paint_current(arena: &[u8], font: i32, x: i32, y: i32, mode: u8) -> u32 {
    let request = Request {
        font,
        x,
        y,
        mode,
        plan: ptr::null_mut(),
        bounds: ptr::null_mut(),
        count: 0,
        prepare: 0,
        dither_images: 0,
    };
    paint_request_current(arena, &request)
}

#[inline(never)]
pub(crate) unsafe fn paint_request_current(arena: &[u8], request: &Request) -> u32 {
    let mut target = core::mem::MaybeUninit::uninit();
    xp_native_render_target(target.as_mut_ptr());
    let target = target.assume_init_mut();
    // Scan state belongs to Rust; the native snapshot reads physical target facts only.
    if !target.fonts.is_null() {
        target.glyphs.scanning = crate::font_runtime::scanning(target.fonts);
    }
    paint_target(arena, target, request)
}
// The font cache of a page must not lie under the target query of the caller.
#[inline(never)]
unsafe fn paint_target(arena: &[u8], target: &Target, request: &Request) -> u32 {
    paint(arena, target, request)
}
#[cfg(feature = "paired-gray")]
pub(crate) unsafe fn paint_pair(arena: &[u8], request: &Request, bytes: &mut [u8]) -> bool {
    let mut target = core::mem::MaybeUninit::uninit();
    if xp_native_render_target(target.as_mut_ptr()) == 0 {
        return false;
    }
    let target = target.assume_init_mut();
    let glyphs = &mut target.glyphs;
    glyphs.strip = 2;
    glyphs.origin_y = 0;
    glyphs.rows = glyphs.height;
    glyphs.buffer = bytes.as_mut_ptr();
    glyphs.buffer_len = bytes.len() as u32;
    if !glyphs.valid() || glyphs.scanning != 0 {
        return false;
    }
    paint(arena, target, request) == 0
}
impl Resources for Direct<'_> {
    fn context(&self) -> *mut c_void {
        (self as *const Self).cast_mut().cast()
    }
    unsafe fn ensure(&self, font: i32) -> bool {
        Owner::ensure(self.target.fonts, font)
    }
    unsafe fn source(
        &self,
        font: i32,
        style: u8,
        source: *mut BitmapSource,
    ) -> *const *const FontData {
        let slot = Owner::slot(self.target.fonts, font, style);
        if slot.is_null() {
            fonts::report(self.target.fonts, 1, font as u32);
            return slot;
        }
        self.font.set(font);
        self.style.set(style);
        fonts::xp_font_registry_source(self.target.fonts, slot.read(), source);
        slot
    }
    unsafe fn resident(&self, font: i32, style: u8, mut text: *const u8, mut len: usize) {
        // Residency batches borrow at most 191 bytes and end on UTF-8 codepoint boundaries.
        while len != 0 {
            let mut count = len.min(191);
            if count < len {
                while count != 0 && text.add(count).read() & 0xc0 == 0x80 {
                    count -= 1;
                }
            }
            if count == 0 {
                break;
            }
            crate::font_sd::resident(self.target.fonts, font, style, text, count, false);
            text = text.add(count);
            len -= count;
        }
    }
    unsafe fn scan(&self, font: i32, style: u8, text: *const u8) {
        let Some(resolved) = resolved_scan_style(self.target.fonts, font, style) else {
            return;
        };
        crate::font_runtime::record_resolved(self.target.fonts, font, resolved, text);
    }
    unsafe fn image(&self, index: u16, x: i32, y: i32, placeholder: bool) {
        let Ok(page) = page::Page::open(self.arena) else {
            return;
        };
        let Ok(element) = page.element(index) else {
            return;
        };
        let Ok((path, source, width, height)) = element.image() else {
            return;
        };
        super::images::paint(
            self.target,
            path,
            source,
            x,
            y,
            i32::from(width),
            i32::from(height),
            placeholder,
            self.dither_images,
        );
    }
    fn miss(&self) -> Miss {
        miss
    }
}
// Return only the style byte so the registry-slot borrow and font pointer end
// before the scan owner consumes the resolved batch.
#[inline(never)]
unsafe fn resolved_scan_style(owner: *const Owner, font: i32, style: u8) -> Option<u8> {
    let entry = (*owner).registry.find(font)?;
    let data = entry.slot(style).read();
    let resolved = (0..4)
        .find(|&candidate| entry.slot(candidate).read() == data)
        .unwrap_or(style & 3);
    Some(resolved | (style & 128))
}

unsafe extern "C" fn miss(
    context: *mut c_void,
    cp: u32,
    resolved: *const core::ffi::c_void,
    draw: *mut Draw,
    source: *mut BitmapSource,
) -> xp_core::glyph::Bitmap {
    let context = &*context.cast::<Direct<'_>>();
    let slot = Owner::slot(
        context.target.fonts,
        context.font.get(),
        context.style.get(),
    );
    crate::font_runtime::miss(context.target.fonts, slot, cp, resolved, draw, source)
}

/// The caller holds the Page, physical target and font owners for the pass.
/// This function creates no native Page facade and no page callback table.
#[inline(always)]
pub(crate) unsafe fn paint(arena: &[u8], target: &Target, request: &Request) -> u32 {
    if !target.glyphs.valid()
        || (target.glyphs.scanning == 0 && target.glyphs.buffer.is_null())
        || target.fonts.is_null()
    {
        return 1;
    }
    // Keep one font cache for the traversal, including calls into the SD and image paths.
    let engine = Engine::new(fonts::xp_font_registry_provider(target.fonts.cast()));
    let mut paint = GlyphPaint {
        target: ptr::read(&target.glyphs),
        source: core::mem::zeroed(),
        x: 0,
        y: 0,
        state: 1,
    };
    let resources = Direct {
        arena,
        target,
        font: Cell::new(request.font),
        style: Cell::new(0),
        dither_images: request.dither_images != 0,
    };
    #[cfg(feature = "reader-strips")]
    if !request.plan.is_null() {
        return page_plan::render_plan(
            arena.as_ptr(),
            arena.len(),
            &engine,
            &resources,
            &mut paint,
            request.font,
            request.x,
            request.y,
            request.mode,
            request.bounds.cast(),
            request.count,
            request.plan,
            request.prepare,
        );
    }
    render(
        arena.as_ptr(),
        arena.len(),
        &engine,
        &resources,
        &mut paint,
        request.font,
        request.x,
        request.y,
        request.mode,
        observer(),
        #[cfg(feature = "display-uc8253")]
        None,
        #[cfg(feature = "strip-spike")]
        None,
    )
}

#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
pub(crate) fn screen_text_ready(arena: &[u8], fonts: &Owner, section: i32) -> page::Result<bool> {
    let page = page::Page::open(arena)?;
    let loaded = |id| id == section || fonts.registry.contains(id);
    for i in 0..page.element_count() {
        let element = page.element(i)?;
        match element.tag()? {
            1 => {
                let line = element.line()?;
                if !loaded(line.block_font(section)?)
                    || line
                        .fonts()?
                        .is_some_and(|ids| ids.iter().any(|&id| id != 0 && !loaded(id)))
                {
                    return Ok(false);
                }
            }
            2 => return Ok(false),
            4 if !loaded(element.record()?.values[2] as i32) => return Ok(false),
            _ => {}
        }
    }
    Ok(true)
}

/// # Safety
/// The caller lends a decoded page and its loaded-font owner for this check.
#[cfg(not(crust_shipping))]
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_page_screen_text_ready(
    arena: *const u8,
    len: usize,
    fonts: &Owner,
    section: i32,
) -> bool {
    !arena.is_null()
        && len <= isize::MAX as usize
        && screen_text_ready(slice::from_raw_parts(arena, len), fonts, section).unwrap_or(false)
}

/// # Safety
/// Decoded arena, target and request obey xp_page_paint.h's synchronous loans.
#[no_mangle]
pub unsafe extern "C" fn xp_page_paint(
    arena: *const u8,
    len: usize,
    target: *const Target,
    request: *const Request,
) -> u32 {
    if arena.is_null() || target.is_null() || request.is_null() || len > isize::MAX as usize {
        return 1;
    }
    paint(slice::from_raw_parts(arena, len), &*target, &*request)
}

#[cfg(feature = "display-uc8253")]
pub(crate) unsafe fn record(
    arena: &[u8],
    target: &Target,
    engine: &Engine,
    plan: Recording<'_>,
    font: i32,
    x: i32,
    y: i32,
) -> u32 {
    let mut paint = GlyphPaint {
        target: ptr::read(&target.glyphs),
        source: core::mem::zeroed(),
        x: 0,
        y: 0,
        state: 1,
    };
    let direct = Direct {
        arena,
        target,
        font: Cell::new(font),
        style: Cell::new(0),
        dither_images: false,
    };
    render(
        arena.as_ptr(),
        arena.len(),
        engine,
        &direct,
        &mut paint,
        font,
        x,
        y,
        0,
        None,
        Some(plan),
        #[cfg(feature = "strip-spike")]
        None,
    )
}
