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
    runtime::SceneGate,
    scene::{Command, Refresh},
};

type Owner = *mut c_void;
#[repr(C)]
pub(super) struct Access {
    get: unsafe extern "C" fn(Owner) -> Owner,
    popup: unsafe extern "C" fn(Owner) -> Owner,
    frame: unsafe extern "C" fn(Owner, *mut Frame, bool),
    lock: unsafe extern "C" fn(Owner) -> *mut SceneGate,
    unlock: unsafe extern "C" fn(Owner, bool),
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    parent: unsafe extern "C" fn(Owner, *const c_void),
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    options: unsafe extern "C" fn(Owner) -> *const c_void,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) forget: unsafe extern "C" fn(*const c_void),
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    book_options: unsafe extern "C" fn(*const c_void) -> *const c_void,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) forget_book: unsafe extern "C" fn(Owner),
    pub(super) directory:
        unsafe extern "C" fn(Owner, *mut crate::dictionary::registry::Registry) -> *const u8,
    pub(super) close: unsafe extern "C" fn(Owner),
    pub(super) touch: unsafe extern "C" fn(*mut xp_ui::dictionary::selection::Input, bool, bool),
    pub(super) buttons: unsafe extern "C" fn(Owner, u8) -> bool,
    pub(super) error: unsafe extern "C" fn(Owner, *const u8, *const u8),
    pub(super) low_memory: unsafe extern "C" fn(usize) -> bool,
}
extern "C" {
    pub(super) static XP_CLIP_SELECTION: Access;
}

// The definition owns the commands until the child is destroyed. Only
// compare the address, never read it unless it is still the displayed source.
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
pub(super) unsafe fn bind_definition(child: Owner, storage: *const c_void) {
    (XP_CLIP_SELECTION.parent)(child, storage);
}

#[repr(C)]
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
    pub(super) unsafe fn borrow(owner: Owner, replay: bool) -> Self {
        let mut frame = MaybeUninit::uninit();
        (XP_CLIP_SELECTION.frame)(owner, frame.as_mut_ptr(), replay);
        frame.assume_init()
    }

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

#[derive(Clone, Copy)]
pub(super) enum Source {
    Definition(Owner),
    Book(*const super::clip::Clip),
}
pub(super) unsafe fn commit(source: Source, refresh: u8) {
    match source {
        Source::Book(book) => (*book).gate(true),
        Source::Definition(owner) => {
            let access = &XP_CLIP_SELECTION;
            (*(access.lock)(owner)).publish(true);
            (access.unlock)(owner, false);
        }
    }
    if refresh != Refresh::None as u8 {
        (app::app().unwrap().resources.refresh)(refresh);
    }
}

#[inline(never)]
pub(super) unsafe fn render(source: Source) {
    let app = app::app().unwrap();
    let access = &XP_CLIP_SELECTION;
    let popup = match source {
        Source::Book(b) => (*b).dialog(),
        Source::Definition(owner) => (access.popup)(owner),
    };
    if !popup.is_null() {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        let slot = match source {
            Source::Book(b) => (access.book_options)((*b).storage()),
            Source::Definition(owner) => (access.options)(owner),
        };
        #[cfg(not(all(feature = "display-uc8253", not(feature = "reader-strips"))))]
        let slot = ptr::null();
        super::super::option_popup::selection::present(app.resources, popup, slot);
        return;
    }
    let frame = match source {
        Source::Book(b) => (*b).loan(false),
        Source::Definition(owner) => Frame::borrow(owner, false),
    };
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
    (access.forget)(frame.storage());
    let owner = match source {
        Source::Book(b) => return (*b).gate(false),
        Source::Definition(owner) => owner,
    };
    let gate = &mut *(access.lock)(owner);
    if cfg!(feature = "band-only") {
        gate.reject_until_input();
    } else {
        gate.reject();
    }
    (access.unlock)(owner, true);
}

pub(in crate::app) unsafe fn try_render(legacy: Owner) -> bool {
    let owner = (XP_CLIP_SELECTION.get)(legacy);
    if owner.is_null() {
        return false;
    }
    render(Source::Definition(owner));
    true
}
