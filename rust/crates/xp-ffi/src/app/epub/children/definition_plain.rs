#![allow(unsafe_code)]
//! Plain definitions retain offsets into the native slot, including all intervening
//! whitespace. Only the slot's line vector grows, under its existing heap checks.
use super::{
    definition_owned::PayloadSlot,
    definition_physical::{PayloadStorage, PayloadView},
};
use crate::app::{
    abi::{FontOwner, Text},
    epub::abi::XpEpubLeaves,
};
use xp_ui::{
    dictionary::plain::{compact, wrap},
    scene::Rect,
};

#[repr(C)]
pub struct Storage {
    pub(super) text: unsafe extern "C" fn(*mut PayloadStorage, u8) -> Text,
    pub(super) pages: unsafe extern "C" fn(*mut PayloadStorage, u8) -> *mut core::ffi::c_void,
    begin: unsafe extern "C" fn(*mut PayloadStorage, u8, usize) -> Text,
    append: unsafe extern "C" fn(*mut PayloadStorage, u8, u32, u16, bool) -> bool,
    finish: unsafe extern "C" fn(*mut PayloadStorage, u8, i32) -> i32,
}

#[cfg(not(feature = "app-test"))]
extern "C" {
    pub(super) static XP_DEFINITION_STORAGE: Storage;
}

// The session excludes painting until publication. No slot loan crosses a resize.
#[inline(never)]
pub(super) unsafe fn prepare(
    payload: *mut PayloadStorage,
    slot: PayloadSlot,
    html: bool,
    body: Rect,
    leaves: &XpEpubLeaves,
    fonts: FontOwner,
) -> Option<PayloadView> {
    #[cfg(feature = "app-test")]
    {
        // Test leaves return complete synthetic views. The payload oracle supplies
        // native storage and synthetic metrics directly below.
        let _ = (payload, slot, html, body, leaves, fonts);
        None
    }
    #[cfg(not(feature = "app-test"))]
    unsafe {
        use xp_core::textm::{self, native::Engine, MeasureMode};
        if html {
            leaves.font_release(fonts);
        }
        let ops = &XP_DEFINITION_STORAGE;
        let text = begin(ops, payload, slot as u8, html)?;
        let settings = leaves.settings(fonts, true);
        let font = settings.font;
        let owner = fonts.get();
        // Merge regular and bold advances before borrowing the section provider.
        crate::font_sd::xp_sd_font_prepare_spans(
            owner.cast_mut(),
            font,
            &xp_layout::para::paragraph::Span::from_bytes(text),
            1,
            0,
            0,
            3,
            0,
        );
        let engine = Engine::new(crate::font_registry::xp_font_registry_provider(owner));
        let space = textm::space_width(&mut engine.face(font), 0);
        let compression = crate::settings::xp_setting_line_compression(
            settings.font_family.len != 0,
            settings.line_spacing,
        );
        let height = textm::compressed_line_height(&engine.face(font), compression);
        layout(
            ops,
            payload,
            slot as u8,
            text,
            body,
            space,
            height,
            |span, bold| engine.advance(font, span, bold.into(), 0, -1, MeasureMode::Layout),
        )
    }
}

// Both text owners provide exclusive, initialized bytes through begin. Reborrow
// the compacted text afterwards, only until the next slot mutation.
unsafe fn begin<'a>(
    ops: &Storage,
    payload: *mut PayloadStorage,
    slot: u8,
    html: bool,
) -> Option<&'a [u8]> {
    let input = unsafe { (ops.text)(payload, slot) };
    let length = if html && input.len != 0 {
        compact(
            unsafe { core::slice::from_raw_parts_mut(input.data.cast_mut(), input.len) },
            |entity| crate::book_policy::entity(entity).map(core::ffi::CStr::to_bytes),
        )
    } else {
        input.len
    };
    let output = unsafe { (ops.begin)(payload, slot, length) };
    if output.data.is_null() {
        return None;
    }
    Some(unsafe { core::slice::from_raw_parts(output.data, output.len) })
}

unsafe fn layout(
    ops: &Storage,
    payload: *mut PayloadStorage,
    slot: u8,
    text: &[u8],
    body: Rect,
    space: i32,
    height: i32,
    measure: impl Fn(&[u8], bool) -> i32,
) -> Option<PayloadView> {
    let ok = height > 0
        && wrap(
            text,
            body.w.into(),
            space,
            measure,
            |start, len, bold| unsafe {
                (ops.append)(payload, slot, start as u32, len as u16, bold)
            },
        );
    let per_page = if ok {
        (i32::from(body.h) / height).max(1)
    } else {
        0
    };
    let pages = unsafe { (ops.finish)(payload, slot, per_page) };
    ok.then_some(PayloadView {
        pages,
        ..Default::default()
    })
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// The oracle owns the slot and storage callbacks until this call returns.
pub unsafe extern "C" fn xp_app_test_definition_plain(
    ops: &Storage,
    payload: *mut PayloadStorage,
    html: bool,
    body: Rect,
    height: i32,
) -> bool {
    let Some(text) = (unsafe { begin(ops, payload, 0, html) }) else {
        return false;
    };
    unsafe {
        layout(ops, payload, 0, text, body, 1, height, |span, _| {
            span.iter().filter(|&&b| b & 0xc0 != 0x80).count() as i32
        })
        .is_some()
    }
}
