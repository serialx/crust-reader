//! One serialized cache owner; native leaves retain SDK and temporary font resources.
use crate::font_registry::{self as fonts, Owner};
use core::{
    ffi::{c_char, c_void, CStr},
    ptr,
};
use xp_core::{
    font::{
        raw::{FontData, Glyph},
        runtime::{Backend, ClearKind, Physical, Prewarm, SdFontCacheCompat},
    },
    glyph::{Bitmap, BitmapSource, Draw, Kind},
};

unsafe extern "C" {
    fn fiFontMalloc(bytes: usize) -> *mut c_void;
    fn fiFontFree(bytes: *mut c_void);
    #[cfg(not(crust_shipping))]
    fn esp_timer_get_time() -> i64;
    // SAFETY: The heap query sums free bytes for any capability mask.
    safe fn heap_caps_get_free_size(caps: u32) -> usize;
    fn xp_native_font_cache_diagnostic(
        font: *const FontData,
        event: u32,
        a: u32,
        b: u32,
        c: u32,
        d: u32,
    );
    #[cfg(feature = "app-test")]
    fn xp_native_font_compat_resolve(native: *mut c_void, font: i32, style: u8) -> u8;
    #[cfg(feature = "app-test")]
    fn xp_native_font_compat_prewarm(
        native: *mut c_void,
        font: i32,
        backend: u8,
        text: *const c_char,
        styles: u8,
        metadata: u8,
        kern_lig: u8,
        accumulate: u8,
    ) -> i32;
    #[cfg(feature = "app-test")]
    fn xp_native_font_compat_clear(native: *mut c_void, font: i32, backend: u8, resident: u8);
    #[cfg(feature = "app-test")]
    fn xp_native_font_compat_reset(native: *mut c_void, font: i32);
    #[cfg(feature = "app-test")]
    fn xp_native_sd_font_bitmap(font: *const FontData, glyph: *const Glyph) -> *const u8;
}
struct Compat(*const Owner);
impl SdFontCacheCompat for Compat {
    unsafe fn resolve_style(&mut self, font: i32, style: u8) -> u8 {
        if let Some(resolved) = crate::font_sd::resolve(self.0, font, style) {
            return resolved;
        }
        #[cfg(feature = "app-test")]
        {
            xp_native_font_compat_resolve((*self.0).native, font, style)
        }
        #[cfg(not(feature = "app-test"))]
        style
    }
    unsafe fn prewarm(&mut self, font: i32, backend: Backend, request: Prewarm<'_>) -> i32 {
        if backend == Backend::Sd {
            if let Some(missed) = crate::font_sd::prewarm(self.0, font, request) {
                return missed;
            }
            #[cfg(not(feature = "app-test"))]
            return 0;
        }
        #[cfg(feature = "vector-fonts")]
        if backend == Backend::Vector {
            return crate::font_vector::prewarm(self.0, font, request);
        }
        #[cfg(not(feature = "app-test"))]
        {
            0
        }
        #[cfg(feature = "app-test")]
        xp_native_font_compat_prewarm(
            (*self.0).native,
            font,
            backend as u8,
            request.text.as_ptr(),
            request.styles,
            u8::from(request.metadata_only),
            u8::from(request.load_kern_lig),
            u8::from(request.accumulate),
        )
    }
    unsafe fn clear(&mut self, font: i32, backend: Backend, kind: ClearKind) {
        if backend == Backend::Sd {
            #[cfg(feature = "app-test")]
            if crate::font_sd::clear(self.0, font, kind) {
                return;
            }
            #[cfg(not(feature = "app-test"))]
            crate::font_sd::clear(self.0, font, kind);
        }
        #[cfg(feature = "vector-fonts")]
        if backend == Backend::Vector {
            crate::font_vector::clear(self.0, font, kind);
            #[cfg(feature = "app-test")]
            return;
        }
        #[cfg(feature = "app-test")]
        xp_native_font_compat_clear(
            (*self.0).native,
            font,
            backend as u8,
            u8::from(kind == ClearKind::Resident),
        );
    }
    unsafe fn reset_stats(&mut self, font: i32) {
        if !crate::font_sd::reset(self.0, font) {
            #[cfg(feature = "app-test")]
            xp_native_font_compat_reset((*self.0).native, font);
        }
    }
}
unsafe extern "C" fn allocate(bytes: usize) -> *mut u8 {
    fiFontMalloc(bytes).cast()
}
unsafe extern "C" fn free(bytes: *mut u8) {
    fiFontFree(bytes.cast());
}
unsafe extern "C" fn clock(microseconds: bool) -> u32 {
    #[cfg(crust_shipping)]
    let us = crust_platform::micros();
    #[cfg(not(crust_shipping))]
    let us = esp_timer_get_time() as u64;
    if microseconds {
        us as u32
    } else {
        (us / 1000) as u32
    }
}
unsafe extern "C" fn generation(_: *mut c_void, registry: *const xp_core::font::loaded::Registry) {
    (*registry).invalidate();
}
unsafe extern "C" fn diagnostic(
    _: *mut c_void,
    font: *const FontData,
    event: u32,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
) {
    xp_native_font_cache_diagnostic(font, event, a, b, c, d);
}
pub(crate) fn physical() -> &'static Physical {
    &Physical {
        context: ptr::null_mut(),
        alloc: allocate,
        free,
        clock,
        generation,
        diagnostic: Some(diagnostic),
    }
}
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
pub(crate) mod screen {
    #[cfg(all(feature = "app-test", feature = "sd-font-catalog"))]
    pub(crate) mod trace {
        use super::*;
        type Observer = extern "C" fn(i32, u8, u32, bool);
        static mut OBSERVER: Option<Observer> = None;

        /// # Safety
        /// Install only in a single-threaded host fixture, outside font calls.
        /// The callback must stay live and must not reenter the font owner.
        #[no_mangle]
        pub unsafe extern "C" fn xp_test_screen_glyphs(observer: Option<Observer>) {
            OBSERVER = observer;
        }

        pub unsafe fn admitted(id: i32, request: &Prewarm<'_>) {
            let Some(emit) = OBSERVER else { return };
            let mut pos = 0;
            while let Some(cp) = xp_core::utf8::next(request.text.to_bytes(), &mut pos) {
                emit(id, request.styles.trailing_zeros() as u8, cp, false);
            }
        }

        pub unsafe fn placed(id: i32, style: u8, cp: u32) {
            if let Some(emit) = OBSERVER {
                emit(id, style, cp, true);
            }
        }
        pub unsafe fn pixel(context: *mut c_void, cp: u32) {
            let Some(emit) = OBSERVER else { return };
            let GlyphContext { owner, slot } = *context.cast::<GlyphContext>();
            let cache = &*(*owner).cache.get();
            if !cache.screen_resident() || cache.scanning_pixels() || cache.file_metrics() {
                return;
            }
            for saved in &(*owner).builtin_ui {
                let Some(entry) = (*owner).registry.find(saved.id) else {
                    continue;
                };
                if !entry.slots.contains(&slot) {
                    continue;
                }
                let data = slot.read();
                let ctx = (*data).glyph_miss_ctx;
                if !ctx.is_null() && crate::font::xp_font_coverage(data, cp) {
                    // The SD slot carries the physical style after fallback.
                    emit(saved.id, (ctx.addr() & 3) as u8, cp, true);
                }
                return;
            }
        }
    }

    use super::*;

    #[cfg(any(test, feature = "sd-font-catalog"))]
    pub(crate) unsafe fn report_miss(cp: u32, id: i32, style: u32) {
        xp_native_font_cache_diagnostic(ptr::null(), 14, cp, id as u32, style, 0);
    }

    /// Observe the original draw, including measurement and visual-order text.
    /// Return true only while replay borrows the already resident glyph tables.
    pub(crate) unsafe fn observe(owner: *const Owner, font: i32, style: u8, text: &[u8]) -> bool {
        let cache = &*(*owner).cache.get();
        if cache.file_metrics() {
            return true;
        }
        let ui = Owner::bitmap_ui(owner, font);
        if cache.checking_pixels() {
            if ui {
                return true;
            }
            let data = Owner::data(owner, font, style);
            let face = crate::font_sd::control(owner).face(font);
            if data.is_null()
                || !face.is_some_and(|face| {
                    !(*data).glyph_miss_ctx.is_null()
                        && face.contains_screen_pixels((*data).glyph_miss_ctx.addr() & 3, text)
                })
            {
                cache.reject_pixels();
            }
            if !cache.scanning_pixels() {
                return true;
            }
        }
        if cache.collecting_screen() || cache.scanning_pixels() {
            let data = Owner::data(owner, font, style);
            // A clipped label can measure a vector fallback but draw only a bitmap prefix.
            #[cfg(any(feature = "vector-fonts", feature = "app-test"))]
            if !data.is_null() && (*data).vector_bitmap_handler.is_some() {
                cache.decline_screen();
                return false;
            }
            if !data.is_null()
                && !(*data).glyph_miss_ctx.is_null()
                && (*data).vector_bitmap_handler.is_none()
            {
                let mut compat = Compat(owner);
                let resolved = compat.resolve_style(font, style & 3);
                let record = if ui {
                    xp_core::font::runtime::FontCacheOwner::record_ui
                } else {
                    xp_core::font::runtime::FontCacheOwner::record_resolved
                };
                record(cache, font, text, resolved | (style & 128), physical());
                if (*data).ligature_pair_count != 0 {
                    let table = xp_core::font::Font::new(&*data);
                    let mut pos = 0;
                    while let Some(cp) = xp_core::utf8::next(text, &mut pos) {
                        let joined = table.apply_ligatures(cp, text, &mut pos);
                        if joined != cp {
                            let mut bytes = [0; 4];
                            let n = xp_core::utf8::encode(joined, &mut bytes);
                            record(cache, font, &bytes[..n], resolved, physical());
                        }
                    }
                }
                // Metrics fall back to M and replacement. U+02BB can alias U+2018.
                // Truncation may start using an ellipsis only after widths become available.
                record(cache, font, "M�‘…".as_bytes(), resolved, physical());
            }
        }
        cache.screen_resident()
    }

    /// # Safety
    /// The host lends the initialized, serialized registry and a terminated visual-order string.
    #[cfg(feature = "app-test")]
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_observe(
        owner: *const Owner,
        font: i32,
        style: u8,
        text: *const c_char,
    ) -> bool {
        let cache = &*(*owner).cache.get();
        if !cache.collecting_screen() && !cache.checking_pixels() {
            return cache.screen_resident();
        }
        observe(owner, font, style, CStr::from_ptr(text).to_bytes())
    }

    // The buffered comparison path measures these glyphs outside text runs.
    // The UI binding order is small, body, title (SdCardFontSystem::applyUiFont).
    unsafe fn record_buffered_metrics(_owner: *const Owner) {
        #[cfg(feature = "sd-font-catalog")]
        for (slot, text) in [(0, b"0"), (2, b"H")] {
            let id = (*_owner).builtin_ui[slot].id;
            if id != 0 {
                (*(*_owner).cache.get()).record_ui(id, text, 0, physical());
            }
        }
    }

    /// # Safety
    /// The caller owns the serialized render operation until the matching end.
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_begin(owner: *const Owner) -> bool {
        if !(*(*owner).cache.get()).begin_screen() {
            return false;
        }
        record_buffered_metrics(owner);
        true
    }

    /// # Safety
    /// Capture is active and no glyph or source loan outlives the buffered draw.
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_seal(owner: *const Owner) -> bool {
        let sealed = (*(*owner).cache.get()).seal_screen(|font, request| {
            #[cfg(all(feature = "app-test", feature = "sd-font-catalog"))]
            trace::admitted(font, &request);
            let style = request.styles.trailing_zeros() as u8;
            let missed = Compat(owner).prewarm(font, Backend::Sd, request);
            if Owner::bitmap_ui(owner, font) {
                return true;
            }
            if missed < 0 {
                return false;
            }
            let data = Owner::data(owner, font, style);
            if data.is_null() {
                return false;
            }
            let mut pos = 0;
            while let Some(cp) = xp_core::utf8::next(request.text.to_bytes(), &mut pos) {
                if crate::font::xp_font_coverage(data, cp) {
                    let glyph = crate::font::xp_font_resident_glyph(data, cp);
                    if glyph.is_null() || ((*glyph).data_length > 0 && (*data).bitmap.is_null()) {
                        return false;
                    }
                }
            }
            true
        });
        if sealed {
            guard_sd_misses(owner, true);
        }
        sealed
    }

    /// # Safety
    /// The caller serializes font access through the matching screen end.
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_pin_resident(owner: *const Owner) -> bool {
        if !(*(*owner).cache.get()).begin_pixel_check() {
            return false;
        }
        guard_sd_misses(owner, true);
        true
    }

    /// # Safety
    /// A recorded SD UI already owns its metric scope. Only a separate reader
    /// font (for example a page preview) can need the shallow pixel scan.
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_scan_pixels(owner: *const Owner) -> bool {
        if (*(*owner).cache.get()).file_metrics() {
            return true;
        }
        if !(*(*owner).cache.get()).begin_pixel_scan() {
            return false;
        }
        guard_sd_misses(owner, true);
        true
    }

    /// # Safety
    /// The serialized page owner lends its stock prewarm text during capture.
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_page_pixels(
        owner: *const Owner,
        font: i32,
        text: *const c_char,
        styles: u8,
    ) -> bool {
        let bytes = CStr::from_ptr(text).to_bytes();
        let cache = &*(*owner).cache.get();
        for style in 0..4 {
            if styles & (1 << style) != 0 {
                if cache.file_metrics() && Owner::bitmap_ui(owner, font) {
                    cache.record_ui(font, bytes, style, physical());
                    if !crate::font_sd::control(owner)
                        .face(font)
                        .is_some_and(|face| face.contains_screen_pixels(style as usize, bytes))
                    {
                        cache.reject_pixels();
                    }
                } else {
                    observe(owner, font, style, bytes);
                }
            }
        }
        cache.pixels_valid()
    }

    #[repr(u8)]
    pub enum ScreenPixels {
        Failed,
        Resident,
        Reloaded,
        Bound,
        Degraded,
    }

    /// # Safety
    /// Widget loans have ended. Lend the stable plan or null on capture failure.
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_load_pixels(
        owner: *const Owner,
        mode: u8,
        list: *mut c_void,
    ) -> ScreenPixels {
        #[cfg(feature = "display-uc8253")]
        if (*(*owner).cache.get()).file_metrics() {
            const XP_PIXELS_OVER_LIST: u8 = 2;
            let mut degraded = false;
            let Some(plan) = list.cast::<crate::ui_plan::Plan>().as_mut() else {
                crate::ui_plan::files::xp_font_files_cancel(owner);
                return ScreenPixels::Failed;
            };
            return if !crate::ui_plan::files::bind(
                owner,
                plan,
                mode == XP_PIXELS_OVER_LIST,
                &mut degraded,
            ) {
                ScreenPixels::Failed
            } else if degraded {
                ScreenPixels::Degraded
            } else {
                ScreenPixels::Bound
            };
        }
        let _ = list;
        load_pixels(owner, mode != 0, false)
    }
    pub(crate) unsafe fn load_pixels(
        owner: *const Owner,
        load_kerning: bool,
        keep_list: bool,
    ) -> ScreenPixels {
        let cache = &*(*owner).cache.get();
        let resident = guard_sd_misses(owner, false) && cache.pixels_valid();
        if resident {
            cache.end_screen();
            return ScreenPixels::Resident;
        }
        let loaded = cache.take_pixel_scan()
            && cache.seal_screen(|id, mut request| {
                #[cfg(all(feature = "app-test", feature = "sd-font-catalog"))]
                trace::admitted(id, &request);
                // A popup move also reconstructs the list it covers.
                let ui = Owner::bitmap_ui(owner, id);
                request.accumulate = !ui || keep_list;
                request.load_kern_lig = load_kerning && !ui;
                crate::font_sd::prewarm(owner, id, request).is_some_and(|misses| misses >= 0 || ui)
            });
        cache.end_screen();
        if loaded {
            ScreenPixels::Reloaded
        } else {
            ScreenPixels::Failed
        }
    }

    pub(crate) struct PixelCheck(*const Owner);
    impl PixelCheck {
        pub(crate) unsafe fn begin(owner: *const Owner) -> Option<Self> {
            xp_font_screen_pin_resident(owner).then(|| Self(owner))
        }
        pub(crate) unsafe fn finish(self) -> Option<()> {
            let guard = core::mem::ManuallyDrop::new(self);
            xp_font_screen_end(guard.0).then_some(())
        }
    }
    impl Drop for PixelCheck {
        fn drop(&mut self) {
            unsafe {
                xp_font_screen_end(self.0);
            }
        }
    }

    pub(crate) unsafe fn guard_sd_misses(owner: *const Owner, active: bool) -> bool {
        let registry = &(*owner).registry;
        let mut valid = true;
        for index in 0..registry.len() {
            let id = registry.at(index).unwrap().id;
            if let Some(face) = crate::font_sd::control(owner).face(id) {
                if !face.set_screen_replay(active)
                    && (!Owner::bitmap_ui(owner, id)
                        || (*(*owner).cache.get()).scanning_pixels()
                        || (*(*owner).cache.get()).file_metrics())
                {
                    valid = false;
                }
            }
        }
        valid
    }

    /// # Safety
    /// The caller is ending its own capture and has finished using every band.
    #[no_mangle]
    pub unsafe extern "C" fn xp_font_screen_end(owner: *const Owner) -> bool {
        let cache = &*(*owner).cache.get();
        let valid =
            (!cache.screen_resident() || guard_sd_misses(owner, false)) && cache.pixels_valid();
        cache.end_screen();
        valid
    }
}

/// # Safety
/// The initialized owner is serialized; source/bitmap loans have ended.
pub(crate) unsafe fn begin(owner: *const Owner) {
    (*(*owner).cache.get()).begin(
        ptr::addr_of!((*owner).registry),
        physical(),
        &mut Compat(owner),
    );
}
/// # Safety
/// Same initialized, serialized owner contract as begin; no view survives prewarm.
pub(crate) unsafe fn finish(owner: *const Owner) {
    (*(*owner).cache.get()).finish(
        ptr::addr_of!((*owner).registry),
        physical(),
        &mut Compat(owner),
    );
}
/// # Safety
/// Same initialized, serialized owner contract as begin; this closes the scope.
pub(crate) unsafe fn end(owner: *const Owner) {
    (*(*owner).cache.get()).end(
        ptr::addr_of!((*owner).registry),
        physical(),
        &mut Compat(owner),
    );
}
#[cfg(any(test, feature = "display-uc8253"))]
mod presentation {
    use super::{release_now, Owner};
    use core::sync::atomic::{AtomicU32, Ordering};

    const PIN: u32 = 1 << 31;
    const WRITER: u32 = 1 << 5;

    fn update(state: &AtomicU32, f: impl Fn(u32) -> u32) -> u32 {
        let mut old = state.load(Ordering::Acquire);
        loop {
            let new = f(old);
            if new == old {
                return old;
            }
            #[cfg(target_has_atomic = "32")]
            let result = state.compare_exchange(old, new, Ordering::AcqRel, Ordering::Acquire);
            #[cfg(not(target_has_atomic = "32"))]
            let result = {
                // On the C3, rustc calls the five-argument libatomic ABI.
                // esp-radio also exports a symbol under this name, but
                // takes a sixth argument (weak). The board supplies the
                // five-argument implementation under a separate name.
                type P = *mut u32;
                extern "C" {
                    #[cfg_attr(crust_board_panic, link_name = "board_compare_exchange_4")]
                    fn __atomic_compare_exchange_4(p: P, e: P, v: u32, s: i32, f: i32) -> bool;
                }
                let mut expected = old;
                if unsafe { __atomic_compare_exchange_4(state.as_ptr(), &mut expected, new, 4, 2) }
                {
                    Ok(old)
                } else {
                    Err(expected)
                }
            };
            match result {
                Ok(_) => return old,
                Err(next) => old = next,
            }
        }
    }

    pub(crate) struct PresentationFonts(*const Owner);
    pub(crate) struct FontReadLease(PresentationFonts);
    impl FontReadLease {
        pub(crate) unsafe fn acquire(owner: *const Owner) -> Option<Self> {
            PresentationFonts::acquire(owner).map(Self)
        }
        // Both scopes exclude the same writers. Moving the guard preserves queued releases.
        pub(crate) fn into_presentation(self) -> PresentationFonts {
            self.0
        }
    }
    impl PresentationFonts {
        // The render lock owns the face registrations. Reserve the backing caches
        // before validating their glyphs, excluding even an in-progress eviction.
        pub(crate) unsafe fn acquire(owner: *const Owner) -> Option<Self> {
            let cache = &*owner.as_ref()?.cache.get();
            (update(&cache.presentation.bits, |s| if s == 0 { PIN } else { s }) == 0)
                .then(|| Self(owner))
        }
        #[cfg(test)]
        pub(crate) fn pending(&self) -> u32 {
            unsafe {
                (&*(*self.0).cache.get())
                    .presentation
                    .bits
                    .load(Ordering::Acquire)
                    & (WRITER - 1)
            }
        }
    }
    impl Drop for PresentationFonts {
        fn drop(&mut self) {
            unsafe {
                let state = &(&*(*self.0).cache.get()).presentation.bits;
                // Keep admission closed while delivering deferred frees.
                let pending = update(state, |_| WRITER) & (WRITER - 1);
                for operation in 0..=4 {
                    if pending & (1 << operation) != 0 {
                        release_now(self.0, operation);
                    }
                }
                update(state, |s| s - WRITER);
            }
        }
    }
    pub(super) unsafe fn release(owner: *const Owner, op: u8) -> usize {
        if op > 4 {
            return 0;
        }
        let state = &(&*(*owner).cache.get()).presentation.bits;
        let old = update(state, |s| {
            if s & PIN != 0 {
                s | (1 << op)
            } else {
                s + WRITER
            }
        });
        if old & PIN != 0 {
            return 0;
        }
        let freed = release_now(owner, op);
        update(state, |s| s - WRITER);
        freed
    }
}
#[cfg(any(test, feature = "display-uc8253"))]
pub(crate) use presentation::{FontReadLease, PresentationFonts};

/// # Safety
/// Owner and its registered faces remain live. Cache mutations outside a
/// resident presentation retain the caller's existing serialization contract.
pub(crate) unsafe fn release(owner: *const Owner, operation: u8) -> usize {
    // Shapers lend nothing to a presentation and have their own lock.
    if operation == EVICT_SHAPING {
        let before = heap_caps_get_free_size(1 << 12);
        crate::font_registry::release_shaping();
        return heap_caps_get_free_size(1 << 12).saturating_sub(before);
    }
    #[cfg(any(test, feature = "display-uc8253"))]
    return presentation::release(owner, operation);
    #[cfg(not(any(test, feature = "display-uc8253")))]
    release_now(owner, operation)
}
/// XP_FONT_EVICT_SHAPING
pub(crate) const EVICT_SHAPING: u8 = 5;

unsafe fn release_now(owner: *const Owner, operation: u8) -> usize {
    let cache = &*(*owner).cache.get();
    let registry = ptr::addr_of!((*owner).registry);
    if operation <= 1 {
        if operation == 1 {
            crate::font_registry::release_shaping();
        }
        cache.clear(
            registry,
            if operation == 0 {
                ClearKind::Frame
            } else {
                ClearKind::Resident
            },
            physical(),
            &mut Compat(owner),
        );
        return 0;
    }
    if operation > 4 || (operation == 2 && cache.scanning()) {
        return 0;
    }
    // Match MemoryManager's MemPool::Default (SDK MALLOC_CAP_DEFAULT).
    let before = heap_caps_get_free_size(1 << 12);
    match operation {
        2 => cache.clear(registry, ClearKind::Frame, physical(), &mut Compat(owner)),
        3 => cache.clear_backend(registry, Backend::Sd, ClearKind::Frame, &mut Compat(owner)),
        4 => cache.clear_backend(
            registry,
            Backend::Vector,
            ClearKind::Resident,
            &mut Compat(owner),
        ),
        _ => unreachable!(),
    }
    heap_caps_get_free_size(1 << 12).saturating_sub(before)
}

/// # Safety
/// Text is terminated and used synchronously; the owner/resources remain live.
pub(crate) unsafe fn prewarm_text(
    owner: *const Owner,
    font: i32,
    text: *const c_char,
    styles: u8,
    accumulate: u8,
) {
    if text.is_null() {
        return;
    }
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    if (*(*owner).cache.get()).checking_pixels()
        && crate::font_sd::control(owner).face(font).is_some()
    {
        for style in 0..4 {
            if styles & (1 << style) != 0 {
                screen::observe(owner, font, style, CStr::from_ptr(text).to_bytes());
            }
        }
        return;
    }
    (*(*owner).cache.get()).prewarm(
        ptr::addr_of!((*owner).registry),
        font,
        Prewarm {
            text: CStr::from_ptr(text),
            styles,
            metadata_only: false,
            load_kern_lig: true,
            accumulate: accumulate != 0,
        },
        physical(),
        &mut Compat(owner),
    );
}
/// # Safety
/// Text is terminated and borrowed only for this serialized scan operation.
pub(crate) unsafe fn record_text(owner: *const Owner, font: i32, text: *const c_char, style: u8) {
    if text.is_null() {
        return;
    }
    record_bytes(owner, font, CStr::from_ptr(text).to_bytes(), style);
}

pub(crate) unsafe fn record_bytes(owner: *const Owner, font: i32, text: &[u8], style: u8) {
    (*(*owner).cache.get()).record(
        ptr::addr_of!((*owner).registry),
        font,
        text,
        style,
        physical(),
        &mut Compat(owner),
    );
}
/// # Safety
/// Owner is initialized and serialized against mutation.
#[optimize(speed)]
pub(crate) unsafe fn scanning(owner: *const Owner) -> u8 {
    u8::from((&*(*owner).cache.get()).scanning())
}
// Native-origin adapters; Rust consumers call the operations above directly.
macro_rules! native_entry {
    ($export:ident => $operation:ident($($arg:ident: $kind:ty),*) $(-> $result:ty)?) => {
        /// # Safety
        /// Owner, text and source loans follow the corresponding Rust operation's contract.
        #[no_mangle]
        pub unsafe extern "C" fn $export($($arg: $kind),*) $(-> $result)? {
            $operation($($arg),*)
        }
    };
}
native_entry!(xp_font_frame_begin => begin(owner: *const Owner));
native_entry!(xp_font_frame_finish => finish(owner: *const Owner));
native_entry!(xp_font_frame_end => end(owner: *const Owner));
native_entry!(xp_font_cache_release => release(owner: *const Owner, operation: u8) -> usize);
native_entry!(xp_font_prewarm_text => prewarm_text(owner: *const Owner, font: i32, text: *const c_char, styles: u8, accumulate: u8));
native_entry!(xp_font_record_text => record_text(owner: *const Owner, font: i32, text: *const c_char, style: u8));
native_entry!(xp_font_scanning => scanning(owner: *const Owner) -> u8);

pub(crate) unsafe fn record_resolved(owner: *const Owner, font: i32, style: u8, text: *const u8) {
    (*(*owner).cache.get()).record_resolved(
        font,
        CStr::from_ptr(text.cast()).to_bytes(),
        style,
        physical(),
    );
}
#[inline(never)] // A missing glyph opens its file above this frame.
pub(crate) unsafe fn bitmap(
    owner: *const Owner,
    font: *const FontData,
    record: *const c_void,
) -> Bitmap {
    let decoded;
    let glyph = if !(*font).compact {
        record.cast::<Glyph>()
    } else {
        decoded = (*font).decode(record);
        &decoded
    };
    let data = if let Some(vector) = (*font).vector_bitmap_handler {
        vector((*font).glyph_miss_ctx, glyph)
    } else if !(*font).groups.is_null() {
        let index = if !(*font).compact {
            glyph.offset_from((*font).glyph) as u32
        } else {
            record
                .cast::<xp_core::font::raw::BuiltinGlyph>()
                .offset_from((*font).glyph.cast()) as u32
        };
        (*(*owner).cache.get()).bitmap(&*font, &*glyph, index, physical())
    } else if !(*font).glyph_miss_ctx.is_null() {
        #[cfg(feature = "app-test")]
        if crate::font_sd::is_native_test_face(owner, font) {
            return Bitmap {
                data: xp_native_sd_font_bitmap(font, glyph),
                len: u32::from((*glyph).data_length),
            };
        }
        #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
        if (*(*owner).cache.get()).checking_pixels() || (*(*owner).cache.get()).file_metrics() {
            let (face, style) =
                xp_core::sdfont::owner::FaceOwner::from_context((*font).glyph_miss_ctx);
            if let Some(data) = face.screen_glyph_bitmap(style, font, glyph) {
                data
            } else {
                (*(*owner).cache.get()).reject_pixels();
                ptr::null()
            }
        } else {
            crate::font_sd::bitmap(font, glyph)
        }
        #[cfg(not(any(feature = "display-uc8253", feature = "app-test")))]
        {
            crate::font_sd::bitmap(font, glyph)
        }
    } else {
        (*font).bitmap.add((*glyph).data_offset as usize)
    };
    Bitmap {
        data,
        len: if data.is_null() {
            0
        } else {
            (u32::from((*glyph).width)
                * u32::from((*glyph).height)
                * if (*font).is2_bit { 2 } else { 1 })
            .div_ceil(8)
        },
    }
}
#[repr(C)]
pub struct GlyphContext {
    pub(crate) owner: *const Owner,
    pub(crate) slot: *const *const FontData,
}
/// # Safety
/// Context and stable slot remain live; glyph/source loans follow the synchronous raster contract.
#[no_mangle]
pub unsafe extern "C" fn xp_font_glyph_miss(
    context: *mut c_void,
    cp: u32,
    resolved: *const c_void,
    draw: *mut Draw,
    source: *mut BitmapSource,
) -> Bitmap {
    let context = &*context.cast::<GlyphContext>();
    miss(context.owner, context.slot, cp, resolved, draw, source)
}
// An SD table without a bitmap (stub or metadata-only mini) has metrics only.
// Load an inked glyph through the face's overflow, as a stub lookup does.
// Screen checks and native test faces keep their own pixel sources in bitmap().
unsafe fn sd_pixels(
    owner: *const Owner,
    font: *const FontData,
    glyph: *const c_void,
    fallback: *const c_void,
    cp: u32,
) -> *const c_void {
    if glyph.is_null()
        || ptr::eq(glyph, fallback)
        || !(*font).bitmap.is_null()
        || !(*font).groups.is_null()
        || (*font).vector_bitmap_handler.is_some()
        || (*font).glyph_miss_ctx.is_null()
        || (*font).decode(glyph).data_length == 0
    {
        return glyph;
    }
    #[cfg(feature = "app-test")]
    if crate::font_sd::is_native_test_face(owner, font) {
        return glyph;
    }
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    if (*(*owner).cache.get()).checking_pixels() || (*(*owner).cache.get()).file_metrics() {
        return glyph;
    }
    #[cfg(not(any(feature = "display-uc8253", feature = "app-test")))]
    let _ = owner;
    match (*font).glyph_miss_handler {
        Some(load) => load((*font).glyph_miss_ctx, cp).cast(),
        None => ptr::null(),
    }
}
pub(crate) unsafe fn miss(
    owner: *const Owner,
    slot: *const *const FontData,
    cp: u32,
    resolved: *const c_void,
    draw: *mut Draw,
    source: *mut BitmapSource,
) -> Bitmap {
    let primary = slot;
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    let check_pixels =
        (*(*owner).cache.get()).checking_pixels() && !(*primary.read()).glyph_miss_ctx.is_null();
    #[cfg(not(any(feature = "display-uc8253", feature = "app-test")))]
    let check_pixels = false;
    let slot = if resolved.is_null() || check_pixels {
        fonts::paint_slot(owner, primary, cp)
    } else {
        primary
    };
    if slot.is_null() {
        return Bitmap::MISS;
    }
    let fallback = ptr::addr_of_mut!((*draw).glyph);
    let glyph = if !resolved.is_null() && slot == primary {
        resolved
    } else if (*draw).kind == Kind::Bilinear as u8 {
        crate::font::xp_font_lookup(slot.read(), cp)
    } else {
        crate::font::xp_font_metrics(slot.read(), cp, fallback)
    };
    let font = slot.read();
    let glyph = sd_pixels(owner, font, glyph, fallback.cast(), cp);
    let mut result = Bitmap::MISS;
    if glyph.is_null() {
        if (*draw).kind == Kind::Normal as u8 || (*draw).kind == Kind::Rotated as u8 {
            fonts::report(
                owner,
                xp_core::textm::native::DiagnosticEvent::MissingGlyph as u32,
                cp,
            );
        }
    } else {
        let solid = resolved.is_null() && ptr::eq(glyph, fallback.cast());
        if !solid {
            (*draw).glyph = (*font).decode(glyph);
        }
        (*draw).ascender = (*font).ascender;
        (*draw).two_bit = u8::from((*font).is2_bit);
        (*draw).solid = u8::from(solid);
        if (*draw).solid == 0 {
            result = bitmap(owner, font, glyph);
        }
    }
    fonts::xp_font_registry_source(owner, primary.read(), source);
    result
}

#[cfg(feature = "chapter-test")]
mod test_adapter {
    use super::*;
    use xp_core::font::{
        cache::{Cache, Services},
        runtime::FontCacheOwner,
    };
    unsafe extern "C" fn log(
        context: *mut c_void,
        _: *const FontData,
        event: u32,
        a: u32,
        b: u32,
        c: u32,
        d: u32,
    ) {
        let io = &*context.cast::<Services>();
        if let Some(diagnostic) = io.diagnostic {
            diagnostic(io.ctx, event, a, b, c, d);
        }
    }
    unsafe fn io(services: *const Services) -> Physical {
        Physical {
            context: services.cast_mut().cast(),
            alloc: (*services).alloc,
            free: (*services).free,
            clock: (*services).clock,
            generation,
            diagnostic: Some(log),
        }
    }
    unsafe extern "C" fn generation(
        context: *mut c_void,
        _: *const xp_core::font::loaded::Registry,
    ) {
        let services = &*context.cast::<Services>();
        (services.generation)(services.ctx);
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_init(owner: *mut FontCacheOwner) {
        FontCacheOwner::initialize(owner);
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_clear(owner: *mut FontCacheOwner, services: *const Services) {
        (*owner).clear_builtin(&io(services));
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_bitmap(
        owner: *mut FontCacheOwner,
        font: *const FontData,
        glyph: *const Glyph,
        index: u32,
        services: *const Services,
    ) -> *const u8 {
        (*owner).bitmap(&*font, &*glyph, index, &io(services))
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_prewarm(
        owner: *mut FontCacheOwner,
        font: *const FontData,
        text: *const c_char,
        services: *const Services,
    ) -> i32 {
        if font.is_null() || text.is_null() {
            return 0;
        }
        (*owner).prewarm_data(&*font, CStr::from_ptr(text).to_bytes(), &io(services))
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_reset_stats(owner: *const FontCacheOwner) {
        (*owner).reset_stats();
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_view(owner: *mut FontCacheOwner) -> *const Cache {
        (*owner).cache()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_owner_cache(owner: *const Owner) -> *mut FontCacheOwner {
        (*owner).cache.get()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_font_test_owner_bitmap(
        owner: *const Owner,
        font: *const FontData,
        glyph: *const Glyph,
    ) -> *const u8 {
        bitmap(owner, font, glyph.cast()).data
    }
}
