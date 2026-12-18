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
    scene::{Command, Refresh},
};

type Owner = *mut c_void;
#[repr(C)]
pub(super) struct Access {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) forget: unsafe extern "C" fn(*const c_void),
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    options: unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) forget_options: unsafe extern "C" fn(*const c_void, Owner),
    pub(super) directory:
        unsafe extern "C" fn(Owner, *mut crate::dictionary::registry::Registry) -> *const u8,
    pub(super) close: unsafe extern "C" fn(Owner),
    pub(super) touch: unsafe extern "C" fn(*mut xp_ui::dictionary::selection::Input, bool, bool),
    pub(super) buttons: unsafe extern "C" fn(Owner, u8) -> bool,
    pub(super) error: unsafe extern "C" fn(Owner, *const u8, *const u8, *mut bool),
    pub(super) low_memory: unsafe extern "C" fn(usize) -> bool,
}
extern "C" {
    pub(super) static XP_CLIP_SELECTION: Access;
}

pub(super) struct Frame {
    pub state: *const State,
    pub layout: *mut Layout,
    pub words: *const Word,
    pub count: u32,
    pub bytes: *const u8,
    pub len: usize,
    pub font: i32,
    pub left: i32,
    pub top: i32,
    pub painted: *mut Painted,
    pub next: *mut Painted,
    pub commands: *mut Command,
}

impl Frame {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) unsafe fn storage(&self) -> Owner {
        self.commands.add(17).cast()
    }

    unsafe fn build(&self, resources: &abi::Resources, scene: &mut MaybeUninit<SceneView>) -> bool {
        use xp_core::i18n::ids::{STR_BOOKMARK_OPTION, STR_CLIP, STR_LOOKUP};
        let layout = &mut *self.layout;
        if layout.touch != 0 && (*self.state).range_start >= 0 {
            let font = layout.action_font;
            layout.label_width = [STR_LOOKUP, STR_CLIP, STR_BOOKMARK_OPTION]
                .into_iter()
                .map(|id| resources.text_width(resources.translate(id), font, 0))
                .max()
                .unwrap() as i16;
            layout.label_height = resources.line_height(font) as i16;
        }
        if (*self.painted).selected != (*self.state).selected
            && crate::book_policy::xp_book_page_images(self.bytes, self.len, ptr::null_mut(), None)
                != 0
        {
            (*self.painted).valid = 0;
        }
        let buffer = Buffer {
            commands: self.commands,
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
            self.words,
            self.count,
            layout,
            self.painted,
            &buffer,
            self.next,
            scene.as_mut_ptr(),
        ) == 1
    }
}

pub(super) type Source = *const super::clip::Clip;
pub(super) unsafe fn commit(source: Source, refresh: u8) {
    (*source).gate(true);
    if refresh != Refresh::None as u8 {
        (app::app().unwrap().resources.refresh)(refresh);
    }
}

#[inline(never)]
pub(super) unsafe fn render(source: Source) {
    let app = app::app().unwrap();
    let popup = (*source).dialog();
    if !popup.is_null() {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        let slot = (XP_CLIP_SELECTION.options)((*source).storage(), (*source).parent_storage());
        #[cfg(not(all(feature = "display-uc8253", not(feature = "reader-strips"))))]
        let slot = ptr::null();
        super::super::option_popup::selection::present(app.resources, popup, slot);
        return;
    }
    let frame = (*source).loan(false);
    let mut scene = MaybeUninit::zeroed();
    if frame.build(app.resources, &mut scene) {
        let scene = scene.assume_init_ref();
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if scene.refresh == Refresh::Fast as u8
            && scene.command_count != 0
            && super::lookup_bands::present_selection(source, &frame).is_some()
        {
            *frame.painted = *frame.next;
            return;
        }
        #[cfg(not(feature = "band-only"))]
        if super::selection_resources::present(source, &frame, scene, app.resources) {
            *frame.painted = *frame.next;
            return;
        }
    } else {
        (app.epub.log)(
            1,
            abi::Text::from_bytes(b"RUI"),
            abi::Text::from_bytes(b"Cannot build scene in ClipSelection"),
        );
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    (XP_CLIP_SELECTION.forget)(frame.storage());
    (*source).gate(false);
}
