//! Native table loans with a two-family cache. C++ owns and invalidates all tables.
use super::{FontFace, Glyph, MeasureMode};
use crate::{
    bidi,
    font::{Font, GlyphResult, SdView},
    utf8,
};
use core::{cell::UnsafeCell, ffi::c_void, ptr};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Family {
    pub styles: [SdView; 4],
    pub fallback: i32,
    pub has_fallback: u8,
    pub sd: u8,
    pub advance_table: u8,
    pub resolved: [u8; 4],
    pub points: u8,
}
impl Family {
    const EMPTY: Self = Self {
        styles: [SdView {
            data: ptr::null(),
            advances: ptr::null(),
            advance_count: 0,
            full_intervals: ptr::null(),
            bmp_intervals: ptr::null(),
            coverage_count: 0,
        }; 4],
        fallback: 0,
        has_fallback: 0,
        sd: 0,
        advance_table: 0,
        resolved: [0; 4],
        points: 0,
    };
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum DiagnosticEvent {
    MissingFont = 1,
    BidiLimit = 2,
    MissingGlyph = 3,
}
pub type Diagnostic = unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u32);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Provider {
    pub context: *mut c_void,
    pub generation: *const core::sync::atomic::AtomicU32,
    pub family: unsafe extern "C" fn(*mut c_void, i32, *mut Family),
    pub glyph: unsafe extern "C" fn(*mut c_void, i32, u32, u8, *mut Glyph) -> u8,
    pub coverage: unsafe extern "C" fn(*mut c_void, i32, u32, u8) -> u8,
    pub kern: unsafe extern "C" fn(*mut c_void, i32, u32, u32, u8) -> i8,
    pub bidi_acquire: unsafe extern "C" fn() -> *mut bidi::Workspace,
    pub bidi_release: unsafe extern "C" fn(),
    pub prewarm: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, u8),
    pub diagnostic: Option<Diagnostic>,
    pub companion: Option<unsafe extern "C" fn(*mut c_void, i32, u8) -> i32>,
}
impl Provider {
    pub fn report(&self, event: DiagnosticEvent, value: u32) {
        if let Some(diagnostic) = self.diagnostic {
            unsafe {
                diagnostic(self.context, event as u32, value, 0, 0, 0);
            }
        }
    }
}
struct Cache {
    families: [core::mem::MaybeUninit<Family>; 2],
    ids: [i32; 2],
    valid: [bool; 2],
    generation: u32,
    next: u8,
}
pub struct Engine {
    provider: Provider,
    cache: UnsafeCell<Cache>,
}
impl Engine {
    /// # Safety
    /// The provider, generation and font owners remain live and serialized. Every
    /// mutation increments generation before a later lookup; callbacks cannot reenter.
    pub unsafe fn new(provider: Provider) -> Self {
        Self {
            provider,
            cache: UnsafeCell::new(Cache {
                families: [core::mem::MaybeUninit::uninit(); 2],
                ids: [0; 2],
                valid: [false; 2],
                generation: 0,
                next: 0,
            }),
        }
    }
    pub fn provider(&self) -> &Provider {
        &self.provider
    }
    // The hit test stays inline in every metric accessor; the refill is shared and out of line.
    #[inline(always)]
    #[optimize(speed)]
    fn index(&self, id: i32) -> usize {
        // SAFETY: `new`'s contract; no family loan is live across this read.
        unsafe {
            let cache = &*self.cache.get();
            let generation =
                (*self.provider.generation).load(core::sync::atomic::Ordering::Relaxed);
            if cache.generation == generation {
                if cache.valid[0] && cache.ids[0] == id {
                    return 0;
                }
                if cache.valid[1] && cache.ids[1] == id {
                    return 1;
                }
            }
        }
        self.refill(id)
    }
    #[cold]
    #[inline(never)]
    #[optimize(speed)]
    fn refill(&self, id: i32) -> usize {
        unsafe {
            let cache = &mut *self.cache.get();
            let generation =
                (*self.provider.generation).load(core::sync::atomic::Ordering::Relaxed);
            if cache.generation != generation {
                cache.valid = [false; 2];
                cache.generation = generation;
            }
            if let Some(i) = (0..2).find(|&i| cache.valid[i] && cache.ids[i] == id) {
                return i;
            }
            let i = usize::from(cache.next);
            cache.next ^= 1;
            cache.families[i].write(Family::EMPTY);
            (self.provider.family)(self.provider.context, id, cache.families[i].as_mut_ptr());
            cache.ids[i] = id;
            cache.valid[i] = true;
            i
        }
    }
    #[optimize(speed)]
    fn family_value<T>(&self, id: i32, f: impl FnOnce(&Family) -> T) -> T {
        let i = self.index(id);
        unsafe { f((*self.cache.get()).families[i].assume_init_ref()) }
    }
    #[optimize(speed)]
    fn loan<T>(&self, id: i32, style: u8, f: impl FnOnce(Option<&Font<'_>>) -> T) -> T {
        self.family_value(id, |family| {
            let view = &family.styles[usize::from(style & 3)];
            let font = if view.data.is_null() {
                None
            } else {
                Some(unsafe {
                    if family.sd == 1 {
                        Font::from_sd(view)
                    } else {
                        Font::new(&*view.data)
                    }
                })
            };
            f(font.as_ref())
        })
    }
    pub fn exists(&self, id: i32) -> bool {
        self.family_value(id, |f| !f.styles[0].data.is_null())
    }
    pub fn is_sd(&self, id: i32) -> bool {
        self.family_value(id, |f| f.sd != 0)
    }
    pub fn face(&self, id: i32) -> Face<'_> {
        Face { engine: self, id }
    }
    // Only substitute a known coverage gap. A covered glyph may still need loading.
    pub fn bitmap_codepoint(&self, id: i32, cp: u32, style: u8) -> u32 {
        self.loan(id, style, |font| match font {
            Some(f) if f.has_codepoint(cp) == Some(false) => {
                if cp == 0x02bb && f.has_codepoint(0x2018) == Some(true) {
                    0x2018
                } else {
                    0xfffd
                }
            }
            _ => cp,
        })
    }
    pub fn resolve(&self, id: i32, text: &[u8], style: u8) -> i32 {
        if text.is_empty() || text[0] == 0 {
            return id;
        }
        super::resolve_stream(self, id, Codepoints(text), style)
    }
    pub fn advance(
        &self,
        id: i32,
        text: &[u8],
        style: u8,
        tracking: i8,
        direction: i32,
        mode: MeasureMode,
    ) -> i32 {
        let id = self.resolve(id, text, style);
        if !self.exists(id) {
            self.provider
                .report(DiagnosticEvent::MissingFont, id as u32);
            return 0;
        }
        // Advance already runs inside the measured layout stack. Keep shaping
        // here so an extra callback frame never sits above visual_advance.
        with_visual(&self.provider, text, direction, |bytes| {
            shape(&self.provider, id, style, bytes, &mut |visual| {
                self.visual_advance(id, visual, style, tracking, mode)
            })
        })
    }

    pub fn matching_display(
        &self,
        font: i32,
        text: &[u8],
        style: u8,
        tracking: i8,
        measured: i32,
        mut keep: impl FnMut(&[u8]),
    ) {
        let id = self.resolve(font, text, style);
        if !self.exists(id) {
            return;
        }
        with_font_visual(&self.provider, id, style, text, -1, |visual| {
            if visual != text
                && !visual.is_empty()
                && self.visual_advance(id, visual, style, tracking, MeasureMode::Layout) == measured
            {
                keep(visual);
            }
        });
    }

    pub fn companion(&self, id: i32, style: u8, load: bool) -> Option<i32> {
        if style & (super::SMALL_CAPS | super::SUP | super::SUB) != super::SMALL_CAPS {
            return None;
        }
        let variant =
            unsafe { (self.provider.companion?)(self.provider.context, id, u8::from(load)) };
        (variant != 0 && variant != id && self.exists(variant)).then_some(variant)
    }

    #[optimize(speed)]
    fn visual_advance(
        &self,
        id: i32,
        visual: &[u8],
        style: u8,
        tracking: i8,
        mode: MeasureMode,
    ) -> i32 {
        if let Some(small) = self.companion(id, style, false) {
            return super::advance_pair(
                &mut self.face(id),
                Some(&mut self.face(small)),
                Codepoints(visual),
                style,
                tracking,
                mode,
                bidi::is_transparent_mark,
            );
        }
        let direct = self.with_flash(id, style, |face| {
            super::advance_stream(
                face,
                Codepoints(visual),
                style,
                tracking,
                mode,
                bidi::is_transparent_mark,
            )
        });
        direct.unwrap_or_else(|| {
            super::advance_stream(
                &mut self.face(id),
                Codepoints(visual),
                style,
                tracking,
                mode,
                bidi::is_transparent_mark,
            )
        })
    }
    #[optimize(speed)]
    fn with_flash<T>(
        &self,
        id: i32,
        style: u8,
        f: impl FnOnce(&mut FlashFace<'_>) -> T,
    ) -> Option<T> {
        self.family_value(id, |family| {
            let data = family.styles[usize::from(style & 3)].data;
            if family.sd != 0 || data.is_null() {
                return None;
            }
            let data = unsafe { &*data };
            if data.glyph_miss_handler.is_some()
                || data.coverage_handler.is_some()
                || data.kern_handler.is_some()
            {
                return None;
            }
            // No owner callbacks can run during this immutable flash-table walk.
            let font = unsafe { Font::new(data) };
            Some(f(&mut FlashFace(&font)))
        })
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    #[optimize(speed)]
    pub fn gap(&self, id: i32, left: u32, right: u32, style: u8) -> i32 {
        // SD layout with a nonzero table entry: space_advance's result from one family lookup.
        let table = self.family_value(id, |family| {
            if family.sd == 0 || family.advance_table == 0 {
                return None;
            }
            let resolved = family.resolved[usize::from(style & 3)];
            let view = &family.styles[usize::from(resolved & 3)];
            if view.data.is_null() {
                return None;
            }
            // SAFETY: the same loan as `loan`: a non-null SD view of the current generation.
            let advance = unsafe { Font::from_sd(view) }.advance(32)?;
            (advance != 0).then(|| super::to_pixel(i32::from(advance)))
        });
        if let Some(gap) = table {
            return gap;
        }
        self.with_flash(id, style, |face| {
            super::space_advance(face, left, right, style)
        })
        .unwrap_or_else(|| super::space_advance(&mut self.face(id), left, right, style))
    }
    #[optimize(speed)]
    pub fn width(&self, id: i32, text: &[u8], style: u8, direction: i32) -> i32 {
        let resolved = self.resolve(id, text, style);
        if !self.exists(resolved) {
            if text.first().is_some_and(|&b| b != 0) {
                self.provider
                    .report(DiagnosticEvent::MissingFont, resolved as u32);
            }
            return 0;
        }
        with_font_visual(&self.provider, resolved, style, text, direction, |visual| {
            if resolved != id || self.family_value(id, |f| f.sd == 2) {
                unsafe {
                    (self.provider.prewarm)(
                        self.provider.context,
                        resolved,
                        visual.as_ptr(),
                        visual.len(),
                        style,
                    );
                }
            }
            super::dimensions_stream(&mut self.face(resolved), Codepoints(visual), style)
        })
    }
    pub fn title_width(&self, id: i32, text: &[u8], style: u8, limit: i32) -> (i32, usize) {
        // Only a logical prefix identifies the source characters at the cut.
        if needs_bidi_workspace(text, -1) || !self.exists(id) || self.resolve(id, text, style) != id
        {
            return (self.width(id, text, style, -1), 0);
        }
        #[cfg(feature = "complex-shaping")]
        if needs_shaping(text) {
            return (self.width(id, text, style, -1), 0);
        }
        let mut remaining = Codepoints(&[]);
        let width = super::dimensions_until::<false, _>(
            &mut self.face(id),
            Codepoints(text),
            style,
            limit,
            Some(&mut remaining),
        )
        .0;
        (width, text.len() - remaining.0.len())
    }
    pub fn word_order(&self, text: &[u8], offsets: &[u16], rtl: bool, out: &mut [u16]) -> bool {
        unsafe {
            let work = (self.provider.bidi_acquire)();
            if work.is_null() {
                return false;
            }
            let result = bidi::visual_word_order(text, offsets, rtl, &mut *work, out)
                == bidi::Status::Applied;
            (self.provider.bidi_release)();
            result
        }
    }
}
#[derive(Clone)]
pub struct Codepoints<'a>(pub &'a [u8]);
impl Iterator for Codepoints<'_> {
    type Item = u32;
    #[inline]
    #[optimize(speed)]
    fn next(&mut self) -> Option<u32> {
        let &lead = self.0.first()?;
        if lead < 0x80 {
            if lead == 0 {
                return None;
            }
            self.0 = &self.0[1..];
            return Some(u32::from(lead));
        }
        let mut n = 0;
        let cp = utf8::next(self.0, &mut n);
        self.0 = &self.0[n..];
        cp
    }
}
pub struct Face<'a> {
    engine: &'a Engine,
    id: i32,
}
fn glyph(g: crate::font::raw::Glyph) -> Glyph {
    Glyph {
        advance: g.advance_x,
        width: g.width,
        height: g.height,
        left: g.left,
        top: g.top,
    }
}
impl FontFace for Face<'_> {
    #[optimize(speed)]
    fn glyph(&mut self, cp: u32, style: u8) -> Option<Glyph> {
        let result = self.engine.loan(self.id, style, |f| {
            f.map_or(GlyphResult::Missing, |f| f.glyph(cp))
        });
        match result {
            GlyphResult::Resident(g) | GlyphResult::Synthetic(g) => Some(glyph(g)),
            GlyphResult::Missing => None,
            GlyphResult::NotResident => {
                let mut g = Glyph::default();
                let p = &self.engine.provider;
                (unsafe { (p.glyph)(p.context, self.id, cp, style, &mut g) } != 0).then_some(g)
            }
        }
    }
    fn has_codepoint(&self, cp: u32, style: u8) -> bool {
        let result = self.engine.loan(self.id, style, |f| {
            f.map_or(Some(false), |f| f.has_codepoint(cp))
        });
        result.unwrap_or_else(|| {
            let p = &self.engine.provider;
            unsafe { (p.coverage)(p.context, self.id, cp, style) != 0 }
        })
    }
    #[optimize(speed)]
    fn kerning(&mut self, left: u32, right: u32, style: u8) -> i8 {
        let result = self.engine.loan(self.id, style, |f| {
            f.map_or(Some(0), |f| f.kerning(left, right))
        });
        result.unwrap_or_else(|| {
            let p = &self.engine.provider;
            unsafe { (p.kern)(p.context, self.id, left, right, style) }
        })
    }
    #[optimize(speed)]
    fn ligature(&self, left: u32, right: u32, style: u8) -> u32 {
        self.engine
            .loan(self.id, style, |f| f.map_or(0, |f| f.ligature(left, right)))
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    fn has_advance_table(&self) -> bool {
        self.engine.family_value(self.id, |f| f.advance_table != 0)
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    fn resolve_style(&self, style: u8) -> u8 {
        self.engine
            .family_value(self.id, |f| f.resolved[usize::from(style & 3)])
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    #[optimize(speed)]
    fn advance(&self, cp: u32, style: u8) -> u16 {
        self.engine.loan(self.id, style, |f| {
            f.and_then(|f| f.advance(cp)).unwrap_or(0)
        })
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    #[optimize(speed)]
    fn ascender(&self, style: u8) -> i32 {
        self.engine
            .loan(self.id, style, |f| f.map_or(0, |f| f.data().ascender))
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    fn size_in_pixels(&self) -> f32 {
        let points = self.engine.family_value(self.id, |f| f.points);
        if points == 0 {
            f32::from(self.line_height())
        } else {
            f32::from(points) * super::FONT_RASTER_DPI as f32 / 72.0
        }
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    fn line_height(&self) -> u8 {
        self.engine
            .loan(self.id, 0, |f| f.map_or(0, |f| f.data().advance_y))
    }
}

impl super::FontRegistry for Engine {
    fn fallback_id(&self, id: i32) -> Option<i32> {
        self.family_value(id, |f| (f.has_fallback != 0).then_some(f.fallback))
    }
    fn contains(&self, id: i32) -> bool {
        self.exists(id)
    }
    fn has_codepoint(&self, id: i32, cp: u32, style: u8) -> bool {
        self.face(id).has_codepoint(cp, style)
    }
}

// Used only inside a synchronous walk after excluding all mutating handlers.
struct FlashFace<'a>(&'a Font<'a>);
impl FontFace for FlashFace<'_> {
    #[optimize(speed)]
    fn glyph(&mut self, cp: u32, _: u8) -> Option<Glyph> {
        match self.0.glyph(cp) {
            GlyphResult::Resident(g) | GlyphResult::Synthetic(g) => Some(glyph(g)),
            _ => None,
        }
    }
    fn has_codepoint(&self, cp: u32, _: u8) -> bool {
        self.0.has_codepoint(cp).unwrap_or(false)
    }
    fn kerning(&mut self, left: u32, right: u32, _: u8) -> i8 {
        self.0.kerning(left, right).unwrap_or(0)
    }
    #[optimize(speed)]
    fn ligature(&self, left: u32, right: u32, _: u8) -> u32 {
        self.0.ligature(left, right)
    }
    fn has_advance_table(&self) -> bool {
        false
    }
    fn resolve_style(&self, style: u8) -> u8 {
        style & 3
    }
    fn advance(&self, _: u32, _: u8) -> u16 {
        0
    }
    fn ascender(&self, _: u8) -> i32 {
        self.0.data().ascender
    }
    fn line_height(&self) -> u8 {
        self.0.data().advance_y
    }
}

pub(crate) fn bidi_workspace_byte(b: u8) -> bool {
    (0xd6..=0xdb).contains(&b)
}

#[optimize(speed)]
pub fn needs_bidi_workspace(text: &[u8], direction: i32) -> bool {
    direction == 1
        || text
            .iter()
            .take_while(|&&b| b != 0)
            .any(|&b| bidi_workspace_byte(b))
}

#[cfg(feature = "complex-shaping")]
#[optimize(speed)]
pub fn needs_shaping(bytes: &[u8]) -> bool {
    bytes
        .windows(2)
        .any(|s| matches!(s, [0xe0, 0xa4..=0xb7] | [0xf3, 0xb0..=0xbf] | [0xf4, _]))
}

#[optimize(speed)]
pub fn with_font_visual<T>(
    provider: &Provider,
    font: i32,
    style: u8,
    text: &[u8],
    direction: i32,
    mut f: impl FnMut(&[u8]) -> T,
) -> T {
    with_visual(provider, text, direction, |bytes| {
        with_shaping(provider, font, style, bytes, &mut f)
    })
}

// Measurement and drawing share this boundary to keep the rewrite buffer
// out of their callers' frames.
#[inline(never)]
#[optimize(speed)]
pub fn with_shaping<T>(
    provider: &Provider,
    font: i32,
    style: u8,
    bytes: &[u8],
    f: &mut impl FnMut(&[u8]) -> T,
) -> T {
    shape(provider, font, style, bytes, f)
}

#[inline(always)]
#[optimize(speed)]
fn shape<T>(
    provider: &Provider,
    font: i32,
    style: u8,
    bytes: &[u8],
    f: &mut impl FnMut(&[u8]) -> T,
) -> T {
    // A single callback site keeps the renderer in this frame. A rewrite
    // owns its buffer until the callback returns, including on fallback.
    #[cfg(feature = "complex-shaping")]
    let mut out;
    #[cfg(feature = "complex-shaping")]
    let bytes = if needs_shaping(bytes) {
        out = xp_shape::text::Bytes::new();
        super::shaping::rewrite(provider, font, style, bytes, &mut out)
    } else {
        bytes
    };
    #[cfg(not(feature = "complex-shaping"))]
    let _ = (provider, font, style);
    f(bytes)
}

#[optimize(speed)]
pub fn with_visual<T>(
    provider: &Provider,
    text: &[u8],
    direction: i32,
    f: impl FnOnce(&[u8]) -> T,
) -> T {
    if !needs_bidi_workspace(text, direction) {
        return f(text);
    }
    unsafe {
        let work = (provider.bidi_acquire)();
        if work.is_null() {
            return f(text);
        }
        let visual = match bidi::visual_diagnostic(text, direction, &mut *work) {
            Ok(visual) if !visual.is_empty() => visual,
            Err(bidi::VisualError::TooLong) => {
                provider.report(DiagnosticEvent::BidiLimit, bidi::MAX_LINE as u32);
                text
            }
            _ => text,
        };
        let result = f(visual);
        (provider.bidi_release)();
        result
    }
}

/// A selected EpdFont's stable data slot, reread after every owner callback.
/// No table reference survives a bitmap emission, glyph miss, or kerning call.
pub struct DrawingFace<'a> {
    slot: *const *const crate::font::raw::FontData,
    provider: &'a Provider,
    id: i32,
    frozen: Option<&'a Engine>,
    glyph_cp: u32,
    glyph_ptr: *const core::ffi::c_void,
}
impl<'a> DrawingFace<'a> {
    /// # Safety
    /// The slot and provider stay live and serialized for the draw. Callbacks
    /// may replace its tables, but cannot unregister or replace the EpdFont owner.
    pub unsafe fn new(
        slot: *const *const crate::font::raw::FontData,
        provider: &'a Provider,
        id: i32,
    ) -> Self {
        Self {
            slot,
            provider,
            id,
            frozen: None,
            glyph_cp: 0,
            glyph_ptr: core::ptr::null(),
        }
    }
    // Keep the original codepoint for placement and kerning. Only the bitmap changes.
    pub fn use_resident_fallback(&mut self, engine: &'a Engine) {
        self.frozen = Some(engine);
    }
    #[inline]
    #[optimize(speed)]
    fn loan<T>(&self, query: impl FnOnce(&Font<'_>) -> T) -> T {
        query(&unsafe { Font::new(&**self.slot) })
    }
}
impl FontFace for DrawingFace<'_> {
    #[optimize(speed)]
    fn glyph_pointer(&self, cp: u32) -> *const core::ffi::c_void {
        if cp == self.glyph_cp {
            self.glyph_ptr
        } else {
            core::ptr::null()
        }
    }
    #[inline(never)]
    #[optimize(speed)]
    fn glyph(&mut self, cp: u32, style: u8) -> Option<Glyph> {
        let mut lookup = self.loan(|font| font.glyph_with_pointer(cp));
        if let (GlyphResult::NotResident, Some(engine)) = (lookup.0, self.frozen) {
            let replacement = engine.bitmap_codepoint(self.id, cp, style);
            if replacement != cp {
                lookup = self.loan(|font| font.glyph_with_pointer(replacement));
            }
        }
        let (result, ptr) = lookup;
        self.glyph_cp = cp;
        self.glyph_ptr = ptr;
        match result {
            GlyphResult::Resident(g) | GlyphResult::Synthetic(g) => Some(glyph(g)),
            GlyphResult::Missing => None,
            GlyphResult::NotResident => {
                let mut g = Glyph::default();
                let p = self.provider;
                (unsafe { (p.glyph)(p.context, self.id, cp, style, &mut g) } != 0).then_some(g)
            }
        }
    }
    fn has_codepoint(&self, cp: u32, style: u8) -> bool {
        self.loan(|font| font.has_codepoint(cp)).unwrap_or_else(|| {
            let p = self.provider;
            unsafe { (p.coverage)(p.context, self.id, cp, style) != 0 }
        })
    }
    #[inline(always)]
    #[optimize(speed)]
    fn kerning(&mut self, left: u32, right: u32, style: u8) -> i8 {
        self.loan(|font| font.kerning(left, right))
            .unwrap_or_else(|| {
                let p = self.provider;
                unsafe { (p.kern)(p.context, self.id, left, right, style) }
            })
    }
    #[inline(always)]
    #[optimize(speed)]
    fn ligature(&self, left: u32, right: u32, _: u8) -> u32 {
        self.loan(|font| font.ligature(left, right))
    }
    fn has_advance_table(&self) -> bool {
        false
    }
    fn resolve_style(&self, style: u8) -> u8 {
        style & 3
    }
    fn advance(&self, _: u32, _: u8) -> u16 {
        0
    }
    fn ascender(&self, _: u8) -> i32 {
        self.loan(|font| font.data().ascender)
    }
    fn line_height(&self) -> u8 {
        self.loan(|font| font.data().advance_y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::raw::{Advance, FontData};
    use core::sync::atomic::AtomicU32;

    const TABLES: [&[Advance]; 4] = [
        &[Advance {
            codepoint: 32,
            advance_x: 37,
        }],
        &[Advance {
            codepoint: 32,
            advance_x: 0,
        }],
        &[Advance {
            codepoint: 33,
            advance_x: 9,
        }],
        &[
            Advance {
                codepoint: 31,
                advance_x: 4,
            },
            Advance {
                codepoint: 32,
                advance_x: 200,
            },
        ],
    ];
    static GENERATION: AtomicU32 = AtomicU32::new(1);

    fn empty_font() -> FontData {
        FontData {
            bitmap: ptr::null(),
            glyph: ptr::null(),
            intervals: ptr::null(),
            interval_count: 0,
            advance_y: 0,
            ascender: 0,
            descender: 0,
            is2_bit: false,
            compact: false,
            groups: ptr::null(),
            group_count: 0,
            glyph_to_group: ptr::null(),
            kern_left_classes: ptr::null(),
            kern_right_classes: ptr::null(),
            kern_left_codepoints: ptr::null(),
            kern_left_class_ids: ptr::null(),
            kern_right_codepoints: ptr::null(),
            kern_right_class_ids: ptr::null(),
            kern_matrix: ptr::null(),
            kern_row_offsets: ptr::null(),
            kern_sparse_cols: ptr::null(),
            kern_sparse_values: ptr::null(),
            kern_left_entry_count: 0,
            kern_right_entry_count: 0,
            kern_left_class_count: 0,
            kern_right_class_count: 0,
            ligature_pairs: ptr::null(),
            ligature_pair_count: 0,
            glyph_miss_handler: None,
            glyph_miss_ctx: ptr::null_mut(),
            coverage_handler: None,
            vector_bitmap_handler: None,
            kern_handler: None,
        }
    }

    // The id selects the family shape: table flag, table per style, style remap, null views.
    unsafe extern "C" fn family(context: *mut c_void, id: i32, out: *mut Family) {
        let id = id as u32;
        let out = unsafe { &mut *out };
        out.sd = u8::from(id & 32 == 0);
        out.advance_table = u8::from(id & 1 != 0);
        for style in 0..4u32 {
            out.resolved[style as usize] = if id & 8 != 0 {
                (3 - style) as u8
            } else {
                style as u8
            };
            let table = TABLES[((id >> 1) + style) as usize % 4];
            out.styles[style as usize] = SdView {
                data: if id & 16 != 0 && style % 2 == 1 {
                    ptr::null()
                } else {
                    context.cast()
                },
                advances: table.as_ptr(),
                advance_count: table.len() as u32,
                ..Family::EMPTY.styles[0]
            };
        }
    }
    unsafe extern "C" fn glyph(_: *mut c_void, _: i32, cp: u32, style: u8, out: *mut Glyph) -> u8 {
        unsafe { (*out).advance = (cp + u32::from(style) * 7) as _ };
        1
    }
    extern "C" fn coverage(_: *mut c_void, _: i32, _: u32, _: u8) -> u8 {
        1
    }
    extern "C" fn kern(_: *mut c_void, _: i32, left: u32, right: u32, _: u8) -> i8 {
        (left as i8).wrapping_sub(right as i8) % 5
    }
    extern "C" fn no_bidi() -> *mut bidi::Workspace {
        ptr::null_mut()
    }
    extern "C" fn release() {}
    extern "C" fn prewarm(_: *mut c_void, _: i32, _: *const u8, _: usize, _: u8) {}

    fn provider(data: &mut FontData) -> Provider {
        Provider {
            context: ptr::from_mut(data).cast(),
            generation: &GENERATION,
            family,
            glyph,
            coverage,
            kern,
            bidi_acquire: no_bidi,
            bidi_release: release,
            prewarm,
            diagnostic: None,
            companion: None,
        }
    }

    #[test]
    fn frozen_sd_miss_keeps_the_original_key_and_borrows_the_replacement() {
        use crate::font::raw::{Glyph as Record, Interval};
        extern "C" fn miss(_: *mut c_void, _: u32) -> *const Record {
            ptr::null()
        }
        let mut data = empty_font();
        let replacement = Record {
            width: 0,
            height: 0,
            advance_x: 173,
            left: 0,
            top: 0,
            data_length: 0,
            data_offset: 0,
        };
        let interval = Interval {
            first: 0xfffd,
            last: 0xfffd,
            offset: 0,
        };
        data.intervals = &interval;
        data.interval_count = 1;
        data.glyph = &replacement;
        data.glyph_miss_handler = Some(miss);
        unsafe extern "C" fn sd_family(ctx: *mut c_void, id: i32, out: *mut Family) {
            static COVERAGE: [Interval; 2] = [
                Interval {
                    first: 65,
                    last: 65,
                    offset: 0,
                },
                Interval {
                    first: 0xfffd,
                    last: 0xfffd,
                    offset: 1,
                },
            ];
            unsafe {
                family(ctx, id, out);
                for view in &mut (*out).styles {
                    view.full_intervals = COVERAGE.as_ptr();
                    view.coverage_count = 2;
                }
            }
        }
        let provider = Provider {
            family: sd_family,
            ..provider(&mut data)
        };
        let engine = unsafe { Engine::new(provider) };
        let slot = ptr::from_ref(&data);
        let mut face = unsafe { DrawingFace::new(&slot, &provider, 0) };
        let cp = 0x5e9;
        assert_eq!(face.glyph(cp, 0).unwrap().advance, cp as u16);
        assert!(face.glyph_pointer(cp).is_null());
        face.use_resident_fallback(&engine);
        assert_eq!(face.glyph(cp, 0).unwrap().advance, 173);
        assert_eq!(face.glyph_pointer(cp), ptr::from_ref(&replacement).cast());
        assert!(face.glyph_pointer(0xfffd).is_null());
        // A covered letter outside the current page cache still takes the miss path.
        assert_eq!(face.glyph(65, 0).unwrap().advance, 65);
        assert!(face.glyph_pointer(65).is_null());
    }

    #[test]
    fn companion_advances_match_mixed_case_placements() {
        unsafe extern "C" fn metric(_: *mut c_void, id: i32, _: u32, _: u8, out: *mut Glyph) -> u8 {
            (*out).advance = if id == 2 { 80 } else { 160 };
            1
        }
        extern "C" fn companion(_: *mut c_void, _: i32, _: u8) -> i32 {
            2
        }
        let mut data = empty_font();
        extern "C" fn miss(_: *mut c_void, _: u32) -> *const crate::font::raw::Glyph {
            ptr::null()
        }
        data.glyph_miss_handler = Some(miss);
        let mut p = provider(&mut data);
        p.companion = Some(companion);
        p.glyph = metric;
        let engine = unsafe { Engine::new(p) };
        let style = super::super::SMALL_CAPS;
        assert_eq!(engine.companion(0, style | super::super::SUP, false), None);
        let mut index = 0;
        super::super::draw::walk_pair(
            &mut engine.face(0),
            Some(&mut engine.face(2)),
            Codepoints(b"AaA"),
            style,
            0,
            false,
            &mut |_| {},
            &mut |place, small| {
                assert_eq!(place.x, [0, 10, 15][index]);
                assert_eq!(place.codepoint, u32::from(b'A'));
                assert_eq!(small, index == 1);
                assert_eq!(place.scale_den, 1);
                index += 1;
            },
        );
        assert_eq!(index, 3);
        assert_eq!(
            engine.visual_advance(0, b"AaA", style, 0, MeasureMode::Layout),
            25
        );
    }

    #[test]
    fn gap_equals_space_advance_for_every_family_shape() {
        let mut data = empty_font();
        let engine = unsafe { Engine::new(provider(&mut data)) };
        for id in 0..64 {
            for style in 0..8 {
                for (left, right) in [(0, 0), (65, 66), (0xac00, 33)] {
                    let expected =
                        super::super::space_advance(&mut engine.face(id), left, right, style);
                    assert_eq!(
                        engine.gap(id, left, right, style),
                        expected,
                        "{id} {style} {left}"
                    );
                }
            }
        }
    }
}
