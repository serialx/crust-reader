#![allow(unsafe_code)]
//! Book and definition owners lend the same selection under RenderLock. Only the
//! snapshot and gate touch loop-owned state while buttons can still enqueue.
use crate::app::{self, abi};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use xp_ui::{
    dictionary::{
        ffi::selection_view,
        selection::{Layout, Painted, State, Word},
    },
    ffi::{Buffer, SceneView},
    scene::Refresh,
};

type Owner = *mut c_void;
mod input;
mod policy;
pub(super) use input::*;

pub(super) struct Frame<'a> {
    pub source: &'a super::clip::Clip,
    pub state: &'a State,
    pub layout: &'a mut Layout,
    pub words: &'a [Word],
    pub bytes: &'a [u8],
    pub font: i32,
    pub left: i32,
    pub top: i32,
    pub painted: &'a mut Painted,
    pub next: &'a mut Painted,
}

impl Frame<'_> {
    unsafe fn build(
        &mut self,
        resources: &abi::Resources,
        scene: &mut MaybeUninit<SceneView>,
    ) -> bool {
        use xp_core::i18n::ids::{STR_BOOKMARK_OPTION, STR_CLIP, STR_LOOKUP};
        let layout = &mut *self.layout;
        if layout.touch != 0 && self.state.range_start >= 0 {
            let font = layout.action_font;
            layout.label_width = [STR_LOOKUP, STR_CLIP, STR_BOOKMARK_OPTION]
                .into_iter()
                .map(|id| resources.text_width(resources.translate(id), font, 0))
                .max()
                .unwrap() as i16;
            layout.label_height = resources.line_height(font) as i16;
        }
        if self.painted.selected != self.state.selected
            && crate::book_policy::xp_book_page_images(
                self.bytes.as_ptr(),
                self.bytes.len(),
                ptr::null_mut(),
                None,
            ) != 0
        {
            self.painted.valid = 0;
        }
        let buffer = Buffer {
            commands: self.source.commands(),
            hits: ptr::null_mut(),
            command_capacity: if cfg!(feature = "band-only") && layout.touch == 0 {
                17
            } else {
                20
            },
            hit_capacity: 0,
        };
        selection_view(
            self.state,
            self.words.as_ptr(),
            self.words.len() as u32,
            layout,
            self.painted,
            &buffer,
            self.next,
            scene.as_mut_ptr(),
        ) == 1
    }
}

pub(super) unsafe fn commit(source: &super::clip::Clip, refresh: u8) {
    source.gate(true);
    if refresh != Refresh::None as u8 {
        (app::app().unwrap().resources.refresh)(refresh);
    }
}

#[inline(never)]
pub(super) unsafe fn render(source: &super::clip::Clip) {
    let app = app::app().unwrap();
    let popup = source.dialog();
    if !popup.is_null() {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        let slot = [source.storage().cast_const(), source.parent_storage()];
        #[cfg(not(all(feature = "display-uc8253", not(feature = "reader-strips"))))]
        let slot = [ptr::null(); 2];
        super::super::option_popup::selection::present(app.resources, popup, slot);
        return;
    }
    let mut frame = source.loan(false);
    let mut scene = MaybeUninit::zeroed();
    if frame.build(app.resources, &mut scene) {
        let scene = scene.assume_init_ref();
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if scene.refresh == Refresh::Fast as u8
            && scene.command_count != 0
            && super::lookup_bands::present_selection(&frame).is_some()
        {
            *frame.painted = *frame.next;
            return;
        }
        #[cfg(not(feature = "band-only"))]
        if super::selection_resources::present(&frame, scene, app.resources) {
            *frame.painted = *frame.next;
            return;
        }
    } else {
        app.epub.log_line(
            1,
            abi::Text::from_bytes(b"RUI"),
            abi::Text::from_bytes(b"Cannot build scene in ClipSelection"),
        );
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    xp_selection_forget(source.storage());
    source.gate(false);
}
