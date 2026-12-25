//! Native-origin registration and UI queries share the Rust loaded-font owner.
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    mem::{align_of, size_of},
    ptr,
    sync::atomic::AtomicU32,
};
use xp_core::font::loaded::{Entry, Registry};
use xp_core::{
    font::raw::FontData,
    glyph::BitmapSource,
    textm::{
        native::{Family, Provider},
        Glyph,
    },
};

extern "C" {
    #[cfg(feature = "app-test")]
    fn xp_native_sd_font_view(
        native: *mut c_void,
        font: i32,
        family: *mut Family,
        source: *mut BitmapSource,
    );
    #[cfg(feature = "app-test")]
    pub(crate) fn xp_native_sd_font_resident_slice(
        native: *mut c_void,
        font: i32,
        style: u8,
        text: *const u8,
        len: usize,
        metadata: u8,
    );
    #[cfg(any(not(feature = "sd-font-catalog"), feature = "app-test"))]
    pub(crate) fn xp_native_sd_font_load(native: *mut c_void, font: i32) -> u8;
    fn xp_native_font_diagnostic(native: *mut c_void, event: u32, value: u32);
    fn xp_native_bidi_acquire(size: usize, alignment: usize) -> *mut xp_core::bidi::Workspace;
    pub(crate) fn xp_native_bidi_release();
}

pub(crate) unsafe extern "C" fn acquire_bidi() -> *mut xp_core::bidi::Workspace {
    xp_native_bidi_acquire(
        size_of::<xp_core::bidi::Workspace>(),
        align_of::<xp_core::bidi::Workspace>(),
    )
}

#[repr(C)]
pub(crate) struct Owner {
    pub(crate) registry: Registry,
    pub(crate) native: *mut c_void,
    pub(crate) cache: UnsafeCell<xp_core::font::runtime::FontCacheOwner>,
    pub(crate) sd: UnsafeCell<xp_core::sdfont::control::Control<'static>>,
    #[cfg(feature = "vector-fonts")]
    pub(crate) vector: UnsafeCell<crate::font_vector::State>,
    pub(crate) intervals: xp_core::sdfont::parser::IntervalRegistry,
    #[cfg(any(test, feature = "sd-font-catalog"))]
    pub(crate) catalog: crate::font_sd::catalog::State,
    #[cfg(any(test, feature = "sd-font-catalog"))]
    pub(crate) builtin_ui: [Entry; 3],
}
#[repr(C)]
pub union QueryResult {
    value: usize,
    slot: *const *const FontData,
}

impl Owner {
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    pub(crate) unsafe fn bitmap_ui(owner: *const Self, id: i32) -> bool {
        #[cfg(feature = "sd-font-catalog")]
        if id != 0 && (*owner).builtin_ui.iter().any(|e| e.id == id) {
            return crate::font_sd::control(owner).face(id).is_some();
        }
        let _ = (owner, id);
        false
    }

    #[optimize(speed)]
    pub(crate) unsafe fn slot(owner: *const Self, id: i32, style: u8) -> *const *const FontData {
        (*owner).registry.slot(id, style)
    }
    // Keep menu font lookups inline even when other renderers change LTO decisions.
    #[cfg_attr(feature = "display-uc8253", inline(always))]
    pub(crate) unsafe fn data(owner: *const Self, id: i32, style: u8) -> *const FontData {
        let slot = Self::slot(owner, id, style);
        if slot.is_null() {
            ptr::null()
        } else {
            slot.read()
        }
    }
    pub(crate) unsafe fn ensure(owner: *const Self, id: i32) -> bool {
        #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
        if (*(*owner).cache.get()).screen_resident() {
            let present = (*owner).registry.contains(id);
            if !present && (*(*owner).cache.get()).checking_pixels() {
                (*(*owner).cache.get()).reject_pixels();
            }
            return present;
        }
        #[cfg(not(any(test, feature = "sd-font-catalog")))]
        {
            let native = (*owner).native;
            xp_core::font::loaded::ensure(ptr::addr_of!((*owner).registry), id, |id| {
                xp_native_sd_font_load(native, id) != 0
            })
        }
        #[cfg(any(test, feature = "sd-font-catalog"))]
        {
            xp_core::font::loaded::ensure(ptr::addr_of!((*owner).registry), id, |id| {
                if crate::font_sd::catalog::ensure_id(owner, id) {
                    return true;
                }
                #[cfg(feature = "app-test")]
                {
                    xp_native_sd_font_load((*owner).native, id) != 0
                }
                #[cfg(not(feature = "app-test"))]
                {
                    false
                }
            })
        }
    }
}

#[cfg(feature = "complex-shaping")]
#[no_mangle]
unsafe fn xp_shape_visual(
    provider: &Provider,
    id: i32,
    style: u8,
    text: &[u8],
    storage: *mut usize,
    length: &mut usize,
) -> *const u8 {
    #[repr(C)]
    struct Source {
        path: *const core::ffi::c_char,
        style: u32,
        #[cfg(feature = "vector-fonts")]
        scale: u32,
        #[cfg(feature = "vector-fonts")]
        mode: u8,
        #[cfg(feature = "vector-fonts")]
        data: *const u8,
        #[cfg(feature = "vector-fonts")]
        len: u32,
        #[cfg(feature = "vector-fonts")]
        file: *mut c_void,
        #[cfg(feature = "vector-fonts")]
        size: u32,
    }
    extern "C" {
        fn xp_native_shape(
            storage: *mut usize,
            source: *mut Source,
            bytes: *const u8,
            len: usize,
            size: &mut usize,
        ) -> *const u8;
    }
    #[cfg(feature = "display-uc8253")]
    let provider = crate::page_render::gray::shaping_provider(provider);
    let mut source: Source = core::mem::zeroed();
    if core::ptr::fn_addr_eq(
        provider.family,
        family as unsafe extern "C" fn(*mut c_void, i32, *mut Family),
    ) {
        let owner = provider.context.cast::<Owner>();
        if let Some(actual) = crate::font_sd::resolve(owner, id, style & 3) {
            source.style = u32::from(actual);
            if let Some(face) = crate::font_sd::control(owner).face(id) {
                source.path = face.path().as_ptr();
            }
        }
        #[cfg(feature = "vector-fonts")]
        if let Some((font, scale)) = crate::font_vector::shape_source(owner, id, style) {
            source.scale = scale;
            source.mode = font.mode;
            source.data = font.data;
            source.len = font.length;
            source.file = font.file;
            source.size = font.size;
        }
    }
    xp_native_shape(storage, &mut source, text.as_ptr(), text.len(), length)
}

#[optimize(speed)]
unsafe extern "C" fn family(context: *mut c_void, id: i32, out: *mut Family) {
    let owner = context.cast::<Owner>();
    let Some(entry) = (*owner).registry.find(id) else {
        return;
    };
    (*out).fallback = entry.fallback;
    (*out).points = entry.points as u8;
    (*out).has_fallback = u8::from(entry.fallback != 0);
    for style in 0..4 {
        (*out).styles[style].data = entry.slot(style as u8).read();
        (*out).resolved[style] = style as u8;
    }
    let data = (*out).styles[0].data;
    if !data.is_null()
        && !(*data).glyph_miss_ctx.is_null()
        && (*data).vector_bitmap_handler.is_none()
    {
        if let Some(face) = crate::font_sd::control(owner).face(id) {
            face.metric_view(&mut *out);
        } else {
            #[cfg(feature = "app-test")]
            xp_native_sd_font_view((*owner).native, id, out, ptr::null_mut());
        }
    }
    // UI coverage is the union of the dynamic face and its built-in.
    // The ordinary SD advance and interval views describe only the first.
    #[cfg(any(test, feature = "sd-font-catalog"))]
    if (*out).sd != 0 && (*owner).builtin_ui.iter().any(|e| e.id == id) {
        (*out).sd = 2;
        (*out).advance_table = 0;
    }
}

#[cfg(any(test, feature = "sd-font-catalog"))]
#[optimize(speed)]
pub(crate) unsafe fn glyph_slot(
    owner: *const Owner,
    id: i32,
    style: u8,
    cp: u32,
    coverage_only: bool,
) -> *const *const FontData {
    let primary = Owner::slot(owner, id, style);
    #[cfg(feature = "vector-fonts")]
    if let Some(fallback) = crate::font_vector::publisher::fallback(owner, id) {
        if !primary.is_null() && !crate::font::xp_font_coverage(primary.read(), cp) {
            let reader = Owner::slot(owner, fallback, style);
            if !reader.is_null() && crate::font::xp_font_coverage(reader.read(), cp) {
                return reader;
            }
            if !matches!(cp, 0x2588 | 0x25a0) {
                return ptr::null();
            }
        }
        return primary;
    }
    let Some(saved) = (*owner).builtin_ui.iter().find(|e| e.id != 0 && e.id == id) else {
        return primary;
    };
    let builtin = saved.slot(style);
    if primary.is_null() || builtin.is_null() || builtin.read().is_null() {
        return primary;
    }
    // Layout needs only the record. Files checks pixel residency once per
    // distinct visible glyph after clipping.
    #[cfg(feature = "display-uc8253")]
    if !coverage_only && (*(*owner).cache.get()).file_metrics() {
        let data = primary.read();
        if let Some(record) = crate::font::xp_font_resident_glyph(data, cp).as_ref() {
            // A reload can replace the previous screen's mini during binding.
            if cp == 32 {
                if let Some(face) = crate::font_sd::control(owner).face(id) {
                    face.admit_space((*data).glyph_miss_ctx.addr() & 3, *record);
                }
            }
            return primary;
        }
        if let Some(face) = crate::font_sd::control(owner).face(id) {
            let index = (*data).glyph_miss_ctx.addr() & 3;
            if face.resident_overflow(index, cp).is_some()
                || crate::font_sd::metrics::glyph(face, index, cp).is_some()
            {
                return primary;
            }
            if crate::font::xp_font_coverage(data, cp) {
                face.note_screen_miss(index, cp);
                return builtin;
            }
        }
    }
    if crate::font::xp_font_coverage(primary.read(), cp) {
        // File coverage alone cannot supply pixels during a pinned band paint.
        #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
        if !coverage_only && (*(*owner).cache.get()).screen_resident() {
            let data = primary.read();
            if let Some(face) = crate::font_sd::control(owner).face(id) {
                let index = (*data).glyph_miss_ctx.addr() & 3;
                let glyph = crate::font::xp_font_resident_glyph(data, cp);
                if (glyph.is_null() || face.screen_glyph_bitmap(index, data, glyph).is_none())
                    && face.resident_overflow(index, cp).is_none()
                {
                    if (*(*owner).cache.get()).scanning_pixels() {
                        (*(*owner).cache.get()).reject_pixels();
                    }
                    return builtin;
                }
            }
        }
        return primary;
    }
    if crate::font::xp_font_coverage(builtin.read(), cp) {
        return builtin;
    }
    if coverage_only || matches!(cp, 0x2588 | 0x25a0) {
        return primary;
    }
    // Explicit UI families omit codepoints absent from both faces.
    ptr::null()
}

/// The interface font that owns this slot, with its style. Out of line: the
/// copied entries must not stay on the stack while a font file opens.
#[cfg(any(test, feature = "sd-font-catalog"))]
#[inline(never)]
unsafe fn saved_face(owner: *const Owner, slot: *const *const FontData) -> Option<(i32, u8)> {
    (*owner)
        .builtin_ui
        .iter()
        .take_while(|saved| saved.id != 0)
        .find_map(|saved| {
            let entry = (*owner).registry.find(saved.id)?;
            let style = entry.slots.iter().position(|&s| s == slot)?;
            Some((saved.id, style as u8))
        })
}

pub(crate) unsafe fn paint_slot(
    owner: *const Owner,
    slot: *const *const FontData,
    cp: u32,
) -> *const *const FontData {
    #[cfg(any(test, feature = "sd-font-catalog"))]
    if let Some((id, style)) = saved_face(owner, slot) {
        let selected = glyph_slot(owner, id, style, cp, false);
        #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
        if !selected.is_null()
            && selected != slot
            && (*(*owner).cache.get()).screen_resident()
            && !(*(*owner).cache.get()).file_metrics()
            && !(*(*owner).cache.get()).scanning_pixels()
            && crate::font::xp_font_coverage(slot.read(), cp)
        {
            crate::font_runtime::screen::report_miss(cp, id, style.into());
        }
        return selected;
    }
    #[cfg(feature = "vector-fonts")]
    for handle in crate::font_vector::publisher::handles((*owner).vector.get()) {
        if let Some(entry) = (*owner).registry.find(handle.id) {
            if let Some(style) = entry.slots.iter().position(|&s| s == slot) {
                return glyph_slot(owner, handle.id, style as u8, cp, false);
            }
        }
    }
    let _ = (owner, cp);
    slot
}

unsafe fn glyph_data(
    owner: *const Owner,
    id: i32,
    style: u8,
    cp: u32,
    coverage_only: bool,
) -> *const FontData {
    #[cfg(any(test, feature = "sd-font-catalog"))]
    {
        let slot = glyph_slot(owner, id, style, cp, coverage_only);
        return if slot.is_null() {
            ptr::null()
        } else {
            slot.read()
        };
    }
    #[cfg(not(any(test, feature = "sd-font-catalog")))]
    {
        let _ = (cp, coverage_only);
        Owner::data(owner, id, style)
    }
}

unsafe fn before_dynamic_lookup(owner: *const Owner) {
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    if (*(*owner).cache.get()).screen_resident() {
        return;
    }
    (*owner).registry.invalidate();
}
unsafe extern "C" fn glyph(
    context: *mut c_void,
    id: i32,
    cp: u32,
    style: u8,
    out: *mut Glyph,
) -> u8 {
    let owner = context.cast::<Owner>();
    let data = glyph_data(owner, id, style, cp, false);
    if data.is_null() {
        return 0;
    }
    before_dynamic_lookup(owner);
    let glyph = crate::font::xp_font_lookup(data, cp);
    if glyph.is_null() {
        return 0;
    }
    let g = (*data).decode(glyph);
    out.write(Glyph {
        advance: g.advance_x,
        width: g.width,
        height: g.height,
        left: g.left,
        top: g.top,
    });
    1
}
unsafe extern "C" fn coverage(context: *mut c_void, id: i32, cp: u32, style: u8) -> u8 {
    let data = glyph_data(context.cast(), id, style, cp, true);
    u8::from(!data.is_null() && crate::font::xp_font_coverage(data, cp))
}
unsafe extern "C" fn kern(context: *mut c_void, id: i32, left: u32, right: u32, style: u8) -> i8 {
    let owner = context.cast::<Owner>();
    let data = Owner::data(owner, id, style);
    before_dynamic_lookup(owner);
    if data.is_null() {
        0
    } else {
        crate::font::xp_font_dynamic_kern(data, left, right)
    }
}
#[cfg(all(feature = "sd-font-catalog", feature = "display-uc8253"))]
pub(crate) unsafe fn observe_ui(provider: &Provider, id: i32, style: u8, text: &[u8]) {
    if core::ptr::fn_addr_eq(
        provider.family,
        family as unsafe extern "C" fn(*mut c_void, i32, *mut Family),
    ) {
        let owner = provider.context.cast::<Owner>();
        if (*(*owner).cache.get()).collecting_screen() && Owner::bitmap_ui(owner, id) {
            crate::font_runtime::screen::observe(owner, id, style, text);
        }
    }
}

unsafe extern "C" fn prewarm(
    context: *mut c_void,
    id: i32,
    text: *const u8,
    len: usize,
    style: u8,
) {
    let owner = context.cast::<Owner>();
    crate::font_sd::resident(owner, id, style, text, len, true);
}
unsafe extern "C" fn diagnostic(
    context: *mut c_void,
    event: u32,
    value: u32,
    _: u32,
    _: u32,
    _: u32,
) {
    xp_native_font_diagnostic((*context.cast::<Owner>()).native, event, value);
}
pub(crate) unsafe fn report(owner: *const Owner, event: u32, value: u32) {
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    if !(*(*owner).cache.get()).pixels_valid() {
        return;
    }
    xp_native_font_diagnostic((*owner).native, event, value);
}
#[cfg(all(feature = "sd-font-catalog", not(feature = "app-test")))]
unsafe extern "C" fn companion(ctx: *mut c_void, id: i32, load: u8) -> i32 {
    include_ids::lookup(ctx.cast(), id, load != 0)
}

#[cfg(all(feature = "sd-font-catalog", not(feature = "app-test")))]
mod include_ids {
    use super::*;
    #[cfg(not(test))]
    include!(concat!(env!("OUT_DIR"), "/builtin_font_ids.rs"));
    // xp-layout's standalone registry tests have no firmware build script or built-in fonts.
    #[cfg(test)]
    const BUILTIN_FONT_IDS: [i32; 4] = [0; 4];
    pub(super) unsafe fn lookup(owner: *const Owner, id: i32, load: bool) -> i32 {
        let builtin = xp_core::sdfont::control::builtin_variant(&BUILTIN_FONT_IDS, id, 0.8);
        if builtin != 0 {
            return builtin;
        }
        if load {
            return crate::font_sd::catalog::xp_sd_font_variant(owner, id, 0.8);
        }
        crate::font_sd::catalog::companion_id(owner, id)
    }
}

/// # Safety
/// Owner, font slots and native context obey the serialized synchronous provider contract.
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_font_registry_provider(owner: *const c_void) -> Provider {
    let owner = owner.cast::<Owner>();
    Provider {
        context: owner.cast_mut().cast(),
        generation: (*owner).registry.generation,
        family,
        glyph,
        coverage,
        kern,
        bidi_acquire: acquire_bidi,
        bidi_release: xp_native_bidi_release,
        prewarm,
        diagnostic: Some(diagnostic),
        #[cfg(all(feature = "sd-font-catalog", not(feature = "app-test")))]
        companion: Some(companion),
        #[cfg(any(not(feature = "sd-font-catalog"), feature = "app-test"))]
        companion: None,
    }
}

/// # Safety
/// Owner and data are live; no table loan survives a cache/SD mutation.
#[no_mangle]
pub unsafe extern "C" fn xp_font_registry_source(
    owner: *const Owner,
    font: *const FontData,
    out: *mut BitmapSource,
) {
    ptr::write_bytes(out, 0, 1);
    let generation = (*owner).registry.generation;
    (*out).generation = generation;
    (*out).captured_generation = (*generation).load(core::sync::atomic::Ordering::Relaxed);
    (*out).font = font;
    if (*font).vector_bitmap_handler.is_some() {
        #[cfg(any(
            feature = "app-test",
            all(feature = "vector-fonts", feature = "display-uc8253")
        ))]
        (*(*owner).cache.get()).decline_screen();
        return;
    }
    if (*font).interval_count != 0 {
        let last = (*font)
            .intervals
            .add((*font).interval_count as usize - 1)
            .read();
        (*out).glyph_count = last
            .offset
            .wrapping_add(last.last.wrapping_sub(last.first))
            .wrapping_add(1);
        if (*font).groups.is_null() && (*out).glyph_count != 0 {
            let glyph = (*font).glyph_at((*out).glyph_count as usize - 1);
            (*out).bitmap_len = glyph.data_offset.wrapping_add(u32::from(glyph.data_length));
        }
    }
    let cache = (&*(*owner).cache.get()).cache();
    (*out).slots = cache.slots.as_ptr().cast();
    (*out).slot_count = u32::from(cache.count);
    if !(*font).glyph_miss_ctx.is_null() {
        #[cfg(feature = "app-test")]
        if crate::font_sd::is_native_test_face(owner, font) {
            xp_native_sd_font_view((*owner).native, 0, ptr::null_mut(), out);
            return;
        }
        let (face, style) = xp_core::sdfont::owner::FaceOwner::from_context((*font).glyph_miss_ctx);
        face.bitmap_view(font, &mut *out);
        #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
        if (*(*owner).cache.get()).checking_pixels() {
            (*out).bitmap_len = face.screen_bitmap_len(style, font).unwrap_or_else(|| {
                #[cfg(feature = "sd-font-catalog")]
                if !(*(*owner).cache.get()).scanning_pixels()
                    && (*owner)
                        .builtin_ui
                        .iter()
                        .any(|e| e.id != 0 && Owner::data(owner, e.id, style as u8) == font)
                {
                    return 0;
                }
                (*(*owner).cache.get()).reject_pixels();
                0
            });
        }
        #[cfg(not(any(feature = "display-uc8253", feature = "app-test")))]
        let _ = style;
    }
}
const _: () = {
    let _: [u8; if cfg!(target_pointer_width = "32") {
        if cfg!(any(test, feature = "sd-font-catalog")) {
            4420
        } else {
            4316
        }
    } else {
        if cfg!(any(test, feature = "sd-font-catalog")) {
            5112
        } else {
            4928
        }
    } + if cfg!(feature = "vector-fonts") {
        if cfg!(target_pointer_width = "32") {
            268
        } else {
            536
        }
    } else {
        0
    }] = [0; size_of::<Owner>()];
    assert!(align_of::<Owner>() == align_of::<usize>());
    assert!(size_of::<QueryResult>() == size_of::<usize>());
};

/// # Safety
/// Storage, stable slot and serialization contracts are declared in xp_font_registry.h.
#[no_mangle]
pub unsafe extern "C" fn xp_font_registry_init(
    out: *mut Owner,
    generation: *const AtomicU32,
    native: *mut c_void,
) {
    Registry::initialize(ptr::addr_of_mut!((*out).registry), generation);
    ptr::addr_of_mut!((*out).native).write(native);
    xp_core::font::runtime::FontCacheOwner::initialize((*out).cache.get());
    (*out)
        .sd
        .get()
        .write(xp_core::sdfont::control::Control::new(
            &crate::font_sd::MEMORY,
        ));
    #[cfg(feature = "vector-fonts")]
    crate::font_vector::initialize(out);
    ptr::addr_of_mut!((*out).intervals).write(xp_core::sdfont::parser::IntervalRegistry::new());
    #[cfg(any(test, feature = "sd-font-catalog"))]
    ptr::addr_of_mut!((*out).catalog).write(crate::font_sd::catalog::State::new());
    #[cfg(any(test, feature = "sd-font-catalog"))]
    ptr::addr_of_mut!((*out).builtin_ui).write(core::mem::zeroed());
}
/// # Safety
/// Owner is exclusive; no font/source/cache loan survives its destruction.
#[no_mangle]
pub unsafe extern "C" fn xp_font_registry_drop(owner: *mut Owner) {
    #[cfg(feature = "vector-fonts")]
    crate::font_vector::destroy(owner);
    crate::font_sd::unload(owner, None);
    ptr::drop_in_place((*owner).sd.get());
    #[cfg(any(test, feature = "sd-font-catalog"))]
    ptr::drop_in_place(ptr::addr_of_mut!((*owner).catalog));
}
/// # Safety
/// `owner` is initialized and exclusive; `entry` is readable for the call.
#[no_mangle]
pub unsafe extern "C" fn xp_font_registry_update(
    owner: *mut Owner,
    operation: u32,
    entry: *const Entry,
) -> u8 {
    #[cfg(any(test, feature = "sd-font-catalog"))]
    if operation == 4 {
        return u8::from(Owner::ensure(owner, (*entry).id));
    }
    let registry = &mut (*owner).registry;
    match operation {
        0 => u8::from(registry.insert(*entry)),
        1 => {
            registry.remove((*entry).id);
            1
        }
        2 => {
            registry.set_fallback((*entry).id, (*entry).fallback);
            1
        }
        3 => {
            registry.clear_fallbacks();
            1
        }
        _ => 0,
    }
}
/// # Safety
/// `owner` is initialized and shared; `out` is exclusive, disjoint output storage.
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_font_registry_query(
    owner: *const Owner,
    query: u32,
    id: i32,
    index: u32,
    out: *mut Entry,
) -> QueryResult {
    match query {
        7 => QueryResult {
            value: (*owner)
                .registry
                .find(id)
                .map_or(0, |entry| usize::from(entry.points)),
        },
        6 => QueryResult {
            value: usize::from(crate::font_sd::control(owner).face(id).is_some()),
        },
        2 => QueryResult {
            value: (*owner).registry.len(),
        },
        3 => QueryResult {
            slot: Owner::slot(owner, id, index as u8),
        },
        4 => QueryResult {
            value: usize::from((*owner).registry.contains(id)),
        },
        5 => QueryResult {
            value: (*owner).registry.fallback(id) as u32 as usize,
        },
        _ => QueryResult {
            value: query_descriptor(owner, query, id, index, out),
        },
    }
}

// Keep descriptor copies off the shared scalar/slot query frame.
#[inline(never)]
unsafe fn query_descriptor(
    owner: *const Owner,
    query: u32,
    id: i32,
    index: u32,
    out: *mut Entry,
) -> usize {
    let registry = &(*owner).registry;
    let entry = match query {
        0 => {
            for index in 0..registry.len() {
                let entry = registry.at(index).unwrap();
                if entry.id == id {
                    out.write(entry);
                    return index + 1;
                }
            }
            return 0;
        }
        1 => registry.at(index as usize),
        _ => None,
    };
    if let Some(value) = entry {
        out.write(value);
        1
    } else {
        0
    }
}

#[cfg(feature = "complex-shaping")]
extern "C" {
    fn xp_native_shape_release();
    fn xp_native_shape_scope(begin: bool);
    fn xp_native_shape_language(bcp47: *const u8);
}
/// Shape Indic text in the language of the book, as fonts can draw a script
/// differently per language. It stays set until the next section layout.
#[cfg(feature = "complex-shaping")]
pub(crate) fn shape_language(language: &crate::app::resources::Text) {
    // Owned text ends with a NUL. The shaper keeps no pointer to it.
    unsafe { xp_native_shape_language(language.wire().data) };
}
/// Free the kept shapers with their tables, plans and shaped runs. They must go
/// before a font file changes. The next Indic text builds what it needs.
pub(crate) fn release_shaping() {
    #[cfg(feature = "complex-shaping")]
    unsafe {
        xp_native_shape_release()
    };
}
/// While a scope is live, a font that failed to load for lack of memory waits
/// before it loads again. Shapers can outlive the scope, see FontShaping.cpp.
#[cfg(feature = "complex-shaping")]
pub(crate) struct ShapeScope(());
#[cfg(feature = "complex-shaping")]
impl ShapeScope {
    pub(crate) fn begin() -> Self {
        unsafe { xp_native_shape_scope(true) };
        Self(())
    }
}
#[cfg(feature = "complex-shaping")]
impl Drop for ShapeScope {
    fn drop(&mut self) {
        unsafe { xp_native_shape_scope(false) };
    }
}
