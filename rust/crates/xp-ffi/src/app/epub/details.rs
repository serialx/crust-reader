//! The catalog keeps its source for More. Only the preview uses the smaller body rect.
use super::{page_view::View, render_resources::FontScan, section_owner::definition};
use crate::{app, font_registry::Owner};
use core::{ffi::c_void, slice};
use xp_ui::scene::Rect;

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) unsafe fn preview_font(app: &app::App) -> i32 {
    app.epub.settings(app.resources.font_owner, true).font
}

/// # Safety
/// The activity lends exclusive string bytes and an empty HtmlPages under the render lock.
pub(in crate::app) unsafe fn layout(
    data: *mut u8,
    length: &mut usize,
    width: u16,
    height: u16,
    pages: *mut c_void,
) -> bool {
    if definition::xp_dictionary_html_pages(data, *length, width, height, pages) != 0 {
        return true;
    }
    let text = slice::from_raw_parts_mut(data, *length);
    *length = xp_ui::dictionary::plain::preview(text, |entity| {
        crate::book_policy::entity(entity).map(core::ffi::CStr::to_bytes)
    });
    false
}

/// # Safety
/// The validated page stays live for this call. A non-null frame is an exclusive
/// loan of an empty native guard, which ends the scan after band recording.
#[no_mangle]
pub unsafe extern "C" fn xp_details_paint(
    data: *const u8,
    len: usize,
    rect: Rect,
    font: i32,
    frame: *mut *const Owner,
) -> bool {
    let Some(app) = app::app() else { return false };
    let bytes = slice::from_raw_parts(data, len);
    if let Some(frame) = frame.as_mut() {
        #[cfg(feature = "display-uc8253")]
        return scan_page(app, bytes, font, rect, frame);
        #[cfg(not(feature = "display-uc8253"))]
        {
            let _ = (font, frame);
            return false;
        }
    }
    let leaves = app.epub;
    let fonts = app.resources.font_owner;
    let mut scan = FontScan::EMPTY;
    if !leaves.font_begin(&mut scan, fonts) {
        return false;
    }
    let body = || {
        let font = leaves.settings(fonts, true).font;
        View::Arena(bytes).paint(leaves, font, rect.x.into(), rect.y.into());
    };
    body();
    leaves.font_finish(&mut scan);
    body();
    leaves.font_end(&mut scan);
    true
}

#[cfg(feature = "display-uc8253")]
unsafe fn scan_page(
    app: &app::App,
    bytes: &[u8],
    font: i32,
    rect: Rect,
    frame: &mut *const Owner,
) -> bool {
    use super::render_resources::physical::{Kind, Op, Physical, Query};
    use crate::{app::resources::Buffer, page_render::direct};

    let leaves = app.epub;
    let fonts = app.resources.font_owner;
    let Some(owner) = fonts.get().cast::<Owner>().as_ref() else {
        return false;
    };
    let mut scan = FontScan::EMPTY;
    if !direct::screen_text_ready(bytes, owner, font).unwrap_or(false)
        || !leaves.font_begin(&mut scan, fonts)
    {
        return false;
    }
    *frame = owner;
    // Decorations can write pixels even during a font scan.
    let stride = leaves.query(Query::WidthBytes) as usize;
    let Some(row) = Buffer::allocate(app.resources, app::abi::MEMORY_DEFAULT, stride) else {
        return false;
    };
    row.as_ptr().write_bytes(0xff, stride);
    let mut op = Op::new(Kind::StripBegin);
    op.buffer = row.as_ptr();
    op.rows = 1;
    leaves.operation(&op);
    let status = direct::paint_current(bytes, font, rect.x.into(), rect.y.into(), 0);
    super::render::log_page_status(leaves, status);
    leaves.operation(&Op::new(Kind::StripEnd));
    if status != 0 {
        return false;
    }
    leaves.font_finish(&mut scan);
    true
}
