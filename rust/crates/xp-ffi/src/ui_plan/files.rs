//! Recorded UI owners lend the font registry from measurement through clipped pixel binding.
use super::*;
use crate::{
    font_registry::Owner,
    font_runtime::{self, screen},
    font_sd,
};

/// # Safety
/// Hold the render lock and keep the font registry stable through load or cancel.
#[no_mangle]
pub unsafe extern "C" fn xp_font_files_begin(owner: *const Owner) -> bool {
    #[cfg(feature = "sd-font-catalog")]
    {
        let ui = &(*owner).builtin_ui;
        if !ui.iter().any(|e| Owner::bitmap_ui(owner, e.id))
            || ui.iter().any(|e| {
                font_sd::control(owner)
                    .face(e.id)
                    .is_some_and(|face| face.records().is_some())
            })
            || !(*(*owner).cache.get()).begin_file_metrics()
        {
            return false;
        }
        screen::guard_sd_misses(owner, true);
        for e in ui {
            if let Some(face) = font_sd::control(owner).face(e.id) {
                face.allow_metric_reads();
            }
        }
        true
    }
    #[cfg(not(feature = "sd-font-catalog"))]
    {
        let _ = owner;
        false
    }
}

/// # Safety
/// Only the caller that acquired this metric scope can cancel it.
#[no_mangle]
pub unsafe extern "C" fn xp_font_files_cancel(owner: *const Owner) {
    if (*(*owner).cache.get()).file_metrics() {
        screen::guard_sd_misses(owner, false);
        (*(*owner).cache.get()).end_screen();
        release(owner);
    }
}

unsafe fn release(_owner: *const Owner) {
    #[cfg(feature = "sd-font-catalog")]
    for e in &(*_owner).builtin_ui {
        if let Some(face) = font_sd::control(_owner).face(e.id) {
            font_sd::metrics::end(face);
        }
    }
}

#[optimize(speed)]
pub(crate) unsafe fn bind(
    owner: *const Owner,
    plan: &mut Plan,
    keep_list: bool,
    degraded: &mut bool,
) -> bool {
    let cache = &*(*owner).cache.get();
    *degraded = !screen::guard_sd_misses(owner, false);
    if !cache.bind_file_metrics() {
        release(owner);
        return false;
    }
    let mut index = plan.arena.pending;
    while index != END {
        let d = plan.arena.get::<Pending>(index);
        let mut bytes = [0; 4];
        let n = xp_core::utf8::encode(d.cp, &mut bytes);
        let text = &bytes[..n];
        cache.record_ui(d.id, text, d.style, font_runtime::physical());
        if !font_sd::control(owner)
            .face(d.id)
            .is_some_and(|f| f.contains_screen_pixels(d.style as usize, text))
        {
            cache.reject_pixels();
        }
        index = d.previous;
    }
    #[cfg(feature = "sd-font-catalog")]
    for e in &(*owner).builtin_ui {
        if let Some(face) = font_sd::control(owner).face(e.id) {
            font_sd::metrics::close(face);
        }
    }
    let loaded = screen::load_pixels(owner, false, keep_list);
    release(owner);
    if matches!(loaded, screen::ScreenPixels::Failed) {
        return false;
    }
    let Some(pin) = screen::PixelCheck::begin(owner) else {
        return false;
    };
    let ok = plan.bind_files(owner, degraded).is_some();
    pin.finish().is_some() && ok
}

impl Plan {
    unsafe fn bind_files(&mut self, owner: *const Owner, degraded: &mut bool) -> Option<()> {
        while self.arena.pending != END {
            let index = self.arena.pending;
            let d = self.arena.get::<Pending>(index);
            #[cfg(all(feature = "app-test", feature = "sd-font-catalog"))]
            crate::font_runtime::screen::trace::placed(d.id, d.style, d.cp);
            let primary = Owner::slot(owner, d.id, d.style);
            #[cfg(feature = "sd-font-catalog")]
            let slot = crate::font_registry::glyph_slot(owner, d.id, d.style, d.cp, false);
            #[cfg(not(feature = "sd-font-catalog"))]
            let slot = primary;
            if slot.is_null() {
                return None;
            }
            *degraded |= slot != primary;
            let data = slot.read();
            let glyph = crate::font::xp_font_lookup(data, d.cp);
            if glyph.is_null() {
                return None;
            }
            let g = (*data).decode(glyph);
            let bits = font_runtime::bitmap(owner, data, glyph);
            let bitmap = Bitmap {
                bits: bits.data,
                width: g.width,
                height: g.height,
                two_bit: (*data).is2_bit,
                kind: d.kind,
            };
            if bits.data.is_null() || (bits.len as usize) < extent(bitmap) {
                return None;
            }
            self.copy_bitmap(index, bitmap)?;
            self.arena.pending = d.previous;
        }
        Some(())
    }
}
