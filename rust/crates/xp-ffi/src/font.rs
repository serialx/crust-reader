//! Synchronous font-table queries; C++ owns bitmap storage and dynamic callbacks.

use core::ffi::c_void;
#[cfg(not(crust_shipping))]
use xp_core::font::GlyphResult;
use xp_core::font::{
    raw::{FontData, Glyph},
    Font,
};

#[cfg(any(test, feature = "app-test"))]
use xp_core::font::SdView;

unsafe fn font<'a>(data: *const c_void) -> Font<'a> {
    unsafe { Font::new(&*data.cast::<FontData>()) }
}

#[cfg(not(crust_shipping))]
unsafe fn result(value: GlyphResult, out: *mut Glyph) -> u32 {
    match value {
        GlyphResult::Missing => 0,
        GlyphResult::Resident(glyph) => {
            unsafe { out.write(glyph) };
            1
        }
        GlyphResult::Synthetic(glyph) => {
            unsafe { out.write(glyph) };
            2
        }
        GlyphResult::NotResident => 3,
    }
}

// All entry points borrow immutable C++ tables for one call; see xp_ffi.h.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_glyph(
    data: *const c_void,
    cp: u32,
    metrics: bool,
    out: *mut Glyph,
) -> u32 {
    let f = unsafe { font(data) };
    unsafe { result(if metrics { f.metrics(cp) } else { f.glyph(cp) }, out) }
}

#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_sd_glyph(
    view: *const SdView,
    cp: u32,
    metrics: bool,
    out: *mut Glyph,
) -> u32 {
    let f = unsafe { Font::from_sd(&*view) };
    unsafe { result(if metrics { f.metrics(cp) } else { f.glyph(cp) }, out) }
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_has_codepoint(data: *const c_void, cp: u32) -> i32 {
    unsafe { font(data) }
        .has_codepoint(cp)
        .map_or(-1, i32::from)
}

#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_sd_has_codepoint(view: *const SdView, cp: u32) -> bool {
    unsafe { Font::from_sd(&*view) }
        .has_codepoint(cp)
        .unwrap_or(false)
}

#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_sd_advance(view: *const SdView, cp: u32, out: *mut u16) -> bool {
    if let Some(value) = unsafe { Font::from_sd(&*view) }.advance(cp) {
        unsafe { out.write(value) };
        true
    } else {
        false
    }
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_kerning(
    data: *const c_void,
    left: u32,
    right: u32,
    out: *mut i8,
) -> bool {
    if let Some(value) = unsafe { font(data) }.kerning(left, right) {
        unsafe { out.write(value) };
        true
    } else {
        false
    }
}

#[no_mangle]
pub unsafe extern "C" fn xp_font_ligature(data: *const c_void, left: u32, right: u32) -> u32 {
    unsafe { font(data) }.ligature(left, right)
}

#[no_mangle]
pub unsafe extern "C" fn xp_font_apply_ligatures(
    data: *const c_void,
    cp: u32,
    text: *const u8,
    len: usize,
    consumed: *mut usize,
) -> u32 {
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(text, len) }
    };
    let mut pos = 0;
    let result = unsafe { font(data) }.apply_ligatures(cp, bytes, &mut pos);
    unsafe { consumed.write(pos) };
    result
}

/// # Safety
/// Same table loan contract as xp_font_glyph. The result expires at the next owner mutation.
#[no_mangle]
pub unsafe extern "C" fn xp_font_resident_glyph(data: *const FontData, cp: u32) -> *const Glyph {
    if (*data).compact {
        return core::ptr::null();
    }
    resident(data, cp).cast()
}

#[inline(never)]
#[optimize(speed)]
unsafe fn resident(data: *const FontData, cp: u32) -> *const c_void {
    Font::new(&*data)
        .glyph_index(cp)
        .map_or(core::ptr::null(), |i| (*data).record(i))
}
#[cfg(feature = "chapter-test")]
use xp_core::font::cache::{Cache, Services};

#[cfg(feature = "chapter-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_font_cache_clear(cache: *mut Cache, io: *const Services) {
    (*cache).clear(&*io);
}
#[cfg(feature = "chapter-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_font_cache_bitmap(
    cache: *mut Cache,
    data: *const FontData,
    glyph: *const Glyph,
    index: u32,
    io: *const Services,
) -> *const u8 {
    (*cache).bitmap(&*data, &*glyph, index, &*io)
}
#[cfg(feature = "chapter-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_font_cache_prewarm(
    cache: *mut Cache,
    data: *const FontData,
    text: *const u8,
    length: usize,
    io: *const Services,
) -> i32 {
    if data.is_null() || text.is_null() {
        return 0;
    }
    (*cache).prewarm(&*data, core::slice::from_raw_parts(text, length), &*io)
}
/// Dynamic lookup may mutate the resident tables: each immutable loan ends
/// before invoking an owner callback.
#[no_mangle]
#[inline(never)]
#[optimize(speed)]
pub unsafe extern "C" fn xp_font_lookup(data: *const FontData, cp: u32) -> *const c_void {
    if (*data).interval_count == 0 && (*data).glyph_miss_handler.is_none() {
        return core::ptr::null();
    }
    let resident = resident(data, cp);
    if !resident.is_null() {
        return resident;
    }
    if let Some(miss) = (*data).glyph_miss_handler {
        let loaded = miss((*data).glyph_miss_ctx, cp);
        if !loaded.is_null() {
            return loaded.cast();
        }
    }
    if cp == 0x02bb && xp_font_coverage(data, 0x2018) {
        return xp_font_lookup(data, 0x2018);
    }
    if cp != 0xfffd {
        return xp_font_lookup(data, 0xfffd);
    }
    core::ptr::null()
}
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_font_coverage(data: *const FontData, cp: u32) -> bool {
    if let Some(covered) = Font::new(&*data).has_codepoint(cp) {
        return covered;
    }
    (*data)
        .coverage_handler
        .is_some_and(|coverage| coverage((*data).glyph_miss_ctx, cp))
}
#[no_mangle]
pub unsafe extern "C" fn xp_font_dynamic_kern(data: *const FontData, left: u32, right: u32) -> i8 {
    if let Some(kern) = Font::new(&*data).kerning(left, right) {
        return kern;
    }
    (*data)
        .kern_handler
        .map_or(0, |kern| kern((*data).glyph_miss_ctx, left, right))
}
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_font_metrics(
    data: *const FontData,
    cp: u32,
    out: *mut Glyph,
) -> *const c_void {
    if (cp != 0x2588 && cp != 0x25a0) || xp_font_coverage(data, cp) {
        return xp_font_lookup(data, cp);
    }
    let em = if xp_font_coverage(data, 77) {
        xp_font_lookup(data, 77)
    } else {
        core::ptr::null()
    };
    out.write(xp_core::font::solid_metrics(
        cp,
        (*data).ascender,
        Some(if em.is_null() {
            0
        } else {
            (*data).decode(em).advance_x
        }),
    ));
    out.cast()
}
#[no_mangle]
pub extern "C" fn xp_font_style(style: u8, bold: bool, italic: bool, bold_italic: bool) -> u8 {
    match style & 3 {
        3 if bold_italic => 3,
        3 | 1 if bold => 1,
        3 | 2 if italic => 2,
        _ => 0,
    }
}
#[cfg(any(test, feature = "app-test"))]
use xp_core::font::registry::{self, Candidate, Discovery, Files};
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_file_nearest(
    files: *const Files,
    size: u8,
    style: u8,
    exact: bool,
) -> i32 {
    registry::nearest(&*files, size, style, exact)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_file_path(
    root: *const core::ffi::c_char,
    family: *const core::ffi::c_char,
    file: *const core::ffi::c_char,
    size: u8,
    loose: bool,
    out: *mut u8,
    capacity: usize,
) -> bool {
    registry::path(root, family, file, size, loose, out, capacity)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_select_faces(
    candidates: *const Candidate,
    count: usize,
    files: *const Files,
    selected: *mut i32,
) -> bool {
    registry::select_faces(candidates, count, &*files, selected)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_scan_root(io: *const Discovery, root: *const core::ffi::c_char) {
    registry::scan_root(&*io, root);
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_sizes(
    files: *const Files,
    ctx: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, u8),
) {
    registry::sizes(&*files, ctx, emit);
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_find_family(
    ctx: *const c_void,
    count: usize,
    get: unsafe extern "C" fn(*const c_void, usize) -> *const core::ffi::c_char,
    target: *const u8,
    len: usize,
) -> i32 {
    registry::find_family(ctx, count, get, core::slice::from_raw_parts(target, len))
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_root(
    family: *const core::ffi::c_char,
    hidden: *const core::ffi::c_char,
    visible: *const core::ffi::c_char,
    exists: unsafe extern "C" fn(*const core::ffi::c_char) -> bool,
    write: bool,
) -> *const core::ffi::c_char {
    registry::root(family, hidden, visible, exists, write)
}

#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_has_size(files: *const Files, size: u8) -> bool {
    registry::has_size(&*files, size)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_discover(
    io: *const registry::Registry,
    hidden: *const core::ffi::c_char,
    visible: *const core::ffi::c_char,
    maximum: usize,
) -> bool {
    registry::discover(&*io, hidden, visible, maximum)
}
#[cfg(any(test, feature = "app-test"))]
use xp_core::font::vector;
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_glyph(io: *const vector::Services, cp: u32) -> *const Glyph {
    vector::glyph(&*io, cp)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_kern(io: *const vector::Services, left: u32, right: u32) -> i8 {
    vector::kern(&*io, left, right)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_init(
    io: *const vector::Services,
    sources: *const vector::Source,
) {
    vector::init(&*io, sources);
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_load(
    family: *const vector::Family,
    point_size: u16,
    two_bit: bool,
    cap: usize,
    maximum: u16,
) -> bool {
    vector::load(&*family, point_size, two_bit, cap, maximum)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_clear(family: *const vector::Family, resident: bool) {
    vector::clear(&*family, resident);
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_prewarm(
    family: *const vector::Family,
    text: *const u8,
    length: usize,
    reset: bool,
) -> bool {
    vector::prewarm(
        &*family,
        if text.is_null() {
            None
        } else {
            Some(core::slice::from_raw_parts(text, length))
        },
        reset,
    )
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_coverage(io: *const vector::Services, cp: u32) -> bool {
    vector::coverage(&*io, cp)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_vector_metrics(io: *const vector::Services, data: *mut FontData) {
    vector::metrics(&*io, data);
}
#[cfg(any(test, feature = "app-test"))]
use xp_core::font::manager;
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_manager_destroy(io: *const manager::Services) {
    manager::destroy(&*io);
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_manager_unload(io: *const manager::Services, id: i32, all: bool) {
    manager::unload(&*io, if all { None } else { Some(id) });
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_manager_get(
    io: *const manager::Services,
    family: *const core::ffi::c_char,
    len: usize,
    size: u8,
) -> i32 {
    manager::get(&*io, family, len, size)
}
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_manager_load(
    io: *const manager::Services,
    family: *const manager::Family,
    size: u8,
    id: i32,
    mode: u8,
) -> i32 {
    manager::load(
        &*io,
        &*family,
        size,
        id,
        match mode {
            0 => manager::Mode::Replace,
            1 => manager::Mode::ExtraSize,
            2 => manager::Mode::Variant,
            _ => return 0,
        },
    )
}

#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_font_canonical(
    name: *const core::ffi::c_char,
    family: *const u8,
    len: usize,
    size: u8,
) -> bool {
    registry::canonical(
        core::ffi::CStr::from_ptr(name).to_bytes(),
        core::slice::from_raw_parts(family, len),
        size,
    )
}
