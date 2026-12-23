//! An option dialog over a captured dictionary page. The render lock protects
//! the live widget until the capture ends. A repeatable owner keeps copied labels.
extern crate alloc;
use super::{white, Source, XP_EPUB_OPTIONS};
use crate::app::{
    epub::children::lookup_bands::Loan, scene::list::Operations, stable_owner::allocate,
};
use alloc::boxed::Box;
use core::{ffi::c_void, ptr};

type Raw = *mut c_void;

struct Dialog {
    page: Option<Loan>,
    frame: Option<Box<white::DialogFrame>>,
    saved: Raw,
    selection: i16,
    orientation: u8,
}

impl Dialog {
    unsafe fn prepare(&mut self, live: Raw) -> bool {
        if self.frame.is_some() {
            return true;
        }
        let Some(page) = &self.page else {
            return false;
        };
        if !page.prepare() {
            self.page = None;
            return false;
        }
        // The page plan and the dialog plan share one budget. The screen may have
        // turned since the capture. A live widget has no copy yet, and a copy has
        // no live widget.
        self.frame = white::oriented(
            self.orientation,
            &Source {
                live,
                saved: self.saved,
                selection: self.selection,
                title: true,
            },
            page.plan_bytes(),
        );
        self.frame.is_some()
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        // The page goes last: labels, dialog, page.
        if !self.saved.is_null() {
            unsafe { (XP_EPUB_OPTIONS.rows.white.release)(self.saved) }
        }
        self.frame = None;
    }
}

/// Put the live dialog over the page. A refusal releases the page.
pub(in crate::app::epub) unsafe fn wrap(
    page: Loan,
    live: Raw,
    selection: i32,
    repeat: bool,
) -> Option<Loan> {
    let orientation = white::orientation();
    let mut dialog = allocate(|p: *mut Dialog| {
        p.write(Dialog {
            page: None,
            frame: None,
            saved: ptr::null_mut(),
            selection: selection as i16,
            orientation,
        })
    })?;
    dialog.page = Some(page);
    if !dialog.prepare(live) {
        return None;
    }
    if repeat {
        dialog.saved = (XP_EPUB_OPTIONS.rows.white.save)(live);
        if dialog.saved.is_null() {
            return None;
        }
    }
    let operations = if repeat { &REPEAT } else { &ONCE };
    Some(Loan::new(Box::into_raw(dialog).cast(), operations))
}

#[no_mangle]
unsafe extern "C" fn xp_option_page_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let dialog = &mut *raw.cast::<Dialog>();
    match (&mut dialog.frame, &dialog.page) {
        (Some(frame), Some(page)) => {
            frame.over(first, count, |strip| page.copy(strip, first, count))
        }
        _ => ptr::null(),
    }
}
#[no_mangle]
unsafe extern "C" fn xp_option_page_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Dialog>()));
}
#[no_mangle]
unsafe extern "C" fn xp_option_page_prepare(raw: Raw) -> bool {
    (*raw.cast::<Dialog>()).prepare(ptr::null_mut())
}
#[no_mangle]
unsafe extern "C" fn xp_option_page_release_pixels(raw: Raw) {
    let dialog = &mut *raw.cast::<Dialog>();
    dialog.frame = None;
    if let Some(page) = &dialog.page {
        page.release_pixels();
    }
}
#[no_mangle]
unsafe extern "C" fn xp_option_page_bytes(raw: Raw) -> usize {
    let dialog = &*raw.cast::<Dialog>();
    let page = dialog.page.as_ref().map_or(0, |p| p.plan_bytes());
    dialog.frame.as_ref().map_or(0, |f| page + f.bytes())
}

static ONCE: Operations = Operations {
    band: xp_option_page_band,
    release: xp_option_page_release,
    prepare: None,
    release_pixels: None,
    scratch: None,
    bytes: Some(xp_option_page_bytes),
    all_prepared: false,
};
static REPEAT: Operations = Operations {
    prepare: Some(xp_option_page_prepare),
    release_pixels: Some(xp_option_page_release_pixels),
    ..ONCE
};
