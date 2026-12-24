//! The delete question that stays on the panel while the screen after it opens. The dialog and its
//! labels have ended by then, so the title is copied. The heading and the buttons are translations.
use super::{xp_native_dialog_begin, Raw, Use};
use crate::app::{
    app,
    scene::{
        kept::{self, Head},
        kept_list::{self, Picture},
    },
};
use alloc::alloc::{alloc, dealloc, Layout};
use core::{
    ffi::CStr,
    ptr::{self, NonNull},
};
use xp_core::i18n::ids::STR_DELETE_ITEM_CONFIRM;

extern crate alloc;

/// A terminated copy.
struct Title(NonNull<u8>);
impl Title {
    unsafe fn copy(text: *const u8) -> Option<Self> {
        let bytes = CStr::from_ptr(text.cast()).to_bytes_with_nul();
        let copy = NonNull::new(alloc(Layout::for_value(bytes)))?;
        ptr::copy_nonoverlapping(bytes.as_ptr(), copy.as_ptr(), bytes.len());
        Some(Self(copy))
    }
}
impl Drop for Title {
    fn drop(&mut self) {
        unsafe {
            let bytes = CStr::from_ptr(self.0.as_ptr().cast()).to_bytes_with_nul();
            let layout = Layout::for_value(bytes);
            dealloc(self.0.as_ptr(), layout);
        }
    }
}

struct Question {
    title: Title,
    selection: u8,
}

static QUESTION: kept::Operations = kept::Operations {
    rows: xp_delete_kept_rows,
    destroy: xp_delete_kept_destroy,
};

/// Without a copy of the title the question is not kept, and the dialog then forgets it.
pub(super) unsafe fn keep(slot: Raw, body: *const u8, selection: u8) {
    if let Some(title) = Title::copy(body) {
        kept_list::keep(slot, &QUESTION, || Question { title, selection });
    }
}

unsafe fn rebuild(picture: &Picture<Question>, out: Raw) -> bool {
    let Some(app) = app() else { return false };
    let question = &picture.operands;
    !xp_native_dialog_begin(
        picture.slot(),
        app.resources.translate(STR_DELETE_ITEM_CONFIRM).data,
        question.title.0.as_ptr(),
        question.selection,
        out,
    )
    .is_null()
}

#[no_mangle]
unsafe extern "C" fn xp_delete_kept_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    kept_list::lend(head, visit, context, out, rebuild)
}

#[no_mangle]
unsafe extern "C" fn xp_delete_kept_destroy(head: *mut Head) {
    kept::destroy::<Picture<Question>>(head)
}
