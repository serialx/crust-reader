//! The delete question that stays on the panel while the screen after it opens. The dialog and its
//! labels have ended by then, so the title is copied. The heading and the buttons are translations.
use super::{Hints, Raw, Slot, Use};
use crate::app::{
    app,
    dialog::replay::question,
    scene::{
        kept::{self, Head},
        list::{
            leaves::Leaf,
            memo::{self, Kept},
        },
        shown_list,
    },
};
use alloc::alloc::{alloc, dealloc, Layout};
use core::{
    ffi::CStr,
    ptr::{self, NonNull},
};
use xp_core::i18n::ids::{STR_CANCEL, STR_CONFIRM, STR_DELETE_ITEM_CONFIRM};
use xp_ui::utility::{FOOTER, TITLE};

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
        let shown = (*slot.cast::<Slot>()).memo();
        memo::keep(&shown, &QUESTION, || Question { title, selection });
    }
}

unsafe fn rebuild(kept: &Kept<Question>, out: Raw) -> bool {
    let Some(app) = app() else { return false };
    let shown = &kept.operands;
    let text = |id| app.resources.translate(id).data;
    let labels = [
        text(STR_DELETE_ITEM_CONFIRM),
        shown.title.0.as_ptr().cast_const(),
        text(STR_CANCEL),
        text(STR_CONFIRM),
    ];
    let describe = |handle: u32| {
        if handle == FOOTER {
            return Some(Hints::Choices.leaf());
        }
        Leaf::label(*labels.get(handle.wrapping_sub(TITLE) as usize)?)
    };
    question(app, shown.selection, &labels, |scene| {
        shown_list::repeat(app, scene, &describe, &kept.memo, out)
    })
    .unwrap_or(false)
}

#[no_mangle]
unsafe extern "C" fn xp_delete_kept_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    memo::lend(head, visit, context, out, rebuild)
}

#[no_mangle]
unsafe extern "C" fn xp_delete_kept_destroy(head: *mut Head) {
    kept::destroy::<Kept<Question>>(head)
}
