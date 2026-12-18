//! The preview owns one decoded arena. Neither the paragraph nor its borrowed
//! lines survive the synchronous layout call.
use super::page_owner::Page;
use crate::{
    font_registry::{xp_font_registry_provider, Owner},
    page::{xp_page_builder_finish, xp_page_builder_init, xp_page_builder_line, BuilderStorage},
};
use core::{
    ffi::{c_char, c_void},
    mem::MaybeUninit,
    ptr, slice,
};
use xp_core::{
    page,
    textm::{self, native::Engine},
};
use xp_layout::{
    chapter::style::Block,
    para::{
        paragraph::{Metrics, Paragraph, Span},
        paragraph_extract::{self, Options, Output},
        Allocator,
    },
};
use xp_ui::{
    scene::Rect,
    text_settings::preview::{self, Geometry, Key},
};

/// # Safety
/// Fonts remain live through measurement. Key and geometry are exclusive,
/// initialized, disjoint descriptors.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_text_preview_geometry(
    bounds: Rect,
    padding: i16,
    gap: i16,
    label: i32,
    fonts: *const Owner,
    spacing: u8,
    sd: bool,
    key: &mut Key,
    out: &mut Geometry,
) -> i32 {
    // Host goldens also exercise compression values outside the settings menu.
    if !cfg!(feature = "app-test") || key.compression == 0.0 {
        key.compression = crate::settings::xp_setting_line_compression(sd, spacing);
    }
    let engine = Engine::new(xp_font_registry_provider(fonts.cast()));
    let (height, advance) = if key.font_id == 0 {
        (0, 0)
    } else {
        let face = engine.face(key.font_id);
        (
            textm::text_height(&face),
            textm::compressed_line_height(&face, key.compression),
        )
    };
    *out = preview::geometry(
        bounds,
        padding,
        gap,
        textm::text_height(&engine.face(label)),
        height,
        advance,
        *key,
    )
    .unwrap_or_default();
    key.width = out.text.w.into();
    key.height = out.text.h.into();
    height
}

unsafe extern "C" fn starts_rtl(text: Span, depth: i32) -> u8 {
    crate::bidi::xp_bidi_starts_rtl(text.data, text.len as usize, depth)
}

struct Lines<'a> {
    builder: MaybeUninit<BuilderStorage>,
    after: *const i32,
    geometry: &'a Geometry,
    row: i32,
    height: i32,
    valid: bool,
}

// paragraph_extract permits reading lines_after only during the line loan.
unsafe extern "C" fn emit(raw: *mut c_void, line: *const Output) -> u8 {
    let lines = &mut *raw.cast::<Lines>();
    let g = lines.geometry;
    let row = lines.row;
    lines.row += 1;
    if let Some((ys, mask)) = preview::line(
        row,
        *lines.after,
        g.text.h.into(),
        lines.height,
        g.advance,
        g.gap,
    ) {
        for (i, y) in ys.into_iter().enumerate() {
            if mask & (1 << i) != 0
                && xp_page_builder_line(lines.builder.as_mut_ptr(), 0, y, line) != 0
            {
                lines.valid = false;
                return 0;
            }
        }
    }
    1
}

struct Buffer<'a> {
    allocator: &'a Allocator,
    data: *mut u8,
}
impl Drop for Buffer<'_> {
    fn drop(&mut self) {
        unsafe { (self.allocator.release)(self.data) }
    }
}
impl<'a> Buffer<'a> {
    unsafe fn new(allocator: &'a Allocator, len: usize) -> Option<Self> {
        if len > isize::MAX as usize {
            return None;
        }
        let data = (allocator.allocate)(len, 0);
        if data.is_null() {
            allocator.diagnose(xp_layout::para::Diagnostic::Storage, len as u32);
            return None;
        }
        Some(Self { allocator, data })
    }
}

/// # Safety
/// Key and geometry come from the same measurement. Fonts, terminated text
/// and the zeroing byte-array allocator remain live through layout. Size is
/// exclusive. Previous is null or the sole owned allocation from the last
/// call, with the matching cached key and size. The caller owns the result.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_text_preview_pack(
    key: &Key,
    geometry: &Geometry,
    height: i32,
    fonts: *const Owner,
    allocator: &Allocator,
    text: *const c_char,
    language: i32,
    prewarm: bool,
    cached: &Key,
    previous: *mut u8,
    size: &mut usize,
) -> *mut u8 {
    if !previous.is_null() && key == cached {
        return previous;
    }
    if prewarm {
        crate::font_runtime::prewarm_text(
            fonts,
            key.font_id,
            text,
            if key.focus != 0 { 3 } else { 1 },
            1,
        );
    }
    if !previous.is_null() {
        (allocator.release)(previous);
    }
    *size = 0;
    // Share the reader's cache eviction order for paragraph allocations.
    // Scratch and decoded arrays still make just one allocation attempt.
    #[cfg(not(feature = "app-test"))]
    let allocator = &Allocator {
        reclaim: Some(super::section_owner::reclaim),
        ..*allocator
    };
    let mut paragraph = MaybeUninit::uninit();
    Paragraph::initialize(
        paragraph.as_mut_ptr(),
        allocator,
        Block {
            alignment: if key.alignment == 4 { 0 } else { key.alignment },
            text_align_defined: 1,
            ..Block::default()
        },
        key.hyphenation != 0,
        key.focus != 0,
        key.indent,
        starts_rtl,
    );
    let paragraph = paragraph.assume_init_mut();
    preview::feed(paragraph, text);
    let result = pack(
        paragraph, key, geometry, height, fonts, allocator, language, size,
    );
    ptr::drop_in_place(paragraph);
    result.unwrap_or(ptr::null_mut())
}

unsafe fn pack(
    paragraph: *mut Paragraph,
    key: &Key,
    geometry: &Geometry,
    height: i32,
    fonts: *const Owner,
    allocator: &Allocator,
    language: i32,
    size: &mut usize,
) -> Option<*mut u8> {
    let capacity = preview::capacity(&*paragraph, key.height, height, geometry.advance);
    let bytes = Buffer::new(allocator, capacity)?;
    let mut lines = Lines {
        builder: MaybeUninit::uninit(),
        after: ptr::addr_of!((*paragraph).lines_after),
        geometry,
        row: 0,
        height,
        valid: true,
    };
    if xp_page_builder_init(lines.builder.as_mut_ptr(), bytes.data, capacity) != 0 {
        return None;
    }
    let metrics = Metrics {
        context: fonts.cast_mut().cast(),
        trace: None,
        advance: None,
        space: None,
        kerning: None,
        space_advance: None,
        ascender: None,
        is_sd: None,
        prepare: crate::font_sd::xp_sd_font_prepare_spans,
        starts_rtl: None,
        visual_order: None,
        native: Some(xp_font_registry_provider),
        engine: ptr::null(),
    };
    let options = Options {
        font: key.font_id,
        width: key.width.try_into().ok()?,
        include_last: 1,
        tracking: key.tracking,
        spacing: key.word_spacing,
        max_lines: u32::MAX,
        language,
        stop: ptr::null(),
        context: ptr::addr_of_mut!(lines).cast(),
        emit,
    };
    paragraph_extract::layout(paragraph, &metrics, &options);
    let mut written = 0;
    if (*paragraph).dropped
        || !lines.valid
        || xp_page_builder_finish(lines.builder.as_mut_ptr(), &mut written) != 0
    {
        return None;
    }
    let encoded = slice::from_raw_parts(bytes.data, written);
    let len = page::inspect(encoded).ok()?.arena_size;
    let arena = Buffer::new(allocator, len)?;
    let output = slice::from_raw_parts_mut(arena.data, len);
    page::decode(encoded, 0, output).ok()?;
    Page::validate_arena(output).ok()?;
    *size = len;
    let data = arena.data;
    core::mem::forget(arena);
    Some(data)
}
