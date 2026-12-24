//! One option dialog above a recorded list. The render lock protects the widget.
use super::{hints, saved, Source, XP_EPUB_OPTIONS};
use crate::{
    app::{
        abi::Resources,
        scene::list::layers::{Raw, Saved},
    },
    ui_plan::Plan,
};
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{self, NonNull},
};
use xp_ui::scene::Rect;

/// ToolbarDialog in RustEpubResources.cpp. The operation 0 records a live dialog.
#[repr(C)]
struct Live {
    plan: *mut Plan,
    popup: *mut c_void,
    selection: i32,
}
#[allow(clashing_extern_declarations)]
extern "C" {
    fn xp_native_dictionary_record_begin(storage: *mut usize, plan: *mut c_void);
    fn xp_native_dictionary_record_end(storage: *mut usize);
    fn xp_native_toolbar_prepare(operation: u8, request: *mut c_void) -> bool;
}

/// Text calls of the renderer go into `plan` until the drop.
struct Scope([usize; 4]);
impl Scope {
    #[inline(always)]
    unsafe fn begin(slot: &mut MaybeUninit<Self>, plan: &mut Plan) {
        xp_native_dictionary_record_begin(slot.as_mut_ptr().cast(), ptr::from_mut(plan).cast());
    }
    #[inline(always)]
    unsafe fn end(slot: &mut MaybeUninit<Self>) {
        xp_native_dictionary_record_end(slot.as_mut_ptr().cast());
    }
}

/// UI_12_FONT_ID. An SD face under this name makes a popup bind its own glyphs.
pub(in crate::app) fn ui_font() -> i32 {
    unsafe { XP_EPUB_OPTIONS.rows.ui_font }
}

/// Record the button hints and the live dialog with this selection.
#[inline(never)]
pub(in crate::app) unsafe fn live(
    services: &Resources,
    plan: &mut Plan,
    widget: Raw,
    selection: i32,
) {
    let mut scope = MaybeUninit::uninit();
    Scope::begin(&mut scope, plan);
    hints(services);
    Scope::end(&mut scope);
    let mut request = Live {
        plan,
        popup: widget.cast_mut(),
        selection,
    };
    xp_native_toolbar_prepare(0, ptr::from_mut(&mut request).cast());
}

/// Record the button hints, if wanted, and a copied dialog. A copy without rows records nothing.
#[inline(never)]
pub(in crate::app) unsafe fn saved(
    services: &Resources,
    plan: &mut Plan,
    dialog: Raw,
    selection: i32,
    footer: bool,
) {
    let mut title = MaybeUninit::uninit();
    let mut safe = Rect::default();
    let line = services.line_height(ui_font()) as i16;
    let source = Source {
        live: ptr::null_mut(),
        saved: dialog,
        selection: selection as i16,
        title: true,
    };
    // This call also refreshes the shared theme values for the line height.
    (XP_EPUB_OPTIONS.begin)(&source, line, title.as_mut_ptr(), &mut safe);
    let mut scope = MaybeUninit::uninit();
    Scope::begin(&mut scope, plan);
    if footer {
        hints(services);
    }
    saved::paint(services, &*dialog.cast(), selection, safe);
    Scope::end(&mut scope);
}

/// Let touch input use the hit table of the dialog that was just recorded.
pub(in crate::app) unsafe fn publish(widget: Raw) {
    (XP_EPUB_OPTIONS.publish)(widget.cast_mut());
}

/// The texts and the window of a widget, owned by a kept receipt.
pub(in crate::app) struct Copy(NonNull<c_void>);
impl Copy {
    pub(in crate::app) unsafe fn of(widget: Raw) -> Option<Self> {
        NonNull::new((XP_EPUB_OPTIONS.rows.white.save)(widget.cast_mut())).map(Self)
    }
}
impl Saved for Copy {
    fn raw(&self) -> Raw {
        self.0.as_ptr()
    }
}
impl Drop for Copy {
    fn drop(&mut self) {
        unsafe { (XP_EPUB_OPTIONS.rows.white.release)(self.0.as_ptr()) }
    }
}
