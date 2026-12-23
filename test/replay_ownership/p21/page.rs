//! An option dialog over a captured page: the Rust owner that replaces
//! OptionPopup::wrapRows when dictionary publication moves (row 22).
//! It is a host module until then. No firmware route links it.
use super::*;
use core::{ffi::c_void, mem::size_of, ptr};

type Raw = *mut c_void;

/// DetachedRows. The two capture flags stay with the caller's handle.
#[repr(C)]
pub struct Page {
    flags: [bool; 2],
    owner: Raw,
    operations: Option<&'static Operations>,
}

impl Page {
    const EMPTY: Self = Self {
        flags: [false; 2],
        owner: ptr::null_mut(),
        operations: None,
    };

    fn take(&mut self) -> Self {
        Self {
            owner: core::mem::replace(&mut self.owner, ptr::null_mut()),
            operations: self.operations.take(),
            ..Self::EMPTY
        }
    }

    unsafe fn prepare(&mut self) -> bool {
        let Some(ops) = self.operations else {
            return true; // A white page has nothing to rebuild.
        };
        if ops.prepare.map_or(true, |f| f(self.owner)) {
            return true;
        }
        drop(self.take());
        false
    }

    unsafe fn release_pixels(&self) {
        if let Some(f) = self.operations.and_then(|ops| ops.release_pixels) {
            f(self.owner);
        }
    }

    unsafe fn plan_bytes(&self) -> usize {
        let bytes = self.operations.and_then(|ops| ops.bytes);
        bytes.map_or(0, |f| f(self.owner))
    }

    /// Fills the strip that the dialog paints over. A lost page refuses.
    pub unsafe fn read(&self, out: *mut u8, first: i32, count: i32, bytes: usize) -> bool {
        let Some(ops) = self.operations else {
            ptr::write_bytes(out, 255, bytes);
            return true;
        };
        let band = (ops.band)(self.owner, first, count);
        if band.is_null() {
            return false;
        }
        ptr::copy_nonoverlapping(band, out, bytes);
        true
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Some(ops) = self.operations.take() {
            unsafe { (ops.release)(self.owner) }
        }
    }
}

// Declaration order is the native release order reversed: labels, frame, page.
#[repr(C)]
struct Dialog {
    page: Page,
    frame: Option<Box<Overlay>>,
    saved: Raw,
    selection: i32,
    orientation: i32,
}
const _: () = {
    let w = size_of::<usize>();
    assert!(size_of::<Page>() == 3 * w && size_of::<Dialog>() == 5 * w + 8);
};

impl Dialog {
    unsafe fn prepare(&mut self, live: Raw) -> bool {
        if self.frame.is_some() {
            return true;
        }
        if !self.page.prepare() {
            return false;
        }
        let Some(mut frame) = Overlay::reserve() else {
            return false;
        };
        // The page plan and the dialog plan share one 24 KiB budget.
        frame.charge(self.page.plan_bytes());
        let previous = orientation();
        set_orientation(self.orientation);
        // A live widget has no copy yet, and a copy has no live widget.
        let labels = Source {
            live,
            saved: self.saved,
            selection: self.selection,
        };
        let ready = frame.prepare(&self.page, &labels);
        set_orientation(previous);
        if ready {
            self.frame = Some(frame);
        }
        ready
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        if !self.saved.is_null() {
            unsafe { release_labels(self.saved) }
        }
        self.frame = None;
    }
}

/// Moves the page under the dialog. A refused first allocation keeps the page
/// with the caller. Any later refusal releases it. The live widget is borrowed
/// for this call only: a repeatable owner keeps copied labels.
#[no_mangle]
pub unsafe extern "C" fn xp_option_page_wrap(
    page: &mut Page,
    live: Raw,
    selection: i32,
    repeat: bool,
) -> bool {
    let orientation = orientation();
    let Some(mut dialog) = allocate(|p: *mut Dialog| {
        p.write(Dialog {
            page: Page::EMPTY,
            frame: None,
            saved: ptr::null_mut(),
            selection,
            orientation,
        })
    }) else {
        return false;
    };
    dialog.page = page.take();
    if !dialog.prepare(live) {
        return false;
    }
    if repeat {
        dialog.saved = save_labels(live);
        if dialog.saved.is_null() {
            return false;
        }
    }
    page.owner = Box::into_raw(dialog).cast();
    page.operations = Some(if repeat { &REPEAT } else { &ONCE });
    true
}

unsafe extern "C" fn xp_option_page_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let dialog = &mut *raw.cast::<Dialog>();
    match dialog.frame.as_mut() {
        Some(frame) => frame.band(&dialog.page, first, count),
        None => ptr::null(),
    }
}
unsafe extern "C" fn xp_option_page_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Dialog>()));
}
unsafe extern "C" fn xp_option_page_prepare(raw: Raw) -> bool {
    (*raw.cast::<Dialog>()).prepare(ptr::null_mut())
}
unsafe extern "C" fn xp_option_page_release_pixels(raw: Raw) {
    let dialog = &mut *raw.cast::<Dialog>();
    dialog.frame = None;
    dialog.page.release_pixels();
}
unsafe extern "C" fn xp_option_page_bytes(raw: Raw) -> usize {
    let dialog = &*raw.cast::<Dialog>();
    dialog.frame.as_ref().map_or(0, |f| f.bytes())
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
