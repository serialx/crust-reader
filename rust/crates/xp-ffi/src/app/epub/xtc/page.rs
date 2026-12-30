//! A page turn borrows the parser under the render lock. The published
//! presentation describes only a completed transfer, never the next request.
extern crate alloc;
use super::super::render_resources::physical::{Kind, Op, Physical};
use super::*;
use core::ptr;
use xp_ui::boot::{xtc_overlay, XtcOverlay};
use xp_ui::scene::Refresh;

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    crust_shipping
))]
#[path = "resident.rs"]
mod resident;
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    crust_shipping
))]
pub(super) use resident::Displayed;

#[repr(C)]
pub(super) struct Leaves {
    // The writer drops its temporary HalFile without an extra explicit close.
    release_progress: unsafe extern "C" fn(*mut c_void) -> u8,
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        crust_shipping
    ))]
    source_identity: unsafe extern "C" fn(*mut c_void) -> u32,
    #[cfg(not(feature = "band-only"))]
    buffered: unsafe extern "C" fn(
        *const u8,
        u32,
        u16,
        u16,
        u8,
        u8,
        *const abi::XpEpubStatus,
        *const XtcOverlay,
    ) -> bool,
    #[cfg(not(feature = "band-only"))]
    error: unsafe extern "C" fn(*const u8) -> bool,
    #[cfg(not(feature = "band-only"))]
    pub(super) list: unsafe extern "C" fn(*const xp_ui::ffi::SceneView, *mut c_void) -> bool,
}
unsafe extern "C" {
    pub(super) static XP_XTC_PHYSICAL: Leaves;
}

fn operation(app: &App, kind: Kind, value: u32, half: bool) {
    let mut op = Op::new(kind);
    op.mode = if half { Refresh::Half } else { Refresh::Fast } as u8;
    op.value = value;
    app.epub.operation(&op);
}
pub(super) fn clear(app: &App) {
    operation(app, Kind::Clear, 255, false)
}
pub(super) fn display(app: &App) {
    operation(app, Kind::Display, 0, false)
}

fn base(app: &App, gray: bool, combined: bool, half: bool) {
    if gray && (!half || combined) {
        operation(app, Kind::GrayBase, 0, half);
    } else {
        operation(app, Kind::Display, 0, half);
        if gray {
            operation(app, Kind::Precondition, 0, false);
        }
    }
}

impl Book {
    fn layout(&self, app: &App, index: u32) -> Option<(abi::XpEpubStatus, XtcOverlay)> {
        let l = crate::app::reader_layout::status();
        let overlay = xtc_overlay(
            l.width,
            l.bottom_edge,
            l.top,
            0,
            l.bar,
            l.mode,
            u8::from(l.mode == 2),
        );
        if overlay.draw == 0 {
            return None;
        }
        let mut value = abi::XpEpubStatus {
            title: if l.title == 0 {
                self.title
            } else {
                wire::Text::from_bytes(b"")
            },
            page: index as i32 + 1,
            pages: self.pages as i32,
            book_progress: (index + 1) as f32 * 100.0 / self.pages as f32,
            y_offset: 0,
            bookmarked: 0,
            building: 0,
        };
        for row in unsafe { self.chapters() } {
            let first = u32::from(row.start_page);
            let last = u32::from(row.end_page);
            if (first..=last).contains(&index) {
                value.page = (index - first + 1) as i32;
                value.pages = (last - first + 1) as i32;
                if l.title == 1 {
                    value.title = if row.name_len == 0 {
                        unsafe { app.resources.translate(STR_UNNAMED) }
                    } else {
                        wire::Text {
                            data: row.name,
                            len: row.name_len,
                        }
                    };
                }
                break;
            }
        }
        Some((value, overlay))
    }
}

impl Session {
    #[inline(never)]
    pub(super) fn render_page(&self, app: &App, book: &Book, index: u32, frame: &mut Model) {
        let mut counter = frame.pages_until_full_refresh;
        let half = reader::refresh(&mut counter, 0);
        operation(app, Kind::ReaderRefresh, 1, false);
        let depth = unsafe { (*Book::view(&book.parser, false).state).depth.get() };
        let painted = self.paint(app, book, index, depth, half);
        operation(app, Kind::ReaderRefresh, 0, false);
        if painted == Some(true) {
            frame.pages_until_full_refresh = if half { frequency(app) } else { counter };
            frame.page_rendered = 1;
        }
        // Failed reads still commit the error page. A refused source leaves
        // the previous page and file intact until the next input retries it.
        let save = self.state.with(|s| s.pages.complete(painted.is_some()));
        if let Some(page) = save {
            let ready = if self.state.with(|s| s.pages.needs_progress_lookup(page)) {
                let mut path = Text::default();
                let allocated = path
                    .assign_parts(&[book.cache.bytes(), b"/progress.bin"])
                    .is_ok();
                if allocated && app.resources.exists(&path) {
                    log::message(
                        app.epub,
                        1,
                        b"XTC",
                        format_args!("Saved page could not be read; keeping it"),
                    );
                    return;
                }
                allocated
            } else {
                true
            };
            if ready
                && super::super::persistence::save_with_close(
                    app.epub,
                    book.cache.bytes(),
                    &page.to_le_bytes(),
                    unsafe { XP_XTC_PHYSICAL.release_progress },
                )
            {
                self.state.with(|s| s.pages.progress_saved());
            } else {
                log::message(
                    app.epub,
                    1,
                    b"XTC",
                    format_args!("Failed to save progress: page {}", page),
                );
            }
        }
    }

    fn paint(&self, app: &App, book: &Book, index: u32, depth: u8, half: bool) -> Option<bool> {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            crust_shipping
        ))]
        if app
            .epub
            .query(super::super::render_resources::physical::Query::UsesBandPath)
            != 0
        {
            return self.resident(app, book, index, depth, half);
        }
        #[cfg(not(feature = "band-only"))]
        return Some(unsafe { self.buffered(app, book, index, depth, half) });
        #[cfg(feature = "band-only")]
        None
    }

    fn rendered(&self, app: &App, book: &Book, depth: u8) {
        let kind = if depth == 2 {
            "2-bit grayscale"
        } else {
            "1-bit"
        };
        log::message(
            app.epub,
            0,
            b"XTR",
            format_args!(
                "Rendered page {}/{} ({})",
                self.page() + 1,
                book.pages,
                kind
            ),
        );
    }

    pub(super) fn forget_page(&self) {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            crust_shipping
        ))]
        unsafe {
            crate::app::scene::list::xp_native_source_forget(self.displayed.get().cast());
        }
    }

    #[cfg(not(feature = "band-only"))]
    unsafe fn buffered(&self, app: &App, book: &Book, index: u32, depth: u8, half: bool) -> bool {
        let state = &*Book::view(&book.parser, false).state;
        let (width, height) = (state.width.get(), state.height.get());
        let len = xp_core::xtc::bitmap_size(width, height, depth) as usize;
        let mut bytes = alloc::vec::Vec::new();
        let error = |key| {
            (XP_XTC_PHYSICAL.error)(app.resources.translate(key).data);
            false
        };
        if bytes.try_reserve_exact(len).is_err() {
            return error(STR_MEMORY_ERROR);
        }
        if xtc_owner::xp_xtc_owner_load(book.parser.owner, index, bytes.as_mut_ptr(), len) == 0 {
            drop(bytes);
            return error(STR_PAGE_LOAD_ERROR);
        }
        let draw = XP_XTC_PHYSICAL.buffered;
        let pass = |n| {
            operation(app, Kind::Clear, if n == 0 { 255 } else { 0 }, false);
            draw(
                bytes.as_ptr(),
                len as u32,
                width,
                height,
                depth,
                n,
                ptr::null(),
                ptr::null(),
            )
        };
        if !pass(0) {
            return false;
        }
        if depth == 2 {
            let combined = half && draw(ptr::null(), 0, 0, 0, 0, 0, ptr::null(), ptr::null());
            base(app, true, combined, half);
            if !pass(1) {
                return false;
            }
            operation(app, Kind::CopyLsb, 0, false);
            if !pass(2) {
                return false;
            }
            operation(app, Kind::CopyMsb, 0, false);
            operation(app, Kind::GrayDisplay, 0, false);
            if !pass(0) {
                return false;
            }
            operation(app, Kind::Cleanup, 1, false);
        }
        drop(bytes);
        if depth != 2 {
            if let Some((value, overlay)) = book.layout(app, index) {
                draw(ptr::null(), 0, 0, 0, 0, 0, &value, &overlay);
            }
            base(app, false, false, half);
        }
        self.rendered(app, book, depth);
        self.publish_first_paint();
        true
    }
}
